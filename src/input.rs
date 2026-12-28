use crate::binds::{Action, Keys, Shortcut, is_main_held};
use crate::monitors::{around, keep_inside};
use crate::picker::Wish;
use crate::state::{State, root};
use crate::windows::Edges;
use smithay::backend::input::{
    AbsolutePositionEvent, Axis, AxisSource, ButtonState, Event, InputBackend, InputEvent,
    InputTime, KeyState, KeyboardKeyEvent, PointerAxisEvent, PointerButtonEvent,
    PointerMotionEvent,
};
use smithay::backend::session::Session;
use smithay::desktop::{LayerSurface, Window};
use smithay::input::keyboard::{FilterResult, Keycode, Keysym, keysyms};
use smithay::input::pointer::{AxisFrame, ButtonEvent, MotionEvent, RelativeMotionEvent};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_server::Resource;
use smithay::utils::{Logical, Point, SERIAL_COUNTER};
use smithay::wayland::pointer_constraints::{PointerConstraint, with_pointer_constraint};
use smithay::wayland::seat::WaylandFocus;
use std::ffi::OsString;
use std::ops::RangeInclusive;
use std::time::Duration;

enum Wanted {
    Shortcut(Shortcut),
    Repeated(Shortcut),
    OnLens(Keysym, bool),
    Console(u32),
}

const TERMINAL: &str = "zestterm";
const LEFT_BUTTON: u32 = 0x110;
const RIGHT_BUTTON: u32 = 0x111;
const WHEEL_STEP: f64 = 15.0;
const V120: f64 = 120.0;
const CONSOLES: u32 = 12;
const MEDIA_KEYS: RangeInclusive<u32> = 0x1008_ff01..=0x1008_ffff;

impl State {
    pub fn handle_input<I: InputBackend>(&mut self, event: InputEvent<I>) {
        self.is_used();
        match event {
            InputEvent::Keyboard { event } => {
                self.key(event.key_code(), event.state(), event.time());
            }
            InputEvent::PointerMotionAbsolute { event } => {
                let areas = self.areas();
                let whole = around(&areas);
                let at = event.position_transformed(whole.size) + whole.loc.to_f64();
                self.point(keep_inside(&areas, at), event.time());
            }
            InputEvent::PointerMotion { event } => {
                self.push(event.delta(), event.delta_unaccel(), event.time());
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
        self.stop_repeating();
        let wanted = keyboard.input(self, code, state, serial, time, |state_, held, key| {
            if state == KeyState::Released {
                return if state_.swallowed.remove(&code) {
                    FilterResult::Intercept(None)
                } else {
                    FilterResult::Forward
                };
            }
            let console = key
                .modified_sym()
                .raw()
                .checked_sub(keysyms::KEY_XF86Switch_VT_1);
            if let Some(number) = console.filter(|number| *number < CONSOLES)
                && state_.graphics.is_some()
            {
                state_.swallowed.insert(code);
                return FilterResult::Intercept(Some(Wanted::Console(number + 1)));
            }
            let key = key.raw_latin_sym_or_raw_current_sym();
            let keys = key.map(|key| Keys::pressed(held, key, state_.nested.is_some()));
            let is_media = key.is_some_and(|key| MEDIA_KEYS.contains(&key.raw()));
            let is_allowed = keys
                .as_ref()
                .is_some_and(|keys| state_.unlocked.contains(keys));
            if state_.is_locked() && !is_media && !is_allowed {
                return FilterResult::Forward;
            }
            if state_.picker.is_some() {
                state_.swallowed.insert(code);
                return FilterResult::Intercept(key.map(|key| Wanted::OnLens(key, held.shift)));
            }
            let shortcut = keys.as_ref().and_then(|keys| state_.shortcuts.get(keys));
            let (Some(keys), Some(shortcut)) = (&keys, shortcut.cloned()) else {
                return FilterResult::Forward;
            };
            state_.swallowed.insert(code);
            FilterResult::Intercept(Some(if state_.repeated.contains(keys) {
                Wanted::Repeated(shortcut)
            } else {
                Wanted::Shortcut(shortcut)
            }))
        });
        match wanted.flatten() {
            Some(Wanted::Shortcut(shortcut)) => self.follow(&shortcut),
            Some(Wanted::Repeated(shortcut)) => {
                self.follow(&shortcut);
                self.repeat(shortcut);
            }
            Some(Wanted::OnLens(key, is_far)) => self.key_on_lens(key, is_far),
            Some(Wanted::Console(number)) => self.show_console(number),
            None => {}
        }
    }

    fn follow(&mut self, shortcut: &Shortcut) {
        match shortcut {
            Shortcut::Action(action) => self.perform(*action),
            Shortcut::Command(command) => {
                self.spawn(&["sh", "-c", command]);
            }
        }
    }

    fn repeat(&mut self, shortcut: Shortcut) {
        let keyboard = &self.config.keyboard;
        let wait = Duration::from_millis(keyboard.repeat_delay.unsigned_abs().into());
        let step = Duration::from_secs(1) / keyboard.repeat_rate.unsigned_abs().max(1);
        let source = Timer::from_duration(wait);
        let repeating = self.handle.insert_source(source, move |_, (), state| {
            state.follow(&shortcut);
            TimeoutAction::ToDuration(step)
        });
        self.repeating = repeating.ok();
    }

    fn stop_repeating(&mut self) {
        if let Some(token) = self.repeating.take() {
            self.handle.remove(token);
        }
    }

    fn show_console(&mut self, number: u32) {
        if let Some(graphics) = &mut self.graphics
            && let Err(error) = graphics.session.change_vt(number.cast_signed())
        {
            eprintln!("zestwm: tty{number} is not shown: {error}");
        }
    }

    pub(crate) fn is_used(&mut self) {
        let seat = self.seat.clone();
        self.protocols.idle.notify_activity(&seat);
        self.turn_screens(true);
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
            Action::TurnSplit => self.turn_split(),
            Action::NextWindow => self.focus_next(),
            Action::LastWindow => self.focus_last(),
            Action::Focus(direction) => self.focus_towards(direction),
            Action::Move(direction) => self.move_towards(direction),
            Action::Workspace(number) => self.go_to_space(number),
            Action::MoveToWorkspace(number) => {
                if let Some(window) = self.focused().cloned() {
                    self.move_to_space(&window, number);
                }
            }
            Action::PickColour => {
                let wish = Wish {
                    format: self.config.picker.format,
                    copies: true,
                };
                if let Err(error) = self.pick(wish, None) {
                    eprintln!("zestwm: {error}");
                }
            }
        }
    }

    pub fn release_keys(&mut self) {
        for code in self.keyboard.pressed_keys() {
            self.key(code, KeyState::Released, InputTime::now());
        }
    }

    pub fn point(&mut self, at: Point<f64, Logical>, time: InputTime) {
        let before = self.device_at.replace(at);
        let delta = before.map_or_else(Point::default, |before| at - before);
        if let Some(picker) = &mut self.picker {
            if before.is_none() {
                picker.at = at;
            }
            self.move_lens(delta);
            return;
        }
        let event = RelativeMotionEvent {
            delta,
            delta_unaccel: delta,
            time,
        };
        self.move_pointer(at, &event);
    }

    pub fn push(
        &mut self,
        delta: Point<f64, Logical>,
        delta_unaccel: Point<f64, Logical>,
        time: InputTime,
    ) {
        self.device_at = None;
        if self.picker.is_some() {
            self.move_lens(delta);
            return;
        }
        let from = self.pointer.current_location();
        let to = keep_inside(&self.areas(), from + delta);
        let event = RelativeMotionEvent {
            delta,
            delta_unaccel,
            time,
        };
        self.move_pointer(to, &event);
    }

    pub(crate) fn move_pointer(&mut self, to: Point<f64, Logical>, moved: &RelativeMotionEvent) {
        let pointer = self.pointer.clone();
        let event = MotionEvent {
            location: to,
            serial: SERIAL_COUNTER.next_serial(),
            time: moved.time,
        };
        self.redraw_pointer();
        if self.drag.is_some() {
            self.pointer_at = to;
            pointer.motion(self, None, &event);
            pointer.frame(self);
            self.drag_to(to);
            self.show_grip(
                self.drag
                    .as_ref()
                    .map(|drag| drag.edges.unwrap_or_default()),
            );
            self.redraw_pointer();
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
            self.hover(to);
        }
        self.pointer_at = to;
        pointer.motion(self, next, &event);
        pointer.frame(self);
        self.update_lock();
        if !pointer.is_grabbed() {
            self.show_grip(self.border_under(to).map(|(_, edges)| edges));
        }
        self.redraw_pointer();
    }

    fn hover(&mut self, at: Point<f64, Logical>) {
        let hovered = self.window_under(at).cloned();
        let has_changed = hovered != self.hovered;
        if hovered.is_some() && has_changed {
            self.hovered.clone_from(&hovered);
            if self.focused() != hovered.as_ref() {
                self.focus(hovered);
            }
            return;
        }
        let Some(focused) = self.focused().and_then(|window| self.pane(window)) else {
            return;
        };
        let monitor = self.monitor_at(at);
        let has_left = self.monitor_of(focused.space).name != monitor.name;
        if hovered.is_none() && has_left && self.last_used_in(monitor.space).is_none() {
            self.hovered = None;
            self.focus(None);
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
            && let Some(drag) = self.drag.take_if(|drag| drag.button == button)
        {
            self.drop_window(&drag);
            self.show_grip(None);
            self.is_pointer_stale = true;
        }
        if state == ButtonState::Released && self.swallowed_buttons.remove(&button) {
            return;
        }
        if state == ButtonState::Pressed && self.picker.is_some() {
            self.swallowed_buttons.insert(button);
            self.press_on_lens(button);
            return;
        }
        if state == ButtonState::Pressed && !pointer.is_grabbed() {
            let at = pointer.current_location();
            if button == LEFT_BUTTON
                && let Some((window, edges)) = self.border_under(at)
                && self.start_drag(&window, button, Some(edges))
            {
                self.swallowed_buttons.insert(button);
                return;
            }
            let window = self.window_under(at).cloned();
            if window.is_some() && (window.as_ref() != self.focused() || self.panel.is_some()) {
                self.focus(window.clone());
            }
            let panel = self
                .surface_under(at)
                .and_then(|(surface, _)| self.panel_of(&root(&surface)))
                .map(|(panel, _)| panel)
                .filter(LayerSurface::can_receive_keyboard_focus);
            if panel.is_some() {
                self.panel = panel;
                self.give_keys();
            }
            let edges = match button {
                LEFT_BUTTON => Some(None),
                RIGHT_BUTTON => window
                    .as_ref()
                    .map(|window| Some(self.nearest_edges(window, at))),
                _ => None,
            };
            if is_main_held(&self.keyboard.modifier_state(), self.nested.is_some())
                && !self.is_locked()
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
        if self.picker.is_some() {
            let steps = event
                .amount_v120(Axis::Vertical)
                .map(|steps| steps / V120)
                .or_else(|| Some(event.amount(Axis::Vertical)? / WHEEL_STEP));
            self.zoom_lens(-steps.unwrap_or(0.0));
            return;
        }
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
