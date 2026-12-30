use serde::{Deserialize, Serialize};
use smithay::utils::{Logical, Point, Rectangle};
use std::cmp::Reverse;

pub type Area = Rectangle<i32, Logical>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

const HALF: f64 = 0.5;
const SMALLEST: f64 = 0.1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Split {
    SideBySide,
    Stacked,
}

impl Split {
    pub(crate) fn fitting(area: Area) -> Self {
        if area.size.w >= area.size.h {
            Self::SideBySide
        } else {
            Self::Stacked
        }
    }

    pub(crate) fn other(self) -> Self {
        match self {
            Self::SideBySide => Self::Stacked,
            Self::Stacked => Self::SideBySide,
        }
    }

    fn is_in_first_half(self, at: Point<i32, Logical>, area: Area) -> bool {
        match self {
            Self::SideBySide => at.x < area.loc.x + area.size.w / 2,
            Self::Stacked => at.y < area.loc.y + area.size.h / 2,
        }
    }

    pub(crate) fn length(self, area: Area) -> i32 {
        match self {
            Self::SideBySide => area.size.w,
            Self::Stacked => area.size.h,
        }
    }

    fn parts(self, share: f64, area: Area, gap: i32) -> [Area; 2] {
        let share = |length: i32| {
            #[allow(clippy::cast_possible_truncation)]
            let first = (f64::from(length - gap) * share) as i32;
            let first = first.max(1);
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
enum Node<T> {
    Leaf(T),
    Branch(Split, f64, Box<[Node<T>; 2]>),
}

#[derive(Clone, Copy, Debug)]
struct Step {
    child: usize,
    split: Split,
    share: f64,
    length: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Divider {
    path: Vec<usize>,
    share: f64,
    length: i32,
}

struct Beside<T> {
    split: Split,
    share: f64,
    child: usize,
    others: Vec<T>,
}

impl<T> Node<T> {
    fn mapped<U>(&self, to: &impl Fn(&T) -> Option<U>) -> Option<Node<U>> {
        match self {
            Self::Leaf(item) => to(item).map(Node::Leaf),
            Self::Branch(split, share, children) => {
                let [first, second] = &**children;
                match (first.mapped(to), second.mapped(to)) {
                    (Some(first), Some(second)) => {
                        Some(Node::Branch(*split, *share, Box::new([first, second])))
                    }
                    (first, second) => first.or(second),
                }
            }
        }
    }
}

impl<T: Clone + PartialEq> Node<T> {
    fn leaves(&self) -> Vec<T> {
        match self {
            Self::Leaf(item) => vec![item.clone()],
            Self::Branch(_, _, children) => children.iter().flat_map(Self::leaves).collect(),
        }
    }

    fn beside(&self, item: &T) -> Option<Beside<T>> {
        let Self::Branch(split, share, children) = self else {
            return None;
        };
        let is_item = |node: &Self| matches!(node, Self::Leaf(leaf) if leaf == item);
        match children.iter().position(is_item) {
            Some(child) => Some(Beside {
                split: *split,
                share: *share,
                child,
                others: children[1 - child].leaves(),
            }),
            None => children.iter().find_map(|child| child.beside(item)),
        }
    }

    fn smallest_with(&mut self, items: &[T]) -> &mut Self {
        let child = match self {
            Self::Leaf(_) => None,
            Self::Branch(_, _, children) => children.iter().position(|child| {
                let own = child.leaves();
                items.iter().all(|item| own.contains(item))
            }),
        };
        match (child, self) {
            (Some(child), Self::Branch(_, _, children)) => children[child].smallest_with(items),
            (_, node) => node,
        }
    }

    fn last(&self) -> &T {
        match self {
            Self::Leaf(item) => item,
            Self::Branch(_, _, children) => children[1].last(),
        }
    }

    fn collect(&self, area: Area, gap: i32, areas: &mut Vec<(T, Area)>) {
        match self {
            Self::Leaf(item) => areas.push((item.clone(), area)),
            Self::Branch(split, share, children) => {
                for (child, area) in children.iter().zip(split.parts(*share, area, gap)) {
                    child.collect(area, gap, areas);
                }
            }
        }
    }

    fn divide(&mut self, target: &T, item: &T, split: Split) {
        match self {
            Self::Leaf(leaf) if leaf == target => {
                let children = [Self::Leaf(leaf.clone()), Self::Leaf(item.clone())];
                *self = Self::Branch(split, HALF, Box::new(children));
            }
            Self::Leaf(_) => {}
            Self::Branch(_, _, children) => {
                for child in children.iter_mut() {
                    child.divide(target, item, split);
                }
            }
        }
    }

    fn exchange(&mut self, one: &T, other: &T) {
        match self {
            Self::Leaf(leaf) if leaf == one => leaf.clone_from(other),
            Self::Leaf(leaf) if leaf == other => leaf.clone_from(one),
            Self::Leaf(_) => {}
            Self::Branch(_, _, children) => {
                for child in children.iter_mut() {
                    child.exchange(one, other);
                }
            }
        }
    }

    fn find(&self, item: &T, area: Area, gap: i32, steps: &mut Vec<Step>) -> bool {
        let (split, share, children) = match self {
            Self::Leaf(leaf) => return leaf == item,
            Self::Branch(split, share, children) => (*split, *share, children),
        };
        let parts = split.parts(share, area, gap);
        for (child, (node, part)) in children.iter().zip(parts).enumerate() {
            steps.push(Step {
                child,
                split,
                share,
                length: split.length(area) - gap,
            });
            if node.find(item, part, gap, steps) {
                return true;
            }
            steps.pop();
        }
        false
    }

    fn at(&mut self, path: &[usize]) -> Option<&mut Self> {
        let Some((child, rest)) = path.split_first() else {
            return Some(self);
        };
        match self {
            Self::Leaf(_) => None,
            Self::Branch(_, _, children) => children.get_mut(*child)?.at(rest),
        }
    }

    fn without(self, item: &T) -> Option<Self> {
        match self {
            Self::Leaf(leaf) => (leaf != *item).then_some(Self::Leaf(leaf)),
            Self::Branch(split, share, children) => {
                let [first, second] = *children;
                match (first.without(item), second.without(item)) {
                    (Some(first), Some(second)) => {
                        Some(Self::Branch(split, share, Box::new([first, second])))
                    }
                    (first, second) => first.or(second),
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tree<T> {
    root: Option<Node<T>>,
}

impl<T> Default for Tree<T> {
    fn default() -> Self {
        Self { root: None }
    }
}

impl<T> Tree<T> {
    pub fn mapped<U>(&self, to: impl Fn(&T) -> Option<U>) -> Tree<U> {
        Tree {
            root: self.root.as_ref().and_then(|root| root.mapped(&to)),
        }
    }
}

impl<T: Clone + PartialEq> Tree<T> {
    pub fn graft(&mut self, item: &T, wanted: &Self) -> bool {
        let Some(root) = &mut self.root else {
            self.root = Some(Node::Leaf(item.clone()));
            return true;
        };
        let Some(mut beside) = wanted.root.as_ref().and_then(|root| root.beside(item)) else {
            return false;
        };
        let known = root.leaves();
        beside.others.retain(|other| known.contains(other));
        if beside.others.is_empty() {
            return false;
        }
        let node = root.smallest_with(&beside.others);
        let own = Node::Leaf(item.clone());
        let old = std::mem::replace(node, own.clone());
        let children = if beside.child == 0 {
            [own, old]
        } else {
            [old, own]
        };
        *node = Node::Branch(beside.split, beside.share, Box::new(children));
        true
    }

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

    pub fn items(&self) -> Vec<T> {
        self.root.as_ref().map(Node::leaves).unwrap_or_default()
    }

    pub fn has(&self, item: &T) -> bool {
        self.items().contains(item)
    }

    pub fn swap(&mut self, one: &T, other: &T) {
        if let Some(root) = &mut self.root {
            root.exchange(one, other);
        }
    }

    pub fn drop_on(&mut self, item: &T, target: &T, at: Point<i32, Logical>, area: Area, gap: i32) {
        let Some(root) = &self.root else {
            return;
        };
        if item == target || !root.leaves().contains(target) {
            return;
        }
        let beside = root.beside(item);
        if beside.is_some_and(|beside| beside.others == [target.clone()]) {
            self.swap(item, target);
            return;
        }
        self.remove(item);
        let areas = self.areas(area, gap);
        let own = areas.iter().find(|(known, _)| known == target);
        if let (Some((_, own)), Some(root)) = (own, &mut self.root) {
            let split = Split::fitting(*own);
            root.divide(target, item, split);
            if split.is_in_first_half(at, *own) {
                root.exchange(item, target);
            }
        }
    }

    pub(crate) fn put_beside(&mut self, item: &T, target: &T, split: Split, is_first: bool) {
        if let Some(root) = &mut self.root {
            root.divide(target, item, split);
            if is_first {
                root.exchange(item, target);
            }
        }
    }

    fn steps(&self, item: &T, area: Area, gap: i32) -> Option<Vec<Step>> {
        let mut steps = Vec::new();
        let root = self.root.as_ref()?;
        root.find(item, area, gap, &mut steps).then_some(steps)
    }

    pub fn divider(
        &self,
        item: &T,
        split: Split,
        side: i32,
        area: Area,
        gap: i32,
    ) -> Option<Divider> {
        let child = match side {
            1.. => 0,
            0 => return None,
            _ => 1,
        };
        let steps = self.steps(item, area, gap)?;
        let at = steps
            .iter()
            .rposition(|step| step.split == split && step.child == child)?;
        Some(Divider {
            path: steps[..at].iter().map(|step| step.child).collect(),
            share: steps[at].share,
            length: steps[at].length,
        })
    }

    pub fn move_divider(&mut self, divider: &Divider, by: i32) {
        let root = self.root.as_mut();
        if let Some(Node::Branch(_, share, _)) = root.and_then(|root| root.at(&divider.path)) {
            let moved = f64::from(by) / f64::from(divider.length.max(1));
            *share = (divider.share + moved).clamp(SMALLEST, 1.0 - SMALLEST);
        }
    }

    pub fn turn(&mut self, item: &T) {
        let Some(mut steps) = self.steps(item, Area::default(), 0) else {
            return;
        };
        steps.pop();
        let path: Vec<usize> = steps.iter().map(|step| step.child).collect();
        let root = self.root.as_mut();
        if let Some(Node::Branch(split, _, _)) = root.and_then(|root| root.at(&path)) {
            *split = split.other();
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
    fn a_dropped_window_splits_the_one_below_it() {
        let dropped = |item: u32, target: u32, at: (i32, i32)| {
            let mut tree = opened(4);
            tree.drop_on(&item, &target, at.into(), screen(), GAP);
            let mut areas = tree.areas(screen(), GAP);
            areas.sort_by_key(|(item, _)| *item);
            areas.into_iter().map(|(_, area)| area).collect::<Vec<_>>()
        };
        let [top, bottom] = [area(0, 0, 500, 300), area(0, 310, 500, 300)];
        let [above, below] = [area(510, 0, 500, 300), area(510, 310, 500, 300)];
        assert_eq!(dropped(3, 1, (400, 400)), [top, above, bottom, below]);
        assert_eq!(dropped(3, 1, (400, 200)), [bottom, above, top, below]);
        assert_eq!(dropped(4, 1, (10, 600)), [top, above, below, bottom]);
        let before = opened(4).areas(screen(), GAP);
        let before: Vec<Area> = before.into_iter().map(|(_, area)| area).collect();
        let [first, second, third, fourth] = before[..] else {
            panic!("{before:?}");
        };
        assert_eq!(dropped(3, 4, (900, 400)), [first, second, fourth, third]);
        assert_eq!(dropped(4, 3, (520, 400)), [first, second, fourth, third]);
        assert_eq!(dropped(3, 3, (520, 400)), before);
        assert_eq!(dropped(3, 9, (520, 400)), before);
        let [left, right] = [area(510, 0, 245, 300), area(765, 0, 245, 300)];
        assert_eq!(dropped(3, 2, (600, 100)), [first, right, left, below]);
        assert_eq!(dropped(3, 2, (900, 100)), [first, left, right, below]);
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
    fn dividers_move_and_stay_when_other_windows_close() {
        let mut tree = opened(4);
        let find = |tree: &Tree<u32>, item: u32, split, side| {
            tree.divider(&item, split, side, screen(), GAP)
        };
        let right_of_three = find(&tree, 3, Split::SideBySide, 1).unwrap();
        assert_eq!(
            Some(&right_of_three),
            find(&tree, 4, Split::SideBySide, -1).as_ref()
        );
        let left_of_three = find(&tree, 3, Split::SideBySide, -1).unwrap();
        assert_eq!(find(&tree, 1, Split::SideBySide, -1), None);
        assert_eq!(find(&tree, 1, Split::Stacked, 1), None);
        tree.move_divider(&left_of_three, 100);
        tree.move_divider(&left_of_three, 50);
        assert_eq!(tree.areas(screen(), GAP)[0], (1, area(0, 0, 550, 610)));
        assert_eq!(tree.areas(screen(), GAP)[1], (2, area(560, 0, 450, 300)));
        tree.move_divider(&left_of_three, 5000);
        assert_eq!(tree.areas(screen(), GAP)[0], (1, area(0, 0, 900, 610)));
        tree.move_divider(&left_of_three, 100);
        tree.remove(&4);
        assert_eq!(tree.areas(screen(), GAP)[0], (1, area(0, 0, 600, 610)));
        tree.move_divider(&right_of_three, 10);
    }

    #[test]
    fn the_split_of_two_windows_turns() {
        let mut tree = opened(3);
        tree.turn(&3);
        assert_eq!(
            tree.areas(screen(), GAP),
            [
                (1, area(0, 0, 500, 610)),
                (2, area(510, 0, 245, 610)),
                (3, area(765, 0, 245, 610)),
            ]
        );
        tree.turn(&1);
        assert_eq!(tree.areas(screen(), GAP)[0], (1, area(0, 0, 1010, 300)));
        let mut one = opened(1);
        one.turn(&1);
        assert_eq!(one.areas(screen(), GAP), [(1, screen())]);
    }

    #[test]
    fn removing_an_unknown_window_changes_nothing() {
        let mut tree = opened(3);
        tree.remove(&9);
        assert_eq!(tree.areas(screen(), GAP), opened(3).areas(screen(), GAP));
    }

    #[test]
    fn uneven_lengths_are_used_fully() {
        let [first, second] = Split::SideBySide.parts(HALF, area(0, 0, 1000, 500), 11);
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

    fn arranged() -> Tree<u32> {
        let mut tree = opened(5);
        tree.swap(&1, &4);
        tree.turn(&3);
        let divider = tree.divider(&4, Split::SideBySide, 1, screen(), GAP);
        tree.move_divider(&divider.unwrap(), 130);
        tree
    }

    fn orders(items: &[u32]) -> Vec<Vec<u32>> {
        let [first, rest @ ..] = items else {
            return vec![Vec::new()];
        };
        let mut all = Vec::new();
        for order in orders(rest) {
            for at in 0..=order.len() {
                let mut order = order.clone();
                order.insert(at, *first);
                all.push(order);
            }
        }
        all
    }

    #[test]
    fn a_tree_grows_back_in_any_order() {
        let wanted = arranged();
        let items: Vec<u32> = wanted
            .areas(screen(), GAP)
            .iter()
            .map(|(item, _)| *item)
            .collect();
        assert_eq!(items.len(), 5);
        for order in orders(&items) {
            let mut tree = Tree::default();
            for (at, item) in order.iter().enumerate() {
                let here = &order[..=at];
                let shape = wanted.mapped(|item| here.contains(item).then_some(*item));
                assert!(tree.graft(item, &shape), "{item} in {order:?}");
                assert_eq!(tree, shape, "{order:?}");
            }
            assert_eq!(tree, wanted);
        }
    }

    #[test]
    fn a_tree_grows_back_around_new_items() {
        let wanted = arranged();
        let mut tree: Tree<u32> = Tree::default();
        tree.insert(&9, None, screen(), GAP);
        let only = wanted.mapped(|item| (*item == 2).then_some(2));
        assert!(!tree.graft(&2, &only));
        tree.insert(&2, None, screen(), GAP);
        let both = wanted.mapped(|item| (*item == 2 || *item == 3).then_some(*item));
        assert!(tree.graft(&3, &both));
        let mut items: Vec<u32> = tree
            .areas(screen(), GAP)
            .iter()
            .map(|(item, _)| *item)
            .collect();
        items.sort_unstable();
        assert_eq!(items, [2, 3, 9]);
    }

    #[test]
    fn a_tree_survives_being_written() {
        let wanted = arranged();
        let written = serde_json::to_string(&wanted).unwrap();
        assert_eq!(serde_json::from_str::<Tree<u32>>(&written).unwrap(), wanted);
    }
}
