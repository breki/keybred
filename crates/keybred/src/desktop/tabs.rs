//! Ordered tabs and selection rules, independent of the window and PTYs.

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

    pub(super) fn next_matching(
        &self,
        mut matches: impl FnMut(&T) -> bool,
    ) -> Option<usize> {
        self.entries
            .iter()
            .cycle()
            .skip(self.active + 1)
            .take(self.entries.len().saturating_sub(1))
            .find_map(|(id, value)| matches(value).then_some(*id))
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
    fn next_matching_tabs_skip_the_active_tab_and_wrap() {
        use crate::agent_activity::Badge;

        let mut tabs = Tabs::new(Some(Badge::ResponseReady));
        let shell = tabs.push(None);
        let input = tabs.push(Some(Badge::NeedsInput));
        let working = tabs.push(Some(Badge::Working));
        let needs_attention = |badge: &Option<Badge>| {
            matches!(badge, Some(Badge::ResponseReady | Badge::NeedsInput))
        };

        assert_eq!(tabs.next_matching(needs_attention), Some(1));
        tabs.select(1);
        assert_eq!(tabs.next_matching(needs_attention), Some(input));
        tabs.remove(1);
        tabs.select(input);
        assert_eq!(tabs.next_matching(needs_attention), None);
        tabs.select(shell);
        assert_eq!(tabs.next_matching(needs_attention), Some(input));
        tabs.remove(shell);
        tabs.remove(input);
        tabs.remove(working);
        assert_eq!(tabs.next_matching(needs_attention), None);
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
