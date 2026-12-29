use crate::state::State;
use crate::windows::surface_of;
use smithay::backend::input::{AbsolutePositionEvent, Event, InputEvent, KeyboardKeyEvent};
use smithay::desktop::{PopupKind, PopupManager};
use smithay::input::keyboard::{KeymapFile, KeymapFileId};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Rectangle};
use smithay::wayland::input_method::{InputMethodHandler, PopupSurface};
use smithay::wayland::keyboard_shortcuts_inhibit::{
    KeyboardShortcutsInhibitHandler, KeyboardShortcutsInhibitState, KeyboardShortcutsInhibitor,
    KeyboardShortcutsInhibitorSeat,
};
use smithay::wayland::text_input::TextInputActivation;
use smithay::wayland::virtual_keyboard::{
    VirtualKeyboardBackend, VirtualKeyboardDevice, VirtualKeyboardHandler,
    VirtualKeyboardSpecialEvent,
};
use smithay::wayland::virtual_pointer::{VirtualPointerBackend, VirtualPointerHandler};

impl TextInputActivation for State {}

impl InputMethodHandler for State {
    fn new_popup(&mut self, popup: PopupSurface) {
        let _ = self.popups.track_popup(PopupKind::from(popup));
        self.redraw = true;
    }

    fn popup_repositioned(&mut self, _: PopupSurface) {
        self.redraw = true;
    }

    fn dismiss_popup(&mut self, popup: PopupSurface) {
        if let Some(parent) = popup.get_parent().map(|parent| parent.surface.clone()) {
            let _ = PopupManager::dismiss_popup(&parent, &PopupKind::from(popup));
        }
        self.redraw = true;
    }

    fn parent_geometry(&self, parent: &WlSurface) -> Rectangle<i32, Logical> {
        if let Some(pane) = self.pane_of(parent) {
            return pane.window.geometry();
        }
        let panel = self.panel_of(parent).map(|(panel, _)| panel.bbox());
        panel.unwrap_or_default()
    }
}

impl KeyboardShortcutsInhibitHandler for State {
    fn keyboard_shortcuts_inhibit_state(&mut self) -> &mut KeyboardShortcutsInhibitState {
        &mut self.protocols.inhibit
    }

    fn new_inhibitor(&mut self, inhibitor: KeyboardShortcutsInhibitor) {
        if self.config.keyboard.programs_take_shortcuts {
            inhibitor.activate();
        }
    }
}

impl VirtualKeyboardHandler for State {
    fn process_virtual_keyboard_event(&mut self, event: InputEvent<VirtualKeyboardBackend>) {
        match event {
            InputEvent::Special(VirtualKeyboardSpecialEvent::KeymapChanged { device }) => {
                if self.typed_with.as_ref() == Some(&device) {
                    self.typed_with = None;
                }
            }
            InputEvent::Keyboard { event } => {
                let device = event.device();
                self.is_used();
                self.type_with(&device);
                let source = device.source();
                self.key_from(source, event.key_code(), event.state(), event.time());
            }
            InputEvent::Special(VirtualKeyboardSpecialEvent::Modifiers {
                device,
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
            }) => {
                self.type_with(&device);
                self.keyboard.clone().with_xkb_state(self, |mut keys| {
                    keys.set_modifier_mask(mods_depressed, mods_latched, mods_locked, group);
                });
            }
            InputEvent::DeviceRemoved { device } => {
                let keyboard = self.keyboard.clone();
                keyboard.release_source(self, device.source());
                if self.typed_with.as_ref() == Some(&device) {
                    self.type_with_own_keys();
                }
            }
            _ => {}
        }
    }
}

impl VirtualPointerHandler for State {
    fn process_virtual_pointer_event(&mut self, event: InputEvent<VirtualPointerBackend>) {
        if let InputEvent::PointerMotionAbsolute { event } = &event
            && let Some(output) = event.device().output()
            && let Some(area) = self.monitor_with(&output).map(|monitor| monitor.area)
        {
            self.is_used();
            let at = event.position_transformed(area.size) + area.loc.to_f64();
            self.point(at, event.time());
            return;
        }
        self.handle_input(event);
    }
}

impl State {
    fn type_with(&mut self, device: &VirtualKeyboardDevice) {
        if self.typed_with.as_ref() == Some(device) {
            return;
        }
        let Some(keymap) = device.keymap() else {
            self.type_with_own_keys();
            return;
        };
        if self.own_keymap() == Some(keymap.id()) {
            self.type_with_own_keys();
            return;
        }
        let keyboard = self.keyboard.clone();
        match keyboard.set_keymap_from_keymap_file(self, keymap) {
            Ok(()) => self.typed_with = Some(device.clone()),
            Err(error) => eprintln!("zestwm: the layout of a virtual keyboard: {error}"),
        }
    }

    fn own_keymap(&mut self) -> Option<KeymapFileId> {
        if self.keymap.is_some() {
            return self.keymap;
        }
        self.type_with_own_keys();
        let keyboard = self.keyboard.clone();
        self.keymap = keyboard.with_xkb_state(self, |keys| {
            let xkb = keys.xkb().lock().ok()?;
            #[allow(unsafe_code)]
            let keymap = unsafe { xkb.keymap() };
            Some(KeymapFile::new(keymap).id())
        });
        self.keymap
    }

    pub(crate) fn type_with_own_keys(&mut self) {
        if self.typed_with.take().is_none() {
            return;
        }
        let (keyboard, config) = (self.keyboard.clone(), self.config.keyboard.clone());
        if let Err(error) = keyboard.set_xkb_config(self, config.keymap()) {
            eprintln!("zestwm: the keyboard layout: {error}");
        }
    }

    fn inhibitor(&self) -> Option<KeyboardShortcutsInhibitor> {
        let window = self.focused().and_then(surface_of)?;
        let seat = &self.seat;
        seat.keyboard_shortcuts_inhibitor_for_surface(&window)
    }

    pub(crate) fn are_shortcuts_taken(&self) -> bool {
        !self.is_locked()
            && self.picker.is_none()
            && self.inhibitor().is_some_and(|own| own.is_active())
    }

    pub(crate) fn turn_inhibitor(&self) {
        match self.inhibitor() {
            Some(inhibitor) if inhibitor.is_active() => inhibitor.inactivate(),
            Some(inhibitor) => inhibitor.activate(),
            None => {}
        }
    }
}
