use crate::state::State;
use smithay::backend::input::InputEvent;
use smithay::backend::libinput::{LibinputInputBackend, PointerScrollAxis};
use smithay::reexports::input::event::gesture::{
    GestureHoldEvent, GesturePinchEvent, GestureSwipeEvent,
};
use smithay::reexports::input::event::{
    DeviceEvent, EventTrait, GestureEvent, KeyboardEvent, PointerEvent, SwitchEvent,
    TabletPadEvent, TabletToolEvent, TouchEvent,
};
use smithay::reexports::input::{DeviceCapability, Event, Libinput};

type Known = InputEvent<LibinputInputBackend>;

fn device(event: &DeviceEvent) -> Option<Known> {
    let device = event.device();
    Some(match event {
        DeviceEvent::Added(_) => InputEvent::DeviceAdded { device },
        DeviceEvent::Removed(_) => InputEvent::DeviceRemoved { device },
        _ => return None,
    })
}

fn pointer(event: PointerEvent) -> Option<Known> {
    let axis = match event {
        PointerEvent::Motion(event) => return Some(InputEvent::PointerMotion { event }),
        PointerEvent::MotionAbsolute(event) => {
            return Some(InputEvent::PointerMotionAbsolute { event });
        }
        PointerEvent::Button(event) => return Some(InputEvent::PointerButton { event }),
        PointerEvent::ScrollWheel(event) => PointerScrollAxis::Wheel(event),
        PointerEvent::ScrollFinger(event) => PointerScrollAxis::Finger(event),
        PointerEvent::ScrollContinuous(event) => PointerScrollAxis::Continuous(event),
        _ => return None,
    };
    Some(InputEvent::PointerAxis { event: axis })
}

fn touch(event: TouchEvent) -> Option<Known> {
    Some(match event {
        TouchEvent::Down(event) => InputEvent::TouchDown { event },
        TouchEvent::Motion(event) => InputEvent::TouchMotion { event },
        TouchEvent::Up(event) => InputEvent::TouchUp { event },
        TouchEvent::Cancel(event) => InputEvent::TouchCancel { event },
        TouchEvent::Frame(event) => InputEvent::TouchFrame { event },
        _ => return None,
    })
}

fn gesture(event: GestureEvent) -> Option<Known> {
    Some(match event {
        GestureEvent::Swipe(GestureSwipeEvent::Begin(event)) => {
            InputEvent::GestureSwipeBegin { event }
        }
        GestureEvent::Swipe(GestureSwipeEvent::Update(event)) => {
            InputEvent::GestureSwipeUpdate { event }
        }
        GestureEvent::Swipe(GestureSwipeEvent::End(event)) => InputEvent::GestureSwipeEnd { event },
        GestureEvent::Pinch(GesturePinchEvent::Begin(event)) => {
            InputEvent::GesturePinchBegin { event }
        }
        GestureEvent::Pinch(GesturePinchEvent::Update(event)) => {
            InputEvent::GesturePinchUpdate { event }
        }
        GestureEvent::Pinch(GesturePinchEvent::End(event)) => InputEvent::GesturePinchEnd { event },
        GestureEvent::Hold(GestureHoldEvent::Begin(event)) => {
            InputEvent::GestureHoldBegin { event }
        }
        GestureEvent::Hold(GestureHoldEvent::End(event)) => InputEvent::GestureHoldEnd { event },
        _ => return None,
    })
}

fn pen(event: TabletToolEvent) -> Option<Known> {
    Some(match event {
        TabletToolEvent::Axis(event) => InputEvent::TabletToolAxis { event },
        TabletToolEvent::Proximity(event) => InputEvent::TabletToolProximity { event },
        TabletToolEvent::Tip(event) => InputEvent::TabletToolTip { event },
        TabletToolEvent::Button(event) => InputEvent::TabletToolButton { event },
        _ => return None,
    })
}

fn pad(event: TabletPadEvent) -> Option<Known> {
    Some(match event {
        TabletPadEvent::Button(event) => InputEvent::TabletPadButton { event },
        TabletPadEvent::Ring(event) => InputEvent::TabletPadRing { event },
        TabletPadEvent::Strip(event) => InputEvent::TabletPadStrip { event },
        _ => return None,
    })
}

fn known(event: Event) -> Option<Known> {
    match event {
        Event::Device(event) => device(&event),
        Event::Keyboard(KeyboardEvent::Key(event)) => Some(InputEvent::Keyboard { event }),
        Event::Pointer(event) => pointer(event),
        Event::Touch(event) => touch(event),
        Event::Gesture(event) => gesture(event),
        Event::Tablet(event) => pen(event),
        Event::TabletPad(event) => pad(event),
        Event::Switch(SwitchEvent::Toggle(event)) => Some(InputEvent::SwitchToggle { event }),
        _ => None,
    }
}

impl State {
    pub(crate) fn hear(&mut self, library: &mut Libinput) {
        if let Err(error) = library.dispatch() {
            eprintln!("zestwm: the input devices cannot be read: {error}");
        }
        loop {
            #[cfg(feature = "dials")]
            if let Some(dial) = dials::next(library) {
                self.dial_turns(&dial);
                continue;
            }
            let Some(event) = library.next() else {
                return;
            };
            match known(event) {
                Some(InputEvent::DeviceAdded { mut device }) => {
                    self.tune(&mut device);
                    if device.has_capability(DeviceCapability::Keyboard) {
                        device.led_update(self.keyboard.led_state().into());
                    }
                    self.device_comes(device);
                }
                Some(InputEvent::DeviceRemoved { device }) => self.device_goes(&device),
                Some(event) => self.handle_input(event),
                None => {}
            }
        }
    }
}

#[cfg(feature = "dials")]
mod dials {
    use crate::state::State;
    use smithay::backend::input::{Device, InputTime};
    use smithay::reexports::input::event::EventTrait;
    use smithay::reexports::input::event::tablet_pad::{TabletPadDialEvent, TabletPadEventTrait};
    use smithay::reexports::input::{AsRaw, FromRaw, Libinput, ffi};

    #[allow(unsafe_code)]
    pub(super) fn next(library: &Libinput) -> Option<TabletPadDialEvent> {
        let raw = library.as_raw_mut();
        unsafe {
            let kind = ffi::libinput_next_event_type(raw);
            if kind != ffi::libinput_event_type_LIBINPUT_EVENT_TABLET_PAD_DIAL {
                return None;
            }
            let event = ffi::libinput_event_get_tablet_pad_event(ffi::libinput_get_event(raw));
            TabletPadDialEvent::try_from_raw(event, library)
        }
    }

    impl State {
        pub(super) fn dial_turns(&mut self, event: &TabletPadDialEvent) {
            self.pad_turns(
                &event.device().id(),
                event.number(),
                event.dial_v120(),
                event.mode(),
                InputTime::from_micros(event.time_usec()),
            );
        }
    }
}
