use crate::monitors::{Monitor, Name};
use crate::state::State;
use smithay::backend::input::InputTime;
use smithay::input::pointer::{
    GestureHoldBeginEvent, GestureHoldEndEvent, GesturePinchBeginEvent, GesturePinchEndEvent,
    GesturePinchUpdateEvent, GestureSwipeBeginEvent, GestureSwipeEndEvent, GestureSwipeUpdateEvent,
};
use smithay::utils::{Logical, Point, SERIAL_COUNTER};
use std::time::Duration;

const LENGTH: f64 = 400.0;
const ENOUGH: f64 = 0.3;
const DECIDED: f64 = 12.0;
const FAST: f64 = 0.5;
const STALE: Duration = Duration::from_millis(80);
const EDGE: f64 = 0.12;

pub(crate) struct Swipe {
    on: Name,
    moved: Point<f64, Logical>,
    is_sideways: Option<bool>,
    speed: f64,
    last: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pull {
    pub to: Option<u32>,
    pub part: f64,
    pub is_forward: bool,
}

impl Pull {
    pub(crate) fn shown(self) -> f64 {
        if self.to.is_some() {
            self.part
        } else {
            self.part * EDGE
        }
    }
}

impl Swipe {
    fn moves(&mut self, delta: Point<f64, Logical>, now: u64) {
        self.moved += delta;
        self.moved.x = self.moved.x.clamp(-LENGTH, LENGTH);
        if self.is_sideways.is_none() && self.moved.x.hypot(self.moved.y) >= DECIDED {
            self.is_sideways = Some(self.moved.x.abs() > self.moved.y.abs());
        }
        let passed = Duration::from_micros(now.saturating_sub(self.last));
        if !passed.is_zero() {
            let speed = delta.x / (passed.as_secs_f64() * 1000.0);
            self.speed = f64::midpoint(self.speed, speed);
            self.last = now;
        }
    }

    fn flick(&self, now: u64) -> Option<bool> {
        let is_stale = Duration::from_micros(now.saturating_sub(self.last)) > STALE;
        (!is_stale && self.speed.abs() >= FAST).then_some(self.speed < 0.0)
    }
}

impl State {
    pub(crate) fn swipe_begins(&mut self, fingers: u32, time: InputTime) {
        let own = self.config.pointer.swipe_fingers;
        if own > 0 && own.cast_unsigned() == fingers && !self.is_locked() {
            let on = self.active_monitor().name.clone();
            if let Some(monitor) = self.monitor_mut(&on) {
                monitor.switch = None;
            }
            self.swiped = Some(Swipe {
                on,
                moved: Point::default(),
                is_sideways: None,
                speed: 0.0,
                last: time.micros(),
            });
            return;
        }
        let event = GestureSwipeBeginEvent {
            serial: SERIAL_COUNTER.next_serial(),
            time,
            fingers,
        };
        self.pointer.clone().gesture_swipe_begin(self, &event);
    }

    pub(crate) fn swipe_moves(&mut self, delta: Point<f64, Logical>, time: InputTime) {
        if let Some(swipe) = &mut self.swiped {
            swipe.moves(delta, time.micros());
            self.redraw = true;
            return;
        }
        let event = GestureSwipeUpdateEvent { time, delta };
        self.pointer.clone().gesture_swipe_update(self, &event);
    }

    pub(crate) fn swipe_ends(&mut self, cancelled: bool, time: InputTime) {
        if self.swiped.is_some() {
            let pull = self
                .monitors
                .iter()
                .find_map(|monitor| self.pull_on(monitor));
            let swipe = self.swiped.take();
            self.redraw = true;
            if let Some((swipe, pull)) = swipe.zip(pull) {
                let goes = !cancelled
                    && swipe
                        .flick(time.micros())
                        .map_or(pull.part >= ENOUGH, |is_forward| {
                            is_forward == pull.is_forward
                        });
                self.settle(&swipe.on, pull, goes);
            }
            return;
        }
        let event = GestureSwipeEndEvent {
            serial: SERIAL_COUNTER.next_serial(),
            time,
            cancelled,
        };
        self.pointer.clone().gesture_swipe_end(self, &event);
    }

    pub(crate) fn pull_on(&self, monitor: &Monitor) -> Option<Pull> {
        let mut swiped = self.swiped.iter();
        let swipe = swiped.find(|swipe| swipe.on == monitor.name)?;
        let part = -swipe.moved.x / LENGTH;
        if swipe.is_sideways != Some(true) || part == 0.0 {
            return None;
        }
        let is_forward = part > 0.0;
        Some(Pull {
            to: self.beside(monitor, is_forward),
            part: part.abs().min(1.0),
            is_forward,
        })
    }

    fn settle(&mut self, on: &Name, pull: Pull, goes: bool) {
        let Some(from) = self.monitor_named(on).map(|monitor| monitor.space) else {
            return;
        };
        match pull.to.filter(|_| goes) {
            Some(to) => {
                self.go_to_space(to);
                self.slide_on(on, Some(from), pull.part, pull.is_forward);
            }
            None => self.slide_on(on, pull.to, 1.0 - pull.shown(), !pull.is_forward),
        }
    }

    pub(crate) fn pinch_begins(&mut self, fingers: u32, time: InputTime) {
        let event = GesturePinchBeginEvent {
            serial: SERIAL_COUNTER.next_serial(),
            time,
            fingers,
        };
        self.pointer.clone().gesture_pinch_begin(self, &event);
    }

    pub(crate) fn pinch_moves(
        &mut self,
        delta: Point<f64, Logical>,
        scale: f64,
        rotation: f64,
        time: InputTime,
    ) {
        let event = GesturePinchUpdateEvent {
            time,
            delta,
            scale,
            rotation,
        };
        self.pointer.clone().gesture_pinch_update(self, &event);
    }

    pub(crate) fn pinch_ends(&mut self, cancelled: bool, time: InputTime) {
        let event = GesturePinchEndEvent {
            serial: SERIAL_COUNTER.next_serial(),
            time,
            cancelled,
        };
        self.pointer.clone().gesture_pinch_end(self, &event);
    }

    pub(crate) fn hold_begins(&mut self, fingers: u32, time: InputTime) {
        let event = GestureHoldBeginEvent {
            serial: SERIAL_COUNTER.next_serial(),
            time,
            fingers,
        };
        self.pointer.clone().gesture_hold_begin(self, &event);
    }

    pub(crate) fn hold_ends(&mut self, cancelled: bool, time: InputTime) {
        let event = GestureHoldEndEvent {
            serial: SERIAL_COUNTER.next_serial(),
            time,
            cancelled,
        };
        self.pointer.clone().gesture_hold_end(self, &event);
    }

    fn beside(&self, monitor: &Monitor, is_next: bool) -> Option<u32> {
        let now = monitor.space;
        let own = monitor.spaces.iter().copied();
        let open = self.spaces.iter().filter(|space| {
            space.home == monitor.name && self.panes.iter().any(|pane| pane.space == space.number)
        });
        let all = own.chain(open.map(|space| space.number));
        if is_next {
            all.filter(|number| *number > now).min()
        } else {
            all.filter(|number| *number < now).max()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1000;

    fn swipe() -> Swipe {
        Swipe {
            on: "A-1".into(),
            moved: Point::default(),
            is_sideways: None,
            speed: 0.0,
            last: 0,
        }
    }

    #[test]
    fn a_swipe_is_to_the_side_or_not_at_all() {
        let mut sideways = swipe();
        sideways.moves((-5.0, 1.0).into(), 8 * MS);
        assert_eq!(sideways.is_sideways, None);
        sideways.moves((-20.0, 4.0).into(), 16 * MS);
        sideways.moves((0.0, 90.0).into(), 24 * MS);
        assert_eq!(sideways.is_sideways, Some(true));
        let mut down = swipe();
        down.moves((8.0, 30.0).into(), 8 * MS);
        down.moves((200.0, 0.0).into(), 16 * MS);
        assert_eq!(down.is_sideways, Some(false));
    }

    #[test]
    fn a_swipe_stops_at_one_workspace() {
        let mut far = swipe();
        far.moves((-900.0, 0.0).into(), 8 * MS);
        assert_eq!(far.moved.x, -LENGTH);
        far.moves((100.0, 0.0).into(), 16 * MS);
        assert_eq!(far.moved.x, 100.0 - LENGTH);
    }

    #[test]
    fn a_fast_swipe_is_a_flick_until_the_fingers_rest() {
        let mut fast = swipe();
        for step in 1..=5 {
            fast.moves((-10.0, 0.0).into(), step * 8 * MS);
        }
        assert_eq!(fast.flick(41 * MS), Some(true));
        assert_eq!(fast.flick(400 * MS), None);
        fast.moves((30.0, 0.0).into(), 48 * MS);
        fast.moves((30.0, 0.0).into(), 56 * MS);
        assert_eq!(fast.flick(57 * MS), Some(false));
        let mut slow = swipe();
        for step in 1..=5 {
            slow.moves((-1.0, 0.0).into(), step * 8 * MS);
        }
        assert_eq!(slow.flick(41 * MS), None);
        let mut at_once = swipe();
        at_once.moves((-60.0, 0.0).into(), 0);
        assert_eq!(at_once.flick(0), None);
    }

    #[test]
    fn a_pull_at_the_last_workspace_moves_a_little() {
        let pull = |to| Pull {
            to,
            part: 0.5,
            is_forward: true,
        };
        assert!((pull(Some(2)).shown() - 0.5).abs() < 1e-9);
        assert!((pull(None).shown() - 0.5 * EDGE).abs() < 1e-9);
    }
}
