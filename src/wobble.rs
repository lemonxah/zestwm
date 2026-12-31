use crate::looks::Spot;
use crate::state::State;
use crate::tree::Area;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::Texture;
use smithay::backend::renderer::element::Id;
use smithay::backend::renderer::gles::GlesTexture;
use smithay::utils::{Buffer, Logical, Point, Size};
use std::cell::{Cell, RefCell};
use std::time::Duration;

const SIDE: usize = 4;
const POINTS: usize = SIDE * SIDE;
const EVENLY: f64 = 0.0625;
const BETWEEN: f64 = 1400.0;
const HOME: f64 = 600.0;
const FRICTION: f64 = 17.0;
const DAMPING: f64 = 16.0;
const STEP: f64 = 0.002;
const LONGEST: f64 = 0.05;
const SMOOTHED: f64 = 0.01;
const STEEPEST: f64 = 0.2;
const STILL: f64 = 0.4;
const SLOW: f64 = 8.0;

type Pair = [f64; 2];

pub(crate) struct Wobble {
    pub ids: [Id; 2],
    pub drawn: Cell<usize>,
    cloths: RefCell<[Option<GlesTexture>; 2]>,
    place: Spot,
    at: Duration,
    pulls: [Pair; POINTS],
    speeds: [Pair; POINTS],
    own_speed: Pair,
    grip: [f64; POINTS],
    is_flat: bool,
}

fn weights(at: f64) -> [f64; SIDE] {
    let left = 1.0 - at;
    [
        left * left * left,
        3.0 * left * left * at,
        3.0 * left * at * at,
        at * at * at,
    ]
}

fn part(at: usize) -> Pair {
    #[allow(clippy::cast_precision_loss)]
    let along = |at: usize| at as f64 / (SIDE - 1) as f64;
    [along(at % SIDE), along(at / SIDE)]
}

fn rest(place: Spot, at: usize) -> Pair {
    let [x, y] = part(at);
    [
        place.loc.x + x * place.size.w,
        place.loc.y + y * place.size.h,
    ]
}

fn length([x, y]: Pair) -> f64 {
    x.hypot(y)
}

fn neighbours(at: usize) -> impl Iterator<Item = usize> {
    let (x, y) = (at % SIDE, at / SIDE);
    [
        (x > 0).then(|| at - 1),
        (x + 1 < SIDE).then(|| at + 1),
        (y > 0).then(|| at - SIDE),
        (y + 1 < SIDE).then(|| at + SIDE),
    ]
    .into_iter()
    .flatten()
}

fn hold(all: &mut [Pair; POINTS], held: &[f64; POINTS], wanted: Pair) {
    let whole: f64 = held.iter().map(|weight| weight * weight).sum();
    for side in 0..2 {
        let now: f64 = all.iter().zip(held).map(|(own, by)| own[side] * by).sum();
        let missing = (wanted[side] - now) / whole;
        for (own, by) in all.iter_mut().zip(held) {
            own[side] += missing * by;
        }
    }
}

impl Wobble {
    pub fn new(place: Spot, at: Duration) -> Self {
        Self {
            ids: [Id::new(), Id::new()],
            drawn: Cell::new(0),
            cloths: RefCell::new([None, None]),
            place,
            at,
            pulls: [[0.0; 2]; POINTS],
            speeds: [[0.0; 2]; POINTS],
            own_speed: [0.0; 2],
            grip: [EVENLY; POINTS],
            is_flat: true,
        }
    }

    pub fn is_flat(&self) -> bool {
        self.is_flat
    }

    pub fn pulls(&self) -> &[Pair; POINTS] {
        &self.pulls
    }

    pub fn reach(&self, area: Area) -> Area {
        let edge = |side: usize, choose: fn(f64, f64) -> f64| {
            self.pulls.iter().map(|pull| pull[side]).fold(0.0, choose)
        };
        let start = area.loc.to_f64() + Point::from((edge(0, f64::min), edge(1, f64::min)));
        let end = area.loc.to_f64() + area.size.to_f64().to_point();
        let end = end + Point::from((edge(0, f64::max), edge(1, f64::max)));
        Spot::new(start, (end - start).to_size()).to_i32_up()
    }

    pub fn known_cloth(
        &self,
        at: usize,
        size: Size<i32, Buffer>,
        format: Fourcc,
    ) -> Option<GlesTexture> {
        let known = self.cloths.borrow_mut()[at].take();
        known.filter(|texture| texture.size() == size && texture.format() == Some(format))
    }

    pub fn keep_cloth(&self, at: usize, texture: GlesTexture) {
        self.cloths.borrow_mut()[at] = Some(texture);
    }

    fn weights_at(&self, at: Point<f64, Logical>) -> [f64; POINTS] {
        let along = |at: f64, start: f64, length: f64| ((at - start) / length).clamp(0.0, 1.0);
        let place = self.place;
        let wide = weights(along(at.x, place.loc.x, place.size.w));
        let high = weights(along(at.y, place.loc.y, place.size.h));
        std::array::from_fn(|at| wide[at % SIDE] * high[at / SIDE])
    }

    pub fn step(&mut self, place: Spot, now: Duration, held_at: Option<Point<f64, Logical>>) {
        let passed = now.saturating_sub(self.at).as_secs_f64();
        let old = std::mem::replace(&mut self.place, place);
        self.at = now;
        for (at, pull) in self.pulls.iter_mut().enumerate() {
            let (before, after) = (rest(old, at), rest(place, at));
            for side in 0..2 {
                pull[side] += before[side] - after[side];
            }
        }
        if passed > 0.0 {
            let share = passed / (passed + SMOOTHED);
            let moved = [place.loc.x - old.loc.x, place.loc.y - old.loc.y];
            for (own, moved) in self.own_speed.iter_mut().zip(moved) {
                *own += (moved / passed - *own) * share;
            }
        }
        if let Some(at) = held_at {
            self.grip = self.weights_at(at);
        }
        let mut left = passed.min(LONGEST);
        while left > 0.0 {
            self.advance(left.min(STEP));
            left -= STEP;
        }
        hold(&mut self.pulls, &self.grip, [0.0; 2]);
        self.keep_whole();
        let is_still = self.pulls.iter().all(|pull| length(*pull) < STILL)
            && self.speeds.iter().all(|speed| length(*speed) < SLOW);
        self.is_flat = is_still;
        if is_still {
            self.pulls = [[0.0; 2]; POINTS];
            self.speeds = [[0.0; 2]; POINTS];
        }
    }

    fn advance(&mut self, time: f64) {
        let pulls = self.pulls;
        for (at, speed) in self.speeds.iter_mut().enumerate() {
            for side in 0..2 {
                let own = pulls[at][side];
                let others: f64 = neighbours(at).map(|other| pulls[other][side] - own).sum();
                let within = speed[side] - self.own_speed[side];
                let force =
                    BETWEEN * others - HOME * own - FRICTION * speed[side] - DAMPING * within;
                speed[side] += force * time;
            }
        }
        hold(&mut self.speeds, &self.grip, self.own_speed);
        for (pull, speed) in self.pulls.iter_mut().zip(&self.speeds) {
            for side in 0..2 {
                pull[side] += (speed[side] - self.own_speed[side]) * time;
            }
        }
    }

    fn keep_whole(&mut self) {
        #[allow(clippy::cast_precision_loss)]
        let parts = (SIDE - 1) as f64;
        let size = self.place.size;
        let steepest = (0..POINTS)
            .flat_map(|at| neighbours(at).map(move |other| (at, other)))
            .map(|(at, other)| {
                let ([x, y], [to_x, to_y]) = (self.pulls[at], self.pulls[other]);
                let across = at / SIDE == other / SIDE;
                let space = if across { size.w } else { size.h } / parts;
                length([x - to_x, y - to_y]) / space.max(1.0)
            })
            .fold(0.0, f64::max);
        if steepest > STEEPEST {
            for number in self.pulls.iter_mut().flatten() {
                *number *= STEEPEST / steepest;
            }
        }
    }
}

impl State {
    pub(crate) fn step_wobbles(&mut self) {
        let (now, pointer) = (self.moment, self.pointer_at);
        let has_animations = self.config.animations.enabled;
        for at in 0..self.panes.len() {
            let pane = &self.panes[at];
            let mut drags = self.drag.iter().filter(|drag| drag.edges.is_none());
            let is_held = drags.any(|drag| drag.window == pane.window);
            let is_free = has_animations && pane.look.style.end().wobbles && !pane.is_fullscreen;
            if pane.look.wobble.is_none() && !(is_held && is_free) {
                continue;
            }
            let mut place = pane.look.place.at(now);
            place.loc += self.carried(pane).unwrap_or_default().to_f64();
            let known = &mut self.panes[at].look.wobble;
            let wobble = known.get_or_insert_with(|| Wobble::new(place, now));
            wobble.step(place, now, is_held.then_some(pointer));
            if !is_free || (!is_held && wobble.is_flat()) {
                *known = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Duration = Duration::from_millis(8);

    fn place(x: f64) -> Spot {
        Spot::new((x, 100.0).into(), (900.0, 600.0).into())
    }

    fn shown(wobble: &Wobble, at: Point<f64, Logical>) -> Pair {
        let weights = wobble.weights_at(at);
        std::array::from_fn(|side| {
            let pulls = wobble.pulls.iter().zip(weights);
            pulls.map(|(pull, weight)| pull[side] * weight).sum()
        })
    }

    fn furthest(wobble: &Wobble) -> f64 {
        let all = wobble.pulls.iter();
        all.map(|pull| length(*pull)).fold(0.0, f64::max)
    }

    #[test]
    fn the_held_point_stays_at_the_pointer_and_the_rest_lags_behind() {
        let mut wobble = Wobble::new(place(0.0), Duration::ZERO);
        let (mut now, mut x) = (Duration::ZERO, 0.0);
        for _ in 0..30 {
            now += FRAME;
            x += 10.0;
            let pointer = Point::from((x + 450.0, 110.0));
            wobble.step(place(x), now, Some(pointer));
            assert!(length(shown(&wobble, pointer)) < 1e-6);
        }
        assert!(!wobble.is_flat());
        let below = wobble.pulls[POINTS - 2][0];
        assert!((-300.0..-10.0).contains(&below), "{below}");
    }

    fn swing(across: f64, down: f64) -> (f64, f64, u32) {
        let mut wobble = Wobble::new(place(0.0), Duration::ZERO);
        let (mut now, mut x) = (Duration::ZERO, 0.0);
        let grip = |x: f64| Point::from((x + across * 900.0, 100.0 + down * 600.0));
        let corner = |wobble: &Wobble, x: f64| {
            let ends = [(0.0, 0.0), (900.0, 0.0), (0.0, 600.0), (900.0, 600.0)];
            let all = ends.map(|(wide, high)| shown(wobble, (x + wide, 100.0 + high).into())[0]);
            (
                all.into_iter().fold(0.0, f64::min),
                all.into_iter().fold(0.0, f64::max),
            )
        };
        let (mut lag, mut back, mut frames) = (0.0_f64, 0.0_f64, 0);
        for _ in 0..30 {
            now += FRAME;
            x += 6.4;
            wobble.step(place(x), now, Some(grip(x)));
            lag = lag.max(-corner(&wobble, x).0);
        }
        while !wobble.is_flat() {
            now += FRAME;
            wobble.step(place(x), now, None);
            assert!(length(shown(&wobble, grip(x))) < 1e-6);
            back = back.max(corner(&wobble, x).1);
            frames += 1;
            assert!(frames < 100, "{}", furthest(&wobble));
        }
        assert!(furthest(&wobble) < 1e-9);
        (lag, back, frames)
    }

    #[test]
    fn a_window_that_was_let_go_swings_around_the_grip_and_comes_to_rest() {
        let (lag, back, frames) = swing(0.5, 0.02);
        assert!((40.0..75.0).contains(&lag), "{lag}");
        assert!((5.0..20.0).contains(&back), "{back}");
        assert!((20..50).contains(&frames), "{frames}");
    }

    #[test]
    fn a_window_held_near_an_end_wobbles_like_one_held_in_the_middle() {
        let (usual, _, still) = swing(0.5, 0.02);
        for (across, down) in [
            (0.0, 0.02),
            (0.1, 0.02),
            (0.9, 0.02),
            (1.0, 0.02),
            (1.0, 1.0),
        ] {
            let (lag, back, frames) = swing(across, down);
            assert!(lag < 1.2 * usual, "{across} {down}: {lag} {usual}");
            assert!(back < 20.0, "{across} {down}: {back}");
            assert!(frames < still + 15, "{across} {down}: {frames} {still}");
        }
    }

    #[test]
    fn it_looks_the_same_at_every_refresh_rate() {
        let end = |frame: Duration| {
            let mut wobble = Wobble::new(place(0.0), Duration::ZERO);
            let mut now = Duration::ZERO;
            while now < Duration::from_millis(240) {
                now += frame;
                let x = now.as_secs_f64() * 1000.0;
                wobble.step(place(x), now, Some((x + 100.0, 300.0).into()));
            }
            wobble.pulls[POINTS - 1][0]
        };
        let (slow, fast) = (
            end(Duration::from_millis(16)),
            end(Duration::from_millis(4)),
        );
        assert!((slow - fast).abs() < 0.25 * fast.abs(), "{slow} {fast}");
    }

    #[test]
    fn a_very_fast_movement_does_not_fold_the_window() {
        let mut wobble = Wobble::new(place(0.0), Duration::ZERO);
        let mut now = Duration::ZERO;
        for turn in 0..60 {
            now += FRAME;
            let x = if turn % 4 < 2 { 0.0 } else { 3000.0 };
            wobble.step(place(x), now, Some((x + 5.0, 105.0).into()));
            for at in 0..POINTS {
                for other in neighbours(at) {
                    let ([x, y], [to_x, to_y]) = (wobble.pulls[at], wobble.pulls[other]);
                    let is_across = at / SIDE == other / SIDE;
                    let space = if is_across { 300.0 } else { 200.0 };
                    assert!(length([x - to_x, y - to_y]) <= STEEPEST * space + 1e-6);
                }
            }
        }
    }

    #[test]
    fn a_held_window_that_stops_needs_no_more_pictures() {
        let mut wobble = Wobble::new(place(0.0), Duration::ZERO);
        let mut now = Duration::ZERO;
        wobble.step(place(0.0), now, Some((10.0, 110.0).into()));
        assert!(wobble.is_flat());
        now += FRAME;
        wobble.step(place(60.0), now, Some((70.0, 110.0).into()));
        assert!(!wobble.is_flat());
        for _ in 0..250 {
            now += FRAME;
            wobble.step(place(60.0), now, Some((70.0, 110.0).into()));
        }
        assert!(wobble.is_flat());
    }
}
