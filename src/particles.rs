use crate::collapse::Renumbered;
use crate::effects::{Effects, uniform};
use crate::looks::Spot;
use crate::monitors::{Monitor, Name};
use crate::palette::{Dye, dye};
use crate::state::State;
use crate::windows::Pane;
use serde::Deserialize;
use smithay::backend::renderer::element::{Element, Id, RenderElement};
use smithay::backend::renderer::gles::{GlesError, GlesFrame, GlesRenderer, UniformValue};
use smithay::backend::renderer::utils::{CommitCounter, DamageSet};
use smithay::utils::user_data::UserDataMap;
use smithay::utils::{Buffer, Logical, Physical, Point, Rectangle, Scale, Size};
use std::f64::consts::TAU;
use std::rc::Rc;
use std::time::Duration;

const KEPT: Duration = Duration::from_millis(250);
const LONGEST: Duration = Duration::from_millis(100);
const FREE: f64 = 4.0;
const FADES_IN: f64 = 0.1;
const FADES_OUT: f64 = 0.45;
const SETTLED: u32 = 200;
const FRAME: Duration = Duration::from_millis(30);
const SEED: u64 = 0x9e37_79b9_7f4a_7c15;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Falling {
    #[default]
    Sparks,
    Snow,
    Embers,
    Petals,
}

type Between = (f64, f64);

struct Habit {
    life: Between,
    out: Between,
    down: Between,
    pull: f64,
    sway: Between,
    pace: Between,
    radius: Between,
    height: f64,
    spin: f64,
    flicker: f64,
    softness: f64,
    taper: f64,
    core: f64,
    pale: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Left,
    Right,
    Bottom,
}

#[derive(Clone, Debug)]
pub(crate) struct Speck {
    kind: Falling,
    side: Side,
    on: Name,
    space: u32,
    born: Duration,
    life: f64,
    from: Point<f64, Logical>,
    out: f64,
    down: f64,
    sway: f64,
    pace: f64,
    radius: f64,
    turn: f64,
    spin: f64,
    pale: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Shown {
    at: Point<f64, Logical>,
    radius: [f64; 2],
    turn: f64,
    alpha: f64,
}

#[derive(Clone, Debug)]
pub(crate) struct Source {
    pub frame: Spot,
    pub room: Spot,
    pub on: Name,
    pub space: u32,
}

pub(crate) struct Particles {
    specks: Vec<Speck>,
    source: Option<Name>,
    owed: f64,
    at: Duration,
    cut: Duration,
    seed: u64,
    id: Id,
}

pub(crate) struct Specks {
    pub effects: Rc<Effects>,
    id: Id,
    now: Duration,
    cut: Duration,
    specks: Vec<Speck>,
    colour: Dye,
    frame: Option<Spot>,
    room: Spot,
    scale: f64,
}

impl Falling {
    pub const ALL: [(Self, &'static str, &'static str); 4] = [
        (Self::Sparks, "sparks", "Sparks"),
        (Self::Snow, "snow", "Snow"),
        (Self::Embers, "embers", "Embers"),
        (Self::Petals, "petals", "Petals"),
    ];

    pub fn name(self) -> &'static str {
        let own = Self::ALL.iter().find(|(known, ..)| *known == self);
        own.map_or("sparks", |(_, name, _)| name)
    }

    fn habit(self) -> Habit {
        match self {
            Self::Sparks => Habit {
                life: (0.7, 1.5),
                out: (12.0, 80.0),
                down: (10.0, 60.0),
                pull: 240.0,
                sway: (0.0, 0.0),
                pace: (0.0, 0.0),
                radius: (3.4, 6.0),
                height: 1.0,
                spin: 0.0,
                flicker: 0.0,
                softness: 1.0,
                taper: 0.0,
                core: 0.6,
                pale: 0.15,
            },
            Self::Snow => Habit {
                life: (3.0, 6.0),
                out: (3.0, 16.0),
                down: (22.0, 50.0),
                pull: 0.0,
                sway: (4.0, 14.0),
                pace: (0.8, 1.8),
                radius: (2.0, 4.6),
                height: 1.0,
                spin: 0.0,
                flicker: 0.0,
                softness: 0.55,
                taper: 0.0,
                core: 0.35,
                pale: 0.5,
            },
            Self::Embers => Habit {
                life: (1.6, 3.4),
                out: (6.0, 30.0),
                down: (14.0, 42.0),
                pull: 14.0,
                sway: (3.0, 9.0),
                pace: (2.0, 5.0),
                radius: (3.4, 6.6),
                height: 1.0,
                spin: 0.0,
                flicker: 0.35,
                softness: 0.75,
                taper: 0.0,
                core: 0.55,
                pale: 0.0,
            },
            Self::Petals => Habit {
                life: (3.0, 5.5),
                out: (6.0, 26.0),
                down: (26.0, 54.0),
                pull: 0.0,
                sway: (8.0, 20.0),
                pace: (1.2, 2.4),
                radius: (4.0, 7.0),
                height: 0.55,
                spin: 2.2,
                flicker: 0.0,
                softness: 0.0,
                taper: 0.5,
                core: 0.0,
                pale: 0.45,
            },
        }
    }
}

fn next(seed: &mut u64) -> f64 {
    *seed = seed.wrapping_add(SEED);
    let mut own = *seed;
    own = (own ^ (own >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    own = (own ^ (own >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    own ^= own >> 31;
    #[allow(clippy::cast_precision_loss)]
    let part = (own >> 11) as f64 / (1_u64 << 53) as f64;
    part
}

fn between(seed: &mut u64, (low, high): Between) -> f64 {
    low + (high - low) * next(seed)
}

impl Source {
    fn edges(&self) -> Vec<(Side, f64)> {
        let (frame, room) = (self.frame, self.room);
        let end = frame.loc + frame.size.to_point();
        let last = room.loc + room.size.to_point();
        let high = end.y.min(last.y) - frame.loc.y.max(room.loc.y);
        let wide = end.x.min(last.x) - frame.loc.x.max(room.loc.x);
        let is_free = |space: f64| space >= FREE;
        let all = [
            (Side::Left, high, is_free(frame.loc.x - room.loc.x)),
            (Side::Right, high, is_free(last.x - end.x)),
            (Side::Bottom, wide, is_free(last.y - end.y)),
        ];
        let all = all.into_iter().filter(|(_, long, _)| *long > 1.0);
        all.filter(|(.., is_open)| *is_open)
            .map(|(side, long, _)| (side, long))
            .collect()
    }

    fn speck(&self, kind: Falling, now: Duration, seed: &mut u64) -> Option<Speck> {
        let edges = self.edges();
        let whole: f64 = edges.iter().map(|(_, long)| long).sum();
        let mut left = next(seed) * whole;
        let (side, _) = edges.into_iter().find(|(_, long)| {
            left -= long;
            left <= 0.0
        })?;
        let habit = kind.habit();
        let (frame, room) = (self.frame, self.room);
        let end = frame.loc + frame.size.to_point();
        let last = room.loc + room.size.to_point();
        let down = (frame.loc.y.max(room.loc.y), end.y.min(last.y));
        let along = (frame.loc.x.max(room.loc.x), end.x.min(last.x));
        let from = match side {
            Side::Left => Point::from((frame.loc.x, between(seed, down))),
            Side::Right => Point::from((end.x, between(seed, down))),
            Side::Bottom => Point::from((between(seed, along), end.y)),
        };
        let way = match side {
            Side::Left => -1.0,
            Side::Right => 1.0,
            Side::Bottom if next(seed) < 0.5 => -1.0,
            Side::Bottom => 1.0,
        };
        Some(Speck {
            kind,
            side,
            on: self.on.clone(),
            space: self.space,
            born: now,
            life: between(seed, habit.life),
            from,
            out: way * between(seed, habit.out),
            down: between(seed, habit.down),
            sway: way * between(seed, habit.sway),
            pace: between(seed, habit.pace),
            radius: between(seed, habit.radius),
            turn: next(seed) * TAU,
            spin: habit.spin * (2.0 * next(seed) - 1.0),
            pale: habit.pale * next(seed),
        })
    }
}

impl Speck {
    fn shown(&self, now: Duration) -> Option<Shown> {
        let past = now.checked_sub(self.born)?.as_secs_f64();
        let part = past / self.life;
        if part >= 1.0 {
            return None;
        }
        let habit = self.kind.habit();
        let swing = 1.0 - (self.pace * past).cos();
        let across = self.out * past + self.sway * swing;
        let down = self.down * past + habit.pull * past * past / 2.0;
        let (long, turn) = if self.kind == Falling::Sparks {
            let fall = self.down + habit.pull * past;
            let speed = self.out.hypot(fall);
            (1.0 + (speed / 90.0).min(3.0), fall.atan2(self.out))
        } else {
            (1.0, self.turn + self.spin * past)
        };
        let radius = [self.radius * long, self.radius * habit.height];
        let (sin, cos) = turn.sin_cos();
        let reach = [
            (radius[0] * cos).hypot(radius[1] * sin),
            (radius[0] * sin).hypot(radius[1] * cos),
        ];
        let at = match self.side {
            Side::Left => (across - reach[0], down + reach[1]),
            Side::Right => (across + reach[0], down + reach[1]),
            Side::Bottom => (across, down + reach[1]),
        };
        let flicker = 1.0 - habit.flicker * (0.5 + 0.5 * (self.pace * 4.0 * past).sin());
        let alpha = (part / FADES_IN).min((1.0 - part) / FADES_OUT).min(1.0);
        Some(Shown {
            at: self.from + Point::from(at),
            radius,
            turn,
            alpha: alpha * flicker,
        })
    }

    fn place(&self, now: Duration) -> Option<Spot> {
        let shown = self.shown(now)?;
        let (sin, cos) = shown.turn.sin_cos();
        let [long, high] = shown.radius;
        let reach = Size::from((
            (long * cos).hypot(high * sin),
            (long * sin).hypot(high * cos),
        ));
        Some(Spot::new(shown.at - reach.to_point(), reach.upscale(2.0)))
    }

    fn is_over(&self, now: Duration, room: Option<Spot>) -> bool {
        let before = now.saturating_sub(KEPT);
        if self.born > before {
            return false;
        }
        let is_here = |place: Spot| room.is_none_or(|room| room.overlaps(place));
        !self.place(before).is_some_and(is_here)
    }
}

impl Particles {
    pub fn new() -> Self {
        Self {
            specks: Vec::new(),
            source: None,
            owed: 0.0,
            at: Duration::ZERO,
            cut: Duration::ZERO,
            seed: SEED,
            id: Id::new(),
        }
    }

    fn step(&mut self, now: Duration, source: Option<&Source>, kind: Falling, amount: i32) {
        let passed = now.saturating_sub(self.at).min(LONGEST).as_secs_f64();
        self.at = now;
        let room = |speck: &Speck| {
            let known = source.filter(|source| source.on == speck.on);
            known.map(|source| source.room)
        };
        self.specks.retain(|speck| !speck.is_over(now, room(speck)));
        let source = source.filter(|source| !source.edges().is_empty());
        self.source = source.map(|source| source.on.clone());
        let Some(source) = source else {
            self.owed = 0.0;
            return;
        };
        let (short, long) = kind.habit().life;
        self.owed += passed * f64::from(amount) / f64::midpoint(short, long);
        while self.owed >= 1.0 {
            self.owed -= 1.0;
            self.specks.extend(source.speck(kind, now, &mut self.seed));
        }
    }

    fn settled(source: &Source, kind: Falling, amount: i32) -> Self {
        let mut own = Self::new();
        for frame in 1..=SETTLED {
            own.step(FRAME * frame, Some(source), kind, amount);
        }
        own
    }

    fn keep(&mut self, now: Duration, mut stays: impl FnMut(&Speck) -> bool) {
        let before = self.specks.len();
        self.specks.retain(|speck| stays(speck));
        if self.specks.len() != before {
            self.cut = now;
        }
    }

    pub fn renumber(&mut self, numbers: &Renumbered) {
        for speck in &mut self.specks {
            speck.space = numbers.now(speck.space);
        }
    }

    pub fn is_moving_on(&self, monitor: &Name, now: Duration) -> bool {
        let is_seen = |speck: &Speck| speck.on == *monitor && speck.shown(now).is_some();
        self.source.as_ref() == Some(monitor) || self.specks.iter().any(is_seen)
    }

    fn drawn_on(
        &self,
        monitor: &Name,
        (frame, room): (Option<Spot>, Spot),
        colour: Dye,
        effects: &Rc<Effects>,
        scale: f64,
    ) -> Option<Specks> {
        let specks = self.specks.iter().filter(|speck| speck.on == *monitor);
        let specks: Vec<Speck> = specks.cloned().collect();
        (!specks.is_empty()).then(|| Specks {
            effects: effects.clone(),
            id: self.id.clone(),
            now: self.at,
            cut: self.cut,
            specks,
            colour,
            frame,
            room,
            scale,
        })
    }
}

impl Specks {
    pub fn settled(
        effects: &Rc<Effects>,
        source: &Source,
        (kind, amount, colour): (Falling, i32, Dye),
        scale: f64,
    ) -> Option<Self> {
        let own = Particles::settled(source, kind, amount);
        let places = (Some(source.frame), source.room);
        own.drawn_on(&source.on, places, colour, effects, scale)
    }

    fn whole(&self) -> Rectangle<i32, Physical> {
        let size = self.room.size.to_physical(self.scale).to_i32_round();
        Rectangle::from_size(size)
    }

    fn area(&self, place: Spot) -> Rectangle<i32, Physical> {
        let mut place = place;
        place.loc -= self.room.loc;
        let mut area = place.to_physical(self.scale).to_i32_up::<i32>();
        area.loc -= Point::from((1, 1));
        area.size += Size::from((2, 2));
        area
    }

    #[allow(clippy::cast_possible_truncation)]
    fn paint(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        speck: &Speck,
        to: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), GlesError> {
        let (Some(shown), Some(place)) = (speck.shown(self.now), speck.place(self.now)) else {
            return Ok(());
        };
        if self.frame.is_some_and(|frame| frame.overlaps(place)) {
            return Ok(());
        }
        let area = self.area(place);
        let own: Vec<_> = damage
            .iter()
            .filter_map(|damage| damage.intersection(area))
            .map(|damage| Rectangle::new(damage.loc - area.loc, damage.size))
            .collect();
        if own.is_empty() {
            return Ok(());
        }
        let habit = speck.kind.habit();
        let at = (shown.at - self.room.loc).to_physical(self.scale) - area.loc.to_f64();
        let paler = |part: u8| {
            let part = f64::from(part) / 255.0;
            (part + (1.0 - part) * speck.pale) as f32
        };
        let [red, green, blue] = self.colour.map(paler);
        let (sin, cos) = shown.turn.sin_cos();
        let radius = shown.radius.map(|own| (own * self.scale) as f32);
        let size: Size<i32, Buffer> = (area.size.w, area.size.h).into();
        let uniforms = [
            uniform("colour", UniformValue::_4f(red, green, blue, 1.0)),
            uniform("centre", UniformValue::_2f(at.x as f32, at.y as f32)),
            uniform("axis", UniformValue::_2f(cos as f32, sin as f32)),
            uniform("radius", UniformValue::_2f(radius[0], radius[1])),
            uniform(
                "make",
                UniformValue::_3f(habit.softness as f32, habit.taper as f32, habit.core as f32),
            ),
        ];
        frame.render_pixel_shader_to(
            &self.effects.speck,
            Rectangle::from_size(size.to_f64()),
            Rectangle::new(area.loc + to.loc, area.size),
            size,
            Some(&own),
            shown.alpha as f32,
            &uniforms,
        )
    }
}

impl Element for Specks {
    fn id(&self) -> &Id {
        &self.id
    }

    #[allow(clippy::cast_possible_truncation)]
    fn current_commit(&self) -> CommitCounter {
        CommitCounter::from(self.now.as_micros() as usize)
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        let size = self.whole().size.to_f64();
        Rectangle::from_size((size.w, size.h).into())
    }

    fn geometry(&self, _: Scale<f64>) -> Rectangle<i32, Physical> {
        self.whole()
    }

    fn damage_since(
        &self,
        scale: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        let whole = self.geometry(scale);
        let passed = self.current_commit().distance(commit);
        let passed = passed.and_then(|passed| u64::try_from(passed).ok());
        let passed = passed.map(Duration::from_micros);
        let before = passed
            .filter(|passed| *passed <= KEPT)
            .and_then(|passed| self.now.checked_sub(passed))
            .filter(|before| *before >= self.cut);
        let Some(before) = before else {
            return DamageSet::from_slice(&[whole]);
        };
        if before == self.now {
            return DamageSet::default();
        }
        let places = self.specks.iter().flat_map(|speck| {
            let own = [speck.place(before), speck.place(self.now)];
            own.into_iter().flatten()
        });
        places
            .filter_map(|place| self.area(place).intersection(whole))
            .collect()
    }
}

impl RenderElement<GlesRenderer> for Specks {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        _: Rectangle<f64, Buffer>,
        to: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        _: &[Rectangle<i32, Physical>],
        _: Option<&UserDataMap>,
    ) -> Result<(), GlesError> {
        self.specks
            .iter()
            .try_for_each(|speck| self.paint(frame, speck, to, damage))
    }
}

impl State {
    fn source_of_particles(&self) -> Option<Source> {
        let is_on = self.config.particles.enabled && self.config.animations.enabled;
        if !is_on || self.is_locked() || self.picker.is_some() || !self.shows_frames() {
            return None;
        }
        let pane = self.focused().and_then(|window| self.pane(window))?;
        if pane.is_fullscreen || pane.is_new() || !self.is_visible(pane) {
            return None;
        }
        let monitor = self.monitor_of(pane.space);
        let is_switching = monitor.switch.is_some();
        let is_covered = self.fullscreen_in(pane.space).is_some();
        (!is_switching && !is_covered).then(|| Source {
            frame: self.frame_of(pane),
            room: monitor.area.to_f64(),
            on: monitor.name.clone(),
            space: pane.space,
        })
    }

    fn frame_of(&self, pane: &Pane) -> Spot {
        let mut frame = pane.look.place.at(self.moment);
        frame.loc += self.carried(pane).unwrap_or_default().to_f64();
        frame.loc += pane.look.dodged(self.moment);
        frame
    }

    pub(crate) fn step_particles(&mut self) {
        let now = self.moment;
        let source = self.source_of_particles();
        let shown: Vec<(Name, u32)> = self
            .monitors
            .iter()
            .filter(|monitor| monitor.switch.is_none())
            .map(|monitor| (monitor.name.clone(), monitor.space))
            .collect();
        let is_on = self.config.particles.enabled && self.config.animations.enabled;
        self.particles.keep(now, |speck| {
            let mut shown = shown.iter();
            is_on && shown.any(|(name, space)| *name == speck.on && *space == speck.space)
        });
        let own = &self.config.particles;
        self.particles
            .step(now, source.as_ref(), own.kind, own.amount);
    }

    pub(crate) fn specks_on(
        &self,
        effects: Option<&Rc<Effects>>,
        monitor: &Monitor,
    ) -> Option<Specks> {
        let colour = dye(&self.config.particles.colour)?;
        let focused = self.focused().and_then(|window| self.pane(window));
        let frame = focused.map(|pane| self.frame_of(pane));
        let places = (frame, monitor.area.to_f64());
        self.particles
            .drawn_on(&monitor.name, places, colour, effects?, monitor.scale())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::backend::allocator::Fourcc;
    use smithay::backend::renderer::damage::OutputDamageTracker;
    use smithay::backend::renderer::gles::GlesTexture;
    use smithay::backend::renderer::{Bind, ExportMem, Offscreen};
    use smithay::utils::Transform;

    fn source() -> Source {
        Source {
            frame: Spot::new((300.0, 200.0).into(), (800.0, 500.0).into()),
            room: Spot::from_size((1920.0, 1080.0).into()),
            on: "one".into(),
            space: 1,
        }
    }

    #[test]
    fn particles_fall_beside_and_below_the_window_only() {
        let source = source();
        for (kind, name, _) in Falling::ALL {
            let mut seed = 7;
            let mut sides = [0; 3];
            for _ in 0..600 {
                let speck = source.speck(kind, Duration::ZERO, &mut seed).unwrap();
                sides[speck.side as usize] += 1;
                let mut lowest = f64::MIN;
                for step in 0..80 {
                    let now = Duration::from_millis(100 * step);
                    let Some(place) = speck.place(now) else {
                        break;
                    };
                    let end = place.loc + place.size.to_point();
                    let window = source.frame;
                    let bottom = window.loc.y + window.size.h;
                    let is_out = end.x <= window.loc.x + 1e-6
                        || place.loc.x >= window.loc.x + window.size.w - 1e-6
                        || place.loc.y >= bottom - 1e-6;
                    assert!(is_out, "{name} {speck:?} {place:?}");
                    assert!(place.loc.y >= window.loc.y - 1e-6, "{name} {speck:?}");
                    let middle = speck.shown(now).unwrap().at.y;
                    assert!(middle > lowest - 3.0, "{name} rises");
                    lowest = lowest.max(middle);
                }
            }
            assert!(sides.iter().all(|count| *count > 100), "{name} {sides:?}");
        }
    }

    #[test]
    fn edges_without_room_have_no_particles() {
        let mut own = source();
        own.frame = Spot::new((0.0, 30.0).into(), (1200.0, 1050.0).into());
        let sides: Vec<Side> = own.edges().into_iter().map(|(side, _)| side).collect();
        assert_eq!(sides, [Side::Right]);
        own.frame = own.room;
        let mut all = Particles::new();
        for frame in 1..200 {
            all.step(FRAME * frame, Some(&own), Falling::Snow, 200);
        }
        assert!(all.specks.is_empty());
        assert!(!all.is_moving_on(&own.on, all.at));
    }

    #[test]
    fn the_amount_is_in_the_air_and_all_end() {
        let source = source();
        for (kind, name, _) in Falling::ALL {
            let mut all = Particles::settled(&source, kind, 60);
            let now = all.at;
            let count = all.specks.iter().filter(|own| own.shown(now).is_some());
            assert!((35..=85).contains(&count.count()), "{name}");
            assert!(all.is_moving_on(&source.on, now));
            assert!(!all.is_moving_on(&"other".into(), now));
            for frame in 1..=SETTLED + 60 {
                all.step(now + FRAME * frame, None, kind, 60);
            }
            assert!(all.specks.is_empty() && !all.is_moving_on(&source.on, all.at));
        }
    }

    #[test]
    fn particles_that_vanish_at_once_are_cleared_everywhere() {
        let mut all = Particles::settled(&source(), Falling::Snow, 60);
        let now = all.at;
        all.keep(now, |_| true);
        assert_eq!(all.cut, Duration::ZERO);
        all.keep(now, |_| false);
        assert_eq!((all.cut, all.specks.len()), (now, 0));
    }

    #[test]
    fn particles_leave_no_trails() {
        let Ok(mut renderer) = crate::headless::renderer() else {
            return;
        };
        let effects = Effects::of(&mut renderer).unwrap();
        let mut source = source();
        source.frame = Spot::new((60.0, 40.0).into(), (150.0, 90.0).into());
        source.room = Spot::from_size((320.0, 240.0).into());
        let size: Size<i32, Physical> = (320, 240).into();
        let area: Rectangle<i32, Buffer> = Rectangle::from_size((320, 240).into());
        let ground = [0.1, 0.2, 0.3, 1.0];
        for (kind, name, _) in Falling::ALL {
            let mut texture =
                || -> GlesTexture { renderer.create_buffer(Fourcc::Abgr8888, area.size).unwrap() };
            let (mut kept, mut fresh) = (texture(), texture());
            let new = || OutputDamageTracker::new(size, 1.0, Transform::Normal);
            let mut tracker = new();
            let mut all = Particles::new();
            let mut elements = Vec::new();
            for frame in 1..=120 {
                if frame == 90 {
                    let mut at = 0;
                    all.keep(FRAME * frame, |_| {
                        at += 1;
                        at % 2 == 0
                    });
                    source.frame.loc.x += 12.0;
                }
                all.step(FRAME * frame, Some(&source), kind, 80);
                let places = (Some(source.frame), source.room);
                let drawn = all.drawn_on(&source.on, places, [250, 120, 30], &effects, 1.0);
                elements = drawn.into_iter().collect::<Vec<Specks>>();
                let mut target = renderer.bind(&mut kept).unwrap();
                tracker
                    .render_output(&mut renderer, &mut target, 1, &elements, ground)
                    .unwrap();
            }
            {
                let mut target = renderer.bind(&mut fresh).unwrap();
                new()
                    .render_output(&mut renderer, &mut target, 0, &elements, ground)
                    .unwrap();
            }
            let [kept, fresh] = [&mut kept, &mut fresh].map(|texture| {
                let target = renderer.bind(texture).unwrap();
                let copy = renderer.copy_framebuffer(&target, area, Fourcc::Abgr8888);
                renderer.map_texture(&copy.unwrap()).unwrap().to_vec()
            });
            let far = kept.iter().zip(&fresh);
            let far = far.filter(|(one, other)| one.abs_diff(**other) > 2);
            assert_eq!(far.count(), 0, "{name}");
            let (first, _) = fresh.as_chunks::<4>();
            let seen = first.iter().filter(|pixel| **pixel != first[0]);
            assert!(seen.count() > 100, "{name}");
        }
    }
}
