use crate::client::{App, Copied, Desk, ask, inside};
use serde_json::{Value, json};
use smithay::utils::{Physical, Size};
use std::ffi::OsStr;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;
use wayland_client::protocol::wl_shm::Format;
use wayland_protocols::ext::image_copy_capture::v1::client::ext_image_copy_capture_frame_v1::FailureReason;

#[test]
fn windows_are_listed_with_their_names_until_they_close() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let opened = app.introduce(&mut desk, |toplevel| {
        toplevel.set_title("first".into());
        toplevel.set_app_id("notes".into());
    });
    assert!(app.seen.listed.is_empty());
    app.redraw(&mut desk, &opened);
    assert_eq!(app.seen.listed.len(), 1);
    assert_eq!(app.seen.listed[0].app, "notes");
    opened.toplevel.set_title("second".into());
    app.settle(&mut desk);
    assert_eq!(app.seen.listed[0].title, "second");
    opened.toplevel.destroy();
    opened.role.destroy();
    opened.surface.destroy();
    app.settle(&mut desk);
    assert!(app.seen.listed[0].is_closed);
}

#[test]
fn a_capture_of_a_screen_follows_its_size() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let output = app.seen.outputs[0].1.clone();
    let own = app.queue.handle();
    let source = app.monitor_sources.create_source(&output, &own, ());
    let session = app.capture(&mut desk, &source);
    assert_eq!(app.seen.capture.size, (1000, 800));
    assert!(app.seen.capture.formats.contains(&Format::Xrgb8888));
    let size: Size<i32, Physical> = (900, 700).into();
    desk.state.resize(size, 1.0);
    app.take(&mut desk, &session, (1000, 800));
    assert_eq!(
        app.seen.capture.failed,
        Some(FailureReason::BufferConstraints)
    );
    assert_eq!(app.seen.capture.size, (900, 700));
    assert!(!app.seen.capture.is_stopped);
}

#[test]
fn a_capture_of_a_window_waits_while_locked_and_ends_with_the_window() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (opened, window) = app.open(&mut desk);
    let handle = app.seen.listed[0].handle.clone().unwrap();
    let own = app.queue.handle();
    let source = app.window_sources.create_source(&handle, &own, ());
    let session = app.capture(&mut desk, &source);
    let size = inside(desk.area(&window));
    let told = app.seen.capture.size;
    assert_eq!((told.0.cast_signed(), told.1.cast_signed()), size);
    app.lock(&mut desk);
    app.take(&mut desk, &session, size);
    assert_eq!(app.seen.capture.failed, None);
    assert!(!app.seen.capture.is_ready);
    opened.toplevel.destroy();
    opened.role.destroy();
    opened.surface.destroy();
    app.settle(&mut desk);
    app.settle(&mut desk);
    assert!(app.seen.capture.is_stopped);
    assert_eq!(app.seen.capture.failed, Some(FailureReason::Stopped));
}

#[test]
fn a_copy_of_a_screen_has_the_size_of_the_screen() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let output = app.seen.outputs[0].1.clone();
    let own = app.queue.handle();
    let frame = app.copies.capture_output(0, &output, &own, ());
    app.settle(&mut desk);
    assert_eq!(
        app.seen.copy.shared,
        Some((Format::Xrgb8888, 1000, 800, 4000))
    );
    assert!(app.seen.copy.is_whole && !app.seen.copy.is_failed);
    desk.state.resize((900, 700).into(), 1.0);
    frame.copy(&app.buffer((1000, 800)));
    app.settle(&mut desk);
    assert!(app.seen.copy.is_failed && !app.seen.copy.is_ready);
    app.seen.copy = Copied::default();
    app.copies.capture_output(0, &output, &own, ());
    app.settle(&mut desk);
    assert_eq!(
        app.seen.copy.shared,
        Some((Format::Xrgb8888, 900, 700, 3600))
    );
}

#[test]
fn a_copy_of_a_region_stays_on_the_screen() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let output = app.seen.outputs[0].1.clone();
    let mut region = |x, y, width, height| {
        app.seen.copy = Copied::default();
        let own = app.queue.handle();
        app.copies
            .capture_output_region(0, &output, x, y, width, height, &own, ());
        app.settle(&mut desk);
        let copy = &app.seen.copy;
        let size = copy.shared.map(|(_, width, height, _)| (width, height));
        (size, copy.is_failed)
    };
    assert_eq!(region(100, 50, 200, 80), (Some((200, 80)), false));
    assert_eq!(region(-50, 700, 200, 300), (Some((150, 100)), false));
    assert_eq!(region(1000, 0, 10, 10), (None, true));
    assert_eq!(region(10, 10, -5, 10), (None, true));
}

#[test]
fn a_copy_into_a_buffer_of_another_size_is_an_error() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let output = app.seen.outputs[0].1.clone();
    let own = app.queue.handle();
    let frame = app.copies.capture_output(0, &output, &own, ());
    app.settle(&mut desk);
    frame.copy(&app.buffer((640, 480)));
    app.connection.flush().unwrap();
    desk.turn();
    if let Some(guard) = app.connection.prepare_read() {
        let _ = guard.read();
    }
    let _ = app.queue.dispatch_pending(&mut app.seen);
    let error = app.connection.protocol_error().unwrap();
    assert_eq!(error.object_interface, "zwlr_screencopy_frame_v1");
    assert_eq!(error.code, 1);
}

struct Listener {
    folder: std::path::PathBuf,
    stream: UnixStream,
}

impl Listener {
    fn new(desk: &mut Desk, name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("zestwm-{name}-{}", std::process::id()));
        desk.state
            .offer_control(&folder, OsStr::new("wayland-8"))
            .unwrap();
        let mut stream = UnixStream::connect(folder.join("wayland-8.sock")).unwrap();
        stream.set_nonblocking(true).unwrap();
        stream.write_all(b"[\"events\"]\n").unwrap();
        for _ in 0..4 {
            desk.turn();
        }
        let mut own = Self { folder, stream };
        assert_eq!(own.heard(), [json!({"ok": null})]);
        own
    }

    fn heard(&mut self) -> Vec<Value> {
        let mut said = String::new();
        if let Err(error) = self.stream.read_to_string(&mut said) {
            assert_eq!(error.kind(), ErrorKind::WouldBlock);
        }
        said.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn heard_of(&mut self, name: &str) -> Vec<Value> {
        let mut heard = self.heard();
        heard.retain(|event| event["event"] == name);
        heard
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn copy(desk: &mut Desk, app: &mut App) {
    let output = app.output("nested");
    let own = app.queue.handle();
    let frame = app.copies.capture_output(0, &output, &own, ());
    frame.copy(&app.buffer((1000, 800)));
    app.settle(desk);
    frame.destroy();
    app.settle(desk);
}

#[test]
fn a_capture_is_told_from_its_second_picture_to_its_end() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (_, window) = app.open(&mut desk);
    let mut listener = Listener::new(&mut desk, "session");
    let handle = app.seen.listed[0].handle.clone().unwrap();
    let own = app.queue.handle();
    let source = app.window_sources.create_source(&handle, &own, ());
    let session = app.capture(&mut desk, &source);
    let size = inside(desk.area(&window));
    app.take(&mut desk, &session, size).destroy();
    assert_eq!(ask(&mut desk, "captures").unwrap(), json!([]));
    app.take(&mut desk, &session, size).destroy();
    let known = ask(&mut desk, "captures").unwrap();
    let id = ask(&mut desk, "clients").unwrap()[0]["id"].clone();
    let own = json!([{"id": 1, "monitor": null, "window": id, "pid": std::process::id()}]);
    assert_eq!(known, own);
    app.take(&mut desk, &session, size).destroy();
    let heard: Vec<Value> = listener.heard();
    assert_eq!(
        heard,
        [json!({"event": "capture-started", "capture": known[0]})]
    );
    session.destroy();
    app.settle(&mut desk);
    assert_eq!(
        listener.heard(),
        [json!({"event": "capture-stopped", "capture": known[0]})]
    );
    assert_eq!(ask(&mut desk, "captures").unwrap(), json!([]));
}

#[test]
fn copies_are_one_capture_while_they_follow_each_other() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let mut listener = Listener::new(&mut desk, "copies");
    copy(&mut desk, &mut app);
    assert_eq!(listener.heard_of("capture-started").len(), 0);
    for _ in 0..5 {
        copy(&mut desk, &mut app);
    }
    let started = listener.heard();
    assert_eq!(started.len(), 1);
    assert_eq!(started[0]["event"], "capture-started");
    assert_eq!(started[0]["capture"]["monitor"], "nested");
    assert_eq!(started[0]["capture"]["window"], Value::Null);
    std::thread::sleep(Duration::from_millis(2100));
    app.settle(&mut desk);
    let stopped = listener.heard();
    assert_eq!(stopped.len(), 1);
    assert_eq!(stopped[0]["event"], "capture-stopped");
    assert_eq!(stopped[0]["capture"], started[0]["capture"]);

    let mut other = App::new(&mut desk);
    copy(&mut desk, &mut other);
    copy(&mut desk, &mut other);
    assert_eq!(listener.heard_of("capture-started").len(), 1);
    drop(other);
    app.settle(&mut desk);
    assert_eq!(listener.heard_of("capture-stopped").len(), 1);
}

#[test]
fn fullscreen_is_told_for_the_window_and_its_workspace() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (opened, _) = app.open(&mut desk);
    let mut listener = Listener::new(&mut desk, "fullscreen");
    for is_fullscreen in [true, false] {
        if is_fullscreen {
            opened.toplevel.set_fullscreen(None);
        } else {
            opened.toplevel.unset_fullscreen();
        }
        app.settle(&mut desk);
        let heard = listener.heard();
        let of = |name: &str| heard.iter().find(|event| event["event"] == name).unwrap();
        assert_eq!(of("monitors")["workspaces"][0]["fullscreen"], is_fullscreen);
        assert_eq!(of("changed")["window"]["fullscreen"], is_fullscreen);
        let changes = of("changed")["changes"].as_array().unwrap();
        assert!(changes.contains(&"fullscreen".into()));
    }
}
