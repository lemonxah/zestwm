use crate::PLAIN;
use crate::previews::Dialog;
use crate::session::{Picture, Session, until};
use serde_json::{Value, json};
use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
use tokio::runtime::{Builder, Runtime};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;
use zbus::fdo::DBusProxy;
use zbus::{Connection, Proxy, connection};
use zestshell_settings_protocol::{Changes, Description, Draw, Drawn, INTERFACE, PATH};

const NAME: &str = "org.zest.Wm";
const RED: [u8; 3] = [255, 0, 0];
const PLAIN_THEME: &str = "titlebar { background: red; border-radius: 0; } title, icon, button { display: none; } window { border: none; border-radius: 0; }";
const GLOWING: &str = "@import \"plain.css\"; window:focus { glow: 0 0 20px 6px lime; }";
const WIDTH: f64 = 900.0;
const HEIGHT: f64 = 250.0;
const FOCUSED_BAR: (usize, usize) = (600, 90);
const BESIDE: (usize, usize) = (884, 150);

struct Asker {
    runtime: Runtime,
    bus: Connection,
}

impl Asker {
    fn new(session: &Session) -> Self {
        let runtime = Builder::new_current_thread().enable_all().build().unwrap();
        let builder = connection::Builder::address(session.bus.as_str());
        let bus = runtime.block_on(async { builder.build().await.unwrap() });
        let names = runtime.block_on(DBusProxy::new(&bus)).unwrap();
        until("the settings", || {
            let has_owner = names.name_has_owner(NAME.try_into().unwrap());
            runtime.block_on(has_owner).unwrap().then_some(())
        });
        Self { runtime, bus }
    }

    fn call(&self, method: &str, words: Option<&str>) -> Result<String, String> {
        let answer = self.runtime.block_on(async {
            let settings = Proxy::new(&self.bus, NAME, PATH, INTERFACE).await?;
            let answer = match words {
                Some(words) => settings.call_method(method, &words).await?,
                None => settings.call_method(method, &()).await?,
            };
            Ok(answer.body().deserialize().unwrap_or_default())
        });
        answer.map_err(|error: zbus::Error| error.to_string())
    }

    fn describe(&self) -> Description {
        Description::read(self.call("Describe", None).unwrap().as_bytes()).unwrap()
    }

    fn draw(&self, option: Option<&str>, changes: Value) -> Result<Drawn, String> {
        let draw = Draw {
            id: if option.is_some() {
                "theme.name"
            } else {
                "theme.preview"
            }
            .into(),
            option: option.map(str::to_owned),
            width: WIDTH,
            height: HEIGHT,
            scale: 1.0,
            changes: serde_json::from_value::<Changes>(changes).unwrap(),
            titles: vec!["One".into(), "Two".into()],
        };
        let answer = self.call("Ask", Some(&draw.question().to_string()))?;
        Ok(serde_json::from_str(&answer).unwrap())
    }
}

fn start() -> Option<(Session, Asker)> {
    let session = Session::start(&["800x600"], PLAIN)?;
    if session.bus.is_empty() {
        eprintln!("this test needs dbus-daemon");
        return None;
    }
    let themes = session.folder.join("zestwm/themes");
    fs::create_dir_all(&themes).unwrap();
    fs::write(themes.join("plain.css"), PLAIN_THEME).unwrap();
    fs::write(themes.join("glowing.css"), GLOWING).unwrap();
    let asker = Asker::new(&session);
    Some((session, asker))
}

fn at(file: &Path, (x, y): (usize, usize)) -> [u8; 3] {
    Picture::read(file).at(x, y)
}

#[test]
fn themes_are_drawn_without_using_them() {
    let Some((session, asker)) = start() else {
        return;
    };
    let before = session.config();
    let sheet = session.ask("stylesheet");
    let usual = asker.draw(None, json!({})).unwrap();
    let picture = Picture::read(&usual.picture);
    assert_eq!((picture.width, picture.height), (900, 250));
    assert_ne!(at(&usual.picture, FOCUSED_BAR), RED);
    let plain = asker.draw(None, json!({"theme.name": "plain"})).unwrap();
    assert_eq!(at(&plain.picture, FOCUSED_BAR), RED);
    assert_eq!(plain.problem, None);
    let card = asker.draw(Some("plain"), json!({})).unwrap();
    let picture = Picture::read(&card.picture);
    assert_eq!((picture.width, picture.height), (900, 250));
    assert_ne!(card.picture, plain.picture);
    let again = asker.draw(None, json!({})).unwrap();
    assert_eq!(again.picture, usual.picture);
    assert_eq!(session.config(), before);
    assert_eq!(session.ask("stylesheet"), sheet);
}

#[test]
fn the_wallpaper_covers_a_picture_of_any_size() {
    let Some((session, asker)) = start() else {
        return;
    };
    let wall = [0, 0, 200];
    let mut client = Dialog::new(&session);
    client.show_panel((800, 600), wall, Layer::Background);
    let corners = |file: &Path| {
        let all = [(2, 248), (897, 248), (450, 248)];
        all.iter().all(|place| at(file, *place) == wall)
    };
    until("the wallpaper in a preview", || {
        let drawn = asker.draw(
            None,
            json!({"theme.name": "plain", "shadow.enabled": false}),
        );
        corners(&drawn.unwrap().picture).then_some(())
    });
    let card = asker.draw(Some("plain"), json!({"shadow.enabled": false}));
    assert!(corners(&card.unwrap().picture));
}

#[test]
fn switches_turn_effects_of_a_theme_off() {
    let Some((_session, asker)) = start() else {
        return;
    };
    let draw = |changes: Value| asker.draw(None, changes).unwrap();
    let glowing = draw(json!({"theme.name": "glowing"}));
    assert_eq!(glowing.values["glow.enabled"], json!(true));
    let off = draw(json!({"theme.name": "glowing", "glow.enabled": false}));
    assert_eq!(off.values["glow.enabled"], json!(true));
    let green = |drawn: &Drawn| at(&drawn.picture, BESIDE)[1];
    assert!(green(&glowing) > green(&off).saturating_add(20));
    let plain = draw(json!({"theme.name": "plain", "glow.enabled": true}));
    assert_eq!(plain.values["glow.enabled"], json!(false));
}

#[test]
fn the_preview_shows_opacity_dimming_and_particles() {
    let Some((_session, asker)) = start() else {
        return;
    };
    let draw = |more: Value| {
        let mut changes = json!({"theme.name": "plain", "shadow.enabled": false});
        let all = changes.as_object_mut().unwrap();
        all.extend(more.as_object().unwrap().clone());
        asker.draw(None, changes).unwrap().picture
    };
    let usual = draw(json!({}));
    let unfocused = (60, 45);
    assert_eq!(at(&usual, unfocused), RED);
    let dimmed = draw(json!({"dim.enabled": true, "dim.strength": 50}));
    assert!(at(&dimmed, unfocused)[0].abs_diff(128) <= 2);
    assert_eq!(at(&dimmed, FOCUSED_BAR), RED);
    let clear = draw(json!({"windows.inactive-opacity": 50}));
    assert!(at(&clear, unfocused)[0] < 200);
    let below = |file: &Path| {
        let picture = Picture::read(file);
        let mut all = (230..250).flat_map(|y| (320..880).map(move |x| (x, y)));
        let ground = picture.at(2, 248);
        all.any(|(x, y)| picture.at(x, y) != ground)
    };
    assert!(!below(&usual));
    let falling = json!({"particles.enabled": true, "particles.amount": 200});
    let falling = draw(falling);
    assert!(below(&falling));
    assert_eq!(at(&falling, FOCUSED_BAR), RED);
}

#[test]
fn themes_are_listed_and_questions_are_checked() {
    let Some((session, asker)) = start() else {
        return;
    };
    let listed = || {
        let description = asker.describe();
        let field = description.field("theme.name").unwrap();
        serde_json::to_value(field).unwrap()["options"].clone()
    };
    let find = |all: &Value, name: &str| {
        let all = all.as_array().unwrap().iter();
        all.clone().find(|option| option["value"] == name).cloned()
    };
    let all = listed();
    let glass = find(&all, "glass").unwrap();
    assert_eq!(
        (&glass["label"], &glass["group"]),
        (&json!("Glass"), &json!("Built in"))
    );
    assert_eq!(find(&all, "plain").unwrap()["group"], "Your own");
    assert_eq!(asker.describe().mistakes(), Vec::<String>::new());
    let file = session.folder.join("zestwm/themes/later.css");
    fs::write(file, "window { opacity: 0.5 }").unwrap();
    until("a new theme", || find(&listed(), "later"));
    let wrong = asker.draw(None, json!({"theme.name": "no-such"}));
    assert!(wrong.is_err());
    assert!(asker.call("Ask", Some("{\"say\": 1}")).is_err());
    let file = session.folder.join("zestwm/themes/broken.css");
    fs::write(file, "window { colour: red }").unwrap();
    until("a broken theme", || find(&listed(), "broken"));
    let broken = asker.draw(Some("broken"), json!({})).unwrap();
    assert!(broken.problem.unwrap().contains("broken.css"));
}

#[test]
fn a_new_stylesheet_opens_in_the_text_editor() {
    let Some((session, asker)) = start() else {
        return;
    };
    if Command::new("xdg-mime").arg("--version").output().is_err() {
        eprintln!("this test needs xdg-mime");
        return;
    }
    let write = |file: &str, text: &str| {
        let file = session.folder.join(file);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, text).unwrap();
        file
    };
    let list = "[Default Applications]\ntext/plain=own-editor.desktop\n";
    write("mimeapps.list", list);
    let entry = "[Desktop Entry]\nType=Application\nName=Own\nExec=cp -t . %F\nTerminal=true\n";
    write("data/applications/own-editor.desktop", entry);
    let terminal = write(
        "terminal",
        "#!/bin/sh\ncd \"$(dirname \"$0\")\" && shift && exec \"$@\"\n",
    );
    fs::set_permissions(&terminal, Permissions::from_mode(0o700)).unwrap();
    let config = format!("terminal = \"{}\"\n{PLAIN}", terminal.display());
    write("zestwm/config.toml", &config);
    session.ask("reload");
    asker.call("Run", Some("theme.new")).unwrap();
    until("the stylesheet in the editor", || {
        let opened = fs::read_to_string(session.folder.join("my-theme.css"));
        opened
            .is_ok_and(|text| text.contains("window:focus"))
            .then_some(())
    });
    asker.call("Run", Some("theme.new")).unwrap();
    let second = session.folder.join("zestwm/themes/my-theme-2.css");
    assert!(second.is_file());
    let drawn = asker.draw(Some("my-theme"), json!({})).unwrap();
    assert_eq!(
        (drawn.problem, &drawn.values["glow.enabled"]),
        (None, &json!(true))
    );
}
