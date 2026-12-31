use crate::dressing::{shows, start};
use crate::session::{Session, until};
use crate::{ORANGE, PLAIN, TEAL};
use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;

const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const YELLOW: [u8; 3] = [255, 255, 0];
const BASE: &str = "titlebar { height: 40px; background: blue; } title, icon { display: none; } window:not(:focus) titlebar { background: yellow; }\n";

fn write(session: &Session, file: &str, text: &str) {
    let file = session.folder.join(file);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
}

fn style(session: &Session, text: &str) {
    write(session, "zestwm/style.css", &format!("{BASE}{text}"));
}

fn place(session: &Session, id: u64) -> [Value; 4] {
    let all = session.ask("clients");
    let mut all = all.as_array().unwrap().iter();
    let own = all.find(|one| one["id"] == id).unwrap();
    ["x", "y", "width", "height"].map(|name| own[name].clone())
}

#[test]
fn an_own_stylesheet_changes_windows_at_once() {
    let Some(mut all) = start("") else {
        return;
    };
    style(
        &all.0,
        "window { border: 6px solid red; } window:focus { border-color: lime; }",
    );
    shows(&mut all, "borders and bars of the stylesheet", |picture| {
        picture.at(203, 350) == GREEN
            && picture.at(3, 300) == RED
            && picture.at(400, 220) == BLUE
            && picture.at(400, 240) == BLUE
            && picture.at(400, 250) == TEAL
            && picture.at(400, 20) == YELLOW
    });
    assert_eq!(place(&all.0, 2), [200, 200, 400, 300].map(|own| json!(own)));
    style(&all.0, "window { border: 2px solid yellow; }");
    shows(&mut all, "the changed border", |picture| {
        picture.at(201, 350) == YELLOW && picture.at(203, 350) == TEAL
    });
    fs::remove_file(all.0.folder.join("zestwm/style.css")).unwrap();
    shows(&mut all, "no border", |picture| {
        picture.at(201, 350) == TEAL && picture.at(400, 220) != BLUE
    });
}

#[test]
fn single_windows_and_buttons_below_the_pointer_have_own_rules() {
    let Some(mut all) = start("") else {
        return;
    };
    style(
        &all.0,
        "button { background: red; content: none; border-radius: 0; } button.close:hover { background: lime; } button.close:hover:active { background: black; } window[app=\"no-such\"] titlebar { background: black; }",
    );
    all.0.ask("input point 400 300");
    let close = (580, 220);
    shows(&mut all, "a red button", |picture| {
        picture.at(close.0, close.1) == RED && picture.at(400, 220) == BLUE
    });
    all.0.ask("input point 584 224");
    shows(&mut all, "a green button", |picture| {
        picture.at(close.0 - 6, close.1) == GREEN
    });
    all.0.ask("input press left");
    shows(&mut all, "a black button", |picture| {
        picture.at(close.0 - 6, close.1) == [0, 0, 0]
    });
    all.0.ask("input point 400 300");
    all.0.ask("input release left");
    let app = all.0.ask("clients")[0]["class"].clone();
    let app = app.as_str().unwrap();
    style(
        &all.0,
        &format!("window[app=\"{app}\"]:focus titlebar {{ background: red; }}"),
    );
    shows(&mut all, "the bar of this program", |picture| {
        picture.at(400, 220) == RED && picture.at(400, 20) == YELLOW
    });
}

#[test]
fn gaps_and_tabs_come_from_the_stylesheet() {
    let Some(mut all) = start("") else {
        return;
    };
    style(
        &all.0,
        "workspace { gap: 30px; padding: 50px; } desktop { background: red; } titlebar.tabs { background: black; } tab { background: yellow; } tab:selected { background: lime; } tab + tab { border-left: 10px solid blue; }",
    );
    all.0.ask("dispatch mode tiled");
    shows(&mut all, "tiles with gaps", |picture| {
        let row = [25, 60, 434, 440, 460, 466, 840, 875];
        row.map(|x| picture.at(x, 300)) == [RED, ORANGE, ORANGE, RED, RED, TEAL, TEAL, RED]
    });
    all.0.ask("dispatch mode tabbed");
    shows(&mut all, "tabs", |picture| {
        let row = [100, 455, 600];
        row.map(|x| picture.at(x, 70)) == [YELLOW, BLUE, GREEN] && picture.at(25, 70) == RED
    });
}

#[test]
fn themes_are_files_or_folders_and_own_rules_come_last() {
    let Some(mut all) = start("") else {
        return;
    };
    write(
        &all.0,
        "zestwm/themes/ocean.css",
        &format!(
            "{BASE}@import \"parts/border.css\"; window:focus titlebar {{ background: red; }}"
        ),
    );
    write(
        &all.0,
        "zestwm/themes/parts/border.css",
        ":root { --line: lime; } window { border: 4px solid var(--line); }",
    );
    all.0.ask("keyword theme.name ocean");
    shows(&mut all, "the theme with its import", |picture| {
        picture.at(202, 350) == GREEN && picture.at(400, 220) == RED
    });
    write(&all.0, "zestwm/style.css", ":root { --line: yellow; }");
    shows(&mut all, "the own colour in the theme", |picture| {
        picture.at(202, 350) == YELLOW && picture.at(400, 220) == RED
    });
    write(
        &all.0,
        "zestwm/themes/parts/border.css",
        "window { border: 10px solid var(--line); }",
    );
    shows(&mut all, "the changed import", |picture| {
        picture.at(208, 350) == YELLOW
    });
}

#[test]
fn mistakes_are_told_and_the_rest_is_used() {
    let Some(mut all) = start("") else {
        return;
    };
    write(
        &all.0,
        "zestwm/style.css",
        "window {\n  border: 4px solid lime;\n  colour: red;\n  border-radius: round;\n}\nwindow:sleepy { opacity: 0; }\n",
    );
    shows(&mut all, "the border", |picture| {
        picture.at(202, 350) == GREEN
    });
    let told = all.0.ask("configerrors").to_string();
    for part in [
        "style.css:3",
        "colour",
        "style.css:4",
        "border-radius",
        "style.css:6",
        "sleepy",
    ] {
        assert!(told.contains(part), "{part}: {told}");
    }
    write(
        &all.0,
        "zestwm/style.css",
        "window { border: 4px solid red; }",
    );
    shows(&mut all, "the corrected border", |picture| {
        picture.at(202, 350) == RED
    });
    assert_eq!(all.0.ask("configerrors"), json!([]));
}

#[test]
fn switches_turn_the_effects_of_a_stylesheet_off() {
    let Some(mut all) = start("") else {
        return;
    };
    all.0.ask("keyword shadow.enabled true");
    style(
        &all.0,
        "window { box-shadow: 0 0 20px red; shadow-falloff: 1; } window:focus { box-shadow: none; glow: 0 0 20px lime; glow-falloff: 1; }",
    );
    all.0.ask("dispatch resize 1 50 50");
    shows(&mut all, "a glow", |picture| {
        let [red, green, blue] = picture.at(400, 503);
        green > 60 && red < 40 && blue < 40
    });
    shows(&mut all, "a shadow", |picture| {
        let [red, green, _] = picture.at(25, 52);
        red > 60 && green < 40
    });
    all.0.ask("keyword glow.enabled false");
    shows(&mut all, "no glow", |picture| {
        picture.at(400, 503) == picture.at(700, 590)
    });
    all.0.ask("keyword shadow.enabled false");
    shows(&mut all, "no shadow", |picture| {
        picture.at(25, 52) == picture.at(700, 590)
    });
}

#[test]
fn the_stylesheet_and_the_elements_are_told() {
    let Some(all) = start("") else {
        return;
    };
    let text = all.0.ask("stylesheet");
    let text = text.as_str().unwrap();
    for part in [":root {", "--accent: #", "titlebar {", "window:focus {"] {
        assert!(text.contains(part), "{part}: {text}");
    }
    write(&all.0, "zestwm/style.css", text);
    until("the same stylesheet without mistakes", || {
        (all.0.ask("configerrors") == json!([])).then_some(())
    });
    let told = all.0.ask("elements 2");
    let told = told.as_str().unwrap();
    for part in [
        "desktop",
        "workspace[number=\"1\"]:stacked",
        ":focus",
        "button.close",
    ] {
        assert!(told.contains(part), "{part}: {told}");
    }
}

#[test]
fn the_theme_and_its_changes_are_told() {
    let Some(session) = Session::start(&["800x600"], PLAIN) else {
        return;
    };
    let told = session.ask("theme");
    assert_eq!(
        (&told["name"], &told["dynamic"]),
        (&json!("glass"), &json!(true))
    );
    let socket = format!("zestwm/{}.sock", session.display);
    let mut stream = UnixStream::connect(session.folder.join(socket)).unwrap();
    writeln!(stream, "[\"events\"]").unwrap();
    let mut lines = BufReader::new(stream).lines();
    let mut next = || {
        let mut lines = lines
            .by_ref()
            .map(|line| -> Value { serde_json::from_str(&line.unwrap()).unwrap() });
        lines.find(|line| line["event"] == "theme").unwrap()
    };
    session.ask("keyword theme.name nord");
    assert_eq!(next(), json!({"event": "theme", "name": "nord"}));
    session.ask("keyword theme.dynamic false");
    assert_eq!(next()["name"], "nord");
    let told = session.ask("theme");
    assert_eq!(told["dynamic"], json!(false));
    assert_eq!(told["colours"].as_object().unwrap().len(), 12);
    let theme = "name = \"Own\"\n[shell]\nbar = \"neon\"\n";
    write(&session, "zestwm/themes/own/theme.toml", theme);
    session.ask("keyword theme.name own");
    assert_eq!(next()["name"], "own");
    let told = session.ask("theme");
    assert_eq!(told["colours"], Value::Null);
    assert_eq!(told["shell"], json!({"bar": "neon", "notifications": null}));
    write(
        &session,
        "zestwm/themes/own/theme.toml",
        &theme.replace("neon", "flat"),
    );
    assert_eq!(next()["name"], "own");
    assert_eq!(session.ask("theme")["shell"]["bar"], "flat");
}
