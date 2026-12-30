use crate::bars::Bar;
use crate::config::{Animations, Opening, Switching};
use crate::monitors::{Monitor, Name};
use crate::motion::{Curve, Mix, Moving};
use crate::render::paint_picture;
use crate::state::State;
use crate::tree::Area;
use crate::windows::{Pane, surface_of};
use crate::wobble::Wobble;
use smithay::backend::renderer::element::Id;
use smithay::backend::renderer::gles::GlesTexture;
use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::desktop::{LayerSurface, Window, WindowSurface, layer_map_for_output};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Rectangle, Size};
use smithay::wayland::shell::wlr_layer::Layer;
use std::time::Duration;

const MOVING: u32 = 350;
const OPENING: u32 = 300;
const CLOSING: u32 = 200;
const COLOURING: u32 = 300;
const SWITCHING: u32 = 300;
const PANELS: u32 = 200;
const SMALL: f64 = 0.96;

pub(crate) type Spot = Rectangle<f64, Logical>;
pub(crate) type Ring = [[f32; 4]; 3];

#[derive(Clone, Copy)]
pub(crate) struct Pace {
    speed: f64,
    curve: Curve,
}

pub(crate) struct Look {
    pub place: Moving<Spot>,
    pub frame: Moving<f64>,
    pub ring: Moving<Ring>,
    pub glow: Moving<f64>,
    pub opacity: Moving<f64>,
    pub opening: Moving<f64>,
    pub border: Id,
    pub shadow: Id,
    pub halo: Id,
    pub bar: Id,
    pub wobble: Option<Wobble>,
    is_new: bool,
    is_landing: bool,
    picture: Option<GlesTexture>,
}

#[derive(Clone, Copy)]
pub(crate) struct Paint {
    pub ring: Ring,
    pub glow: f64,
    pub opacity: f64,
}

pub(crate) enum Origin {
    Window {
        space: u32,
        is_floating: bool,
        thickness: f64,
        ring: Ring,
        glow: f64,
        grows: bool,
        frame: f64,
    },
    Panel(Layer),
}

pub(crate) struct Ghost {
    pub id: Id,
    pub border: Id,
    pub shadow: Id,
    pub halo: Id,
    pub title: Id,
    pub bar: Option<Bar>,
    pub texture: GlesTexture,
    pub place: Spot,
    pub opacity: f64,
    pub is_see_through: bool,
    pub fading: Moving<f64>,
    pub on: Name,
    pub origin: Origin,
}

pub(crate) struct PanelLook {
    pub panel: LayerSurface,
    pub opening: Moving<f64>,
    left: Option<(GlesTexture, Spot, Name)>,
}

pub(crate) struct Switch {
    pub from: u32,
    pub part: Moving<f64>,
    pub kind: Switching,
    pub is_forward: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Stance {
    pub space: u32,
    pub offset: Point<f64, Logical>,
    pub alpha: f64,
}

impl Pace {
    pub(crate) fn of(animations: &Animations) -> Self {
        let speed = if animations.enabled {
            f64::from(animations.speed) / 100.0
        } else {
            0.0
        };
        Self {
            speed,
            curve: animations.curve,
        }
    }

    fn length(self, usual: u32) -> Duration {
        if self.speed > 0.0 {
            Duration::from_millis(usual.into()).div_f64(self.speed)
        } else {
            Duration::ZERO
        }
    }

    pub(crate) fn start<T: Mix>(self, from: T, to: T, now: Duration, usual: u32) -> Moving<T> {
        Moving::between(from, to, now, self.length(usual), self.curve)
    }

    fn go<T: Mix>(self, moving: &mut Moving<T>, to: T, now: Duration, usual: u32) {
        moving.go(to, now, self.length(usual), self.curve);
    }
}

impl Look {
    pub fn new(place: Spot) -> Self {
        Self {
            place: Moving::still(place),
            frame: Moving::still(1.0),
            ring: Moving::still(Ring::default()),
            glow: Moving::still(0.0),
            opacity: Moving::still(1.0),
            opening: Moving::still(1.0),
            border: Id::new(),
            shadow: Id::new(),
            halo: Id::new(),
            bar: Id::new(),
            wobble: None,
            is_new: true,
            is_landing: false,
            picture: None,
        }
    }

    pub fn land(&mut self, by: Point<i32, Logical>, now: Duration) {
        let mut place = self.place.at(now);
        place.loc += by.to_f64();
        self.place = Moving::still(place);
        self.is_landing = true;
    }

    pub fn opens_again(&mut self) {
        self.is_new = true;
    }

    pub fn starts_at(&mut self, place: Spot, frame: f64) {
        self.place = Moving::still(place);
        self.frame = Moving::still(frame);
        self.opening = Moving::still(1.0);
        self.is_new = false;
    }

    pub fn changes_shape(&self, now: Duration) -> bool {
        self.place.is_moving(now) || self.frame.is_moving(now) || self.opening.is_moving(now)
    }

    pub fn is_moving(&self, now: Duration) -> bool {
        self.changes_shape(now)
            || self.ring.is_moving(now)
            || self.glow.is_moving(now)
            || self.opacity.is_moving(now)
            || self.wobble.as_ref().is_some_and(|wobble| !wobble.is_flat())
    }
}

impl Stance {
    pub fn still(space: u32) -> Self {
        Self {
            space,
            offset: Point::default(),
            alpha: 1.0,
        }
    }

    pub fn is_still(self) -> bool {
        self == Self::still(self.space)
    }
}

pub(crate) fn grown(place: Spot, by: f64) -> Spot {
    let size = place.size.upscale(by);
    let spare = (place.size - size).downscale(2.0).to_point();
    Spot::new(place.loc + spare, size)
}

pub(crate) fn growth(opening: f64) -> f64 {
    SMALL + (1.0 - SMALL) * opening
}

pub(crate) fn is_see_through(surface: &WlSurface) -> bool {
    with_renderer_surface_state(surface, |state| {
        let Some(size) = state.surface_size() else {
            return false;
        };
        let solid = state.opaque_regions().unwrap_or_default();
        let rest = Rectangle::from_size(size).subtract_rects(solid.iter().copied());
        !rest.is_empty()
    })
    .unwrap_or(false)
}

impl Pane {
    pub(crate) fn drawn_size(&self) -> Size<i32, Logical> {
        let content = self.window.geometry().size;
        match self.window.underlying_surface() {
            WindowSurface::Wayland(toplevel)
                if self.is_tiled() || self.is_fullscreen || self.fills_the_screen() =>
            {
                toplevel
                    .with_committed_state(|state| state.and_then(|state| state.size))
                    .filter(|size| !size.is_empty())
                    .unwrap_or(content)
            }
            WindowSurface::Wayland(_) => content,
            WindowSurface::X11(_) => surface_of(&self.window)
                .and_then(|surface| {
                    with_renderer_surface_state(&surface, |state| state.surface_size())
                })
                .flatten()
                .unwrap_or(content),
        }
    }

    pub(crate) fn follow(
        &mut self,
        now: Duration,
        animations: &Animations,
        is_shown: bool,
        jumps: bool,
        paint: Paint,
    ) {
        let pace = Pace::of(animations);
        let place = self.area.to_f64();
        let frame = if self.is_fullscreen { 0.0 } else { 1.0 };
        let look = &mut self.look;
        let is_first = std::mem::take(&mut look.is_new);
        if is_first || !is_shown || jumps || !animations.movement {
            look.place = Moving::still(place);
            look.frame = Moving::still(frame);
        } else {
            pace.go(&mut look.place, place, now, MOVING);
            pace.go(&mut look.frame, frame, now, MOVING);
        }
        if is_first || !is_shown {
            look.ring = Moving::still(paint.ring);
            look.glow = Moving::still(paint.glow);
            look.opacity = Moving::still(paint.opacity);
        } else {
            pace.go(&mut look.ring, paint.ring, now, COLOURING);
            pace.go(&mut look.glow, paint.glow, now, COLOURING);
            pace.go(&mut look.opacity, paint.opacity, now, COLOURING);
        }
        if !is_shown {
            look.opening = Moving::still(1.0);
        } else if is_first && animations.windows != Opening::None {
            look.opening = pace.start(0.0, 1.0, now, OPENING);
        }
    }

    pub(crate) fn follow_client(&mut self, now: Duration, animations: &Animations) {
        let place = self.area.to_f64();
        if self.look.place.is_moving(now) {
            Pace::of(animations).go(&mut self.look.place, place, now, MOVING);
        } else {
            self.look.place = Moving::still(place);
        }
    }
}

impl State {
    pub(crate) fn now(&self) -> Duration {
        self.clock.now().into()
    }

    pub(crate) fn stances(&self, monitor: &Monitor) -> Vec<Stance> {
        let own = Stance::still(monitor.space);
        let Some(switch) = monitor
            .switch
            .as_ref()
            .filter(|known| known.part.is_moving(self.moment) && known.from != monitor.space)
        else {
            return vec![own];
        };
        let part = switch.part.at(self.moment);
        let size = monitor.area.size.to_f64();
        let side = if switch.is_forward { 1.0 } else { -1.0 };
        let far = |by: f64| match switch.kind {
            Switching::Slide => (by * side * size.w, 0.0).into(),
            Switching::SlideVertical => (0.0, by * side * size.h).into(),
            _ => Point::default(),
        };
        let alpha = |alpha: f64| match switch.kind {
            Switching::Fade => alpha.clamp(0.0, 1.0),
            _ => 1.0,
        };
        vec![
            Stance {
                space: monitor.space,
                offset: far(1.0 - part),
                alpha: alpha(part),
            },
            Stance {
                space: switch.from,
                offset: far(-part),
                alpha: alpha(1.0 - part),
            },
        ]
    }

    pub(crate) fn switch_space(&mut self, name: &Name, to: u32) {
        let now = self.now();
        let animations = &self.config.animations;
        let (pace, kind) = (Pace::of(animations), animations.workspaces);
        let is_moving = kind != Switching::None && animations.enabled;
        let Some(monitor) = self.monitor_mut(name) else {
            return;
        };
        let from = std::mem::replace(&mut monitor.space, to);
        if from == to {
            return;
        }
        if !is_moving {
            monitor.switch = None;
            return;
        }
        let known = monitor.switch.take();
        let back = known
            .filter(|known| known.from == to && known.kind == kind && known.part.is_moving(now));
        let start = back.map_or(0.0, |known| 1.0 - known.part.at(now));
        monitor.switch = Some(Switch {
            from,
            part: pace.start(start, 1.0, now, SWITCHING),
            kind,
            is_forward: to > from,
        });
    }

    pub(crate) fn is_above_tiles(&self, pane: &Pane) -> bool {
        let is_landing = pane.look.is_landing && pane.look.place.is_moving(self.moment);
        !pane.is_fullscreen && (!pane.is_tiled() || is_landing || self.carried(pane).is_some())
    }

    pub fn drawn_area(&self, pane: &Pane) -> Area {
        let mut area = pane.area;
        if let Some(by) = self.carried(pane) {
            area.loc += by;
        } else if pane.is_tiled() && self.is_above_tiles(pane) {
            area = pane.look.place.at(self.moment).to_i32_round();
        }
        if let Some(wobble) = &pane.look.wobble {
            area = wobble.reach(area);
        }
        area
    }

    pub(crate) fn is_moving_on(&self, monitor: &Monitor) -> bool {
        let now = self.moment;
        let mut switches = monitor.switch.iter();
        switches.any(|switch| switch.part.is_moving(now))
            || self.panes.iter().any(|pane| {
                pane.look.is_moving(now)
                    && (self.monitor_of(pane.space).name == monitor.name
                        || self.drawn_area(pane).overlaps(monitor.area))
            })
            || monitor.zoom.is_moving(now)
            || self.ghosts.iter().any(|ghost| ghost.on == monitor.name)
            || self.panel_looks.iter().any(|look| {
                look.opening.is_moving(now)
                    && layer_map_for_output(&monitor.output)
                        .layers()
                        .any(|panel| *panel == look.panel)
            })
    }

    pub(crate) fn finish_movements(&mut self) {
        let now = self.moment;
        self.ghosts.retain(|ghost| ghost.fading.is_moving(now));
        for pane in &mut self.panes {
            pane.look.is_landing &= pane.look.place.is_moving(now);
        }
        for monitor in &mut self.monitors {
            monitor.switch.take_if(|switch| !switch.part.is_moving(now));
        }
        self.step_wobbles();
    }

    fn leaves_windows(&self) -> bool {
        let animations = &self.config.animations;
        animations.enabled && animations.windows != Opening::None && self.shows_frames()
    }

    fn remember_window(&mut self, window: &Window) {
        let Some(pane) = self.pane(window) else {
            return;
        };
        if pane.look.picture.is_some() || !self.leaves_windows() || !self.is_visible(pane) {
            return;
        }
        let Some(surface) = surface_of(window) else {
            return;
        };
        let scale = self.monitor_of(pane.space).scale();
        let (start, size) = (window.geometry().loc, pane.drawn_size());
        let picture = self
            .with_renderer(|_, renderer| paint_picture(renderer, &surface, start, size, scale))
            .ok()
            .flatten();
        if let Some(pane) = self.pane_mut(window) {
            pane.look.picture = picture;
        }
    }

    pub(crate) fn leave_window(&mut self, window: &Window) {
        self.remember_window(window);
        let now = self.now();
        let animations = &self.config.animations;
        let fading = Pace::of(animations).start(1.0, 0.0, now, CLOSING);
        let grows = animations.windows == Opening::Grow;
        let carried = self.pane(window).and_then(|pane| self.carried(pane));
        let bar = self.pane(window).and_then(|pane| self.look_of_bar(pane));
        let Some(pane) = self.pane_mut(window) else {
            return;
        };
        let Some(texture) = pane.look.picture.take() else {
            return;
        };
        let look = &pane.look;
        let frame = look.frame.at(now);
        let origin = Origin::Window {
            space: pane.space,
            is_floating: !pane.is_tiled() || carried.is_some(),
            thickness: pane.thickness.into(),
            ring: look.ring.at(now),
            glow: look.glow.at(now),
            grows,
            frame,
        };
        let (mut place, opacity) = (look.place.at(now), look.opacity.at(now));
        place.loc += carried.unwrap_or_default().to_f64();
        let (space, is_fullscreen) = (pane.space, pane.is_fullscreen);
        self.ghosts.push(Ghost {
            id: Id::new(),
            border: Id::new(),
            shadow: Id::new(),
            halo: Id::new(),
            title: Id::new(),
            bar,
            texture,
            place,
            opacity: if is_fullscreen { 1.0 } else { opacity },
            is_see_through: surface_of(window).as_ref().is_some_and(is_see_through),
            fading,
            on: self.monitor_of(space).name.clone(),
            origin,
        });
    }

    fn is_animated(&self, panel: &LayerSurface) -> bool {
        self.config.animations.enabled
            && self.config.animations.panels
            && matches!(panel.layer(), Layer::Top | Layer::Overlay)
            && !self.config.panels.is_plain(panel.namespace())
    }

    pub(crate) fn show_panel(&mut self, panel: &LayerSurface) {
        if !self.is_animated(panel) || !self.shows_frames() {
            return;
        }
        let pace = Pace::of(&self.config.animations);
        self.panel_looks.retain(|look| look.panel != *panel);
        self.panel_looks.push(PanelLook {
            panel: panel.clone(),
            opening: pace.start(0.0, 1.0, self.now(), PANELS),
            left: None,
        });
    }

    fn remember_panel(&mut self, surface: &WlSurface) {
        let is_own = |look: &PanelLook| look.panel.wl_surface() == surface && look.left.is_none();
        let Some(at) = self.panel_looks.iter().position(is_own) else {
            return;
        };
        let panel = self.panel_looks[at].panel.clone();
        let found = self.monitors.iter().find_map(|monitor| {
            let mut place = layer_map_for_output(&monitor.output).layer_geometry(&panel)?;
            place.loc += monitor.area.loc;
            Some((place, monitor.scale(), monitor.name.clone()))
        });
        let Some((place, scale, name)) = found else {
            return;
        };
        let start = Point::default();
        let picture = self.with_renderer(|_, renderer| {
            paint_picture(renderer, surface, start, place.size, scale)
        });
        self.panel_looks[at].left = picture
            .ok()
            .flatten()
            .map(|picture| (picture, place.to_f64(), name));
    }

    pub(crate) fn hide_panel(&mut self, panel: &LayerSurface) {
        self.remember_panel(panel.wl_surface());
        let Some(at) = self
            .panel_looks
            .iter()
            .position(|look| look.panel == *panel)
        else {
            return;
        };
        let look = self.panel_looks.remove(at);
        let Some((texture, place, on)) = look.left else {
            return;
        };
        let now = self.now();
        let start = look.opening.at(now).clamp(0.0, 1.0);
        self.ghosts.push(Ghost {
            id: Id::new(),
            border: Id::new(),
            shadow: Id::new(),
            halo: Id::new(),
            title: Id::new(),
            bar: None,
            texture,
            place,
            opacity: 1.0,
            is_see_through: true,
            fading: Pace::of(&self.config.animations).start(start, 0.0, now, PANELS),
            on,
            origin: Origin::Panel(panel.layer()),
        });
        self.redraw = true;
    }

    pub(crate) fn remember(&mut self, surface: &WlSurface) {
        if let Some(window) = self.pane_of(surface).map(|pane| pane.window.clone()) {
            self.remember_window(&window);
        } else {
            self.remember_panel(surface);
        }
    }

    pub(crate) fn opening_of(&self, panel: &LayerSurface) -> f64 {
        let look = self.panel_looks.iter().find(|look| look.panel == *panel);
        look.map_or(1.0, |look| look.opening.at(self.moment).clamp(0.0, 1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_grow_around_their_middle() {
        let place = Spot::new((100.0, 50.0).into(), (200.0, 100.0).into());
        assert_eq!(grown(place, 1.0), place);
        assert_eq!(
            grown(place, 0.5),
            Spot::new((150.0, 75.0).into(), (100.0, 50.0).into())
        );
        assert!((growth(0.0) - 0.96).abs() < 1e-9);
        assert!((growth(1.0) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn the_speed_changes_the_length() {
        let mut animations = Animations::default();
        assert_eq!(Pace::of(&animations).length(300).as_millis(), 300);
        animations.speed = 200;
        assert_eq!(Pace::of(&animations).length(300).as_millis(), 150);
        animations.enabled = false;
        assert_eq!(Pace::of(&animations).length(300), Duration::ZERO);
    }
}
