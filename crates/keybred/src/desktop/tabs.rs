//! Ordered tabs and selection rules, independent of the window and PTYs.

use std::collections::BTreeMap;
use std::time::Instant;

#[derive(Default)]
pub(super) struct AttentionPass {
    visited: BTreeMap<usize, Instant>,
}

impl AttentionPass {
    pub(super) fn next(
        &mut self,
        active: usize,
        pending: &[(usize, Instant)],
    ) -> Option<usize> {
        self.visited
            .retain(|id, since| pending.contains(&(*id, *since)));
        let others = || pending.iter().filter(|(id, _)| *id != active);
        let order = |&&(id, since): &&(usize, Instant)| (since, id);
        let (id, since) = others()
            .filter(|(id, since)| self.visited.get(id) != Some(since))
            .min_by_key(order)
            .or_else(|| {
                self.visited.clear();
                others().min_by_key(order)
            })
            .copied()?;
        if let Some((_, started)) = pending.iter().find(|(id, _)| *id == active)
        {
            self.visited.insert(active, *started);
        }
        self.visited.insert(id, since);
        Some(id)
    }
}

pub(super) struct Tabs<T> {
    entries: Vec<(usize, T)>,
    active: usize,
    next: usize,
}

impl<T> Tabs<T> {
    pub(super) fn new(first: T) -> Self {
        Self {
            entries: vec![(1, first)],
            active: 0,
            next: 2,
        }
    }

    pub(super) fn push(&mut self, value: T) -> usize {
        let id = self.next;
        self.next += 1;
        self.entries.push((id, value));
        self.active = self.entries.len() - 1;
        id
    }

    pub(super) fn entries(&self) -> &[(usize, T)] {
        &self.entries
    }

    pub(super) fn entries_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.entries.iter_mut().map(|(_, value)| value)
    }

    pub(super) fn active_index(&self) -> usize {
        self.active
    }

    pub(super) fn active(&self) -> Option<&T> {
        self.entries.get(self.active).map(|(_, value)| value)
    }

    pub(super) fn active_id(&self) -> Option<usize> {
        self.entries.get(self.active).map(|(id, _)| *id)
    }

    pub(super) fn adjacent(&self, forwards: bool) -> Option<usize> {
        let len = self.entries.len();
        if len < 2 {
            return None;
        }
        let index = if forwards {
            (self.active + 1) % len
        } else {
            (self.active + len - 1) % len
        };
        Some(self.entries[index].0)
    }

    pub(super) fn select(&mut self, id: usize) -> bool {
        let Some(index) = self.index(id) else {
            return false;
        };
        self.active = index;
        true
    }

    pub(super) fn get_mut(&mut self, id: usize) -> Option<&mut T> {
        let index = self.index(id)?;
        Some(&mut self.entries[index].1)
    }

    pub(super) fn remove(&mut self, id: usize) -> bool {
        let Some(index) = self.index(id) else {
            return false;
        };
        self.entries.remove(index);
        if index < self.active {
            self.active -= 1;
        }
        self.active = self.active.min(self.entries.len().saturating_sub(1));
        true
    }

    fn index(&self, id: usize) -> Option<usize> {
        self.entries.iter().position(|(key, _)| *key == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_agents_are_visited_oldest_first_once_per_pass() {
        use std::time::Duration;

        let old = Instant::now();
        let late = old + Duration::from_secs(1);
        let mut pass = AttentionPass::default();
        let mut pending = [(7, late), (5, old), (2, late)];
        assert_eq!(pass.next(1, &pending), Some(5));
        assert_eq!(pass.next(5, &pending), Some(2));
        assert_eq!(pass.next(2, &pending), Some(7));
        assert_eq!(pass.next(7, &pending), Some(5));
        pending[0].1 = late + Duration::from_secs(1);
        assert_eq!(pass.next(5, &pending), Some(2));
        assert_eq!(pass.next(2, &pending), Some(7));
        assert_eq!(pass.next(7, &pending[..1]), None);
    }

    #[test]
    fn new_tabs_activate_and_switching_wraps_in_both_directions() {
        let mut tabs = Tabs::new("one");
        let second = tabs.push("two");
        let third = tabs.push("three");
        assert_eq!(tabs.active(), Some(&"three"));
        assert_eq!(tabs.active_id(), Some(third));
        assert_eq!(tabs.active_index(), 2);
        assert_eq!(tabs.entries().len(), 3);
        assert_eq!(tabs.adjacent(true), Some(1));
        assert!(tabs.select(1));
        assert_eq!(tabs.adjacent(false), Some(third));
        assert!(tabs.select(second));
        assert_eq!(tabs.active(), Some(&"two"));
        assert!(!tabs.select(999));
        assert_eq!(tabs.active(), Some(&"two"));
    }

    #[test]
    fn removing_background_tab_keeps_selection_and_active_removal_prefers_right()
     {
        let mut tabs = Tabs::new("one");
        let second = tabs.push("two");
        let third = tabs.push("three");
        tabs.select(second);
        assert!(tabs.remove(1));
        assert_eq!(tabs.active(), Some(&"two"));
        assert!(tabs.remove(second));
        assert_eq!(tabs.active(), Some(&"three"));
        assert!(!tabs.remove(second));
        let fourth = tabs.push("four");
        assert_ne!(fourth, second);
        assert!(tabs.remove(fourth));
        assert_eq!(tabs.active(), Some(&"three"));
        assert!(tabs.remove(third));
        assert_eq!(tabs.active(), None);
        assert_eq!(tabs.active_id(), None);
        assert_eq!(tabs.adjacent(false), None);
    }
}
