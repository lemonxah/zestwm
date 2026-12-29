use crate::state::State;
use smithay::backend::input::InputTime;
use smithay::input::pointer::{
    GestureHoldBeginEvent, GestureHoldEndEvent, GesturePinchBeginEvent, GesturePinchEndEvent,
    GesturePinchUpdateEvent, GestureSwipeBeginEvent, GestureSwipeEndEvent, GestureSwipeUpdateEvent,
};
use smithay::utils::{Logical, Point, SERIAL_COUNTER};

const FAR: f64 = 120.0;

impl State {
    pub(crate) fn swipe_begins(&mut self, fingers: u32, time: InputTime) {
        let own = self.config.pointer.swipe_fingers;
        if own > 0 && own.cast_unsigned() == fingers && !self.is_locked() {
            self.swiped = Some(Point::default());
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
        if let Some(swiped) = &mut self.swiped {
            *swiped += delta;
            return;
        }
        let event = GestureSwipeUpdateEvent { time, delta };
        self.pointer.clone().gesture_swipe_update(self, &event);
    }

    pub(crate) fn swipe_ends(&mut self, cancelled: bool, time: InputTime) {
        if let Some(moved) = self.swiped.take() {
            if !cancelled && moved.x.abs() >= FAR && moved.x.abs() > moved.y.abs() {
                self.go_beside(moved.x < 0.0);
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

    fn go_beside(&mut self, is_next: bool) {
        let monitor = self.active_monitor();
        let now = monitor.space;
        let own = monitor.spaces.iter().copied();
        let open = self.spaces.iter().filter(|space| {
            space.home == monitor.name && self.panes.iter().any(|pane| pane.space == space.number)
        });
        let all = own.chain(open.map(|space| space.number));
        let beside = if is_next {
            all.filter(|number| *number > now).min()
        } else {
            all.filter(|number| *number < now).max()
        };
        if let Some(number) = beside {
            self.go_to_space(number);
        }
    }
}
