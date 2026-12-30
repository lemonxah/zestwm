use crate::focus::Focus;
use crate::picker::paste;
use crate::state::State;
use crate::tree::Area;
use crate::windows::{Edges, Waiting};
use smithay::desktop::Window;
use smithay::reexports::wayland_server::Client;
use smithay::utils::{Logical, Rectangle, SERIAL_COUNTER};
use smithay::wayland::selection::SelectionTarget;
use smithay::wayland::selection::data_device::{
    clear_data_device_selection, current_data_device_selection_userdata,
    request_data_device_client_selection, set_data_device_selection,
};
use smithay::wayland::selection::primary_selection::{
    clear_primary_selection, current_primary_selection_userdata, request_primary_client_selection,
    set_primary_selection,
};
use smithay::wayland::xwayland_shell::{XWaylandShellHandler, XWaylandShellState};
use smithay::xwayland::xwm::{Reorder, ResizeEdge, WmWindowProperty, WmWindowType, XwmId};
use smithay::xwayland::{X11Surface, X11Wm, XWayland, XWaylandEvent, XwmHandler};
use std::ffi::OsString;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::process::Stdio;

const LEFT_BUTTON: u32 = 0x110;

fn takes_keys(surface: &X11Surface) -> bool {
    matches!(
        surface.window_type(),
        None | Some(
            WmWindowType::Normal
                | WmWindowType::Dialog
                | WmWindowType::Dock
                | WmWindowType::Toolbar
        )
    )
}

impl State {
    pub fn start_x11(&mut self, command: Vec<OsString>) {
        let start = |number: Option<u32>| {
            XWayland::spawn(
                &self.display,
                number,
                std::iter::empty::<(String, String)>(),
                std::iter::empty::<String>(),
                true,
                Stdio::null(),
                Stdio::null(),
                |_| (),
            )
        };
        let before = self.returning.as_ref();
        let started = before
            .and_then(|before| start(Some(before.arrangement.x11?)).ok())
            .map_or_else(|| start(None), Ok);
        let (server, client) = match started {
            Ok(started) => started,
            Err(error) => {
                eprintln!("zestwm: X11 programs will not start, Xwayland: {error}");
                self.begin(&command);
                return;
            }
        };
        self.x11_client = Some(client.clone());
        self.scale_x11(self.largest_scale());
        let mut command = Some(command);
        let waiting = self.handle.insert_source(server, move |event, (), state| {
            match event {
                XWaylandEvent::Ready {
                    x11_socket,
                    display_number,
                } => state.manage_x11(x11_socket, display_number, client.clone()),
                XWaylandEvent::Error => {
                    eprintln!("zestwm: X11 programs will not start, Xwayland stopped");
                }
            }
            if let Some(command) = command.take() {
                state.begin(&command);
            }
        });
        if let Err(error) = waiting {
            eprintln!("zestwm: X11 programs will not start: {error}");
        }
    }

    fn manage_x11(&mut self, socket: UnixStream, number: u32, client: Client) {
        let started = X11Wm::start_wm(self.handle.clone(), &self.display, socket, client);
        let xwm = match started {
            Ok(xwm) => xwm,
            Err(error) => {
                eprintln!("zestwm: X11 programs will not start: {error}");
                return;
            }
        };
        self.xwm = Some(xwm);
        self.x11_display = Some(number);
        self.tell_x11_scale(1.0);
        self.tell_x11_main();
    }

    fn x11_window(&self, surface: &X11Surface) -> Option<Window> {
        self.waiting
            .iter()
            .map(|waiting| &waiting.window)
            .chain(self.panes.iter().map(|pane| &pane.window))
            .find(|window| window.x11_surface() == Some(surface))
            .cloned()
    }

    fn drop_unmanaged(&mut self, surface: &X11Surface) {
        let count = self.unmanaged.len();
        self.unmanaged.retain(|known| known != surface);
        if self.unmanaged.len() == count {
            return;
        }
        self.redraw = true;
        self.is_pointer_stale = true;
        if self.keyboard.current_focus() == Some(Focus::Unmanaged(surface.clone())) {
            self.focus(self.focused().cloned());
        }
    }
}

impl XWaylandShellHandler for State {
    fn xwayland_shell_state(&mut self) -> &mut XWaylandShellState {
        &mut self.protocols.x11
    }
}

impl XwmHandler for State {
    #[allow(clippy::expect_used)]
    fn xwm_state(&mut self, _: XwmId) -> &mut X11Wm {
        self.xwm.as_mut().expect("X11 events need a running server")
    }

    fn new_window(&mut self, _: XwmId, _: X11Surface) {}

    fn property_notify(&mut self, _: XwmId, surface: X11Surface, property: WmWindowProperty) {
        if matches!(property, WmWindowProperty::Title | WmWindowProperty::Class)
            && let Some(surface) = surface.wl_surface()
        {
            self.tell_names_of(&surface);
        }
    }

    fn new_override_redirect_window(&mut self, _: XwmId, _: X11Surface) {}

    fn map_window_request(&mut self, _: XwmId, surface: X11Surface) {
        if surface.set_mapped(true).is_err() || self.x11_window(&surface).is_some() {
            return;
        }
        let wants_fullscreen = surface.is_fullscreen();
        let window = Window::new_x11_window(surface);
        self.waiting.push(Waiting {
            window: window.clone(),
            wants_fullscreen,
            wanted_on: None,
        });
        self.introduce(&window);
    }

    fn mapped_override_redirect_window(&mut self, _: XwmId, surface: X11Surface) {
        self.unmanaged.retain(|known| *known != surface);
        self.unmanaged.push(surface.clone());
        self.redraw = true;
        self.is_pointer_stale = true;
        if takes_keys(&surface) && !self.is_locked() && self.panel_with_keys().is_none() {
            let keyboard = self.keyboard.clone();
            let serial = SERIAL_COUNTER.next_serial();
            keyboard.set_focus(self, Some(Focus::Unmanaged(surface)), serial);
        }
    }

    fn unmapped_window(&mut self, _: XwmId, surface: X11Surface) {
        if surface.is_override_redirect() {
            self.drop_unmanaged(&surface);
            return;
        }
        if let Some(window) = self.x11_window(&surface) {
            self.unmap(&window);
        }
        let _ = surface.set_mapped(false);
    }

    fn destroyed_window(&mut self, _: XwmId, surface: X11Surface) {
        self.drop_unmanaged(&surface);
        if let Some(window) = self.x11_window(&surface) {
            self.unmap(&window);
        }
    }

    fn configure_request(
        &mut self,
        _: XwmId,
        surface: X11Surface,
        x: Option<i32>,
        y: Option<i32>,
        w: Option<u32>,
        h: Option<u32>,
        _: Option<Reorder>,
    ) {
        let own = surface.last_configure();
        let length = |wanted: Option<u32>, own: i32| {
            wanted.map_or(own, |wanted| i32::try_from(wanted).unwrap_or(own))
        };
        let wanted = Area::new(
            (x.unwrap_or(own.loc.x), y.unwrap_or(own.loc.y)).into(),
            (length(w, own.size.w), length(h, own.size.h)).into(),
        );
        let window = self.x11_window(&surface);
        let is_mapped = window
            .as_ref()
            .is_some_and(|window| self.pane(window).is_some());
        if !is_mapped {
            let _ = surface.configure(wanted);
        } else if !window.is_some_and(|window| self.move_floating(&window, wanted)) {
            let _ = surface.configure(own);
        }
    }

    fn configure_notify(
        &mut self,
        _: XwmId,
        surface: X11Surface,
        _: Rectangle<i32, Logical>,
        _: Option<u32>,
    ) {
        if surface.is_override_redirect() {
            self.redraw = true;
            self.is_pointer_stale = true;
        }
    }

    fn fullscreen_request(&mut self, _: XwmId, surface: X11Surface) {
        if let Some(window) = self.x11_window(&surface) {
            self.set_fullscreen(&window, true);
        }
    }

    fn unfullscreen_request(&mut self, _: XwmId, surface: X11Surface) {
        if let Some(window) = self.x11_window(&surface) {
            self.set_fullscreen(&window, false);
        }
    }

    fn maximize_request(&mut self, _: XwmId, surface: X11Surface) {
        if let Some(window) = self.x11_window(&surface) {
            self.maximise(&window, Some(true));
        }
    }

    fn unmaximize_request(&mut self, _: XwmId, surface: X11Surface) {
        if let Some(window) = self.x11_window(&surface) {
            self.maximise(&window, Some(false));
        }
    }

    fn minimize_request(&mut self, _: XwmId, surface: X11Surface) {
        if let Some(window) = self.x11_window(&surface) {
            self.minimise(&window);
        }
    }

    fn resize_request(&mut self, _: XwmId, surface: X11Surface, _: u32, edge: ResizeEdge) {
        let (x, y) = match edge {
            ResizeEdge::Top => (0, -1),
            ResizeEdge::Bottom => (0, 1),
            ResizeEdge::Left => (-1, 0),
            ResizeEdge::TopLeft => (-1, -1),
            ResizeEdge::BottomLeft => (-1, 1),
            ResizeEdge::Right => (1, 0),
            ResizeEdge::TopRight => (1, -1),
            ResizeEdge::BottomRight => (1, 1),
        };
        if let Some(window) = self.x11_window(&surface) {
            self.drag_by_program(&window, LEFT_BUTTON, Some(Edges { x, y }));
        }
    }

    fn move_request(&mut self, _: XwmId, surface: X11Surface, _: u32) {
        if let Some(window) = self.x11_window(&surface) {
            self.drag_by_program(&window, LEFT_BUTTON, None);
        }
    }

    fn allow_selection_access(&mut self, _: XwmId, _: SelectionTarget) -> bool {
        match self.keyboard.current_focus() {
            Some(Focus::Window(window)) => window.is_x11(),
            Some(Focus::Unmanaged(_)) => true,
            _ => false,
        }
    }

    fn send_selection(&mut self, _: XwmId, kind: SelectionTarget, mime: String, file: OwnedFd) {
        let copied = current_data_device_selection_userdata(&self.seat)
            .filter(|_| kind == SelectionTarget::Clipboard)
            .and_then(|copied| copied.clone());
        if let Some(text) = copied {
            paste(text, file);
            return;
        }
        let sent = match kind {
            SelectionTarget::Clipboard => {
                request_data_device_client_selection(&self.seat, mime, file)
                    .map_err(|error| error.to_string())
            }
            SelectionTarget::Primary => request_primary_client_selection(&self.seat, mime, file)
                .map_err(|error| error.to_string()),
        };
        if let Err(error) = sent {
            eprintln!("zestwm: pasting into an X11 program: {error}");
        }
    }

    fn new_selection(&mut self, _: XwmId, kind: SelectionTarget, mimes: Vec<String>) {
        match kind {
            SelectionTarget::Clipboard => {
                set_data_device_selection(&self.display, &self.seat, mimes, None);
            }
            SelectionTarget::Primary => {
                set_primary_selection(&self.display, &self.seat, mimes, None);
            }
        }
    }

    fn cleared_selection(&mut self, _: XwmId, kind: SelectionTarget) {
        match kind {
            SelectionTarget::Clipboard => {
                let copied = current_data_device_selection_userdata(&self.seat);
                if copied.is_some_and(|copied| copied.is_none()) {
                    clear_data_device_selection(&self.display, &self.seat);
                }
            }
            SelectionTarget::Primary => {
                if current_primary_selection_userdata(&self.seat).is_some() {
                    clear_primary_selection(&self.display, &self.seat);
                }
            }
        }
    }

    fn disconnected(&mut self, _: XwmId) {
        self.xwm = None;
        self.x11_display = None;
        self.unmanaged.clear();
        let windows: Vec<Window> = self
            .waiting
            .iter()
            .map(|waiting| &waiting.window)
            .chain(self.panes.iter().map(|pane| &pane.window))
            .filter(|window| window.is_x11())
            .cloned()
            .collect();
        for window in windows {
            self.unmap(&window);
        }
    }
}
