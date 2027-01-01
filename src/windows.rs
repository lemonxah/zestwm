use crate::aside::HIDDEN;
use crate::chosen::Chosen;
use crate::control::{close, names};
use crate::css::Animation;
use crate::focus::Focus;
use crate::layouts::{Handle, Way};
use crate::looks::{Look, Pace};
use crate::monitors::{Monitor, Name};
use crate::places::Place;
use crate::rules::Rule;
use crate::state::State;
use crate::tabs::Stand;
use crate::tree::{Area, Split};
use smithay::backend::input::InputTime;
use smithay::desktop::utils::under_from_surface_tree;
use smithay::desktop::{PopupManager, Window, WindowSurface, WindowSurfaceType};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, SERIAL_COUNTER, Serial, Size};
use smithay::wayland::compositor::with_states;
use smithay::wayland::foreign_toplevel_list::ForeignToplevelHandle;
use smithay::wayland::seat::WaylandFocus;
use smithay::wayland::shell::wlr_layer::Layer;
use smithay::wayland::shell::xdg::{
    SurfaceCachedState, ToplevelConfigure, ToplevelSurface, XdgToplevelSurfaceData,
};
use smithay::xwayland::X11Surface;
use smithay::xwayland::xwm::WmWindowType;
use std::time::Duration;

const SMALLEST: (i32, i32) = (120, 80);
const CORNER: f64 = 16.0;
const SEEN: i32 = 24;
const NEAR: i32 = 16;
const PULLED: i32 = 8;
const UNDRAWN: Duration = Duration::from_millis(50);
const UNANSWERED: Duration = Duration::from_secs(1);
const TILED: [xdg_toplevel::State; 4] = [
    xdg_toplevel::State::TiledLeft,
    xdg_toplevel::State::TiledRight,
    xdg_toplevel::State::TiledTop,
    xdg_toplevel::State::TiledBottom,
];

struct Room {
    space: u32,
    is_stacked: bool,
    screen: Area,
    bounds: Area,
    tiles: Vec<(Window, Area)>,
}

pub type Under = (WlSurface, Point<f64, Logical>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Tiled,
    Floating,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Edges {
    pub x: i32,
    pub y: i32,
}

#[derive(Clone)]
pub struct Drag {
    pub window: Window,
    pub button: u32,
    pub start: Point<f64, Logical>,
    pub area: Area,
    pub edges: Option<Edges>,
    pub(crate) moved: Point<i32, Logical>,
    dividers: Vec<(Split, Handle)>,
}

pub struct Waiting {
    pub window: Window,
    pub wants_fullscreen: bool,
    pub wanted_on: Option<Name>,
}

pub struct Pane {
    pub id: u64,
    pub window: Window,
    pub mode: Mode,
    pub is_fullscreen: bool,
    pub area: Area,
    pub space: u32,
    pub(crate) handle: Option<ForeignToplevelHandle>,
    pub(crate) look: Look,
    pub(crate) thickness: i32,
    pub(crate) aside: Option<u64>,
    pub(crate) came_from: u32,
    pub(crate) rule: Rule,
    pub(crate) bar: i32,
    pub(crate) is_stacked: bool,
    pub(crate) is_large: bool,
    pub(crate) tiles_again: bool,
    pub(crate) commits: u64,
    is_resized: bool,
    is_late: bool,
    pub(crate) asked: Option<(Serial, Duration)>,
    pub(crate) chosen: Option<Chosen>,
    base: Point<i32, Logical>,
    floating: Area,
    edges: Edges,
}

pub fn surface_of(window: &Window) -> Option<WlSurface> {
    window.wl_surface().map(std::borrow::Cow::into_owned)
}

fn with_border(size: Size<i32, Logical>, border: i32, bar: i32) -> Size<i32, Logical> {
    (size.w + 2 * border, size.h + 2 * border + bar).into()
}

fn inside(area: Area, border: i32, bar: i32) -> Area {
    let shrink = |length: i32, by: i32| (length - 2 * border - by).max(1);
    Area::new(
        area.loc + Point::from((border, border + bar)),
        (shrink(area.size.w, 0), shrink(area.size.h, bar)).into(),
    )
}

pub(crate) fn cascaded(mut area: Area, taken: &[Area], bounds: Area, step: i32) -> Area {
    let room = bounds.loc + bounds.size - area.size.to_point();
    let is_near = |one: i32, other: i32| (one - other).abs() < NEAR;
    let is_taken = |area: Area| {
        let mut taken = taken.iter();
        taken.any(|known| is_near(known.loc.x, area.loc.x) && is_near(known.loc.y, area.loc.y))
    };
    for _ in 0..taken.len() {
        if !is_taken(area) {
            break;
        }
        area.loc += (step, step).into();
        if area.loc.x > room.x || area.loc.y > room.y {
            area.loc = bounds.loc;
        }
    }
    area
}

pub(crate) fn centred(size: Size<i32, Logical>, around: Area, screen: Area) -> Area {
    let middle = |start: i32, length: i32, own: i32, screen: i32| {
        (start + (length - own) / 2).clamp(0, (screen - own).max(0))
    };
    let around = Area::new(around.loc - screen.loc, around.size);
    let x = middle(around.loc.x, around.size.w, size.w, screen.size.w);
    let y = middle(around.loc.y, around.size.h, size.h, screen.size.h);
    Area::new(screen.loc + Point::from((x, y)), size)
}

fn size_limits(window: &Window) -> (Size<i32, Logical>, Size<i32, Logical>) {
    match window.underlying_surface() {
        WindowSurface::Wayland(toplevel) => with_states(toplevel.wl_surface(), |states| {
            let mut cached = states.cached_state.get::<SurfaceCachedState>();
            let current = cached.current();
            (current.min_size, current.max_size)
        }),
        WindowSurface::X11(surface) => (
            surface.min_size().unwrap_or_default(),
            surface.max_size().unwrap_or_default(),
        ),
    }
}

fn is_dialog(surface: &X11Surface) -> bool {
    surface.is_modal()
        || surface.is_transient_for().is_some()
        || !matches!(
            surface.window_type(),
            None | Some(WmWindowType::Normal | WmWindowType::Desktop | WmWindowType::Dock)
        )
}

fn wants_to_float(window: &Window) -> bool {
    let (min, max) = size_limits(window);
    let has_fixed_size = min.w > 0 && min.h > 0 && min == max;
    has_fixed_size
        || match window.underlying_surface() {
            WindowSurface::Wayland(toplevel) => toplevel.parent().is_some(),
            WindowSurface::X11(surface) => is_dialog(surface),
        }
}

fn is_same_program(one: &Window, other: &Window) -> bool {
    match (one.underlying_surface(), other.underlying_surface()) {
        (WindowSurface::Wayland(one), WindowSurface::Wayland(other)) => one
            .wl_surface()
            .id()
            .same_client_as(&other.wl_surface().id()),
        (WindowSurface::X11(one), WindowSurface::X11(other)) => {
            one.is_transient_for() == Some(other.window_id())
                || (one.pid().is_some() && one.pid() == other.pid())
        }
        _ => false,
    }
}

impl Drag {
    pub(crate) fn carries(&self, pane: &Pane) -> Option<Point<i32, Logical>> {
        let is_carried = self.window == pane.window
            && self.edges.is_none()
            && pane.is_tiled()
            && !pane.is_fullscreen;
        is_carried.then(|| self.area.loc + self.moved - pane.area.loc)
    }
}

impl Pane {
    fn new(window: Window, mode: Mode, area: Area, thickness: i32, on: &Monitor) -> Self {
        Self {
            id: 0,
            window,
            mode,
            is_fullscreen: false,
            area,
            space: on.space,
            handle: None,
            look: Look::new(area.to_f64()),
            base: on.area.loc,
            thickness,
            aside: None,
            came_from: HIDDEN,
            rule: Rule::default(),
            bar: 0,
            is_stacked: false,
            is_large: false,
            tiles_again: false,
            commits: 0,
            is_resized: false,
            is_late: false,
            asked: None,
            chosen: None,
            floating: if mode == Mode::Floating {
                area
            } else {
                Area::default()
            },
            edges: Edges::default(),
        }
    }

    pub fn is_tiled(&self) -> bool {
        self.is_in_tree() && !self.is_stacked
    }

    pub(crate) fn is_in_tree(&self) -> bool {
        self.mode == Mode::Tiled
    }

    pub(crate) fn fills_the_screen(&self) -> bool {
        self.is_large && self.is_stacked && !self.is_hidden()
    }

    pub(crate) fn floating(&self) -> Area {
        self.floating
    }

    pub(crate) fn floats_at(&mut self, area: Area) {
        self.edges = Edges::default();
        self.floating = area;
    }

    pub(crate) fn float_in(&mut self, bounds: Area, screen: Area) {
        self.mode = Mode::Floating;
        self.edges = Edges::default();
        if self.floating.is_empty() {
            let size = (bounds.size.w * 2 / 3, bounds.size.h * 2 / 3).into();
            self.floating = centred(size, screen, screen);
        }
    }

    pub(crate) fn stand(&self) -> Stand {
        Stand {
            area: self.area,
            floating: self.floating,
            base: self.base,
            mode: self.mode,
            is_fullscreen: self.is_fullscreen,
            is_stacked: self.is_stacked,
            is_large: self.is_large,
            aside: self.aside,
            spot: self.area.to_f64(),
            frame: if self.is_fullscreen { 0.0 } else { 1.0 },
        }
    }

    pub(crate) fn takes(&mut self, stand: Stand) {
        self.area = stand.area;
        self.floating = stand.floating;
        self.base = stand.base;
        self.mode = stand.mode;
        self.is_fullscreen = stand.is_fullscreen;
        self.is_stacked = stand.is_stacked;
        self.is_large = stand.is_large;
        self.aside = stand.aside;
        self.edges = Edges::default();
        self.look.starts_at(stand.spot, stand.frame);
    }

    pub(crate) fn stands_on(&mut self, base: Point<i32, Logical>) {
        self.base = base;
    }

    fn follow_monitor(&mut self, monitor: Area) {
        if self.base == monitor.loc {
            return;
        }
        self.floating.loc += monitor.loc - self.base;
        self.base = monitor.loc;
        if !self.floating.is_empty() && !monitor.overlaps(self.floating) {
            self.floating = centred(self.floating.size, monitor, monitor);
        }
    }

    pub fn inside(&self) -> Area {
        if self.is_fullscreen {
            self.area
        } else {
            inside(self.area, self.thickness, self.bar)
        }
    }

    pub(crate) fn framed(&self) -> Area {
        if self.is_fullscreen {
            self.area
        } else {
            inside(self.area, self.thickness, 0)
        }
    }

    pub(crate) fn bar_area(&self) -> Option<Area> {
        let framed = self.framed();
        let size = (framed.size.w, self.bar).into();
        (self.bar > 0 && !self.is_fullscreen).then(|| Area::new(framed.loc, size))
    }

    fn surface_under(&self, at: Point<f64, Logical>, kinds: WindowSurfaceType) -> Option<Under> {
        let origin = self.origin();
        let (surface, offset) = self.window.surface_under(at - origin.to_f64(), kinds)?;
        Some((surface, (origin + offset).to_f64()))
    }

    pub fn origin(&self) -> Point<i32, Logical> {
        let inside = self.inside();
        let content = self.window.geometry();
        let spare = |length: i32, own: i32| {
            if self.is_fullscreen {
                ((length - own) / 2).max(0)
            } else {
                0
            }
        };
        let offset = Point::from((
            spare(inside.size.w, content.size.w),
            spare(inside.size.h, content.size.h),
        ));
        inside.loc + offset - content.loc
    }

    fn place_floating(&mut self, is_dragged: bool) {
        self.area = self.floating;
        let WindowSurface::Wayland(toplevel) = self.window.underlying_surface() else {
            return;
        };
        let size = with_border(self.window.geometry().size, self.thickness, self.bar);
        if self.edges.x < 0 {
            self.area.loc.x += self.floating.size.w - size.w;
        }
        if self.edges.y < 0 {
            self.area.loc.y += self.floating.size.h - size.h;
        }
        self.area.size = size;
        let told = toplevel.with_committed_state(|state| state.and_then(|state| state.size));
        if !is_dragged && told == Some(inside(self.floating, self.thickness, self.bar).size) {
            self.floating = self.area;
        }
    }

    fn still_draws(&self, now: Duration) -> bool {
        let (Some((serial, at)), Some(toplevel)) = (self.asked, self.window.toplevel()) else {
            return false;
        };
        let has_it = |known: &Option<ToplevelConfigure>| {
            known.as_ref().is_some_and(|known| known.serial >= serial)
        };
        if toplevel.with_cached_state(|state| has_it(&state.last_acked)) {
            return false;
        }
        let is_answered = with_states(toplevel.wl_surface(), |states| {
            let data = states.data_map.get::<XdgToplevelSurfaceData>();
            let data = data.and_then(|data| data.lock().ok());
            data.is_some_and(|data| has_it(&data.last_acked))
        });
        now.saturating_sub(at) < if is_answered { UNDRAWN } else { UNANSWERED }
    }

    fn tell(&mut self, bounds: Size<i32, Logical>, now: Duration, is_resizing: bool) {
        self.is_late = is_resizing && self.still_draws(now);
        if self.is_late {
            return;
        }
        let wanted = if self.is_fullscreen {
            self.area
        } else if self.is_tiled() || self.fills_the_screen() {
            inside(self.area, self.thickness, self.bar)
        } else {
            inside(self.floating, self.thickness, self.bar)
        };
        match self.window.underlying_surface() {
            WindowSurface::Wayland(toplevel) => {
                self.suggest(toplevel, Some(wanted.size), bounds);
                if toplevel.is_initial_configure_sent()
                    && let Some(serial) = toplevel.send_pending_configure()
                {
                    self.asked = Some((serial, now));
                }
            }
            WindowSurface::X11(surface) => {
                let _ = surface.set_fullscreen(self.is_fullscreen);
                let _ = surface.set_maximized(self.fills_the_screen());
                if surface.last_configure() != wanted {
                    let _ = surface.configure(wanted);
                }
            }
        }
    }

    fn suggest(
        &self,
        toplevel: &ToplevelSurface,
        size: Option<Size<i32, Logical>>,
        bounds: Size<i32, Logical>,
    ) {
        let is_tiled = self.is_tiled() && !self.is_fullscreen;
        let whole = [
            (xdg_toplevel::State::Fullscreen, self.is_fullscreen),
            (xdg_toplevel::State::Maximized, self.fills_the_screen()),
            (xdg_toplevel::State::Resizing, self.is_resized),
        ];
        let sides = TILED.into_iter().map(|side| (side, is_tiled));
        toplevel.with_pending_state(|state| {
            state.size = size;
            state.bounds = Some(bounds);
            for (name, is_set) in sides.chain(whole) {
                if is_set {
                    state.states.set(name);
                } else {
                    state.states.unset(name);
                }
            }
        });
    }
}

impl State {
    fn repaint(&mut self) {
        if self.restyle() {
            self.arrange();
        } else {
            self.follow_places();
        }
    }

    fn follow_places(&mut self) {
        let (now, pace) = (self.now(), Pace::of(&self.config.animations));
        let jumps = self.jumps || self.drag.is_some();
        let known: Vec<(bool, Option<Animation>)> = self
            .panes
            .iter()
            .map(|pane| {
                let is_opening = pane.is_new() && self.is_visible(pane);
                let opening = is_opening.then(|| self.opening_for(pane)).flatten();
                (self.is_visible(pane), opening)
            })
            .collect();
        for (pane, (is_shown, opening)) in self.panes.iter_mut().zip(known) {
            pane.follow(now, pace, is_shown, jumps, opening.as_ref());
        }
    }

    pub(crate) fn keep_styles_fresh(&mut self) {
        if self.restyle() {
            self.arrange();
        }
    }

    pub fn focused(&self) -> Option<&Window> {
        self.focused.as_ref()
    }

    pub fn pane(&self, window: &Window) -> Option<&Pane> {
        self.panes.iter().find(|pane| pane.window == *window)
    }

    pub(crate) fn pane_mut(&mut self, window: &Window) -> Option<&mut Pane> {
        self.panes.iter_mut().find(|pane| pane.window == *window)
    }

    pub fn fullscreen_in(&self, space: u32) -> Option<&Pane> {
        self.panes
            .iter()
            .find(|pane| pane.is_fullscreen && pane.space == space)
    }

    pub(crate) fn is_covered(&self, pane: &Pane) -> bool {
        self.fullscreen_in(pane.space).is_some_and(|full| {
            full.window != pane.window
                && (pane.is_in_tree() || !is_same_program(&pane.window, &full.window))
        })
    }

    pub(crate) fn is_behind_a_tab(&self, pane: &Pane) -> bool {
        pane.is_tiled()
            && self
                .space(pane.space)
                .is_some_and(|space| !space.tiles.shows(&pane.window))
    }

    pub fn is_visible(&self, pane: &Pane) -> bool {
        self.is_shown(pane.space) && !self.is_covered(pane) && !self.is_behind_a_tab(pane)
    }

    fn opens_over_fullscreen(&self, window: &Window, space: u32) -> bool {
        self.fullscreen_in(space).is_some_and(|full| {
            let (_, app) = names(&full.window);
            self.config.windows.is_over_fullscreen(&app) && is_same_program(window, &full.window)
        })
    }

    pub fn front_to_back(&self) -> impl Iterator<Item = &Pane> {
        let is_above = |pane: &&Pane| !pane.is_tiled() && !pane.is_fullscreen;
        let above = self.panes.iter().rev().filter(is_above);
        let below = self.panes.iter().filter(move |pane| !is_above(pane));
        above.chain(below).filter(|pane| self.is_visible(pane))
    }

    pub fn waiting_window(&self, surface: &WlSurface) -> Option<Window> {
        self.waiting
            .iter()
            .find(|waiting| surface_of(&waiting.window).as_ref() == Some(surface))
            .map(|waiting| waiting.window.clone())
    }

    pub fn pane_of(&self, surface: &WlSurface) -> Option<&Pane> {
        self.panes
            .iter()
            .find(|pane| surface_of(&pane.window).as_ref() == Some(surface))
    }

    pub(crate) fn last_tiled_in(&self, space: u32) -> Option<&Window> {
        self.recent.iter().rev().find(|window| {
            self.pane(window)
                .is_some_and(|pane| pane.is_in_tree() && pane.space == space)
        })
    }

    pub(crate) fn rule_for(&self, window: &Window) -> Rule {
        let (title, app) = names(window);
        Rule::over(&self.config.window, &app, &title)
    }

    fn space_by_rule(&self, window: &Window) -> Option<u32> {
        let (_, app) = names(window);
        let mut rules = self.config.rules.iter();
        let own = rules.find(|(name, _)| name.eq_ignore_ascii_case(&app));
        let own = own.map(|(_, number)| *number);
        self.rule_for(window).workspace.or(own)
    }

    fn target(&self, window: &Window, wants_fullscreen: bool) -> u32 {
        let waiting = self
            .waiting
            .iter()
            .find(|waiting| waiting.window == *window);
        let wanted = waiting
            .and_then(|waiting| waiting.wanted_on.as_ref())
            .and_then(|name| self.monitor_named(name));
        let parent = || {
            let space = self.parent_of(window)?.space;
            Some(space).filter(|space| self.is_shown(*space))
        };
        let covered = || {
            let own = window.x11_surface()?.last_configure();
            self.monitors
                .iter()
                .find(|monitor| own.contains_rect(monitor.area))
        };
        let program = || {
            self.monitors
                .iter()
                .find(|monitor| self.opens_over_fullscreen(window, monitor.space))
        };
        let place = || {
            covered()
                .filter(|_| wants_fullscreen)
                .or_else(program)
                .unwrap_or_else(|| self.active_monitor())
                .space
        };
        wanted
            .map(|monitor| monitor.space)
            .or_else(parent)
            .or_else(|| self.space_by_rule(window))
            .unwrap_or_else(place)
    }

    pub(crate) fn parent_of(&self, window: &Window) -> Option<&Pane> {
        self.panes.iter().find(|pane| {
            match (
                window.underlying_surface(),
                pane.window.underlying_surface(),
            ) {
                (WindowSurface::Wayland(own), WindowSurface::Wayland(other)) => {
                    own.parent().as_ref() == Some(other.wl_surface())
                }
                (WindowSurface::X11(own), WindowSurface::X11(other)) => {
                    own.is_transient_for() == Some(other.window_id())
                }
                _ => false,
            }
        })
    }

    fn plan(&self, window: &Window, place: Option<&Place>, wants_fullscreen: bool) -> Pane {
        let space = place.map_or_else(
            || self.target(window, wants_fullscreen),
            |place| place.space,
        );
        let space = Some(space).filter(|space| *space != HIDDEN);
        let space = space.map_or(HIDDEN, |space| self.reachable(space));
        let monitor = self.home_of(space);
        let screen = monitor.area;
        let is_over =
            place.is_none() && !wants_fullscreen && self.opens_over_fullscreen(window, space);
        let rule = self.rule_for(window);
        let floats = match place {
            Some(place) => place.floats || wants_to_float(window),
            None => rule.floats().unwrap_or_else(|| wants_to_float(window)),
        };
        let before = place.filter(|place| place.floats).map(Place::floating);
        let before = before.filter(|area| !area.is_empty());
        let is_stacked = self.way_of(space) == Way::Stacked;
        let (border, bar) = self.sizes_for(window, space, &rule, !(floats || is_over));
        let content = match window.underlying_surface() {
            WindowSurface::Wayland(_) => window.geometry().size,
            WindowSurface::X11(surface) => surface.last_configure().size,
        };
        let content = rule.size.map_or(content, Size::from);
        let size = with_border(content, border, bar);
        let mut pane = if let Some(area) = before {
            Pane::new(window.clone(), Mode::Floating, area, border, monitor)
        } else if is_stacked && !(floats || is_over) {
            let bounds = self.workarea(space);
            let size = (size.w.min(bounds.size.w), size.h.min(bounds.size.h)).into();
            let area = self.place_in_stack(size, space, bounds);
            let mut pane = Pane::new(window.clone(), Mode::Tiled, area, border, monitor);
            pane.floating = area;
            pane
        } else if floats || is_over {
            let parent = self.parent_of(window).filter(|pane| pane.space == space);
            let around = parent.map_or(screen, |pane| pane.area);
            let area = rule
                .placed(size, screen)
                .unwrap_or_else(|| centred(size, around, screen));
            Pane::new(window.clone(), Mode::Floating, area, border, monitor)
        } else {
            let (bounds, gap) = (self.workarea(space), self.gap_in(space));
            let mut tiles = self
                .space(space)
                .map_or_else(|| self.tiles_for(space), |space| space.tiles.clone());
            let beside = self.last_tiled_in(space);
            tiles.insert(window, beside, bounds, gap);
            tiles.follow(window);
            let area = tiles
                .areas(bounds, gap)
                .into_iter()
                .find(|(known, _)| known == window)
                .map_or(bounds, |(_, area)| area);
            Pane::new(window.clone(), Mode::Tiled, area, border, monitor)
        };
        pane.space = space;
        pane.rule = rule;
        pane.bar = bar;
        pane.is_stacked = is_stacked;
        if let Some(place) = place {
            if !place.floating().is_empty() {
                pane.floats_at(place.floating());
                pane.stands_on(place.base.into());
            }
            pane.aside = place.aside;
            pane.came_from = place.came_from;
            pane.is_large = place.is_large;
            pane.tiles_again = place.tiles_again;
        }
        if !pane.is_tiled() && !pane.floating.is_empty() {
            pane.area = pane.floating;
        }
        if wants_fullscreen {
            pane.is_fullscreen = true;
            pane.area = screen;
        }
        pane
    }

    fn opens_fullscreen(&self, window: &Window, place: Option<&Place>, asks: bool) -> bool {
        match place {
            Some(place) => asks || place.is_fullscreen,
            None => self.rule_for(window).fullscreen.unwrap_or(asks),
        }
    }

    pub fn introduce(&self, window: &Window) {
        let wants_fullscreen = self
            .waiting
            .iter()
            .any(|waiting| waiting.window == *window && waiting.wants_fullscreen);
        let place = self.place_for(window).map(|(_, place)| place);
        let wants_fullscreen = self.opens_fullscreen(window, place.as_ref(), wants_fullscreen);
        let mut pane = self.plan(window, place.as_ref(), wants_fullscreen);
        let bounds = self.workarea(pane.space).size;
        match window.underlying_surface() {
            WindowSurface::Wayland(toplevel) => {
                let has_size = pane.is_fullscreen
                    || pane.is_tiled()
                    || pane.rule.size.is_some()
                    || place.is_some_and(|place| !place.floating().is_empty());
                let size = has_size.then(|| pane.inside().size);
                pane.suggest(toplevel, size, bounds);
                toplevel.send_configure();
            }
            WindowSurface::X11(_) => pane.tell(bounds, self.now(), false),
        }
    }

    pub fn map(&mut self, window: &Window) {
        let wants_fullscreen = window.x11_surface().is_some_and(X11Surface::is_fullscreen)
            || self
                .waiting
                .iter()
                .any(|waiting| waiting.window == *window && waiting.wants_fullscreen);
        let place = self.place_for(window);
        let known = place.as_ref().map(|(_, place)| place);
        let beside = known.and_then(|place| self.tab_beside(place));
        let wants_fullscreen =
            beside.is_none() && self.opens_fullscreen(window, known, wants_fullscreen);
        let mut pane = self.plan(window, known, wants_fullscreen);
        self.waiting.retain(|waiting| waiting.window != *window);
        if beside.is_some() {
            pane.space = HIDDEN;
        }
        let number = pane.space;
        if number != HIDDEN {
            self.open_space(number);
        }
        if let Some((at, _)) = &place {
            self.fill_place(*at, window);
        }
        let is_elsewhere = number != self.active_monitor().space
            && self.parent_of(window).is_none()
            && self.space_by_rule(window) == Some(number);
        let (may_focus, goes_aside) = (
            pane.rule.focus != Some(false),
            place.is_none() && pane.rule.aside == Some(true),
        );
        let takes_focus = match &place {
            Some((_, place)) => self.takes_focus_again(place, &pane),
            None => may_focus && !is_elsewhere && (wants_fullscreen || !self.is_covered(&pane)),
        };
        self.windows_seen += 1;
        pane.id = self.windows_seen;
        let is_in_tree = pane.is_in_tree() && number != HIDDEN;
        let is_back = is_in_tree
            && place
                .as_ref()
                .is_some_and(|(_, place)| self.return_to_tree(window, place));
        if is_in_tree && !is_back {
            let beside = self.last_tiled_in(number).cloned();
            let (bounds, gap) = (self.workarea(number), self.gap_in(number));
            if let Some(space) = self.space_mut(number) {
                space.tiles.insert(window, beside.as_ref(), bounds, gap);
            }
        }
        if wants_fullscreen {
            self.leave_fullscreen_in(number);
        }
        self.panes.push(pane);
        self.announce(window);
        self.show_on_output(window);
        if takes_focus {
            self.arrange();
            self.focus(Some(window.clone()));
        } else {
            let at = self.recent.len().saturating_sub(1);
            self.recent.insert(at, window.clone());
            self.arrange();
        }
        if let Some((_, place)) = &place {
            if let Some(beside) = &beside {
                self.return_to_tabs(window, beside, place);
            }
            self.put_in_order(window, place);
        }
        if goes_aside {
            self.put_aside(window);
        }
    }

    pub fn unmap(&mut self, window: &Window) {
        if let Some(next) = self.next_tab_after(window) {
            self.turn_to_tab(&next);
        }
        self.tabs.leave(window);
        let had_focus = self.focused() == Some(window);
        let number = self.pane(window).map(|pane| pane.space);
        self.waiting.retain(|waiting| waiting.window != *window);
        self.shown_again.retain(|(known, _)| known != window);
        self.free_place(window);
        self.leave_window(window);
        let Some(at) = self.panes.iter().position(|pane| pane.window == *window) else {
            return;
        };
        if let Some(handle) = self.panes.remove(at).handle {
            self.protocols.windows.remove_toplevel(&handle);
        }
        self.drop_captures();
        self.recent.retain(|known| known != window);
        for space in &mut self.spaces {
            space.tiles.remove(window);
        }
        if let Some(number) = number
            && let Some(next) = self.last_tiled_in(number).cloned()
            && let Some(space) = self.space_mut(number)
        {
            space.tiles.follow(&next);
        }
        if self.hovered.as_ref() == Some(window) {
            self.hovered = None;
        }
        if self
            .drag
            .as_ref()
            .is_some_and(|drag| drag.window == *window)
        {
            self.drag = None;
        }
        self.arrange();
        if had_focus {
            let next = number.and_then(|number| self.last_used_in(number));
            self.focus(next);
        }
    }

    pub fn arrange(&mut self) {
        self.list_spaces();
        self.restyle();
        let places: Vec<Room> = self
            .spaces
            .iter()
            .map(|space| {
                let bounds = self.workarea(space.number);
                let gap = self.gap_in(space.number);
                Room {
                    space: space.number,
                    is_stacked: space.tiles.way == Way::Stacked,
                    screen: self.monitor_of(space.number).area,
                    bounds,
                    tiles: space.tiles.areas(bounds, gap),
                }
            })
            .collect();
        self.place_new_in_stacks();
        let dragged = self.drag.as_ref().map(|drag| drag.window.clone());
        let (is_resizing, now) = (self.is_resizing(), self.now());
        for pane in &mut self.panes {
            let Some(room) = places.iter().find(|room| room.space == pane.space) else {
                continue;
            };
            pane.is_stacked = room.is_stacked;
            pane.is_resized = is_resizing && dragged.as_ref() == Some(&pane.window);
            pane.follow_monitor(room.screen);
            let mut tiles = room.tiles.iter();
            if pane.is_fullscreen {
                pane.area = room.screen;
            } else if pane.fills_the_screen() {
                pane.area = room.bounds;
            } else if !pane.is_tiled() {
                pane.place_floating(dragged.as_ref() == Some(&pane.window));
            } else if let Some((_, area)) = tiles.find(|(known, _)| *known == pane.window) {
                pane.area = *area;
            }
            pane.tell(room.bounds.size, now, is_resizing);
        }
        self.follow_places();
        let ground = self.look.ground;
        for monitor in &mut self.monitors {
            let size = monitor.area.size;
            monitor.backdrop.update(size, [0.0, 0.0, 0.0, 1.0]);
            monitor.ground.update(size, ground);
        }
        self.redraw = true;
        self.is_pointer_stale = true;
    }

    fn is_resizing(&self) -> bool {
        self.drag.as_ref().is_some_and(|drag| drag.edges.is_some())
    }

    pub(crate) fn tell_late_sizes(&mut self) {
        let (is_resizing, now) = (self.is_resizing(), self.now());
        let is_ready = |pane: &Pane| pane.is_late && !(is_resizing && pane.still_draws(now));
        if self.panes.iter().any(is_ready) {
            self.arrange();
        }
        if self.looks_for_late_sizes || !self.panes.iter().any(|pane| pane.is_late) {
            return;
        }
        let timer = Timer::from_duration(UNDRAWN);
        let waiting = self.handle.insert_source(timer, |_, (), state| {
            state.looks_for_late_sizes = false;
            TimeoutAction::Drop
        });
        self.looks_for_late_sizes = waiting.is_ok();
    }

    pub fn follow_size(&mut self, window: &Window) {
        let is_dragged = self
            .drag
            .as_ref()
            .is_some_and(|drag| drag.window == *window);
        let (now, animations) = (self.now(), self.config.animations.clone());
        if let Some(pane) = self.pane_mut(window)
            && !pane.is_tiled()
            && !pane.fills_the_screen()
            && !pane.is_fullscreen
            && window.is_wayland()
        {
            pane.place_floating(is_dragged);
            pane.follow_client(now, &animations);
        }
    }

    pub fn focus(&mut self, window: Option<Window>) {
        self.focus_and(window, true);
    }

    pub(crate) fn focus_below_the_pointer(&mut self, window: Option<Window>) {
        let stays = window
            .as_ref()
            .and_then(|window| self.pane(window))
            .is_some_and(|pane| {
                let space = self.space(pane.space);
                pane.is_stacked || space.is_some_and(|space| space.tiles.is_strip())
            });
        self.focus_and(window, !stays);
    }

    pub(crate) fn raise(&mut self, window: &Window) {
        self.dodge(window);
        if let Some(at) = self.panes.iter().position(|pane| pane.window == *window) {
            let pane = self.panes.remove(at);
            self.panes.push(pane);
        }
        if let (Some(surface), Some(xwm)) = (window.x11_surface(), &mut self.xwm) {
            let _ = xwm.raise_window(surface);
        }
        let space = self.pane(window).filter(|pane| pane.is_in_tree());
        let space = space.map(|pane| pane.space);
        if let Some(space) = space.and_then(|number| self.space_mut(number))
            && space.tiles.follow(window)
        {
            self.arrange();
        }
        self.redraw = true;
        self.is_pointer_stale = true;
    }

    pub(crate) fn bring_forward(&mut self, window: &Window) {
        let is_last = self.panes.last().map(|pane| &pane.window) == Some(window);
        let Some(pane) = self.pane(window) else {
            return;
        };
        let space = self.space(pane.space);
        let is_strip = space.is_some_and(|space| space.tiles.is_strip());
        if is_strip || (pane.is_stacked && !is_last) {
            self.raise(window);
        }
    }

    fn focus_and(&mut self, window: Option<Window>, raises: bool) {
        if self.focused != window {
            self.recorder = None;
        }
        self.focused.clone_from(&window);
        self.panel = None;
        if let Some(window) = &window {
            self.recent.retain(|known| known != window);
            self.recent.push(window.clone());
            if raises {
                self.raise(window);
            }
        }
        self.repaint();
        for pane in &self.panes {
            let is_active = window.as_ref() == Some(&pane.window);
            pane.window.set_activated(is_active);
            if let Some(toplevel) = pane.window.toplevel()
                && toplevel.is_initial_configure_sent()
            {
                toplevel.send_pending_configure();
            }
        }
        if self.keyboard.is_grabbed() {
            self.close_menus(window.as_ref());
        }
        self.redraw = true;
        self.is_pointer_stale = true;
        self.give_keys();
    }

    pub(crate) fn give_keys(&mut self) {
        let wanted = if self.is_locked() {
            self.focus_of_lock()
        } else {
            self.panel_with_keys()
                .map(Focus::Panel)
                .or_else(|| self.focused.clone().map(Focus::Window))
        };
        let keyboard = self.keyboard.clone();
        keyboard.set_focus(self, wanted, SERIAL_COUNTER.next_serial());
        self.update_lock();
    }

    pub(crate) fn close_menus(&mut self, next: Option<&Window>) {
        for pane in &self.panes {
            let Some(surface) = surface_of(&pane.window).filter(|_| Some(&pane.window) != next)
            else {
                continue;
            };
            for (popup, _) in PopupManager::popups_for_surface(&surface) {
                let _ = PopupManager::dismiss_popup(&surface, &popup);
            }
        }
        let (keyboard, pointer) = (self.keyboard.clone(), self.pointer.clone());
        keyboard.unset_grab(self);
        pointer.unset_grab(self, SERIAL_COUNTER.next_serial(), InputTime::now());
    }

    pub fn close_focused(&self) {
        if self.close_panel() {
            return;
        }
        if let Some(window) = self.focused() {
            close(window);
        }
    }

    pub fn show(&mut self, window: &Window) {
        self.take_back(window);
        let Some(pane) = self.pane(window) else {
            return;
        };
        let number = pane.space;
        if !self.is_shown(number) {
            self.go_to_space(number);
        }
        if self.pane(window).is_some_and(|pane| !self.is_visible(pane)) {
            self.leave_fullscreen_in(number);
            self.arrange();
        }
        self.focus(Some(window.clone()));
        self.bring_pointer_to(window);
    }

    pub fn place(&mut self, window: &Window, area: Area) -> bool {
        let Some(pane) = self
            .pane_mut(window)
            .filter(|pane| !pane.is_tiled() && !pane.is_fullscreen)
        else {
            return false;
        };
        pane.edges = Edges::default();
        pane.is_large = false;
        pane.floating = area;
        self.adopt(window);
        self.arrange();
        true
    }

    pub(crate) fn leave_fullscreen_in(&mut self, space: u32) {
        for pane in self.panes.iter_mut().filter(|pane| pane.space == space) {
            pane.is_fullscreen = false;
        }
    }

    pub fn set_fullscreen_on(&mut self, window: &Window, monitor: Option<Name>) {
        if let Some(waiting) = self
            .waiting
            .iter_mut()
            .find(|waiting| waiting.window == *window)
        {
            waiting.wanted_on = monitor;
        } else if self.pane(window).is_some_and(|pane| !pane.is_hidden())
            && let Some(space) = monitor
                .and_then(|name| self.monitor_named(&name))
                .map(|monitor| monitor.space)
        {
            self.put_in_space(window, space);
        }
        self.set_fullscreen(window, true);
    }

    pub fn set_fullscreen(&mut self, window: &Window, is_fullscreen: bool) {
        if let Some(waiting) = self
            .waiting
            .iter_mut()
            .find(|waiting| waiting.window == *window)
        {
            waiting.wants_fullscreen = is_fullscreen;
            let is_introduced = window
                .toplevel()
                .is_none_or(ToplevelSurface::is_initial_configure_sent);
            if is_introduced {
                self.introduce(window);
            }
            return;
        }
        let Some(pane) = self.pane(window).filter(|pane| !pane.is_hidden()) else {
            return;
        };
        let number = pane.space;
        if pane.is_fullscreen != is_fullscreen {
            self.leave_fullscreen_in(number);
            if let Some(pane) = self.pane_mut(window) {
                pane.is_fullscreen = is_fullscreen;
                pane.chosen = None;
            }
            self.arrange();
            if is_fullscreen {
                self.focus(Some(window.clone()));
            }
        } else if let Some(toplevel) = window.toplevel() {
            toplevel.send_configure();
        }
    }

    pub fn toggle_fullscreen(&mut self) {
        if let Some(window) = self.focused().cloned() {
            self.toggle_fullscreen_of(&window);
        }
    }

    pub fn toggle_fullscreen_of(&mut self, window: &Window) {
        let is_fullscreen = self.pane(window).is_some_and(|pane| pane.is_fullscreen);
        self.choose_fullscreen(window, !is_fullscreen);
    }

    pub fn toggle_floating(&mut self) {
        if let Some(window) = self.focused().cloned() {
            self.toggle_floating_of(&window);
        }
    }

    pub fn toggle_floating_of(&mut self, window: &Window) {
        let pane = self.pane(window).filter(|pane| !pane.is_stacked);
        let Some(number) = pane.map(|pane| pane.space) else {
            return;
        };
        let monitor = self.monitor_of(number);
        let screen = monitor.area;
        let (bounds, gap) = (self.workarea(number), self.gap_in(number));
        let beside = self
            .recent
            .iter()
            .rev()
            .find(|other| {
                *other != window
                    && self
                        .pane(other)
                        .is_some_and(|pane| pane.is_in_tree() && pane.space == number)
            })
            .cloned();
        let Some(pane) = self.pane_mut(window).filter(|pane| !pane.is_fullscreen) else {
            return;
        };
        if pane.mode == Mode::Tiled {
            pane.float_in(bounds, screen);
            if let Some(space) = self.space_mut(number) {
                space.tiles.remove(window);
            }
        } else {
            pane.mode = Mode::Tiled;
            pane.aside = None;
            if let Some(space) = self.space_mut(number) {
                space.tiles.insert(window, beside.as_ref(), bounds, gap);
            }
        }
        self.arrange();
    }

    pub fn start_drag(&mut self, window: &Window, button: u32, edges: Option<Edges>) -> bool {
        let start = self.pointer.current_location();
        let Some(pane) = self.pane(window).filter(|pane| !pane.is_fullscreen) else {
            return false;
        };
        if pane.fills_the_screen() && edges.is_some() {
            return false;
        }
        let (area, is_tiled) = (pane.area, pane.is_tiled());
        let dividers = match edges {
            Some(edges) if is_tiled => self.dividers(pane, edges),
            _ => Vec::new(),
        };
        if is_tiled && edges.is_some() && dividers.is_empty() {
            return false;
        }
        let is_free = |pane: &&mut Pane| !is_tiled && !pane.fills_the_screen();
        if let Some(pane) = self.pane_mut(window).filter(is_free) {
            pane.edges = edges.unwrap_or_default();
            pane.floating = area;
        }
        self.drag = Some(Drag {
            window: window.clone(),
            button,
            start,
            area,
            edges,
            moved: Point::default(),
            dividers,
        });
        true
    }

    fn dividers(&self, pane: &Pane, edges: Edges) -> Vec<(Split, Handle)> {
        let Some(space) = self.spaces.iter().find(|space| space.number == pane.space) else {
            return Vec::new();
        };
        let (bounds, gap) = (self.workarea(pane.space), self.gap_in(pane.space));
        [(Split::SideBySide, edges.x), (Split::Stacked, edges.y)]
            .into_iter()
            .filter_map(|(split, side)| {
                let find = |side| space.tiles.divider(&pane.window, split, side, bounds, gap);
                Some((split, find(side).or_else(|| find(-side))?))
            })
            .collect()
    }

    pub(crate) fn carried(&self, pane: &Pane) -> Option<Point<i32, Logical>> {
        self.drag.as_ref()?.carries(pane)
    }

    pub fn border_under(&self, at: Point<f64, Logical>) -> Option<(Window, Edges)> {
        let monitor = self.monitor_at(at);
        if !self.config.windows.resize_on_border
            || self.is_locked()
            || self.fullscreen_in(monitor.space).is_some()
            || self.panel_above(monitor, at).is_some()
            || self.is_below_a_menu(at)
        {
            return None;
        }
        let is_inside = |pane: &Pane| pane.framed().to_f64().contains(at);
        let reach = (self.gap_in(monitor.space) / 2).max(1);
        let hit = self.pane_under(at);
        let is_large = |pane: &Pane| pane.fills_the_screen();
        let pane = match hit {
            Some(pane) if is_inside(pane) || is_large(pane) => return None,
            Some(pane) => pane,
            None => self.front_to_back().find(|pane| {
                if !self.reaches(pane, monitor) {
                    return false;
                }
                let mut near = pane.area;
                near.loc -= (reach, reach).into();
                near.size += (2 * reach, 2 * reach).into();
                near.to_f64().contains(at)
            })?,
        };
        let inside = pane.framed().to_f64();
        let end = inside.loc + inside.size.to_point();
        let side = |at: f64, start: f64, end: f64, reach: f64| {
            i32::from(at >= end - reach) - i32::from(at < start + reach)
        };
        let mut edges = Edges {
            x: side(at.x, inside.loc.x, end.x, 0.0),
            y: side(at.y, inside.loc.y, end.y, 0.0),
        };
        if edges.x == 0 {
            edges.x = side(at.x, inside.loc.x, end.x, CORNER);
        } else if edges.y == 0 {
            edges.y = side(at.y, inside.loc.y, end.y, CORNER);
        }
        let can_move = !pane.is_tiled() || !self.dividers(pane, edges).is_empty();
        can_move.then(|| (pane.window.clone(), edges))
    }

    pub(crate) fn turn_split(&mut self) {
        if let Some(window) = self.focused().cloned()
            && let Some(number) = self.pane(&window).map(|pane| pane.space)
            && let Some(space) = self.space_mut(number)
        {
            space.tiles.turn(&window);
            self.arrange();
        }
    }

    pub(crate) fn focus_next(&mut self) {
        let space = self.active_monitor().space;
        let mut known: Vec<(u64, Window)> = self
            .panes
            .iter()
            .filter(|pane| pane.space == space && !self.is_covered(pane))
            .map(|pane| (pane.id, pane.window.clone()))
            .collect();
        known.sort_by_key(|(id, _)| *id);
        let focused = self.focused().and_then(|window| self.pane(window));
        let from = focused.map_or(0, |pane| pane.id);
        let next = known.iter().find(|(id, _)| *id > from).or(known.first());
        if let Some((_, window)) = next.cloned() {
            self.show(&window);
        }
    }

    pub(crate) fn focus_last(&mut self) {
        let focused = self.focused();
        let mut recent = self.recent.iter().rev();
        let is_next = |window: &&Window| {
            Some(*window) != focused && self.pane(window).is_none_or(|pane| !pane.is_aside())
        };
        if let Some(window) = recent.find(is_next).cloned() {
            self.show(&window);
        }
    }

    pub fn nearest_edges(&self, window: &Window, at: Point<f64, Logical>) -> Edges {
        let area = self.pane(window).map(|pane| pane.area).unwrap_or_default();
        let middle = area.to_f64().loc + area.size.to_f64().downscale(2.0).to_point();
        let side = |at: f64, middle: f64| if at < middle { -1 } else { 1 };
        Edges {
            x: side(at.x, middle.x),
            y: side(at.y, middle.y),
        }
    }

    pub fn drag_to(&mut self, at: Point<f64, Logical>) {
        let Some(drag) = &mut self.drag else {
            return;
        };
        let moved: Point<i32, Logical> = (at - drag.start).to_i32_round();
        let (window, is_pull) = (drag.window.clone(), drag.edges.is_none());
        if self.pane(&window).is_some_and(Pane::fills_the_screen) {
            if !is_pull || moved.x.abs().max(moved.y.abs()) < PULLED {
                return;
            }
            self.pull_down(&window, at);
        }
        self.forget_click(moved);
        let Some(drag) = &mut self.drag else {
            return;
        };
        let moved: Point<i32, Logical> = (at - drag.start).to_i32_round();
        drag.moved = moved;
        let mut area = drag.area;
        let own = self.panes.iter().find(|pane| pane.window == window);
        let (border, bar) = own.map_or((0, 0), |pane| (pane.thickness, pane.bar));
        if let Some(edges) = drag.edges {
            let (min, max) = size_limits(&window);
            let limit = |length: i32, smallest: i32, min: i32, max: i32, extra: i32| {
                let min = smallest.max(min + extra);
                let max = if max > 0 { max + extra } else { i32::MAX };
                length.clamp(min, max.max(min))
            };
            let (wide, high) = (
                area.size.w + moved.x * edges.x,
                area.size.h + moved.y * edges.y,
            );
            area.size = (
                limit(wide, SMALLEST.0, min.w, max.w, 2 * border),
                limit(high, SMALLEST.1 + bar, min.h, max.h, 2 * border + bar),
            )
                .into();
            if edges.x < 0 {
                area.loc.x += drag.area.size.w - area.size.w;
            }
            if edges.y < 0 {
                area.loc.y += drag.area.size.h - area.size.h;
            }
        } else {
            area.loc += moved;
        }
        let is_moved = drag.edges.is_none();
        if !drag.dividers.is_empty() {
            let dividers = drag.dividers.clone();
            let number = self.pane(&window).map(|pane| pane.space);
            if let Some(space) = number.and_then(|number| self.space_mut(number)) {
                for (split, divider) in &dividers {
                    let by = match split {
                        Split::SideBySide => moved.x,
                        Split::Stacked => moved.y,
                    };
                    space.tiles.move_divider(divider, by);
                }
            }
            self.arrange();
            return;
        }
        if self.pane(&window).is_none_or(Pane::is_tiled) {
            self.redraw = true;
            return;
        }
        let now = self.now();
        if let Some(pane) = self.pane_mut(&window) {
            pane.floating = area;
            if !is_moved && pane.still_draws(now) {
                pane.is_late = true;
                return;
            }
        }
        if is_moved && self.can_go_along(&window) {
            self.adopt(&window);
        }
        self.arrange();
    }

    pub fn move_floating(&mut self, window: &Window, content: Area) -> bool {
        let Some(pane) = self
            .pane_mut(window)
            .filter(|pane| !pane.is_tiled() && !pane.fills_the_screen() && !pane.is_fullscreen)
        else {
            return false;
        };
        pane.floating = Area::new(
            content.loc - Point::from((pane.thickness, pane.thickness + pane.bar)),
            with_border(content.size, pane.thickness, pane.bar),
        );
        let (wanted, space) = (pane.floating, pane.space);
        let is_seen = |screen: Area| {
            let shown = screen.intersection(wanted);
            shown.is_some_and(|shown| shown.size.w >= SEEN && shown.size.h >= SEEN)
        };
        if !self.areas().into_iter().any(is_seen) {
            let screen = self.monitor_of(space).area;
            if let Some(pane) = self.pane_mut(window) {
                pane.floating = centred(wanted.size, screen, screen);
            }
        }
        self.adopt(window);
        self.arrange();
        true
    }

    pub fn window_under(&self, at: Point<f64, Logical>) -> Option<&Window> {
        let monitor = self.monitor_at(at);
        if self.is_locked()
            || self.panel_above(monitor, at).is_some()
            || self.unmanaged_under(at).is_some()
        {
            return None;
        }
        self.popup_under(at)
            .map(|(pane, _)| pane)
            .or_else(|| self.pane_under(at))
            .map(|pane| &pane.window)
    }

    fn unmanaged_under(&self, at: Point<f64, Logical>) -> Option<Under> {
        self.unmanaged.iter().rev().find_map(|surface| {
            let origin = surface.last_configure().loc;
            let (surface, offset) =
                surface.surface_under(at - origin.to_f64(), (0, 0), WindowSurfaceType::ALL)?;
            Some((surface, (origin + offset).to_f64()))
        })
    }

    fn popup_under(&self, at: Point<f64, Logical>) -> Option<(&Pane, Under)> {
        let popups = WindowSurfaceType::POPUP | WindowSurfaceType::SUBSURFACE;
        self.front_to_back()
            .find_map(|pane| Some((pane, pane.surface_under(at, popups)?)))
    }

    pub(crate) fn is_below_a_menu(&self, at: Point<f64, Logical>) -> bool {
        self.unmanaged_under(at).is_some() || self.popup_under(at).is_some()
    }

    pub(crate) fn reaches(&self, pane: &Pane, monitor: &Monitor) -> bool {
        !pane.is_tiled() || self.monitor_of(pane.space).name == monitor.name
    }

    pub(crate) fn pane_under(&self, at: Point<f64, Logical>) -> Option<&Pane> {
        let monitor = self.monitor_at(at);
        self.front_to_back()
            .find(|pane| pane.area.to_f64().contains(at) && self.reaches(pane, monitor))
    }

    pub(crate) fn panel_above(&self, monitor: &Monitor, at: Point<f64, Logical>) -> Option<Under> {
        let all = WindowSurfaceType::ALL;
        monitor.panel_under(Layer::Overlay, at, all).or_else(|| {
            self.fullscreen_in(monitor.space)
                .is_none()
                .then(|| monitor.panel_under(Layer::Top, at, all))
                .flatten()
        })
    }

    pub fn surface_under(&self, at: Point<f64, Logical>) -> Option<Under> {
        let monitor = self.monitor_at(at);
        let all = WindowSurfaceType::ALL;
        if let Some(lock) = &self.lock {
            let screen = lock.screen_on(&monitor.name)?;
            let origin = monitor.area.loc;
            let (surface, at) = under_from_surface_tree(screen.wl_surface(), at, origin, all)?;
            return Some((surface, at.to_f64()));
        }
        let contents = WindowSurfaceType::TOPLEVEL | WindowSurfaceType::SUBSURFACE;
        self.unmanaged_under(at)
            .or_else(|| self.panel_above(monitor, at))
            .or_else(|| self.popup_under(at).map(|(_, under)| under))
            .or_else(|| match self.pane_under(at) {
                Some(pane) => pane
                    .inside()
                    .to_f64()
                    .contains(at)
                    .then(|| pane.surface_under(at, contents))
                    .flatten(),
                None => [Layer::Bottom, Layer::Background]
                    .into_iter()
                    .find_map(|layer| monitor.panel_under(layer, at, all)),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(x: i32, y: i32, w: i32, h: i32) -> Area {
        Area::new((x, y).into(), (w, h).into())
    }

    #[test]
    fn dialogs_open_in_the_middle_of_their_parent() {
        let screen = area(0, 0, 1000, 800);
        let dialog = Size::from((200, 100));
        assert_eq!(centred(dialog, screen, screen), area(400, 350, 200, 100));
        assert_eq!(
            centred(dialog, area(500, 0, 500, 400), screen),
            area(650, 150, 200, 100)
        );
    }

    #[test]
    fn windows_open_on_the_screen() {
        let screen = area(0, 0, 1000, 800);
        assert_eq!(
            centred((400, 100).into(), area(900, 700, 100, 100), screen),
            area(600, 700, 400, 100)
        );
        assert_eq!(
            centred((3000, 2000).into(), screen, screen),
            area(0, 0, 3000, 2000)
        );
    }
}
