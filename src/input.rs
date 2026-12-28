use crate::binds::{Action, Keys, Shortcut, is_main_held};
use crate::state::State;
use crate::windows::Edges;
use smithay::backend::input::{
    AbsolutePositionEvent, Axis, AxisSource, ButtonState, Event, InputBackend, InputEvent,
    InputTime, KeyState, KeyboardKeyEvent, PointerAxisEvent, PointerButtonEvent,
};
use smithay::desktop::Window;
use smithay::input::keyboard::{FilterResult, Keycode};
use smithay::input::pointer::{
    AxisFrame, ButtonEvent, CursorImageStatus, MotionEvent, RelativeMotionEvent,
};
use smithay::reexports::wayland_server::Resource;
use smithay::utils::{Logical, Point, SERIAL_COUNTER};
use smithay::wayland::pointer_constraints::{PointerConstraint, with_pointer_constraint};
use smithay::wayland::seat::WaylandFocus;
use std::ffi::OsString;

const TERMINAL: &str = "zestterm";
const LEFT_BUTTON: u32 = 0x110;
const RIGHT_BUTTON: u32 = 0x111;
const WHEEL_STEP: f64 = 15.0;
const V120: f64 = 120.0;

impl State {
    pub fn handle_input<I: InputBackend>(&mut self, event: InputEvent<I>) {
        match event {
            InputEvent::Keyboard { event } => {
                self.key(event.key_code(), event.state(), event.time());
            }
            InputEvent::PointerMotionAbsolute { event } => {
                let at = event.position_transformed(self.screen().size);
                self.point(at, event.time());
            }
            InputEvent::PointerButton { event } => {
                self.press(event.button_code(), event.state(), event.time());
            }
            InputEvent::PointerAxis { event } => self.scroll::<I>(&event),
            _ => {}
        }
    }

    pub fn key(&mut self, code: Keycode, state: KeyState, time: InputTime) {
        let keyboard = self.keyboard.clone();
        let serial = SERIAL_COUNTER.next_serial();
        let wanted = keyboard.input(self, code, state, serial, time, |state_, held, key| {
            if state == KeyState::Released {
                return if state_.swallowed.remove(&code) {
                    FilterResult::Intercept(None)
                } else {
                    FilterResult::Forward
                };
            }
            let shortcut = key
                .raw_latin_sym_or_raw_current_sym()
                .map(|key| Keys::pressed(held, key, state_.nested.is_some()))
                .and_then(|keys| state_.shortcuts.get(&keys).cloned());
            if shortcut.is_none() {
                return FilterResult::Forward;
            }
            state_.swallowed.insert(code);
            FilterResult::Intercept(shortcut)
        });
        match wanted.flatten() {
            Some(Shortcut::Action(action)) => self.perform(action),
            Some(Shortcut::Command(command)) => self.spawn(&["sh", "-c", &command]),
            None => {}
        }
    }

    pub(crate) fn perform(&mut self, action: Action) {
        match action {
            Action::Terminal => {
                let terminal = Some(OsString::from(&self.config.terminal))
                    .filter(|terminal| !terminal.is_empty())
                    .or_else(|| std::env::var_os("TERMINAL"))
                    .filter(|terminal| !terminal.is_empty())
                    .unwrap_or_else(|| OsString::from(TERMINAL));
                self.spawn(&[terminal]);
            }
            Action::Close => self.close_focused(),
            Action::Exit => self.signal.stop(),
            Action::Fullscreen => self.toggle_fullscreen(),
            Action::Float => self.toggle_floating(),
            Action::Focus(direction) => self.focus_towards(direction),
        }
    }

    pub fn release_keys(&mut self) {
        for code in self.keyboard.pressed_keys() {
            self.key(code, KeyState::Released, InputTime::now());
        }
    }

    pub fn point(&mut self, at: Point<f64, Logical>, time: InputTime) {
        let delta = self
            .device_at
            .replace(at)
            .map_or_else(Point::default, |before| at - before);
        let event = RelativeMotionEvent {
            delta,
            delta_unaccel: delta,
            time,
        };
        self.move_pointer(at, &event);
    }

    fn move_pointer(&mut self, to: Point<f64, Logical>, moved: &RelativeMotionEvent) {
        let pointer = self.pointer.clone();
        let event = MotionEvent {
            location: to,
            serial: SERIAL_COUNTER.next_serial(),
            time: moved.time,
        };
        if self.drag.is_some() {
            pointer.motion(self, None, &event);
            pointer.frame(self);
            self.drag_to(to);
            return;
        }
        let before = self.surface_under(pointer.current_location());
        pointer.relative_motion(self, before.clone(), moved);
        let next = self.surface_under(to);
        if let Some((surface, origin)) = &before {
            let is_same = next.as_ref().is_some_and(|(next, _)| next == surface);
            let holds = with_pointer_constraint(surface, &pointer, |constraint| {
                constraint
                    .filter(|constraint| constraint.is_active())
                    .is_some_and(|constraint| match &*constraint {
                        PointerConstraint::Locked(_) => true,
                        PointerConstraint::Confined(confined) => {
                            let at = (to - *origin).to_i32_round();
                            !is_same || confined.region().is_some_and(|area| !area.contains(at))
                        }
                    })
            });
            if holds {
                pointer.frame(self);
                return;
            }
        }
        if self.config.windows.focus_follows_mouse && !pointer.is_grabbed() {
            let hovered = self.window_under(to).cloned();
            if hovered.is_some() && hovered != self.hovered {
                self.hovered.clone_from(&hovered);
                if self.focused() != hovered.as_ref() {
                    self.focus(hovered);
                }
            }
        }
        pointer.motion(self, next, &event);
        pointer.frame(self);
        self.update_lock();
        if matches!(self.cursor, CursorImageStatus::Surface(_)) {
            self.redraw = true;
        }
    }

    pub fn refresh_pointer(&mut self) {
        let pointer = self.pointer.clone();
        if pointer.is_grabbed() || self.drag.is_some() {
            return;
        }
        let location = pointer.current_location();
        let under = self.surface_under(location);
        if under.as_ref().map(|(surface, _)| surface) == pointer.current_focus().as_ref() {
            return;
        }
        let event = MotionEvent {
            location,
            serial: SERIAL_COUNTER.next_serial(),
            time: InputTime::now(),
        };
        pointer.motion(self, under, &event);
        pointer.frame(self);
        self.update_lock();
    }

    pub fn update_lock(&mut self) {
        let pointer = self.pointer.clone();
        let Some(surface) = pointer.current_focus() else {
            return;
        };
        let at = pointer.current_location();
        let origin = self
            .surface_under(at)
            .filter(|(under, _)| *under == surface)
            .map(|(_, origin)| origin);
        let has_keys = self
            .keyboard
            .current_focus()
            .is_some_and(|focus| focus.same_client_as(&surface.id()));
        with_pointer_constraint(&surface, &pointer, |constraint| {
            let Some(constraint) = constraint else {
                return;
            };
            if !has_keys {
                constraint.deactivate();
            } else if let Some(origin) = origin
                && constraint
                    .region()
                    .is_none_or(|area| area.contains((at - origin).to_i32_round()))
            {
                constraint.activate();
            }
        });
    }

    pub fn drag_by_program(&mut self, window: &Window, button: u32, edges: Option<Edges>) {
        if self.start_drag(window, button, edges) {
            let pointer = self.pointer.clone();
            pointer.unset_grab(self, SERIAL_COUNTER.next_serial(), InputTime::now());
        }
    }

    pub fn press(&mut self, button: u32, state: ButtonState, time: InputTime) {
        let pointer = self.pointer.clone();
        if state == ButtonState::Released
            && self.drag.take_if(|drag| drag.button == button).is_some()
        {
            self.is_pointer_stale = true;
        }
        if state == ButtonState::Released && self.swallowed_buttons.remove(&button) {
            return;
        }
        if state == ButtonState::Pressed && !pointer.is_grabbed() {
            let at = pointer.current_location();
            let window = self.window_under(at).cloned();
            if window.is_some() && window.as_ref() != self.focused() {
                self.focus(window.clone());
            }
            let edges = match button {
                LEFT_BUTTON => Some(None),
                RIGHT_BUTTON => window
                    .as_ref()
                    .map(|window| Some(self.nearest_edges(window, at))),
                _ => None,
            };
            if is_main_held(&self.keyboard.modifier_state(), self.nested.is_some())
                && let (Some(window), Some(edges)) = (window, edges)
                && self.start_drag(&window, button, edges)
            {
                self.swallowed_buttons.insert(button);
                return;
            }
        }
        let event = ButtonEvent {
            button,
            state,
            serial: SERIAL_COUNTER.next_serial(),
            time,
        };
        pointer.button(self, &event);
        pointer.frame(self);
    }

    fn scroll<I: InputBackend>(&mut self, event: &I::PointerAxisEvent) {
        let source = event.source();
        let mut frame = AxisFrame::new(event.time()).source(source);
        for axis in [Axis::Horizontal, Axis::Vertical] {
            let steps = event.amount_v120(axis);
            let amount = event
                .amount(axis)
                .unwrap_or_else(|| steps.unwrap_or(0.0) * WHEEL_STEP / V120);
            if amount != 0.0 {
                frame = frame.value(axis, amount);
                if let Some(steps) = steps {
                    #[allow(clippy::cast_possible_truncation)]
                    let steps = steps as i32;
                    frame = frame.v120(axis, steps);
                }
            } else if source == AxisSource::Finger && event.amount(axis) == Some(0.0) {
                frame = frame.stop(axis);
            }
        }
        let pointer = self.pointer.clone();
        pointer.axis(self, frame);
        pointer.frame(self);
    }
}
