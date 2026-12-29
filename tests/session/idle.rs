use crate::client::{App, Desk, Seen};
use std::time::{Duration, Instant};
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, delegate_noop};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notification_v1::{
    self, ExtIdleNotificationV1,
};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notifier_v1::ExtIdleNotifierV1;
use wayland_protocols::wp::idle_inhibit::zv1::client::zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1;
use wayland_protocols::wp::idle_inhibit::zv1::client::zwp_idle_inhibitor_v1::ZwpIdleInhibitorV1;

const TIMEOUT: Duration = Duration::from_millis(300);

fn bind<T>(app: &App) -> T
where
    T: Proxy + 'static,
    Seen: Dispatch<T, ()>,
{
    let own = app.queue.handle();
    let registry: WlRegistry = app.connection.display().get_registry(&own, ());
    let wanted = T::interface().name;
    let mut globals = app.seen.globals.iter();
    let (name, ..) = globals
        .find(|(_, interface, _)| interface == wanted)
        .unwrap();
    registry.bind(*name, 1, &own, ())
}

fn listen(desk: &mut Desk, app: &mut App) {
    let millis = u32::try_from(TIMEOUT.as_millis()).unwrap();
    let (notifier, seat): (ExtIdleNotifierV1, WlSeat) = (bind(app), bind(app));
    notifier.get_idle_notification(millis, &seat, &app.queue.handle(), ());
    app.settle(desk);
}

fn hold(desk: &mut Desk, app: &mut App) -> ZwpIdleInhibitorV1 {
    let own = app.queue.handle();
    let surface = app.compositor.create_surface(&own, ());
    let manager: ZwpIdleInhibitManagerV1 = bind(app);
    let inhibitor = manager.create_inhibitor(&surface, &own, ());
    app.settle(desk);
    inhibitor
}

fn wait(desk: &mut Desk, app: &mut App, time: Duration) {
    let start = Instant::now();
    while start.elapsed() < time {
        app.settle(desk);
        std::thread::sleep(Duration::from_millis(5));
    }
    app.settle(desk);
}

fn becomes_idle_after(desk: &mut Desk, app: &mut App) -> Duration {
    let start = Instant::now();
    while !app.seen.is_idle && start.elapsed() < 10 * TIMEOUT {
        app.settle(desk);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(app.seen.is_idle);
    start.elapsed()
}

#[test]
fn idle_time_starts_again_when_the_last_inhibitor_is_gone() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    listen(&mut desk, &mut app);
    wait(&mut desk, &mut app, TIMEOUT / 2);
    let (one, two) = (hold(&mut desk, &mut app), hold(&mut desk, &mut app));
    wait(&mut desk, &mut app, 2 * TIMEOUT);
    one.destroy();
    wait(&mut desk, &mut app, 2 * TIMEOUT);
    assert!(!app.seen.is_idle);
    two.destroy();
    app.settle(&mut desk);
    let time = becomes_idle_after(&mut desk, &mut app);
    assert!(time > TIMEOUT * 9 / 10, "{time:?}");
    let third = hold(&mut desk, &mut app);
    assert!(!app.seen.is_idle);
    third.destroy();
    app.settle(&mut desk);
    let time = becomes_idle_after(&mut desk, &mut app);
    assert!(time > TIMEOUT * 9 / 10, "{time:?}");
}

#[test]
fn two_inhibitors_of_one_surface_count_as_two() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    listen(&mut desk, &mut app);
    let own = app.queue.handle();
    let surface = app.compositor.create_surface(&own, ());
    let manager: ZwpIdleInhibitManagerV1 = bind(&app);
    let one = manager.create_inhibitor(&surface, &own, ());
    let two = manager.create_inhibitor(&surface, &own, ());
    app.settle(&mut desk);
    one.destroy();
    wait(&mut desk, &mut app, 2 * TIMEOUT);
    assert!(!app.seen.is_idle);
    two.destroy();
    app.settle(&mut desk);
    becomes_idle_after(&mut desk, &mut app);
}

#[test]
fn an_inhibitor_ends_with_its_program_or_surface() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let mut other = App::new(&mut desk);
    listen(&mut desk, &mut app);
    hold(&mut desk, &mut other);
    wait(&mut desk, &mut app, 2 * TIMEOUT);
    assert!(!app.seen.is_idle);
    drop(other);
    let time = becomes_idle_after(&mut desk, &mut app);
    assert!(time > TIMEOUT * 9 / 10, "{time:?}");

    let own = app.queue.handle();
    let surface = app.compositor.create_surface(&own, ());
    let manager: ZwpIdleInhibitManagerV1 = bind(&app);
    let inhibitor = manager.create_inhibitor(&surface, &own, ());
    app.settle(&mut desk);
    assert!(!app.seen.is_idle);
    surface.destroy();
    app.settle(&mut desk);
    becomes_idle_after(&mut desk, &mut app);
    inhibitor.destroy();
    app.settle(&mut desk);
    assert!(app.seen.is_idle);
}

impl Dispatch<ExtIdleNotificationV1, ()> for Seen {
    fn event(
        seen: &mut Self,
        _: &ExtIdleNotificationV1,
        event: ext_idle_notification_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            ext_idle_notification_v1::Event::Idled => seen.is_idle = true,
            ext_idle_notification_v1::Event::Resumed => seen.is_idle = false,
            _ => {}
        }
    }
}

delegate_noop!(Seen: ignore ExtIdleNotifierV1);
delegate_noop!(Seen: ignore ZwpIdleInhibitManagerV1);
delegate_noop!(Seen: ignore ZwpIdleInhibitorV1);
