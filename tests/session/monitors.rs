use crate::client::{App, Desk, GAP, LEFT_BUTTON, ask, inside};
use serde_json::json;
use smithay::backend::input::{ButtonState, InputTime, KeyState};
use smithay::output::Mode as Timing;
use smithay::utils::{Point, Rectangle};
use wayland_client::Proxy;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::KeyboardInteractivity;
use zestwm::config::Config;
use zestwm::monitors::Shown;
use zestwm::tree::{Area, Direction};
use zestwm::windows::Mode;

const SUPER: u32 = 125;
const THREE: u32 = 4;
const LETTER_A: u32 = 30;
const BAR: u32 = 40;

fn shown(name: &str, x: i32, (width, height): (i32, i32), spaces: &[u32]) -> Shown {
    let mode = Timing {
        size: (width, height).into(),
        refresh: 60_000,
    };
    let area = Rectangle::new((x, 0).into(), (width, height).into());
    Shown {
        is_main: name == "main",
        spaces: spaces.to_vec(),
        ..Shown::plain(name, mode, 1.0, area)
    }
}

fn left() -> Shown {
    shown("left", 0, (800, 600), &[4, 5])
}

fn main() -> Shown {
    shown("main", 800, (1000, 800), &[1, 2, 3])
}

fn two_monitors() -> Desk {
    let mut desk = Desk::new();
    desk.state.set_monitors(vec![left(), main()]);
    desk.point(1300.0, 400.0);
    desk
}

fn space_on(desk: &Desk, monitor: &str) -> u32 {
    desk.state.monitor_named(monitor).unwrap().space
}

fn whole(desk: &Desk, monitor: &str) -> Area {
    let mut area = desk.state.monitor_named(monitor).unwrap().area;
    area.loc += (GAP, GAP).into();
    area.size -= (2 * GAP, 2 * GAP).into();
    area
}

fn strike(desk: &mut Desk, codes: &[u32]) {
    let now = InputTime::now;
    for code in codes {
        desk.state.key((code + 8).into(), KeyState::Pressed, now());
    }
    for code in codes.iter().rev() {
        desk.state.key((code + 8).into(), KeyState::Released, now());
    }
}

fn has_keys(app: &App, surface: &WlSurface) -> bool {
    app.seen
        .keys_on
        .as_ref()
        .is_some_and(|known| known.id() == surface.id())
}

#[test]
fn windows_open_on_the_monitor_with_the_pointer() {
    let mut desk = two_monitors();
    let mut app = App::new(&mut desk);
    assert_eq!((space_on(&desk, "main"), space_on(&desk, "left")), (1, 4));
    let (_, one) = app.open(&mut desk);
    assert_eq!(desk.area(&one), whole(&desk, "main"));
    desk.point(100.0, 100.0);
    let (opened, two) = app.open(&mut desk);
    assert_eq!(desk.area(&two), whole(&desk, "left"));
    assert_eq!(app.seen.sizes[opened.id], inside(whole(&desk, "left")));
    assert!(desk.is_visible(&one) && desk.is_visible(&two));
}

#[test]
fn workspaces_hide_and_show_their_windows() {
    let mut desk = two_monitors();
    let mut app = App::new(&mut desk);
    let (opened, one) = app.open(&mut desk);
    app.settle(&mut desk);
    assert!(has_keys(&app, &opened.surface));
    desk.state.go_to_space(2);
    app.settle(&mut desk);
    assert!(!desk.is_visible(&one));
    assert_eq!(desk.state.focused(), None);
    assert_eq!(app.seen.keys_on, None);
    let (_, two) = app.open(&mut desk);
    assert_eq!(desk.area(&two), whole(&desk, "main"));
    desk.state.go_to_space(1);
    app.settle(&mut desk);
    assert!(desk.is_visible(&one) && !desk.is_visible(&two));
    assert!(has_keys(&app, &opened.surface));

    desk.state.go_to_space(5);
    assert_eq!((space_on(&desk, "main"), space_on(&desk, "left")), (1, 5));
    assert!(desk.is_visible(&one));
    assert!(desk.at().x < 800.0);
}

#[test]
fn a_tiled_window_is_carried_to_another_monitor() {
    let mut desk = two_monitors();
    let mut app = App::new(&mut desk);
    let (opened, one) = app.open(&mut desk);
    let start = desk.area(&one);
    assert!(desk.state.start_drag(&one, LEFT_BUTTON, None));
    desk.point(400.0, 300.0);
    app.settle(&mut desk);
    let carried = desk.drawn_area(&one);
    assert_eq!(carried.loc, start.loc - Point::from((900, 100)));
    assert_eq!(desk.area(&one), start);
    desk.state
        .press(LEFT_BUTTON, ButtonState::Released, InputTime::now());
    app.settle(&mut desk);
    assert_eq!(desk.area(&one), whole(&desk, "left"));
    assert_eq!(app.seen.sizes[opened.id], inside(whole(&desk, "left")));
    assert_eq!(desk.focused(), one);
}

#[test]
fn a_window_dropped_on_another_monitor_splits_the_window_there() {
    let mut desk = two_monitors();
    let mut app = App::new(&mut desk);
    let (_, one) = app.open(&mut desk);
    let (_, two) = app.open(&mut desk);
    let (_, three) = app.open(&mut desk);
    for window in [&one, &two] {
        let number = space_on(&desk, "left");
        desk.state.move_to_space(window, number);
    }
    app.settle(&mut desk);
    let (first, second) = (desk.area(&one), desk.area(&two));
    let grip = desk.area(&three).loc.to_f64() + Point::from((50.0, 50.0));
    desk.point(grip.x, grip.y);
    assert!(desk.state.start_drag(&three, LEFT_BUTTON, None));
    let at = first.loc.to_f64() + Point::from((30.0, 30.0));
    desk.point(at.x, at.y);
    desk.state
        .press(LEFT_BUTTON, ButtonState::Released, InputTime::now());
    app.settle(&mut desk);
    assert_eq!(desk.area(&two), second);
    assert_eq!(desk.area(&three).loc, first.loc);
    assert_eq!(desk.area(&one).loc.x, first.loc.x);
    assert!(desk.area(&one).loc.y > first.loc.y);
    assert_eq!(desk.focused(), three);
}

#[test]
fn windows_move_between_workspaces_and_monitors() {
    let mut desk = two_monitors();
    let mut app = App::new(&mut desk);
    let (_, one) = app.open(&mut desk);
    let (_, two) = app.open(&mut desk);
    desk.state.move_towards(Direction::Left);
    assert!(desk.area(&two).loc.x < desk.area(&one).loc.x);
    desk.state.move_towards(Direction::Left);
    assert_eq!(desk.area(&two), whole(&desk, "left"));
    assert_eq!(desk.area(&one), whole(&desk, "main"));
    assert_eq!(desk.focused(), two);

    desk.state.focus_towards(Direction::Right);
    assert_eq!(desk.focused(), one);
    assert!(desk.at().x > 800.0);

    desk.state.move_to_space(&one, 3);
    assert!(desk.is_visible(&one));
    assert_eq!(desk.focused(), one);
    assert_eq!(space_on(&desk, "main"), 3);
    ask(&mut desk, "dispatch workspace 1").unwrap();
    assert!(!desk.is_visible(&one));
    let known = ask(&mut desk, "workspaces").unwrap();
    let mut known = known.as_array().unwrap().iter();
    let third = known.find(|space| space["id"] == 3).unwrap();
    assert_eq!(
        (&third["windows"], &third["visible"]),
        (&json!(1), &json!(false))
    );
    ask(&mut desk, "dispatch move-to-workspace 5 1").unwrap();
    assert_eq!(desk.area(&one).loc.x, GAP);
    assert!(ask(&mut desk, "dispatch workspace 0").is_err());
}

#[test]
fn fullscreen_covers_only_its_own_monitor() {
    let mut desk = two_monitors();
    let mut app = App::new(&mut desk);
    let (_, one) = app.open(&mut desk);
    desk.point(100.0, 100.0);
    let (opened, two) = app.open(&mut desk);
    opened.toplevel.set_fullscreen(Some(&app.output("main")));
    app.settle(&mut desk);
    assert_eq!(app.seen.sizes[opened.id], (1000, 800));
    assert!(desk.is_visible(&two));
    assert_eq!(
        desk.area(&two),
        desk.state.monitor_named("main").unwrap().area
    );
    assert!(!desk.is_visible(&one));
    opened.toplevel.unset_fullscreen();
    app.settle(&mut desk);
    assert!(desk.is_visible(&one));
}

#[test]
fn only_listed_apps_open_windows_above_their_fullscreen_window() {
    let mut desk = two_monitors();
    let mut game = App::new(&mut desk);
    desk.point(100.0, 100.0);
    let opened = game.introduce(&mut desk, |toplevel| toplevel.set_app_id("Game".into()));
    game.redraw(&mut desk, &opened);
    let full = desk.focused();
    opened.toplevel.set_fullscreen(None);
    game.settle(&mut desk);

    desk.point(1300.0, 400.0);
    let (_, first) = game.open(&mut desk);
    assert_eq!(desk.mode(&first), Mode::Tiled);
    assert_eq!(desk.area(&first), whole(&desk, "main"));
    assert_eq!(desk.focused(), first);

    let config = Config::read("[windows]\nover-fullscreen = \"other, game\"").unwrap();
    desk.state.configure(config).unwrap();
    let launcher = game.introduce(&mut desk, |_| {});
    game.draw(&mut desk, &launcher, (300, 200));
    let launcher = desk.focused();
    assert_eq!(desk.mode(&launcher), Mode::Floating);
    assert_eq!(space_on(&desk, "left"), 4);
    assert!(desk.area(&launcher).loc.x < 800);
    assert!(desk.is_visible(&launcher));
    assert!(desk.is_fullscreen(&full));

    let mut chat = App::new(&mut desk);
    let (_, message) = chat.open(&mut desk);
    assert_eq!(desk.mode(&message), Mode::Tiled);
    assert!(desk.area(&message).loc.x > 800);
}

#[test]
fn windows_of_a_missing_monitor_come_back_with_it() {
    let mut desk = two_monitors();
    let mut app = App::new(&mut desk);
    desk.point(100.0, 100.0);
    let (_, window) = app.open(&mut desk);
    let before = desk.area(&window);
    let bar = app.open_panel(&mut desk, "left", BAR, KeyboardInteractivity::None);

    desk.state.set_monitors(vec![main()]);
    app.settle(&mut desk);
    assert_eq!(app.seen.closed_panels, 1);
    assert!(desk.at().x >= 800.0);
    desk.state.go_to_space(4);
    assert_eq!(space_on(&desk, "main"), 4);
    assert_eq!(desk.area(&window), whole(&desk, "main"));
    bar.role.destroy();
    bar.surface.destroy();

    desk.state.set_monitors(vec![left(), main()]);
    app.settle(&mut desk);
    assert_eq!((space_on(&desk, "main"), space_on(&desk, "left")), (1, 4));
    assert_eq!(desk.area(&window), before);

    desk.state.set_monitors(Vec::new());
    assert_eq!(desk.area(&window), before);
}

#[test]
fn a_bar_takes_its_space_and_a_launcher_takes_the_keys() {
    let mut desk = two_monitors();
    let mut app = App::new(&mut desk);
    let (opened, window) = app.open(&mut desk);
    let before = desk.area(&window);
    let bar = app.open_panel(&mut desk, "main", BAR, KeyboardInteractivity::None);
    assert_eq!(app.seen.panels.last(), Some(&(1000, BAR)));
    let area = desk.area(&window);
    assert_eq!(area.loc.y, before.loc.y + BAR.cast_signed());
    assert_eq!(area.size.h, before.size.h - BAR.cast_signed());
    assert!(has_keys(&app, &opened.surface));

    let launcher = app.open_panel(&mut desk, "left", 200, KeyboardInteractivity::Exclusive);
    assert!(has_keys(&app, &launcher.surface));
    desk.point(1301.0, 401.0);
    app.settle(&mut desk);
    assert!(has_keys(&app, &launcher.surface));
    launcher.role.destroy();
    launcher.surface.destroy();
    app.settle(&mut desk);
    assert!(has_keys(&app, &opened.surface));

    bar.role.destroy();
    bar.surface.destroy();
    app.settle(&mut desk);
    assert_eq!(desk.area(&window), before);
}

#[test]
fn a_locked_screen_gives_nothing_to_windows() {
    let mut desk = two_monitors();
    let mut app = App::new(&mut desk);
    let mut locker = App::new(&mut desk);
    let (opened, _) = app.open(&mut desk);
    let lock = locker.lock(&mut desk);
    assert!(locker.seen.is_screen_locked);
    app.settle(&mut desk);
    assert_eq!(app.seen.keys_on, None);
    let screen = locker.show_lock(&mut desk, &lock, "main");
    assert_eq!(locker.seen.lock_screens, [(1000, 800)]);
    assert!(has_keys(&locker, &screen));

    strike(&mut desk, &[LETTER_A]);
    strike(&mut desk, &[SUPER, THREE]);
    locker.settle(&mut desk);
    app.settle(&mut desk);
    assert!(app.seen.keys.is_empty());
    assert!(locker.seen.keys.contains(&LETTER_A));
    assert_eq!(space_on(&desk, "main"), 1);
    assert_eq!(ask(&mut desk, "locked").unwrap()["locked"], true);
    ask(&mut desk, "dispatch pick-colour").unwrap();
    assert!(desk.state.picker().is_none());

    app.lock(&mut desk);
    assert!(app.seen.is_lock_refused && !app.seen.is_screen_locked);

    lock.unlock_and_destroy();
    locker.settle(&mut desk);
    app.settle(&mut desk);
    assert!(!desk.state.is_locked());
    assert!(has_keys(&app, &opened.surface));
    strike(&mut desk, &[SUPER, THREE]);
    assert_eq!(space_on(&desk, "main"), 3);
}

#[test]
fn the_screen_stays_locked_when_the_lock_screen_crashes() {
    let mut desk = two_monitors();
    let mut app = App::new(&mut desk);
    let (opened, _) = app.open(&mut desk);
    let mut locker = App::new(&mut desk);
    let lock = locker.lock(&mut desk);
    locker.show_lock(&mut desk, &lock, "main");
    drop(locker);
    app.settle(&mut desk);
    app.settle(&mut desk);
    assert!(desk.state.is_locked());
    assert_eq!(app.seen.keys_on, None);

    let mut again = App::new(&mut desk);
    let lock = again.lock(&mut desk);
    assert!(again.seen.is_screen_locked);
    lock.unlock_and_destroy();
    again.settle(&mut desk);
    app.settle(&mut desk);
    assert!(!desk.state.is_locked());
    assert!(has_keys(&app, &opened.surface));
}

fn open_app(app: &mut App, desk: &mut Desk, name: &str) {
    let opened = app.introduce(desk, |toplevel| toplevel.set_app_id(name.to_owned()));
    app.redraw(desk, &opened);
}

#[test]
fn apps_open_on_their_workspace_without_taking_the_focus() {
    let mut desk = two_monitors();
    let config = "[rules]\ndiscord = 5\nsteam = 9\nnotes = 1\n";
    desk.state.configure(Config::read(config).unwrap()).unwrap();
    let mut app = App::new(&mut desk);
    let (_, first) = app.open(&mut desk);
    open_app(&mut app, &mut desk, "Discord");
    assert_eq!(desk.focused(), first);
    assert_eq!(space_on(&desk, "left"), 4);
    let space = |desk: &Desk, at: usize| desk.state.panes[at].space;
    assert_eq!(space(&desk, 1), 5);
    let place = desk.state.panes[1].area;
    assert!(whole(&desk, "left").contains_rect(place));
    open_app(&mut app, &mut desk, "steam");
    assert_eq!(space(&desk, 2), 9);
    assert_eq!(desk.focused(), first);
    open_app(&mut app, &mut desk, "notes");
    assert_eq!(space(&desk, 3), 1);
    assert_ne!(desk.focused(), first);
    ask(&mut desk, "dispatch workspace 5").unwrap();
    assert_eq!(space_on(&desk, "left"), 5);
}

#[test]
fn media_keys_work_on_the_lock_screen() {
    const PLAY: u32 = 164;
    let mut desk = two_monitors();
    let config = "[shortcuts]\nfloat = \"XF86AudioPlay\"\nfullscreen = \"Super+A\"\nworkspace-2 = \"Super+3\"\nworkspace-3 = \"\"\n[keyboard]\nlocked-shortcuts = \"Super+3\"\n";
    desk.state.configure(Config::read(config).unwrap()).unwrap();
    let mut app = App::new(&mut desk);
    let (_, window) = app.open(&mut desk);
    app.lock(&mut desk);
    strike(&mut desk, &[SUPER, LETTER_A]);
    assert!(!desk.is_fullscreen(&window));
    strike(&mut desk, &[PLAY]);
    assert_eq!(desk.mode(&window), Mode::Floating);
    strike(&mut desk, &[SUPER, THREE]);
    assert_eq!(space_on(&desk, "main"), 2);
}

fn listed(desk: &mut Desk) -> Vec<Vec<u64>> {
    let monitors = ask(desk, "monitors").unwrap();
    let numbers = |monitor: &serde_json::Value| {
        let spaces = monitor["workspaces"].as_array().unwrap().iter();
        spaces.map(|number| number.as_u64().unwrap()).collect()
    };
    monitors.as_array().unwrap().iter().map(numbers).collect()
}

fn open_spaces(desk: &mut Desk) -> Vec<u64> {
    let spaces = ask(desk, "workspaces").unwrap();
    let spaces = spaces.as_array().unwrap().iter();
    spaces.map(|space| space["id"].as_u64().unwrap()).collect()
}

#[test]
fn workspaces_as_needed_keep_one_empty_one_at_the_end() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let before = listed(&mut desk);
    ask(&mut desk, "keyword layout.dynamic-workspaces true").unwrap();
    assert_eq!(listed(&mut desk), [[1, 2]]);
    let (_first, _) = app.open(&mut desk);
    assert_eq!(listed(&mut desk), [[1, 2]]);
    ask(&mut desk, "dispatch workspace 2").unwrap();
    let (second, _) = app.open(&mut desk);
    app.settle(&mut desk);
    assert_eq!(listed(&mut desk), [[1, 2, 3]]);
    ask(&mut desk, "dispatch workspace 9").unwrap();
    assert_eq!(desk.state.active_monitor().space, 3);
    assert_eq!(open_spaces(&mut desk), [1, 2, 3]);
    second.close();
    app.settle(&mut desk);
    assert_eq!(listed(&mut desk), [[1, 2]]);
    assert_eq!(desk.state.active_monitor().space, 2);
    assert_eq!(open_spaces(&mut desk), [1, 2]);
    let (_, third) = app.open(&mut desk);
    desk.state.move_to_space(&third, 7);
    app.settle(&mut desk);
    assert_eq!(listed(&mut desk), [[1, 2, 3]]);
    assert_eq!(desk.state.active_monitor().space, 2);
    ask(&mut desk, "keyword layout.dynamic-workspaces false").unwrap();
    assert_eq!(listed(&mut desk), before);
}

#[test]
fn an_emptied_workspace_makes_room_for_the_ones_after_it() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    ask(&mut desk, "keyword layout.dynamic-workspaces true").unwrap();
    let (first, _) = app.open(&mut desk);
    ask(&mut desk, "dispatch workspace 2").unwrap();
    let (second, two) = app.open(&mut desk);
    ask(&mut desk, "dispatch mode tabbed").unwrap();
    ask(&mut desk, "dispatch workspace 3").unwrap();
    let (_third, three) = app.open(&mut desk);
    app.settle(&mut desk);
    assert_eq!(listed(&mut desk), [[1, 2, 3, 4]]);
    let space_of = |desk: &Desk, window| desk.state.pane(window).unwrap().space;

    first.close();
    app.settle(&mut desk);
    assert_eq!(listed(&mut desk), [[1, 2, 3]]);
    assert_eq!(open_spaces(&mut desk), [1, 2]);
    assert_eq!((space_of(&desk, &two), space_of(&desk, &three)), (1, 2));
    assert_eq!(desk.state.active_monitor().space, 2);
    assert_eq!(desk.focused(), three);
    let spaces = ask(&mut desk, "workspaces").unwrap();
    assert_eq!(
        (&spaces[0]["mode"], &spaces[1]["mode"]),
        (&json!("tabbed"), &json!("tiled"))
    );

    ask(&mut desk, "dispatch workspace 1").unwrap();
    assert!(desk.is_visible(&two));
    second.close();
    app.settle(&mut desk);
    assert_eq!(listed(&mut desk), [[1, 2]]);
    assert_eq!(desk.state.active_monitor().space, 1);
    assert_eq!(space_of(&desk, &three), 1);
    assert!(desk.is_visible(&three));
    assert_eq!(desk.focused(), three);
}

#[test]
fn a_workspace_with_only_a_window_put_aside_stays() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    ask(&mut desk, "keyword layout.dynamic-workspaces true").unwrap();
    let (first, _) = app.open(&mut desk);
    ask(&mut desk, "dispatch workspace 2").unwrap();
    let (_second, two) = app.open(&mut desk);
    ask(&mut desk, "dispatch workspace 3").unwrap();
    let _third = app.open(&mut desk);
    desk.state.put_aside(&two);
    app.settle(&mut desk);
    assert_eq!(listed(&mut desk), [[1, 2, 3, 4]]);
    first.close();
    app.settle(&mut desk);
    assert_eq!(listed(&mut desk), [[1, 2, 3]]);
    let clients = ask(&mut desk, "clients").unwrap();
    let mut clients = clients.as_array().unwrap().iter();
    let aside = clients.find(|window| window["aside"] == true).unwrap();
    assert_eq!(aside["from"], 1);
}

#[test]
fn workspaces_collapse_on_their_own_monitor_only() {
    let mut desk = two_monitors();
    let mut app = App::new(&mut desk);
    ask(&mut desk, "keyword layout.dynamic-workspaces true").unwrap();
    let (first, _) = app.open(&mut desk);
    let before = listed(&mut desk);
    let other = space_on(&desk, "left");
    let spare = *before[1].last().unwrap();
    ask(&mut desk, &format!("dispatch workspace {spare}")).unwrap();
    let (_second, two) = app.open(&mut desk);
    app.settle(&mut desk);
    assert_eq!(listed(&mut desk)[1].len(), 3);
    first.close();
    app.settle(&mut desk);
    assert_eq!(listed(&mut desk), before);
    assert_eq!(space_on(&desk, "left"), other);
    let space = desk.state.pane(&two).unwrap().space;
    assert_eq!(
        (u64::from(space), space),
        (before[1][0], space_on(&desk, "main"))
    );
}

#[test]
fn workspaces_as_needed_have_own_numbers_on_each_monitor() {
    let mut desk = two_monitors();
    let mut app = App::new(&mut desk);
    ask(&mut desk, "keyword layout.dynamic-workspaces true").unwrap();
    let before = listed(&mut desk);
    let all: Vec<u64> = before.iter().flatten().copied().collect();
    let mut sorted = all.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!((all.len(), sorted.len()), (4, 4));
    let _opened = app.open(&mut desk);
    app.settle(&mut desk);
    assert_eq!(listed(&mut desk), before);
    let monitors = ask(&mut desk, "monitors").unwrap();
    let monitors = monitors.as_array().unwrap();
    let focused = monitors
        .iter()
        .position(|monitor| monitor["focused"] == true);
    let spare = *before[focused.unwrap()].last().unwrap();
    ask(&mut desk, &format!("dispatch workspace {spare}")).unwrap();
    let _other = app.open(&mut desk);
    app.settle(&mut desk);
    let after = listed(&mut desk);
    let all: Vec<u64> = after.iter().flatten().copied().collect();
    let mut sorted = all.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!((all.len(), sorted.len()), (5, 5));
}
