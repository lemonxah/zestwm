use crate::state::State;
use smithay::backend::input::{InputTime, KeyState};
use smithay::desktop::{LayerSurface, PopupKind, Window, WindowSurface};
use smithay::input::Seat;
use smithay::input::keyboard::{KeyboardTarget, KeysymHandle, ModifiersState};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{IsAlive, Serial};
use smithay::wayland::seat::WaylandFocus;
use smithay::xwayland::X11Surface;
use std::borrow::Cow;

#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum Focus {
    Window(Window),
    Popup(PopupKind),
    Unmanaged(X11Surface),
    Panel(LayerSurface),
    Lock(WlSurface),
}

impl Focus {
    fn target(&self) -> &dyn KeyboardTarget<State> {
        match self {
            Self::Window(window) => match window.underlying_surface() {
                WindowSurface::Wayland(toplevel) => toplevel.wl_surface(),
                WindowSurface::X11(surface) => surface,
            },
            Self::Popup(popup) => popup.wl_surface(),
            Self::Unmanaged(surface) => surface,
            Self::Panel(panel) => panel.wl_surface(),
            Self::Lock(surface) => surface,
        }
    }
}

impl IsAlive for Focus {
    fn alive(&self) -> bool {
        match self {
            Self::Window(window) => window.alive(),
            Self::Popup(popup) => popup.alive(),
            Self::Unmanaged(surface) => surface.alive(),
            Self::Panel(panel) => panel.alive(),
            Self::Lock(surface) => surface.alive(),
        }
    }
}

impl From<PopupKind> for Focus {
    fn from(popup: PopupKind) -> Self {
        Self::Popup(popup)
    }
}

impl WaylandFocus for Focus {
    fn wl_surface(&self) -> Option<Cow<'_, WlSurface>> {
        match self {
            Self::Window(window) => window.wl_surface(),
            Self::Popup(popup) => Some(Cow::Borrowed(popup.wl_surface())),
            Self::Unmanaged(surface) => surface.wl_surface().map(Cow::Owned),
            Self::Panel(panel) => Some(Cow::Borrowed(panel.wl_surface())),
            Self::Lock(surface) => Some(Cow::Borrowed(surface)),
        }
    }
}

impl From<Focus> for WlSurface {
    #[allow(clippy::expect_used)]
    fn from(focus: Focus) -> Self {
        focus
            .wl_surface()
            .expect("only programs with a surface open menus")
            .into_owned()
    }
}

impl KeyboardTarget<State> for Focus {
    fn enter(
        &self,
        seat: &Seat<State>,
        state: &mut State,
        keys: Vec<KeysymHandle<'_>>,
        serial: Serial,
    ) {
        self.target().enter(seat, state, keys, serial);
    }

    fn leave(&self, seat: &Seat<State>, state: &mut State, serial: Serial) {
        self.target().leave(seat, state, serial);
    }

    fn key(
        &self,
        seat: &Seat<State>,
        state: &mut State,
        key: KeysymHandle<'_>,
        pressed: KeyState,
        serial: Serial,
        time: InputTime,
    ) {
        self.target().key(seat, state, key, pressed, serial, time);
    }

    fn key_repeat(
        &self,
        seat: &Seat<State>,
        state: &mut State,
        key: KeysymHandle<'_>,
        serial: Serial,
        time: InputTime,
    ) {
        self.target().key_repeat(seat, state, key, serial, time);
    }

    fn modifiers(
        &self,
        seat: &Seat<State>,
        state: &mut State,
        modifiers: ModifiersState,
        serial: Serial,
    ) {
        self.target().modifiers(seat, state, modifiers, serial);
    }
}
