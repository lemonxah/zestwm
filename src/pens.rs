use crate::binds::LEFT_BUTTON;
use crate::devices::Reach;
use crate::state::State;
use crate::windows::Under;
use smithay::backend::input::{
    ButtonState, InputBackend, InputTime, ProximityState, TabletToolButtonEvent,
    TabletToolDescriptor, TabletToolEvent, TabletToolProximityEvent, TabletToolTipEvent,
    TabletToolTipState,
};
use smithay::input::pointer::{CursorImageStatus, MotionEvent};
use smithay::input::tablet::tool::{
    AxisFrame, ButtonEvent, DownEvent, MotionEvent as ToolMotion, ProximityInEvent,
    ProximityOutEvent, TabletToolHandle, UpEvent,
};
use smithay::input::tablet::{TabletDescriptor, TabletSeatHandler, TabletSeatTrait};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, SERIAL_COUNTER};
use std::collections::HashSet;

const RIGHT_BUTTON: u32 = 0x111;
const MIDDLE_BUTTON: u32 = 0x112;
const LOWER_BUTTON: u32 = 0x14b;
const UPPER_BUTTON: u32 = 0x14c;

type Tool = TabletToolHandle<State>;

#[derive(Default)]
pub struct Pens {
    held: HashSet<u32>,
    pub(crate) draws: bool,
}

pub(crate) fn axes_of<I: InputBackend>(event: &impl TabletToolEvent<I>) -> AxisFrame {
    AxisFrame {
        pressure: event.pressure_has_changed().then(|| event.pressure()),
        distance: event.distance_has_changed().then(|| event.distance()),
        tilt: event.tilt_has_changed().then(|| event.tilt()),
        rotation: event.rotation_has_changed().then(|| event.rotation()),
        slider: event.slider_has_changed().then(|| event.slider_position()),
        wheel: event
            .wheel_has_changed()
            .then(|| (event.wheel_delta(), event.wheel_delta_discrete())),
    }
}

fn button_for(button: u32) -> u32 {
    match button {
        LOWER_BUTTON => RIGHT_BUTTON,
        UPPER_BUTTON => MIDDLE_BUTTON,
        other => other,
    }
}

impl TabletSeatHandler for State {
    type ToolFocus = WlSurface;

    fn tablet_tool_image(&mut self, _: &TabletToolDescriptor, image: CursorImageStatus) {
        if self.pens.draws {
            self.set_cursor(image);
        }
    }
}

impl State {
    fn tool(&mut self, about: &TabletToolDescriptor) -> Tool {
        let seat = self.seat.tablet_seat();
        seat.get_tool(about).unwrap_or_else(|| {
            let display = self.display.clone();
            seat.add_wp_tool(self, &display, about)
        })
    }

    fn drawn_on(&self, tool: &Tool, at: Point<f64, Logical>) -> Option<Under> {
        let is_busy = !self.pens.held.is_empty() || self.drag.is_some() || self.picker.is_some();
        let under = self.surface_under(at).filter(|_| !is_busy)?;
        let client = under.0.client()?;
        let knows_pens = tool.client_tools(&client).next().is_some();
        knows_pens.then_some(under)
    }

    pub(crate) fn carry_pointer(&mut self, to: Point<f64, Logical>, time: InputTime) {
        let pointer = self.pointer.clone();
        self.redraw_pointer();
        self.pointer_at = to;
        self.device_at = Some(to);
        let event = MotionEvent {
            location: to,
            serial: SERIAL_COUNTER.next_serial(),
            time,
        };
        pointer.motion(self, None, &event);
        pointer.frame(self);
        self.redraw_pointer();
    }

    fn follow_pen(
        &mut self,
        tool: &Tool,
        focus: Option<&Under>,
        at: Point<f64, Logical>,
        time: InputTime,
    ) {
        let draws = tool.is_grabbed() || focus.is_some();
        self.show_pointer();
        if std::mem::replace(&mut self.pens.draws, draws) != draws {
            self.set_cursor(CursorImageStatus::default_named());
        }
        if !draws {
            self.point(at, time);
            return;
        }
        if self.config.windows.focus_follows_mouse && !tool.is_grabbed() {
            self.hover(at);
        }
        self.carry_pointer(at, time);
    }

    pub(crate) fn pen_comes(
        &mut self,
        tablet: &TabletDescriptor,
        tool: &TabletToolDescriptor,
        at: Point<f64, Logical>,
        axes: AxisFrame,
        time: InputTime,
    ) {
        let seat = self.seat.tablet_seat();
        let tablet = seat
            .get_tablet(tablet)
            .unwrap_or_else(|| seat.add_wp_tablet(&self.display, tablet));
        let tool = self.tool(tool);
        let focus = self.drawn_on(&tool, at);
        self.follow_pen(&tool, focus.as_ref(), at, time);
        let event = ProximityInEvent {
            location: at,
            axis: Some(axes),
            serial: SERIAL_COUNTER.next_serial(),
            time,
        };
        tool.proximity_in(self, focus, tablet, &event);
        tool.frame(self, time);
    }

    pub(crate) fn pen_moves(
        &mut self,
        tool: &TabletToolDescriptor,
        at: Point<f64, Logical>,
        axes: AxisFrame,
        time: InputTime,
    ) {
        let tool = self.tool(tool);
        if tool.current_location().is_none() {
            return;
        }
        let focus = self.drawn_on(&tool, at);
        self.follow_pen(&tool, focus.as_ref(), at, time);
        let event = ToolMotion {
            location: at,
            serial: SERIAL_COUNTER.next_serial(),
            time,
        };
        tool.motion(self, focus, &event);
        tool.axis(self, axes);
        tool.frame(self, time);
    }

    pub(crate) fn pen_goes(&mut self, tool: &TabletToolDescriptor, time: InputTime) {
        let tool = self.tool(tool);
        for button in std::mem::take(&mut self.pens.held) {
            self.press(button, ButtonState::Released, time);
        }
        if tool.current_location().is_some() {
            let event = ProximityOutEvent {
                serial: SERIAL_COUNTER.next_serial(),
                time,
            };
            tool.proximity_out(self, &event);
            tool.frame(self, time);
        }
        if std::mem::take(&mut self.pens.draws) {
            self.set_cursor(CursorImageStatus::default_named());
        }
        self.is_pointer_stale = true;
    }

    fn pen_acts(&mut self, button: u32, state: ButtonState, time: InputTime) {
        if state == ButtonState::Pressed {
            self.pens.held.insert(button);
        } else if !self.pens.held.remove(&button) {
            return;
        }
        self.press(button, state, time);
    }

    pub(crate) fn pen_touches(
        &mut self,
        tool: &TabletToolDescriptor,
        state: ButtonState,
        time: InputTime,
    ) {
        let tool = self.tool(tool);
        let Some(at) = tool.current_location() else {
            return;
        };
        if self.pens.held.contains(&LEFT_BUTTON) || !self.pens.draws {
            self.pen_acts(LEFT_BUTTON, state, time);
            return;
        }
        let serial = SERIAL_COUNTER.next_serial();
        if state == ButtonState::Pressed {
            self.close_menus_beside(at);
            if self.handles_press(LEFT_BUTTON, state, at) {
                return;
            }
            tool.down(self, &DownEvent { serial, time });
        } else {
            if self.handles_press(LEFT_BUTTON, state, at) {
                return;
            }
            tool.up(self, &UpEvent { serial, time });
        }
        tool.frame(self, time);
    }

    pub(crate) fn pen_presses(
        &mut self,
        tool: &TabletToolDescriptor,
        button: u32,
        state: ButtonState,
        time: InputTime,
    ) {
        let tool = self.tool(tool);
        let own = button_for(button);
        if self.pens.held.contains(&own) || !self.pens.draws {
            self.pen_acts(own, state, time);
            return;
        }
        let event = ButtonEvent {
            serial: SERIAL_COUNTER.next_serial(),
            button,
            state,
            time,
        };
        tool.button(self, &event);
        tool.frame(self, time);
    }

    pub(crate) fn pen_is_near<I: InputBackend>(&mut self, event: &I::TabletToolProximityEvent) {
        use smithay::backend::input::Event;
        let (tool, time) = (event.tool(), event.time());
        match event.state() {
            ProximityState::In => {
                let device = event.device();
                let tablet = TabletDescriptor::from(&device);
                let at = self.place_of(event, &tablet.name, Reach::Main);
                self.pen_comes(&tablet, &tool, at, axes_of(event), time);
            }
            ProximityState::Out => self.pen_goes(&tool, time),
        }
    }

    pub(crate) fn pen_is_moved<I: InputBackend>(&mut self, event: &I::TabletToolAxisEvent) {
        use smithay::backend::input::{Device, Event};
        let at = self.place_of(event, &event.device().name(), Reach::Main);
        self.pen_moves(&event.tool(), at, axes_of(event), event.time());
    }

    pub(crate) fn pen_is_down<I: InputBackend>(&mut self, event: &I::TabletToolTipEvent) {
        use smithay::backend::input::Event;
        let state = match event.tip_state() {
            TabletToolTipState::Down => ButtonState::Pressed,
            TabletToolTipState::Up => ButtonState::Released,
        };
        self.pen_touches(&event.tool(), state, event.time());
    }

    pub(crate) fn pen_is_pressed<I: InputBackend>(&mut self, event: &I::TabletToolButtonEvent) {
        use smithay::backend::input::Event;
        self.pen_presses(
            &event.tool(),
            event.button(),
            event.button_state(),
            event.time(),
        );
    }
}
