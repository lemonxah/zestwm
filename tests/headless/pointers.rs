use crate::session::{Session, until};
use crate::window::Window;
use crate::{ORANGE, PLAIN, TEAL};
use std::fs;
use std::path::PathBuf;

const SIDE: u32 = 24;
const PICTURE: u32 = 0xfffd_0002;
const RED: u32 = 0xffff_0000;
const BLUE: u32 = 0xff00_00ff;

fn words(words: impl IntoIterator<Item = u32>) -> Vec<u8> {
    words.into_iter().flat_map(u32::to_le_bytes).collect()
}

fn animated(colours: &[u32], delay: u32) -> Vec<u8> {
    let count = u32::try_from(colours.len()).unwrap();
    let start = 16 + 12 * count;
    let length = 36 + 4 * SIDE * SIDE;
    let mut file = b"Xcur".to_vec();
    file.extend(words([16, 0x1_0000, count]));
    for at in 0..count {
        file.extend(words([PICTURE, SIDE, start + at * length]));
    }
    for colour in colours {
        file.extend(words([36, PICTURE, SIDE, 1, SIDE, SIDE, 0, 0, delay]));
        file.extend(words((0..SIDE * SIDE).map(|_| *colour)));
    }
    file
}

fn theme() -> PathBuf {
    let name = format!("zestwm-pointers-{}", std::process::id());
    let folder = std::env::temp_dir().join(name);
    let pointers = folder.join("moving/cursors");
    fs::create_dir_all(&pointers).unwrap();
    fs::write(pointers.join("default"), animated(&[RED, BLUE], 150)).unwrap();
    folder
}

#[test]
fn an_animated_pointer_moves() {
    let folder = theme();
    let own = [
        ("XCURSOR_PATH", folder.as_path()),
        ("XCURSOR_THEME", "moving".as_ref()),
    ];
    let Some(session) = Session::start_with(&["800x600"], PLAIN, &own) else {
        return;
    };
    let sees = |at: usize, wanted: [u8; 3]| {
        until("the next picture of the pointer", || {
            (session.picture("HEADLESS-1").at(at, 310) == wanted).then_some(())
        });
    };
    for wanted in [[255, 0, 0], [0, 0, 255], [255, 0, 0]] {
        sees(410, wanted);
    }
    session.ask("input point 100 300");
    for wanted in [[255, 0, 0], [0, 0, 255], [255, 0, 0]] {
        sees(110, wanted);
    }
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn the_picture_that_is_carried_follows_the_pointer() {
    let Some(session) = Session::start(&["800x600"], PLAIN) else {
        return;
    };
    let mut window = Window::open(&session.folder, &session.display, ORANGE);
    let sees = |x: usize, y: usize, wanted: [u8; 3]| {
        until("the carried picture", || {
            (session.picture("HEADLESS-1").at(x, y) == wanted).then_some(())
        });
    };
    sees(130, 130, ORANGE);
    session.ask("input point 100 100");
    session.ask("input press left");
    window.settle();
    window.carry(TEAL);
    sees(130, 130, TEAL);
    session.ask("input point 500 300");
    sees(530, 330, TEAL);
    sees(130, 130, ORANGE);
    session.ask("input release left");
    sees(530, 330, ORANGE);
}
