use crate::client::{App, Desk, Opened, SCREEN, Seen, ask, window_of};
use serde_json::Value;
use smithay::desktop::Window;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_token_v1::{
    self, XdgActivationTokenV1,
};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::XdgActivationV1;
use zestwm::monitors::Shown;
use zestwm::tree::{Area, Direction};
use zestwm::windows::Mode;

const NAMES: [&str; 5] = ["one", "two", "three", "four", "five"];

delegate_noop!(Seen: ignore XdgActivationV1);

impl Dispatch<XdgActivationTokenV1, ()> for Seen {
    fn event(
        seen: &mut Self,
        _: &XdgActivationTokenV1,
        event: xdg_activation_token_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_activation_token_v1::Event::Done { token } = event {
            seen.token = token;
        }
    }
}

fn ask_for_focus(desk: &mut Desk, app: &mut App, opened: &Opened) {
    let activation: XdgActivationV1 = app.bind(1);
    let token = activation.get_activation_token(&app.queue.handle(), ());
    token.set_serial(1, &app.bind::<WlSeat>(5));
    token.commit();
    app.settle(desk);
    activation.activate(app.seen.token.clone(), &opened.surface);
    app.settle(desk);
}

fn open(desk: &mut Desk, app: &mut App, name: &str) -> (Opened, Window) {
    let opened = app.introduce(desk, |toplevel| {
        toplevel.set_app_id(name.into());
        toplevel.set_title(name.into());
    });
    app.redraw(desk, &opened);
    app.settle(desk);
    let found = desk.state.panes.iter().max_by_key(|pane| pane.id);
    let window = found.unwrap().window.clone();
    (opened, window)
}

fn restarted(desk: &Desk) -> Desk {
    let written = serde_json::to_string(&desk.state.arrangement()).unwrap();
    let mut after = Desk::new();
    after
        .state
        .take_up(serde_json::from_str(&written).unwrap())
        .unwrap();
    after
}

fn told(desk: &mut Desk) -> Vec<Value> {
    let clients = ask(desk, "clients").unwrap();
    let mut told: Vec<Value> = clients.as_array().unwrap().clone();
    let classes: Vec<(u64, Value)> = told
        .iter()
        .map(|window| (window["id"].as_u64().unwrap(), window["class"].clone()))
        .collect();
    for window in &mut told {
        let tabs = window["tabs"].as_array().unwrap().iter();
        window["tabs"] = tabs
            .map(|tab| {
                let mut classes = classes.iter();
                let own = classes.find(|(id, _)| Some(*id) == tab.as_u64());
                own.unwrap().1.clone()
            })
            .collect();
        let is_hidden = window["visible"] == false;
        let own = window.as_object_mut().unwrap();
        for name in ["id", "identifier"] {
            own.remove(name);
        }
        if is_hidden {
            for name in ["x", "y", "width", "height"] {
                own.remove(name);
            }
        }
    }
    told.sort_by_key(|window| window["class"].to_string());
    told
}

fn returns_in_any_order(desk: &mut Desk) {
    let wanted = told(desk);
    let names: Vec<String> = wanted
        .iter()
        .map(|window| window["class"].as_str().unwrap().to_owned())
        .collect();
    for turn in 0..names.len() {
        for is_reversed in [false, true] {
            let mut order = names.clone();
            order.rotate_left(turn);
            if is_reversed {
                order.reverse();
            }
            let mut after = restarted(desk);
            let mut app = App::new(&mut after);
            for name in &order {
                open(&mut after, &mut app, name);
            }
            assert_eq!(told(&mut after), wanted, "{order:?}");
        }
    }
}

#[test]
fn tiled_windows_return_in_any_order() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    for name in NAMES {
        open(&mut desk, &mut app, name);
    }
    desk.state.move_towards(Direction::Left);
    desk.state.focus_towards(Direction::Up);
    desk.state.go_to_space(3);
    open(&mut desk, &mut app, "six");
    desk.state.go_to_space(1);
    returns_in_any_order(&mut desk);
}

#[test]
fn floating_fullscreen_and_put_aside_windows_return() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let windows = NAMES.map(|name| open(&mut desk, &mut app, name));
    let [
        _,
        (opened, floats),
        (_, hidden),
        (_, also_hidden),
        (_, fills),
    ] = windows;
    desk.state.toggle_floating_of(&floats);
    let area = Area::new((120, 80).into(), (420, 310).into());
    assert!(desk.state.place(&floats, area));
    app.settle(&mut desk);
    app.redraw(&mut desk, &opened);
    desk.state.put_aside(&hidden);
    desk.state.put_aside(&also_hidden);
    desk.state.set_fullscreen(&fills, true);
    returns_in_any_order(&mut desk);
    let mut after = restarted(&desk);
    let mut app = App::new(&mut after);
    let windows = NAMES.map(|name| {
        let (opened, window) = open(&mut after, &mut app, name);
        app.redraw(&mut after, &opened);
        window
    });
    assert_eq!(after.mode(&windows[1]), Mode::Floating);
    assert_eq!(after.area(&windows[1]), area);
    assert_eq!(after.area(&windows[4]), Area::from_size(SCREEN.into()));
    after.state.turn_aside();
    assert_eq!(after.focused(), windows[2]);
}

#[test]
fn tabs_return_in_any_order() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    open(&mut desk, &mut app, "one");
    open(&mut desk, &mut app, "two");
    open(&mut desk, &mut app, "three");
    desk.state.turn_tab();
    let (_, last) = open(&mut desk, &mut app, "four");
    desk.state.turn_tab();
    assert_eq!(desk.focused(), last);
    returns_in_any_order(&mut desk);
    desk.state.next_tab();
    returns_in_any_order(&mut desk);
    desk.state.focus_towards(Direction::Left);
    returns_in_any_order(&mut desk);
}

#[test]
fn the_screens_show_the_same_workspaces() {
    let screens = |desk: &mut Desk| {
        let mode = desk.state.monitors[0].output.current_mode().unwrap();
        let areas = [(0, "ONE"), (SCREEN.0, "TWO")];
        let shown = areas.map(|(x, name)| {
            let area = Area::new((x, 0).into(), SCREEN.into());
            Shown {
                is_main: name == "ONE",
                ..Shown::plain(name, mode, 1.0, area)
            }
        });
        desk.state.set_monitors(shown.into());
    };
    let mut desk = Desk::new();
    screens(&mut desk);
    let mut app = App::new(&mut desk);
    open(&mut desk, &mut app, "one");
    desk.state.go_to_space(5);
    open(&mut desk, &mut app, "five");
    desk.point(f64::from(SCREEN.0) + 300.0, 200.0);
    desk.state.go_to_space(7);
    let (_, window) = open(&mut desk, &mut app, "seven");
    let spaces = |desk: &Desk| -> Vec<(String, u32)> {
        let monitors = desk.state.monitors.iter();
        monitors
            .map(|own| (own.name.to_string(), own.space))
            .collect()
    };
    assert_eq!(spaces(&desk), [("ONE".into(), 5), ("TWO".into(), 7)]);
    assert_eq!(desk.focused(), window);
    let (wanted, at) = (told(&mut desk), desk.at());
    let written = serde_json::to_string(&desk.state.arrangement()).unwrap();
    let mut after = Desk::new();
    screens(&mut after);
    after
        .state
        .take_up(serde_json::from_str(&written).unwrap())
        .unwrap();
    assert_eq!(spaces(&after), spaces(&desk));
    assert_eq!(after.at(), at);
    let mut app = App::new(&mut after);
    for name in ["seven", "one", "five"] {
        open(&mut after, &mut app, name);
    }
    assert_eq!(told(&mut after), wanted);
}

#[test]
fn a_missing_screen_does_not_lose_windows() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    open(&mut desk, &mut app, "one");
    desk.state.go_to_space(4);
    open(&mut desk, &mut app, "four");
    let written = serde_json::to_string(&desk.state.arrangement()).unwrap();
    let written = written.replace("\"screens\":[[\"", "\"screens\":[[\"GONE-");
    let written = written.replace("\"home\":\"", "\"home\":\"GONE-");
    let mut after = Desk::new();
    after
        .state
        .take_up(serde_json::from_str(&written).unwrap())
        .unwrap();
    let mut app = App::new(&mut after);
    let (_, four) = open(&mut after, &mut app, "four");
    let (_, one) = open(&mut after, &mut app, "one");
    after.state.go_to_space(4);
    assert!(after.is_visible(&four));
    after.state.go_to_space(1);
    assert!(after.is_visible(&one));
}

#[test]
fn new_windows_do_not_take_old_places() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    desk.state.go_to_space(2);
    open(&mut desk, &mut app, "one");
    desk.state.go_to_space(1);
    let mut after = restarted(&desk);
    let mut app = App::new(&mut after);
    let (_, other) = open(&mut after, &mut app, "other");
    assert!(after.is_visible(&other));
    assert_eq!(after.focused(), other);
    let (first, one) = open(&mut after, &mut app, "one");
    assert!(!after.is_visible(&one));
    assert_eq!(after.focused(), other);
    let dialog = app.introduce(&mut after, |toplevel| {
        toplevel.set_app_id("one".into());
        toplevel.set_parent(Some(&first.toplevel));
    });
    app.draw(&mut after, &dialog, (200, 100));
    let (_, second) = open(&mut after, &mut app, "one");
    assert!(after.is_visible(&second));
    assert_eq!(after.focused(), second);
}

#[test]
fn a_place_is_free_again_when_its_window_goes() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    desk.state.go_to_space(6);
    open(&mut desk, &mut app, "one");
    desk.state.go_to_space(1);
    let mut after = restarted(&desk);
    let mut app = App::new(&mut after);
    let splash = app.introduce(&mut after, |toplevel| {
        toplevel.set_app_id("one".into());
        toplevel.set_min_size(200, 100);
        toplevel.set_max_size(200, 100);
    });
    app.draw(&mut after, &splash, (200, 100));
    let window = window_of(&after);
    assert_eq!(after.mode(&window), Mode::Floating);
    assert!(!after.is_visible(&window));
    splash.close();
    app.settle(&mut after);
    let (_, window) = open(&mut after, &mut app, "one");
    assert!(!after.is_visible(&window));
    assert_eq!(after.mode(&window), Mode::Tiled);
}

#[test]
fn a_restart_is_refused_when_it_cannot_work() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (_, window) = open(&mut desk, &mut app, "one");
    assert!(
        ask(&mut desk, "restart")
            .unwrap_err()
            .contains("start again")
    );
    for wrong in [
        "restart now",
        "restart with",
        "restart with 1",
        "restart with x true",
    ] {
        assert!(ask(&mut desk, wrong).is_err(), "{wrong}");
    }
    assert!(!desk.state.is_shutting_down());
    let list = ask(&mut desk, "restart list").unwrap();
    assert_eq!(list[0]["class"], "one");
    assert_eq!(list[0]["returns"], false);
    assert!(list[0]["command"].is_null());
    let lock = app.lock(&mut desk);
    app.show_lock(&mut desk, &lock, "nested");
    assert!(ask(&mut desk, "restart").unwrap_err().contains("locked"));
    assert_eq!(desk.state.panes[0].window, window);
}

#[test]
fn a_window_that_is_back_does_not_take_the_focus() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    open(&mut desk, &mut app, "one");
    let (_, second) = open(&mut desk, &mut app, "two");
    assert_eq!(desk.focused(), second);
    let mut after = restarted(&desk);
    let mut app = App::new(&mut after);
    let (first, _) = open(&mut after, &mut app, "one");
    let (_, second) = open(&mut after, &mut app, "two");
    ask_for_focus(&mut after, &mut app, &first);
    assert_eq!(after.focused(), second);
    let (third, _) = open(&mut after, &mut app, "three");
    after.state.focus_towards(Direction::Left);
    let before = after.focused();
    ask_for_focus(&mut after, &mut app, &third);
    assert_ne!(after.focused(), before);
}

#[test]
fn modes_and_layouts_return_in_any_order() {
    for (mode, commands) in [
        ("layout main", vec!["turn-split", "focus-left"]),
        ("layout columns", vec!["move-left"]),
        ("layout scroll", vec!["focus-left"]),
        ("mode tabbed", vec!["focus-left"]),
        ("mode stacked", vec!["maximise"]),
        ("mode stacked", vec!["maximise", "put-aside"]),
        ("mode stacked", vec!["focus-left", "maximise"]),
    ] {
        let mut desk = Desk::new();
        let mut app = App::new(&mut desk);
        let mut opened = Vec::new();
        for name in &NAMES[..3] {
            opened.push(open(&mut desk, &mut app, name).0);
        }
        for command in [mode].iter().chain(&commands) {
            ask(&mut desk, &format!("dispatch {command}")).unwrap();
            app.settle(&mut desk);
            for own in &opened {
                app.redraw(&mut desk, own);
            }
            app.settle(&mut desk);
        }
        returns_in_any_order(&mut desk);
        let spaces = ask(&mut desk, "workspaces").unwrap();
        let mut after = restarted(&desk);
        let returned = ask(&mut after, "workspaces").unwrap();
        for name in ["mode", "layout"] {
            assert_eq!(returned[0][name], spaces[0][name], "{mode} {commands:?}");
        }
    }
}

#[test]
fn windows_return_to_workspaces_that_are_made_as_needed() {
    const AS_NEEDED: &str = "[layout]\ndynamic-workspaces = true\n";
    let mut desk = Desk::new();
    desk.configure(AS_NEEDED);
    let mut app = App::new(&mut desk);
    for (number, name) in (1..).zip(&NAMES[..3]) {
        desk.state.go_to_space(number);
        open(&mut desk, &mut app, name);
    }
    let mut arrangement = serde_json::to_value(desk.state.arrangement()).unwrap();
    for place in arrangement["places"].as_array_mut().unwrap() {
        place["by_startup"] = "programs".into();
    }
    let mut after = Desk::new();
    after.configure(AS_NEEDED);
    let arrangement = serde_json::from_value(arrangement).unwrap();
    after.state.take_up(arrangement).unwrap();
    let mut app = App::new(&mut after);
    let spaces = |desk: &Desk| -> Vec<u32> {
        let panes = desk.state.panes.iter();
        let mut spaces: Vec<u32> = panes.map(|pane| pane.space).collect();
        spaces.sort_unstable();
        spaces
    };
    let (third, window) = open(&mut after, &mut app, "three");
    assert_eq!(after.state.pane(&window).unwrap().space, 3);
    open(&mut after, &mut app, "two");
    assert_eq!(spaces(&after), [2, 3]);
    let (_, window) = open(&mut after, &mut app, "one");
    assert_eq!(after.state.pane(&window).unwrap().space, 1);
    assert_eq!(spaces(&after), [1, 2, 3]);
    third.close();
    app.settle(&mut after);
    assert_eq!(spaces(&after), [1, 2]);
}
