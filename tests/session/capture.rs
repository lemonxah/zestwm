use crate::client::{App, Copied, Desk, inside};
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
