use crate::client::Desk;
use smithay::backend::input::{
    AbsolutePositionEvent, Device, DeviceCapability, Event, InputBackend, InputEvent, InputTime,
    PointerMotionAbsoluteEvent, UnusedEvent,
};
use smithay::output::Mode;
use smithay::utils::Rectangle;
use std::path::PathBuf;
use zestwm::monitors::Shown;

struct Tablet;

#[derive(PartialEq, Eq, Hash)]
struct Pen;

struct Touched {
    across: f64,
    down: f64,
}

impl InputBackend for Tablet {
    type Device = Pen;
    type PointerMotionAbsoluteEvent = Touched;
    type KeyboardKeyEvent = UnusedEvent;
    type PointerAxisEvent = UnusedEvent;
    type PointerButtonEvent = UnusedEvent;
    type PointerMotionEvent = UnusedEvent;
    type GestureSwipeBeginEvent = UnusedEvent;
    type GestureSwipeUpdateEvent = UnusedEvent;
    type GestureSwipeEndEvent = UnusedEvent;
    type GesturePinchBeginEvent = UnusedEvent;
    type GesturePinchUpdateEvent = UnusedEvent;
    type GesturePinchEndEvent = UnusedEvent;
    type GestureHoldBeginEvent = UnusedEvent;
    type GestureHoldEndEvent = UnusedEvent;
    type TouchDownEvent = UnusedEvent;
    type TouchUpEvent = UnusedEvent;
    type TouchMotionEvent = UnusedEvent;
    type TouchCancelEvent = UnusedEvent;
    type TouchFrameEvent = UnusedEvent;
    type TabletToolAxisEvent = UnusedEvent;
    type TabletToolProximityEvent = UnusedEvent;
    type TabletToolTipEvent = UnusedEvent;
    type TabletToolButtonEvent = UnusedEvent;
    type TabletPadButtonEvent = UnusedEvent;
    type TabletPadRingEvent = UnusedEvent;
    type TabletPadStripEvent = UnusedEvent;
    type SwitchToggleEvent = UnusedEvent;
    type SpecialEvent = ();
}

impl Device for Pen {
    fn id(&self) -> String {
        "pen".into()
    }

    fn name(&self) -> String {
        "pen".into()
    }

    fn has_capability(&self, capability: DeviceCapability) -> bool {
        capability == DeviceCapability::Pointer
    }

    fn usb_id(&self) -> Option<(u32, u32)> {
        None
    }

    fn syspath(&self) -> Option<PathBuf> {
        None
    }
}

impl Event<Tablet> for Touched {
    fn time(&self) -> InputTime {
        InputTime::now()
    }

    fn device(&self) -> Pen {
        Pen
    }
}

impl AbsolutePositionEvent<Tablet> for Touched {
    fn x(&self) -> f64 {
        self.across
    }

    fn y(&self) -> f64 {
        self.down
    }

    fn x_transformed(&self, width: i32) -> f64 {
        self.across * f64::from(width)
    }

    fn y_transformed(&self, height: i32) -> f64 {
        self.down * f64::from(height)
    }
}

impl PointerMotionAbsoluteEvent<Tablet> for Touched {}

fn shown(name: &str, x: i32, width: i32, height: i32) -> Shown {
    let mode = Mode {
        size: (width, height).into(),
        refresh: 60_000,
    };
    let area = Rectangle::new((x, 0).into(), (width, height).into());
    Shown {
        is_main: name == "middle",
        ..Shown::plain(name, mode, 1.0, area)
    }
}

#[test]
fn a_device_with_absolute_places_reaches_every_monitor() {
    let mut desk = Desk::new();
    desk.state.set_monitors(vec![
        shown("left", 0, 1920, 1080),
        shown("middle", 1920, 2560, 1440),
        shown("right", 4480, 1920, 1080),
    ]);
    let mut touch = |x: f64, y: f64| {
        let event = Touched {
            across: x / 6400.0,
            down: y / 1440.0,
        };
        let event = InputEvent::<Tablet>::PointerMotionAbsolute { event };
        desk.state.handle_input(event);
        let at = desk.at();
        (at.x.round(), at.y.round())
    };
    assert_eq!(touch(100.0, 200.0), (100.0, 200.0));
    assert_eq!(touch(3000.0, 1400.0), (3000.0, 1400.0));
    assert_eq!(touch(6000.0, 700.0), (6000.0, 700.0));
    let (x, y) = touch(500.0, 1400.0);
    assert!(
        (x, y) == (500.0, 1080.0) || (x, y) == (1920.0, 1400.0),
        "{x} {y}"
    );
}
