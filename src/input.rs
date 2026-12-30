use crate::binds::{Action, Keys, LEFT_BUTTON, MEDIA_KEYS, Shortcut, is_main_held};
use crate::devices::Reach;
use crate::layouts::Way;
use crate::monitors::keep_inside;
use crate::pads::Slide;
use crate::picker::Wish;
use crate::state::{State, root};
use crate::windows::Edges;
use smithay::backend::input::{
    Axis, AxisSource, ButtonState, Device, Event, GestureBeginEvent, GestureEndEvent,
    GesturePinchUpdateEvent, GestureSwipeUpdateEvent, InputBackend, InputEvent, InputTime,
    KeyState, KeyboardKeyEvent, PointerAxisEvent, PointerButtonEvent, PointerMotionEvent,
    TabletPadButtonEvent, TabletPadEvent, TabletPadRingEvent, TabletPadRingSource,
    TabletPadStripEvent, TabletPadStripSource, TouchEvent,
};
use smithay::backend::session::Session;
use smithay::desktop::{LayerSurface, Window};
use smithay::input::keyboard::{
    FilterResult, KeyboardSource, Keycode, Keysym, KeysymHandle, ModifiersState, keysyms,
};
use smithay::input::pointer::{AxisFrame, ButtonEvent, MotionEvent, RelativeMotionEvent};
use smithay::input::tablet::TabletSeatTrait;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_server::Resource;
use smithay::utils::{Logical, Point, SERIAL_COUNTER, Serial};
use smithay::wayland::pointer_constraints::{PointerConstraint, with_pointer_constraint};
use smithay::wayland::seat::WaylandFocus;
use std::time::Duration;

enum Wanted {
    Shortcut(Shortcut),
    Repeated(Shortcut),
    OnLens(Keysym, bool),
    Recorded(Keys),
    Console(u32),
    Registered(String),
    Over(String),
}

const RIGHT_BUTTON: u32 = 0x111;
const MIDDLE_BUTTON: u32 = 0x112;
const WHEEL_STEP: f64 = 15.0;
const V120: f64 = 120.0;
const CONSOLES: u32 = 12;

impl State {
    pub fn handle_input<I: InputBackend>(&mut self, event: InputEvent<I>) {
        self.is_used();
        match event {
            InputEvent::Keyboard { event } => {
                self.key(event.key_code(), event.state(), event.time());
            }
            InputEvent::PointerMotionAbsolute { event } => {
                let at = self.place_of(&event, &event.device().name(), Reach::Whole);
                self.point(keep_inside(&self.areas(), at), event.time());
            }
            InputEvent::PointerMotion { event } => {
                self.push(event.delta(), event.delta_unaccel(), event.time());
            }
            InputEvent::PointerButton { event } => {
                self.press(event.button_code(), event.state(), event.time());
            }
            InputEvent::PointerAxis { event } => self.scroll::<I>(&event),
            InputEvent::TabletToolProximity { event } => self.pen_is_near::<I>(&event),
            InputEvent::TabletToolAxis { event } => self.pen_is_moved::<I>(&event),
            InputEvent::TabletToolTip { event } => self.pen_is_down::<I>(&event),
            InputEvent::TabletToolButton { event } => self.pen_is_pressed::<I>(&event),
            InputEvent::TabletPadButton { event } => {
                let (button, state) = (event.button(), event.button_state());
                self.pad_presses(
                    &event.device().id(),
                    button,
                    state,
                    event.mode(),
                    event.time(),
                );
            }
            InputEvent::TabletPadRing { event } => {
                let is_finger = event.source() == TabletPadRingSource::Finger;
                self.pad_slides(
                    &event.device().id(),
                    Slide::Ring(event.number()),
                    event.position(),
                    is_finger,
                    event.mode(),
                    event.time(),
                );
            }
            InputEvent::TabletPadStrip { event } => {
                let is_finger = event.source() == TabletPadStripSource::Finger;
                self.pad_slides(
                    &event.device().id(),
                    Slide::Strip(event.number()),
                    event.position(),
                    is_finger,
                    event.mode(),
                    event.time(),
                );
            }
            InputEvent::TouchDown { event } => {
                let at = self.place_of(&event, &event.device().name(), Reach::Main);
                self.finger_lands(event.slot(), at, event.time());
            }
            InputEvent::TouchMotion { event } => {
                let at = self.place_of(&event, &event.device().name(), Reach::Main);
                self.finger_moves(event.slot(), at, event.time());
            }
            InputEvent::TouchUp { event } => self.finger_leaves(event.slot(), event.time()),
            InputEvent::TouchFrame { .. } => self.fingers_are_told(),
            InputEvent::TouchCancel { event } => self.lift_all(event.time()),
            event => self.handle_gesture(event),
        }
    }

    fn handle_gesture<I: InputBackend>(&mut self, event: InputEvent<I>) {
        match event {
            InputEvent::GestureSwipeBegin { event } => {
                self.swipe_begins(event.fingers(), event.time());
            }
            InputEvent::GestureSwipeUpdate { event } => {
                self.swipe_moves(event.delta(), event.time());
            }
            InputEvent::GestureSwipeEnd { event } => {
                self.swipe_ends(event.cancelled(), event.time());
            }
            InputEvent::GesturePinchBegin { event } => {
                self.pinch_begins(event.fingers(), event.time());
            }
            InputEvent::GesturePinchUpdate { event } => {
                self.pinch_moves(event.delta(), event.scale(), event.rotation(), event.time());
            }
            InputEvent::GesturePinchEnd { event } => {
                self.pinch_ends(event.cancelled(), event.time());
            }
            InputEvent::GestureHoldBegin { event } => {
                self.hold_begins(event.fingers(), event.time());
            }
            InputEvent::GestureHoldEnd { event } => {
                self.hold_ends(event.cancelled(), event.time());
            }
            _ => {}
        }
    }

    pub fn key(&mut self, code: Keycode, state: KeyState, time: InputTime) {
        self.type_with_own_keys();
        self.key_from(KeyboardSource::MAIN, code, state, time);
    }

    pub(crate) fn key_from(
        &mut self,
        source: KeyboardSource,
        code: Keycode,
        state: KeyState,
        time: InputTime,
    ) {
        let keyboard = self.keyboard.clone();
        let serial = SERIAL_COUNTER.next_serial();
        self.stop_repeating();
        let is_taken = self.are_shortcuts_taken();
        let filter = |state_: &mut Self, held: &ModifiersState, key: KeysymHandle<'_>| {
            if state == KeyState::Released {
                return if state_.swallowed.remove(&code) {
                    FilterResult::Intercept(state_.held_shortcuts.remove(&code).map(Wanted::Over))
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
            if state_.recorder.is_some() {
                state_.swallowed.insert(code);
                return FilterResult::Intercept(keys.map(Wanted::Recorded));
            }
            if state_.picker.is_some() {
                state_.swallowed.insert(code);
                return FilterResult::Intercept(key.map(|key| Wanted::OnLens(key, held.shift)));
            }
            let shortcut = keys.as_ref().and_then(|keys| state_.shortcuts.get(keys));
            let is_way_out = shortcut == Some(&Shortcut::Action(Action::Shortcuts));
            if is_taken && !is_way_out && !is_media {
                return FilterResult::Forward;
            }
            let (Some(keys), Some(shortcut)) = (&keys, shortcut.cloned()) else {
                return FilterResult::Forward;
            };
            if let Shortcut::App(name) = shortcut {
                if !state_.registered.has(&name) {
                    return FilterResult::Forward;
                }
                state_.swallowed.insert(code);
                state_.held_shortcuts.insert(code, name.clone());
                return FilterResult::Intercept(Some(Wanted::Registered(name)));
            }
            state_.swallowed.insert(code);
            FilterResult::Intercept(Some(if state_.repeated.contains(keys) {
                Wanted::Repeated(shortcut)
            } else {
                Wanted::Shortcut(shortcut)
            }))
        };
        let wanted = keyboard.input_from_source(source, self, code, state, serial, time, filter);
        match wanted.flatten() {
            Some(Wanted::Shortcut(shortcut)) => self.follow(&shortcut),
            Some(Wanted::Repeated(shortcut)) => {
                self.follow(&shortcut);
                self.repeat(shortcut);
            }
            Some(Wanted::OnLens(key, is_far)) => self.key_on_lens(key, is_far),
            Some(Wanted::Recorded(keys)) => self.record(keys),
            Some(Wanted::Console(number)) => self.show_console(number),
            Some(Wanted::Registered(name)) => self.press_registered(&name, time),
            Some(Wanted::Over(name)) => self.release_registered(&name, time),
            None => {}
        }
    }

    fn record(&mut self, keys: Keys) {
        let is_cancelled = keys.is_cancel();
        if !is_cancelled && (keys.is_modifier() || keys.are_for_writing()) {
            return;
        }
        if let Some(recorder) = self.recorder.take() {
            let _ = recorder.send((!is_cancelled).then(|| keys.to_string()));
        }
    }

    fn follow(&mut self, shortcut: &Shortcut) {
        match shortcut {
            Shortcut::Action(action) => self.perform(*action),
            Shortcut::Command(command) => {
                self.spawn(&["sh", "-c", command]);
            }
            Shortcut::App(name) => self.press_registered(name, InputTime::now()),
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
                self.spawn(&[self.terminal()]);
            }
            Action::Close => self.close_focused(),
            Action::Exit => self.signal.stop(),
            Action::Fullscreen => self.toggle_fullscreen(),
            Action::Float => self.toggle_floating(),
            Action::TurnSplit => self.turn_split(),
            Action::NextWindow => self.focus_next(),
            Action::LastWindow => {
                if !self.turn_tabs(1) {
                    self.focus_last();
                }
            }
            Action::TurnTabbed => self.turn_way(Way::Tabbed),
            Action::TurnStacked => self.turn_way(Way::Stacked),
            Action::MakeTiled => self.set_way(self.active_monitor().space, Way::Tiled),
            Action::NextLayout => self.next_layout(1),
            Action::PreviousLayout => self.next_layout(-1),
            Action::Maximise => {
                if let Some(window) = self.focused().cloned() {
                    self.maximise(&window, None);
                }
            }
            Action::Join(direction) => self.join_towards(direction),
            Action::Focus(direction) => self.focus_towards(direction),
            Action::Move(direction) => self.move_towards(direction),
            Action::Workspace(number) => self.go_to_space(number),
            Action::MoveToWorkspace(number) => {
                if let Some(window) = self.focused().cloned() {
                    self.move_to_space(&window, number);
                }
            }
            Action::Shortcuts => self.turn_inhibitor(),
            Action::PutAside => {
                if let Some(window) = self.focused().cloned() {
                    self.put_aside(&window);
                }
            }
            Action::TurnAside => self.turn_aside(),
            Action::TurnTab => self.turn_tab(),
            Action::NextTab => self.next_tab(),
            Action::PreviousTab => {
                self.turn_tabs(-1);
            }
            Action::ZoomIn => self.zoom_by(1.0),
            Action::ZoomOut => self.zoom_by(-1.0),
            Action::ZoomOff => self.leave_zoom(),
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
        self.show_pointer();
        self.redraw_pointer();
        if self.carried.is_some() {
            self.redraw = true;
        }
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
            self.look_at_bars(Some(to));
        }
        self.redraw_pointer();
    }

    pub(crate) fn hover(&mut self, at: Point<f64, Logical>) {
        let hovered = self.window_under(at).cloned();
        let has_changed = hovered != self.hovered;
        if hovered.is_some() && has_changed {
            self.hovered.clone_from(&hovered);
            if self.focused() != hovered.as_ref() {
                self.focus_below_the_pointer(hovered);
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
        if pointer.is_grabbed() || self.drag.is_some() || self.pens.draws {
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

    pub(crate) fn is_pressed_with(&self, serial: Serial) -> bool {
        let mut pens = self.seat.tablet_seat().get_tools().into_values();
        let touch = self.fingers.touch();
        self.pointer.has_grab(serial)
            || touch.is_some_and(|touch| touch.has_grab(serial))
            || pens.any(|pen| pen.has_grab(serial))
    }

    pub fn drag_by_program(&mut self, window: &Window, button: u32, edges: Option<Edges>) {
        let (serial, now) = (SERIAL_COUNTER.next_serial(), InputTime::now());
        let touch = self.fingers.touch();
        if let Some(start) = touch.and_then(|touch| touch.grab_start_data()) {
            self.drag_by_finger(start.slot, now);
        }
        if self.start_drag(window, button, edges) {
            let pointer = self.pointer.clone();
            pointer.unset_grab(self, serial, now);
            for pen in self.seat.tablet_seat().get_tools().into_values() {
                if pen.is_grabbed() {
                    pen.unset_grab(self, serial, now);
                }
            }
        }
    }

    pub(crate) fn close_menus_beside(&mut self, at: Point<f64, Logical>) {
        if !self.keyboard.is_grabbed() {
            return;
        }
        let under = self.surface_under(at).map(|(surface, _)| surface.id());
        let owner = self.keyboard.current_focus();
        let is_own = owner
            .zip(under)
            .is_some_and(|(owner, under)| owner.same_client_as(&under));
        if !is_own {
            self.close_menus(None);
        }
    }

    pub(crate) fn choose_at(&mut self, at: Point<f64, Logical>) -> Option<Window> {
        let window = self.window_under(at).cloned();
        if window.is_some() && (window.as_ref() != self.focused() || self.panel.is_some()) {
            self.focus(window.clone());
        } else if let Some(window) = &window {
            self.bring_forward(window);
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
        window
    }

    pub(crate) fn handles_press(
        &mut self,
        button: u32,
        state: ButtonState,
        at: Point<f64, Logical>,
    ) -> bool {
        if state == ButtonState::Released {
            if let Some(drag) = self.drag.take_if(|drag| drag.button == button) {
                self.drop_window(&drag);
                self.show_grip(None);
                self.is_pointer_stale = true;
            }
            self.release_on_bar(button, at);
            return self.swallowed_buttons.remove(&button);
        }
        if self.picker.is_some() {
            self.swallowed_buttons.insert(button);
            self.press_on_lens(button);
            return true;
        }
        if self.pointer.is_grabbed() {
            return false;
        }
        if button == LEFT_BUTTON
            && let Some((_, window)) = self.mark_under(at)
        {
            self.show(&window);
            self.swallowed_buttons.insert(button);
            return true;
        }
        if button == LEFT_BUTTON
            && let Some((window, edges)) = self.border_under(at)
            && self.start_drag(&window, button, Some(edges))
        {
            self.swallowed_buttons.insert(button);
            return true;
        }
        let has_main = is_main_held(&self.keyboard.modifier_state(), self.nested.is_some());
        if !has_main && self.press_on_bar(button, [LEFT_BUTTON, MIDDLE_BUTTON, RIGHT_BUTTON], at) {
            self.swallowed_buttons.insert(button);
            return true;
        }
        let window = self.choose_at(at);
        let edges = match button {
            LEFT_BUTTON => Some(None),
            RIGHT_BUTTON => window
                .as_ref()
                .map(|window| Some(self.nearest_edges(window, at))),
            _ => None,
        };
        if has_main
            && !self.is_locked()
            && let (Some(window), Some(edges)) = (window, edges)
            && self.start_drag(&window, button, edges)
        {
            self.swallowed_buttons.insert(button);
            return true;
        }
        false
    }

    pub fn press(&mut self, button: u32, state: ButtonState, time: InputTime) {
        let pointer = self.pointer.clone();
        if self.handles_press(button, state, pointer.current_location()) {
            return;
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

    pub(crate) fn takes_wheel(&mut self, steps: f64) -> bool {
        if self.picker.is_some() {
            self.zoom_lens(-steps);
            return true;
        }
        self.zooms_with_wheel(steps) || self.scroll_on_bar(self.pointer.current_location(), steps)
    }

    fn scroll<I: InputBackend>(&mut self, event: &I::PointerAxisEvent) {
        let steps = event
            .amount_v120(Axis::Vertical)
            .map(|steps| steps / V120)
            .or_else(|| Some(event.amount(Axis::Vertical)? / WHEEL_STEP));
        if self.takes_wheel(steps.unwrap_or(0.0)) {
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
