use crate::config::colour;
use crate::control::close;
use crate::focus::Focus;
use crate::state::State;
use crate::tree::{Area, Direction, neighbour};
use smithay::backend::input::InputTime;
use smithay::backend::renderer::element::solid::SolidColorBuffer;
use smithay::desktop::{PopupManager, Window, WindowSurface, WindowSurfaceType};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, SERIAL_COUNTER, Size};
use smithay::wayland::compositor::with_states;
use smithay::wayland::seat::WaylandFocus;
use smithay::wayland::shell::xdg::{SurfaceCachedState, ToplevelSurface};
use smithay::xwayland::X11Surface;
use smithay::xwayland::xwm::WmWindowType;

const SMALLEST: (i32, i32) = (120, 80);
const TILED: [xdg_toplevel::State; 4] = [
    xdg_toplevel::State::TiledLeft,
    xdg_toplevel::State::TiledRight,
    xdg_toplevel::State::TiledTop,
    xdg_toplevel::State::TiledBottom,
];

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

pub struct Drag {
    pub window: Window,
    pub button: u32,
    pub start: Point<f64, Logical>,
    pub area: Area,
    pub edges: Option<Edges>,
}

pub struct Waiting {
    pub window: Window,
    pub wants_fullscreen: bool,
}

pub struct Pane {
    pub id: u64,
    pub window: Window,
    pub mode: Mode,
    pub is_fullscreen: bool,
    pub area: Area,
    pub border: [SolidColorBuffer; 4],
    thickness: i32,
    floating: Area,
    edges: Edges,
}

pub fn surface_of(window: &Window) -> Option<WlSurface> {
    window.wl_surface().map(std::borrow::Cow::into_owned)
}

fn with_border(size: Size<i32, Logical>, border: i32) -> Size<i32, Logical> {
    (size.w + 2 * border, size.h + 2 * border).into()
}

fn inside(area: Area, border: i32) -> Area {
    let shrink = |length: i32| (length - 2 * border).max(1);
    Area::new(
        area.loc + Point::from((border, border)),
        (shrink(area.size.w), shrink(area.size.h)).into(),
    )
}

fn centred(size: Size<i32, Logical>, around: Area, screen: Area) -> Area {
    let middle = |start: i32, length: i32, own: i32, screen: i32| {
        (start + (length - own) / 2).clamp(0, (screen - own).max(0))
    };
    let x = middle(around.loc.x, around.size.w, size.w, screen.size.w);
    let y = middle(around.loc.y, around.size.h, size.h, screen.size.h);
    Area::new((x, y).into(), size)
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

impl Pane {
    fn new(window: Window, mode: Mode, area: Area, thickness: i32) -> Self {
        Self {
            id: 0,
            window,
            mode,
            is_fullscreen: false,
            area,
            border: Default::default(),
            thickness,
            floating: if mode == Mode::Floating {
                area
            } else {
                Area::default()
            },
            edges: Edges::default(),
        }
    }

    pub fn inside(&self) -> Area {
        if self.is_fullscreen {
            self.area
        } else {
            inside(self.area, self.thickness)
        }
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

    pub fn sides(&self) -> [Area; 4] {
        let Area { loc, size } = self.area;
        let border = self.thickness;
        let height = (size.h - 2 * border).max(0);
        [
            Area::new(loc, (size.w, border).into()),
            Area::new(
                (loc.x, loc.y + size.h - border).into(),
                (size.w, border).into(),
            ),
            Area::new((loc.x, loc.y + border).into(), (border, height).into()),
            Area::new(
                (loc.x + size.w - border, loc.y + border).into(),
                (border, height).into(),
            ),
        ]
    }

    fn paint(&mut self, color: [f32; 4]) {
        for (side, buffer) in self.sides().into_iter().zip(&mut self.border) {
            buffer.update(side.size, color);
        }
    }

    fn place_floating(&mut self, is_dragged: bool) {
        self.area = self.floating;
        let WindowSurface::Wayland(toplevel) = self.window.underlying_surface() else {
            return;
        };
        let size = with_border(self.window.geometry().size, self.thickness);
        if self.edges.x < 0 {
            self.area.loc.x += self.floating.size.w - size.w;
        }
        if self.edges.y < 0 {
            self.area.loc.y += self.floating.size.h - size.h;
        }
        self.area.size = size;
        let told = toplevel.with_committed_state(|state| state.and_then(|state| state.size));
        if !is_dragged && told == Some(inside(self.floating, self.thickness).size) {
            self.floating = self.area;
        }
    }

    fn tell(&self, bounds: Size<i32, Logical>) {
        let wanted = if self.is_fullscreen {
            self.area
        } else if self.mode == Mode::Floating {
            inside(self.floating, self.thickness)
        } else {
            inside(self.area, self.thickness)
        };
        match self.window.underlying_surface() {
            WindowSurface::Wayland(toplevel) => {
                suggest(
                    toplevel,
                    Some(wanted.size),
                    bounds,
                    self.mode,
                    self.is_fullscreen,
                );
                if toplevel.is_initial_configure_sent() {
                    toplevel.send_pending_configure();
                }
            }
            WindowSurface::X11(surface) => {
                let _ = surface.set_fullscreen(self.is_fullscreen);
                if surface.last_configure() != wanted {
                    let _ = surface.configure(wanted);
                }
            }
        }
    }
}

fn suggest(
    toplevel: &ToplevelSurface,
    size: Option<Size<i32, Logical>>,
    bounds: Size<i32, Logical>,
    mode: Mode,
    is_fullscreen: bool,
) {
    toplevel.with_pending_state(|state| {
        state.size = size;
        state.bounds = Some(bounds);
        for side in TILED {
            if mode == Mode::Tiled && !is_fullscreen {
                state.states.set(side);
            } else {
                state.states.unset(side);
            }
        }
        if is_fullscreen {
            state.states.set(xdg_toplevel::State::Fullscreen);
        } else {
            state.states.unset(xdg_toplevel::State::Fullscreen);
        }
    });
}

impl State {
    fn workarea(&self) -> Area {
        let Area { loc, size } = self.screen();
        let gap = self.config.windows.gap;
        let shrink = |length: i32| (length - 2 * gap).max(1);
        Area::new(
            loc + Point::from((gap, gap)),
            (shrink(size.w), shrink(size.h)).into(),
        )
    }

    fn border_colour(&self, is_active: bool) -> [f32; 4] {
        let windows = &self.config.windows;
        let wanted = if is_active {
            &windows.active
        } else {
            &windows.inactive
        };
        colour(wanted).unwrap_or_default()
    }

    pub fn focused(&self) -> Option<&Window> {
        self.recent.last()
    }

    pub fn pane(&self, window: &Window) -> Option<&Pane> {
        self.panes.iter().find(|pane| pane.window == *window)
    }

    fn pane_mut(&mut self, window: &Window) -> Option<&mut Pane> {
        self.panes.iter_mut().find(|pane| pane.window == *window)
    }

    pub fn fullscreen(&self) -> Option<&Pane> {
        self.panes.iter().find(|pane| pane.is_fullscreen)
    }

    pub fn is_visible(&self, pane: &Pane) -> bool {
        self.fullscreen().is_none_or(|full| {
            full.window == pane.window
                || (pane.mode == Mode::Floating && is_same_program(&pane.window, &full.window))
        })
    }

    pub fn front_to_back(&self) -> impl Iterator<Item = &Pane> {
        let is_above = |pane: &&Pane| pane.mode == Mode::Floating && !pane.is_fullscreen;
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

    fn last_tiled(&self) -> Option<&Window> {
        self.recent.iter().rev().find(|window| {
            self.pane(window)
                .is_some_and(|pane| pane.mode == Mode::Tiled)
        })
    }

    fn parent_area(&self, window: &Window) -> Option<Area> {
        self.panes
            .iter()
            .find(|pane| {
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
            .map(|pane| pane.area)
    }

    fn plan(&self, window: &Window, wants_fullscreen: bool) -> Pane {
        let screen = self.screen();
        let border = self.config.windows.border;
        let is_over = self
            .fullscreen()
            .is_some_and(|full| is_same_program(window, &full.window));
        let mut pane = if wants_to_float(window) || (is_over && !wants_fullscreen) {
            let content = match window.underlying_surface() {
                WindowSurface::Wayland(_) => window.geometry().size,
                WindowSurface::X11(surface) => surface.last_configure().size,
            };
            let size = with_border(content, border);
            let around = self.parent_area(window).unwrap_or(screen);
            Pane::new(
                window.clone(),
                Mode::Floating,
                centred(size, around, screen),
                border,
            )
        } else {
            let bounds = self.workarea();
            let mut tree = self.tree.clone();
            tree.insert(window, self.last_tiled(), bounds, self.config.windows.gap);
            let area = tree
                .areas(bounds, self.config.windows.gap)
                .into_iter()
                .find(|(known, _)| known == window)
                .map_or(bounds, |(_, area)| area);
            Pane::new(window.clone(), Mode::Tiled, area, border)
        };
        if wants_fullscreen {
            pane.is_fullscreen = true;
            pane.area = screen;
        }
        pane
    }

    pub fn introduce(&self, window: &Window) {
        let wants_fullscreen = self
            .waiting
            .iter()
            .any(|waiting| waiting.window == *window && waiting.wants_fullscreen);
        let pane = self.plan(window, wants_fullscreen);
        match window.underlying_surface() {
            WindowSurface::Wayland(toplevel) => {
                let size =
                    (pane.is_fullscreen || pane.mode == Mode::Tiled).then(|| pane.inside().size);
                let bounds = self.workarea().size;
                suggest(toplevel, size, bounds, pane.mode, pane.is_fullscreen);
                toplevel.send_configure();
            }
            WindowSurface::X11(_) => pane.tell(self.workarea().size),
        }
    }

    pub fn map(&mut self, window: &Window) {
        let mut wants_fullscreen = window.x11_surface().is_some_and(X11Surface::is_fullscreen);
        self.waiting.retain(|waiting| {
            let is_this = waiting.window == *window;
            wants_fullscreen |= is_this && waiting.wants_fullscreen;
            !is_this
        });
        let takes_focus = wants_fullscreen
            || self
                .fullscreen()
                .is_none_or(|full| is_same_program(window, &full.window));
        let mut pane = self.plan(window, wants_fullscreen);
        self.windows_seen += 1;
        pane.id = self.windows_seen;
        if pane.mode == Mode::Tiled {
            let beside = self.last_tiled().cloned();
            self.tree.insert(
                window,
                beside.as_ref(),
                self.workarea(),
                self.config.windows.gap,
            );
        }
        if wants_fullscreen {
            self.leave_fullscreen();
        }
        self.panes.push(pane);
        self.show_on_output(window);
        if takes_focus {
            self.arrange();
            self.focus(Some(window.clone()));
        } else {
            let at = self.recent.len().saturating_sub(1);
            self.recent.insert(at, window.clone());
            self.arrange();
        }
    }

    pub fn unmap(&mut self, window: &Window) {
        let had_focus = self.focused() == Some(window);
        self.waiting.retain(|waiting| waiting.window != *window);
        let count = self.panes.len();
        self.panes.retain(|pane| pane.window != *window);
        if self.panes.len() == count {
            return;
        }
        self.recent.retain(|known| known != window);
        self.tree.remove(window);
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
            self.focus(self.focused().cloned());
        }
    }

    pub fn arrange(&mut self) {
        let (screen, bounds) = (self.screen(), self.workarea());
        let focused = self.focused().cloned();
        let tiled = self.tree.areas(bounds, self.config.windows.gap);
        let dragged = self.drag.as_ref().map(|drag| drag.window.clone());
        let border = self.config.windows.border;
        let (active, inactive) = (self.border_colour(true), self.border_colour(false));
        for pane in &mut self.panes {
            pane.thickness = border;
            if pane.is_fullscreen {
                pane.area = screen;
            } else if pane.mode == Mode::Floating {
                pane.place_floating(dragged.as_ref() == Some(&pane.window));
            } else if let Some((_, area)) = tiled.iter().find(|(known, _)| *known == pane.window) {
                pane.area = *area;
            }
            let is_active = focused.as_ref() == Some(&pane.window);
            pane.paint(if is_active { active } else { inactive });
            pane.tell(bounds.size);
        }
        self.backdrop.update(screen.size, [0.0, 0.0, 0.0, 1.0]);
        self.redraw = true;
        self.is_pointer_stale = true;
    }

    pub fn follow_size(&mut self, window: &Window) {
        let is_dragged = self
            .drag
            .as_ref()
            .is_some_and(|drag| drag.window == *window);
        let color = self.border_colour(self.focused() == Some(window));
        if let Some(pane) = self.pane_mut(window)
            && pane.mode == Mode::Floating
            && !pane.is_fullscreen
            && window.is_wayland()
        {
            pane.place_floating(is_dragged);
            pane.paint(color);
        }
    }

    pub fn focus(&mut self, window: Option<Window>) {
        if let Some(window) = &window {
            self.recent.retain(|known| known != window);
            self.recent.push(window.clone());
            if let Some(at) = self.panes.iter().position(|pane| pane.window == *window) {
                let pane = self.panes.remove(at);
                self.panes.push(pane);
            }
            if let (Some(surface), Some(xwm)) = (window.x11_surface(), &mut self.xwm) {
                let _ = xwm.raise_window(surface);
            }
        }
        let (active, inactive) = (self.border_colour(true), self.border_colour(false));
        for pane in &mut self.panes {
            let is_active = window.as_ref() == Some(&pane.window);
            pane.paint(if is_active { active } else { inactive });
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
        let keyboard = self.keyboard.clone();
        let serial = SERIAL_COUNTER.next_serial();
        keyboard.set_focus(self, window.map(Focus::Window), serial);
        self.redraw = true;
        self.is_pointer_stale = true;
        self.update_lock();
    }

    fn close_menus(&mut self, next: Option<&Window>) {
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

    pub fn focus_towards(&mut self, direction: Direction) {
        let areas: Vec<_> = self
            .front_to_back()
            .map(|pane| (pane.window.clone(), pane.area))
            .collect();
        let next = self
            .focused()
            .and_then(|from| neighbour(&areas, from, direction, &self.recent));
        if next.is_some() {
            self.focus(next);
        }
    }

    pub fn close_focused(&self) {
        if let Some(window) = self.focused() {
            close(window);
        }
    }

    pub fn show(&mut self, window: &Window) {
        if self.pane(window).is_some_and(|pane| !self.is_visible(pane)) {
            self.leave_fullscreen();
            self.arrange();
        }
        self.focus(Some(window.clone()));
    }

    pub fn place(&mut self, window: &Window, area: Area) -> bool {
        let Some(pane) = self
            .pane_mut(window)
            .filter(|pane| pane.mode == Mode::Floating && !pane.is_fullscreen)
        else {
            return false;
        };
        pane.edges = Edges::default();
        pane.floating = area;
        self.arrange();
        true
    }

    fn leave_fullscreen(&mut self) {
        for pane in &mut self.panes {
            pane.is_fullscreen = false;
        }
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
        let Some(pane) = self.pane(window) else {
            return;
        };
        if pane.is_fullscreen != is_fullscreen {
            self.leave_fullscreen();
            if let Some(pane) = self.pane_mut(window) {
                pane.is_fullscreen = is_fullscreen;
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
        self.set_fullscreen(window, !is_fullscreen);
    }

    pub fn toggle_floating(&mut self) {
        if let Some(window) = self.focused().cloned() {
            self.toggle_floating_of(&window);
        }
    }

    pub fn toggle_floating_of(&mut self, window: &Window) {
        let (screen, bounds) = (self.screen(), self.workarea());
        let gap = self.config.windows.gap;
        let beside = self
            .recent
            .iter()
            .rev()
            .skip(1)
            .find(|window| {
                self.pane(window)
                    .is_some_and(|pane| pane.mode == Mode::Tiled)
            })
            .cloned();
        let Some(pane) = self.pane_mut(window).filter(|pane| !pane.is_fullscreen) else {
            return;
        };
        if pane.mode == Mode::Tiled {
            pane.mode = Mode::Floating;
            pane.edges = Edges::default();
            if pane.floating.is_empty() {
                let size = (bounds.size.w * 2 / 3, bounds.size.h * 2 / 3).into();
                pane.floating = centred(size, screen, screen);
            }
            self.tree.remove(window);
        } else {
            pane.mode = Mode::Tiled;
            self.tree.insert(window, beside.as_ref(), bounds, gap);
        }
        self.arrange();
    }

    pub fn start_drag(&mut self, window: &Window, button: u32, edges: Option<Edges>) -> bool {
        let start = self.pointer.current_location();
        let Some(pane) = self
            .pane_mut(window)
            .filter(|pane| pane.mode == Mode::Floating && !pane.is_fullscreen)
        else {
            return false;
        };
        pane.edges = edges.unwrap_or_default();
        pane.floating = pane.area;
        self.drag = Some(Drag {
            window: window.clone(),
            button,
            start,
            area: pane.area,
            edges,
        });
        true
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
        let Some(drag) = &self.drag else {
            return;
        };
        let moved: Point<i32, Logical> = (at - drag.start).to_i32_round();
        let mut area = drag.area;
        let border = self.config.windows.border;
        let window = drag.window.clone();
        if let Some(edges) = drag.edges {
            let (min, max) = size_limits(&window);
            let limit = |length: i32, smallest: i32, min: i32, max: i32| {
                let min = smallest.max(min + 2 * border);
                let max = if max > 0 { max + 2 * border } else { i32::MAX };
                length.clamp(min, max.max(min))
            };
            area.size = (
                limit(area.size.w + moved.x * edges.x, SMALLEST.0, min.w, max.w),
                limit(area.size.h + moved.y * edges.y, SMALLEST.1, min.h, max.h),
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
        if let Some(pane) = self.pane_mut(&window) {
            pane.floating = area;
        }
        self.arrange();
    }

    pub fn move_floating(&mut self, window: &Window, content: Area) -> bool {
        let Some(pane) = self
            .pane_mut(window)
            .filter(|pane| pane.mode == Mode::Floating && !pane.is_fullscreen)
        else {
            return false;
        };
        pane.floating = Area::new(
            content.loc - Point::from((pane.thickness, pane.thickness)),
            with_border(content.size, pane.thickness),
        );
        self.arrange();
        true
    }

    pub fn window_under(&self, at: Point<f64, Logical>) -> Option<&Window> {
        self.front_to_back()
            .find(|pane| pane.area.to_f64().contains(at))
            .map(|pane| &pane.window)
    }

    pub fn surface_under(
        &self,
        at: Point<f64, Logical>,
    ) -> Option<(WlSurface, Point<f64, Logical>)> {
        let popups = WindowSurfaceType::POPUP | WindowSurfaceType::SUBSURFACE;
        let contents = WindowSurfaceType::TOPLEVEL | WindowSurfaceType::SUBSURFACE;
        let find = |pane: &Pane, kinds: WindowSurfaceType| {
            let origin = pane.origin();
            let (surface, offset) = pane.window.surface_under(at - origin.to_f64(), kinds)?;
            Some((surface, (origin + offset).to_f64()))
        };
        let unmanaged = self.unmanaged.iter().rev().find_map(|surface| {
            let origin = surface.last_configure().loc;
            let (surface, offset) =
                surface.surface_under(at - origin.to_f64(), (0, 0), WindowSurfaceType::ALL)?;
            Some((surface, (origin + offset).to_f64()))
        });
        unmanaged
            .or_else(|| self.front_to_back().find_map(|pane| find(pane, popups)))
            .or_else(|| {
                self.front_to_back()
                    .find(|pane| pane.area.to_f64().contains(at))
                    .filter(|pane| pane.inside().to_f64().contains(at))
                    .and_then(|pane| find(pane, contents))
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
