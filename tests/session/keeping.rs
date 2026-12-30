use crate::client::{App, Desk, SCREEN, ask};
use zestwm::windows::Mode;

fn id(desk: &Desk, window: &smithay::desktop::Window) -> u64 {
    desk.state.pane(window).unwrap().id
}

#[test]
fn a_window_is_put_aside_and_comes_back_anywhere() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (_one, first) = app.open(&mut desk);
    let alone = desk.area(&first);
    let (_two, second) = app.open(&mut desk);
    desk.state.put_aside(&second);
    app.settle(&mut desk);
    assert!(!desk.is_visible(&second));
    assert_eq!(desk.area(&first), alone);
    assert_eq!(desk.focused(), first);
    let told = ask(&mut desk, "clients").unwrap();
    let number = id(&desk, &second);
    let own = told.as_array().unwrap().iter();
    let own = own.clone().find(|window| window["id"] == number).unwrap();
    assert_eq!(
        (own["aside"].as_bool(), own["workspace"].as_u64()),
        (Some(true), Some(0))
    );
    let spaces = ask(&mut desk, "workspaces").unwrap();
    assert!(
        spaces
            .as_array()
            .unwrap()
            .iter()
            .all(|space| space["id"] != 0)
    );

    desk.state.go_to_space(3);
    desk.state.turn_aside();
    assert!(desk.is_visible(&second));
    assert_eq!(desk.state.pane(&second).unwrap().space, 3);
    assert_eq!(desk.mode(&second), Mode::Floating);
    assert_eq!(desk.focused(), second);
    desk.state.turn_aside();
    assert!(!desk.is_visible(&second));
    desk.state.go_to_space(1);
    desk.state.show(&second);
    assert_eq!(desk.state.pane(&second).unwrap().space, 1);
    assert_eq!(desk.focused(), second);
}

#[test]
fn windows_that_are_aside_take_turns() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (_one, first) = app.open(&mut desk);
    let (_two, second) = app.open(&mut desk);
    desk.state.turn_aside();
    assert!(desk.is_visible(&first) && desk.is_visible(&second));
    desk.state.put_aside(&first);
    desk.state.put_aside(&second);
    assert!(desk.state.focused().is_none());
    for wanted in [&first, &second, &first] {
        desk.state.turn_aside();
        assert_eq!(desk.focused(), *wanted);
        desk.state.turn_aside();
        assert!(desk.state.focused().is_none());
    }
    app.settle(&mut desk);
}

#[test]
fn a_window_that_is_aside_can_close_and_does_not_go_fullscreen() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (one, first) = app.open(&mut desk);
    let (_two, second) = app.open(&mut desk);
    desk.state.put_aside(&first);
    one.toplevel.set_fullscreen(None);
    app.settle(&mut desk);
    assert!(!desk.is_fullscreen(&first));
    one.close();
    app.settle(&mut desk);
    assert!(desk.state.pane(&first).is_none());
    assert_eq!(desk.focused(), second);
    desk.state.turn_aside();
    assert_eq!(desk.focused(), second);
}

#[test]
fn tabs_share_one_place() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (one, first) = app.open(&mut desk);
    let whole = desk.area(&first);
    let (two, second) = app.open(&mut desk);
    let (three, third) = app.open(&mut desk);
    desk.state.turn_tab();
    app.settle(&mut desk);
    assert_eq!(desk.focused(), third);
    assert!(!desk.is_visible(&second));
    desk.state.focus(Some(first.clone()));
    desk.state.turn_tab();
    app.settle(&mut desk);
    assert_eq!(desk.area(&first), whole);
    assert_eq!(
        app.seen.sizes[one.id],
        (whole.size.w - 4, whole.size.h - 32)
    );
    assert!(!desk.is_visible(&second) && !desk.is_visible(&third));
    let told = ask(&mut desk, "activewindow").unwrap();
    assert_eq!(told["tabs"].as_array().unwrap().len(), 3);
    desk.state.next_tab();
    app.settle(&mut desk);
    assert_eq!(desk.focused(), second);
    assert_eq!(desk.area(&second), whole);
    assert_eq!(app.seen.sizes[two.id], app.seen.sizes[one.id]);
    desk.state.move_to_space(&second, 4);
    desk.state.next_tab();
    assert_eq!(desk.focused(), third);
    assert_eq!(desk.state.pane(&third).unwrap().space, 4);
    three.close();
    app.settle(&mut desk);
    assert_eq!(desk.focused(), first);
    assert_eq!(desk.area(&first), whole);
    desk.state.turn_tab();
    app.settle(&mut desk);
    assert!(desk.is_visible(&first) && desk.is_visible(&second));
    assert!(
        ask(&mut desk, "activewindow").unwrap()["tabs"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_click_on_a_mark_turns_to_the_tab() {
    let mut desk = Desk::new();
    desk.configure("[bars]\ntabs = false\n");
    let mut app = App::new(&mut desk);
    let (_one, first) = app.open(&mut desk);
    let (_two, second) = app.open(&mut desk);
    desk.state.turn_tab();
    app.settle(&mut desk);
    assert_eq!(desk.focused(), second);
    let area = desk.area(&second);
    let middle = f64::from(area.loc.x) + f64::from(area.size.w) / 2.0;
    desk.point(middle - 15.0, f64::from(area.loc.y) - 6.0);
    desk.click();
    assert_eq!(desk.focused(), first);
    desk.point(middle + 15.0, f64::from(area.loc.y) - 6.0);
    desk.click();
    assert_eq!(desk.focused(), second);
}

#[test]
fn rules_choose_how_windows_open() {
    let mut desk = Desk::new();
    desk.configure(
        "[[window]]\napp = \"player*\"\nfloat = true\nsize = [320, 180]\nplace = [-20, -30]\nfocus = false\n\
         [[window]]\napp = \"game\"\nfullscreen = true\nworkspace = 2\n\
         [[window]]\ntitle = \"*notes*\"\naside = true\n",
    );
    let mut app = App::new(&mut desk);
    let (_plain, plain) = app.open(&mut desk);
    let player = app.introduce(&mut desk, |toplevel| {
        toplevel.set_app_id("player.tv".into())
    });
    assert_eq!(app.seen.sizes[player.id], (320, 180));
    app.draw(&mut desk, &player, (320, 180));
    let last = desk.state.panes.iter().max_by_key(|pane| pane.id).unwrap();
    let (window, area) = (last.window.clone(), last.area);
    assert_eq!(desk.mode(&window), Mode::Floating);
    let end = (area.loc.x + area.size.w, area.loc.y + area.size.h);
    assert_eq!(end, (SCREEN.0 - 20, SCREEN.1 - 30));
    assert_eq!(desk.focused(), plain);

    let game = app.introduce(&mut desk, |toplevel| toplevel.set_app_id("Game".into()));
    app.draw(&mut desk, &game, SCREEN);
    let last = desk.state.panes.iter().max_by_key(|pane| pane.id).unwrap();
    assert_eq!((last.space, last.is_fullscreen), (2, true));

    let notes = app.introduce(&mut desk, |toplevel| toplevel.set_title("My Notes".into()));
    app.draw(&mut desk, &notes, (200, 100));
    let last = desk.state.panes.iter().max_by_key(|pane| pane.id).unwrap();
    let window = last.window.clone();
    assert!(!desk.is_visible(&window));
    desk.state.turn_aside();
    assert_eq!(desk.focused(), window);
}

#[test]
fn a_window_that_moves_itself_stays_on_a_screen() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (_one, window) = app.open(&mut desk);
    desk.state.toggle_floating();
    let far = zestwm::tree::Area::new((-32000, -32000).into(), (300, 200).into());
    assert!(desk.state.move_floating(&window, far));
    let screen = desk.state.active_monitor().area;
    assert!(screen.contains(desk.area(&window).loc));
    let near = zestwm::tree::Area::new((-100, 40).into(), (300, 200).into());
    assert!(desk.state.move_floating(&window, near));
    assert_eq!(desk.area(&window).loc.x, -102);
}
