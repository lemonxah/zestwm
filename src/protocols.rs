use crate::binds::LEFT_BUTTON;
use crate::focus::Focus;
use crate::picker::{Copied, paste};
use crate::state::{Client as Owner, State, root};
use crate::tree::Area;
use crate::windows::{Edges, Waiting};
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::renderer::utils::{on_commit_buffer_handler, with_renderer_surface_state};
use smithay::desktop::{
    PopupKeyboardGrab, PopupKind, PopupPointerGrab, PopupUngrabStrategy, Window,
    find_popup_root_surface, get_popup_toplevel_coords, layer_map_for_output,
};
use smithay::input::keyboard::LedState;
use smithay::input::pointer::{CursorImageStatus, Focus as GrabFocus, PointerHandle};
use smithay::input::{Seat, SeatHandler, SeatState};
use smithay::output::Output;
use smithay::reexports::calloop::Interest;
use smithay::reexports::input::DeviceCapability;
use smithay::reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::ResizeEdge;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_seat::WlSeat;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Client, Resource};
use smithay::utils::{Logical, Point, Serial};
use smithay::wayland::buffer::BufferHandler;
use smithay::wayland::compositor::{
    BufferAssignment, CompositorClientState, CompositorHandler, CompositorState, SurfaceAttributes,
    add_blocker, add_destruction_hook, add_pre_commit_hook, with_states,
};
use smithay::wayland::dmabuf::{
    DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier, get_dmabuf,
};
use smithay::wayland::drm_syncobj::{DrmSyncobjCachedState, DrmSyncobjHandler, DrmSyncobjState};
use smithay::wayland::fractional_scale::FractionalScaleHandler;
use smithay::wayland::idle_inhibit::IdleInhibitHandler;
use smithay::wayland::idle_notify::{IdleNotifierHandler, IdleNotifierState};
use smithay::wayland::output::OutputHandler;
use smithay::wayland::pointer_constraints::{ConstraintRemove, PointerConstraintsHandler};
use smithay::wayland::seat::WaylandFocus;
use smithay::wayland::selection::ext_data_control::{DataControlHandler, DataControlState};
use smithay::wayland::selection::{SelectionHandler, SelectionSource, SelectionTarget};
use smithay::wayland::selection::data_device::{
    DataDeviceHandler, DataDeviceState, set_data_device_focus,
};
use smithay::wayland::selection::primary_selection::{
    PrimarySelectionHandler, PrimarySelectionState, set_primary_focus,
};
use smithay::wayland::shell::xdg::decoration::XdgDecorationHandler;
use smithay::wayland::shell::xdg::{
    Configure, PopupSurface, PositionerState, ShellClient, ToplevelSurface, XdgShellHandler,
    XdgShellState,
};
use smithay::wayland::shm::{ShmHandler, ShmState};
use smithay::wayland::xdg_activation::{
    XdgActivationHandler, XdgActivationState, XdgActivationToken, XdgActivationTokenData,
};
use smithay::xwayland::XWaylandClientData;
use std::borrow::Cow;
use std::os::fd::OwnedFd;
use std::time::Duration;

const STILL_WANTED: Duration = Duration::from_secs(10);

fn has_picture(surface: &WlSurface) -> bool {
    with_renderer_surface_state(surface, |state| state.buffer().is_some()).unwrap_or(false)
}

fn is_leaving(surface: &WlSurface) -> bool {
    with_states(surface, |states| {
        let mut attributes = states.cached_state.get::<SurfaceAttributes>();
        matches!(attributes.pending().buffer, Some(BufferAssignment::Removed))
    })
}

fn wait_for_the_drawing(state: &mut State, surface: &WlSurface) {
    let (acquire, dmabuf) = with_states(surface, |states| {
        let acquire = states
            .cached_state
            .get::<DrmSyncobjCachedState>()
            .pending()
            .acquire_point
            .clone();
        let mut attributes = states.cached_state.get::<SurfaceAttributes>();
        let dmabuf = match &attributes.pending().buffer {
            Some(BufferAssignment::NewBuffer(buffer)) => get_dmabuf(buffer).cloned().ok(),
            _ => None,
        };
        (acquire, dmabuf)
    });
    let (Some(dmabuf), Some(client)) = (dmabuf, surface.client()) else {
        return;
    };
    let cleared = move |state: &mut State| {
        let display = state.display.clone();
        state
            .client_compositor_state(&client)
            .blocker_cleared(state, &display);
    };
    if let Some((blocker, source)) = acquire.and_then(|point| point.generate_blocker().ok()) {
        let cleared = cleared.clone();
        let waiting = state.handle.insert_source(source, move |(), _, state| {
            cleared(state);
            Ok(())
        });
        if waiting.is_ok() {
            add_blocker(surface, blocker);
            return;
        }
    }
    if let Ok((blocker, source)) = dmabuf.generate_blocker(Interest::READ) {
        let waiting = state.handle.insert_source(source, move |(), _, state| {
            cleared(state);
            Ok(())
        });
        if waiting.is_ok() {
            add_blocker(surface, blocker);
        }
    }
}

impl CompositorHandler for State {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.protocols.compositor
    }

    #[allow(clippy::expect_used)]
    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        if let Some(server) = client.get_data::<XWaylandClientData>() {
            return &server.compositor_state;
        }
        &client
            .get_data::<Owner>()
            .expect("every client is added with this data")
            .compositor
    }

    fn new_surface(&mut self, surface: &WlSurface) {
        add_pre_commit_hook::<Self, _>(surface, |state, _, surface| {
            if is_leaving(surface) {
                state.remember(surface);
            }
            wait_for_the_drawing(state, surface);
            state.wait_for_the_time(surface);
        });
        add_destruction_hook::<Self, _>(surface, |state, surface| {
            state.tags.remove(surface);
            state.remember(surface);
        });
    }

    fn destroyed(&mut self, surface: &WlSurface) {
        self.awake.retain(|known| known != surface);
        self.rest_when_nobody_objects();
    }

    fn commit(&mut self, surface: &WlSurface) {
        on_commit_buffer_handler::<Self>(surface);
        self.popups.commit(surface);
        let root = root(surface);
        self.commit_carried(&root);
        if self.commit_panel(&root) {
            return;
        }
        self.redraw_for(&root);
        if let Some(window) = self.waiting_window(&root) {
            window.on_commit();
            if has_picture(&root) {
                self.map(&window);
            } else if let Some(toplevel) = window.toplevel()
                && !toplevel.is_initial_configure_sent()
            {
                self.introduce(&window);
            }
        } else if let Some(window) = self.pane_of(&root).map(|pane| pane.window.clone()) {
            window.on_commit();
            self.show_on_output(&window);
            if window.is_wayland() && !has_picture(&root) {
                self.unmap(&window);
                self.waiting.push(Waiting {
                    window,
                    wants_fullscreen: false,
                    wanted_on: None,
                });
            } else {
                self.follow_size(&window);
            }
        } else if let Some(PopupKind::Xdg(popup)) = self.popups.find_popup(surface)
            && !popup.is_initial_configure_sent()
        {
            let _ = popup.send_configure();
        }
    }
}

impl BufferHandler for State {
    fn buffer_destroyed(&mut self, _: &WlBuffer) {}
}

impl ShmHandler for State {
    fn shm_state(&self) -> &ShmState {
        &self.protocols.shm
    }
}

impl DmabufHandler for State {
    fn dmabuf_state(&mut self) -> &mut DmabufState {
        &mut self.protocols.dmabuf
    }

    fn dmabuf_imported(&mut self, _: &DmabufGlobal, dmabuf: Dmabuf, notifier: ImportNotifier) {
        let is_usable = if let Some(nested) = &mut self.nested {
            nested.can_import(&dmabuf)
        } else if let Some(graphics) = &mut self.graphics {
            graphics.can_import(&dmabuf)
        } else {
            let headless = self.headless.as_mut();
            headless.is_some_and(|headless| headless.can_import(&dmabuf))
        };
        if is_usable {
            let _ = notifier.successful::<Self>();
        } else {
            notifier.failed();
        }
    }
}

impl DrmSyncobjHandler for State {
    fn drm_syncobj_state(&mut self) -> Option<&mut DrmSyncobjState> {
        self.protocols.sync.as_mut()
    }
}

impl SeatHandler for State {
    type KeyboardFocus = Focus;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<Self> {
        &mut self.protocols.seats
    }

    fn focus_changed(&mut self, seat: &Seat<Self>, focused: Option<&Focus>) {
        let client = focused
            .and_then(WaylandFocus::wl_surface)
            .and_then(|surface| self.display.get_client(surface.id()).ok());
        let surface = focused.and_then(WaylandFocus::wl_surface);
        self.pads_follow(surface.map(Cow::into_owned));
        set_data_device_focus(&self.display, seat, client.clone());
        set_primary_focus(&self.display, seat, client);
    }

    fn cursor_image(&mut self, _: &Seat<Self>, image: CursorImageStatus) {
        self.set_cursor(image);
    }

    fn led_state_changed(&mut self, _: &Seat<Self>, lights: LedState) {
        for device in &mut self.devices {
            if device.has_capability(DeviceCapability::Keyboard) {
                device.led_update(lights.into());
            }
        }
    }
}

impl PointerConstraintsHandler for State {
    fn new_constraint(&mut self, _: &WlSurface, _: &PointerHandle<Self>) {
        self.update_lock();
    }

    fn remove_constraint(
        &mut self,
        surface: &WlSurface,
        pointer: &PointerHandle<Self>,
        _: ConstraintRemove,
    ) {
        if let Some((_, at)) = self.unlock_at.take_if(|(locked, _)| locked == surface)
            && let Some(pane) = self.pane_of(surface)
        {
            let to = pane.origin().to_f64() + at;
            pointer.set_location(to);
            self.pointer_at = to;
        }
    }

    fn cursor_position_hint(
        &mut self,
        surface: &WlSurface,
        _: &PointerHandle<Self>,
        at: Point<f64, Logical>,
    ) {
        self.unlock_at = Some((surface.clone(), at));
    }
}

impl SelectionHandler for State {
    type SelectionUserData = Copied;

    fn new_selection(
        &mut self,
        kind: SelectionTarget,
        source: Option<SelectionSource>,
        _: Seat<Self>,
    ) {
        if let Some(xwm) = &mut self.xwm
            && let Err(error) = xwm.new_selection(kind, source.map(|source| source.mime_types()))
        {
            eprintln!("zestwm: offering the clipboard to X11 programs: {error}");
        }
    }

    fn send_selection(
        &mut self,
        kind: SelectionTarget,
        mime: String,
        file: OwnedFd,
        _: Seat<Self>,
        copied: &Copied,
    ) {
        if let Some(text) = copied {
            paste(text.clone(), file);
            return;
        }
        if let Some(xwm) = &mut self.xwm
            && let Err(error) = xwm.send_selection(kind, mime, file)
        {
            eprintln!("zestwm: pasting from an X11 program: {error}");
        }
    }
}

impl DataControlHandler for State {
    fn data_control_state(&mut self) -> &mut DataControlState {
        &mut self.protocols.clipboard
    }
}

impl DataDeviceHandler for State {
    fn data_device_state(&mut self) -> &mut DataDeviceState {
        &mut self.protocols.data
    }
}

impl PrimarySelectionHandler for State {
    fn primary_selection_state(&mut self) -> &mut PrimarySelectionState {
        &mut self.protocols.primary
    }
}

impl OutputHandler for State {}

impl FractionalScaleHandler for State {
    fn new_fractional_scale(&mut self, surface: WlSurface) {
        self.set_scale(&surface);
    }
}

fn keep_borderless(toplevel: &ToplevelSurface) {
    toplevel.with_pending_state(|state| state.decoration_mode = Some(Mode::ServerSide));
    if toplevel.is_initial_configure_sent() {
        toplevel.send_configure();
    }
}

impl XdgDecorationHandler for State {
    fn new_decoration(&mut self, toplevel: ToplevelSurface) {
        keep_borderless(&toplevel);
    }

    fn request_mode(&mut self, toplevel: ToplevelSurface, _: Mode) {
        keep_borderless(&toplevel);
    }

    fn unset_mode(&mut self, toplevel: ToplevelSurface) {
        keep_borderless(&toplevel);
    }

    fn decoration_destroyed(&mut self, _: ToplevelSurface) {}
}

impl State {
    fn window_of(&self, toplevel: &ToplevelSurface) -> Option<Window> {
        self.waiting
            .iter()
            .map(|waiting| &waiting.window)
            .chain(self.panes.iter().map(|pane| &pane.window))
            .find(|window| window.toplevel() == Some(toplevel))
            .cloned()
    }

    fn origin_of(&self, root: &WlSurface) -> Option<(Point<i32, Logical>, Area)> {
        if let Some(pane) = self.pane_of(root) {
            let origin = pane.origin() + pane.window.geometry().loc;
            return Some((origin, self.monitor_of(pane.space).area));
        }
        let (panel, name) = self.panel_of(root)?;
        let monitor = self.monitor_named(&name)?;
        let place = layer_map_for_output(&monitor.output).layer_geometry(&panel)?;
        Some((monitor.area.loc + place.loc, monitor.area))
    }

    pub(crate) fn keep_on_screen(&self, popup: &PopupSurface) {
        let kind = PopupKind::Xdg(popup.clone());
        let Some((origin, mut target)) = find_popup_root_surface(&kind)
            .ok()
            .and_then(|root| self.origin_of(&root))
        else {
            return;
        };
        target.loc -= origin + get_popup_toplevel_coords(&kind);
        popup.with_pending_state(|state| {
            state.geometry = state.positioner.get_unconstrained_geometry(target);
        });
    }
}

impl XdgShellHandler for State {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.protocols.shell
    }

    fn client_pong(&mut self, client: ShellClient) {
        self.hear_answer(&client);
    }

    fn new_toplevel(&mut self, toplevel: ToplevelSurface) {
        self.waiting.push(Waiting {
            window: Window::new_wayland_window(toplevel),
            wants_fullscreen: false,
            wanted_on: None,
        });
    }

    fn title_changed(&mut self, surface: ToplevelSurface) {
        self.tell_names_of(surface.wl_surface());
    }

    fn app_id_changed(&mut self, surface: ToplevelSurface) {
        self.tell_names_of(surface.wl_surface());
    }

    fn toplevel_destroyed(&mut self, toplevel: ToplevelSurface) {
        if let Some(window) = self.window_of(&toplevel) {
            self.unmap(&window);
        }
    }

    fn maximize_request(&mut self, toplevel: ToplevelSurface) {
        match self.window_of(&toplevel) {
            Some(window) if self.pane(&window).is_some() => {
                self.maximise(&window, Some(true));
            }
            _ if toplevel.is_initial_configure_sent() => {
                toplevel.send_configure();
            }
            _ => {}
        }
    }

    fn unmaximize_request(&mut self, toplevel: ToplevelSurface) {
        if let Some(window) = self.window_of(&toplevel) {
            self.maximise(&window, Some(false));
        }
    }

    fn minimize_request(&mut self, toplevel: ToplevelSurface) {
        if let Some(window) = self.window_of(&toplevel) {
            self.minimise(&window);
        }
    }

    fn fullscreen_request(&mut self, toplevel: ToplevelSurface, wanted: Option<WlOutput>) {
        let monitor = wanted
            .as_ref()
            .and_then(Output::from_resource)
            .and_then(|output| Some(self.monitor_with(&output)?.name.clone()));
        if let Some(window) = self.window_of(&toplevel) {
            self.set_fullscreen_on(&window, monitor);
        }
    }

    fn unfullscreen_request(&mut self, toplevel: ToplevelSurface) {
        if let Some(window) = self.window_of(&toplevel) {
            self.leaves_fullscreen(&window);
        }
    }

    fn ack_configure(&mut self, surface: WlSurface, configure: Configure) {
        if let Configure::Toplevel(configure) = configure {
            self.has_taken(&surface, &configure);
        }
    }

    fn move_request(&mut self, toplevel: ToplevelSurface, _: WlSeat, serial: Serial) {
        if let Some(window) = self.window_of(&toplevel)
            && self.is_pressed_with(serial)
        {
            self.drag_by_program(&window, LEFT_BUTTON, None);
        }
    }

    fn resize_request(
        &mut self,
        toplevel: ToplevelSurface,
        _: WlSeat,
        serial: Serial,
        edge: ResizeEdge,
    ) {
        let (x, y) = match edge {
            ResizeEdge::Top => (0, -1),
            ResizeEdge::Bottom => (0, 1),
            ResizeEdge::Left => (-1, 0),
            ResizeEdge::TopLeft => (-1, -1),
            ResizeEdge::BottomLeft => (-1, 1),
            ResizeEdge::Right => (1, 0),
            ResizeEdge::TopRight => (1, -1),
            ResizeEdge::BottomRight => (1, 1),
            _ => return,
        };
        if let Some(window) = self.window_of(&toplevel)
            && self.is_pressed_with(serial)
        {
            self.drag_by_program(&window, LEFT_BUTTON, Some(Edges { x, y }));
        }
    }

    fn new_popup(&mut self, popup: PopupSurface, _: PositionerState) {
        self.keep_on_screen(&popup);
        let _ = self.popups.track_popup(PopupKind::Xdg(popup));
    }

    fn popup_destroyed(&mut self, _: PopupSurface) {
        self.redraw = true;
    }

    fn reposition_request(&mut self, popup: PopupSurface, positioner: PositionerState, token: u32) {
        popup.with_pending_state(|state| {
            state.geometry = positioner.get_geometry();
            state.positioner = positioner;
        });
        self.keep_on_screen(&popup);
        popup.send_repositioned(token);
    }

    fn grab(&mut self, popup: PopupSurface, _: WlSeat, serial: Serial) {
        let kind = PopupKind::Xdg(popup);
        let Some(root) = find_popup_root_surface(&kind).ok().and_then(|root| {
            let window = self.pane_of(&root).map(|pane| pane.window.clone());
            window
                .filter(|window| self.focused() == Some(window))
                .map(Focus::Window)
                .or_else(|| self.panel_of(&root).map(|(panel, _)| Focus::Panel(panel)))
        }) else {
            return;
        };
        let seat = self.seat.clone();
        let Ok(mut grab) = self.popups.grab_popup(root, kind, &seat, serial) else {
            return;
        };
        let (keyboard, pointer) = (self.keyboard.clone(), self.pointer.clone());
        let before = grab.previous_serial().unwrap_or(serial);
        let is_foreign = |is_grabbed: bool, has: &dyn Fn(Serial) -> bool| {
            is_grabbed && !has(serial) && !has(before)
        };
        if is_foreign(keyboard.is_grabbed(), &|serial| keyboard.has_grab(serial))
            || is_foreign(pointer.is_grabbed(), &|serial| pointer.has_grab(serial))
        {
            grab.ungrab(PopupUngrabStrategy::All);
            return;
        }
        keyboard.set_focus(self, grab.current_grab(), serial);
        keyboard.set_grab(self, PopupKeyboardGrab::new(&grab), serial);
        pointer.set_grab(self, PopupPointerGrab::new(&grab), serial, GrabFocus::Keep);
    }
}

impl IdleNotifierHandler for State {
    fn idle_notifier_state(&mut self) -> &mut IdleNotifierState<Self> {
        &mut self.protocols.idle
    }
}

impl IdleInhibitHandler for State {
    fn inhibit(&mut self, surface: WlSurface) {
        self.awake.push(surface);
        self.protocols.idle.set_is_inhibited(true);
    }

    fn uninhibit(&mut self, surface: WlSurface) {
        if let Some(at) = self.awake.iter().position(|known| *known == surface) {
            self.awake.swap_remove(at);
        }
        self.rest_when_nobody_objects();
    }
}

impl State {
    fn rest_when_nobody_objects(&mut self) {
        let is_inhibited = !self.awake.is_empty();
        self.protocols.idle.set_is_inhibited(is_inhibited);
    }
}

impl XdgActivationHandler for State {
    fn activation_state(&mut self) -> &mut XdgActivationState {
        &mut self.protocols.activation
    }

    fn token_created(&mut self, _: XdgActivationToken, about: XdgActivationTokenData) -> bool {
        about.serial.is_some()
    }

    fn request_activation(
        &mut self,
        token: XdgActivationToken,
        about: XdgActivationTokenData,
        surface: WlSurface,
    ) {
        self.protocols.activation.remove_token(&token);
        let window = self.pane_of(&surface).map(|pane| pane.window.clone());
        if let Some(window) = window.filter(|_| about.timestamp.elapsed() < STILL_WANTED)
            && !self.is_locked()
            && !self.is_just_back(&window)
        {
            self.show(&window);
        }
    }
}

smithay::delegate_dispatch2!(State);
