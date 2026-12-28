use rustix::fs::{MemfdFlags, ftruncate, memfd_create};
use serde_json::Value;
use smithay::backend::input::{ButtonState, InputTime};
use smithay::desktop::Window;
use smithay::reexports::calloop::EventLoop;
use smithay::reexports::wayland_server::Display;
use smithay::utils::{Logical, Point};
use std::ffi::OsStr;
use std::io::{Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::Duration;
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_pointer::{self, WlPointer};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::protocol::wl_shm::{Format, WlShm};
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, delegate_noop};
use wayland_protocols::wp::pointer_constraints::zv1::client::zwp_locked_pointer_v1::{
    self, ZwpLockedPointerV1,
};
use wayland_protocols::wp::pointer_constraints::zv1::client::zwp_pointer_constraints_v1::{
    Lifetime, ZwpPointerConstraintsV1,
};
use wayland_protocols::wp::relative_pointer::zv1::client::zwp_relative_pointer_manager_v1::ZwpRelativePointerManagerV1;
use wayland_protocols::wp::relative_pointer::zv1::client::zwp_relative_pointer_v1::{
    self, ZwpRelativePointerV1,
};
use wayland_protocols::xdg::shell::client::xdg_surface::{self, XdgSurface};
use wayland_protocols::xdg::shell::client::xdg_toplevel::{self, XdgToplevel};
use wayland_protocols::xdg::shell::client::xdg_wm_base::{self, XdgWmBase};
use zestwm::config::Config;
use zestwm::state::{Client, State};
use zestwm::tree::{Area, Direction};
use zestwm::windows::Mode;

const SCREEN: (i32, i32) = (1000, 800);
const GAP: i32 = 12;
const BORDER: i32 = 2;
const LEFT_BUTTON: u32 = 0x110;
const RIGHT_BUTTON: u32 = 0x111;

struct Desk {
    events: EventLoop<'static, State>,
    state: State,
}

#[derive(Default)]
struct Seen {
    globals: Vec<(u32, String, u32)>,
    sizes: Vec<(i32, i32)>,
    is_fullscreen: Vec<bool>,
    is_configured: Vec<bool>,
    is_locked: bool,
    moves: Vec<(f64, f64)>,
    places: Vec<(f64, f64)>,
}

struct App {
    connection: Connection,
    queue: EventQueue<Seen>,
    seen: Seen,
    compositor: WlCompositor,
    shell: XdgWmBase,
    shm: WlShm,
    pointer: WlPointer,
    constraints: ZwpPointerConstraintsV1,
}

struct Opened {
    id: usize,
    surface: WlSurface,
    role: XdgSurface,
    toplevel: XdgToplevel,
}

impl Desk {
    fn new() -> Self {
        let events = EventLoop::try_new().unwrap();
        let display = Display::new().unwrap();
        let state = State::new(&events, display, SCREEN.into(), 1.0).unwrap();
        Self { events, state }
    }

    fn turn(&mut self) {
        self.events
            .dispatch(Some(Duration::ZERO), &mut self.state)
            .unwrap();
        self.state.refresh();
    }

    fn focused(&self) -> Window {
        self.state.focused().unwrap().clone()
    }

    fn area(&self, window: &Window) -> Area {
        self.state.pane(window).unwrap().area
    }

    fn mode(&self, window: &Window) -> Mode {
        self.state.pane(window).unwrap().mode
    }

    fn is_fullscreen(&self, window: &Window) -> bool {
        self.state.pane(window).unwrap().is_fullscreen
    }

    fn is_visible(&self, window: &Window) -> bool {
        self.state.is_visible(self.state.pane(window).unwrap())
    }

    fn point(&mut self, x: f64, y: f64) {
        self.state.point((x, y).into(), InputTime::now());
    }

    fn at(&self) -> Point<f64, Logical> {
        self.state.pointer.current_location()
    }
}

impl App {
    fn new(desk: &mut Desk) -> Self {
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
        let mut app = Self {
            compositor: registry.bind(find("wl_compositor").0, 5, &own, ()),
            shell: registry.bind(find("xdg_wm_base").0, 5, &own, ()),
            shm: registry.bind(find("wl_shm").0, 1, &own, ()),
            constraints: registry.bind(find("zwp_pointer_constraints_v1").0, 1, &own, ()),
            pointer,
            connection,
            queue,
            seen,
        };
        app.settle(desk);
        app
    }

    fn settle(&mut self, desk: &mut Desk) {
        settle(desk, &self.connection, &mut self.queue, &mut self.seen);
    }

    fn buffer(&self, (width, height): (i32, i32)) -> WlBuffer {
        let own = self.queue.handle();
        let length = width * height * 4;
        let file = memfd_create("picture", MemfdFlags::CLOEXEC).unwrap();
        ftruncate(&file, length.try_into().unwrap()).unwrap();
        let pool = self.shm.create_pool(file.as_fd(), length, &own, ());
        pool.create_buffer(0, width, height, width * 4, Format::Xrgb8888, &own, ())
    }

    fn introduce(&mut self, desk: &mut Desk, prepare: impl FnOnce(&XdgToplevel)) -> Opened {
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

    fn draw(&mut self, desk: &mut Desk, opened: &Opened, size: (i32, i32)) {
        opened.role.set_window_geometry(0, 0, size.0, size.1);
        opened.surface.attach(Some(&self.buffer(size)), 0, 0);
        opened.surface.damage_buffer(0, 0, size.0, size.1);
        opened.surface.commit();
        self.settle(desk);
    }

    fn redraw(&mut self, desk: &mut Desk, opened: &Opened) {
        let size = self.seen.sizes[opened.id];
        self.draw(desk, opened, size);
    }

    fn open(&mut self, desk: &mut Desk) -> (Opened, Window) {
        let opened = self.introduce(desk, |_| {});
        self.redraw(desk, &opened);
        let window = window_of(desk);
        (opened, window)
    }
}

fn window_of(desk: &Desk) -> Window {
    desk.state.panes.last().unwrap().window.clone()
}

fn settle(desk: &mut Desk, connection: &Connection, queue: &mut EventQueue<Seen>, seen: &mut Seen) {
    for _ in 0..6 {
        connection.flush().unwrap();
        desk.turn();
        if let Some(guard) = connection.prepare_read() {
            let _ = guard.read();
        }
        queue.dispatch_pending(seen).unwrap();
    }
}

fn inside(area: Area) -> (i32, i32) {
    (area.size.w - 2 * BORDER, area.size.h - 2 * BORDER)
}

fn whole_screen() -> Area {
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

delegate_noop!(Seen: ignore WlCompositor);
delegate_noop!(Seen: ignore WlSurface);
delegate_noop!(Seen: ignore WlShm);
delegate_noop!(Seen: ignore WlShmPool);
delegate_noop!(Seen: ignore WlBuffer);
delegate_noop!(Seen: ignore WlSeat);
delegate_noop!(Seen: ignore ZwpPointerConstraintsV1);
delegate_noop!(Seen: ignore ZwpRelativePointerManagerV1);

#[test]
fn windows_share_the_screen_and_are_told_their_size_first() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (one, first) = app.open(&mut desk);
    assert_eq!(
        desk.area(&first),
        Area::new(
            (GAP, GAP).into(),
            (SCREEN.0 - 2 * GAP, SCREEN.1 - 2 * GAP).into()
        )
    );
    let two = app.introduce(&mut desk, |_| {});
    let told = app.seen.sizes[two.id];
    app.redraw(&mut desk, &two);
    let second = window_of(&desk);
    assert_eq!(told, inside(desk.area(&second)));
    assert_eq!(app.seen.sizes[one.id], inside(desk.area(&first)));
    assert_eq!(desk.area(&first).size, desk.area(&second).size);
    assert_eq!(desk.focused(), second);
    desk.state.focus_towards(Direction::Left);
    assert_eq!(desk.focused(), first);
}

#[test]
fn closing_a_window_gives_focus_and_space_back() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (one, first) = app.open(&mut desk);
    let before = desk.area(&first);
    let (two, _) = app.open(&mut desk);
    two.toplevel.destroy();
    two.role.destroy();
    two.surface.destroy();
    app.settle(&mut desk);
    assert_eq!(desk.focused(), first);
    assert_eq!(desk.area(&first), before);
    assert_eq!(app.seen.sizes[one.id], inside(before));
}

#[test]
fn dialogs_choose_their_size_and_float_over_their_parent() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (parent, below) = app.open(&mut desk);
    let before = desk.area(&below);
    let dialog = app.introduce(&mut desk, |toplevel| {
        toplevel.set_parent(Some(&parent.toplevel));
    });
    assert_eq!(app.seen.sizes[dialog.id], (0, 0));
    app.draw(&mut desk, &dialog, (300, 200));
    let above = window_of(&desk);
    assert_eq!(desk.mode(&above), Mode::Floating);
    assert_eq!(inside(desk.area(&above)), (300, 200));
    assert_eq!(desk.area(&above).loc, (348, 298).into());
    assert_eq!(desk.area(&below), before);
    assert_eq!(desk.focused(), above);
}

#[test]
fn windows_with_a_fixed_size_float() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let fixed = app.introduce(&mut desk, |toplevel| {
        toplevel.set_min_size(400, 300);
        toplevel.set_max_size(400, 300);
    });
    app.draw(&mut desk, &fixed, (400, 300));
    assert_eq!(desk.mode(&window_of(&desk)), Mode::Floating);
}

#[test]
fn fullscreen_covers_the_screen_and_returns_to_the_tile() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (game, window) = app.open(&mut desk);
    let (_, other) = app.open(&mut desk);
    let before = desk.area(&window);
    game.toplevel.set_fullscreen(None);
    app.settle(&mut desk);
    assert_eq!(app.seen.sizes[game.id], SCREEN);
    assert!(app.seen.is_fullscreen[game.id]);
    assert_eq!(desk.area(&window), whole_screen());
    assert_eq!(desk.focused(), window);
    assert!(!desk.is_visible(&other));
    desk.state.focus_towards(Direction::Right);
    assert_eq!(desk.focused(), window);
    game.toplevel.unset_fullscreen();
    app.settle(&mut desk);
    assert!(!app.seen.is_fullscreen[game.id]);
    assert_eq!(desk.area(&window), before);
    assert_eq!(app.seen.sizes[game.id], inside(before));
    assert!(desk.is_visible(&other));
}

#[test]
fn a_game_can_start_in_fullscreen() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    app.open(&mut desk);
    let game = app.introduce(&mut desk, |toplevel| toplevel.set_fullscreen(None));
    assert_eq!(app.seen.sizes[game.id], SCREEN);
    assert!(app.seen.is_fullscreen[game.id]);
    app.redraw(&mut desk, &game);
    let window = window_of(&desk);
    assert!(desk.is_fullscreen(&window));
    assert_eq!(desk.focused(), window);
}

#[test]
fn other_programs_open_behind_a_fullscreen_game() {
    let mut desk = Desk::new();
    let mut player = App::new(&mut desk);
    let mut chat = App::new(&mut desk);
    let (game, window) = player.open(&mut desk);
    game.toplevel.set_fullscreen(None);
    player.settle(&mut desk);
    let (_, message) = chat.open(&mut desk);
    assert_eq!(desk.focused(), window);
    assert!(desk.is_fullscreen(&window));
    assert!(!desk.is_visible(&message));
    let launcher = player.introduce(&mut desk, |_| {});
    player.draw(&mut desk, &launcher, (300, 200));
    let launcher = window_of(&desk);
    assert_eq!(desk.mode(&launcher), Mode::Floating);
    assert!(desk.is_visible(&launcher));
    assert_eq!(desk.focused(), launcher);
    assert!(desk.is_fullscreen(&window));
}

#[test]
fn floating_windows_move_resize_and_go_back_to_their_tile() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (one, window) = app.open(&mut desk);
    let tile = desk.area(&window);
    desk.state.toggle_floating();
    app.settle(&mut desk);
    app.redraw(&mut desk, &one);
    let start = desk.area(&window);
    assert_eq!(desk.mode(&window), Mode::Floating);
    assert_eq!(app.seen.sizes[one.id], inside(start));

    desk.point(500.0, 400.0);
    assert!(desk.state.start_drag(&window, LEFT_BUTTON, None));
    desk.point(530.0, 380.0);
    desk.state
        .press(LEFT_BUTTON, ButtonState::Released, InputTime::now());
    app.settle(&mut desk);
    assert_eq!(desk.area(&window).loc, start.loc + Point::from((30, -20)));
    assert_eq!(desk.area(&window).size, start.size);

    let moved = desk.area(&window);
    let corner = moved.loc + moved.size.to_point();
    let grip = moved.loc.to_f64() + Point::from((5.0, 5.0));
    desk.point(grip.x, grip.y);
    let edges = desk.state.nearest_edges(&window, grip);
    assert!(desk.state.start_drag(&window, RIGHT_BUTTON, Some(edges)));
    desk.point(grip.x + 100.0, grip.y + 50.0);
    app.settle(&mut desk);
    app.redraw(&mut desk, &one);
    desk.state
        .press(RIGHT_BUTTON, ButtonState::Released, InputTime::now());
    app.settle(&mut desk);
    let resized = desk.area(&window);
    assert_eq!(resized.size.w, moved.size.w - 100);
    assert_eq!(resized.size.h, moved.size.h - 50);
    assert_eq!(resized.loc + resized.size.to_point(), corner);

    desk.state.toggle_floating();
    app.settle(&mut desk);
    assert_eq!(desk.mode(&window), Mode::Tiled);
    assert_eq!(desk.area(&window), tile);
}

#[test]
fn a_locked_mouse_stays_in_place_and_still_reports_movement() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (game, window) = app.open(&mut desk);
    desk.point(500.0, 400.0);
    app.settle(&mut desk);
    let own = app.queue.handle();
    let lock = app.constraints.lock_pointer(
        &game.surface,
        &app.pointer,
        None,
        Lifetime::Persistent,
        &own,
        (),
    );
    app.settle(&mut desk);
    assert!(app.seen.is_locked);
    app.seen.moves.clear();
    app.seen.places.clear();
    desk.point(520.0, 390.0);
    app.settle(&mut desk);
    assert_eq!(desk.at(), (500.0, 400.0).into());
    assert_eq!(app.seen.moves, [(20.0, -10.0)]);
    assert!(app.seen.places.is_empty());

    lock.set_cursor_position_hint(100.0, 50.0);
    game.surface.commit();
    app.settle(&mut desk);
    lock.destroy();
    app.settle(&mut desk);
    let origin = desk.state.pane(&window).unwrap().origin().to_f64();
    assert_eq!(desk.at(), origin + Point::from((100.0, 50.0)));
}

#[test]
fn a_locked_mouse_is_released_when_another_window_gets_focus() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let mut other = App::new(&mut desk);
    let (game, window) = app.open(&mut desk);
    let (_, second) = other.open(&mut desk);
    let middle = desk.area(&window).to_f64().loc + Point::from((50.0, 50.0));
    desk.point(middle.x, middle.y);
    app.settle(&mut desk);
    assert_eq!(desk.focused(), window);
    let own = app.queue.handle();
    app.constraints.lock_pointer(
        &game.surface,
        &app.pointer,
        None,
        Lifetime::Persistent,
        &own,
        (),
    );
    app.settle(&mut desk);
    assert!(app.seen.is_locked);
    desk.state.focus_towards(Direction::Right);
    app.settle(&mut desk);
    assert_eq!(desk.focused(), second);
    assert!(!app.seen.is_locked);
}

#[test]
fn new_settings_are_used_at_once() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (one, window) = app.open(&mut desk);
    let config =
        Config::read("[windows]\ngap = 30\nborder = 5\nfocus-follows-mouse = false").unwrap();
    desk.state.configure(config).unwrap();
    app.settle(&mut desk);
    assert_eq!(desk.area(&window).loc, (30, 30).into());
    assert_eq!(app.seen.sizes[one.id], (1000 - 70, 800 - 70));
    app.open(&mut desk);
    let focused = desk.focused();
    assert_ne!(focused, window);
    desk.point(100.0, 100.0);
    assert_eq!(desk.focused(), focused);
}

fn ask(desk: &mut Desk, words: &str) -> Result<Value, String> {
    let words: Vec<String> = words.split(' ').map(str::to_owned).collect();
    desk.state.answer(&words)
}

#[test]
fn zwmctl_lists_and_controls_windows() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let one = app.introduce(&mut desk, |toplevel| {
        toplevel.set_title("notes".into());
        toplevel.set_app_id("org.example.Notes".into());
    });
    app.redraw(&mut desk, &one);
    let window = window_of(&desk);
    app.open(&mut desk);
    let clients = ask(&mut desk, "clients").unwrap();
    assert_eq!(clients.as_array().unwrap().len(), 2);
    assert_eq!(clients[0]["title"], "notes");
    assert_eq!(clients[0]["class"], "org.example.Notes");
    assert_eq!(clients[0]["focused"], false);
    assert_eq!(clients[0]["pid"], std::process::id());
    let id = clients[0]["id"].to_string();

    ask(&mut desk, &format!("dispatch focus {id}")).unwrap();
    assert_eq!(
        ask(&mut desk, "activewindow").unwrap()["id"],
        clients[0]["id"]
    );
    assert!(ask(&mut desk, &format!("dispatch move {id} 5 6")).is_err());
    ask(&mut desk, &format!("dispatch float {id}")).unwrap();
    app.settle(&mut desk);
    ask(&mut desk, &format!("dispatch move {id} 5 6")).unwrap();
    ask(&mut desk, &format!("dispatch resize {id} 404 304")).unwrap();
    app.settle(&mut desk);
    app.redraw(&mut desk, &one);
    assert_eq!(
        desk.area(&window),
        Area::new((5, 6).into(), (404, 304).into())
    );
    ask(&mut desk, "dispatch fullscreen").unwrap();
    assert!(desk.is_fullscreen(&window));
    for wrong in [
        "",
        "fly",
        "dispatch",
        "dispatch fly",
        "dispatch focus 99",
        "clients now",
    ] {
        assert!(ask(&mut desk, wrong).is_err(), "{wrong}");
    }
}

#[test]
fn zwmctl_changes_settings_until_a_reload() {
    let mut desk = Desk::new();
    ask(&mut desk, "keyword windows.gap 30").unwrap();
    ask(&mut desk, "keyword windows.active #ff0000").unwrap();
    assert_eq!(desk.state.config.windows.gap, 30);
    assert_eq!(
        ask(&mut desk, "getoption windows.gap").unwrap()["value"],
        30.0
    );
    assert_eq!(desk.state.config.windows.active, "#ff0000");
    for wrong in [
        "keyword windows.gap 900",
        "keyword windows.gap red",
        "keyword fly 1",
        "getoption fly",
    ] {
        assert!(ask(&mut desk, wrong).is_err(), "{wrong}");
    }
    assert_eq!(desk.state.config.windows.gap, 30);
}

#[test]
fn the_socket_has_the_name_of_the_display_and_tells_the_version() {
    let folder = std::env::temp_dir().join(format!("zestwm-socket-{}", std::process::id()));
    let mut desk = Desk::new();
    desk.state
        .offer_control(&folder, OsStr::new("wayland-7"))
        .unwrap();
    let path = folder.join("wayland-7.sock");
    let mut stream = UnixStream::connect(&path).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream.write_all(b"[\"version\"]\n").unwrap();
    desk.turn();
    desk.turn();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    let answer: Value = serde_json::from_str(&answer).unwrap();
    assert_eq!(answer["ok"]["version"], env!("CARGO_PKG_VERSION"));
    drop(desk);
    assert!(!path.exists());
    std::fs::remove_dir(&folder).unwrap();
}
