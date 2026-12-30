use crate::session::{Session, until};
use crate::window::Window;
use crate::{ORANGE, PLAIN, TEAL};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::Command;

const LOOK: &str = "ZESTWM_TEST_WINDOW";
const HELPER: &str = "sleep 47.25";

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
    children_of(session.id())
}

fn children_of(id: u32) -> BTreeSet<String> {
    let folder = format!("/proc/{id}/task");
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

fn watched_program(session: &Session) -> Option<u32> {
    let children = children_of(session.id());
    children.first().and_then(|id| id.parse().ok())
}

fn kill(session: &Session) -> u32 {
    let id = watched_program(session).unwrap();
    let mut kill = Command::new("kill");
    let ended = kill.args(["-KILL", &id.to_string()]).status();
    assert!(ended.unwrap().success());
    id
}

fn crash(session: &Session) {
    let id = kill(session);
    until("another process", || {
        let next = watched_program(session)?;
        (next != id && session.try_ask(&["version"]).is_ok()).then_some(())
    });
}

fn kept(session: &Session) -> Option<Value> {
    let file = format!("zestwm/{}.kept", session.id());
    serde_json::from_slice(&std::fs::read(session.folder.join(file)).ok()?).ok()
}

fn watched_with_a_window(startup: &str) -> Option<(Session, Value)> {
    let config = format!("{PLAIN}[startup]\nhelper = \"{startup}\"\n");
    let session = Session::start_watched(&["800x600"], &config)?;
    let orange = program("orange", ORANGE);
    session.ask(&format!("dispatch exec {orange}"));
    let opened = until("the window", || window(&session, "orange"));
    session.ask(&format!("restart with {} {orange}", opened["pid"]));
    session.ask(&format!("dispatch float {}", opened["id"]));
    session.ask(&format!("dispatch move {} 120 80", opened["id"]));
    session.ask(&format!("dispatch exec exec {HELPER} > /dev/null 2>&1"));
    until("a kept window with its place", || {
        let kept = kept(&session)?;
        let is_there = kept["Open"]["places"][0]["floating"][0] == 120;
        let has_programs = kept["Open"]["left"].as_array()?.len() >= 2;
        (is_there && has_programs).then_some(())
    });
    let opened = window(&session, "orange").unwrap();
    Some((session, opened))
}

#[test]
fn the_windows_return_after_the_first_crash_only() {
    let Some((mut session, before)) = watched_with_a_window("true") else {
        return;
    };
    let helper = until("the helper", || {
        let own = watched_program(&session)?;
        let mut children = children_of(own).into_iter();
        children.find(|id| {
            let line = std::fs::read(format!("/proc/{id}/cmdline")).unwrap_or_default();
            String::from_utf8_lossy(&line)
                .replace('\0', " ")
                .starts_with(HELPER)
        })
    });
    crash(&session);
    let after = until("the window after the crash", || window(&session, "orange"));
    assert_ne!(before["pid"], after["pid"]);
    for name in ["x", "y", "width", "height", "floating", "workspace"] {
        assert_eq!(before[name], after[name], "{name}");
    }
    let is_gone = !std::path::Path::new(&format!("/proc/{helper}")).exists();
    assert!(is_gone, "the program of the crashed session still runs");
    until("the next kept window", || {
        (kept(&session)?["Open"]["places"].as_array()?.len() == 1).then_some(())
    });
    crash(&session);
    std::thread::sleep(std::time::Duration::from_secs(3));
    assert!(window(&session, "orange").is_none());
    kill(&session);
    assert!(!session.ends());
    let told = session.messages();
    assert!(told.contains("crashed 3 times in a row"), "{told}");
}

#[test]
fn a_session_without_windows_comes_back() {
    let Some(session) = Session::start_watched(&["800x600"], PLAIN) else {
        return;
    };
    assert!(kept(&session).is_some());
    crash(&session);
    let found = until("the screens", || {
        let kept = kept(&session)?;
        (!kept["Open"]["screens"].as_array()?.is_empty()).then_some(kept)
    });
    assert_eq!(found["Open"]["screens"][0][0], "HEADLESS-1");
    crash(&session);
}

#[test]
fn a_session_that_ends_does_not_come_back() {
    let Some((mut session, _)) = watched_with_a_window("true") else {
        return;
    };
    session.ask("dispatch exit");
    assert!(session.ends(), "{}", session.messages());
    assert!(kept(&session).is_none());
}

#[test]
fn a_restart_goes_on_below_the_watching_program() {
    let Some((session, before)) = watched_with_a_window("true") else {
        return;
    };
    let id = watched_program(&session).unwrap();
    session.ask("restart");
    until("the window after the restart", || {
        let after = window(&session, "orange")?;
        (after["pid"] != before["pid"]).then_some(())
    });
    assert_eq!(watched_program(&session), Some(id));
    crash(&session);
    until("the window after the crash", || window(&session, "orange"));
}

#[test]
fn zestwm_ends_with_the_watching_program() {
    let Some((session, _)) = watched_with_a_window("true") else {
        return;
    };
    let id = watched_program(&session).unwrap();
    let ended = Command::new("kill").arg(session.id().to_string()).status();
    assert!(ended.unwrap().success());
    until("the end of zestwm", || {
        let about = std::fs::read_to_string(format!("/proc/{id}/stat")).unwrap_or_default();
        (about.is_empty() || about.contains(") Z ")).then_some(())
    });
}

#[test]
fn a_locked_session_does_not_come_back_unlocked() {
    let Some((mut session, _)) = watched_with_a_window("true") else {
        return;
    };
    let mut window = Window::open(&session.folder, &session.display, TEAL);
    window.lock();
    assert_eq!(session.ask("locked")["locked"], true);
    assert_eq!(kept(&session).unwrap(), "Locked");
    kill(&session);
    assert!(!session.ends());
    let told = session.messages();
    assert!(told.contains("the screen was locked"), "{told}");
}
