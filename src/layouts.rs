use crate::tree::{Area, Direction, Divider, Split, Tree};
use serde::{Deserialize, Serialize};
use smithay::utils::{Logical, Point};

const HALF: f64 = 0.5;
const SMALLEST: f64 = 0.1;
const LARGEST: f64 = 0.9;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Layout {
    #[default]
    Split,
    Main,
    Centre,
    Columns,
    Rows,
    Grid,
    Scroll,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Way {
    #[default]
    Tiled,
    Tabbed,
    Stacked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Main,
    Beside(usize),
    Own(usize),
}

#[derive(Clone, Debug, PartialEq)]
enum Grip {
    Tree(Divider),
    Share {
        part: Part,
        shares: Vec<f64>,
        length: i32,
        way: f64,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Handle(Grip);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tiles<T> {
    pub tree: Tree<T>,
    pub way: Way,
    pub layout: Layout,
    is_turned: bool,
    main: f64,
    shares: Vec<(T, f64)>,
    shown: Option<T>,
}

impl Layout {
    pub const ALL: [(Self, &'static str, &'static str); 7] = [
        (
            Self::Split,
            "split",
            "Split: a new window halves the one with focus",
        ),
        (
            Self::Main,
            "main",
            "Main: one large window, the others beside it",
        ),
        (
            Self::Centre,
            "centre",
            "Centre: the large window is in the middle",
        ),
        (
            Self::Columns,
            "columns",
            "Columns: all windows side by side",
        ),
        (Self::Rows, "rows", "Rows: all windows on top of each other"),
        (Self::Grid, "grid", "Grid: cells of the same size"),
        (
            Self::Scroll,
            "scroll",
            "Scroll: columns that go on past the screen",
        ),
    ];

    pub fn name(self) -> &'static str {
        let own = Self::ALL.iter().find(|(known, ..)| *known == self);
        own.map_or("split", |(_, name, _)| name)
    }

    pub fn named(name: &str) -> Option<Self> {
        let mut all = Self::ALL.iter();
        all.find(|(_, known, _)| *known == name)
            .map(|(layout, ..)| *layout)
    }

    pub fn beside(self, by: isize) -> Self {
        let count = Self::ALL.len();
        let own = Self::ALL.iter().position(|(known, ..)| *known == self);
        let next = own
            .unwrap_or_default()
            .cast_signed()
            .wrapping_add(by)
            .rem_euclid(count.cast_signed());
        Self::ALL[next.unsigned_abs()].0
    }
}

impl Way {
    pub const ALL: [(Self, &'static str, &'static str); 3] = [
        (Self::Tiled, "tiled", "Tiled: windows side by side"),
        (
            Self::Tabbed,
            "tabbed",
            "Tabbed: one window below a row of tabs",
        ),
        (
            Self::Stacked,
            "stacked",
            "Stacked: windows with title bars that overlap",
        ),
    ];

    pub fn name(self) -> &'static str {
        let own = Self::ALL.iter().find(|(known, ..)| *known == self);
        own.map_or("tiled", |(_, name, _)| name)
    }

    pub fn named(name: &str) -> Option<Self> {
        let mut all = Self::ALL.iter();
        all.find(|(_, known, _)| *known == name)
            .map(|(way, ..)| *way)
    }
}

impl<T> Default for Tiles<T> {
    fn default() -> Self {
        Self::new(Way::default(), Layout::default())
    }
}

impl<T> Tiles<T> {
    pub fn new(way: Way, layout: Layout) -> Self {
        Self {
            tree: Tree::default(),
            way,
            layout,
            is_turned: false,
            main: HALF,
            shares: Vec::new(),
            shown: None,
        }
    }

    pub fn mapped<U>(&self, to: impl Fn(&T) -> Option<U>) -> Tiles<U> {
        let shares = self.shares.iter();
        Tiles {
            tree: self.tree.mapped(&to),
            way: self.way,
            layout: self.layout,
            is_turned: self.is_turned,
            main: self.main,
            shares: shares
                .filter_map(|(item, share)| Some((to(item)?, *share)))
                .collect(),
            shown: self.shown.as_ref().and_then(to),
        }
    }
}

#[allow(clippy::cast_possible_truncation)]
fn cut(area: Area, split: Split, shares: &[f64], gap: i32) -> Vec<Area> {
    let count = i32::try_from(shares.len()).unwrap_or(i32::MAX).max(1);
    let (start, whole) = match split {
        Split::SideBySide => (area.loc.x, area.size.w),
        Split::Stacked => (area.loc.y, area.size.h),
    };
    let room = f64::from((whole - gap * (count - 1)).max(count));
    let all: f64 = shares.iter().sum();
    let mut before = 0.0;
    let mut parts = Vec::with_capacity(shares.len());
    for (at, share) in (0..count).zip(shares) {
        let from = (room * before / all).round() as i32;
        before += share;
        let to = (room * before / all).round() as i32;
        let place = start + from + gap * at;
        let length = (to - from).max(1);
        parts.push(match split {
            Split::SideBySide => {
                Area::new((place, area.loc.y).into(), (length, area.size.h).into())
            }
            Split::Stacked => Area::new((area.loc.x, place).into(), (area.size.w, length).into()),
        });
    }
    parts
}

fn columns_for(count: usize, area: Area) -> usize {
    let shape = |columns: usize| {
        let rows = count.div_ceil(columns);
        let (columns, rows) = (columns as f64, rows as f64);
        let cell = (f64::from(area.size.w) / columns) / (f64::from(area.size.h.max(1)) / rows);
        (cell.ln() - WIDE.ln()).abs()
    };
    (1..=count)
        .min_by(|one, other| shape(*one).total_cmp(&shape(*other)))
        .unwrap_or(1)
}

const WIDE: f64 = 1.4;

impl<T: Clone + PartialEq> Tiles<T> {
    pub fn order(&self) -> Vec<T> {
        self.tree.items()
    }

    fn share(&self, item: &T) -> f64 {
        let mut known = self.shares.iter();
        let own = known.find(|(own, _)| own == item);
        own.map_or(self.usual_share(), |(_, share)| *share)
    }

    fn usual_share(&self) -> f64 {
        if self.layout == Layout::Scroll {
            HALF
        } else {
            1.0
        }
    }

    fn set_share(&mut self, item: &T, share: f64) {
        match self.shares.iter_mut().find(|(own, _)| own == item) {
            Some((_, own)) => *own = share,
            None => self.shares.push((item.clone(), share)),
        }
    }

    fn shares(&self, items: &[T]) -> Vec<f64> {
        items.iter().map(|item| self.share(item)).collect()
    }

    fn lines(&self, split: Split, items: &[T], area: Area, gap: i32) -> Vec<(T, Area)> {
        let parts = cut(area, split, &self.shares(items), gap);
        items.iter().cloned().zip(parts).collect()
    }

    fn across(&self) -> Split {
        if self.is_turned {
            Split::Stacked
        } else {
            Split::SideBySide
        }
    }

    fn main_areas(&self, items: &[T], area: Area, gap: i32) -> Vec<(T, Area)> {
        let Some((first, rest)) = items.split_first() else {
            return Vec::new();
        };
        if rest.is_empty() {
            return vec![(first.clone(), area)];
        }
        let split = self.across();
        let parts = cut(area, split, &[self.main, 1.0 - self.main], gap);
        let mut areas = vec![(first.clone(), parts[0])];
        areas.extend(self.lines(split.other(), rest, parts[1], gap));
        areas
    }

    fn sides(rest: &[T]) -> [Vec<T>; 2] {
        let side = |wanted: usize| {
            let own = rest.iter().enumerate();
            own.filter(|(at, _)| at % 2 == wanted)
                .map(|(_, item)| item.clone())
                .collect()
        };
        [side(1), side(0)]
    }

    fn centre_areas(&self, items: &[T], area: Area, gap: i32) -> Vec<(T, Area)> {
        if items.len() < 3 {
            return self.main_areas(items, area, gap);
        }
        let split = self.across();
        let beside = (1.0 - self.main) / 2.0;
        let parts = cut(area, split, &[beside, self.main, beside], gap);
        let [before, after] = Self::sides(&items[1..]);
        let mut areas = vec![(items[0].clone(), parts[1])];
        areas.extend(self.lines(split.other(), &before, parts[0], gap));
        areas.extend(self.lines(split.other(), &after, parts[2], gap));
        areas
    }

    fn grid_areas(items: &[T], area: Area, gap: i32) -> Vec<(T, Area)> {
        let columns = columns_for(items.len(), area);
        let rows: Vec<&[T]> = items.chunks(columns).collect();
        let heights = cut(area, Split::Stacked, &vec![1.0; rows.len()], gap);
        let row = |(items, area): (&[T], Area)| {
            let cells = cut(area, Split::SideBySide, &vec![1.0; items.len()], gap);
            items.iter().cloned().zip(cells).collect::<Vec<_>>()
        };
        rows.into_iter().zip(heights).flat_map(row).collect()
    }

    #[allow(clippy::cast_possible_truncation)]
    fn width(&self, item: &T, area: Area, gap: i32) -> i32 {
        let share = self.share(item).clamp(SMALLEST, 1.0);
        ((f64::from(area.size.w + gap) * share).round() as i32 - gap).max(1)
    }

    fn scroll_areas(&self, items: &[T], area: Area, gap: i32) -> Vec<(T, Area)> {
        let mut at = 0;
        let mut strip: Vec<(T, i32, i32)> = Vec::new();
        for item in items {
            let width = self.width(item, area, gap);
            strip.push((item.clone(), at, width));
            at += width + gap;
        }
        let whole = at - gap;
        let shown = self.shown.as_ref();
        let own = strip.iter().find(|(item, ..)| Some(item) == shown);
        let (start, width) = own
            .or(strip.first())
            .map_or((0, 0), |(_, at, width)| (*at, *width));
        let middle = start - (area.size.w - width) / 2;
        let offset = if whole <= area.size.w {
            (whole - area.size.w) / 2
        } else {
            middle.clamp(0, whole - area.size.w)
        };
        let place = |(item, at, width): (T, i32, i32)| {
            let loc = (area.loc.x + at - offset, area.loc.y).into();
            (item, Area::new(loc, (width, area.size.h).into()))
        };
        strip.into_iter().map(place).collect()
    }

    pub fn areas(&self, area: Area, gap: i32) -> Vec<(T, Area)> {
        let items = || self.order();
        if self.way == Way::Tabbed {
            return items().into_iter().map(|item| (item, area)).collect();
        }
        match self.layout {
            Layout::Split => self.tree.areas(area, gap),
            Layout::Main => self.main_areas(&items(), area, gap),
            Layout::Centre => self.centre_areas(&items(), area, gap),
            Layout::Columns => self.lines(Split::SideBySide, &items(), area, gap),
            Layout::Rows => self.lines(Split::Stacked, &items(), area, gap),
            Layout::Grid => Self::grid_areas(&items(), area, gap),
            Layout::Scroll => self.scroll_areas(&items(), area, gap),
        }
    }

    pub fn shows(&self, item: &T) -> bool {
        if self.way != Way::Tabbed {
            return true;
        }
        let order = self.order();
        let known = self.shown.as_ref().filter(|shown| order.contains(shown));
        known.or(order.last()) == Some(item)
    }

    pub fn follow(&mut self, item: &T) -> bool {
        if self.shown.as_ref() == Some(item) || !self.tree.has(item) {
            return false;
        }
        self.shown = Some(item.clone());
        self.is_strip()
    }

    pub fn is_strip(&self) -> bool {
        match self.way {
            Way::Tiled => self.layout == Layout::Scroll,
            Way::Tabbed => true,
            Way::Stacked => false,
        }
    }

    pub fn beside(&self, item: &T, by: isize) -> Option<T> {
        let order = self.order();
        let own = order.iter().position(|known| known == item)?;
        order.get(own.checked_add_signed(by)?).cloned()
    }

    pub fn insert(&mut self, item: &T, beside: Option<&T>, area: Area, gap: i32) {
        self.tree.insert(item, beside, area, gap);
    }

    pub fn swap(&mut self, one: &T, other: &T) {
        self.tree.swap(one, other);
    }

    pub fn replace(&mut self, old: &T, new: &T) {
        self.tree.swap(old, new);
        for (item, _) in &mut self.shares {
            if item == old {
                item.clone_from(new);
            }
        }
        if self.shown.as_ref() == Some(old) {
            self.shown = Some(new.clone());
        }
    }

    pub fn drop_on(&mut self, item: &T, target: &T, at: Point<i32, Logical>, area: Area, gap: i32) {
        if self.layout == Layout::Split {
            self.tree.drop_on(item, target, at, area, gap);
        } else if self.tree.has(item) {
            self.tree.swap(item, target);
        } else {
            self.tree.insert(item, Some(target), area, gap);
        }
    }

    pub fn enter(
        &mut self,
        item: &T,
        direction: Direction,
        from: Point<i32, Logical>,
        area: Area,
        gap: i32,
    ) {
        let mut others = self.clone();
        others.tree.remove(item);
        let places = others.areas(area, gap);
        let far = |own: Area| match direction {
            Direction::Right => own.loc.x - area.loc.x,
            Direction::Left => area.loc.x + area.size.w - own.loc.x - own.size.w,
            Direction::Down => own.loc.y - area.loc.y,
            Direction::Up => area.loc.y + area.size.h - own.loc.y - own.size.h,
        };
        let aside = |own: Area| match direction {
            Direction::Left | Direction::Right => (own.loc.y + own.size.h / 2 - from.y).abs(),
            Direction::Up | Direction::Down => (own.loc.x + own.size.w / 2 - from.x).abs(),
        };
        let is_first = matches!(direction, Direction::Right | Direction::Down);
        let tried = places.iter().flat_map(|(target, place)| {
            [true, false].map(|is_before| {
                let mut tried = others.clone();
                let split = Split::fitting(*place);
                tried.tree.put_beside(item, target, split, is_before);
                tried.shown = Some(item.clone());
                let order = tried.order();
                let at = order.iter().position(|known| known == item).unwrap_or(0);
                let at = if is_first { at } else { order.len() - at };
                let own = tried.areas(area, gap);
                let own = own.into_iter().find(|(known, _)| known == item);
                let score = own.map(|(_, own)| (far(own), aside(own), at));
                (score, tried)
            })
        });
        let best = tried
            .filter(|(score, _)| score.is_some())
            .min_by_key(|(score, _)| *score);
        if let Some((_, best)) = best {
            *self = best;
        }
    }

    pub fn remove(&mut self, item: &T) {
        self.tree.remove(item);
        self.shares.retain(|(own, _)| own != item);
        self.shown.take_if(|shown| shown == item);
    }

    pub fn turn(&mut self, item: &T) {
        match self.layout {
            Layout::Split => self.tree.turn(item),
            Layout::Main | Layout::Centre => self.is_turned = !self.is_turned,
            Layout::Columns => self.layout = Layout::Rows,
            Layout::Rows => self.layout = Layout::Columns,
            Layout::Grid | Layout::Scroll => {}
        }
    }

    pub fn change_layout(&mut self, layout: Layout) {
        if (self.layout == Layout::Scroll) != (layout == Layout::Scroll) {
            self.shares.clear();
        }
        self.layout = layout;
    }

    pub fn takes_shape_of<U>(&mut self, other: &Tiles<U>) {
        self.way = other.way;
        self.layout = other.layout;
        self.is_turned = other.is_turned;
        self.main = other.main;
    }

    pub fn graft(&mut self, item: &T, wanted: &Self) -> bool {
        if !self.tree.graft(item, &wanted.tree) {
            return false;
        }
        if let Some((_, share)) = wanted.shares.iter().find(|(own, _)| own == item) {
            self.set_share(item, *share);
        }
        if wanted.shown.as_ref() == Some(item) {
            self.shown = Some(item.clone());
        }
        true
    }

    fn beside_grip(
        items: &[T],
        shares: Vec<f64>,
        item: &T,
        side: i32,
    ) -> Option<(usize, Vec<f64>)> {
        let own = items.iter().position(|known| known == item)?;
        let first = if side > 0 { own } else { own.checked_sub(1)? };
        (first + 1 < items.len()).then_some((first, shares))
    }

    fn line_grip(&self, items: &[T], item: &T, side: i32, whole: i32, gap: i32) -> Option<Grip> {
        let (first, shares) = Self::beside_grip(items, self.shares(items), item, side)?;
        let gaps = gap * i32::try_from(items.len()).unwrap_or(1).saturating_sub(1);
        Some(Grip::Share {
            part: Part::Beside(
                self.order()
                    .iter()
                    .position(|known| *known == items[first])?,
            ),
            shares: vec![shares.iter().sum(), shares[first], shares[first + 1]],
            length: whole - gaps,
            way: 1.0,
        })
    }

    fn main_grip(&self, length: i32, way: f64) -> Grip {
        Grip::Share {
            part: Part::Main,
            shares: vec![self.main],
            length,
            way,
        }
    }

    pub fn divider(
        &self,
        item: &T,
        split: Split,
        side: i32,
        area: Area,
        gap: i32,
    ) -> Option<Handle> {
        if side == 0 || self.way != Way::Tiled {
            return None;
        }
        let items = self.order();
        let across = self.across();
        let length = |split: Split| split.length(area);
        let is_first = items.first() == Some(item);
        let grip = match self.layout {
            Layout::Split => {
                let divider = self.tree.divider(item, split, side, area, gap);
                Some(Grip::Tree(divider?))
            }
            Layout::Columns if split == Split::SideBySide => {
                self.line_grip(&items, item, side, length(split), gap)
            }
            Layout::Rows if split == Split::Stacked => {
                self.line_grip(&items, item, side, length(split), gap)
            }
            Layout::Main | Layout::Centre if items.len() < 2 => None,
            Layout::Centre if items.len() > 2 && split == across => {
                let sides = Self::sides(&items[1..]);
                let is_before = sides[0].contains(item);
                let is_inner = is_first || (is_before == (side > 0));
                let way = if is_first == (side > 0) { 2.0 } else { -2.0 };
                is_inner.then(|| self.main_grip(length(split) - 2 * gap, way))
            }
            Layout::Main | Layout::Centre if split == across => {
                (is_first == (side > 0)).then(|| self.main_grip(length(split) - gap, 1.0))
            }
            Layout::Centre if items.len() > 2 && !is_first => {
                let sides = Self::sides(&items[1..]);
                let own = sides.iter().find(|own| own.contains(item))?;
                self.line_grip(own, item, side, length(split), gap)
            }
            Layout::Main | Layout::Centre if !is_first => {
                self.line_grip(&items[1..], item, side, length(split), gap)
            }
            Layout::Scroll if split == Split::SideBySide => {
                let own = items.iter().position(|known| known == item)?;
                Some(Grip::Share {
                    part: Part::Own(own),
                    shares: vec![self.share(item).clamp(SMALLEST, 1.0)],
                    length: length(split) + gap,
                    way: f64::from(side.signum()),
                })
            }
            _ => None,
        };
        grip.map(Handle)
    }

    pub fn move_divider(&mut self, Handle(grip): &Handle, by: i32) {
        let (part, shares, length, way) = match grip {
            Grip::Tree(divider) => return self.tree.move_divider(divider, by),
            Grip::Share {
                part,
                shares,
                length,
                way,
            } => (*part, shares, *length, *way),
        };
        let moved = f64::from(by) * way / f64::from(length.max(1));
        let order = self.order();
        match (part, shares.as_slice()) {
            (Part::Main, [main]) => self.main = (main + moved).clamp(SMALLEST, LARGEST),
            (Part::Own(at), [own]) => {
                if let Some(item) = order.get(at) {
                    self.set_share(item, (own + moved).clamp(SMALLEST, 1.0));
                }
            }
            (Part::Beside(at), [all, first, second]) => {
                let both = first + second;
                let least = (all * SMALLEST).min(both / 2.0);
                let first = (first + moved * all).clamp(least, both - least);
                let own = order.get(at).cloned();
                let next = own.as_ref().and_then(|own| self.next_in_line(own));
                if let (Some(own), Some(next)) = (own, next) {
                    self.set_share(&own, first);
                    self.set_share(&next, both - first);
                }
            }
            _ => {}
        }
    }

    fn next_in_line(&self, item: &T) -> Option<T> {
        let items = self.order();
        let line = match self.layout {
            Layout::Main => items[1..].to_vec(),
            Layout::Centre if items.len() > 2 => {
                let mut sides = Self::sides(&items[1..]).into_iter();
                sides.find(|own| own.contains(item))?
            }
            Layout::Centre => items[1..].to_vec(),
            _ => items,
        };
        let own = line.iter().position(|known| known == item)?;
        line.get(own + 1).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAP: i32 = 10;

    fn screen() -> Area {
        area(0, 0, 1010, 610)
    }

    fn area(x: i32, y: i32, w: i32, h: i32) -> Area {
        Area::new((x, y).into(), (w, h).into())
    }

    fn opened(layout: Layout, count: u32) -> Tiles<u32> {
        let mut tiles = Tiles::new(Way::Tiled, layout);
        for item in 1..=count {
            tiles.insert(&item, Some(&(item - 1)), screen(), GAP);
        }
        tiles
    }

    fn of(tiles: &Tiles<u32>, item: u32) -> Area {
        let areas = tiles.areas(screen(), GAP);
        areas.iter().find(|(own, _)| *own == item).unwrap().1
    }

    #[test]
    fn one_window_fills_every_layout_but_scroll() {
        for (layout, name, _) in Layout::ALL {
            let wanted = if layout == Layout::Scroll {
                area(255, 0, 500, 610)
            } else {
                screen()
            };
            assert_eq!(of(&opened(layout, 1), 1), wanted, "{name}");
            assert_eq!(Layout::named(name), Some(layout));
        }
    }

    #[test]
    fn windows_never_overlap_and_stay_inside() {
        for (layout, name, _) in Layout::ALL {
            if layout == Layout::Scroll {
                continue;
            }
            for count in 2..=9 {
                let areas = opened(layout, count).areas(screen(), GAP);
                assert_eq!(areas.len(), count as usize, "{name}");
                for (at, (one, own)) in areas.iter().enumerate() {
                    assert!(screen().contains_rect(*own), "{name} {one} {own:?}");
                    let others = areas[at + 1..].iter();
                    let mut hit = others.filter(|(_, other)| other.overlaps(*own));
                    assert_eq!(hit.next(), None, "{name} {count} {one}");
                }
            }
        }
    }

    #[test]
    fn the_main_window_is_large_and_turns() {
        let mut tiles = opened(Layout::Main, 3);
        assert_eq!(of(&tiles, 1), area(0, 0, 500, 610));
        assert_eq!(of(&tiles, 2), area(510, 0, 500, 300));
        assert_eq!(of(&tiles, 3), area(510, 310, 500, 300));
        tiles.turn(&1);
        assert_eq!(of(&tiles, 1), area(0, 0, 1010, 300));
        assert_eq!(of(&tiles, 3), area(510, 310, 500, 300));
    }

    #[test]
    fn the_centre_window_has_others_on_both_sides() {
        let tiles = opened(Layout::Centre, 4);
        let (middle, right, left) = (of(&tiles, 1), of(&tiles, 2), of(&tiles, 3));
        assert!(left.loc.x < middle.loc.x && middle.loc.x < right.loc.x);
        assert!((left.size.w - right.size.w).abs() < 2);
        assert_eq!(of(&tiles, 4).loc.x, right.loc.x);
    }

    #[test]
    fn the_grid_has_cells_and_a_wider_last_row() {
        let tiles = opened(Layout::Grid, 4);
        assert_eq!(of(&tiles, 1), area(0, 0, 500, 300));
        assert_eq!(of(&tiles, 4), area(510, 310, 500, 300));
        let five = opened(Layout::Grid, 5);
        assert!(of(&five, 5).size.w > of(&five, 1).size.w);
    }

    #[test]
    fn the_strip_follows_the_shown_window() {
        let mut tiles = opened(Layout::Scroll, 4);
        assert!(tiles.follow(&1));
        assert_eq!(of(&tiles, 1), area(0, 0, 500, 610));
        assert_eq!(of(&tiles, 2).loc.x, 510);
        assert!(tiles.follow(&3) && !tiles.follow(&3));
        assert_eq!(of(&tiles, 3).loc.x, 255);
        tiles.follow(&4);
        assert_eq!(of(&tiles, 4).loc.x, 510);
        assert_eq!(of(&tiles, 1).loc.x, -1020);
    }

    #[test]
    fn only_one_window_shows_with_tabs() {
        let mut tiles = opened(Layout::Main, 3);
        assert!(tiles.shows(&1) && tiles.shows(&3));
        tiles.way = Way::Tabbed;
        assert_eq!(of(&tiles, 1), screen());
        assert_eq!(of(&tiles, 2), screen());
        assert_eq!(tiles.divider(&1, Split::SideBySide, 1, screen(), GAP), None);
        assert!(tiles.shows(&3) && !tiles.shows(&1));
        assert!(tiles.follow(&1));
        assert!(tiles.shows(&1) && !tiles.shows(&3));
        tiles.remove(&1);
        assert!(tiles.shows(&3));
        assert_eq!(tiles.beside(&2, 1), Some(3));
        assert_eq!(tiles.beside(&3, 1), None);
    }

    fn dragged(
        layout: Layout,
        count: u32,
        item: u32,
        split: Split,
        side: i32,
        by: i32,
    ) -> Tiles<u32> {
        let mut tiles = opened(layout, count);
        let handle = tiles.divider(&item, split, side, screen(), GAP).unwrap();
        tiles.move_divider(&handle, by / 2);
        tiles.move_divider(&handle, by);
        tiles
    }

    #[test]
    fn dividers_follow_the_pointer() {
        use Split::{SideBySide, Stacked};
        let tiles = dragged(Layout::Columns, 3, 2, SideBySide, 1, 60);
        let end = |tiles: &Tiles<u32>, item: u32| of(tiles, item).loc.x + of(tiles, item).size.w;
        let before = opened(Layout::Columns, 3);
        assert_eq!(end(&tiles, 2), end(&before, 2) + 60);
        assert_eq!(of(&tiles, 1), of(&before, 1));
        let tiles = dragged(Layout::Columns, 3, 2, SideBySide, -1, -60);
        assert_eq!(of(&tiles, 2).loc.x, of(&before, 2).loc.x - 60);
        let tiles = dragged(Layout::Rows, 2, 1, Stacked, 1, 60);
        assert_eq!(of(&tiles, 1).size.h, 360);
        for (item, side) in [(1, 1), (2, -1)] {
            let tiles = dragged(Layout::Main, 3, item, SideBySide, side, 100);
            assert_eq!(of(&tiles, 1).size.w, 600);
        }
        let tiles = dragged(Layout::Main, 3, 3, Stacked, -1, 30);
        assert_eq!(of(&tiles, 3).loc.y, 340);
        let before = opened(Layout::Centre, 3);
        for (item, side, by) in [(1, 1, 40), (2, -1, 40), (1, -1, -40), (3, 1, -40)] {
            let tiles = dragged(Layout::Centre, 3, item, SideBySide, side, by);
            let wider = of(&tiles, 1).size.w - of(&before, 1).size.w;
            assert!((79..=81).contains(&wider), "{item} {side}: {wider}");
        }
        let tiles = dragged(Layout::Scroll, 3, 1, SideBySide, 1, 100);
        assert_eq!(of(&tiles, 1).size.w, 600);
    }

    #[test]
    fn some_edges_have_no_divider() {
        use Split::{SideBySide, Stacked};
        let none = |layout: Layout, count: u32, item: u32, split: Split, side: i32| {
            let tiles = opened(layout, count);
            assert_eq!(tiles.divider(&item, split, side, screen(), GAP), None);
        };
        none(Layout::Columns, 3, 1, SideBySide, -1);
        none(Layout::Columns, 3, 3, SideBySide, 1);
        none(Layout::Columns, 3, 2, Stacked, 1);
        none(Layout::Main, 1, 1, SideBySide, 1);
        none(Layout::Main, 3, 1, SideBySide, -1);
        none(Layout::Main, 3, 2, SideBySide, 1);
        none(Layout::Main, 3, 1, Stacked, 1);
        none(Layout::Grid, 4, 1, SideBySide, 1);
        none(Layout::Centre, 4, 3, SideBySide, -1);
    }

    #[test]
    fn sizes_and_the_layout_are_kept_and_mapped() {
        let mut tiles = dragged(Layout::Columns, 3, 1, Split::SideBySide, 1, 100);
        let written = serde_json::to_string(&tiles.mapped(|item| Some(item * 10))).unwrap();
        let read: Tiles<u32> = serde_json::from_str(&written).unwrap();
        assert_eq!(of(&read, 10), of(&tiles, 1));
        tiles.replace(&1, &7);
        assert_eq!(of(&tiles, 7), of(&read, 10));
        assert_eq!(
            serde_json::from_str::<Tiles<u32>>("{}").unwrap(),
            Tiles::default()
        );
    }

    #[test]
    fn a_window_comes_in_at_the_side_it_came_from() {
        for (layout, name, _) in Layout::ALL {
            for count in 1..=5 {
                for (direction, is_first) in [(Direction::Right, true), (Direction::Left, false)] {
                    let mut tiles = opened(layout, count);
                    tiles.insert(&9, Some(&count), screen(), GAP);
                    tiles.enter(&9, direction, (0, 300).into(), screen(), GAP);
                    let areas = tiles.areas(screen(), GAP);
                    assert_eq!(areas.len(), count as usize + 1);
                    let own = of(&tiles, 9);
                    let is_at_the_side = areas.iter().all(|(_, other)| {
                        if is_first {
                            own.loc.x <= other.loc.x
                        } else {
                            own.loc.x + own.size.w >= other.loc.x + other.size.w
                        }
                    });
                    assert!(is_at_the_side, "{name} {count} {is_first} {own:?}");
                }
            }
        }
    }

    #[test]
    fn a_window_beside_one_other_comes_in_on_the_left() {
        let mut tiles = opened(Layout::Split, 1);
        tiles.insert(&2, Some(&1), screen(), GAP);
        assert_eq!(of(&tiles, 2), area(510, 0, 500, 610));
        tiles.enter(&2, Direction::Right, (0, 300).into(), screen(), GAP);
        assert_eq!(of(&tiles, 2), area(0, 0, 500, 610));
        assert_eq!(of(&tiles, 1), area(510, 0, 500, 610));
    }

    #[test]
    fn layouts_come_one_after_the_other() {
        assert_eq!(Layout::Split.beside(1), Layout::Main);
        assert_eq!(Layout::Split.beside(-1), Layout::Scroll);
        assert_eq!(Layout::Scroll.beside(1), Layout::Split);
    }
}
