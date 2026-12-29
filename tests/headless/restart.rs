use crate::session::{Session, until};
use crate::window::Window;
use crate::{ORANGE, PLAIN, TEAL};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::PathBuf;

const LOOK: &str = "ZESTWM_TEST_WINDOW";

#[test]
#[ignore = "a program with a window for the other test"]
fn a_program_with_a_window() {
    let Ok(look) = std::env::var(LOOK) else {
        return;
    };
    let (name, colour) = look.split_once(':').unwrap();
    let colour: Vec<u8> = colour
        .split(',')
        .map(|part| part.parse().unwrap())
        .collect();
    let folder = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap());
    let display = std::env::var("WAYLAND_DISPLAY").unwrap();
    let mut window = Window::open_as(&folder, &display, colour.try_into().unwrap(), name);
    while window.lives() {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    std::process::exit(0);
}

fn program(name: &str, [red, green, blue]: [u8; 3]) -> String {
    let own = std::env::current_exe().unwrap();
    let look = format!("{LOOK}={name}:{red},{green},{blue}");
    let test = "restart::a_program_with_a_window --exact --ignored --nocapture";
    format!("env {look} {} {test}", own.display())
}

fn window(session: &Session, class: &str) -> Option<Value> {
    let clients = session.try_ask(&["clients"]).ok()?;
    let mut clients = clients.as_array()?.iter();
    clients.find(|window| window["class"] == class).cloned()
}

fn children(session: &Session) -> BTreeSet<String> {
    let folder = format!("/proc/{}/task", session.id());
    let tasks = std::fs::read_dir(folder).unwrap().flatten();
    let texts = tasks.filter_map(|task| std::fs::read_to_string(task.path().join("children")).ok());
    let texts: Vec<String> = texts.collect();
    let ids = texts.iter().flat_map(|text| text.split_whitespace());
    ids.map(str::to_owned).collect()
}

#[test]
fn a_restart_keeps_the_process_and_puts_the_windows_back() {
    let Some(session) = Session::start(&["800x600", "640x480"], PLAIN) else {
        return;
    };
    let both = [("orange", ORANGE), ("teal", TEAL)];
    for (name, colour) in both {
        session.ask(&format!("dispatch exec {}", program(name, colour)));
        let opened = until("the window", || window(&session, name));
        let id = opened["pid"].as_u64().unwrap();
        session.ask(&format!("restart with {id} {}", program(name, colour)));
    }
    session.ask(&format!("dispatch exec {}", program("guest", TEAL)));
    until("the guest", || window(&session, "guest"));
    session.ask("dispatch move-to-workspace 4");
    session.ask("dispatch workspace 1");
    let teal = window(&session, "teal").unwrap();
    session.ask(&format!("dispatch float {}", teal["id"]));
    session.ask(&format!("dispatch move {} 100 50", teal["id"]));
    session.ask(&format!("dispatch resize {} 300 200", teal["id"]));
    session.ask("dispatch workspace 5");
    session.ask("dispatch workspace 1");
    let list = session.ask("restart list");
    let returns = |class: &str| {
        let mut list = list.as_array().unwrap().iter();
        list.find(|window| window["class"] == class).unwrap()["returns"] == true
    };
    assert!(returns("orange") && returns("teal") && !returns("guest"));
    let picture = until("both windows", || {
        let picture = session.picture("HEADLESS-1");
        let is_ready = picture.at(200, 150) == TEAL && picture.at(600, 400) == ORANGE;
        is_ready.then_some(picture)
    });
    let kept = [
        "x",
        "y",
        "width",
        "height",
        "floating",
        "workspace",
        "focused",
    ];
    let monitors = session.ask("monitors");
    for turn in 0..2 {
        let before = both.map(|(name, _)| window(&session, name).unwrap());
        session.ask("restart");
        let after = until("both windows after the restart", || {
            let [orange, teal] = both.map(|(name, _)| window(&session, name));
            let after = [orange?, teal?];
            let mut both = after.iter().zip(&before);
            both.all(|(one, other)| one["pid"] != other["pid"])
                .then_some(after)
        });
        for (before, after) in before.iter().zip(&after) {
            for name in kept {
                let class = &before["class"];
                assert_eq!(before[name], after[name], "{name} of {class}, {turn}");
            }
        }
        assert!(window(&session, "guest").is_none());
        assert_eq!(session.ask("monitors"), monitors);
        until("the same picture", || {
            let after = session.picture("HEADLESS-1");
            let places = [[200, 150], [600, 400], [20, 20], [399, 249], [401, 251]];
            let mut places = places.iter();
            places
                .all(|[x, y]| after.at(*x, *y) == picture.at(*x, *y))
                .then_some(())
        });
    }
    until("no dead programs", || {
        let states = children(&session).into_iter().map(|id| {
            let about = std::fs::read_to_string(format!("/proc/{id}/stat")).unwrap_or_default();
            about
                .rsplit(") ")
                .next()
                .unwrap_or_default()
                .starts_with('Z')
        });
        (!states.into_iter().any(|is_dead| is_dead)).then_some(())
    });
    let left = std::fs::read_dir(session.folder.join("zestwm")).unwrap();
    let left = left.flatten().map(|file| file.path());
    let left = left.filter(|file| file.extension().is_some_and(|kind| kind == "restart"));
    assert_eq!(left.count(), 0);
}
