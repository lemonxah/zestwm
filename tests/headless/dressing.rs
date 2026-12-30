use crate::session::{Picture, Session, until};
use crate::window::Window;
use crate::{ORANGE, PLAIN, TEAL};
use std::fs;

const THEME: &str = "accent = \"#ff0000\"\nsurface = \"#000000\"\nborder = \"#0000ff\"\n";
const GLASS: &str = "[bars]\nactive = \"accent\"\nactive-end = \"accent\"\ngradient = \"none\"\nopacity = 50\nshine = 0\ntitle = \"hidden\"\n";

pub fn start(more: &str) -> Option<(Session, [Window; 2])> {
    let session = Session::start(&["900x600"], &format!("{PLAIN}{more}"))?;
    let write = |file: &str, text: &str| {
        let file = session.folder.join(file);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    };
    write("zestshell/theme.toml", THEME);
    write(
        "zestwm/themes/own/theme.toml",
        "[bars]\npicture-edge = 10\nheight = 30\ntitle = \"hidden\"\nopacity = 100\n",
    );
    write(
        "zestwm/themes/own/bar.svg",
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 30"><rect width="40" height="30" class="accent" fill="currentColor"/><rect width="10" height="30" fill="#00ff00"/></svg>"##,
    );
    write(
        "zestwm/themes/own/close.svg",
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10" fill="#0000ff"/></svg>"##,
    );
    let windows = [ORANGE, TEAL].map(|colour| {
        let mut window = Window::open(&session.folder, &session.display, colour);
        window.wants_bar();
        window
    });
    session.ask("dispatch turn-stacked");
    for words in [
        "resize 1 900 600",
        "move 1 0 0",
        "resize 2 400 300",
        "move 2 200 200",
    ] {
        session.ask(&format!("dispatch {words}"));
    }
    Some((session, windows))
}

pub fn shows(
    (session, windows): &mut (Session, [Window; 2]),
    what: &str,
    is_it: impl Fn(&Picture) -> bool,
) {
    until(what, || {
        windows.iter_mut().for_each(Window::settle);
        is_it(&session.picture("HEADLESS-1")).then_some(())
    });
}

fn is_near(one: [u8; 3], other: [u8; 3]) -> bool {
    one.iter()
        .zip(other)
        .all(|(one, other)| one.abs_diff(other) <= 6)
}

#[test]
fn glass_shows_what_is_behind_in_the_colours_of_the_theme() {
    let Some(mut all) = start(GLASS) else {
        return;
    };
    let mix = |accent: [u8; 3]| {
        let part = |at: usize| u8::midpoint(ORANGE[at], accent[at]);
        [part(0), part(1), part(2)]
    };
    shows(&mut all, "red glass above the orange window", |picture| {
        is_near(picture.at(400, 215), mix([255, 0, 0])) && picture.at(400, 300) == TEAL
    });
    let file = all.0.folder.join("zestshell/theme.toml");
    fs::write(&file, THEME.replace("#ff0000", "#0000ff")).unwrap();
    shows(&mut all, "blue glass", |picture| {
        is_near(picture.at(400, 215), mix([0, 0, 255]))
    });
    all.0.ask("keyword bars.opacity 100");
    shows(&mut all, "a solid bar", |picture| {
        picture.at(400, 215) == [0, 0, 255]
    });
    all.0.ask("keyword windows.border 5");
    shows(&mut all, "a border in the accent", |picture| {
        picture.at(202, 350) == [0, 0, 255] && picture.at(1, 300) == [0, 0, 255]
    });
}

#[test]
fn a_theme_folder_brings_its_pictures() {
    let Some(mut all) = start("") else {
        return;
    };
    all.0.ask("keyword theme.name own");
    shows(&mut all, "the bar and the button of the theme", |picture| {
        picture.at(203, 215) == [0, 255, 0]
            && picture.at(400, 215) == [255, 0, 0]
            && picture.at(580, 215) == [0, 0, 255]
    });
    let folder = all.0.folder.join("zestwm/themes/own");
    let text = fs::read_to_string(folder.join("bar.svg")).unwrap();
    fs::write(folder.join("bar.svg"), text.replace("#00ff00", "#ffff00")).unwrap();
    shows(&mut all, "the changed picture", |picture| {
        picture.at(203, 215) == [255, 255, 0]
    });
    let error = all.0.try_ask(&["keyword", "theme.name", "nothing"]);
    assert!(error.unwrap_err().contains("nothing is not there"));
    shows(&mut all, "the usual theme", |picture| {
        picture.at(203, 215) != [255, 255, 0] && picture.at(400, 300) == TEAL
    });
}

#[test]
fn clicks_on_the_bar_do_what_is_chosen() {
    let more = "[theme]\nname = \"flat\"\n[bars]\nheight = 30\nleft = \"close\"\nright = \"\"\nmiddle-click = \"maximise\"\nright-click = \"aside\"\nwheel = \"maximise\"\n";
    let Some(mut all) = start(more) else {
        return;
    };
    shows(&mut all, "two windows", |picture| {
        picture.at(400, 300) == TEAL
    });
    let session = &all.0;
    let own = |name: &str| {
        let all = session.ask("clients");
        let mut all = all.as_array().unwrap().iter();
        all.find(|one| one["id"] == 2).map(|one| one[name].clone())
    };
    session.ask("input point 400 215");
    session.ask("input click middle");
    assert_eq!(own("width").unwrap(), 900);
    session.ask("input point 400 15");
    session.ask("input scroll 1");
    assert_eq!(own("width").unwrap(), 400);
    session.ask("input point 400 215");
    session.ask("input scroll -1");
    assert_eq!(own("width").unwrap(), 900);
    session.ask("input point 400 15");
    session.ask("input click right");
    session.ask("dispatch turn-aside");
    session.ask("dispatch resize 2 400 300");
    session.ask("dispatch move 2 200 200");
    session.ask("input point 202 202");
    session.ask("input click left");
    let [_, second] = &mut all.1;
    until("the window to be asked to close", || {
        second.settle();
        second.seen.is_asked_to_close.then_some(())
    });
}
