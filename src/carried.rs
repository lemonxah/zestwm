use crate::state::State;
use smithay::backend::input::TouchSlot;
use smithay::input::Seat;
use smithay::input::dnd::{DnDGrab, DndGrabHandler, DndTarget, GrabType, Source};
use smithay::input::pointer::Focus;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{IsAlive, Logical, Point, Serial};
use smithay::wayland::compositor::{SurfaceAttributes, with_states};
use smithay::wayland::selection::data_device::WaylandDndGrabHandler;

pub(crate) struct Carried {
    pub surface: WlSurface,
    offset: Point<i32, Logical>,
    finger: Option<TouchSlot>,
}

impl State {
    fn carry(&mut self, picture: Option<WlSurface>, finger: Option<TouchSlot>) {
        self.carried = picture.map(|surface| Carried {
            surface,
            offset: Point::default(),
            finger,
        });
        self.redraw = true;
    }

    fn put_down(&mut self) {
        self.carried = None;
        self.redraw = true;
    }

    pub(crate) fn commit_carried(&mut self, surface: &WlSurface) {
        let Some(carried) = &mut self.carried else {
            return;
        };
        if carried.surface != *surface {
            return;
        }
        let moved = with_states(surface, |states| {
            let mut attributes = states.cached_state.get::<SurfaceAttributes>();
            attributes.current().buffer_delta.take()
        });
        carried.offset += moved.unwrap_or_default();
        self.redraw = true;
    }

    pub(crate) fn picture_carried(&self) -> Option<(&WlSurface, Point<f64, Logical>)> {
        let carried = self.carried.as_ref().filter(|own| own.surface.alive())?;
        let at = match carried.finger {
            Some(slot) => self.fingers.place(slot)?,
            None => self.pointer_at,
        };
        Some((&carried.surface, at + carried.offset.to_f64()))
    }
}

impl DndGrabHandler for State {
    fn dropped(
        &mut self,
        _: Option<DndTarget<'_, Self>>,
        _: bool,
        _: Seat<Self>,
        _: Point<f64, Logical>,
    ) {
        self.put_down();
    }

    fn cancelled(&mut self, _: Seat<Self>, _: Point<f64, Logical>) {
        self.put_down();
    }
}

impl WaylandDndGrabHandler for State {
    fn dnd_requested<S: Source>(
        &mut self,
        source: S,
        picture: Option<WlSurface>,
        seat: Seat<Self>,
        serial: Serial,
        kind: GrabType,
    ) {
        let pointer = self.pointer.clone();
        let touch = self.fingers.touch();
        let by_finger = touch.and_then(|touch| Some((touch.grab_start_data()?, touch)));
        match (kind, pointer.grab_start_data(), by_finger) {
            (GrabType::Pointer, Some(start), _) => {
                let grab = DnDGrab::new_pointer(&self.display, start, source, seat);
                pointer.set_grab(self, grab, serial, Focus::Keep);
                self.carry(picture, None);
            }
            (GrabType::Touch, _, Some((start, touch))) => {
                let slot = start.slot;
                let grab = DnDGrab::new_touch(&self.display, start, source, seat);
                touch.set_grab(self, grab, serial);
                self.carry(picture, Some(slot));
            }
            _ => source.cancel(),
        }
    }
}
