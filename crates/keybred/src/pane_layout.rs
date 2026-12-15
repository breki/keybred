//! Split panes refer to terminal identities without owning their processes.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Axis {
    Horizontal,
    Vertical,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Pane {
    Terminal(usize),
    Split {
        axis: Axis,
        first: Box<Self>,
        second: Box<Self>,
    },
}

impl Pane {
    pub(crate) fn split(axis: Axis, first: Self, second: Self) -> Self {
        Self::Split {
            axis,
            first: Box::new(first),
            second: Box::new(second),
        }
    }

    pub(crate) fn contains(&self, id: usize) -> bool {
        match self {
            Self::Terminal(current) => *current == id,
            Self::Split { first, second, .. } => {
                first.contains(id) || second.contains(id)
            }
        }
    }

    pub(crate) fn ids(&self) -> impl Iterator<Item = usize> {
        let mut pending = vec![self];
        std::iter::from_fn(move || {
            while let Some(pane) = pending.pop() {
                match pane {
                    Self::Terminal(id) => return Some(*id),
                    Self::Split { first, second, .. } => {
                        pending.push(second);
                        pending.push(first);
                    }
                }
            }
            None
        })
    }

    /// Remap visible terminals, collapsing a split when either child disappears.
    pub(crate) fn remap(
        &self,
        map: &mut impl FnMut(usize) -> Option<usize>,
    ) -> Option<Self> {
        match self {
            Self::Terminal(id) => map(*id).map(Self::Terminal),
            Self::Split {
                axis,
                first,
                second,
            } => match (first.remap(map), second.remap(map)) {
                (Some(first), Some(second)) => {
                    Some(Self::split(*axis, first, second))
                }
                (first, second) => first.or(second),
            },
        }
    }

    pub(crate) fn without(&self, id: usize) -> Option<Self> {
        self.remap(&mut |current| (current != id).then_some(current))
    }

    pub(crate) fn place(
        &mut self,
        target: usize,
        id: usize,
        axis: Option<Axis>,
    ) -> bool {
        if target == id || !self.contains(target) {
            return false;
        }
        if self.contains(id)
            && let Some(layout) = self.without(id)
        {
            *self = layout;
        }
        let replacement = axis.map_or(Self::Terminal(id), |axis| {
            Self::split(axis, Self::Terminal(target), Self::Terminal(id))
        });
        self.replace(target, &replacement)
    }

    fn replace(&mut self, target: usize, replacement: &Self) -> bool {
        match self {
            Self::Terminal(id) if *id == target => {
                self.clone_from(replacement);
                true
            }
            Self::Terminal(_) => false,
            Self::Split { first, second, .. } => {
                first.replace(target, replacement)
                    || second.replace(target, replacement)
            }
        }
    }

    pub(crate) fn main_and_stack(ids: &[usize]) -> Option<Self> {
        let (&first, rest) = ids.split_first()?;
        Some(match Self::balanced(rest, Axis::Vertical) {
            Some(stack) => {
                Self::split(Axis::Horizontal, Self::Terminal(first), stack)
            }
            None => Self::Terminal(first),
        })
    }

    pub(crate) fn grid(ids: &[usize]) -> Option<Self> {
        let (left, right) = ids.split_at(ids.len().div_ceil(2));
        let left = Self::balanced(left, Axis::Vertical)?;
        Some(match Self::balanced(right, Axis::Vertical) {
            Some(right) => Self::split(Axis::Horizontal, left, right),
            None => left,
        })
    }

    fn balanced(ids: &[usize], axis: Axis) -> Option<Self> {
        match ids {
            [] => None,
            [id] => Some(Self::Terminal(*id)),
            _ => {
                let (first, second) = ids.split_at(ids.len().div_ceil(2));
                Some(Self::split(
                    axis,
                    Self::balanced(first, axis)?,
                    Self::balanced(second, axis)?,
                ))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_move_existing_terminals_without_duplicating_them() {
        let mut layout = Pane::Terminal(1);
        assert!(layout.place(1, 2, Some(Axis::Horizontal)));
        assert!(layout.place(2, 3, Some(Axis::Vertical)));
        assert!(layout.place(1, 3, Some(Axis::Vertical)));
        let json = serde_json::to_value(layout).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"split": {
                "axis": "horizontal",
                "first": {"split": {"axis": "vertical", "first": {"terminal": 1}, "second": {"terminal": 3}}},
                "second": {"terminal": 2}
            }})
        );
    }

    #[test]
    fn removing_or_replacing_a_pane_leaves_a_valid_layout() {
        let mut layout = Pane::Terminal(10);
        assert!(layout.place(10, 20, Some(Axis::Vertical)));
        assert!(!layout.place(20, 20, None));
        assert!(!layout.place(90, 40, None));
        assert!(layout.place(20, 30, None));
        assert_eq!(layout.ids().collect::<Vec<_>>(), [10, 30]);
        assert_eq!(layout.without(30), Some(Pane::Terminal(10)));
        assert_eq!(Pane::Terminal(10).without(10), None);
    }

    #[test]
    fn presets_keep_terminal_order_and_handle_an_empty_layout() {
        let ids = [8, 3, 5, 1];
        for layout in [Pane::main_and_stack(&ids), Pane::grid(&ids)] {
            assert_eq!(layout.unwrap().ids().collect::<Vec<_>>(), ids);
        }
        assert_eq!(Pane::grid(&[]), None);
        assert_eq!(Pane::main_and_stack(&[]), None);
        assert_eq!(Pane::grid(&[8]), Some(Pane::Terminal(8)));
        assert_eq!(Pane::main_and_stack(&[8]), Some(Pane::Terminal(8)));
    }
}
