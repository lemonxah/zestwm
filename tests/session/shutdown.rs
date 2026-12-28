use crate::client::{App, Desk, ask};
use std::time::Duration;

#[test]
fn a_shutdown_waits_for_all_windows_and_ends_the_session() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (first, _) = app.open(&mut desk);
    let (second, window) = app.open(&mut desk);
    ask(&mut desk, "shutdown").unwrap();
    app.settle(&mut desk);
    assert_eq!(app.seen.asked_to_close, [first.id, second.id]);
    first.close();
    app.settle(&mut desk);
    assert!(desk.runs_for(Duration::from_millis(400)));
    assert!(desk.state.is_shutting_down());
    assert!(desk.is_visible(&window));
    second.close();
    app.settle(&mut desk);
    assert!(!desk.runs_for(Duration::from_secs(10)));
}

#[test]
fn a_window_that_stays_open_is_shown() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (opened, window) = app.open(&mut desk);
    desk.state.go_to_space(2);
    assert!(!desk.is_visible(&window));
    ask(&mut desk, "shutdown").unwrap();
    assert!(desk.runs_for(Duration::from_millis(600)));
    assert!(!desk.is_visible(&window));
    assert!(desk.runs_for(Duration::from_millis(1000)));
    assert!(desk.is_visible(&window));
    assert_eq!(desk.focused(), window);
    app.settle(&mut desk);
    assert_eq!(app.seen.asked_to_close, [opened.id]);
}

#[test]
fn a_shutdown_is_cancelled_and_started_again() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (opened, _) = app.open(&mut desk);
    assert!(ask(&mut desk, "shutdown cancel").is_err());
    for wrong in ["shutdown now", "shutdown then", "shutdown cancel now"] {
        assert!(ask(&mut desk, wrong).is_err(), "{wrong}");
    }
    assert!(!desk.state.is_shutting_down());
    ask(&mut desk, "shutdown then true").unwrap();
    ask(&mut desk, "shutdown cancel").unwrap();
    assert!(!desk.state.is_shutting_down());
    ask(&mut desk, "shutdown").unwrap();
    ask(&mut desk, "shutdown").unwrap();
    app.settle(&mut desk);
    assert_eq!(app.seen.asked_to_close, [opened.id; 3]);
    ask(&mut desk, "shutdown cancel").unwrap();
    opened.close();
    app.settle(&mut desk);
    assert!(desk.runs_for(Duration::from_millis(400)));
}
