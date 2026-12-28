use crate::client::{App, Desk, inside};
use smithay::utils::{Physical, Size};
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
