use crate::binds::Action;
use crate::config::{self, BORDERS, Change, Config, DELAYS, GAPS, RATES};
use crate::displays::{self, Screen, Shared};
use crate::state::State;
use crate::text;
use serde_json::{Value, json};
use smithay::reexports::calloop::channel::{self, Event, Sender};
use std::path::{Path, PathBuf};
use std::time::Duration;
use zbus::Connection;
use zestshell_settings_protocol::service::{Provider, Tell, serve};
use zestshell_settings_protocol::{Changes, Description, Field, Group, Kind, PROTOCOL, Page};

const NAME: &str = "org.zest.Wm";
pub(crate) const COMMANDS: &str = "commands.";
const NEW_KEYS: &str = "new.keys";
const NEW_COMMAND: &str = "new.command";
const UNDONE_AFTER: Duration = Duration::from_secs(20);

pub enum Message {
    Reload,
    Tell(Tell),
}

pub struct Settings {
    file: PathBuf,
    displays: Shared,
    undone_after: Duration,
    sender: Option<Sender<Message>>,
}

fn range((min, max): (i32, i32), step: i32) -> (f64, f64, f64) {
    (min.into(), max.into(), step.into())
}

fn shortcuts(config: &Config) -> Page {
    let actions = Action::ALL.into_iter().map(|action| {
        Field::text(
            &format!("shortcuts.{}", action.name()),
            action.label(),
            config.keys_of(action),
            action.usual(),
        )
    });
    let commands = config
        .commands
        .iter()
        .map(|(keys, command)| Field::text(&format!("{COMMANDS}{keys}"), keys, command, ""));
    let new = vec![
        Field::text(NEW_KEYS, "Keys", "", "").help("Such as Super+E."),
        Field::text(NEW_COMMAND, "Command", "", ""),
    ];
    let groups = vec![
        Group::new("Windows", actions.collect())
            .note("Super, Alt, Ctrl, Shift and a key, with + between them. Empty turns it off."),
        Group::new("Programs", commands.collect()).note("An empty command removes the shortcut."),
        Group::new("Add a program", new),
    ];
    let groups = groups
        .into_iter()
        .filter(|group| !group.fields.is_empty())
        .collect();
    Page::new("Shortcuts", groups)
}

fn windows(config: &Config) -> Page {
    let (own, usual) = (&config.windows, config::Windows::default());
    let fields = vec![
        Field::number(
            "windows.gap",
            "Space between windows",
            own.gap.into(),
            usual.gap.into(),
            range(GAPS, 1),
        )
        .unit("px"),
        Field::number(
            "windows.border",
            "Border",
            own.border.into(),
            usual.border.into(),
            range(BORDERS, 1),
        )
        .unit("px"),
        colour(
            "windows.active",
            "Border with focus",
            &own.active,
            &usual.active,
        ),
        colour(
            "windows.inactive",
            "Border without focus",
            &own.inactive,
            &usual.inactive,
        ),
        Field::toggle(
            "windows.focus-follows-mouse",
            "Focus the window below the pointer",
            own.focus_follows_mouse,
            usual.focus_follows_mouse,
        ),
        Field::text("terminal", "Terminal", &config.terminal, "")
            .help("Empty uses $TERMINAL, or zestterm."),
    ];
    Page::new("Windows", vec![Group::new("", fields)])
}

fn colour(id: &str, label: &str, value: &str, usual: &str) -> Field {
    Field::new(id, label, value.into(), usual.into(), Kind::Colour)
}

fn keyboard(config: &Config) -> Page {
    let (own, usual) = (&config.keyboard, config::Keyboard::default());
    let fields = vec![
        Field::text("keyboard.layout", "Layout", &own.layout, "")
            .help("Codes such as us, de or za, separated by commas. Empty is us."),
        Field::text("keyboard.variant", "Variant", &own.variant, "")
            .help("Such as intl, one for each layout."),
        Field::text("keyboard.options", "Options", &own.options, "")
            .help("Such as grp:alt_shift_toggle to change the layout or caps:escape."),
        Field::number(
            "keyboard.repeat-delay",
            "Time until a key repeats",
            own.repeat_delay.into(),
            usual.repeat_delay.into(),
            range(DELAYS, 20),
        )
        .unit("ms"),
        Field::number(
            "keyboard.repeat-rate",
            "Repeats in a second",
            own.repeat_rate.into(),
            usual.repeat_rate.into(),
            range(RATES, 1),
        ),
    ];
    Page::new("Keyboard", vec![Group::new("", fields)])
}

fn pages(config: &Config, screens: &[Screen], is_tried: bool) -> Vec<Page> {
    let displays = config.displays.page(screens, is_tried);
    let others = [shortcuts(config), windows(config), keyboard(config)];
    displays.into_iter().chain(others).collect()
}

pub fn values(config: &Config, screens: &[Screen]) -> impl Iterator<Item = Value> {
    pages(config, screens, false)
        .into_iter()
        .flat_map(|page| page.groups)
        .flat_map(|group| group.fields)
        .filter(|field| !field.id.starts_with("new.") && !matches!(field.kind, Kind::Action { .. }))
        .map(|field| json!({"id": field.id, "value": field.value, "usual": field.usual}))
}

#[allow(clippy::cast_possible_truncation)]
fn written(value: &Value) -> Option<toml_edit::Value> {
    match value {
        Value::Bool(value) => Some((*value).into()),
        Value::Number(number) => number.as_f64().map(|number| (number.round() as i64).into()),
        Value::String(text) => Some(text.as_str().into()),
        _ => None,
    }
}

fn is_same(one: &Value, other: &Value) -> bool {
    one == other || one.is_number() && one.as_f64() == other.as_f64()
}

impl Settings {
    pub fn new(file: &Path, displays: Shared) -> Self {
        Self {
            file: file.to_owned(),
            displays,
            undone_after: UNDONE_AFTER,
            sender: None,
        }
    }

    fn load(&self) -> Result<Config, String> {
        let written = config::written(&self.file).map_err(text)?;
        Config::read(&self.displays.tried(&written)?)
    }

    fn try_out(&self, changes: Vec<Change>) {
        let number = self.displays.start(changes);
        let (displays, sender, time) = (
            self.displays.clone(),
            self.sender.clone(),
            self.undone_after,
        );
        std::thread::spawn(move || {
            std::thread::sleep(time);
            if displays.end_of(number)
                && let Some(sender) = sender
            {
                let _ = sender.send(Message::Reload);
            }
        });
    }

    fn send(&self, message: Message) {
        if let Some(sender) = &self.sender {
            let _ = sender.send(message);
        }
    }
}

impl Provider for Settings {
    fn describe(&mut self) -> Description {
        let (config, problem) = match self.load() {
            Ok(config) => (config, None),
            Err(error) => (
                Config::default(),
                Some(format!("{}: {error}", self.file.display())),
            ),
        };
        Description {
            protocol: PROTOCOL,
            problem,
            pages: pages(&config, &self.displays.screens(), self.displays.is_tried()),
        }
    }

    fn apply(&mut self, changes: Changes) -> Result<(), String> {
        let description = self.describe();
        let mut wanted = description.settled(changes)?;
        let mut new = |id: &str| {
            wanted
                .remove(id)
                .and_then(|value| value.as_str().map(|text| text.trim().to_owned()))
                .unwrap_or_default()
        };
        let (keys, command) = (new(NEW_KEYS), new(NEW_COMMAND));
        if keys.is_empty() != command.is_empty() {
            return Err("a new shortcut needs keys and a command".into());
        }
        if description.field(&format!("{COMMANDS}{keys}")).is_some() {
            return Err(format!("{keys} is used for two things"));
        }
        let now = self.load()?.displays;
        let changes = wanted.iter().map(|(id, value)| {
            let is_usual = description
                .field(id)
                .is_some_and(|field| is_same(&field.usual, value));
            let value = if displays::is_own(id) {
                now.written(id, value)
            } else {
                written(value)
            };
            (id.clone(), value.filter(|_| !is_usual))
        });
        let (risky, mut changes): (Vec<Change>, Vec<Change>) =
            changes.partition(|(id, _)| displays::is_risky(id));
        if !keys.is_empty() {
            changes.push((format!("{COMMANDS}{keys}"), Some(command.into())));
        }
        let before = config::written(&self.file).map_err(text)?;
        let after = config::changed(&before, &changes)?;
        let trial = [self.displays.trial(), risky.clone()].concat();
        let kept = Config::read(&after)?.displays;
        let tried = Config::read(&config::changed(&after, &trial)?)?.displays;
        if !risky.is_empty() && !tried.leaves_one_on(&self.displays.screens()) {
            return Err("one screen has to stay in use".into());
        }
        if after != before {
            config::save(&self.file, &after).map_err(text)?;
        }
        if tried == kept {
            self.displays.end();
        } else if !risky.is_empty() {
            self.try_out(risky);
        }
        self.send(Message::Reload);
        Ok(())
    }

    fn run(&mut self, id: &str) -> Result<(), String> {
        match id {
            displays::KEEP => {
                let trial = self.displays.trial();
                if !trial.is_empty() {
                    let before = config::written(&self.file).map_err(text)?;
                    let after = config::changed(&before, &trial)?;
                    config::save(&self.file, &after).map_err(text)?;
                }
            }
            displays::UNDO => {}
            _ => return Err(format!("{id} is not known")),
        }
        self.displays.end();
        self.send(Message::Reload);
        Ok(())
    }

    fn connect(&mut self, tell: Tell) {
        self.send(Message::Tell(tell));
    }
}

async fn stay(settings: Settings) -> zbus::Result<()> {
    let bus = Connection::session().await?;
    serve(&bus, NAME, settings).await?;
    std::future::pending().await
}

fn serve_settings(settings: Settings) -> Result<(), String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(text)?
        .block_on(stay(settings))
        .map_err(text)
}

impl State {
    pub fn offer_settings(&mut self, file: PathBuf) -> Result<(), String> {
        let (sender, messages) = channel::channel();
        self.handle
            .insert_source(messages, |event, (), state| match event {
                Event::Msg(Message::Reload) => state.reload(),
                Event::Msg(Message::Tell(tell)) => state.tell = Some(tell),
                Event::Closed => {}
            })
            .map_err(text)?;
        let settings = Settings {
            sender: Some(sender),
            ..Settings::new(&file, self.displays.clone())
        };
        self.file = Some(file);
        self.reload();
        std::thread::spawn(move || {
            if let Err(error) = serve_settings(settings) {
                eprintln!("zestwm: no connection to the settings app: {error}");
            }
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::displays::Shape;
    use std::fs;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder = format!("zestwm-{name}-{}", std::process::id());
            Self(std::env::temp_dir().join(folder))
        }

        fn settings(&self) -> Settings {
            Settings::new(&self.0.join("zestwm/config.toml"), Shared::default())
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn apply(settings: &mut Settings, changes: Value) -> Result<(), String> {
        settings.apply(serde_json::from_value(changes).unwrap())
    }

    fn value(settings: &mut Settings, id: &str) -> Value {
        settings.describe().field(id).unwrap().value.clone()
    }

    #[test]
    fn the_description_has_no_mistakes() {
        let folder = Folder::new("description");
        let description = folder.settings().describe();
        assert_eq!(description.mistakes(), Vec::<String>::new());
        assert_eq!(description.problem, None);
    }

    #[test]
    fn changes_are_kept_and_usual_values_are_removed() {
        let folder = Folder::new("changes");
        let mut settings = folder.settings();
        let changes = json!({"windows.gap": 20, "windows.active": "#ff0000", "shortcuts.close": "Super+C", "keyboard.layout": "de"});
        apply(&mut settings, changes).unwrap();
        assert_eq!(value(&mut settings, "windows.gap"), json!(20.0));
        assert_eq!(value(&mut settings, "shortcuts.close"), json!("Super+C"));
        let changes = json!({"windows.gap": 12, "windows.active": null, "shortcuts.close": null, "keyboard.layout": ""});
        apply(&mut settings, changes).unwrap();
        assert_eq!(fs::read_to_string(&settings.file).unwrap().trim(), "");
    }

    #[test]
    fn programs_get_a_shortcut() {
        let folder = Folder::new("programs");
        let mut settings = folder.settings();
        assert!(apply(&mut settings, json!({"new.keys": "Super+E"})).is_err());
        let new = json!({"new.keys": "Super+E", "new.command": "zestfiles --new"});
        apply(&mut settings, new.clone()).unwrap();
        assert!(apply(&mut settings, new).is_err());
        let id = "commands.Super+E";
        assert_eq!(value(&mut settings, id), json!("zestfiles --new"));
        apply(&mut settings, json!({ id: "" })).unwrap();
        assert!(settings.describe().field(id).is_none());
    }

    fn screen(name: &str, can_vrr: bool) -> Screen {
        let mode = |width, height, refresh, is_preferred| Shape {
            width,
            height,
            refresh,
            is_preferred,
        };
        Screen {
            name: name.into(),
            model: "Test".into(),
            modes: vec![
                mode(2560, 1440, 119_998, true),
                mode(2560, 1440, 59_951, false),
                mode(1920, 1080, 60_000, false),
            ],
            can_vrr,
            ..Screen::default()
        }
    }

    fn with_screens(folder: &Folder) -> Settings {
        let settings = folder.settings();
        let screens = vec![screen("DP-1", false), screen("DP-3", true)];
        settings.displays.set_screens(screens);
        settings
    }

    fn file(settings: &Settings) -> String {
        config::written(&settings.file).unwrap()
    }

    fn can_keep(settings: &mut Settings) -> bool {
        let description = settings.describe();
        let kind = &description.field(displays::KEEP).unwrap().kind;
        matches!(kind, Kind::Action { disabled, .. } if !disabled)
    }

    #[test]
    fn displays_are_only_shown_when_there_are_screens() {
        let folder = Folder::new("displays");
        let titles = |settings: &mut Settings| -> Vec<String> {
            let pages = settings.describe().pages.into_iter();
            pages.map(|page| page.title).collect()
        };
        let mut settings = folder.settings();
        assert_eq!(titles(&mut settings), ["Shortcuts", "Windows", "Keyboard"]);
        let mut settings = with_screens(&folder);
        assert_eq!(titles(&mut settings)[0], "Displays");
        assert_eq!(settings.describe().mistakes(), Vec::<String>::new());
        assert!(!can_keep(&mut settings));
    }

    #[test]
    fn the_main_screen_and_the_arrangement_are_kept_at_once() {
        let folder = Folder::new("main");
        let mut settings = with_screens(&folder);
        let order = json!([["DP-3"], ["DP-1"]]);
        let changes = json!({"displays.main": "DP-1", "displays.arrangement": order});
        apply(&mut settings, changes).unwrap();
        assert!(!can_keep(&mut settings));
        assert_eq!(value(&mut settings, "displays.main"), json!("DP-1"));
        assert_eq!(value(&mut settings, "displays.arrangement"), order);
        assert_eq!(
            file(&settings),
            "[displays]\narrangement = [[\"DP-3\"], [\"DP-1\"]]\nmain = \"DP-1\"\n"
        );
        apply(&mut settings, json!({"displays.main": null})).unwrap();
        assert_eq!(value(&mut settings, "displays.main"), Value::Null);
    }

    #[test]
    fn a_new_mode_is_tried_before_it_is_kept() {
        let folder = Folder::new("tried");
        let mut settings = with_screens(&folder);
        let changes = json!({
            "displays.DP-3.mode": "2560x1440@59.95", "displays.DP-3.scale": "1.25",
            "displays.DP-3.rotation": "90", "displays.DP-3.vrr": true, "windows.gap": 20,
        });
        apply(&mut settings, changes).unwrap();
        assert!(can_keep(&mut settings));
        assert_eq!(value(&mut settings, "displays.DP-3.scale"), json!("1.25"));
        assert_eq!(file(&settings), "[windows]\ngap = 20\n");
        apply(&mut settings, json!({"windows.gap": null})).unwrap();
        apply(&mut settings, json!({"displays.DP-3.vrr": false})).unwrap();
        assert_eq!(value(&mut settings, "displays.DP-3.rotation"), json!("90"));
        settings.run(displays::KEEP).unwrap();
        assert!(!can_keep(&mut settings));
        assert_eq!(
            file(&settings),
            "[displays.DP-3]\nmode = \"2560x1440@59.95\"\nrotation = 90\nscale = 1.25\n"
        );
    }

    #[test]
    fn a_new_mode_goes_back_when_it_is_not_kept() {
        let folder = Folder::new("undone");
        let mut settings = with_screens(&folder);
        let id = "displays.DP-1.scale";
        apply(&mut settings, json!({ id: "2" })).unwrap();
        settings.run(displays::UNDO).unwrap();
        assert_eq!(value(&mut settings, id), json!("1"));
        apply(&mut settings, json!({ id: "2" })).unwrap();
        apply(&mut settings, json!({ id: "1" })).unwrap();
        assert!(!can_keep(&mut settings));
        settings.undone_after = Duration::from_millis(300);
        apply(&mut settings, json!({ id: "2" })).unwrap();
        assert_eq!(value(&mut settings, id), json!("2"));
        std::thread::sleep(Duration::from_millis(200));
        apply(&mut settings, json!({"displays.DP-1.rotation": "180"})).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(value(&mut settings, id), json!("2"));
        std::thread::sleep(Duration::from_millis(250));
        assert_eq!(value(&mut settings, id), json!("1"));
        assert_eq!(value(&mut settings, "displays.DP-1.rotation"), json!("0"));
        assert!(!settings.file.exists());
    }

    #[test]
    fn one_screen_stays_in_use() {
        let folder = Folder::new("one");
        let mut settings = with_screens(&folder);
        apply(&mut settings, json!({"displays.DP-1.on": false})).unwrap();
        let shown = value(&mut settings, "displays.arrangement");
        assert_eq!(shown, json!([["DP-3"]]));
        assert!(apply(&mut settings, json!({"displays.DP-3.on": false})).is_err());
        assert_eq!(value(&mut settings, "displays.DP-3.on"), json!(true));
    }

    #[test]
    fn a_wrong_change_changes_nothing() {
        let folder = Folder::new("wrong");
        let mut settings = folder.settings();
        for changes in [
            json!({"windows.gap": 20, "shortcuts.close": "Super+F"}),
            json!({"windows.gap": 20, "keyboard.layout": "nowhere"}),
            json!({"windows.gap": 900}),
            json!({"unknown": 1}),
        ] {
            assert!(apply(&mut settings, changes).is_err());
        }
        assert!(!settings.file.exists());
    }

    #[test]
    fn a_broken_file_is_told_and_kept() {
        let folder = Folder::new("broken");
        let mut settings = folder.settings();
        config::save(&settings.file, "windows = 3").unwrap();
        assert!(settings.describe().problem.is_some());
        assert!(apply(&mut settings, json!({"windows.gap": 20})).is_err());
        assert_eq!(fs::read_to_string(&settings.file).unwrap(), "windows = 3");
    }
}
