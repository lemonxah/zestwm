use crate::css::{
    Case, Cast, Content, Kind, Layer, Mood, Node, Sheet, Size as Length, Style, Tint, Tree,
};
use crate::effects::{Effects, Haze, Piece, Ramp, Shade, Shape, Strip};
use crate::emblems::emblem;
use crate::looks::{Pace, Spot};
use crate::motion::Moving;
use crate::palette::Palette;
use crate::pictures::Part as Cut;
use crate::signs::Sign;
use crate::style::{Align, Button};
use crate::titles::{Shadow, Wanted, Writing, changes, pattern, texture};
use smithay::backend::renderer::Texture;
use smithay::backend::renderer::element::Id;
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::utils::{Logical, Physical, Point, Rectangle, Size};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

const USUAL_HEIGHT: f64 = 30.0;
const HIGHEST: f64 = 400.0;
const NARROWEST: f64 = 60.0;
const ROOM_FOR_ICON: f64 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum What {
    Bar,
    Group { is_right: bool },
    Button(Button, usize),
    Tab(u64),
    Icon(u64),
    Title(u64),
    Mark(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Over {
    Bar,
    Button(Button),
    Row(u64),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Row {
    pub id: u64,
    pub title: String,
    pub app: String,
    pub icon: String,
    pub is_shown: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Facts {
    pub monitor: String,
    pub space: u32,
    pub app: String,
    pub title: String,
    pub classes: Vec<String>,
    pub moods: Vec<Mood>,
    pub ways: Vec<Mood>,
    pub rows: Vec<Row>,
    pub has_bar: bool,
    pub has_marks: bool,
    pub has_buttons: bool,
    pub is_large: bool,
    pub over: Option<Over>,
    pub down: Option<Button>,
}

type PlannedPart = (What, Option<usize>, Arc<Style>);

pub(crate) struct Plan {
    pub window: Arc<Style>,
    parts: Vec<PlannedPart>,
}

#[derive(Clone, Debug)]
struct Part {
    what: What,
    parent: Option<usize>,
    style: Moving<Arc<Style>>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Dress {
    parts: Vec<Part>,
    rows: Vec<Row>,
    is_large: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Placed {
    at: usize,
    pub what: What,
    pub area: Spot,
    reach: (f64, f64),
}

pub(crate) struct Titled<'a> {
    pub dress: &'a Dress,
    pub id: &'a Id,
    pub shape: Shape,
    pub alpha: f64,
    pub presence: Option<f64>,
}

pub(crate) struct Dresser<'a> {
    pub palette: &'a Arc<Palette>,
    pub stamp: u64,
    pub scale: f64,
    pub now: Duration,
}

struct Painter<'a> {
    renderer: &'a mut GlesRenderer,
    pieces: Vec<Piece>,
}

#[allow(clippy::cast_possible_truncation)]
fn rounded(length: f64) -> i32 {
    length.round() as i32
}

fn flat(place: Spot) -> Rectangle<i32, Physical> {
    let end = place.loc + place.size.to_point();
    Rectangle::from_extremities(
        (rounded(place.loc.x), rounded(place.loc.y)),
        (rounded(end.x), rounded(end.y)),
    )
}

fn centred(place: Rectangle<i32, Physical>, size: Size<i32, Physical>) -> Rectangle<i32, Physical> {
    let by = Point::from(((place.size.w - size.w) / 2, (place.size.h - size.h) / 2));
    Rectangle::new(place.loc + by, size)
}

pub(crate) fn space_in(tree: &mut Tree, monitor: &str, space: u32, ways: &[Mood]) -> usize {
    let desktop = tree.add(Node::new(Kind::Desktop), None);
    let monitor = Node::new(Kind::Monitor).attribute("name", monitor);
    let monitor = tree.add(monitor, Some(desktop));
    let mut own = Node::new(Kind::Workspace).attribute("number", space.to_string());
    own.moods.extend(ways);
    tree.add(own, Some(monitor))
}

pub(crate) fn panel_in(tree: &mut Tree, monitor: &str, name: &str, mood: Option<Mood>) -> usize {
    let desktop = tree.add(Node::new(Kind::Desktop), None);
    let monitor = Node::new(Kind::Monitor).attribute("name", monitor);
    let monitor = tree.add(monitor, Some(desktop));
    let mut own = Node::new(Kind::Panel).attribute("name", name);
    own.moods.extend(mood);
    tree.add(own, Some(monitor))
}

impl Facts {
    fn window_in(&self, tree: &mut Tree) -> usize {
        let space = space_in(tree, &self.monitor, self.space, &self.ways);
        let mut own = Node::new(Kind::Window)
            .attribute("app", &*self.app)
            .attribute("title", &*self.title);
        own.classes.clone_from(&self.classes);
        own.moods.extend(&self.moods);
        tree.add(own, Some(space))
    }

    fn add_group(
        &self,
        tree: &mut Tree,
        known: &mut Vec<(What, usize)>,
        bar: usize,
        all: &[Button],
        is_right: bool,
    ) {
        let is_over = |button: Button| self.over == Some(Over::Button(button));
        let is_group = all.iter().any(|button| is_over(*button));
        let node = Node::new(Kind::Buttons)
            .class("left", !is_right)
            .class("right", is_right)
            .mood(Mood::Hover, is_group);
        let group = tree.add(node, Some(bar));
        known.push((What::Group { is_right }, group));
        for (at, button) in all.iter().enumerate() {
            let is_own = is_over(*button);
            let node = match button {
                Button::Icon => Node::new(Kind::Icon),
                Button::Space => Node::new(Kind::Spacer),
                button => Node::new(Kind::Button)
                    .class(button.name(), true)
                    .mood(Mood::Hover, is_own)
                    .mood(Mood::Active, is_own && self.down == Some(*button)),
            };
            let at = at + usize::from(is_right) * known.len().max(1000);
            known.push((What::Button(*button, at), tree.add(node, Some(group))));
        }
    }

    fn add_row(&self, tree: &mut Tree, known: &mut Vec<(What, usize)>, to: usize, row: &Row) {
        let is_over = self.over == Some(Over::Row(row.id));
        let icon = Node::new(Kind::Icon).mood(Mood::Hover, is_over);
        known.push((What::Icon(row.id), tree.add(icon, Some(to))));
        let title = Node::new(Kind::Title).mood(Mood::Hover, is_over);
        known.push((What::Title(row.id), tree.add(title, Some(to))));
    }

    fn whole_tree(&self, sheet: &Sheet) -> (Tree, usize, Vec<(What, usize)>) {
        let mut tree = Tree::default();
        let window = self.window_in(&mut tree);
        let mut known = Vec::new();
        if self.has_marks {
            for row in &self.rows {
                let node = Node::new(Kind::Mark)
                    .attribute("app", &*row.app)
                    .attribute("title", &*row.title)
                    .mood(Mood::Selected, row.is_shown)
                    .mood(Mood::Hover, self.over == Some(Over::Row(row.id)));
                known.push((What::Mark(row.id), tree.add(node, Some(window))));
            }
        }
        if !self.has_bar {
            return (tree, window, known);
        }
        let has_tabs = self.rows.len() > 1;
        let node = Node::new(Kind::Titlebar)
            .class("tabs", has_tabs)
            .mood(Mood::Hover, self.over.is_some());
        let bar = tree.add(node, Some(window));
        known.push((What::Bar, bar));
        let style = sheet.styles(&tree, bar);
        let used = |all: &[Button]| -> Vec<Button> {
            let is_used = |button: &Button| !has_tabs || *button != Button::Icon;
            all.iter().copied().filter(is_used).collect()
        };
        let has_icon = [&style.left, &style.right]
            .iter()
            .any(|all| all.contains(&Button::Icon));
        let (left, right) = (used(&style.left), used(&style.right));
        if self.has_buttons && !left.is_empty() {
            self.add_group(&mut tree, &mut known, bar, &left, false);
        }
        for row in &self.rows {
            let to = if has_tabs {
                let node = Node::new(Kind::Tab)
                    .attribute("app", &*row.app)
                    .attribute("title", &*row.title)
                    .mood(Mood::Selected, row.is_shown)
                    .mood(Mood::Hover, self.over == Some(Over::Row(row.id)));
                let tab = tree.add(node, Some(bar));
                known.push((What::Tab(row.id), tab));
                tab
            } else {
                bar
            };
            self.add_row(&mut tree, &mut known, to, row);
        }
        if self.has_buttons && !right.is_empty() {
            self.add_group(&mut tree, &mut known, bar, &right, true);
        }
        if !has_icon {
            known.retain(|(what, _)| !matches!(what, What::Icon(_)));
        }
        (tree, window, known)
    }

    pub fn window_style(&self, sheet: &Sheet) -> Arc<Style> {
        let mut tree = Tree::default();
        let at = self.window_in(&mut tree);
        sheet.styles(&tree, at)
    }

    pub fn plan(&self, sheet: &Sheet) -> Plan {
        let (tree, at, known) = self.whole_tree(sheet);
        let window = sheet.styles(&tree, at);
        let mut parts: Vec<PlannedPart> = Vec::new();
        let mut places = vec![(at, None, window.clone())];
        for (what, node) in known {
            let above = tree.path(node);
            let above = above[above.len() - 2];
            let parent = places.iter().find(|(known, ..)| *known == above);
            let Some((_, parent, style)) = parent.cloned() else {
                continue;
            };
            let style = sheet.style(&tree, node, &style);
            places.push((node, Some(parts.len()), style.clone()));
            parts.push((what, parent, style));
        }
        Plan { window, parts }
    }

    pub fn told(&self, sheet: &Sheet) -> String {
        let (tree, ..) = self.whole_tree(sheet);
        let lines = (0..tree.count()).map(|at| {
            let space = "  ".repeat(tree.depth(at));
            format!("{space}{}", tree.written(at))
        });
        lines.collect::<Vec<_>>().join("\n")
    }
}

impl Plan {
    #[cfg(test)]
    pub fn all(&self) -> impl Iterator<Item = (What, &Arc<Style>)> {
        self.parts.iter().map(|(what, _, style)| (*what, style))
    }

    pub fn style_of(&self, what: impl Fn(What) -> bool) -> Option<&Arc<Style>> {
        let mut parts = self.parts.iter();
        parts.find(|(own, ..)| what(*own)).map(|(.., style)| style)
    }

    pub fn thickness(&self) -> i32 {
        rounded(self.window.border[0].width)
    }

    pub fn bar(&self) -> i32 {
        let mut parts = self.parts.iter();
        let bar = parts.find(|(what, ..)| *what == What::Bar);
        bar.filter(|(.., style)| !style.is_hidden)
            .map_or(0, |(.., style)| rounded(height_of(style)).max(1))
    }
}

fn height_of(style: &Style) -> f64 {
    let own = style.height.unwrap_or(Length::Px(USUAL_HEIGHT));
    own.of(USUAL_HEIGHT).clamp(1.0, HIGHEST)
}

fn shrunk(place: Spot, [top, right, bottom, left]: [f64; 4], unit: f64) -> Spot {
    let size = (
        (place.size.w - (left + right) * unit).max(0.0),
        (place.size.h - (top + bottom) * unit).max(0.0),
    );
    let by = Point::from((left * unit, top * unit));
    Spot::new(place.loc + by, size.into())
}

fn lengths(style: &Style, room: Size<f64, Logical>, unit: f64) -> (f64, f64) {
    let length = |own: Length, whole: f64| match own {
        Length::Px(own) => own * unit,
        Length::Part(part) => part * whole,
    };
    let [top, _, bottom, _] = style.margin;
    let spare = (room.h - (top + bottom) * unit).max(0.0);
    let height = style.height.map_or(spare, |own| length(own, room.h));
    let width = style.width.map(|own| length(own, room.w));
    (width.unwrap_or(height), height)
}

impl Dress {
    pub fn follow(&mut self, plan: Plan, facts: &Facts, now: Duration, pace: Option<Pace>) {
        let mut before = std::mem::take(&mut self.parts);
        self.rows.clone_from(&facts.rows);
        self.is_large = facts.is_large;
        let own = plan.parts.into_iter().map(|(what, parent, style)| {
            let known = before.iter().position(|part| part.what == what);
            let known = known.map(|at| before.swap_remove(at).style);
            let style = match (known, pace) {
                (Some(mut known), Some(pace)) => {
                    let timing = style.fades;
                    pace.go(&mut known, style, now, timing);
                    known
                }
                _ => Moving::still(style),
            };
            Part {
                what,
                parent,
                style,
            }
        });
        self.parts = own.collect();
    }

    pub fn is_moving(&self, now: Duration) -> bool {
        self.parts.iter().any(|part| part.style.is_moving(now))
    }

    pub fn bar(&self) -> Option<Arc<Style>> {
        let part = self.parts.iter().find(|part| part.what == What::Bar)?;
        Some(part.style.end())
    }

    pub fn marks(&self, now: Duration) -> Vec<(u64, Arc<Style>)> {
        let own = self.parts.iter().filter_map(|part| match part.what {
            What::Mark(id) => Some((id, part.style.at(now))),
            _ => None,
        });
        own.filter(|(_, style)| !style.is_hidden).collect()
    }

    fn children(&self, of: usize) -> impl Iterator<Item = (usize, What, Arc<Style>)> {
        let own = self.parts.iter().enumerate();
        own.filter(move |(_, part)| part.parent == Some(of))
            .map(|(at, part)| (at, part.what, part.style.end()))
            .filter(|(.., style)| !style.is_hidden)
    }

    fn width_of(&self, group: usize, style: &Style, room: Size<f64, Logical>, unit: f64) -> f64 {
        if let Some(width) = style.width {
            return match width {
                Length::Px(own) => own * unit,
                Length::Part(part) => part * room.w,
            };
        }
        let own = self.children(group).map(|(.., style)| {
            let [_, right, _, left] = style.margin;
            (left + right) * unit + lengths(&style, room, unit).0
        });
        let (count, sum) = own.fold((0_u32, 0.0), |(count, sum), own| (count + 1, sum + own));
        let gaps = f64::from(count.saturating_sub(1)) * style.gap;
        sum + (gaps + style.padding[1] + style.padding[3]) * unit
    }

    fn place_group(
        &self,
        group: usize,
        style: &Style,
        area: Spot,
        unit: f64,
        to: &mut Vec<Placed>,
    ) {
        let inner = shrunk(area, style.padding, unit);
        let mut x = inner.loc.x;
        for (at, what, own) in self.children(group) {
            let [top, right, bottom, left] = own.margin.map(|own| own * unit);
            let (width, height) = lengths(&own, inner.size, unit);
            let spare = inner.size.h - top - bottom - height;
            let start = (x + left, inner.loc.y + top + spare / 2.0);
            to.push(Placed {
                at,
                what,
                area: Spot::new(start.into(), (width, height).into()),
                reach: (left, right + style.gap * unit),
            });
            x += left + width + right + style.gap * unit;
        }
    }

    fn place_row(&self, of: usize, room: Spot, unit: f64, has_icon: bool, to: &mut Vec<Placed>) {
        let mut room = room;
        for (at, what, style) in self.children(of) {
            let [top, right, bottom, left] = style.margin.map(|own| own * unit);
            let area = match what {
                What::Icon(_) if has_icon && room.size.w > ROOM_FOR_ICON * room.size.h => {
                    let (width, height) = lengths(&style, room.size, unit);
                    let spare = room.size.h - top - bottom - height;
                    let start = (room.loc.x + left, room.loc.y + top + spare / 2.0);
                    let taken = left + width + right;
                    room.loc.x += taken;
                    room.size.w = (room.size.w - taken).max(0.0);
                    Spot::new(start.into(), (width, height).into())
                }
                What::Title(_) => shrunk(room, style.margin, unit),
                _ => continue,
            };
            to.push(Placed {
                at,
                what,
                area,
                reach: (0.0, 0.0),
            });
        }
    }

    pub fn arranged(&self, bar: Spot) -> Vec<Placed> {
        let Some(own) = self.parts.iter().position(|part| part.what == What::Bar) else {
            return Vec::new();
        };
        let style = self.parts[own].style.end();
        let unit = bar.size.h / height_of(&style);
        let mut all = vec![Placed {
            at: own,
            what: What::Bar,
            area: bar,
            reach: (0.0, 0.0),
        }];
        let inner = shrunk(bar, style.padding, unit);
        let mut groups = Vec::new();
        let mut taken = [0.0; 2];
        for (at, what, style) in self.children(own) {
            if let What::Group { is_right } = what {
                let width = self.width_of(at, &style, inner.size, unit);
                let [_, right, _, left] = style.margin;
                taken[usize::from(is_right)] = width + (left + right) * unit;
                groups.push((at, is_right, style, width));
            }
        }
        if bar.size.w <= taken[0] + taken[1] + NARROWEST * unit {
            groups.clear();
            taken = [0.0; 2];
        }
        for (at, is_right, style, width) in &groups {
            let [top, right, bottom, left] = style.margin.map(|own| own * unit);
            let end = inner.loc.x + inner.size.w;
            let x = if *is_right {
                end - right - width
            } else {
                inner.loc.x + left
            };
            let whole = (inner.size.h - top - bottom).max(0.0);
            let height = style.height.map_or(whole, |own| match own {
                Length::Px(own) => own * unit,
                Length::Part(part) => part * inner.size.h,
            });
            let y = inner.loc.y + top + (whole - height) / 2.0;
            let area = Spot::new((x, y).into(), (*width, height).into());
            all.push(Placed {
                at: *at,
                what: What::Group {
                    is_right: *is_right,
                },
                area,
                reach: (0.0, 0.0),
            });
            self.place_group(*at, style, area, unit, &mut all);
        }
        let mut room = inner;
        room.loc.x += taken[0];
        room.size.w = (room.size.w - taken[0] - taken[1]).max(0.0);
        let is_tab = |(_, what, _): &(usize, What, Arc<Style>)| matches!(what, What::Tab(_));
        let tabs: Vec<_> = self.children(own).filter(is_tab).collect();
        if tabs.is_empty() {
            self.place_row(own, room, unit, groups.is_empty(), &mut all);
        }
        let count = u32::try_from(tabs.len()).unwrap_or(1).max(1);
        let width = room.size.w / f64::from(count);
        let starts = (0..count).map(|at| room.loc.x + f64::from(at) * width);
        for ((at, what, style), x) in tabs.into_iter().zip(starts) {
            let whole = Spot::new((x, room.loc.y).into(), (width, room.size.h).into());
            let area = shrunk(whole, style.margin, unit);
            all.push(Placed {
                at,
                what,
                area,
                reach: (style.margin[3] * unit, style.margin[1] * unit),
            });
            let inside = shrunk(area, style.padding, unit);
            self.place_row(at, inside, unit, true, &mut all);
        }
        all
    }
}

pub(crate) fn part_at(placed: &[Placed], bar: Spot, at: Point<f64, Logical>) -> Over {
    let end = bar.loc.x + bar.size.w;
    let is_at = |own: &&Placed| {
        let from = own.area.loc.x - own.reach.0;
        let to = own.area.loc.x + own.area.size.w + own.reach.1;
        let width = to - from;
        let from = if from - bar.loc.x < width {
            bar.loc.x
        } else {
            from
        };
        let to = if end - to < width { end } else { to };
        (from..to).contains(&at.x)
    };
    let is_button = |own: &&Placed| match own.what {
        What::Button(button, _) => !matches!(button, Button::Icon | Button::Space),
        _ => false,
    };
    let button = placed.iter().filter(is_button).find(is_at);
    if let Some(What::Button(button, _)) = button.map(|own| own.what) {
        return Over::Button(button);
    }
    let is_tab = |own: &&Placed| matches!(own.what, What::Tab(_));
    let mut tabs = placed.iter().filter(is_tab);
    let tab = tabs.find(|own| {
        let from = own.area.loc.x - own.reach.0;
        (from..from + own.area.size.w + own.reach.0 + own.reach.1).contains(&at.x)
    });
    let row = tab.or_else(|| {
        let mut rows = placed.iter();
        rows.find(|own| matches!(own.what, What::Title(_)) && own.area.contains(at))
    });
    match row.map(|own| own.what) {
        Some(What::Tab(id) | What::Title(id)) => Over::Row(id),
        _ => Over::Bar,
    }
}

impl Painter<'_> {
    #[allow(clippy::cast_possible_truncation)]
    fn put(&mut self, wanted: Wanted, area: Rectangle<i32, Physical>, within: Shape, alpha: f64) {
        if !area.is_empty()
            && alpha > 0.0
            && let Some(texture) = texture(self.renderer, wanted)
        {
            self.pieces.push(Piece::Picture {
                texture,
                area,
                within,
                alpha: alpha as f32,
            });
        }
    }

    #[allow(clippy::cast_possible_truncation)]
    fn paint(&mut self, shade: Shade, shape: Shape, alpha: f64) {
        if alpha > 0.0 && !shape.area.is_empty() {
            self.pieces.push(Piece::Paint {
                shade: Box::new(shade),
                shape,
                alpha: alpha as f32,
            });
        }
    }

    fn size_of(&mut self, wanted: &Wanted) -> Option<Size<i32, Physical>> {
        let size = texture(self.renderer, wanted.clone())?.size();
        Some((size.w, size.h).into())
    }
}

pub(crate) fn hole_in(shape: Shape, widths: [f64; 4]) -> Shape {
    let [top, right, bottom, left] = widths;
    let area = Rectangle::new(
        shape.area.loc + Point::from((left, top)),
        (
            (shape.area.size.w - left - right).max(0.0),
            (shape.area.size.h - top - bottom).max(0.0),
        )
            .into(),
    );
    let beside = [
        top.max(left),
        top.max(right),
        bottom.max(right),
        bottom.max(left),
    ];
    let mut corners = shape.corners;
    for (corner, by) in corners.iter_mut().zip(beside) {
        *corner = (*corner - by).max(0.0);
    }
    Shape { area, corners }
}

pub(crate) fn thrown(shape: Shape, cast: &Cast, scale: f64) -> Shape {
    let spread = cast.spread * scale;
    let mut area = shape.area;
    area.loc += Point::from((cast.x * scale - spread, cast.y * scale - spread));
    area.size.w = (area.size.w + 2.0 * spread).max(0.0);
    area.size.h = (area.size.h + 2.0 * spread).max(0.0);
    let corners = shape.corners.map(|corner| {
        if corner > 0.0 {
            (corner + spread).max(0.0)
        } else {
            0.0
        }
    });
    Shape { area, corners }
}

fn parts_of(tint: Tint) -> ([u8; 3], f64) {
    let [red, green, blue, alpha] = tint;
    ([red, green, blue], f64::from(alpha) / 255.0)
}

fn faded_between<T: PartialEq>(from: T, to: T, part: f64) -> impl Iterator<Item = (T, f64)> {
    let (is_same, is_done) = (from == to, part >= 1.0);
    let first = (!is_same && !is_done).then_some((from, 1.0 - part));
    let last = if is_same { 1.0 } else { part };
    first.into_iter().chain([(to, last)])
}

impl Dresser<'_> {
    fn picture(&self, file: &Arc<Path>, size: Size<i32, Physical>, part: Cut) -> Wanted {
        Wanted::Picture {
            file: file.clone(),
            stamp: self.stamp,
            palette: self.palette.clone(),
            size: (size.w, size.h),
            part,
        }
    }

    fn put_sliced(
        &self,
        painter: &mut Painter<'_>,
        file: &Arc<Path>,
        shape: Shape,
        slice: f64,
        alpha: f64,
    ) {
        let area = flat(shape.area.to_logical(1.0));
        let (edge, sized) = (rounded(slice), Size::from((0, area.size.h)));
        let end = |part: Cut, painter: &mut Painter<'_>| {
            let wanted = self.picture(file, sized, part);
            let size = painter.size_of(&wanted).filter(|_| edge > 0);
            (wanted, size.map_or(0, |size| size.w.min(area.size.w / 2)))
        };
        let (start, before) = end(Cut::Start(edge), painter);
        let (last, after) = end(Cut::End(edge), painter);
        let across = |x: i32, width: i32| {
            Rectangle::new(area.loc + Point::from((x, 0)), (width, area.size.h).into())
        };
        let middle = self.picture(file, sized, Cut::Middle(edge));
        for (wanted, place) in [
            (start, across(0, before)),
            (middle, across(before, area.size.w - before - after)),
            (last, across(area.size.w - after, after)),
        ] {
            painter.put(wanted, place, shape, alpha);
        }
    }

    fn paint_box(
        &self,
        painter: &mut Painter<'_>,
        (what, style): (What, &Style),
        shape: Shape,
        alpha: f64,
    ) {
        let scale = self.scale;
        let casts: Vec<_> = style.casts().collect();
        for (cast, falloff) in casts.iter().rev().filter(|(cast, _)| cast.colour[3] > 0) {
            let thrown = thrown(shape, cast, scale);
            let shade = Shade::shadow(thrown, cast.range * scale, *falloff, cast.colour);
            painter.paint(shade, shape, alpha);
        }
        if style.ground[3] > 0 {
            painter.paint(Shade::Slope(Ramp::flat(style.ground)), shape, alpha);
        }
        let is_whole = matches!(what, What::Button(..) | What::Icon(_));
        for layer in style.layers.iter().rev() {
            match layer {
                Layer::Slope(gradient) => {
                    let ramp = Ramp::of(gradient, shape.area, scale, 0.0);
                    if !ramp.is_clear() {
                        painter.paint(Shade::Slope(ramp), shape, alpha);
                    }
                }
                Layer::Picture(file, own) if is_whole && style.slice <= 0.0 => {
                    let area = flat(shape.area.to_logical(1.0));
                    let wanted = self.picture(file, area.size, Cut::Whole);
                    painter.put(wanted, area, shape, alpha * own);
                }
                Layer::Picture(file, own) => {
                    self.put_sliced(painter, file, shape, style.slice, alpha * own);
                }
            }
        }
        let widths = style.border.map(|side| match side.width * scale {
            width if width > 0.0 => width.round().max(1.0),
            _ => 0.0,
        });
        if widths.iter().any(|width| *width > 0.0) {
            let hole = hole_in(shape, widths);
            let colours = style.border.map(|side| side.colour);
            let shade = match &style.ring {
                Some(ring) => Shade::Ring(hole, Ramp::of(ring, shape.area, scale, 0.0)),
                None => Shade::sides(hole, colours),
            };
            painter.paint(shade, shape, alpha);
        }
    }

    fn paint_title(
        &self,
        painter: &mut Painter<'_>,
        row: &Row,
        style: &Moving<Arc<Style>>,
        shape: Shape,
        whole: Rectangle<i32, Physical>,
        (unit, alpha): (f64, f64),
    ) {
        let (from, to, part) = style.ends(self.now);
        let text = match to.case {
            Case::Usual => row.title.clone(),
            Case::Upper => row.title.to_uppercase(),
            Case::Lower => row.title.to_lowercase(),
        };
        let room = flat(shape.area.to_logical(1.0));
        let shadow = |style: &Style| {
            style.text_shadow.map(|cast| Shadow {
                x: rounded(cast.x * self.scale),
                y: rounded(cast.y * self.scale),
                range: rounded(cast.range * self.scale).max(0),
                colour: cast.colour,
            })
        };
        let [_, right, _, left] = to.padding.map(|own| rounded(own * unit));
        let width = room.size.w - left - right;
        let writing = Writing {
            font: pattern(&to.font, to.weight, to.is_slanted),
            size: rounded(to.font_size * self.scale),
            height: room.size.h,
        };
        let ends = |style: &Style| (style.colour, shadow(style));
        for ((colour, shadow), own) in faded_between(ends(&from), ends(&to), part) {
            let spare = shadow.map_or(0, |shadow| shadow.spare());
            let title = Wanted::Title {
                text: text.clone(),
                colour,
                shadow,
                writing: writing.clone(),
                width,
                fonts: changes(),
            };
            let Some(size) = painter.size_of(&title) else {
                continue;
            };
            let first = room.loc.x + left - spare;
            let last = room.loc.x + room.size.w - right + spare - size.w;
            let x = match to.align {
                Align::Left => first,
                Align::Right => last,
                _ => (whole.loc.x + (whole.size.w - size.w) / 2).clamp(first, last.max(first)),
            };
            let place = Rectangle::new((x, room.loc.y).into(), size);
            painter.put(title, place, shape, alpha * own);
        }
    }

    fn paint_icon(
        &self,
        painter: &mut Painter<'_>,
        row: &Row,
        style: &Style,
        (shape, place): (Shape, Spot),
        alpha: f64,
    ) {
        let file = match &style.content {
            Content::Usual => emblem(&row.app, &row.icon),
            Content::Picture(file) => Some(file.clone()),
            Content::None => None,
        };
        if let Some(file) = file {
            let area = flat(shape.area.to_logical(1.0));
            let length = rounded(place.size.w.min(place.size.h));
            let square = centred(area, (length, length).into());
            let picture = self.picture(&file, square.size, Cut::Whole);
            painter.put(picture, square, shape, alpha);
        }
    }

    fn paint_sign(
        &self,
        painter: &mut Painter<'_>,
        sign: Sign,
        style: &Moving<Arc<Style>>,
        shape: Shape,
        (unit, alpha): (f64, f64),
    ) {
        let (from, to, part) = style.ends(self.now);
        let area = flat(shape.area.to_logical(1.0));
        let ends = |style: &Style| (style.colour, style.content.clone());
        for ((colour, content), own) in faded_between(ends(&from), ends(&to), part) {
            let length = match to.sign_size {
                Some(size) => rounded(size * unit),
                None => area.size.w.min(area.size.h),
            };
            let square = centred(area, (length, length).into());
            match content {
                Content::Usual => {
                    let (colour, cover) = parts_of(colour);
                    let sign = Wanted::Sign(sign, colour, length.max(1));
                    painter.put(sign, square, shape, alpha * own * cover);
                }
                Content::Picture(file) => {
                    let picture = self.picture(&file, square.size, Cut::Whole);
                    painter.put(picture, square, shape, alpha * own);
                }
                Content::None => {}
            }
        }
    }

    fn is_opaque(style: &Style, shape: Shape, scale: f64) -> bool {
        let is_solid = |layer: &Layer| match layer {
            Layer::Slope(gradient) => Ramp::of(gradient, shape.area, scale, 0.0).is_solid(),
            Layer::Picture(..) => false,
        };
        let has_solid = style.ground[3] == u8::MAX || style.layers.iter().any(is_solid);
        has_solid && style.opacity >= 1.0 && !shape.is_round()
    }

    fn solid_below(style: &Style, shape: Shape, scale: f64) -> Shade {
        let ramp = match style.layers.last() {
            Some(Layer::Slope(gradient)) if style.ground[3] == 0 => {
                Ramp::of(gradient, shape.area, scale, 0.0)
            }
            _ => Ramp::flat(style.ground),
        };
        Shade::Slope(ramp.without_gaps())
    }

    pub fn dress(
        &self,
        renderer: &mut GlesRenderer,
        effects: Rc<Effects>,
        area: Rectangle<i32, Physical>,
        titled: &Titled<'_>,
    ) -> Option<Strip> {
        let dress = titled.dress;
        let whole = area.to_f64().to_logical(1.0);
        let placed = dress.arranged(whole);
        let unit = f64::from(area.size.h) / height_of(&*dress.bar()?);
        let mut painter = Painter {
            renderer,
            pieces: Vec::new(),
        };
        let mut covers = vec![0.0; dress.parts.len()];
        let (mut haze, mut is_opaque, mut reach) = (None, false, 0.0);
        let has_tabs = dress.rows.len() > 1;
        for own in placed {
            let part = &dress.parts[own.at];
            let style = part.style.at(self.now);
            let above = part.parent.map_or(1.0, |parent| covers[parent]);
            let alpha = above * style.opacity;
            covers[own.at] = alpha;
            let place = flat(own.area).to_f64();
            let shape = Shape {
                area: place,
                corners: style.corners_in(place.size.w, place.size.h, unit),
            };
            if own.what == What::Bar {
                reach = style.reach() * self.scale;
                is_opaque = Self::is_opaque(&style, shape, self.scale);
                if let (Some(amount), Some(presence)) = (style.blur, titled.presence) {
                    if effects.can_blur() {
                        #[allow(clippy::cast_possible_truncation)]
                        let presence = presence as f32;
                        haze = Some(Haze {
                            amount,
                            from: 0.0,
                            presence,
                        });
                        let clear = texture(painter.renderer, Wanted::Nothing);
                        painter
                            .pieces
                            .extend(clear.map(|clear| Piece::Glass(clear, shape)));
                    } else {
                        let below = Self::solid_below(&style, shape, self.scale);
                        painter.paint(below, shape, alpha);
                    }
                }
            }
            self.paint_box(&mut painter, (own.what, &style), shape, alpha);
            let row = |id: u64| dress.rows.iter().find(|row| row.id == id);
            match own.what {
                What::Icon(id) => {
                    if let Some(row) = row(id) {
                        self.paint_icon(&mut painter, row, &style, (shape, own.area), alpha);
                    }
                }
                What::Button(Button::Icon, _) => {
                    if let Some(row) = dress.rows.iter().find(|row| row.is_shown) {
                        self.paint_icon(&mut painter, row, &style, (shape, own.area), alpha);
                    }
                }
                What::Button(button, _) => {
                    if let Some(sign) = Sign::of(button, dress.is_large) {
                        let own = (unit, alpha);
                        self.paint_sign(&mut painter, sign, &part.style, shape, own);
                    }
                }
                What::Title(id) => {
                    if let Some(row) = row(id) {
                        let whole = if has_tabs { flat(own.area) } else { area };
                        let own = (unit, alpha);
                        self.paint_title(&mut painter, row, &part.style, shape, whole, own);
                    }
                }
                What::Bar | What::Tab(_) | What::Group { .. } | What::Mark(_) => {}
            }
        }
        let by = rounded(reach.ceil());
        let mut larger = area;
        larger.loc -= Point::from((by, by));
        larger.size += Size::from((2 * by, 2 * by));
        let own = larger.intersection(titled.shape.area.to_i32_up())?;
        #[allow(clippy::cast_possible_truncation)]
        let alpha = titled.alpha as f32;
        Some(Strip {
            effects,
            id: titled.id.clone(),
            pieces: painter.pieces,
            area: own,
            shape: titled.shape,
            haze,
            alpha,
            is_opaque: is_opaque && by == 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::style::Look;

    fn bar(width: f64) -> Spot {
        Spot::new((100.0, 50.0).into(), (width, 30.0).into())
    }

    fn look(text: &str) -> Look {
        let own = "height = 30\nbutton-size = 24\nbutton-space = 6\n";
        let own = if text.contains("margin") {
            own.to_owned()
        } else {
            format!("{own}margin = 0\n")
        };
        let config =
            format!("[theme]\nname = \"flat\"\ncolours = \"\"\nstyle = \"\"\n[bars]\n{own}{text}");
        let (look, problem) = Look::of(&Config::read(&config).unwrap());
        assert_eq!(problem, None);
        look
    }

    fn dress(text: &str, count: u64, has_buttons: bool) -> Dress {
        let row = |id: u64| Row {
            id,
            title: format!("Window {id}"),
            app: "app".into(),
            icon: String::new(),
            is_shown: id == 0,
        };
        let facts = Facts {
            rows: (0..count).map(row).collect(),
            has_bar: true,
            has_buttons,
            ..Facts::default()
        };
        let mut own = Dress::default();
        own.follow(facts.plan(&look(text).sheet), &facts, Duration::ZERO, None);
        own
    }

    fn starts(placed: &[Placed]) -> Vec<(Button, f64)> {
        let start = |own: &Placed| match own.what {
            What::Button(button, _) => Some((button, own.area.loc.x)),
            _ => None,
        };
        placed.iter().filter_map(start).collect()
    }

    fn rows(placed: &[Placed]) -> Vec<(f64, f64)> {
        let row = |own: &Placed| match own.what {
            What::Title(_) => Some((own.area.loc.x, own.area.size.w)),
            _ => None,
        };
        placed.iter().filter_map(row).collect()
    }

    #[test]
    fn the_rows_share_the_room_beside_the_buttons() {
        let placed = dress("", 2, true).arranged(bar(390.0));
        assert_eq!(rows(&placed), [(100.0, 150.0), (250.0, 150.0)]);
        assert_eq!(
            starts(&placed),
            [
                (Button::Aside, 403.0),
                (Button::Maximise, 433.0),
                (Button::Close, 463.0)
            ]
        );
    }

    #[test]
    fn buttons_can_be_on_both_sides() {
        let text = "left = \"close, space, tab\"\nright = \"maximise\"\nmargin = 10\n";
        let placed = dress(text, 1, true).arranged(bar(400.0));
        assert_eq!(
            starts(&placed),
            [
                (Button::Close, 113.0),
                (Button::Space, 140.0),
                (Button::Tab, 158.0),
                (Button::Maximise, 463.0)
            ]
        );
        assert_eq!(rows(&placed), [(185.0, 275.0)]);
        let at = |x: f64| part_at(&placed, bar(400.0), (x, 60.0).into());
        assert_eq!(at(101.0), Over::Button(Button::Close));
        assert_eq!(at(499.0), Over::Button(Button::Maximise));
        assert_eq!([at(150.0), at(300.0)], [Over::Bar, Over::Row(0)]);
    }

    #[test]
    fn the_icon_is_in_the_row_if_there_are_tabs_or_no_buttons() {
        let text = "left = \"icon\"\n";
        let has_icon = |placed: &[Placed]| {
            let mut own = placed.iter();
            own.any(|own| matches!(own.what, What::Icon(_)))
        };
        let placed = dress(text, 1, true).arranged(bar(400.0));
        assert_eq!(starts(&placed)[0].0, Button::Icon);
        assert!(!has_icon(&placed));
        let placed = dress(text, 2, true).arranged(bar(400.0));
        assert!(has_icon(&placed) && starts(&placed).iter().all(|(own, _)| *own != Button::Icon));
        assert!(has_icon(&dress(text, 1, false).arranged(bar(400.0))));
        assert!(!has_icon(
            &dress("left = \"\"\n", 1, false).arranged(bar(400.0))
        ));
    }

    #[test]
    fn a_narrow_or_tiled_bar_has_no_buttons() {
        for (width, has_buttons) in [(120.0, true), (390.0, false)] {
            let placed = dress("", 1, has_buttons).arranged(bar(width));
            assert!(starts(&placed).is_empty());
            assert_eq!(rows(&placed), [(100.0, width)]);
        }
    }

    #[test]
    fn a_shadow_can_be_moved_and_grown() {
        let shape = Shape {
            area: Rectangle::new((10.0, 10.0).into(), (100.0, 50.0).into()),
            corners: [4.0, 0.0, 4.0, 4.0],
        };
        let cast = Cast {
            x: 3.0,
            y: 5.0,
            range: 9.0,
            spread: 2.0,
            colour: [0; 4],
        };
        let own = thrown(shape, &cast, 2.0);
        assert_eq!((own.area.loc.x, own.area.loc.y), (12.0, 16.0));
        assert_eq!((own.area.size.w, own.area.size.h), (108.0, 58.0));
        assert_eq!(own.corners, [8.0, 0.0, 8.0, 8.0]);
        let hole = hole_in(shape, [1.0, 2.0, 3.0, 6.0]);
        assert_eq!((hole.area.loc.x, hole.area.size.w), (16.0, 92.0));
        assert_eq!(hole.corners, [0.0, 0.0, 1.0, 0.0]);
    }
}
