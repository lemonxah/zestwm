use crate::client::{
    App, Desk, GAP, LEFT_BUTTON, RIGHT_BUTTON, SCREEN, ask, inside, whole_screen, window_of,
};
use serde_json::Value;
use smithay::backend::input::{ButtonState, InputTime, KeyState};
use smithay::utils::Point;
use std::ffi::OsStr;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};
use wayland_protocols::wp::pointer_constraints::zv1::client::zwp_pointer_constraints_v1::Lifetime;
use zestwm::config::Config;
use zestwm::lens::Image;
use zestwm::monitors::middle;
use zestwm::picker::{self, Picker, Wish};
use zestwm::tree::{Area, Direction};
use zestwm::windows::Mode;

#[test]
fn windows_share_the_screen_and_are_told_their_size_first() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (one, first) = app.open(&mut desk);
    assert_eq!(
        desk.area(&first),
        Area::new(
            (GAP, GAP).into(),
            (SCREEN.0 - 2 * GAP, SCREEN.1 - 2 * GAP).into()
        )
    );
    let two = app.introduce(&mut desk, |_| {});
    let told = app.seen.sizes[two.id];
    app.redraw(&mut desk, &two);
    let second = window_of(&desk);
    assert_eq!(told, inside(desk.area(&second)));
    assert_eq!(app.seen.sizes[one.id], inside(desk.area(&first)));
    assert_eq!(desk.area(&first).size, desk.area(&second).size);
    assert_eq!(desk.focused(), second);
    desk.state.focus_towards(Direction::Left);
    assert_eq!(desk.focused(), first);
}

#[test]
fn closing_a_window_gives_focus_and_space_back() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (one, first) = app.open(&mut desk);
    let before = desk.area(&first);
    let (two, _) = app.open(&mut desk);
    two.toplevel.destroy();
    two.role.destroy();
    two.surface.destroy();
    app.settle(&mut desk);
    assert_eq!(desk.focused(), first);
    assert_eq!(desk.area(&first), before);
    assert_eq!(app.seen.sizes[one.id], inside(before));
}

#[test]
fn dialogs_choose_their_size_and_float_over_their_parent() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (parent, below) = app.open(&mut desk);
    let before = desk.area(&below);
    let dialog = app.introduce(&mut desk, |toplevel| {
        toplevel.set_parent(Some(&parent.toplevel));
    });
    assert_eq!(app.seen.sizes[dialog.id], (0, 0));
    app.draw(&mut desk, &dialog, (300, 200));
    let above = window_of(&desk);
    assert_eq!(desk.mode(&above), Mode::Floating);
    assert_eq!(inside(desk.area(&above)), (300, 200));
    assert_eq!(desk.area(&above).loc, (348, 298).into());
    assert_eq!(desk.area(&below), before);
    assert_eq!(desk.focused(), above);
}

#[test]
fn windows_with_a_fixed_size_float() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let fixed = app.introduce(&mut desk, |toplevel| {
        toplevel.set_min_size(400, 300);
        toplevel.set_max_size(400, 300);
    });
    app.draw(&mut desk, &fixed, (400, 300));
    assert_eq!(desk.mode(&window_of(&desk)), Mode::Floating);
}

#[test]
fn fullscreen_covers_the_screen_and_returns_to_the_tile() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (game, window) = app.open(&mut desk);
    let (_, other) = app.open(&mut desk);
    let before = desk.area(&window);
    game.toplevel.set_fullscreen(None);
    app.settle(&mut desk);
    assert_eq!(app.seen.sizes[game.id], SCREEN);
    assert!(app.seen.is_fullscreen[game.id]);
    assert_eq!(desk.area(&window), whole_screen());
    assert_eq!(desk.focused(), window);
    assert!(!desk.is_visible(&other));
    desk.state.focus_towards(Direction::Right);
    assert_eq!(desk.focused(), window);
    game.toplevel.unset_fullscreen();
    app.settle(&mut desk);
    assert!(!app.seen.is_fullscreen[game.id]);
    assert_eq!(desk.area(&window), before);
    assert_eq!(app.seen.sizes[game.id], inside(before));
    assert!(desk.is_visible(&other));
}

#[test]
fn a_late_answer_does_not_end_the_fullscreen_the_user_chose() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (game, window) = app.open(&mut desk);
    let before = desk.area(&window);
    game.toplevel.set_fullscreen(None);
    app.settle(&mut desk);
    desk.state.toggle_fullscreen_of(&window);
    app.settle(&mut desk);
    assert_eq!(desk.area(&window), before);
    game.toplevel.unset_fullscreen();
    app.connection.flush().unwrap();
    desk.state.toggle_fullscreen_of(&window);
    app.settle(&mut desk);
    assert!(desk.is_fullscreen(&window));
    assert!(app.seen.is_fullscreen[game.id]);
    assert_eq!(app.seen.sizes[game.id], SCREEN);
    desk.state.toggle_fullscreen_of(&window);
    app.settle(&mut desk);
    assert!(!desk.is_fullscreen(&window));
    assert_eq!(desk.area(&window), before);
}

#[test]
fn a_program_that_restores_its_size_stays_in_the_chosen_fullscreen() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (game, window) = app.open(&mut desk);
    desk.state.toggle_fullscreen_of(&window);
    app.settle(&mut desk);
    for _ in 0..4 {
        let told = app.seen.told[game.id];
        game.toplevel.unset_fullscreen();
        app.settle(&mut desk);
        assert!(desk.is_fullscreen(&window));
        assert!(app.seen.is_fullscreen[game.id]);
        assert_eq!(app.seen.told[game.id], told + 1);
    }
    game.toplevel.unset_fullscreen();
    app.settle(&mut desk);
    assert!(!desk.is_fullscreen(&window));
}

#[test]
fn a_program_can_leave_the_fullscreen_the_user_chose_later() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (game, window) = app.open(&mut desk);
    desk.state.toggle_fullscreen_of(&window);
    app.settle(&mut desk);
    std::thread::sleep(Duration::from_millis(1100));
    game.toplevel.unset_fullscreen();
    app.settle(&mut desk);
    assert!(!desk.is_fullscreen(&window));
    game.toplevel.set_fullscreen(None);
    app.settle(&mut desk);
    assert!(desk.is_fullscreen(&window));
    game.toplevel.unset_fullscreen();
    app.settle(&mut desk);
    assert!(!desk.is_fullscreen(&window));
}

#[test]
fn a_game_can_start_in_fullscreen() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    app.open(&mut desk);
    let game = app.introduce(&mut desk, |toplevel| toplevel.set_fullscreen(None));
    assert_eq!(app.seen.sizes[game.id], SCREEN);
    assert!(app.seen.is_fullscreen[game.id]);
    app.redraw(&mut desk, &game);
    let window = window_of(&desk);
    assert!(desk.is_fullscreen(&window));
    assert_eq!(desk.focused(), window);
}

#[test]
fn other_programs_open_behind_a_fullscreen_game() {
    let mut desk = Desk::new();
    let mut player = App::new(&mut desk);
    let mut chat = App::new(&mut desk);
    let (game, window) = player.open(&mut desk);
    game.toplevel.set_fullscreen(None);
    player.settle(&mut desk);
    let (_, message) = chat.open(&mut desk);
    assert_eq!(desk.focused(), window);
    assert!(desk.is_fullscreen(&window));
    assert!(!desk.is_visible(&message));
    let (_, own) = player.open(&mut desk);
    assert_eq!(desk.mode(&own), Mode::Tiled);
    assert_eq!(desk.focused(), window);
    assert!(!desk.is_visible(&own));
    let dialog = player.introduce(&mut desk, |toplevel| {
        toplevel.set_parent(Some(&game.toplevel));
    });
    player.draw(&mut desk, &dialog, (300, 200));
    let dialog = window_of(&desk);
    assert!(desk.is_visible(&dialog));
    assert_eq!(desk.focused(), dialog);
    assert!(desk.is_fullscreen(&window));
}

#[test]
fn floating_windows_move_resize_and_go_back_to_their_tile() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (one, window) = app.open(&mut desk);
    let tile = desk.area(&window);
    desk.state.toggle_floating();
    app.settle(&mut desk);
    app.redraw(&mut desk, &one);
    let start = desk.area(&window);
    assert_eq!(desk.mode(&window), Mode::Floating);
    assert_eq!(app.seen.sizes[one.id], inside(start));

    desk.point(500.0, 400.0);
    assert!(desk.state.start_drag(&window, LEFT_BUTTON, None));
    desk.point(530.0, 380.0);
    desk.state
        .press(LEFT_BUTTON, ButtonState::Released, InputTime::now());
    app.settle(&mut desk);
    assert_eq!(desk.area(&window).loc, start.loc + Point::from((30, -20)));
    assert_eq!(desk.area(&window).size, start.size);

    let moved = desk.area(&window);
    let corner = moved.loc + moved.size.to_point();
    let grip = moved.loc.to_f64() + Point::from((5.0, 5.0));
    desk.point(grip.x, grip.y);
    let edges = desk.state.nearest_edges(&window, grip);
    assert!(desk.state.start_drag(&window, RIGHT_BUTTON, Some(edges)));
    desk.point(grip.x + 100.0, grip.y + 50.0);
    app.settle(&mut desk);
    app.redraw(&mut desk, &one);
    desk.state
        .press(RIGHT_BUTTON, ButtonState::Released, InputTime::now());
    app.settle(&mut desk);
    let resized = desk.area(&window);
    assert_eq!(resized.size.w, moved.size.w - 100);
    assert_eq!(resized.size.h, moved.size.h - 50);
    assert_eq!(resized.loc + resized.size.to_point(), corner);

    desk.state.toggle_floating();
    app.settle(&mut desk);
    assert_eq!(desk.mode(&window), Mode::Tiled);
    assert_eq!(desk.area(&window), tile);
}

#[test]
fn a_slow_window_is_not_told_a_new_size_before_it_has_drawn_the_last() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (one, window) = app.open(&mut desk);
    desk.state.toggle_floating();
    app.settle(&mut desk);
    app.redraw(&mut desk, &one);
    let start = desk.area(&window);
    let grip = (start.loc + start.size.to_point()).to_f64() - Point::from((5.0, 5.0));
    desk.point(grip.x, grip.y);
    let edges = desk.state.nearest_edges(&window, grip);
    assert!(desk.state.start_drag(&window, RIGHT_BUTTON, Some(edges)));
    let (told, began) = (app.seen.told[one.id], Instant::now());
    for by in 1..=100 {
        desk.point(grip.x - f64::from(by), grip.y - f64::from(by));
        app.settle(&mut desk);
    }
    let longest = began.elapsed().as_millis() / 50 + 1;
    let count = app.seen.told[one.id] - told;
    assert!((1..=longest).contains(&(count as u128)), "{count}");
    assert!(app.seen.is_resizing[one.id]);
    assert_eq!(desk.area(&window), start);

    app.redraw(&mut desk, &one);
    let wanted = Area::new(start.loc, start.size - (100, 100).into());
    assert_eq!(app.seen.sizes[one.id], inside(wanted));
    app.redraw(&mut desk, &one);
    assert_eq!(desk.area(&window), wanted);

    desk.point(grip.x - 120.0, grip.y - 130.0);
    desk.point(grip.x - 140.0, grip.y - 150.0);
    desk.state
        .press(RIGHT_BUTTON, ButtonState::Released, InputTime::now());
    app.settle(&mut desk);
    let wanted = Area::new(start.loc, start.size - (140, 150).into());
    assert_eq!(app.seen.sizes[one.id], inside(wanted));
    assert!(!app.seen.is_resizing[one.id]);
    app.redraw(&mut desk, &one);
    assert_eq!(desk.area(&window), wanted);
}

#[test]
fn a_window_that_does_not_draw_a_size_is_still_told_the_next() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (one, window) = app.open(&mut desk);
    desk.state.toggle_floating();
    app.settle(&mut desk);
    app.redraw(&mut desk, &one);
    let start = desk.area(&window);
    let grip = (start.loc + start.size.to_point()).to_f64() - Point::from((5.0, 5.0));
    desk.point(grip.x, grip.y);
    let edges = desk.state.nearest_edges(&window, grip);
    assert!(desk.state.start_drag(&window, RIGHT_BUTTON, Some(edges)));
    desk.point(grip.x - 10.0, grip.y - 10.0);
    app.settle(&mut desk);
    desk.point(grip.x - 60.0, grip.y - 70.0);
    let wanted = inside(Area::new(start.loc, start.size - (60, 70).into()));
    let began = Instant::now();
    while app.seen.sizes[one.id] != wanted && began.elapsed() < Duration::from_secs(5) {
        desk.runs_for(Duration::from_millis(20));
        app.settle(&mut desk);
    }
    assert_eq!(app.seen.sizes[one.id], wanted);
}

#[test]
fn a_locked_mouse_stays_in_place_and_still_reports_movement() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (game, window) = app.open(&mut desk);
    desk.point(500.0, 400.0);
    app.settle(&mut desk);
    let own = app.queue.handle();
    let lock = app.constraints.lock_pointer(
        &game.surface,
        &app.pointer,
        None,
        Lifetime::Persistent,
        &own,
        (),
    );
    app.settle(&mut desk);
    assert!(app.seen.is_locked);
    app.seen.moves.clear();
    app.seen.places.clear();
    desk.point(520.0, 390.0);
    app.settle(&mut desk);
    assert_eq!(desk.at(), (500.0, 400.0).into());
    assert_eq!(app.seen.moves, [(20.0, -10.0)]);
    assert!(app.seen.places.is_empty());

    lock.set_cursor_position_hint(100.0, 50.0);
    game.surface.commit();
    app.settle(&mut desk);
    lock.destroy();
    app.settle(&mut desk);
    let origin = desk.state.pane(&window).unwrap().origin().to_f64();
    assert_eq!(desk.at(), origin + Point::from((100.0, 50.0)));
}

#[test]
fn a_locked_mouse_is_released_when_another_window_gets_focus() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let mut other = App::new(&mut desk);
    let (game, window) = app.open(&mut desk);
    let (_, second) = other.open(&mut desk);
    let middle = desk.area(&window).to_f64().loc + Point::from((50.0, 50.0));
    desk.point(middle.x, middle.y);
    app.settle(&mut desk);
    assert_eq!(desk.focused(), window);
    let own = app.queue.handle();
    app.constraints.lock_pointer(
        &game.surface,
        &app.pointer,
        None,
        Lifetime::Persistent,
        &own,
        (),
    );
    app.settle(&mut desk);
    assert!(app.seen.is_locked);
    desk.state.focus_towards(Direction::Right);
    app.settle(&mut desk);
    assert_eq!(desk.focused(), second);
    assert!(!app.seen.is_locked);
}

#[test]
fn new_settings_are_used_at_once() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (one, window) = app.open(&mut desk);
    let config = Config::read(
        "[windows]\ngap = 30\nouter-gap = 30\nborder = 5\nfocus-follows-mouse = false",
    )
    .unwrap();
    desk.state.configure(config).unwrap();
    app.settle(&mut desk);
    assert_eq!(desk.area(&window).loc, (30, 30).into());
    assert_eq!(app.seen.sizes[one.id], (1000 - 70, 800 - 70));
    app.open(&mut desk);
    let focused = desk.focused();
    assert_ne!(focused, window);
    desk.point(100.0, 100.0);
    assert_eq!(desk.focused(), focused);
}

#[test]
fn zwmctl_changes_what_gives_the_focus() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (_, left) = app.open(&mut desk);
    let (_, right) = app.open(&mut desk);
    let click = |desk: &mut Desk, x: f64| {
        desk.point(x, 400.0);
        for state in [ButtonState::Pressed, ButtonState::Released] {
            desk.state.press(LEFT_BUTTON, state, InputTime::now());
        }
    };
    desk.point(900.0, 400.0);
    desk.point(100.0, 400.0);
    assert_eq!(desk.focused(), left);

    ask(&mut desk, "dispatch focus-mode").unwrap();
    desk.point(900.0, 400.0);
    assert_eq!(desk.focused(), left);
    click(&mut desk, 900.0);
    assert_eq!(desk.focused(), right);

    ask(&mut desk, "dispatch focus-mode").unwrap();
    desk.point(100.0, 400.0);
    assert_eq!(desk.focused(), left);

    for (wanted, follows) in [("click", false), ("click", false), ("pointer", true)] {
        ask(&mut desk, &format!("dispatch focus-mode {wanted}")).unwrap();
        let told = ask(&mut desk, "getoption windows.focus-follows-mouse").unwrap();
        assert_eq!(told["value"], follows);
    }
    assert!(ask(&mut desk, "dispatch focus-mode fly").is_err());
}

#[test]
fn zwmctl_lists_and_controls_windows() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let one = app.introduce(&mut desk, |toplevel| {
        toplevel.set_title("notes".into());
        toplevel.set_app_id("org.example.Notes".into());
    });
    app.redraw(&mut desk, &one);
    let window = window_of(&desk);
    app.open(&mut desk);
    let clients = ask(&mut desk, "clients").unwrap();
    assert_eq!(clients.as_array().unwrap().len(), 2);
    assert_eq!(clients[0]["title"], "notes");
    assert_eq!(clients[0]["class"], "org.example.Notes");
    assert_eq!(clients[0]["focused"], false);
    assert_eq!(clients[0]["pid"], std::process::id());
    let id = clients[0]["id"].to_string();

    ask(&mut desk, &format!("dispatch focus {id}")).unwrap();
    assert_eq!(
        ask(&mut desk, "activewindow").unwrap()["id"],
        clients[0]["id"]
    );
    assert!(ask(&mut desk, &format!("dispatch move {id} 5 6")).is_err());
    ask(&mut desk, &format!("dispatch float {id}")).unwrap();
    app.settle(&mut desk);
    ask(&mut desk, &format!("dispatch move {id} 5 6")).unwrap();
    ask(&mut desk, &format!("dispatch resize {id} 404 304")).unwrap();
    app.settle(&mut desk);
    app.redraw(&mut desk, &one);
    assert_eq!(
        desk.area(&window),
        Area::new((5, 6).into(), (404, 304).into())
    );
    ask(&mut desk, "dispatch fullscreen").unwrap();
    assert!(desk.is_fullscreen(&window));
    for wrong in [
        "",
        "fly",
        "dispatch",
        "dispatch fly",
        "dispatch focus 99",
        "clients now",
    ] {
        assert!(ask(&mut desk, wrong).is_err(), "{wrong}");
    }
}

#[test]
fn zwmctl_changes_settings_until_a_reload() {
    let mut desk = Desk::new();
    ask(&mut desk, "keyword windows.gap 30").unwrap();
    ask(&mut desk, "keyword windows.active #ff0000").unwrap();
    assert_eq!(desk.state.config.windows.gap, 30);
    assert_eq!(
        ask(&mut desk, "getoption windows.gap").unwrap()["value"],
        30.0
    );
    assert_eq!(desk.state.config.windows.active, "#ff0000");
    for wrong in [
        "keyword windows.gap 900",
        "keyword windows.gap red",
        "keyword fly 1",
        "getoption fly",
    ] {
        assert!(ask(&mut desk, wrong).is_err(), "{wrong}");
    }
    assert_eq!(desk.state.config.windows.gap, 30);
}

#[test]
fn the_socket_has_the_name_of_the_display_and_tells_the_version() {
    let folder = std::env::temp_dir().join(format!("zestwm-socket-{}", std::process::id()));
    let mut desk = Desk::new();
    desk.state
        .offer_control(&folder, OsStr::new("wayland-7"))
        .unwrap();
    let path = folder.join("wayland-7.sock");
    let mut stream = UnixStream::connect(&path).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream.write_all(b"[\"version\"]\n").unwrap();
    desk.turn();
    desk.turn();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    let answer: Value = serde_json::from_str(&answer).unwrap();
    assert_eq!(answer["ok"]["version"], env!("CARGO_PKG_VERSION"));
    drop(desk);
    assert!(!path.exists());
    std::fs::remove_dir(&folder).unwrap();
}

fn freeze(desk: &mut Desk) {
    let pixels = (0..SCREEN.1)
        .flat_map(|y| (0..SCREEN.0).map(move |x| [(x / 4) as u8, (y / 4) as u8, 9, 255]))
        .flatten()
        .collect();
    desk.state
        .freeze(Image::new(SCREEN.into(), pixels).unwrap(), None);
}

fn is_picking(desk: &Desk) -> bool {
    desk.state.picker().is_some_and(Picker::is_frozen)
}

fn tap(desk: &mut Desk, code: u32) {
    for state in [KeyState::Pressed, KeyState::Released] {
        desk.state.key(code.into(), state, InputTime::now());
    }
}

fn asker(folder: &std::path::Path, desk: &mut Desk, words: &str) -> UnixStream {
    if !folder.exists() {
        desk.state
            .offer_control(folder, OsStr::new("wayland-9"))
            .unwrap();
    }
    let mut stream = UnixStream::connect(folder.join("wayland-9.sock")).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    writeln!(stream, "{words}").unwrap();
    for _ in 0..4 {
        desk.turn();
    }
    stream
}

fn answer(mut stream: &UnixStream) -> String {
    let mut said = [0; 200];
    let count = stream.read(&mut said).unwrap();
    String::from_utf8(said[..count].to_vec()).unwrap()
}

const ESCAPE: u32 = 9;
const RIGHT: u32 = 114;
const RETURN: u32 = 36;

#[test]
fn a_colour_is_picked_with_a_click_that_no_window_gets() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    app.open(&mut desk);
    desk.point(400.0, 200.0);
    app.settle(&mut desk);
    let places = app.seen.places.len();
    let wish = Wish {
        format: picker::Format::Hex,
        copies: true,
    };
    desk.state.pick(wish, None).unwrap();
    assert!(desk.state.pick(wish, None).is_err());
    desk.state
        .press(LEFT_BUTTON, ButtonState::Pressed, InputTime::now());
    desk.state
        .press(LEFT_BUTTON, ButtonState::Released, InputTime::now());
    assert!(desk.state.picker().is_some());
    freeze(&mut desk);
    assert!(is_picking(&desk));
    desk.point(600.0, 240.0);
    app.settle(&mut desk);
    assert_eq!(app.seen.places.len(), places);
    assert_eq!(desk.at(), (400.0, 200.0).into());
    let drawn = desk.state.picker().unwrap().draw(200, 1.0).unwrap();
    let middle = Point::from((drawn.lens.1.size.w / 2, drawn.lens.1.size.h / 2));
    assert_eq!(drawn.lens.1.colour(middle), Some([150, 60, 9]));
    assert_eq!(drawn.lens.0 + middle, (600, 240).into());
    desk.state
        .press(LEFT_BUTTON, ButtonState::Pressed, InputTime::now());
    desk.state
        .press(LEFT_BUTTON, ButtonState::Released, InputTime::now());
    assert!(desk.state.picker().is_none());
    assert_eq!(desk.at(), (600.0, 240.0).into());
    app.settle(&mut desk);
    assert!(app.seen.places.len() > places);
}

#[test]
fn a_colour_is_picked_with_the_keyboard() {
    let folder = std::env::temp_dir().join(format!("zestwm-pick-keys-{}", std::process::id()));
    let mut desk = Desk::new();
    let asked = asker(&folder, &mut desk, "[\"pick\", \"rgb\"]");
    freeze(&mut desk);
    desk.point(400.0, 200.0);
    for _ in 0..4 {
        tap(&mut desk, RIGHT);
    }
    tap(&mut desk, RETURN);
    assert_eq!(answer(&asked), "{\"ok\":\"rgb(101, 50, 9)\"}\n");
    assert!(desk.state.picker().is_none());

    let asked = asker(&folder, &mut desk, "[\"pick\"]");
    freeze(&mut desk);
    let second = asker(&folder, &mut desk, "[\"pick\"]");
    assert!(answer(&second).contains("being picked already"));
    tap(&mut desk, ESCAPE);
    assert_eq!(answer(&asked), "{\"error\":\"no colour was picked\"}\n");
    let wrong = asker(&folder, &mut desk, "[\"pick\", \"lab\"]");
    assert!(answer(&wrong).contains("lab is not"));
    assert!(desk.state.picker().is_none());
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn picking_ends_when_zwmctl_goes_away() {
    let folder = std::env::temp_dir().join(format!("zestwm-pick-gone-{}", std::process::id()));
    let mut desk = Desk::new();
    let first = asker(&folder, &mut desk, "[\"pick\"]");
    freeze(&mut desk);
    tap(&mut desk, RETURN);
    let second = asker(&folder, &mut desk, "[\"pick\"]");
    drop(first);
    for _ in 0..4 {
        desk.turn();
    }
    assert!(desk.state.picker().is_some());
    drop(second);
    let started = Instant::now();
    while desk.state.picker().is_some() && started.elapsed() < Duration::from_secs(5) {
        desk.turn();
    }
    assert!(desk.state.picker().is_none());
    std::fs::remove_dir_all(&folder).unwrap();
}

fn drag(desk: &mut Desk, button: u32, from: (f64, f64), to: (f64, f64)) {
    desk.point(from.0, from.1);
    desk.state
        .press(button, ButtonState::Pressed, InputTime::now());
    desk.point(to.0, to.1);
    desk.state
        .press(button, ButtonState::Released, InputTime::now());
}

#[test]
fn dragging_the_border_changes_the_size_of_both_windows() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (one, first) = app.open(&mut desk);
    let (_, second) = app.open(&mut desk);
    let (left, right) = (desk.area(&first), desk.area(&second));
    let between = f64::from(left.loc.x + left.size.w + GAP / 2);
    drag(
        &mut desk,
        LEFT_BUTTON,
        (between, 400.0),
        (between + 100.0, 420.0),
    );
    app.settle(&mut desk);
    assert_eq!(
        desk.area(&first).size,
        (left.size.w + 100, left.size.h).into()
    );
    assert_eq!(
        desk.area(&second).size,
        (right.size.w - 100, right.size.h).into()
    );
    assert_eq!(app.seen.sizes[one.id], inside(desk.area(&first)));
    desk.point(1.0, 400.0);
    assert!(desk.state.border_under(desk.at()).is_none());
    desk.point(200.0, 400.0);
    assert!(desk.state.border_under(desk.at()).is_none());
    let config = Config::read("[windows]\nresize-on-border = false").unwrap();
    desk.state.configure(config).unwrap();
    desk.point(between + 100.0, 400.0);
    assert!(desk.state.border_under(desk.at()).is_none());
}

#[test]
fn a_tiled_window_is_resized_and_moved_with_the_mouse() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (_, first) = app.open(&mut desk);
    let (_, second) = app.open(&mut desk);
    let (left, right) = (desk.area(&first), desk.area(&second));
    desk.point(200.0, 400.0);
    let edges = desk.state.nearest_edges(&first, desk.at());
    assert!(desk.state.start_drag(&first, RIGHT_BUTTON, Some(edges)));
    desk.point(260.0, 400.0);
    desk.state
        .press(RIGHT_BUTTON, ButtonState::Released, InputTime::now());
    assert_eq!(desk.area(&first).size.w, left.size.w + 60);
    desk.point(200.0, 400.0);
    assert!(desk.state.start_drag(&first, LEFT_BUTTON, None));
    desk.point(800.0, 400.0);
    assert_eq!(desk.area(&first).loc, left.loc);
    desk.state
        .press(LEFT_BUTTON, ButtonState::Released, InputTime::now());
    assert_eq!(desk.area(&second).loc, left.loc);
    assert_eq!(desk.area(&first).loc.x, right.loc.x + 60);
    assert_eq!(desk.mode(&first), Mode::Tiled);
    assert_eq!(desk.focused(), first);
}

#[test]
fn a_small_window_dropped_on_a_big_one_splits_it() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (big, first) = app.open(&mut desk);
    let (_, second) = app.open(&mut desk);
    let (_, third) = app.open(&mut desk);
    let (last, fourth) = app.open(&mut desk);
    let (whole, above, small) = (desk.area(&first), desk.area(&second), desk.area(&third));
    assert!(small.size.w < above.size.w && small.size.h < whole.size.h);
    let grip = middle(small);
    desk.point(grip.x, grip.y);
    assert!(desk.state.start_drag(&third, LEFT_BUTTON, None));
    let low = whole.loc.y + whole.size.h * 3 / 4;
    desk.point(middle(whole).x, f64::from(low));
    desk.state
        .press(LEFT_BUTTON, ButtonState::Released, InputTime::now());
    app.settle(&mut desk);
    assert_eq!(desk.area(&second), above);
    let areas = [&first, &third, &second, &fourth].map(|window| desk.area(window));
    assert_eq!(areas[0].loc, whole.loc);
    assert_eq!(areas[1].loc, (whole.loc.x, small.loc.y).into());
    assert_eq!(areas[3].loc, (above.loc.x, small.loc.y).into());
    for area in areas {
        assert!((area.size.w - above.size.w).abs() < 2, "{areas:?}");
        assert!((area.size.h - above.size.h).abs() < 2, "{areas:?}");
    }
    assert_eq!(app.seen.sizes[big.id], inside(areas[0]));
    assert_eq!(app.seen.sizes[last.id], inside(areas[3]));
    assert_eq!(desk.focused(), third);
}

#[test]
fn a_tiled_window_follows_the_pointer_until_it_is_dropped() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (one, first) = app.open(&mut desk);
    let (_, second) = app.open(&mut desk);
    let (left, right) = (desk.area(&first), desk.area(&second));
    let told = app.seen.sizes[one.id];
    let moved = |area: Area, x: i32, y: i32| Area::new(area.loc + Point::from((x, y)), area.size);
    desk.point(200.0, 400.0);
    assert!(desk.state.start_drag(&first, LEFT_BUTTON, None));
    assert_eq!(desk.drawn_area(&first), left);
    for (x, y) in [(5, 0), (40, -30), (-90, 200)] {
        desk.point(f64::from(200 + x), f64::from(400 + y));
        app.settle(&mut desk);
        assert_eq!(desk.drawn_area(&first), moved(left, x, y));
        assert_eq!(desk.area(&first), left);
        assert_eq!(desk.drawn_area(&second), right);
    }
    desk.state
        .press(LEFT_BUTTON, ButtonState::Released, InputTime::now());
    let start = Instant::now();
    while desk.drawn_area(&first) != left && start.elapsed() < Duration::from_secs(5) {
        desk.turn();
    }
    assert_eq!(desk.drawn_area(&first), left);
    assert_eq!(desk.area(&second), right);
    assert_eq!(app.seen.sizes[one.id], told);
    desk.point(260.0, 400.0);
    assert_eq!(desk.drawn_area(&first), left);
}

#[test]
fn shortcuts_go_through_windows_and_turn_a_split() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (_, first) = app.open(&mut desk);
    let (_, second) = app.open(&mut desk);
    let (_, third) = app.open(&mut desk);
    ask(&mut desk, "dispatch next-window").unwrap();
    assert_eq!(desk.focused(), first);
    ask(&mut desk, "dispatch next-window").unwrap();
    assert_eq!(desk.focused(), second);
    ask(&mut desk, "dispatch last-window").unwrap();
    assert_eq!(desk.focused(), first);
    ask(&mut desk, "dispatch last-window").unwrap();
    assert_eq!(desk.focused(), second);
    let before = desk.area(&third);
    assert_eq!(before.loc.x, desk.area(&second).loc.x);
    ask(&mut desk, "dispatch turn-split").unwrap();
    assert_eq!(desk.area(&third).loc.y, desk.area(&second).loc.y);
}

#[test]
fn a_chosen_shortcut_repeats_while_it_is_held() {
    const ALT: u32 = 56;
    const TAB: u32 = 15;
    let mut desk = Desk::new();
    let config = "[keyboard]\nrepeat-delay = 200\nrepeat-rate = 50\nrepeated-shortcuts = \"Alt+Tab, Super+J\"\n";
    desk.state.configure(Config::read(config).unwrap()).unwrap();
    let mut app = App::new(&mut desk);
    app.open(&mut desk);
    app.open(&mut desk);
    let press = |desk: &mut Desk, code: u32, state| {
        desk.state.key((code + 8).into(), state, InputTime::now());
    };
    let changes = |desk: &mut Desk, wanted: usize, longest: u64| {
        let (start, mut last, mut count) = (Instant::now(), desk.focused(), 0);
        while count < wanted && start.elapsed() < Duration::from_millis(longest) {
            desk.turn();
            if desk.focused() != last {
                last = desk.focused();
                count += 1;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        count
    };
    let first = desk.focused();
    press(&mut desk, ALT, KeyState::Pressed);
    press(&mut desk, TAB, KeyState::Pressed);
    assert_ne!(desk.focused(), first);
    assert_eq!(changes(&mut desk, 3, 5000), 3);
    press(&mut desk, TAB, KeyState::Released);
    assert_eq!(changes(&mut desk, 1, 300), 0);
}

#[test]
fn a_hidden_window_is_told_that_nobody_sees_it() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (opened, _) = app.open(&mut desk);
    app.settle(&mut desk);
    assert!(!app.seen.is_suspended[opened.id]);
    desk.state.go_to_space(2);
    app.settle(&mut desk);
    assert!(app.seen.is_suspended[opened.id]);
    desk.state.go_to_space(1);
    app.settle(&mut desk);
    assert!(!app.seen.is_suspended[opened.id]);
    app.lock(&mut desk);
    app.settle(&mut desk);
    assert!(app.seen.is_suspended[opened.id]);
}

#[test]
fn a_hidden_window_that_is_recorded_keeps_drawing() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (opened, _) = app.open(&mut desk);
    let handle = app.seen.listed[0].handle.clone().unwrap();
    let own = app.queue.handle();
    let source = app.window_sources.create_source(&handle, &own, ());
    let session = app.capture(&mut desk, &source);
    desk.state.go_to_space(2);
    app.settle(&mut desk);
    assert!(!app.seen.is_suspended[opened.id]);
    session.destroy();
    app.settle(&mut desk);
    app.settle(&mut desk);
    assert!(app.seen.is_suspended[opened.id]);
}
