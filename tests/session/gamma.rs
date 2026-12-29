use crate::client::{App, Desk, Seen, ask};
use rustix::fs::{MemfdFlags, memfd_create};
use smithay::output::Mode;
use smithay::utils::Rectangle;
use std::fs::File;
use std::io::Write;
use std::os::fd::AsFd;
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, delegate_noop};
use wayland_protocols_wlr::gamma_control::v1::client::zwlr_gamma_control_manager_v1::ZwlrGammaControlManagerV1;
use wayland_protocols_wlr::gamma_control::v1::client::zwlr_gamma_control_v1::{
    self, Error, ZwlrGammaControlV1,
};
use zestwm::monitors::Shown;

fn manager(app: &App) -> ZwlrGammaControlManagerV1 {
    let own = app.queue.handle();
    let registry: WlRegistry = app.connection.display().get_registry(&own, ());
    let wanted = ZwlrGammaControlManagerV1::interface().name;
    let mut globals = app.seen.globals.iter();
    let (name, _, version) = globals
        .find(|(_, interface, _)| interface == wanted)
        .unwrap();
    assert_eq!(*version, 1);
    registry.bind(*name, 1, &own, ())
}

fn control(desk: &mut Desk, app: &mut App, monitor: &str) -> (ZwlrGammaControlV1, usize) {
    let id = app.seen.gammas.len();
    app.seen.gammas.push((None, false));
    let own = app.queue.handle();
    let output = app.output(monitor);
    let control = manager(app).get_gamma_control(&output, &own, id);
    app.settle(desk);
    (control, id)
}

fn file(count: usize) -> File {
    let mut file = File::from(memfd_create("ramp", MemfdFlags::CLOEXEC).unwrap());
    file.write_all(&vec![0x7f; count * 2]).unwrap();
    file
}

fn dim(desk: &mut Desk, app: &mut App, control: &ZwlrGammaControlV1, id: usize) {
    let size = app.seen.gammas[id].0.unwrap() as usize;
    control.set_gamma(file(3 * size).as_fd());
    app.settle(desk);
}

fn way(desk: &mut Desk, monitor: &str) -> Option<String> {
    let monitors = ask(desk, "monitors").unwrap();
    let mut monitors = monitors.as_array().unwrap().iter();
    let monitor = monitors.find(|known| known["name"] == monitor).unwrap();
    monitor["gamma"].as_str().map(str::to_owned)
}

fn shown(name: &str, x: i32, size: (i32, i32)) -> Shown {
    let mode = Mode {
        size: size.into(),
        refresh: 60_000,
    };
    Shown::plain(name, mode, 1.0, Rectangle::new((x, 0).into(), size.into()))
}

#[test]
fn one_program_at_a_time_sets_the_ramp_of_a_screen() {
    let mut desk = Desk::new();
    let (mut one, mut other) = (App::new(&mut desk), App::new(&mut desk));
    let (first, id) = control(&mut desk, &mut one, "nested");
    assert_eq!(one.seen.gammas[id], (Some(1024), false));
    assert_eq!(way(&mut desk, "nested"), None);
    dim(&mut desk, &mut one, &first, id);
    assert_eq!(way(&mut desk, "nested").as_deref(), Some("drawn"));

    let (second, id) = control(&mut desk, &mut other, "nested");
    assert_eq!(other.seen.gammas[id], (None, true));
    second.set_gamma(file(3 * 1024).as_fd());
    second.destroy();
    let (_, id) = control(&mut desk, &mut one, "nested");
    assert_eq!(one.seen.gammas[id], (None, true));
    assert_eq!(way(&mut desk, "nested").as_deref(), Some("drawn"));

    first.destroy();
    one.settle(&mut desk);
    assert_eq!(way(&mut desk, "nested"), None);
    let (third, id) = control(&mut desk, &mut other, "nested");
    assert_eq!(other.seen.gammas[id], (Some(1024), false));
    dim(&mut desk, &mut other, &third, id);
    assert_eq!(way(&mut desk, "nested").as_deref(), Some("drawn"));
    drop((other, third));
    desk.turn();
    desk.turn();
    assert_eq!(way(&mut desk, "nested"), None);
}

#[test]
fn a_ramp_stays_until_its_screen_is_gone() {
    let mut desk = Desk::new();
    let both = |width: i32| {
        vec![
            shown("one", 0, (width, 600)),
            shown("two", width, (800, 600)),
        ]
    };
    desk.state.set_monitors(both(800));
    let mut app = App::new(&mut desk);
    let (one, first) = control(&mut desk, &mut app, "one");
    let (two, second) = control(&mut desk, &mut app, "two");
    dim(&mut desk, &mut app, &one, first);
    dim(&mut desk, &mut app, &two, second);
    desk.state.set_monitors(both(1000));
    ask(&mut desk, "dispatch screens off").unwrap();
    app.settle(&mut desk);
    ask(&mut desk, "dispatch screens on").unwrap();
    app.settle(&mut desk);
    assert_eq!(way(&mut desk, "one").as_deref(), Some("drawn"));
    assert_eq!(way(&mut desk, "two").as_deref(), Some("drawn"));

    desk.state.set_monitors(vec![shown("two", 0, (800, 600))]);
    app.settle(&mut desk);
    assert!(app.seen.gammas[first].1 && !app.seen.gammas[second].1);
    one.set_gamma(file(1).as_fd());
    desk.state.set_monitors(both(800));
    app.settle(&mut desk);
    assert_eq!(way(&mut desk, "one"), None);
    assert_eq!(way(&mut desk, "two").as_deref(), Some("drawn"));
}

#[test]
fn a_file_that_does_not_fit_is_an_error() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (pipe, _other) = std::io::pipe().unwrap();
    let (control_of_pipe, id) = control(&mut desk, &mut app, "nested");
    control_of_pipe.set_gamma(pipe.as_fd());
    app.settle(&mut desk);
    assert!(app.seen.gammas[id].1);

    let (control, _) = control(&mut desk, &mut app, "nested");
    control.set_gamma(file(3 * 1024 - 1).as_fd());
    app.connection.flush().unwrap();
    desk.turn();
    if let Some(guard) = app.connection.prepare_read() {
        let _ = guard.read();
    }
    let _ = app.queue.dispatch_pending(&mut app.seen);
    let error = app.connection.protocol_error().unwrap();
    assert_eq!(error.object_interface, "zwlr_gamma_control_v1");
    assert_eq!(error.code, u32::from(Error::InvalidGamma));
}

impl Dispatch<ZwlrGammaControlV1, usize> for Seen {
    fn event(
        seen: &mut Self,
        _: &ZwlrGammaControlV1,
        event: zwlr_gamma_control_v1::Event,
        id: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_gamma_control_v1::Event::GammaSize { size } => {
                seen.gammas[*id].0 = Some(size);
            }
            zwlr_gamma_control_v1::Event::Failed => seen.gammas[*id].1 = true,
            _ => {}
        }
    }
}

delegate_noop!(Seen: ignore ZwlrGammaControlManagerV1);
