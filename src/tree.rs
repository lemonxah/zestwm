use smithay::utils::{Logical, Rectangle};
use std::cmp::Reverse;

pub type Area = Rectangle<i32, Logical>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Split {
    SideBySide,
    Stacked,
}

impl Split {
    fn fitting(area: Area) -> Self {
        if area.size.w >= area.size.h {
            Self::SideBySide
        } else {
            Self::Stacked
        }
    }

    fn halves(self, area: Area, gap: i32) -> [Area; 2] {
        let share = |length: i32| {
            let first = ((length - gap) / 2).max(1);
            (first, (length - gap - first).max(1))
        };
        let Area { loc, size } = area;
        match self {
            Self::SideBySide => {
                let (first, second) = share(size.w);
                [
                    Area::new(loc, (first, size.h).into()),
                    Area::new((loc.x + first + gap, loc.y).into(), (second, size.h).into()),
                ]
            }
            Self::Stacked => {
                let (first, second) = share(size.h);
                [
                    Area::new(loc, (size.w, first).into()),
                    Area::new((loc.x, loc.y + first + gap).into(), (size.w, second).into()),
                ]
            }
        }
    }
}

#[derive(Clone, Debug)]
enum Node<T> {
    Leaf(T),
    Branch(Split, Box<[Node<T>; 2]>),
}

impl<T: Clone + PartialEq> Node<T> {
    fn last(&self) -> &T {
        match self {
            Self::Leaf(item) => item,
            Self::Branch(_, children) => children[1].last(),
        }
    }

    fn collect(&self, area: Area, gap: i32, areas: &mut Vec<(T, Area)>) {
        match self {
            Self::Leaf(item) => areas.push((item.clone(), area)),
            Self::Branch(split, children) => {
                for (child, area) in children.iter().zip(split.halves(area, gap)) {
                    child.collect(area, gap, areas);
                }
            }
        }
    }

    fn divide(&mut self, target: &T, item: &T, split: Split) {
        match self {
            Self::Leaf(leaf) if leaf == target => {
                let children = [Self::Leaf(leaf.clone()), Self::Leaf(item.clone())];
                *self = Self::Branch(split, Box::new(children));
            }
            Self::Leaf(_) => {}
            Self::Branch(_, children) => {
                for child in children.iter_mut() {
                    child.divide(target, item, split);
                }
            }
        }
    }

    fn without(self, item: &T) -> Option<Self> {
        match self {
            Self::Leaf(leaf) => (leaf != *item).then_some(Self::Leaf(leaf)),
            Self::Branch(split, children) => {
                let [first, second] = *children;
                match (first.without(item), second.without(item)) {
                    (Some(first), Some(second)) => {
                        Some(Self::Branch(split, Box::new([first, second])))
                    }
                    (first, second) => first.or(second),
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct Tree<T> {
    root: Option<Node<T>>,
}

impl<T> Default for Tree<T> {
    fn default() -> Self {
        Self { root: None }
    }
}

impl<T: Clone + PartialEq> Tree<T> {
    pub fn areas(&self, area: Area, gap: i32) -> Vec<(T, Area)> {
        let mut areas = Vec::new();
        if let Some(root) = &self.root {
            root.collect(area, gap, &mut areas);
        }
        areas
    }

    pub fn insert(&mut self, item: &T, beside: Option<&T>, area: Area, gap: i32) {
        let areas = self.areas(area, gap);
        let Some(root) = &mut self.root else {
            self.root = Some(Node::Leaf(item.clone()));
            return;
        };
        let target = areas
            .iter()
            .find(|(known, _)| Some(known) == beside)
            .or_else(|| areas.iter().find(|(known, _)| known == root.last()));
        if let Some((target, area)) = target {
            root.divide(target, item, Split::fitting(*area));
        }
    }

    pub fn remove(&mut self, item: &T) {
        self.root = self.root.take().and_then(|root| root.without(item));
    }
}

fn distance(from: Area, to: Area, direction: Direction) -> Option<i32> {
    let from_end = from.loc + from.size;
    let to_end = to.loc + to.size;
    let shares_rows = from.loc.y < to_end.y && to.loc.y < from_end.y;
    let shares_columns = from.loc.x < to_end.x && to.loc.x < from_end.x;
    let (is_level, distance) = match direction {
        Direction::Left => (shares_rows, from.loc.x - to_end.x),
        Direction::Right => (shares_rows, to.loc.x - from_end.x),
        Direction::Up => (shares_columns, from.loc.y - to_end.y),
        Direction::Down => (shares_columns, to.loc.y - from_end.y),
    };
    (is_level && distance >= 0).then_some(distance)
}

pub fn neighbour<T: Clone + PartialEq>(
    areas: &[(T, Area)],
    from: &T,
    direction: Direction,
    recent: &[T],
) -> Option<T> {
    let (_, start) = areas.iter().find(|(item, _)| item == from)?;
    areas
        .iter()
        .filter(|(item, _)| item != from)
        .filter_map(|(item, area)| Some((item, distance(*start, *area, direction)?)))
        .min_by_key(|(item, distance)| {
            let used = recent.iter().position(|known| known == *item);
            (*distance, Reverse(used))
        })
        .map(|(item, _)| item.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAP: i32 = 10;

    fn screen() -> Area {
        Area::new((0, 0).into(), (1010, 610).into())
    }

    fn area(x: i32, y: i32, w: i32, h: i32) -> Area {
        Area::new((x, y).into(), (w, h).into())
    }

    fn opened(count: u32) -> Tree<u32> {
        let mut tree = Tree::default();
        for item in 1..=count {
            let focused = item - 1;
            tree.insert(&item, Some(&focused), screen(), GAP);
        }
        tree
    }

    #[test]
    fn one_window_fills_the_area() {
        assert_eq!(opened(1).areas(screen(), GAP), [(1, screen())]);
    }

    #[test]
    fn new_windows_split_the_longer_side_of_the_focused_one() {
        assert_eq!(
            opened(4).areas(screen(), GAP),
            [
                (1, area(0, 0, 500, 610)),
                (2, area(510, 0, 500, 300)),
                (3, area(510, 310, 245, 300)),
                (4, area(765, 310, 245, 300)),
            ]
        );
    }

    #[test]
    fn a_window_opens_beside_the_focused_one() {
        let mut tree = opened(2);
        tree.insert(&3, Some(&1), screen(), GAP);
        assert_eq!(
            tree.areas(screen(), GAP),
            [
                (1, area(0, 0, 500, 300)),
                (3, area(0, 310, 500, 300)),
                (2, area(510, 0, 500, 610)),
            ]
        );
    }

    #[test]
    fn without_a_known_focus_the_last_window_is_split() {
        let mut tree = opened(2);
        tree.insert(&3, Some(&9), screen(), GAP);
        let mut other = opened(2);
        other.insert(&3, None, screen(), GAP);
        assert_eq!(tree.areas(screen(), GAP)[2], (3, area(510, 310, 500, 300)));
        assert_eq!(tree.areas(screen(), GAP), other.areas(screen(), GAP));
    }

    #[test]
    fn closing_a_window_gives_its_space_to_the_other_half() {
        let mut tree = opened(3);
        tree.remove(&2);
        assert_eq!(
            tree.areas(screen(), GAP),
            [(1, area(0, 0, 500, 610)), (3, area(510, 0, 500, 610))]
        );
        tree.remove(&1);
        assert_eq!(tree.areas(screen(), GAP), [(3, screen())]);
        tree.remove(&3);
        assert!(tree.areas(screen(), GAP).is_empty());
    }

    #[test]
    fn removing_an_unknown_window_changes_nothing() {
        let mut tree = opened(3);
        tree.remove(&9);
        assert_eq!(tree.areas(screen(), GAP), opened(3).areas(screen(), GAP));
    }

    #[test]
    fn uneven_lengths_are_used_fully() {
        let [first, second] = Split::SideBySide.halves(area(0, 0, 1000, 500), 11);
        assert_eq!((first.size.w, second.loc.x, second.size.w), (494, 505, 495));
    }

    #[test]
    fn sizes_stay_positive_when_there_is_no_room() {
        let areas = opened(20).areas(area(0, 0, 40, 30), GAP);
        assert_eq!(areas.len(), 20);
        assert!(
            areas
                .iter()
                .all(|(_, area)| area.size.w > 0 && area.size.h > 0)
        );
    }

    #[test]
    fn focus_moves_to_the_window_in_that_direction() {
        let areas = opened(4).areas(screen(), GAP);
        let to = |from: u32, direction| neighbour(&areas, &from, direction, &[1, 2, 3, 4]);
        assert_eq!(to(4, Direction::Left), Some(3));
        assert_eq!(to(3, Direction::Left), Some(1));
        assert_eq!(to(3, Direction::Up), Some(2));
        assert_eq!(to(4, Direction::Up), Some(2));
        assert_eq!(to(2, Direction::Up), None);
        assert_eq!(to(1, Direction::Left), None);
        assert_eq!(to(4, Direction::Right), None);
        assert_eq!(to(9, Direction::Right), None);
    }

    #[test]
    fn focus_prefers_the_window_used_last() {
        let areas = opened(3).areas(screen(), GAP);
        assert_eq!(neighbour(&areas, &1, Direction::Right, &[3, 2, 1]), Some(2));
        assert_eq!(neighbour(&areas, &1, Direction::Right, &[2, 3, 1]), Some(3));
    }
}
