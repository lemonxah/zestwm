mod capture;
mod drawing;
mod dressing;
mod drops;
mod effects;
mod menus;
mod modes;
mod names;
mod pointers;
mod previews;
mod recording;
mod restart;
mod session;
mod sheets;
mod shortcuts;
mod window;
mod x11;

use session::{Session, until};
use window::Window;

const PLAIN: &str = "[windows]\nborder = 0\nouter-gap = 0\nrounding = 0\nopacity = 100\ninactive-opacity = 100\n[shadow]\nenabled = false\n[animations]\nenabled = false\n";
const ORANGE: [u8; 3] = [230, 120, 20];
const TEAL: [u8; 3] = [10, 150, 140];
const MOST_GROWTH: u64 = 80 * 1024;

#[test]
fn screens_are_drawn_and_the_session_ends() {
    let Some(mut session) = Session::start(&["800x600", "1280x720@120"], "") else {
        return;
    };
    let screens = session.ask("monitors");
    assert_eq!(screens.as_array().unwrap().len(), 2);
    let sizes = ["HEADLESS-1", "HEADLESS-2"].map(|screen| {
        let picture = session.picture(screen);
        (picture.width, picture.height)
    });
    assert_eq!(sizes, [(800, 600), (1280, 720)]);
    session.ask("dispatch exit");
    assert!(session.ends(), "{}", session.messages());
}

#[test]
fn windows_are_drawn_and_take_keys() {
    let Some(session) = Session::start(&["800x600"], PLAIN) else {
        return;
    };
    let mut first = Window::open(&session.folder, &session.display, ORANGE);
    until("the first window", || {
        (session.picture("HEADLESS-1").at(200, 150) == ORANGE).then_some(())
    });
    let mut second = Window::open(&session.folder, &session.display, TEAL);
    first.settle();
    let picture = until("two windows", || {
        let picture = session.picture("HEADLESS-1");
        (picture.at(600, 150) == TEAL).then_some(picture)
    });
    assert_eq!(picture.at(200, 150), ORANGE);
    session.ask("input type a");
    second.settle();
    assert_eq!(second.seen.keys, [(30, true), (30, false)]);
    first.settle();
    assert!(first.seen.keys.is_empty());
    second.close();
    first.settle();
    until("one window", || {
        first.settle();
        (session.picture("HEADLESS-1").at(600, 150) == ORANGE).then_some(())
    });
}

#[test]
fn the_border_has_a_gradient_and_the_window_glows() {
    let look = "[windows]\nborder = 20\nouter-gap = 40\nrounding = 0\nactive = \"#ff0000\"\n[gradient]\nenabled = true\nmiddle = \"#00ff00\"\nend = \"#0000ff\"\nangle = 0\n[shadow]\nenabled = false\n[animations]\nenabled = false\n[glow]\nenabled = true\nrange = 30\nfalloff = 1\nopacity = 100\ncolour = \"#ffffff\"\n";
    let Some(session) = Session::start(&["800x600"], look) else {
        return;
    };
    let empty = session.picture("HEADLESS-1").at(30, 300);
    let _window = Window::open(&session.folder, &session.display, TEAL);
    let picture = until("the window", || {
        let picture = session.picture("HEADLESS-1");
        (picture.at(200, 150) == TEAL).then_some(picture)
    });
    let is_mostly = |[x, y]: [usize; 2], wanted: usize| {
        let shown = picture.at(x, y);
        assert!(shown[wanted] > 215, "{shown:?} at {x}, {y}");
        assert!(
            shown.iter().filter(|part| **part > 128).count() == 1,
            "{shown:?}"
        );
    };
    is_mostly([50, 200], 0);
    is_mostly([400, 50], 1);
    is_mostly([750, 200], 2);
    assert!(picture.at(35, 300)[0] > 180 && picture.at(35, 300)[0] > empty[0]);
    assert!(picture.at(20, 300)[0] < picture.at(35, 300)[0]);
    assert_eq!(picture.at(5, 5), session.picture("HEADLESS-1").at(790, 590));
}

#[test]
fn tabs_have_marks_above_the_window() {
    let look = PLAIN.replace(
        "outer-gap = 0",
        "outer-gap = 20\nactive = \"#ff0000\"\ninactive = \"#0000ff\"",
    );
    let look = format!("{look}[bars]\ntabs = false\n");
    let Some(session) = Session::start(&["800x600"], &look) else {
        return;
    };
    let mut first = Window::open(&session.folder, &session.display, ORANGE);
    let mut second = Window::open(&session.folder, &session.display, TEAL);
    session.ask("dispatch turn-tab");
    let picture = until("the tab", || {
        second.settle();
        let picture = session.picture("HEADLESS-1");
        (picture.at(200, 150) == TEAL && picture.at(600, 150) == TEAL).then_some(picture)
    });
    assert_eq!(picture.at(385, 14), [0, 0, 255]);
    assert_eq!(picture.at(415, 14), [255, 0, 0]);
    session.ask("dispatch next-tab");
    let picture = until("the other tab", || {
        first.settle();
        let picture = session.picture("HEADLESS-1");
        (picture.at(200, 150) == ORANGE).then_some(picture)
    });
    assert_eq!(picture.at(385, 14), [255, 0, 0]);
}

#[test]
fn memory_stays_small_after_work() {
    let Some(session) = Session::start(&["1920x1080", "2560x1440", "1920x1080"], "") else {
        return;
    };
    session.ask("monitors");
    let before = session.settled("RssAnon:");
    for _ in 0..4 {
        let mut windows: Vec<Window> = (0..6)
            .map(|_| Window::open(&session.folder, &session.display, TEAL))
            .collect();
        for window in &mut windows {
            window.settle();
        }
        session.picture("HEADLESS-2");
        windows.into_iter().for_each(Window::close);
    }
    let after = session.settled("RssAnon:");
    assert!(
        after < before + MOST_GROWTH,
        "{before} kB before the work, {after} kB after it"
    );
}
