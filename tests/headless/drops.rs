use crate::session::{Session, until};
use crate::window::Window;
use crate::{ORANGE, PLAIN, TEAL};
use serde_json::{Value, json};

const RED: [u8; 3] = [200, 20, 20];
const ACTIVE: [u8; 3] = [0, 255, 0];
const BARS: &str = "height = 30\nactive = \"#00ff00\"\ninactive = \"#0000ff\"\n";
const HELD: u64 = 3;

struct Desk {
    session: Session,
    windows: Vec<Window>,
}

impl Desk {
    fn new(screens: &[&str], places: &[u32]) -> Option<Self> {
        let look = PLAIN.replace("outer-gap = 0", "outer-gap = 0\ngap = 0");
        let look = format!("{look}[theme]\nname = \"flat\"\n[bars]\n{BARS}");
        let mut desk = Self {
            session: Session::start(screens, &look)?,
            windows: Vec::new(),
        };
        for (colour, place) in [ORANGE, TEAL, RED].into_iter().zip(places) {
            let own = &desk.session;
            let mut window = Window::open(&own.folder, &own.display, colour);
            window.wants_bar();
            desk.windows.push(window);
            let id = desk.windows.len();
            own.ask(&format!("dispatch move-to-workspace {place} {id}"));
        }
        desk.settle();
        Some(desk)
    }

    fn ask(&self, words: &str) -> Value {
        self.session.ask(words)
    }

    fn settle(&mut self) {
        self.windows.iter_mut().for_each(Window::settle);
    }

    fn held(&self) -> Value {
        let all = self.ask("clients");
        let mut all = all.as_array().unwrap().iter();
        all.find(|one| one["id"] == HELD).cloned().unwrap()
    }

    fn area(&self) -> [i64; 4] {
        let own = self.held();
        ["x", "y", "width", "height"].map(|name| own[name].as_i64().unwrap())
    }

    fn take(&self, part: (i64, i64)) {
        let [x, y, width, height] = self.area();
        let at = (x + width * part.0 / 100, y + height * part.1 / 100);
        self.ask(&format!("dispatch focus {HELD}"));
        self.ask(&format!("input point {} {}", at.0, at.1));
        self.ask("input hold Super_L");
        self.ask("input press left");
    }

    fn let_go(&mut self) {
        self.ask("input release left");
        self.ask("input let-go Super_L");
        self.settle();
    }

    fn check(&mut self, way: &str, screen: usize, at: (i64, i64), told: &str) {
        let left = 1000 * (i64::try_from(screen).unwrap() - 1);
        let name = format!("HEADLESS-{screen}");
        self.settle();
        let own = self.held();
        assert_eq!(own["monitor"], json!(name), "{told}");
        assert_eq!([&own["visible"], &own["floating"]], [true, false], "{told}");
        assert_eq!(self.ask("activewindow")["id"], HELD, "{told}");
        let [x, y, width, height] = self.area();
        let has_pointer =
            (x..x + width).contains(&(left + at.0)) && (y..y + height).contains(&at.1);
        assert!(has_pointer, "{told}: {x} {y} {width} {height}");
        let has_bar = match way {
            "tiled" => {
                let wanted = [left + 500 * i64::from(at.0 >= 500), 0, 500, 700];
                assert_eq!([x, y, width, height], wanted, "{told}");
                false
            }
            "tabbed" => {
                assert_eq!([x, y, width, height], [left, 0, 1000, 700], "{told}");
                true
            }
            _ => {
                assert!(width < 1000 && y >= 0, "{told}: {y} {width} {height}");
                true
            }
        };
        let place = |x: i64| usize::try_from(x).unwrap();
        let picture = until(told, || {
            self.settle();
            let picture = self.session.picture(&name);
            let is_drawn = picture.at(place(at.0), place(y + 45)) == RED;
            is_drawn.then_some(picture)
        });
        let top = |by: i64| picture.at(place(by), place(y + 3));
        match way {
            "tiled" => assert_eq!(top(x - left + 5), RED, "{told}"),
            "tabbed" => {
                let both = [top(5), top(990)];
                assert!(both.contains(&ACTIVE) && !both.contains(&RED), "{told}");
            }
            _ => assert_eq!(top(x - left + width / 2), ACTIVE, "{told}"),
        }
        let inside = height - if has_bar { 30 } else { 0 };
        let seen = self.windows[2].seen.size;
        assert_eq!((seen.0.into(), seen.1.into()), (width, inside), "{told}");
    }
}

fn all_ways_from(from: &str) {
    for to in ["tiled", "stacked", "tabbed"] {
        for part in [(20, 50), (90, 50)] {
            let Some(mut desk) = Desk::new(&["1000x700", "1000x700"], &[1, 2, 1]) else {
                return;
            };
            desk.ask(&format!("dispatch mode {from} 1"));
            desk.ask(&format!("dispatch mode {to} 2"));
            desk.settle();
            desk.take(part);
            desk.ask("input point 1020 200");
            desk.ask("input point 1800 300");
            if to != "stacked" || from != "stacked" {
                assert_eq!(desk.held()["workspace"], 1);
            }
            desk.let_go();
            let told = format!("{from} to {to}, held at {part:?}");
            desk.check(to, 2, (800, 300), &told);
            desk.take((40, 50));
            desk.ask("input point 900 250");
            desk.ask("input point 200 320");
            desk.let_go();
            desk.check(from, 1, (200, 320), &format!("{told}, and back"));
        }
    }
}

#[test]
fn a_tile_can_be_dropped_in_every_mode() {
    all_ways_from("tiled");
}

#[test]
fn a_stacked_window_can_be_dropped_in_every_mode() {
    all_ways_from("stacked");
}

#[test]
fn a_tab_can_be_dropped_in_every_mode() {
    all_ways_from("tabbed");
}

#[test]
fn a_held_window_goes_along_to_another_workspace() {
    for from in ["tiled", "stacked", "tabbed"] {
        for to in ["tiled", "stacked", "tabbed"] {
            let Some(mut desk) = Desk::new(&["1000x700"], &[1, 2, 1]) else {
                return;
            };
            desk.ask(&format!("dispatch mode {from} 1"));
            desk.ask(&format!("dispatch mode {to} 2"));
            desk.settle();
            desk.take((50, 50));
            desk.ask("input push 5 5");
            desk.ask("dispatch workspace 2");
            assert_eq!(desk.held()["workspace"], 2, "{from} to {to}");
            assert_eq!(desk.held()["visible"], true, "{from} to {to}");
            desk.ask("input point 800 300");
            desk.let_go();
            desk.check(to, 1, (800, 300), &format!("{from} to {to} by key"));
        }
    }
}

#[test]
fn a_window_is_not_dropped_behind_a_fullscreen_one() {
    let Some(mut desk) = Desk::new(&["1000x700", "1000x700"], &[1, 2, 1]) else {
        return;
    };
    desk.ask("dispatch focus 2");
    desk.ask("dispatch fullscreen");
    desk.settle();
    let before = desk.area();
    desk.take((50, 50));
    desk.ask("input point 1500 300");
    desk.let_go();
    assert_eq!(desk.held()["workspace"], 1);
    assert_eq!(desk.area(), before);
}
