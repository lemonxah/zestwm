use crate::session::{Session, until};
use crate::window::Window;
use crate::{ORANGE, PLAIN, TEAL};

const MENU: [u8; 3] = [90, 40, 160];
const PLACES: [usize; 4] = [380, 400, 420, 600];

fn a_menu_above_the_next_window_takes_clicks(follows: bool) {
    let own = format!("[windows]\nfocus-follows-mouse = {follows}\n");
    let config = PLAIN.replace("[windows]\n", &own);
    let Some(session) = Session::start(&["800x600"], &config) else {
        return;
    };
    let focused = || session.ask("activewindow")["class"].clone();
    let mut left = Window::open_as(&session.folder, &session.display, ORANGE, "left");
    let mut right = Window::open_as(&session.folder, &session.display, TEAL, "right");
    left.settle();
    session.ask("input point 100 300");
    session.ask("input click left");
    until("focus on the left window", || {
        left.settle();
        (focused() == "left").then_some(())
    });
    let menu = left.open_menu((300, 100), (400, 200), MENU);
    until("the menu", || {
        (session.picture("HEADLESS-1").at(600, 200) == MENU).then_some(())
    });
    left.seen.clicked.clear();
    for (count, x) in PLACES.into_iter().enumerate() {
        session.ask(&format!("input point {x} 200"));
        session.ask("input click left");
        left.settle();
        right.settle();
        assert_eq!(focused(), "left", "after a click at {x}");
        assert_eq!(left.seen.clicked, vec![menu.clone(); count + 1], "at {x}");
        assert!(right.seen.clicked.is_empty(), "at {x}");
    }
    session.ask("input point 600 500");
    session.ask("input click left");
    until("focus on the right window", || {
        right.settle();
        (focused() == "right" && right.seen.clicked.len() == 1).then_some(())
    });
}

#[test]
fn a_menu_above_the_next_window_takes_clicks_when_focus_follows_clicks() {
    a_menu_above_the_next_window_takes_clicks(false);
}

#[test]
fn a_menu_above_the_next_window_takes_clicks_when_focus_follows_the_pointer() {
    a_menu_above_the_next_window_takes_clicks(true);
}
