use crate::session::{Session, until};
use crate::window::Window;
use crate::{ORANGE, PLAIN, TEAL};
use serde_json::Value;

const RED: [u8; 3] = [200, 20, 20];
const BARS: &str =
    "[theme]\nname = \"flat\"\n[bars]\nheight = 30\nactive = \"#00ff00\"\ninactive = \"#0000ff\"\n";

fn start(screens: &[&str], more: &str) -> Option<Session> {
    let look = PLAIN.replace("outer-gap = 0", "outer-gap = 0\ngap = 0");
    Session::start(screens, &format!("{look}{BARS}{more}"))
}

fn open(session: &Session, colours: &[[u8; 3]]) -> Vec<Window> {
    let mut windows = Vec::new();
    for colour in colours {
        let mut window = Window::open(&session.folder, &session.display, *colour);
        window.wants_bar();
        windows.push(window);
    }
    settle(&mut windows);
    windows
}

fn settle(windows: &mut [Window]) {
    windows.iter_mut().for_each(Window::settle);
}

fn client(session: &Session, id: u64) -> Value {
    let all = session.ask("clients");
    let mut all = all.as_array().unwrap().iter();
    all.find(|one| one["id"] == id).cloned().unwrap()
}

fn area(session: &Session, id: u64) -> [i64; 4] {
    let own = client(session, id);
    ["x", "y", "width", "height"].map(|name| own[name].as_i64().unwrap())
}

fn focused(session: &Session) -> u64 {
    session.ask("activewindow")["id"].as_u64().unwrap()
}

fn is(session: &Session, id: u64, name: &str) -> bool {
    client(session, id)[name] == true
}

fn mode(session: &Session, number: usize) -> (String, String) {
    let all = session.ask("workspaces");
    let of = |name: &str| all[number - 1][name].as_str().unwrap().to_owned();
    (of("mode"), of("layout"))
}

#[test]
fn a_tile_comes_in_at_the_near_side_of_the_next_screen() {
    let Some(session) = start(&["800x600", "800x600"], "") else {
        return;
    };
    let _windows = open(&session, &[ORANGE]);
    session.ask("dispatch move-to-workspace 2 1");
    let _others = open(&session, &[TEAL]);
    session.ask("dispatch focus-monitor HEADLESS-1");
    let _more = open(&session, &[RED]);
    session.ask("dispatch move-to-workspace 1 2");
    session.ask("dispatch focus 3");
    session.ask("dispatch move-to-workspace 1 3");
    let on = |id: u64| client(&session, id)["monitor"].as_str().unwrap().to_owned();
    assert_eq!(
        [on(1), on(2), on(3)],
        ["HEADLESS-2", "HEADLESS-1", "HEADLESS-1"]
    );
    let right = if area(&session, 2)[0] > area(&session, 3)[0] {
        2
    } else {
        3
    };
    session.ask(&format!("dispatch focus {right}"));
    session.ask("dispatch move-right");
    assert_eq!(area(&session, right), [800, 0, 400, 600]);
    assert_eq!(area(&session, 1), [1200, 0, 400, 600]);
    session.ask("dispatch move-right");
    assert_eq!(area(&session, right), [1200, 0, 400, 600]);
    assert_eq!(area(&session, 1), [800, 0, 400, 600]);
    session.ask("dispatch focus 1");
    session.ask("dispatch move-left");
    assert_eq!(on(1), "HEADLESS-1");
    assert_eq!(area(&session, 1), [400, 0, 400, 600]);
}

#[test]
fn the_last_window_key_goes_through_the_tabs() {
    let Some(session) = start(&["900x600"], "") else {
        return;
    };
    let mut windows = open(&session, &[ORANGE, TEAL, RED]);
    session.ask("dispatch layout columns");
    session.ask("dispatch focus 1");
    session.ask("dispatch join-right");
    assert_eq!(client(&session, 1)["tabs"], serde_json::json!([2, 1]));
    session.ask("dispatch focus 3");
    session.ask("dispatch focus 1");
    settle(&mut windows);
    for wanted in [2, 1, 2, 1] {
        session.ask("dispatch last-window");
        assert_eq!(focused(&session), wanted);
        assert!(is(&session, wanted, "visible"));
        assert!(!is(&session, 3 - wanted, "visible"));
    }
    session.ask("dispatch next-window");
    assert_eq!(focused(&session), 3);
    session.ask("dispatch last-window");
    assert_eq!(focused(&session), 1);
    assert_eq!(area(&session, 1)[2..], [450, 600]);
    settle(&mut windows);
    let picture = session.picture("HEADLESS-1");
    let at = |x: usize| picture.at(x, 3);
    assert_eq!([at(5), at(440)], [[0, 0, 255], [0, 255, 0]]);
    assert_eq!(picture.at(200, 300), ORANGE);
    session.ask("dispatch turn-tab");
    assert_eq!(client(&session, 1)["tabs"], serde_json::json!([]));
}

#[test]
fn a_tabbed_workspace_shows_one_window_below_its_tabs() {
    let Some(session) = start(&["900x600"], "[workspaces]\n1 = \"tabbed\"\n") else {
        return;
    };
    let mut windows = open(&session, &[ORANGE, TEAL, RED]);
    assert_eq!(mode(&session, 1).0, "tabbed");
    for id in 1..=3 {
        assert_eq!(area(&session, id), [0, 0, 900, 600]);
        assert_eq!(is(&session, id, "visible"), id == 3);
    }
    assert_eq!(windows[2].seen.size, (900, 570));
    let shows = |windows: &mut [Window], x: usize, colour: [u8; 3]| {
        until("the tab", || {
            settle(windows);
            let picture = session.picture("HEADLESS-1");
            let is_shown = picture.at(200, 400) == colour && picture.at(x, 3) == [0, 255, 0];
            is_shown.then_some(())
        });
    };
    shows(&mut windows, 890, RED);
    session.ask("input point 100 15");
    session.ask("input click left");
    shows(&mut windows, 10, ORANGE);
    assert_eq!(focused(&session), 1);
    session.ask("input scroll 1");
    assert_eq!(focused(&session), 2);
    session.ask("dispatch last-window");
    assert_eq!(focused(&session), 3);
    session.ask("dispatch last-window");
    assert_eq!(focused(&session), 1);
    session.ask("dispatch focus-right");
    assert_eq!(focused(&session), 2);
    session.ask("dispatch move-right");
    session.ask("dispatch last-window");
    assert_eq!(focused(&session), 1);
    session.ask("dispatch turn-tabbed");
    assert_eq!(mode(&session, 1), ("tiled".into(), "split".into()));
    assert!((1..=3).all(|id| is(&session, id, "visible")));
    assert_eq!(area(&session, 1), [0, 0, 450, 600]);
    assert_eq!(area(&session, 2), [450, 300, 450, 300]);
}

#[test]
fn a_stacked_workspace_has_title_bars_that_work() {
    let Some(session) = start(&["1000x700"], "") else {
        return;
    };
    let mut windows = open(&session, &[ORANGE, TEAL]);
    session.ask("dispatch turn-stacked");
    settle(&mut windows);
    assert_eq!(area(&session, 1), [0, 0, 500, 700]);
    assert_eq!(windows[0].seen.size, (500, 670));
    session.ask("dispatch resize 1 400 300");
    session.ask("dispatch move 1 100 100");
    session.ask("dispatch resize 2 400 300");
    session.ask("dispatch move 2 200 200");
    settle(&mut windows);
    assert_eq!(windows[0].seen.size, (400, 270));
    let picture = until("two windows", || {
        settle(&mut windows);
        let picture = session.picture("HEADLESS-1");
        (picture.at(300, 350) == TEAL).then_some(picture)
    });
    assert_eq!(picture.at(110, 103), [0, 0, 255]);
    assert_eq!(picture.at(210, 203), [0, 255, 0]);
    assert_eq!(picture.at(110, 200), ORANGE);
    session.ask("input point 110 200");
    assert_eq!(focused(&session), 1);
    assert_eq!(session.picture("HEADLESS-1").at(300, 350), TEAL);
    session.ask("input click left");
    assert_eq!(session.picture("HEADLESS-1").at(300, 350), ORANGE);
    session.ask("input point 150 115");
    session.ask("input press left");
    session.ask("input point 250 65");
    session.ask("input release left");
    assert_eq!(area(&session, 1), [200, 50, 400, 300]);
    session.ask("input point 555 65");
    session.ask("input click left");
    assert!(is(&session, 1, "maximised"));
    settle(&mut windows);
    assert_eq!(area(&session, 1), [0, 0, 1000, 700]);
    assert_eq!(windows[0].seen.size, (1000, 670));
    session.ask("input point 500 15");
    session.ask("input press left");
    session.ask("input point 500 115");
    session.ask("input release left");
    settle(&mut windows);
    assert!(!is(&session, 1, "maximised"));
    assert_eq!(area(&session, 1), [300, 100, 400, 300]);
    session.ask("input click left");
    session.ask("input click left");
    assert!(is(&session, 1, "maximised"));
    windows[0].ask_large(false);
    assert_eq!(area(&session, 1), [300, 100, 400, 300]);
    session.ask("input point 625 115");
    session.ask("input click left");
    assert!(is(&session, 1, "aside"));
    session.ask("dispatch turn-aside");
    assert!(is(&session, 1, "visible"));
    assert_eq!(area(&session, 1), [300, 100, 400, 300]);
    assert_eq!(client(&session, 1)["floating"], false);
    session.ask("dispatch turn-stacked");
    assert!((1..=2).all(|id| area(&session, id)[2..] == [500, 700]));
    session.ask("dispatch turn-stacked");
    assert_eq!(area(&session, 1), [300, 100, 400, 300]);
    assert_eq!(area(&session, 2), [200, 200, 400, 300]);
}

#[test]
fn a_tile_that_asks_to_be_minimised_hears_that_it_is_shown() {
    let Some(session) = start(&["900x600"], "") else {
        return;
    };
    let mut windows = open(&session, &[ORANGE, TEAL]);
    for way in ["tiled", "tabbed"] {
        session.ask(&format!("dispatch mode {way}"));
        settle(&mut windows);
        for (at, heard) in [(1, &[true][..]), (0, &[true, false])] {
            let id = at as u64 + 1;
            let before = area(&session, id);
            windows[at].seen.active.clear();
            windows[at].ask_small();
            assert_eq!(windows[at].seen.active, heard, "{way}");
            assert!(!is(&session, id, "aside"));
            assert_eq!(area(&session, id), before);
            assert_eq!(focused(&session), 2);
        }
    }
}

#[test]
fn a_minimised_window_goes_back_to_its_workspace_and_place() {
    let Some(session) = start(&["1000x700", "1000x700"], "") else {
        return;
    };
    let mut windows = open(&session, &[ORANGE, TEAL]);
    let number = client(&session, 1)["workspace"].as_u64().unwrap();
    let screen = client(&session, 1)["monitor"].clone();
    let space = |name: &str| {
        let all = session.ask("workspaces");
        let mut all = all.as_array().unwrap().iter();
        all.find(|space| space["id"] == number).unwrap()[name].clone()
    };
    session.ask("dispatch turn-stacked");
    session.ask("dispatch resize 1 400 300");
    session.ask("dispatch move 1 120 90");
    settle(&mut windows);
    let place = area(&session, 1);
    for _ in 0..2 {
        windows[0].ask_small();
        windows[1].ask_small();
        let hidden = client(&session, 1);
        assert_eq!(
            (&hidden["aside"], &hidden["from"]),
            (&true.into(), &number.into())
        );
        assert_eq!(
            (&hidden["workspace"], &hidden["monitor"]),
            (&0.into(), &screen)
        );
        assert_eq!((space("windows"), space("aside")), (0.into(), 2.into()));
        session.ask("dispatch workspace 5");
        session.ask("dispatch focus 1");
        let shown = client(&session, 1);
        assert_eq!(
            (&shown["workspace"], &shown["from"]),
            (&number.into(), &Value::Null)
        );
        assert!(is(&session, 1, "visible") && !is(&session, 1, "floating"));
        assert_eq!((focused(&session), area(&session, 1)), (1, place));
        session.ask("dispatch focus 2");
        assert_eq!((space("windows"), space("aside")), (2.into(), 0.into()));
    }
    windows[0].ask_small();
    session.ask("dispatch focus-monitor HEADLESS-2");
    let screens = session.ask("monitors");
    let mut screens = screens.as_array().unwrap().iter();
    let other = screens.find(|one| one["name"] == "HEADLESS-2").unwrap()["workspace"].clone();
    session.ask("dispatch turn-aside");
    assert_eq!(client(&session, 1)["workspace"], other);
}

#[test]
fn a_workspace_is_made_tiled_with_the_layout_it_had() {
    let Some(session) = start(&["900x600"], "") else {
        return;
    };
    let _windows = open(&session, &[ORANGE, TEAL, RED]);
    session.ask("dispatch layout columns");
    let tiles = [1, 2, 3].map(|id| area(&session, id));
    let columns = ("tiled".to_owned(), "columns".to_owned());
    for before in ["tabbed", "stacked", "tiled"] {
        session.ask(&format!("dispatch mode {before}"));
        assert_eq!(mode(&session, 1).0, before);
        session.ask("input key Super+D");
        assert_eq!(mode(&session, 1), columns, "{before}");
        session.ask("dispatch make-tiled");
        assert_eq!(mode(&session, 1), columns, "{before}, twice");
        assert_eq!([1, 2, 3].map(|id| area(&session, id)), tiles, "{before}");
    }
}

#[test]
fn a_program_with_its_own_title_bar_gets_no_second_one() {
    let more = "[layout]\nmode = \"stacked\"\n[[window]]\napp = \"wanted\"\nbar = true\n";
    let Some(session) = start(&["1000x700"], more) else {
        return;
    };
    let _plain = Window::open(&session.folder, &session.display, ORANGE);
    let mut wanted = Window::open_as(&session.folder, &session.display, TEAL, "wanted");
    wanted.settle();
    assert_eq!(area(&session, 1), [300, 200, 400, 300]);
    let [x, y, width, height] = area(&session, 2);
    assert_eq!([width, height], [400, 330]);
    assert_ne!([x, y], [300, 200]);
}

#[test]
fn a_window_dropped_on_a_title_bar_becomes_a_tab() {
    let Some(session) = start(&["900x600"], "") else {
        return;
    };
    let mut windows = open(&session, &[ORANGE, TEAL, RED]);
    session.ask("dispatch layout columns");
    session.ask("dispatch focus 1");
    session.ask("dispatch join-right");
    settle(&mut windows);
    let group = area(&session, 1);
    let tab = group[0] + 15;
    session.ask(&format!("input point {tab} 15"));
    session.ask("input click middle");
    let other = area(&session, 3);
    assert_eq!([group[2], other[2]], [450, 450]);
    session.ask("dispatch turn-stacked");
    session.ask(&format!("input point {} 15", other[0] + 60));
    session.ask("input press left");
    session.ask(&format!("input point {} 16", group[0] + 60));
    session.ask("input release left");
    let tabs = client(&session, 3)["tabs"].as_array().unwrap().len();
    assert_eq!(tabs, 3);
}

#[test]
fn the_screen_with_the_pointer_can_be_made_larger() {
    let Some(session) = start(&["800x600", "800x600"], "") else {
        return;
    };
    let _windows = open(&session, &[ORANGE]);
    let zooms = || -> Vec<f64> {
        let monitors = session.ask("monitors");
        let monitors = monitors.as_array().unwrap().iter();
        monitors.map(|own| own["zoom"].as_f64().unwrap()).collect()
    };
    session.ask("input point 900 300");
    session.ask("input key Super+Ctrl+Equal");
    assert_eq!(zooms(), [1.0, 1.25]);
    session.ask("input key Super+Ctrl+Equal");
    session.ask("input key Super+Ctrl+Minus");
    assert_eq!(zooms(), [1.0, 1.25]);
    session.ask("input point 200 300");
    session.ask("input scroll -1");
    assert_eq!(zooms(), [1.0, 1.25]);
    session.ask("input hold Super_L");
    session.ask("input scroll -2");
    session.ask("input let-go Super_L");
    assert_eq!(zooms(), [1.5625, 1.25]);
    assert_eq!(area(&session, 1), [0, 0, 800, 600]);
    assert_eq!(session.picture("HEADLESS-1").at(400, 300), ORANGE);
    session.ask("input key Super+Ctrl+0");
    assert_eq!(zooms(), [1.0, 1.0]);
    session.ask("dispatch zoom 4");
    assert_eq!(zooms(), [4.0, 1.0]);
    assert!(session.try_ask(&["dispatch", "zoom", "0.5"]).is_err());
}

#[test]
fn a_dragged_window_wobbles_when_that_is_turned_on() {
    let Some(session) = start(&["1000x700"], "") else {
        return;
    };
    let mut windows = open(&session, &[ORANGE]);
    session.ask("dispatch mode stacked");
    session.ask("dispatch resize 1 400 300");
    session.ask("dispatch move 1 100 100");
    settle(&mut windows);
    let bends = |windows: &mut [Window]| {
        session.ask("input point 110 105");
        session.ask("input press left");
        let mut bends = false;
        for x in 0..40 {
            session.ask(&format!("input point {} 105", 110 + x * 10));
            let place = area(&session, 1);
            let corner = |x: i64| usize::try_from(place[0] + x).unwrap();
            let picture = session.picture("HEADLESS-1");
            assert_ne!(picture.at(corner(200), 250), [0, 0, 0]);
            bends |= picture.at(corner(396), 390) != ORANGE;
        }
        session.ask("input release left");
        settle(windows);
        session.ask("dispatch move 1 100 100");
        bends
    };
    assert!(!bends(&mut windows));
    let still = session.picture("HEADLESS-1");
    session.ask("keyword animations.enabled true");
    assert!(!bends(&mut windows));
    session.ask("keyword animations.wobble true");
    assert!(bends(&mut windows));
    until("the window at rest", || {
        settle(&mut windows);
        let picture = session.picture("HEADLESS-1");
        let is_same = [(101, 101), (498, 398), (300, 250), (110, 390)]
            .iter()
            .all(|(x, y)| picture.at(*x, *y) == still.at(*x, *y));
        is_same.then_some(())
    });
}

#[test]
fn layouts_are_chosen_for_each_workspace() {
    let more = "[layout]\ntiles = \"main\"\n[workspaces]\n2 = \"rows\"\n3 = \"stacked\"\n";
    let Some(session) = start(&["1000x600"], more) else {
        return;
    };
    let _windows = open(&session, &[ORANGE, TEAL, RED]);
    assert_eq!(area(&session, 1), [0, 0, 500, 600]);
    assert_eq!(area(&session, 2), [500, 0, 500, 300]);
    assert_eq!(area(&session, 3), [500, 300, 500, 300]);
    session.ask("dispatch turn-split");
    assert_eq!(area(&session, 1), [0, 0, 1000, 300]);
    session.ask("dispatch mode stacked 3");
    session.ask("dispatch layout grid 2");
    let all = session.ask("workspaces");
    let told: Vec<(&str, &str)> = all
        .as_array()
        .unwrap()
        .iter()
        .map(|own| {
            (
                own["mode"].as_str().unwrap(),
                own["layout"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        told,
        [("tiled", "main"), ("tiled", "grid"), ("stacked", "main")]
    );
    session.ask("dispatch layout scroll");
    session.ask("dispatch focus 1");
    assert_eq!(area(&session, 1), [0, 0, 500, 600]);
    session.ask("dispatch focus-right");
    session.ask("dispatch focus-right");
    assert_eq!(area(&session, 3), [500, 0, 500, 600]);
    assert_eq!(area(&session, 1), [-500, 0, 500, 600]);
    session.ask("dispatch next-layout");
    assert_eq!(mode(&session, 1).1, "split");
    session.ask("dispatch previous-layout");
    assert_eq!(mode(&session, 1).1, "scroll");
    assert!(session.try_ask(&["dispatch", "layout", "wrong"]).is_err());
}
