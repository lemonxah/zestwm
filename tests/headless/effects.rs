use crate::session::{Picture, Session, until};
use crate::window::Window;
use crate::{ORANGE, PLAIN, TEAL};
use serde_json::Value;
use std::time::{Duration, Instant};

const SCREEN: &str = "HEADLESS-1";
const MOVING: &str =
    "[animations]\nenabled = true\nwindows = \"none\"\nmovement = false\nworkspaces = \"none\"\n";
const FRAME: [usize; 4] = [250, 150, 400, 300];

fn start(more: &str, colours: &[[u8; 3]]) -> Option<(Session, Vec<Window>)> {
    let plain = PLAIN.replace("[animations]\nenabled = false\n", "");
    let session = Session::start(&["900x600"], &format!("{plain}{more}"))?;
    let mut windows: Vec<Window> = colours
        .iter()
        .map(|colour| Window::open(&session.folder, &session.display, *colour))
        .collect();
    windows.iter_mut().for_each(Window::settle);
    Some((session, windows))
}

fn place(session: &Session, id: u64) -> [i64; 4] {
    let all = session.ask("clients");
    let mut all = all.as_array().unwrap().iter();
    let own = all.find(|one| one["id"] == id).unwrap();
    ["x", "y", "width", "height"].map(|name| own[name].as_i64().unwrap())
}

fn put(session: &Session, windows: &mut [Window], id: u64, [x, y, wide, high]: [usize; 4]) {
    session.ask(&format!("dispatch resize {id} {wide} {high}"));
    session.ask(&format!("dispatch move {id} {x} {y}"));
    until("the size of the window", || {
        windows.iter_mut().for_each(Window::settle);
        (session.picture(SCREEN).at(x + wide - 2, y + high - 2) != [0, 0, 0]).then_some(())
    });
}

fn half([red, green, blue]: [u8; 3]) -> [u8; 3] {
    [red / 2, green / 2, blue / 2]
}

fn is_near(one: [u8; 3], other: [u8; 3]) -> bool {
    let mut both = one.iter().zip(other);
    both.all(|(one, other)| one.abs_diff(other) <= 2)
}

#[test]
fn windows_without_focus_are_dimmed() {
    let still = "[animations]\nenabled = false\n[dim]\nenabled = true\nstrength = 50\n";
    let Some((session, mut windows)) = start(still, &[ORANGE, TEAL]) else {
        return;
    };
    let mut shows = |what: &str, left: [u8; 3], right: [u8; 3]| {
        until(what, || {
            windows.iter_mut().for_each(Window::settle);
            let picture = session.picture(SCREEN);
            (is_near(picture.at(200, 300), left) && is_near(picture.at(700, 300), right))
                .then_some(())
        });
    };
    shows("a dimmed window", half(ORANGE), TEAL);
    session.ask("dispatch focus 1");
    shows("the other window is dimmed", ORANGE, half(TEAL));
    session.ask("keyword dim.enabled false");
    shows("no window is dimmed", ORANGE, TEAL);
}

#[test]
fn particles_are_beside_and_below_the_window_with_focus() {
    let more = format!(
        "{MOVING}[particles]\nenabled = true\nkind = \"snow\"\namount = 200\ncolour = \"#ff00ff\"\n[workspaces]\n1 = \"stacked\"\n"
    );
    let Some((session, mut windows)) = start(&more, &[ORANGE]) else {
        return;
    };
    put(&session, &mut windows, 1, FRAME);
    let [x, y, wide, high] = FRAME;
    let first = session.picture(SCREEN);
    let ground = first.at(5, 5);
    let is_free =
        |picture: &Picture, across: std::ops::Range<usize>, down: std::ops::Range<usize>| {
            let mut all = down.flat_map(|y| across.clone().map(move |x| (x, y)));
            all.all(|(x, y)| picture.at(x, y) == ground)
        };
    let started = Instant::now();
    let mut seen = [false; 3];
    until("particles on all three sides", || {
        let picture = session.picture(SCREEN);
        if started.elapsed() > Duration::from_secs(1) {
            assert!(is_free(&picture, 0..900, 0..y), "above the window");
        }
        let mut inside = (y..y + high).flat_map(|y| (x..x + wide).map(move |x| (x, y)));
        assert!(inside.all(|(x, y)| picture.at(x, y) == first.at(x, y)));
        seen[0] |= !is_free(&picture, x - 40..x, y..y + high);
        seen[1] |= !is_free(&picture, x + wide..x + wide + 40, y..y + high);
        seen[2] |= !is_free(&picture, x..x + wide, y + high..600);
        (seen == [true; 3] && started.elapsed() > Duration::from_millis(1500)).then_some(())
    });
    session.ask("keyword animations.enabled false");
    until("a free screen", || {
        let picture = session.picture(SCREEN);
        (is_free(&picture, 0..x, 0..600) && is_free(&picture, 0..900, y + high..600)).then_some(())
    });
    let before = session.time();
    std::thread::sleep(Duration::from_millis(700));
    assert!(session.time() - before <= 3, "it draws without a reason");
}

#[test]
fn covering_windows_make_way_and_keep_their_places() {
    let more = format!("{MOVING}speed = 20\n[workspaces]\n1 = \"stacked\"\n");
    let Some((session, mut windows)) = start(&more, &[ORANGE, TEAL]) else {
        return;
    };
    put(&session, &mut windows, 1, [100, 100, 400, 300]);
    put(&session, &mut windows, 2, [300, 150, 400, 300]);
    let ground = session.picture(SCREEN).at(5, 5);
    let (common, own, beyond) = ((400, 250), (600, 250), (760, 250));
    let colours = |picture: &Picture| [common, own, beyond].map(|(x, y)| picture.at(x, y));
    assert_eq!(colours(&session.picture(SCREEN)), [TEAL, TEAL, ground]);
    session.ask("input point 50 550");
    session.ask("dispatch focus 1");
    let still = place(&session, 2);
    until("the other window is on its way", || {
        let now = colours(&session.picture(SCREEN));
        assert_eq!(place(&session, 2), still);
        (now[2] == TEAL).then_some(())
    });
    until("the chosen window is free", || {
        let picture = session.picture(SCREEN);
        (colours(&picture) == [ORANGE, TEAL, TEAL] && picture.at(498, 250) == ORANGE).then_some(())
    });
    session.ask("input point 600 420");
    session.ask("input press left");
    session.ask("input release left");
    let focused = |session: &Session| session.ask("activewindow")["id"].clone();
    assert_eq!(focused(&session), Value::from(2));
    session.ask("dispatch focus 1");
    until("the other window is behind", || {
        (colours(&session.picture(SCREEN)) == [ORANGE, TEAL, ground]).then_some(())
    });
    assert_eq!(place(&session, 2), still);
    session.ask("keyword animations.dodge false");
    session.ask("dispatch focus 2");
    assert_eq!(colours(&session.picture(SCREEN)), [TEAL, TEAL, ground]);
}
