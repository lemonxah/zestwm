use crate::binds::LEFT_BUTTON;
use crate::state::State;
use crate::windows::Under;
use smithay::backend::input::{ButtonState, InputTime, TouchSlot};
use smithay::input::touch::{DownEvent, MotionEvent, TouchHandle, UpEvent};
use smithay::reexports::wayland_server::Resource;
use smithay::utils::{Logical, Point, SERIAL_COUNTER};
use std::collections::HashMap;

#[derive(Default)]
pub struct Fingers {
    touch: Option<TouchHandle<State>>,
    acting: Option<TouchSlot>,
    places: HashMap<TouchSlot, Point<f64, Logical>>,
    is_frame_due: bool,
    pub(crate) hide_pointer: bool,
}

impl Fingers {
    pub(crate) fn place(&self, slot: TouchSlot) -> Option<Point<f64, Logical>> {
        self.places.get(&slot).copied()
    }

    pub(crate) fn touch(&self) -> Option<TouchHandle<State>> {
        self.touch.clone()
    }
}

impl State {
    pub(crate) fn offer_touch(&mut self, is_there: bool) {
        if is_there && self.fingers.touch.is_none() {
            self.fingers.touch = Some(self.seat.add_touch());
        } else if !is_there && self.fingers.touch.take().is_some() {
            self.lift_all(InputTime::now());
            self.seat.remove_touch();
        }
    }

    pub(crate) fn show_pointer(&mut self) {
        if std::mem::take(&mut self.fingers.hide_pointer) {
            self.redraw_pointer();
        }
    }

    fn hide_pointer(&mut self) {
        if !std::mem::replace(&mut self.fingers.hide_pointer, true) {
            self.redraw_pointer();
        }
    }

    fn touched(&self, touch: &TouchHandle<Self>, at: Point<f64, Logical>) -> Option<Under> {
        let under = self.surface_under(at).filter(|_| self.picker.is_none())?;
        let client = under.0.client()?;
        let knows_touch = touch.client_touch(&client).next().is_some();
        knows_touch.then_some(under)
    }

    pub(crate) fn finger_lands(
        &mut self,
        slot: TouchSlot,
        at: Point<f64, Logical>,
        time: InputTime,
    ) {
        let Some(touch) = self.fingers.touch() else {
            return;
        };
        self.fingers.places.insert(slot, at);
        let Some(under) = self.touched(&touch, at) else {
            if self.fingers.acting.is_none() && !touch.is_grabbed() {
                self.fingers.acting = Some(slot);
                self.point(at, time);
                self.hide_pointer();
                self.press(LEFT_BUTTON, ButtonState::Pressed, time);
            }
            return;
        };
        self.hide_pointer();
        if self.fingers.acting.is_some() {
            return;
        }
        self.close_menus_beside(at);
        if !touch.is_grabbed() {
            self.choose_at(at);
        }
        let event = DownEvent {
            slot,
            location: at,
            serial: SERIAL_COUNTER.next_serial(),
            time,
        };
        touch.down(self, Some(under), &event);
        self.fingers.is_frame_due = true;
    }

    pub(crate) fn finger_moves(
        &mut self,
        slot: TouchSlot,
        at: Point<f64, Logical>,
        time: InputTime,
    ) {
        let Some(touch) = self.fingers.touch() else {
            return;
        };
        if let Some(place) = self.fingers.places.get_mut(&slot) {
            *place = at;
        }
        if self.fingers.acting == Some(slot) {
            self.point(at, time);
            self.hide_pointer();
            return;
        }
        if self.carried.is_some() {
            self.redraw = true;
        }
        let under = self.surface_under(at);
        let event = MotionEvent {
            slot,
            location: at,
            time,
        };
        touch.motion(self, under, &event);
        self.fingers.is_frame_due = true;
    }

    pub(crate) fn finger_leaves(&mut self, slot: TouchSlot, time: InputTime) {
        let Some(touch) = self.fingers.touch() else {
            return;
        };
        if self.fingers.acting.take_if(|own| *own == slot).is_some() {
            self.press(LEFT_BUTTON, ButtonState::Released, time);
        } else {
            let serial = SERIAL_COUNTER.next_serial();
            touch.up(self, &UpEvent { slot, serial, time });
            self.fingers.is_frame_due = true;
        }
        self.fingers.places.remove(&slot);
    }

    pub(crate) fn fingers_are_told(&mut self) {
        if std::mem::take(&mut self.fingers.is_frame_due)
            && let Some(touch) = self.fingers.touch()
        {
            touch.frame(self);
        }
    }

    fn cancel_touch(&mut self, time: InputTime) {
        let Some(touch) = self.fingers.touch().filter(TouchHandle::is_grabbed) else {
            return;
        };
        for (slot, location) in self.fingers.places.clone() {
            let event = MotionEvent {
                slot,
                location,
                time,
            };
            touch.motion(self, None, &event);
        }
        touch.cancel(self);
        self.fingers.is_frame_due = false;
    }

    pub(crate) fn lift_all(&mut self, time: InputTime) {
        if self.fingers.acting.take().is_some() {
            self.press(LEFT_BUTTON, ButtonState::Released, time);
        }
        self.cancel_touch(time);
        self.fingers.places.clear();
    }

    pub(crate) fn drag_by_finger(&mut self, slot: TouchSlot, time: InputTime) {
        let Some(at) = self.fingers.place(slot) else {
            return;
        };
        self.cancel_touch(time);
        self.fingers.acting = Some(slot);
        self.carry_pointer(at, time);
    }
}
