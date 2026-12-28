use rustix::fs::{MemfdFlags, ftruncate, memfd_create};
use serde_json::Value;
use smithay::backend::input::InputTime;
use smithay::desktop::Window;
use smithay::reexports::calloop::EventLoop;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_server::Display;
use smithay::utils::{Logical, Point};
use std::cell::Cell;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_keyboard::{self, WlKeyboard};
use wayland_client::protocol::wl_output::{self, WlOutput};
use wayland_client::protocol::wl_pointer::{self, WlPointer};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::protocol::wl_shm::{Format, WlShm};
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child,
};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::ext_foreign_toplevel_handle_v1::{
    self, ExtForeignToplevelHandleV1,
};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::ext_foreign_toplevel_list_v1::{
    self, ExtForeignToplevelListV1,
};
use wayland_protocols::ext::image_capture_source::v1::client::ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1;
use wayland_protocols::ext::image_capture_source::v1::client::ext_image_capture_source_v1::ExtImageCaptureSourceV1;
use wayland_protocols::ext::image_capture_source::v1::client::ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1;
use wayland_protocols::ext::image_copy_capture::v1::client::ext_image_copy_capture_frame_v1::{
    self, ExtImageCopyCaptureFrameV1, FailureReason,
};
use wayland_protocols::ext::image_copy_capture::v1::client::ext_image_copy_capture_manager_v1::{
    ExtImageCopyCaptureManagerV1, Options,
};
use wayland_protocols::ext::image_copy_capture::v1::client::ext_image_copy_capture_session_v1::{
    self, ExtImageCopyCaptureSessionV1,
};
use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_manager_v1::ExtSessionLockManagerV1;
use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_surface_v1::{
    self, ExtSessionLockSurfaceV1,
};
use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_v1::{
    self, ExtSessionLockV1,
};
use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
    Primaries, TransferFunction,
};
use wayland_protocols::wp::pointer_constraints::zv1::client::zwp_locked_pointer_v1::{
    self, ZwpLockedPointerV1,
};
use wayland_protocols::wp::pointer_constraints::zv1::client::zwp_pointer_constraints_v1::ZwpPointerConstraintsV1;
use wayland_protocols::wp::relative_pointer::zv1::client::zwp_relative_pointer_manager_v1::ZwpRelativePointerManagerV1;
use wayland_protocols::wp::relative_pointer::zv1::client::zwp_relative_pointer_v1::{
    self, ZwpRelativePointerV1,
};
use wayland_protocols::xdg::shell::client::xdg_surface::{self, XdgSurface};
use wayland_protocols::xdg::shell::client::xdg_toplevel::{self, XdgToplevel};
use wayland_protocols::xdg::shell::client::xdg_wm_base::{self, XdgWmBase};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::{
    Layer, ZwlrLayerShellV1,
};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::{
    self, Anchor, KeyboardInteractivity, ZwlrLayerSurfaceV1,
};
use wayland_protocols_wlr::screencopy::v1::client::zwlr_screencopy_frame_v1::{
    self, ZwlrScreencopyFrameV1,
};
use wayland_protocols_wlr::screencopy::v1::client::zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1;
use zestwm::state::{Client, State};
use zestwm::tree::Area;
use zestwm::windows::Mode;

pub const SCREEN: (i32, i32) = (1000, 800);
pub const GAP: i32 = 12;
pub const BORDER: i32 = 2;
pub const LEFT_BUTTON: u32 = 0x110;
pub const RIGHT_BUTTON: u32 = 0x111;

pub struct Desk {
    pub events: EventLoop<'static, State>,
    pub state: State,
}

#[derive(Default)]
pub struct Seen {
    pub globals: Vec<(u32, String, u32)>,
    pub sizes: Vec<(i32, i32)>,
    pub is_fullscreen: Vec<bool>,
    pub is_configured: Vec<bool>,
    pub asked_to_close: Vec<usize>,
    pub is_locked: bool,
    pub moves: Vec<(f64, f64)>,
    pub places: Vec<(f64, f64)>,
    pub keys_on: Option<WlSurface>,
    pub keys: Vec<u32>,
    pub outputs: Vec<(String, WlOutput)>,
    pub panels: Vec<(u32, u32)>,
    pub closed_panels: usize,
    pub lock_screens: Vec<(u32, u32)>,
    pub is_screen_locked: bool,
    pub is_lock_refused: bool,
    pub listed: Vec<Listed>,
    pub capture: Capture,
    pub copy: Copied,
    pub colours: Colours,
}

#[derive(Default)]
pub struct Listed {
    pub handle: Option<ExtForeignToplevelHandleV1>,
    pub title: String,
    pub app: String,
    pub is_closed: bool,
}

#[derive(Default)]
pub struct Colours {
    pub is_ready: bool,
    pub curve: Option<TransferFunction>,
    pub primaries: Option<Primaries>,
    pub white: u32,
    pub is_told: bool,
}

#[derive(Default)]
pub struct Capture {
    pub size: (u32, u32),
    pub formats: Vec<Format>,
    pub is_ready: bool,
    pub failed: Option<FailureReason>,
    pub is_stopped: bool,
}

#[derive(Default)]
pub struct Copied {
    pub shared: Option<(Format, u32, u32, u32)>,
    pub is_whole: bool,
    pub is_ready: bool,
    pub is_failed: bool,
}

pub struct App {
    pub connection: Connection,
    pub queue: EventQueue<Seen>,
    pub seen: Seen,
    pub compositor: WlCompositor,
    pub shell: XdgWmBase,
    pub shm: WlShm,
    pub pointer: WlPointer,
    pub constraints: ZwpPointerConstraintsV1,
    pub layers: ZwlrLayerShellV1,
    pub locks: ExtSessionLockManagerV1,
    pub captures: ExtImageCopyCaptureManagerV1,
    pub monitor_sources: ExtOutputImageCaptureSourceManagerV1,
    pub window_sources: ExtForeignToplevelImageCaptureSourceManagerV1,
    pub copies: ZwlrScreencopyManagerV1,
}

pub struct Panel {
    pub surface: WlSurface,
    pub role: ZwlrLayerSurfaceV1,
}

pub struct Opened {
    pub id: usize,
    pub surface: WlSurface,
    pub role: XdgSurface,
    pub toplevel: XdgToplevel,
}

impl Desk {
    pub fn new() -> Self {
        let events = EventLoop::try_new().unwrap();
        let display = Display::new().unwrap();
        let state = State::new(&events, display, SCREEN.into(), 1.0).unwrap();
        Self { events, state }
    }

    pub fn runs_for(&mut self, longest: Duration) -> bool {
        let (is_late, late) = (Rc::new(Cell::new(false)), Timer::from_duration(longest));
        let (told, signal) = (is_late.clone(), self.events.get_signal());
        let timer = self.events.handle().insert_source(late, move |_, (), _| {
            told.set(true);
            signal.stop();
            TimeoutAction::Drop
        });
        self.events
            .run(None, &mut self.state, State::refresh)
            .unwrap();
        self.events.handle().remove(timer.unwrap());
        is_late.get()
    }

    pub fn turn(&mut self) {
        self.events
            .dispatch(Some(Duration::ZERO), &mut self.state)
            .unwrap();
        self.state.refresh();
    }

    pub fn focused(&self) -> Window {
        self.state.focused().unwrap().clone()
    }

    pub fn area(&self, window: &Window) -> Area {
        self.state.pane(window).unwrap().area
    }

    pub fn drawn_area(&self, window: &Window) -> Area {
        self.state.drawn_area(self.state.pane(window).unwrap())
    }

    pub fn mode(&self, window: &Window) -> Mode {
        self.state.pane(window).unwrap().mode
    }

    pub fn is_fullscreen(&self, window: &Window) -> bool {
        self.state.pane(window).unwrap().is_fullscreen
    }

    pub fn is_visible(&self, window: &Window) -> bool {
        self.state.is_visible(self.state.pane(window).unwrap())
    }

    pub fn point(&mut self, x: f64, y: f64) {
        self.state.point((x, y).into(), InputTime::now());
    }

    pub fn at(&self) -> Point<f64, Logical> {
        self.state.pointer.current_location()
    }
}

impl Opened {
    pub fn close(&self) {
        self.toplevel.destroy();
        self.role.destroy();
        self.surface.destroy();
    }
}

impl App {
    pub fn new(desk: &mut Desk) -> Self {
        let (ours, theirs) = UnixStream::pair().unwrap();
        desk.state
            .display
            .insert_client(theirs, Arc::new(Client::default()))
            .unwrap();
        let connection = Connection::from_socket(ours).unwrap();
        let mut queue = connection.new_event_queue();
        let own = queue.handle();
        let registry = connection.display().get_registry(&own, ());
        let mut seen = Seen::default();
        settle(desk, &connection, &mut queue, &mut seen);
        let find = |wanted: &str| {
            let (name, _, version) = seen
                .globals
                .iter()
                .find(|(_, interface, _)| interface == wanted)
                .unwrap();
            (*name, *version)
        };
        let seat: WlSeat = registry.bind(find("wl_seat").0, 5, &own, ());
        let relative: ZwpRelativePointerManagerV1 =
            registry.bind(find("zwp_relative_pointer_manager_v1").0, 1, &own, ());
        let pointer = seat.get_pointer(&own, ());
        relative.get_relative_pointer(&pointer, &own, ());
        seat.get_keyboard(&own, ());
        for (name, interface, _) in &seen.globals {
            if interface == WlOutput::interface().name {
                let _: WlOutput = registry.bind(*name, 4, &own, ());
            }
        }
        let _: ExtForeignToplevelListV1 =
            registry.bind(find("ext_foreign_toplevel_list_v1").0, 1, &own, ());
        let mut app = Self {
            compositor: registry.bind(find("wl_compositor").0, 5, &own, ()),
            shell: registry.bind(find("xdg_wm_base").0, 5, &own, ()),
            shm: registry.bind(find("wl_shm").0, 1, &own, ()),
            constraints: registry.bind(find("zwp_pointer_constraints_v1").0, 1, &own, ()),
            layers: registry.bind(find("zwlr_layer_shell_v1").0, 4, &own, ()),
            locks: registry.bind(find("ext_session_lock_manager_v1").0, 1, &own, ()),
            captures: registry.bind(find("ext_image_copy_capture_manager_v1").0, 1, &own, ()),
            monitor_sources: registry.bind(
                find("ext_output_image_capture_source_manager_v1").0,
                1,
                &own,
                (),
            ),
            window_sources: registry.bind(
                find("ext_foreign_toplevel_image_capture_source_manager_v1").0,
                1,
                &own,
                (),
            ),
            copies: registry.bind(find("zwlr_screencopy_manager_v1").0, 3, &own, ()),
            pointer,
            connection,
            queue,
            seen,
        };
        app.settle(desk);
        app
    }

    pub fn settle(&mut self, desk: &mut Desk) {
        settle(desk, &self.connection, &mut self.queue, &mut self.seen);
    }

    pub fn buffer(&self, (width, height): (i32, i32)) -> WlBuffer {
        let own = self.queue.handle();
        let length = width * height * 4;
        let file = memfd_create("picture", MemfdFlags::CLOEXEC).unwrap();
        ftruncate(&file, length.try_into().unwrap()).unwrap();
        let pool = self.shm.create_pool(file.as_fd(), length, &own, ());
        pool.create_buffer(0, width, height, width * 4, Format::Xrgb8888, &own, ())
    }

    pub fn introduce(&mut self, desk: &mut Desk, prepare: impl FnOnce(&XdgToplevel)) -> Opened {
        let own = self.queue.handle();
        let id = self.seen.sizes.len();
        self.seen.sizes.push((-1, -1));
        self.seen.is_fullscreen.push(false);
        self.seen.is_configured.push(false);
        let surface = self.compositor.create_surface(&own, ());
        let role = self.shell.get_xdg_surface(&surface, &own, id);
        let toplevel = role.get_toplevel(&own, id);
        prepare(&toplevel);
        surface.commit();
        self.settle(desk);
        assert!(self.seen.is_configured[id]);
        Opened {
            id,
            surface,
            role,
            toplevel,
        }
    }

    pub fn draw(&mut self, desk: &mut Desk, opened: &Opened, size: (i32, i32)) {
        opened.role.set_window_geometry(0, 0, size.0, size.1);
        opened.surface.attach(Some(&self.buffer(size)), 0, 0);
        opened.surface.damage_buffer(0, 0, size.0, size.1);
        opened.surface.commit();
        self.settle(desk);
    }

    pub fn redraw(&mut self, desk: &mut Desk, opened: &Opened) {
        let size = self.seen.sizes[opened.id];
        self.draw(desk, opened, size);
    }

    pub fn output(&self, name: &str) -> WlOutput {
        let known = self.seen.outputs.iter().rev();
        let mut known = known.filter(|(known, _)| known == name);
        known.next().unwrap().1.clone()
    }

    pub fn show(&mut self, desk: &mut Desk, surface: &WlSurface, (width, height): (u32, u32)) {
        let size = (width.cast_signed(), height.cast_signed());
        surface.attach(Some(&self.buffer(size)), 0, 0);
        surface.damage_buffer(0, 0, size.0, size.1);
        surface.commit();
        self.settle(desk);
    }

    pub fn open_panel(
        &mut self,
        desk: &mut Desk,
        monitor: &str,
        height: u32,
        keys: KeyboardInteractivity,
    ) -> Panel {
        let own = self.queue.handle();
        let surface = self.compositor.create_surface(&own, ());
        let output = self.output(monitor);
        let name = "bar".to_owned();
        let role =
            self.layers
                .get_layer_surface(&surface, Some(&output), Layer::Top, name, &own, ());
        role.set_size(0, height);
        role.set_anchor(Anchor::Top | Anchor::Left | Anchor::Right);
        role.set_exclusive_zone(height.cast_signed());
        role.set_keyboard_interactivity(keys);
        surface.commit();
        self.settle(desk);
        let size = *self.seen.panels.last().unwrap();
        self.show(desk, &surface, size);
        Panel { surface, role }
    }

    pub fn capture(
        &mut self,
        desk: &mut Desk,
        source: &ExtImageCaptureSourceV1,
    ) -> ExtImageCopyCaptureSessionV1 {
        self.seen.capture = Capture::default();
        let own = self.queue.handle();
        let session = self
            .captures
            .create_session(source, Options::empty(), &own, ());
        self.settle(desk);
        session
    }

    pub fn take(
        &mut self,
        desk: &mut Desk,
        session: &ExtImageCopyCaptureSessionV1,
        size: (i32, i32),
    ) {
        self.seen.capture.failed = None;
        let frame = session.create_frame(&self.queue.handle(), ());
        frame.attach_buffer(&self.buffer(size));
        frame.capture();
        self.settle(desk);
    }

    pub fn lock(&mut self, desk: &mut Desk) -> ExtSessionLockV1 {
        let lock = self.locks.lock(&self.queue.handle(), ());
        self.settle(desk);
        lock
    }

    pub fn show_lock(
        &mut self,
        desk: &mut Desk,
        lock: &ExtSessionLockV1,
        monitor: &str,
    ) -> WlSurface {
        let own = self.queue.handle();
        let surface = self.compositor.create_surface(&own, ());
        lock.get_lock_surface(&surface, &self.output(monitor), &own, ());
        self.settle(desk);
        let size = *self.seen.lock_screens.last().unwrap();
        self.show(desk, &surface, size);
        surface
    }

    pub fn open(&mut self, desk: &mut Desk) -> (Opened, Window) {
        let opened = self.introduce(desk, |_| {});
        self.redraw(desk, &opened);
        let window = window_of(desk);
        (opened, window)
    }
}

pub fn window_of(desk: &Desk) -> Window {
    desk.state.panes.last().unwrap().window.clone()
}

pub fn settle(
    desk: &mut Desk,
    connection: &Connection,
    queue: &mut EventQueue<Seen>,
    seen: &mut Seen,
) {
    for _ in 0..6 {
        connection.flush().unwrap();
        desk.turn();
        if let Some(guard) = connection.prepare_read() {
            let _ = guard.read();
        }
        queue.dispatch_pending(seen).unwrap();
    }
}

pub fn inside(area: Area) -> (i32, i32) {
    (area.size.w - 2 * BORDER, area.size.h - 2 * BORDER)
}

pub fn whole_screen() -> Area {
    Area::from_size(SCREEN.into())
}

impl Dispatch<WlRegistry, ()> for Seen {
    fn event(
        seen: &mut Self,
        _: &WlRegistry,
        event: wl_registry::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
            seen.globals.push((name, interface, version));
        }
    }
}

impl Dispatch<XdgWmBase, ()> for Seen {
    fn event(
        _: &mut Self,
        shell: &XdgWmBase,
        event: xdg_wm_base::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            shell.pong(serial);
        }
    }
}

impl Dispatch<XdgSurface, usize> for Seen {
    fn event(
        seen: &mut Self,
        role: &XdgSurface,
        event: xdg_surface::Event,
        id: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            role.ack_configure(serial);
            seen.is_configured[*id] = true;
        }
    }
}

impl Dispatch<XdgToplevel, usize> for Seen {
    fn event(
        seen: &mut Self,
        _: &XdgToplevel,
        event: xdg_toplevel::Event,
        id: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_toplevel::Event::Close = event {
            seen.asked_to_close.push(*id);
        }
        if let xdg_toplevel::Event::Configure {
            width,
            height,
            states,
        } = event
        {
            seen.sizes[*id] = (width, height);
            seen.is_fullscreen[*id] = states
                .as_chunks()
                .0
                .iter()
                .map(|state| u32::from_ne_bytes(*state))
                .any(|state| state == u32::from(xdg_toplevel::State::Fullscreen));
        }
    }
}

impl Dispatch<WlPointer, ()> for Seen {
    fn event(
        seen: &mut Self,
        _: &WlPointer,
        event: wl_pointer::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_pointer::Event::Motion {
            surface_x,
            surface_y,
            ..
        } = event
        {
            seen.places.push((surface_x, surface_y));
        }
    }
}

impl Dispatch<ZwpRelativePointerV1, ()> for Seen {
    fn event(
        seen: &mut Self,
        _: &ZwpRelativePointerV1,
        event: zwp_relative_pointer_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_relative_pointer_v1::Event::RelativeMotion { dx, dy, .. } = event {
            seen.moves.push((dx, dy));
        }
    }
}

impl Dispatch<ZwpLockedPointerV1, ()> for Seen {
    fn event(
        seen: &mut Self,
        _: &ZwpLockedPointerV1,
        event: zwp_locked_pointer_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        seen.is_locked = matches!(event, zwp_locked_pointer_v1::Event::Locked);
    }
}

impl Dispatch<WlKeyboard, ()> for Seen {
    fn event(
        seen: &mut Self,
        _: &WlKeyboard,
        event: wl_keyboard::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_keyboard::Event::Enter { surface, .. } => seen.keys_on = Some(surface),
            wl_keyboard::Event::Leave { .. } => seen.keys_on = None,
            wl_keyboard::Event::Key { key, .. } => seen.keys.push(key),
            _ => {}
        }
    }
}

impl Dispatch<WlOutput, ()> for Seen {
    fn event(
        seen: &mut Self,
        output: &WlOutput,
        event: wl_output::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_output::Event::Name { name } = event {
            seen.outputs.push((name, output.clone()));
        }
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, ()> for Seen {
    fn event(
        seen: &mut Self,
        role: &ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_layer_surface_v1::Event::Configure {
                serial,
                width,
                height,
            } => {
                role.ack_configure(serial);
                seen.panels.push((width, height));
            }
            zwlr_layer_surface_v1::Event::Closed => seen.closed_panels += 1,
            _ => {}
        }
    }
}

impl Dispatch<ExtForeignToplevelListV1, ()> for Seen {
    fn event(
        seen: &mut Self,
        _: &ExtForeignToplevelListV1,
        event: ext_foreign_toplevel_list_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_foreign_toplevel_list_v1::Event::Toplevel { toplevel } = event {
            seen.listed.push(Listed {
                handle: Some(toplevel),
                ..Listed::default()
            });
        }
    }

    event_created_child!(Self, ExtForeignToplevelListV1, [
        ext_foreign_toplevel_list_v1::EVT_TOPLEVEL_OPCODE => (ExtForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ExtForeignToplevelHandleV1, ()> for Seen {
    fn event(
        seen: &mut Self,
        handle: &ExtForeignToplevelHandleV1,
        event: ext_foreign_toplevel_handle_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let mut listed = seen.listed.iter_mut();
        let Some(listed) = listed.find(|listed| listed.handle.as_ref() == Some(handle)) else {
            return;
        };
        match event {
            ext_foreign_toplevel_handle_v1::Event::Title { title } => listed.title = title,
            ext_foreign_toplevel_handle_v1::Event::AppId { app_id } => listed.app = app_id,
            ext_foreign_toplevel_handle_v1::Event::Closed => listed.is_closed = true,
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureSessionV1, ()> for Seen {
    fn event(
        seen: &mut Self,
        _: &ExtImageCopyCaptureSessionV1,
        event: ext_image_copy_capture_session_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            ext_image_copy_capture_session_v1::Event::BufferSize { width, height } => {
                seen.capture.size = (width, height);
            }
            ext_image_copy_capture_session_v1::Event::ShmFormat {
                format: WEnum::Value(format),
            } => seen.capture.formats.push(format),
            ext_image_copy_capture_session_v1::Event::Stopped => seen.capture.is_stopped = true,
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureFrameV1, ()> for Seen {
    fn event(
        seen: &mut Self,
        _: &ExtImageCopyCaptureFrameV1,
        event: ext_image_copy_capture_frame_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            ext_image_copy_capture_frame_v1::Event::Ready => seen.capture.is_ready = true,
            ext_image_copy_capture_frame_v1::Event::Failed {
                reason: WEnum::Value(reason),
            } => seen.capture.failed = Some(reason),
            _ => {}
        }
    }
}

impl Dispatch<ZwlrScreencopyFrameV1, ()> for Seen {
    fn event(
        seen: &mut Self,
        _: &ZwlrScreencopyFrameV1,
        event: zwlr_screencopy_frame_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_screencopy_frame_v1::Event::Buffer {
                format: WEnum::Value(format),
                width,
                height,
                stride,
            } => seen.copy.shared = Some((format, width, height, stride)),
            zwlr_screencopy_frame_v1::Event::BufferDone => seen.copy.is_whole = true,
            zwlr_screencopy_frame_v1::Event::Ready { .. } => seen.copy.is_ready = true,
            zwlr_screencopy_frame_v1::Event::Failed => seen.copy.is_failed = true,
            _ => {}
        }
    }
}

impl Dispatch<ExtSessionLockV1, ()> for Seen {
    fn event(
        seen: &mut Self,
        _: &ExtSessionLockV1,
        event: ext_session_lock_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            ext_session_lock_v1::Event::Locked => seen.is_screen_locked = true,
            ext_session_lock_v1::Event::Finished => seen.is_lock_refused = true,
            _ => {}
        }
    }
}

impl Dispatch<ExtSessionLockSurfaceV1, ()> for Seen {
    fn event(
        seen: &mut Self,
        role: &ExtSessionLockSurfaceV1,
        event: ext_session_lock_surface_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_session_lock_surface_v1::Event::Configure {
            serial,
            width,
            height,
        } = event
        {
            role.ack_configure(serial);
            seen.lock_screens.push((width, height));
        }
    }
}

delegate_noop!(Seen: ignore ZwlrLayerShellV1);
delegate_noop!(Seen: ignore ZwlrScreencopyManagerV1);
delegate_noop!(Seen: ignore ExtImageCopyCaptureManagerV1);
delegate_noop!(Seen: ignore ExtOutputImageCaptureSourceManagerV1);
delegate_noop!(Seen: ignore ExtForeignToplevelImageCaptureSourceManagerV1);
delegate_noop!(Seen: ignore ExtImageCaptureSourceV1);
delegate_noop!(Seen: ignore ExtSessionLockManagerV1);
delegate_noop!(Seen: ignore WlCompositor);
delegate_noop!(Seen: ignore WlSurface);
delegate_noop!(Seen: ignore WlShm);
delegate_noop!(Seen: ignore WlShmPool);
delegate_noop!(Seen: ignore WlBuffer);
delegate_noop!(Seen: ignore WlSeat);
delegate_noop!(Seen: ignore ZwpPointerConstraintsV1);
delegate_noop!(Seen: ignore ZwpRelativePointerManagerV1);

pub fn ask(desk: &mut Desk, words: &str) -> Result<Value, String> {
    let words: Vec<String> = words.split(' ').map(str::to_owned).collect();
    desk.state.answer(&words)
}
