use rustix::fs::{MemfdFlags, ftruncate, memfd_create};
use std::fs::File;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_data_device::WlDataDevice;
use wayland_client::protocol::wl_data_device_manager::WlDataDeviceManager;
use wayland_client::protocol::wl_keyboard::{self, WlKeyboard};
use wayland_client::protocol::wl_pointer::{self, WlPointer};
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::protocol::wl_shm::{Format, WlShm};
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_manager_v1::ExtSessionLockManagerV1;
use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_v1::ExtSessionLockV1;
use wayland_protocols::xdg::decoration::zv1::client::zxdg_decoration_manager_v1::ZxdgDecorationManagerV1;
use wayland_protocols::xdg::decoration::zv1::client::zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1;
use wayland_protocols::xdg::shell::client::xdg_popup::XdgPopup;
use wayland_protocols::xdg::shell::client::xdg_positioner::{Anchor, Gravity, XdgPositioner};
use wayland_protocols::xdg::shell::client::xdg_surface::{self, XdgSurface};
use wayland_protocols::xdg::shell::client::xdg_toplevel::{self, XdgToplevel};
use wayland_protocols::xdg::shell::client::xdg_wm_base::{self, XdgWmBase};

#[derive(Default)]
pub struct Seen {
    pub size: (i32, i32),
    pub keys: Vec<(u32, bool)>,
    pub is_asked_to_close: bool,
    pub active: Vec<bool>,
    pub clicked: Vec<WlSurface>,
    pointed: Option<WlSurface>,
    pressed: u32,
    configured: Option<u32>,
}

pub struct Window {
    pub seen: Seen,
    globals: GlobalList,
    queue: EventQueue<Seen>,
    connection: Connection,
    surface: WlSurface,
    shell: XdgSurface,
    toplevel: XdgToplevel,
    colour: [u8; 3],
}

impl Window {
    pub fn open(folder: &Path, display: &str, colour: [u8; 3]) -> Self {
        Self::open_as(folder, display, colour, "test")
    }

    pub fn open_as(folder: &Path, display: &str, colour: [u8; 3], app: &str) -> Self {
        let stream = UnixStream::connect(folder.join(display)).unwrap();
        let connection = Connection::from_socket(stream).unwrap();
        let (globals, queue) = registry_queue_init::<Seen>(&connection).unwrap();
        let own = queue.handle();
        let compositor: WlCompositor = globals.bind(&own, 4..=4, ()).unwrap();
        let shell: XdgWmBase = globals.bind(&own, 1..=1, ()).unwrap();
        let seat: WlSeat = globals.bind(&own, 5..=5, ()).unwrap();
        seat.get_keyboard(&own, ());
        seat.get_pointer(&own, ());
        let surface = compositor.create_surface(&own, ());
        let shell = shell.get_xdg_surface(&surface, &own, ());
        let toplevel = shell.get_toplevel(&own, ());
        toplevel.set_app_id(app.into());
        surface.commit();
        let mut window = Self {
            seen: Seen::default(),
            globals,
            queue,
            connection,
            surface,
            shell,
            toplevel,
            colour,
        };
        window.settle();
        window
    }

    pub fn wants_bar(&mut self) {
        let own = self.queue.handle();
        let manager: ZxdgDecorationManagerV1 = self.globals.bind(&own, 1..=1, ()).unwrap();
        manager.get_toplevel_decoration(&self.toplevel, &own, ());
        self.settle();
    }

    pub fn ask_large(&mut self, is_large: bool) {
        if is_large {
            self.toplevel.set_maximized();
        } else {
            self.toplevel.unset_maximized();
        }
        self.settle();
    }

    pub fn ask_small(&mut self) {
        self.toplevel.set_minimized();
        self.settle();
        self.settle();
    }

    pub fn settle(&mut self) {
        for _ in 0..3 {
            self.queue.roundtrip(&mut self.seen).unwrap();
            if let Some(serial) = self.seen.configured.take() {
                self.shell.ack_configure(serial);
                self.draw();
            }
        }
    }

    pub fn open_menu(
        &mut self,
        (x, y): (i32, i32),
        size: (i32, i32),
        colour: [u8; 3],
    ) -> WlSurface {
        let own = self.queue.handle();
        let compositor: WlCompositor = self.globals.bind(&own, 4..=4, ()).unwrap();
        let shell: XdgWmBase = self.globals.bind(&own, 1..=1, ()).unwrap();
        let place = shell.create_positioner(&own, ());
        place.set_size(size.0, size.1);
        place.set_anchor_rect(x, y, 1, 1);
        place.set_anchor(Anchor::TopLeft);
        place.set_gravity(Gravity::BottomRight);
        let menu = compositor.create_surface(&own, ());
        let role = shell.get_xdg_surface(&menu, &own, ());
        role.get_popup(Some(&self.shell), &place, &own, ());
        menu.commit();
        self.queue.roundtrip(&mut self.seen).unwrap();
        role.ack_configure(self.seen.configured.take().unwrap());
        self.fill(&menu, size, colour);
        self.settle();
        menu
    }

    pub fn lives(&mut self) -> bool {
        let lives = self.queue.roundtrip(&mut self.seen).is_ok();
        if lives && let Some(serial) = self.seen.configured.take() {
            self.shell.ack_configure(serial);
            self.draw();
        }
        lives
    }

    pub fn draw(&mut self) {
        let size = match self.seen.size {
            (0, 0) => (400, 300),
            size => size,
        };
        self.fill(&self.surface, size, self.colour);
    }

    pub fn lock(&mut self) {
        let own = self.queue.handle();
        let locks: ExtSessionLockManagerV1 = self.globals.bind(&own, 1..=1, ()).unwrap();
        locks.lock(&own, ());
        self.settle();
    }

    pub fn carry(&mut self, colour: [u8; 3]) {
        let own = self.queue.handle();
        let compositor: WlCompositor = self.globals.bind(&own, 4..=4, ()).unwrap();
        let seat: WlSeat = self.globals.bind(&own, 5..=5, ()).unwrap();
        let manager: WlDataDeviceManager = self.globals.bind(&own, 3..=3, ()).unwrap();
        let device = manager.get_data_device(&seat, &own, ());
        let picture = compositor.create_surface(&own, ());
        device.start_drag(None, &self.surface, Some(&picture), self.seen.pressed);
        self.fill(&picture, (40, 40), colour);
        self.settle();
    }

    fn fill(&self, surface: &WlSurface, (width, height): (i32, i32), colour: [u8; 3]) {
        let own = self.queue.handle();
        let shm: WlShm = self.globals.bind(&own, 1..=1, ()).unwrap();
        let file = memfd_create("window", MemfdFlags::CLOEXEC).unwrap();
        let bytes = width * height * 4;
        ftruncate(&file, u64::try_from(bytes).unwrap()).unwrap();
        let file = File::from(file);
        let [red, green, blue] = colour;
        let pixels = [blue, green, red, 255].repeat(usize::try_from(width * height).unwrap());
        file.write_all_at(&pixels, 0).unwrap();
        let pool = shm.create_pool(file.as_fd(), bytes, &own, ());
        let buffer = pool.create_buffer(0, width, height, width * 4, Format::Xrgb8888, &own, ());
        surface.attach(Some(&buffer), 0, 0);
        surface.damage_buffer(0, 0, width, height);
        surface.commit();
        self.connection.flush().unwrap();
    }

    pub fn close(self) {
        self.toplevel.destroy();
        self.shell.destroy();
        self.surface.destroy();
        self.connection.flush().unwrap();
    }
}

impl Dispatch<XdgToplevel, ()> for Seen {
    fn event(
        seen: &mut Self,
        _: &XdgToplevel,
        event: xdg_toplevel::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, xdg_toplevel::Event::Close) {
            seen.is_asked_to_close = true;
        }
        if let xdg_toplevel::Event::Configure {
            width,
            height,
            states,
        } = event
        {
            seen.size = (width, height);
            let mut states = states.as_chunks::<4>().0.iter();
            let active = xdg_toplevel::State::Activated as u32;
            let is_active = states.any(|state| *state == active.to_ne_bytes());
            seen.active.push(is_active);
        }
    }
}

impl Dispatch<XdgSurface, ()> for Seen {
    fn event(
        seen: &mut Self,
        _: &XdgSurface,
        event: xdg_surface::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            seen.configured = Some(serial);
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

impl Dispatch<WlKeyboard, ()> for Seen {
    fn event(
        seen: &mut Self,
        _: &WlKeyboard,
        event: wl_keyboard::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_keyboard::Event::Key {
            key,
            state: WEnum::Value(state),
            ..
        } = event
        {
            let is_down = state == wl_keyboard::KeyState::Pressed;
            seen.keys.push((key, is_down));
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
        match event {
            wl_pointer::Event::Enter { surface, .. } => seen.pointed = Some(surface),
            wl_pointer::Event::Leave { .. } => seen.pointed = None,
            wl_pointer::Event::Button { serial, state, .. } => {
                seen.pressed = serial;
                if state == WEnum::Value(wl_pointer::ButtonState::Pressed) {
                    seen.clicked.extend(seen.pointed.clone());
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Seen {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Seen: ignore ExtSessionLockManagerV1);
delegate_noop!(Seen: ignore ExtSessionLockV1);
delegate_noop!(Seen: ignore ZxdgDecorationManagerV1);
delegate_noop!(Seen: ignore ZxdgToplevelDecorationV1);
delegate_noop!(Seen: ignore WlCompositor);
delegate_noop!(Seen: ignore XdgPositioner);
delegate_noop!(Seen: ignore XdgPopup);
delegate_noop!(Seen: ignore WlDataDeviceManager);
delegate_noop!(Seen: ignore WlDataDevice);
delegate_noop!(Seen: ignore WlSurface);
delegate_noop!(Seen: ignore WlSeat);
delegate_noop!(Seen: ignore WlShm);
delegate_noop!(Seen: ignore WlShmPool);
delegate_noop!(Seen: ignore WlBuffer);
