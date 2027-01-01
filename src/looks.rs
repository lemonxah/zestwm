use crate::collapse::Renumbered;
use crate::config::Animations;
use crate::css::{Animation, MOST_SHADOWS, Mood, Shift, Style, Timing, Tree};
use crate::dodge::Dodge;
use crate::dress::{Dress, Facts, Plan, panel_in};
use crate::monitors::{Monitor, Name};
use crate::motion::{Curve, Easing, Mix, Moving};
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
use std::sync::Arc;
use std::time::Duration;

pub(crate) type Spot = Rectangle<f64, Logical>;

const SETTLES: Duration = Duration::from_millis(320);

#[derive(Clone, Copy)]
pub(crate) struct Pace {
    speed: f64,
    curve: Curve,
}

#[derive(Clone, Debug)]
pub(crate) struct Playing {
    animation: Animation,
    start: Duration,
    length: Duration,
}

#[derive(Clone)]
pub(crate) struct Ids {
    pub border: Id,
    pub shadows: Vec<Id>,
    pub bar: Id,
    pub dim: Id,
}

pub(crate) struct Look {
    pub place: Moving<Spot>,
    pub frame: Moving<f64>,
    pub style: Moving<Arc<Style>>,
    pub dress: Dress,
    pub ids: Ids,
    pub wobble: Option<Wobble>,
    pub dodge: Option<Dodge>,
    playing: Option<Playing>,
    speed: f64,
    facts: Option<Facts>,
    mark: u64,
    is_new: bool,
    is_landing: bool,
    picture: Option<GlesTexture>,
}

pub(crate) struct Left {
    pub space: u32,
    pub is_floating: bool,
    pub thickness: f64,
    pub bar: f64,
    pub frame: f64,
    pub style: Moving<Arc<Style>>,
    pub dress: Dress,
    pub ids: Ids,
}

pub(crate) enum Origin {
    Window(Box<Left>),
    Panel(Layer, Arc<Style>),
}

pub(crate) struct Ghost {
    pub id: Id,
    pub texture: GlesTexture,
    pub place: Spot,
    pub is_see_through: bool,
    pub closing: Playing,
    pub before: Shift,
    pub on: Name,
    pub origin: Origin,
}

impl Ghost {
    pub fn renumber(&mut self, numbers: &Renumbered) {
        if let Origin::Window(left) = &mut self.origin {
            left.space = numbers.now(left.space);
        }
    }
}

pub(crate) struct PanelLook {
    pub panel: LayerSurface,
    pub opening: Option<Playing>,
    left: Option<(GlesTexture, Spot, Name)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Way {
    Slide,
    SlideVertical,
    Fade,
}

pub(crate) struct Switch {
    pub from: Option<u32>,
    pub part: Moving<f64>,
    pub kind: Way,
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

    fn length(self, usual: Duration) -> Duration {
        if self.speed > 0.0 {
            usual.div_f64(self.speed)
        } else {
            Duration::ZERO
        }
    }

    pub(crate) fn start<T: Mix>(self, from: T, to: T, now: Duration, usual: u32) -> Moving<T> {
        let length = self.length(Duration::from_millis(usual.into()));
        Moving::between(from, to, now, length, self.curve.into())
    }

    pub(crate) fn go<T: Mix>(self, moving: &mut Moving<T>, to: T, now: Duration, timing: Timing) {
        moving.go(to, now, self.length(timing.length), timing.easing);
    }

    pub(crate) fn steady(self, now: Duration, usual: Duration) -> Moving<f64> {
        Moving::between(0.0, 1.0, now, self.length(usual), Easing::LINEAR)
    }

    fn play(self, animation: &Animation, now: Duration) -> Option<Playing> {
        let length = self.length(animation.timing.length);
        (!length.is_zero()).then(|| Playing {
            animation: animation.clone(),
            start: now,
            length,
        })
    }
}

impl Playing {
    fn nothing() -> Self {
        let timing = Timing {
            length: Duration::ZERO,
            easing: Easing::LINEAR,
        };
        Self {
            animation: Animation {
                name: String::new(),
                frames: Arc::default(),
                timing,
                is_endless: false,
                is_back: false,
                turns_back: false,
            },
            start: Duration::ZERO,
            length: Duration::ZERO,
        }
    }

    pub fn is_moving(&self, now: Duration) -> bool {
        now < self.start + self.length
    }

    pub fn shift(&self, now: Duration) -> Shift {
        if !self.is_moving(now) {
            return Shift::NONE;
        }
        let past = now.saturating_sub(self.start).as_secs_f64();
        self.animation.at(past / self.length.as_secs_f64())
    }
}

impl Ghost {
    pub fn still(texture: GlesTexture, place: Spot, on: Name, origin: Origin) -> Self {
        Self {
            id: Id::new(),
            texture,
            place,
            is_see_through: true,
            closing: Playing::nothing(),
            before: Shift::NONE,
            on,
            origin,
        }
    }
}

impl Ids {
    pub fn new() -> Self {
        Self {
            border: Id::new(),
            shadows: (0..2 * MOST_SHADOWS).map(|_| Id::new()).collect(),
            bar: Id::new(),
            dim: Id::new(),
        }
    }
}

impl Look {
    pub fn new(place: Spot) -> Self {
        Self {
            place: Moving::still(place),
            frame: Moving::still(1.0),
            style: Moving::still(Arc::default()),
            dress: Dress::default(),
            ids: Ids::new(),
            wobble: None,
            dodge: None,
            playing: None,
            speed: 0.0,
            facts: None,
            mark: 0,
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
        self.playing = None;
        self.is_new = false;
    }

    pub fn is_dressed(&self, facts: &Facts, mark: u64) -> bool {
        self.mark == mark && self.facts.as_ref() == Some(facts)
    }

    pub fn wear(&mut self, plan: Plan, facts: Facts, mark: u64, now: Duration, pace: Option<Pace>) {
        let next = plan.window.clone();
        let pace = pace.filter(|_| !self.is_new);
        if let Some(pace) = pace {
            let before = self.style.end();
            if let Some(once) = next.once().filter(|once| before.once() != Some(once)) {
                self.playing = pace.play(once, now);
            }
            let timing = next.fades;
            pace.go(&mut self.style, next, now, timing);
        } else {
            self.style = Moving::still(next);
        }
        self.dress.follow(plan, &facts, now, pace);
        self.facts = Some(facts);
        self.mark = mark;
    }

    pub fn shift(&self, now: Duration) -> Shift {
        let playing = self.playing.as_ref();
        let own = playing.map_or(Shift::NONE, |playing| playing.shift(now));
        let style = self.style.end();
        if self.speed > 0.0 && style.is_endless() {
            own.and(style.endless(now.mul_f64(self.speed)))
        } else {
            own
        }
    }

    fn is_endless(&self) -> bool {
        self.speed > 0.0 && self.style.end().is_endless()
    }

    pub fn dodged(&self, now: Duration) -> Point<f64, Logical> {
        let own = self.dodge.as_ref();
        own.map_or(Point::default(), |own| own.at(now))
    }

    fn moves(&self, now: Duration) -> bool {
        self.place.is_moving(now) || self.frame.is_moving(now)
    }

    pub fn changes_shape(&self, now: Duration) -> bool {
        self.moves(now) || !self.shift(now).is_still()
    }

    pub fn is_moving(&self, now: Duration) -> bool {
        let is_playing = |playing: &Playing| playing.is_moving(now);
        self.moves(now)
            || self.playing.as_ref().is_some_and(is_playing)
            || self.style.is_moving(now)
            || self.dress.is_moving(now)
            || self.wobble.as_ref().is_some_and(|wobble| !wobble.is_flat())
            || self
                .dodge
                .as_ref()
                .is_some_and(|dodge| dodge.is_moving(now))
    }
}

impl Way {
    fn of(animation: &Animation) -> Option<Self> {
        match animation.name.as_str() {
            "slide" => Some(Self::Slide),
            "slide-vertical" => Some(Self::SlideVertical),
            "fade" => Some(Self::Fade),
            _ => None,
        }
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

pub(crate) fn shifted(place: Spot, shift: &Shift) -> Spot {
    let [across, down] = shift.scale;
    let size = Size::from((place.size.w * across, place.size.h * down));
    let spare = (place.size - size).downscale(2.0).to_point();
    let by = (
        shift.by[0] + shift.part[0] * place.size.w,
        shift.by[1] + shift.part[1] * place.size.h,
    );
    Spot::new(place.loc + spare + Point::from(by), size)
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
        pace: Pace,
        is_shown: bool,
        jumps: bool,
        opening: Option<&Animation>,
    ) {
        let place = self.area.to_f64();
        let frame = if self.is_fullscreen { 0.0 } else { 1.0 };
        let look = &mut self.look;
        look.speed = pace.speed;
        let is_first = std::mem::take(&mut look.is_new);
        if is_first || !is_shown || jumps {
            look.place = Moving::still(place);
            look.frame = Moving::still(frame);
        } else {
            let timing = look.style.end().moves;
            pace.go(&mut look.place, place, now, timing);
            pace.go(&mut look.frame, frame, now, timing);
        }
        if !is_shown {
            look.playing = None;
        } else if is_first {
            look.playing = opening.and_then(|opening| pace.play(opening, now));
        }
    }

    pub(crate) fn is_new(&self) -> bool {
        self.look.is_new
    }

    pub(crate) fn follow_client(&mut self, now: Duration, animations: &Animations) {
        let place = self.area.to_f64();
        if self.look.place.is_moving(now) {
            let timing = self.look.style.end().moves;
            Pace::of(animations).go(&mut self.look.place, place, now, timing);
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
        let size = monitor.area.size.to_f64();
        if let Some(pull) = self.pull_on(monitor) {
            let side = if pull.is_forward { 1.0 } else { -1.0 };
            let at = |by: f64| Point::from((by * side * size.w, 0.0));
            let own = Stance {
                offset: at(-pull.shown()),
                ..own
            };
            let beside = pull.to.map(|space| Stance {
                space,
                offset: at(1.0 - pull.part),
                alpha: 1.0,
            });
            return [own].into_iter().chain(beside).collect();
        }
        let Some(switch) = monitor
            .switch
            .as_ref()
            .filter(|known| known.part.is_moving(self.moment) && known.from != Some(monitor.space))
        else {
            return vec![own];
        };
        let part = switch.part.at(self.moment);
        let side = if switch.is_forward { 1.0 } else { -1.0 };
        let far = |by: f64| match switch.kind {
            Way::Slide => (by * side * size.w, 0.0).into(),
            Way::SlideVertical => (0.0, by * side * size.h).into(),
            Way::Fade => Point::default(),
        };
        let alpha = |alpha: f64| match switch.kind {
            Way::Fade => alpha.clamp(0.0, 1.0),
            _ => 1.0,
        };
        let own = Stance {
            space: monitor.space,
            offset: far(1.0 - part),
            alpha: alpha(part),
        };
        let left = switch.from.map(|space| Stance {
            space,
            offset: far(-part),
            alpha: alpha(1.0 - part),
        });
        [own].into_iter().chain(left).collect()
    }

    pub(crate) fn slide_on(
        &mut self,
        name: &Name,
        from: Option<u32>,
        start: f64,
        is_forward: bool,
    ) {
        let now = self.now();
        let pace = Pace::of(&self.config.animations);
        let length = SETTLES.mul_f64((1.0 - start).clamp(0.3, 1.0));
        let part = Moving::between(start, 1.0, now, pace.length(length), pace.curve.into());
        if let Some(monitor) = self.monitor_mut(name) {
            monitor.switch = Some(Switch {
                from,
                part,
                kind: Way::Slide,
                is_forward,
            });
        }
        self.redraw = true;
    }

    pub(crate) fn switch_space(&mut self, name: &Name, to: u32) {
        let now = self.now();
        let pace = Pace::of(&self.config.animations);
        let style = self.space_style(name, to);
        let own = style.animations.first();
        let own = own.and_then(|own| Some((Way::of(own)?, pace.play(own, now)?)));
        let Some(monitor) = self.monitor_mut(name) else {
            return;
        };
        let from = std::mem::replace(&mut monitor.space, to);
        if from == to {
            return;
        }
        let Some((kind, playing)) = own else {
            monitor.switch = None;
            return;
        };
        let known = monitor.switch.take();
        let back = known.filter(|known| {
            known.from == Some(to) && known.kind == kind && known.part.is_moving(now)
        });
        let start = back.map_or(0.0, |known| 1.0 - known.part.at(now));
        monitor.switch = Some(Switch {
            from: Some(from),
            part: Moving::between(
                start,
                1.0,
                now,
                playing.length,
                playing.animation.timing.easing,
            ),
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
        area.loc += pane.look.dodged(self.moment).to_i32_round();
        area
    }

    pub(crate) fn is_moving_on(&self, monitor: &Monitor) -> bool {
        let now = self.moment;
        let mut switches = monitor.switch.iter();
        switches.any(|switch| switch.part.is_moving(now))
            || self.panes.iter().any(|pane| {
                let is_moving =
                    pane.look.is_moving(now) || (pane.look.is_endless() && self.is_visible(pane));
                is_moving
                    && (self.monitor_of(pane.space).name == monitor.name
                        || self.drawn_area(pane).overlaps(monitor.area))
            })
            || monitor.zoom.is_moving(now)
            || self.particles.is_moving_on(&monitor.name, now)
            || self.ghosts.iter().any(|ghost| ghost.on == monitor.name)
            || self.panel_looks.iter().any(|look| {
                let mut opening = look.opening.iter();
                opening.any(|own| own.is_moving(now))
                    && layer_map_for_output(&monitor.output)
                        .layers()
                        .any(|panel| *panel == look.panel)
            })
    }

    pub(crate) fn finish_movements(&mut self) {
        let now = self.moment;
        self.ghosts.retain(|ghost| ghost.closing.is_moving(now));
        for pane in &mut self.panes {
            pane.look.is_landing &= pane.look.place.is_moving(now);
            pane.look.dodge.take_if(|dodge| !dodge.is_moving(now));
        }
        for monitor in &mut self.monitors {
            monitor.switch.take_if(|switch| !switch.part.is_moving(now));
        }
        self.step_wobbles();
        self.step_particles();
    }

    fn animation_with(&self, facts: &Facts, mood: Mood) -> Option<Animation> {
        let mut facts = facts.clone();
        facts.moods.push(mood);
        facts.window_style(&self.look.sheet).once().cloned()
    }

    pub(crate) fn opening_for(&self, pane: &Pane) -> Option<Animation> {
        let facts = pane.look.facts.as_ref()?;
        self.animation_with(facts, Mood::Opening)
    }

    fn closing_for(&self, pane: &Pane) -> Option<Playing> {
        let pace = Pace::of(&self.config.animations);
        let facts = pane.look.facts.as_ref().filter(|_| self.shows_frames())?;
        let closing = self.animation_with(facts, Mood::Closing)?;
        pace.play(&closing, self.now())
    }

    fn remember_window(&mut self, window: &Window) {
        let Some(pane) = self.pane(window) else {
            return;
        };
        if pane.look.picture.is_some() || !self.is_visible(pane) || self.closing_for(pane).is_none()
        {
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
        let pane = self.pane(window);
        let Some(closing) = pane.and_then(|pane| self.closing_for(pane)) else {
            return;
        };
        let carried = self.pane(window).and_then(|pane| self.carried(pane));
        let Some(pane) = self.pane_mut(window) else {
            return;
        };
        let Some(texture) = pane.look.picture.take() else {
            return;
        };
        let look = &pane.look;
        let origin = Origin::Window(Box::new(Left {
            space: pane.space,
            is_floating: !pane.is_tiled() || carried.is_some(),
            thickness: pane.thickness.into(),
            bar: pane.bar.into(),
            frame: look.frame.at(now),
            style: look.style.clone(),
            dress: look.dress.clone(),
            ids: Ids::new(),
        }));
        let (mut place, before) = (look.place.at(now), look.shift(now));
        place.loc += carried.unwrap_or_default().to_f64();
        let space = pane.space;
        self.ghosts.push(Ghost {
            id: Id::new(),
            texture,
            place,
            is_see_through: surface_of(window).as_ref().is_some_and(is_see_through),
            closing,
            before: Shift {
                turn: before.turn,
                ..Shift::NONE
            },
            on: self.monitor_of(space).name.clone(),
            origin,
        });
    }

    pub(crate) fn panel_style(
        &self,
        monitor: &str,
        panel: &LayerSurface,
        mood: Option<Mood>,
    ) -> Arc<Style> {
        let mut tree = Tree::default();
        let at = panel_in(&mut tree, monitor, panel.namespace(), mood);
        self.look.sheet.styles(&tree, at)
    }

    fn monitor_under(&self, panel: &LayerSurface) -> Option<&Monitor> {
        self.monitors.iter().find(|monitor| {
            let map = layer_map_for_output(&monitor.output);
            map.layers().any(|known| known == panel)
        })
    }

    fn panel_animation(&self, panel: &LayerSurface, mood: Mood) -> Option<Playing> {
        if !matches!(panel.layer(), Layer::Top | Layer::Overlay) {
            return None;
        }
        let name = self.monitor_under(panel).map(|monitor| &*monitor.name);
        let style = self.panel_style(name.unwrap_or_default(), panel, Some(mood));
        Pace::of(&self.config.animations).play(style.once()?, self.now())
    }

    pub(crate) fn show_panel(&mut self, panel: &LayerSurface) {
        if !self.shows_frames() {
            return;
        }
        let opening = self.panel_animation(panel, Mood::Opening);
        self.panel_looks.retain(|look| look.panel != *panel);
        if opening.is_some() || self.panel_animation(panel, Mood::Closing).is_some() {
            self.panel_looks.push(PanelLook {
                panel: panel.clone(),
                opening,
                left: None,
            });
        }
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
        let closing = self.panel_animation(panel, Mood::Closing);
        let Some(at) = self
            .panel_looks
            .iter()
            .position(|look| look.panel == *panel)
        else {
            return;
        };
        let look = self.panel_looks.remove(at);
        let (Some((texture, place, on)), Some(closing)) = (look.left, closing) else {
            return;
        };
        let now = self.now();
        let before = look.opening.map_or(Shift::NONE, |own| own.shift(now));
        let style = self.panel_style(&on, panel, None);
        self.ghosts.push(Ghost {
            id: Id::new(),
            texture,
            place,
            is_see_through: true,
            closing,
            before,
            on,
            origin: Origin::Panel(panel.layer(), style),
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

    pub(crate) fn shift_of(&self, panel: &LayerSurface) -> Shift {
        let look = self.panel_looks.iter().find(|look| look.panel == *panel);
        let opening = look.and_then(|look| look.opening.as_ref());
        opening.map_or(Shift::NONE, |own| own.shift(self.moment))
    }

    pub(crate) fn restyle(&mut self) -> bool {
        let (now, pace) = (self.now(), Pace::of(&self.config.animations));
        let (sheet, mark) = (self.look.sheet.clone(), self.look.mark());
        let known: Vec<(Facts, bool)> = self
            .panes
            .iter()
            .map(|pane| (self.facts_of(pane), self.is_visible(pane)))
            .collect();
        let mut has_new_sizes = false;
        for (pane, (facts, is_shown)) in self.panes.iter_mut().zip(known) {
            if pane.look.is_dressed(&facts, mark) {
                continue;
            }
            let plan = facts.plan(&sheet);
            let sizes = (plan.thickness(), plan.bar());
            has_new_sizes |= sizes != (pane.thickness, pane.bar);
            (pane.thickness, pane.bar) = sizes;
            let pace = is_shown.then_some(pace);
            pane.look.wear(plan, facts, mark, now, pace);
        }
        has_new_sizes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_are_moved_and_grow_around_their_middle() {
        let place = Spot::new((100.0, 50.0).into(), (200.0, 100.0).into());
        assert_eq!(shifted(place, &Shift::NONE), place);
        let half = Shift {
            scale: [0.5; 2],
            ..Shift::NONE
        };
        let small = Spot::new((150.0, 75.0).into(), (100.0, 50.0).into());
        assert_eq!(shifted(place, &half), small);
        let moved = Shift {
            by: [10.0, 0.0],
            part: [0.0, -1.0],
            ..Shift::NONE
        };
        assert_eq!(shifted(place, &moved).loc, (110.0, -50.0).into());
        assert!(!moved.is_still() && Shift::NONE.is_still());
    }

    #[test]
    fn the_speed_changes_the_length() {
        let usual = Duration::from_millis(300);
        let mut animations = Animations::default();
        assert_eq!(Pace::of(&animations).length(usual).as_millis(), 300);
        animations.speed = 200;
        assert_eq!(Pace::of(&animations).length(usual).as_millis(), 150);
        animations.enabled = false;
        assert_eq!(Pace::of(&animations).length(usual), Duration::ZERO);
    }
}
