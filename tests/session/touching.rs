use crate::client::{
    App, Desk, Drawn, LEFT_BUTTON, Opened, Padded, RIGHT_BUTTON, Touched, ask, inside,
};
use smithay::desktop::Window;
use smithay::output::Mode;
use smithay::utils::Rectangle;
use zestwm::monitors::Shown;

const SUPER: u32 = 133;

fn play(desk: &mut Desk, app: &mut App, words: &str) {
    let words: Vec<&str> = words.split(' ').collect();
    desk.state.play(&words).unwrap();
    app.settle(desk);
}

fn scene(prepare: impl FnOnce(&mut Desk, &mut App)) -> (Desk, App, Opened, Window) {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    prepare(&mut desk, &mut app);
    let (opened, window) = app.open(&mut desk);
    (desk, app, opened, window)
}

#[test]
fn a_pen_draws_in_a_program_that_knows_pens() {
    let (mut desk, mut app, _opened, window) = scene(|desk, app| app.learn_pens(desk));
    let place = desk.area(&window);
    play(&mut desk, &mut app, "pen near 200 200");
    assert_eq!(app.seen.pen[0], Drawn::Near);
    app.seen.pen.clear();
    play(&mut desk, &mut app, "pen down");
    play(&mut desk, &mut app, "pen move 300 250 0.5");
    let (x, y) = (300 - place.loc.x - 2, 250 - place.loc.y - 2);
    assert_eq!(
        app.seen.pen,
        [
            Drawn::Down,
            Drawn::Move(x.into(), y.into()),
            Drawn::Pressure(32767),
        ]
    );
    play(&mut desk, &mut app, "pen press");
    play(&mut desk, &mut app, "pen release");
    play(&mut desk, &mut app, "pen up");
    play(&mut desk, &mut app, "pen away");
    let is_step = |drawn: &&Drawn| !matches!(drawn, Drawn::Move(..) | Drawn::Pressure(_));
    let steps: Vec<Drawn> = app.seen.pen.iter().filter(is_step).copied().collect();
    let (pressed, released) = (Drawn::Button(0x14b, true), Drawn::Button(0x14b, false));
    let wanted = [Drawn::Down, pressed, released, Drawn::Up, Drawn::Away];
    assert_eq!(steps, wanted);
    assert!(app.seen.presses.is_empty(), "{:?}", app.seen.presses);
    assert!(app.seen.is_pointed_at);
}

#[test]
fn a_pen_is_a_pointer_in_other_programs() {
    let (mut desk, mut app, _opened, _) = scene(|_, _| {});
    play(&mut desk, &mut app, "pen near 200 200");
    assert!(app.seen.is_pointed_at);
    play(&mut desk, &mut app, "pen down");
    play(&mut desk, &mut app, "pen move 300 250 0.5");
    play(&mut desk, &mut app, "pen up");
    play(&mut desk, &mut app, "pen press");
    assert_eq!(desk.at(), (300.0, 250.0).into());
    let presses = [
        (LEFT_BUTTON, true),
        (LEFT_BUTTON, false),
        (RIGHT_BUTTON, true),
    ];
    assert_eq!(app.seen.presses, presses);
    play(&mut desk, &mut app, "pen away");
    assert_eq!(app.seen.presses[3], (RIGHT_BUTTON, false));
}

#[test]
fn a_pen_moves_a_window_with_super() {
    let (mut desk, mut app, _opened, window) = scene(|desk, app| app.learn_pens(desk));
    desk.state.toggle_floating_of(&window);
    app.settle(&mut desk);
    let before = desk.area(&window).loc;
    play(&mut desk, &mut app, "pen near 500 400");
    app.seen.pen.clear();
    let is_down = smithay::backend::input::KeyState::Pressed;
    let now = smithay::backend::input::InputTime::now();
    desk.state.key(SUPER.into(), is_down, now);
    play(&mut desk, &mut app, "pen down");
    play(&mut desk, &mut app, "pen move 540 430");
    play(&mut desk, &mut app, "pen up");
    let after = desk.area(&window).loc;
    assert_eq!((after - before).x, 40);
    assert_eq!((after - before).y, 30);
    assert!(!app.seen.pen.contains(&Drawn::Down), "{:?}", app.seen.pen);
}

#[test]
fn fingers_reach_a_program_that_knows_touch() {
    let (mut desk, mut app, _opened, window) = scene(|desk, app| {
        desk.state.play(&["touch", "up", "0"]).unwrap();
        app.learn_touch(desk);
    });
    let place = desk.area(&window).loc;
    let (left, top) = (f64::from(place.x + 2), f64::from(place.y + 2));
    play(&mut desk, &mut app, "touch down 0 200 200");
    play(&mut desk, &mut app, "touch down 1 300 200");
    play(&mut desk, &mut app, "touch move 1 350 220");
    play(&mut desk, &mut app, "touch up 0");
    play(&mut desk, &mut app, "touch up 1");
    assert_eq!(
        app.seen.touches,
        [
            Touched::Down(0, 200.0 - left, 200.0 - top),
            Touched::Down(1, 300.0 - left, 200.0 - top),
            Touched::Move(1, 350.0 - left, 220.0 - top),
            Touched::Up(0),
            Touched::Up(1),
        ]
    );
    assert!(app.seen.presses.is_empty());
}

#[test]
fn a_finger_is_a_pointer_in_other_programs() {
    let (mut desk, mut app, _opened, _) = scene(|_, _| {});
    play(&mut desk, &mut app, "touch down 0 200 200");
    play(&mut desk, &mut app, "touch down 1 600 600");
    play(&mut desk, &mut app, "touch move 0 250 240");
    play(&mut desk, &mut app, "touch up 1");
    assert_eq!(app.seen.presses, [(LEFT_BUTTON, true)]);
    assert_eq!(desk.at(), (250.0, 240.0).into());
    play(&mut desk, &mut app, "touch up 0");
    assert_eq!(app.seen.presses[1], (LEFT_BUTTON, false));
}

#[test]
fn a_touch_gives_a_window_the_focus() {
    let (mut desk, mut app, _first, one) = scene(|desk, app| {
        desk.state.play(&["touch", "up", "0"]).unwrap();
        app.learn_touch(desk);
    });
    let (_second, two) = app.open(&mut desk);
    assert_eq!(desk.focused(), two);
    let at = desk.area(&one).loc;
    let words = format!("touch down 0 {} {}", at.x + 50, at.y + 50);
    play(&mut desk, &mut app, &words);
    assert_eq!(desk.focused(), one);
}

#[test]
fn a_window_follows_the_finger_that_drags_its_title() {
    let (mut desk, mut app, opened, window) = scene(|desk, app| {
        desk.state.play(&["touch", "up", "0"]).unwrap();
        app.learn_touch(desk);
    });
    desk.state.toggle_floating_of(&window);
    app.settle(&mut desk);
    let size = inside(desk.area(&window));
    app.draw(&mut desk, &opened, size);
    let before = desk.area(&window).loc;
    play(&mut desk, &mut app, "touch down 0 400 300");
    let serial = app.seen.touch_serial.unwrap();
    let seat = app.bind(5);
    opened.toplevel._move(&seat, serial);
    app.settle(&mut desk);
    assert_eq!(app.seen.touches.last(), Some(&Touched::Cancel));
    play(&mut desk, &mut app, "touch move 0 430 280");
    play(&mut desk, &mut app, "touch up 0");
    let moved = desk.area(&window).loc - before;
    assert_eq!((moved.x, moved.y), (30, -20));
    play(&mut desk, &mut app, "touch move 0 500 500");
    assert_eq!(desk.area(&window).loc - before, moved);
}

#[test]
fn a_swipe_changes_the_workspace() {
    let (mut desk, mut app, _first, _) = scene(|_, _| {});
    app.learn_gestures(&mut desk);
    ask(&mut desk, "dispatch workspace 3").unwrap();
    app.open(&mut desk);
    let space = |desk: &Desk| desk.state.active_monitor().space;
    play(&mut desk, &mut app, "swipe 3 60 0");
    play(&mut desk, &mut app, "swipe 3 200 300");
    assert_eq!(space(&desk), 3);
    play(&mut desk, &mut app, "swipe 3 200 10");
    assert_eq!(space(&desk), 1);
    play(&mut desk, &mut app, "swipe 3 200 10");
    assert_eq!(space(&desk), 1);
    play(&mut desk, &mut app, "swipe 3 -200 10");
    assert_eq!(space(&desk), 3);
    assert!(app.seen.swipes.is_empty());
    desk.point(500.0, 400.0);
    play(&mut desk, &mut app, "swipe 4 200 10");
    assert_eq!((space(&desk), &app.seen.swipes[..]), (3, &[4][..]));
}

#[test]
fn a_device_needs_a_known_screen() {
    let mut desk = Desk::new();
    let mode = Mode {
        size: (800, 600).into(),
        refresh: 60_000,
    };
    let area = Rectangle::new((0, 0).into(), (800, 600).into());
    desk.state
        .set_monitors(vec![Shown::plain("left", mode, 1.0, area)]);
    let error = ask(&mut desk, "dispatch map-device Pen left").unwrap_err();
    assert!(error.contains("Pen"), "{error}");
}

#[test]
fn the_buttons_of_a_tablet_reach_a_program_that_knows_them() {
    let (mut desk, mut app, _opened, _) = scene(|desk, app| app.learn_pens(desk));
    play(&mut desk, &mut app, "pad press 1");
    let told = [
        Padded::Group(4),
        Padded::Has(4),
        Padded::Enter,
        Padded::Mode(0),
        Padded::Button(0, true),
    ];
    assert_eq!(app.seen.pad, told);
    app.seen.pad.clear();
    for words in [
        "pad release 1",
        "pad press 4 1",
        "pad ring 1 90 1",
        "pad ring 1 stop 1",
        "pad strip 1 0.5 1",
        "pad strip 1 stop 1",
        "pad dial 1 -0.5 1",
    ] {
        play(&mut desk, &mut app, words);
    }
    let told = [
        Padded::Button(0, false),
        Padded::Mode(1),
        Padded::Button(3, true),
        Padded::Ring(90.0),
        Padded::Stop,
        Padded::Strip(32767),
        Padded::Stop,
        Padded::Dial(-60),
    ];
    assert_eq!(app.seen.pad, told);
    app.seen.pad.clear();
    let mut other = App::new(&mut desk);
    let _other = other.open(&mut desk);
    app.settle(&mut desk);
    play(&mut desk, &mut app, "pad press 2 1");
    assert_eq!(app.seen.pad, [Padded::Leave]);
    play(&mut desk, &mut app, "pad away");
    assert_eq!(app.seen.pad, [Padded::Leave, Padded::Removed]);
}

#[test]
fn the_buttons_of_a_tablet_can_be_keys() {
    let (mut desk, mut app, _opened, _) = scene(|desk, app| app.learn_pens(desk));
    desk.state
        .configure(
            zestwm::config::Config::read(
                "[pads]\n\"zestwm pad:button-1\" = \"space\"\n\"zestwm pad:ring-1-right\" = \"Ctrl+z\"\n\"zestwm pad:dial-1-left\" = \"x\"",
            )
            .unwrap(),
        )
        .unwrap();
    app.seen.struck.clear();
    play(&mut desk, &mut app, "pad press 1");
    assert_eq!(app.seen.struck, [(57, true)]);
    play(&mut desk, &mut app, "pad release 1");
    assert_eq!(app.seen.struck, [(57, true), (57, false)]);
    app.seen.struck.clear();
    play(&mut desk, &mut app, "pad ring 1 350");
    play(&mut desk, &mut app, "pad ring 1 8");
    let once = [(29, true), (44, true), (44, false), (29, false)];
    assert_eq!(app.seen.struck, once);
    play(&mut desk, &mut app, "pad ring 1 350");
    assert_eq!(app.seen.struck, once);
    app.seen.struck.clear();
    play(&mut desk, &mut app, "pad dial 1 -0.6");
    assert!(app.seen.struck.is_empty());
    play(&mut desk, &mut app, "pad dial 1 -0.6");
    assert_eq!(app.seen.struck, [(45, true), (45, false)]);
    play(&mut desk, &mut app, "pad press 2");
    assert_eq!(app.seen.pad.last(), Some(&Padded::Button(1, true)));
    assert!(!app.seen.pad.contains(&Padded::Button(0, true)));
}

#[test]
fn a_button_that_is_held_lets_go_when_the_tablet_goes() {
    let (mut desk, mut app, _opened, _) = scene(|_, _| {});
    let config = "[pads]\n\"zestwm pad:button-1\" = \"Shift\"";
    desk.state
        .configure(zestwm::config::Config::read(config).unwrap())
        .unwrap();
    app.seen.struck.clear();
    play(&mut desk, &mut app, "pad press 1");
    play(&mut desk, &mut app, "pad away");
    assert_eq!(app.seen.struck, [(42, true), (42, false)]);
}
