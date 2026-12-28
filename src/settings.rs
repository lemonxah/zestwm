use crate::binds::Action;
use crate::config::{
    self, BLUR_PASSES, BLUR_SIZES, BORDERS, Change, Config, DELAYS, FALLOFFS, GAPS, NOISES,
    OPACITIES, Opening, PACES, PERCENTS, RATES, ROUNDINGS, SHADOW_RANGES, SPEEDS, Switching,
};
use crate::displays::{self, Screen, Shared};
use crate::motion::Curve;
use crate::picker::{Format, SIZES, ZOOMS};
use crate::state::State;
use crate::text;
use serde_json::{Value, json};
use smithay::reexports::calloop::channel::{self, Event, Sender};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;
use zbus::Connection;
use zestshell_settings_protocol::service::{Provider, Tell, serve};
use zestshell_settings_protocol::{
    Changes, Choice, Description, Field, Group, Kind, PROTOCOL, Page,
};

const NAME: &str = "org.zest.Wm";
const COMMANDS: Listed = Listed {
    table: "commands.",
    name: "new.keys",
    value: "new.command",
    wants: "a new shortcut needs keys and a command",
};
const STARTUP: Listed = Listed {
    table: "startup.",
    name: "new.name",
    value: "new.program",
    wants: "a new program needs a name and a command",
};
const RULES: Listed = Listed {
    table: "rules.",
    name: "new.app",
    value: "new.workspace",
    wants: "a new rule needs an app and a workspace",
};
const ENVIRONMENT: Listed = Listed {
    table: "environment.",
    name: "new.variable",
    value: "new.value",
    wants: "a new variable needs a name and a value",
};
const LISTS: [Listed; 4] = [COMMANDS, STARTUP, RULES, ENVIRONMENT];
const EXAMPLE: [u8; 3] = [0, 217, 251];
const UNDONE_AFTER: Duration = Duration::from_secs(20);

#[derive(Clone, Copy)]
struct Listed {
    table: &'static str,
    name: &'static str,
    value: &'static str,
    wants: &'static str,
}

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

impl Listed {
    fn id(self, name: &str) -> String {
        format!("{}{name}", self.table)
    }

    fn fields<V: ToString>(self, entries: &BTreeMap<String, V>) -> Vec<Field> {
        let field = |(name, value): (&String, &V)| {
            Field::text(&self.id(name), name, &value.to_string(), "")
        };
        entries.iter().map(field).collect()
    }
}

pub(crate) fn is_listed(id: &str) -> bool {
    LISTS.iter().any(|list| id.starts_with(list.table))
}

fn listed(title: &str, groups: Vec<Group>) -> Page {
    let is_used = |group: &Group| !group.fields.is_empty();
    Page::new(title, groups.into_iter().filter(is_used).collect())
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
    let new = vec![
        Field::text(COMMANDS.name, "Keys", "", "").help("Such as Super+E."),
        Field::text(COMMANDS.value, "Command", "", ""),
    ];
    let groups = vec![
        Group::new("Windows", actions.collect())
            .note("Super, Alt, Ctrl, Shift and a key, with + between them. Empty turns it off."),
        Group::new("Programs", COMMANDS.fields(&config.commands))
            .note("An empty command removes the shortcut."),
        Group::new("Add a program", new),
    ];
    listed("Shortcuts", groups)
}

fn number(id: &str, label: &str, (own, usual): (i32, i32), range: (f64, f64, f64)) -> Field {
    Field::number(id, label, own.into(), usual.into(), range)
}

fn windows(config: &Config) -> Page {
    let (own, usual) = (&config.windows, config::Windows::default());
    let layout = vec![
        number(
            "windows.gap",
            "Space between windows",
            (own.gap, usual.gap),
            range(GAPS, 1),
        )
        .unit("px"),
        number(
            "windows.outer-gap",
            "Space to the edges of the screen",
            (own.outer_gap, usual.outer_gap),
            range(GAPS, 1),
        )
        .unit("px"),
    ];
    let look = vec![
        number(
            "windows.rounding",
            "Rounded corners",
            (own.rounding, usual.rounding),
            range(ROUNDINGS, 1),
        )
        .unit("px")
        .help("The radius of the corners. 0 makes them square."),
        number(
            "windows.border",
            "Border",
            (own.border, usual.border),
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
        number(
            "windows.opacity",
            "Opacity with focus",
            (own.opacity, usual.opacity),
            range(OPACITIES, 1),
        )
        .unit("%"),
        number(
            "windows.inactive-opacity",
            "Opacity without focus",
            (own.inactive_opacity, usual.inactive_opacity),
            range(OPACITIES, 1),
        )
        .unit("%"),
    ];
    let use_of = vec![
        Field::toggle(
            "windows.focus-follows-mouse",
            "Focus the window below the pointer",
            own.focus_follows_mouse,
            usual.focus_follows_mouse,
        ),
        Field::toggle(
            "windows.resize-on-border",
            "Drag the border to change the size",
            own.resize_on_border,
            usual.resize_on_border,
        ),
        Field::text("terminal", "Terminal", &config.terminal, "")
            .help("Empty uses $TERMINAL, or zestterm."),
    ];
    let groups = vec![
        Group::new("Gaps", layout),
        Group::new("Look", look).note("Windows in fullscreen have no border, corners or opacity."),
        Group::new("Use", use_of),
    ];
    Page::new("Windows", groups)
}

fn effects(config: &Config) -> Page {
    let (shadow, plain) = (&config.shadow, config::Shadow::default());
    let shadows = vec![
        Field::toggle("shadow.enabled", "Shadows", shadow.enabled, plain.enabled),
        number(
            "shadow.range",
            "Size",
            (shadow.range, plain.range),
            range(SHADOW_RANGES, 1),
        )
        .unit("px"),
        number(
            "shadow.falloff",
            "Falloff",
            (shadow.falloff, plain.falloff),
            range(FALLOFFS, 1),
        )
        .help("Higher values keep the shadow closer to the window."),
        number(
            "shadow.opacity",
            "Strength",
            (shadow.opacity, plain.opacity),
            range(PERCENTS, 1),
        )
        .unit("%"),
        colour("shadow.colour", "Colour", &shadow.colour, &plain.colour),
    ];
    let (own, usual) = (&config.blur, config::Blur::default());
    let blur = vec![
        Field::toggle(
            "blur.windows",
            "Blur behind windows",
            own.windows,
            usual.windows,
        )
        .help("Seen through windows that are not opaque."),
        Field::toggle(
            "blur.panels",
            "Blur behind panels",
            own.panels,
            usual.panels,
        )
        .help("Such as the bar, the launcher and notifications."),
        number(
            "blur.size",
            "Size",
            (own.size, usual.size),
            range(BLUR_SIZES, 1),
        ),
        number(
            "blur.passes",
            "Passes",
            (own.passes, usual.passes),
            range(BLUR_PASSES, 1),
        )
        .help("Each pass doubles the reach of the blur."),
        number(
            "blur.vibrancy",
            "Stronger colours",
            (own.vibrancy, usual.vibrancy),
            range(PERCENTS, 1),
        )
        .unit("%"),
        number(
            "blur.noise",
            "Noise",
            (own.noise, usual.noise),
            range(NOISES, 1),
        )
        .unit("%"),
    ];
    let panels = vec![
        Field::text(
            "panels.plain",
            "Panels without effects",
            &config.panels.plain,
            &config::Panels::default().plain,
        )
        .help("Names of panels that get no blur and no animation, separated by commas."),
    ];
    let groups = vec![
        Group::new("Shadows", shadows),
        Group::new("Blur", blur),
        Group::new("Panels", panels),
    ];
    Page::new("Effects", groups)
}

fn animations(config: &Config) -> Page {
    let (own, usual) = (&config.animations, config::Animations::default());
    let all = vec![
        Field::toggle(
            "animations.enabled",
            "Animations",
            own.enabled,
            usual.enabled,
        ),
        number(
            "animations.speed",
            "Speed",
            (own.speed, usual.speed),
            range(PACES, 10),
        )
        .unit("%"),
        Field::choice(
            "animations.curve",
            "Movement",
            own.curve.name(),
            usual.curve.name(),
            Curve::ALL
                .map(|curve| Choice::new(curve.name(), curve.label()))
                .into(),
        ),
    ];
    let kinds = vec![
        Field::choice(
            "animations.windows",
            "Windows that open and close",
            own.windows.name(),
            usual.windows.name(),
            Opening::ALL
                .map(|(_, name, label)| Choice::new(name, label))
                .into(),
        ),
        Field::toggle(
            "animations.movement",
            "Windows that move or change size",
            own.movement,
            usual.movement,
        ),
        Field::choice(
            "animations.workspaces",
            "Change of workspace",
            own.workspaces.name(),
            usual.workspaces.name(),
            Switching::ALL
                .map(|(_, name, label)| Choice::new(name, label))
                .into(),
        ),
        Field::toggle(
            "animations.panels",
            "Panels that open and close",
            own.panels,
            usual.panels,
        ),
    ];
    Page::new(
        "Animations",
        vec![Group::new("", all), Group::new("Kinds", kinds)],
    )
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
        Field::text(
            "keyboard.repeated-shortcuts",
            "Shortcuts that repeat",
            &own.repeated_shortcuts,
            "",
        )
        .help("They repeat while the keys are held. Such as Super+F11, Super+F12."),
        Field::text(
            "keyboard.locked-shortcuts",
            "Shortcuts for the lock screen",
            &own.locked_shortcuts,
            "",
        )
        .help("They also work while the screen is locked. Media keys always do."),
    ];
    Page::new("Keyboard", vec![Group::new("", fields)])
}

fn pointer(config: &Config) -> Page {
    let (own, usual) = (&config.pointer, config::Pointer::default());
    let fields = vec![
        Field::toggle(
            "pointer.hardware-cursor",
            "Hardware cursor",
            own.hardware_cursor,
            usual.hardware_cursor,
        )
        .help("The graphics card draws the pointer. Turn it off if the pointer flickers or is missing."),
        Field::number(
            "pointer.speed",
            "Speed",
            own.speed.into(),
            usual.speed.into(),
            range(SPEEDS, 5),
        )
        .unit("%"),
        Field::toggle(
            "pointer.acceleration",
            "Faster movements go further",
            own.acceleration,
            usual.acceleration,
        ),
        Field::toggle(
            "pointer.natural-scroll",
            "Reverse the scroll direction",
            own.natural_scroll,
            usual.natural_scroll,
        ),
        Field::toggle("pointer.tap", "Tap a touchpad to click", own.tap, usual.tap),
    ];
    Page::new("Mouse", vec![Group::new("", fields)])
}

fn startup(config: &Config) -> Page {
    let new = vec![
        Field::text(STARTUP.name, "Name", "", "").help("Such as bar."),
        Field::text(STARTUP.value, "Command", "", ""),
    ];
    let variable = vec![
        Field::text(ENVIRONMENT.name, "Name", "", "").help("Such as QT_QPA_PLATFORMTHEME."),
        Field::text(ENVIRONMENT.value, "Value", "", ""),
    ];
    let groups = vec![
        Group::new("Programs", STARTUP.fields(&config.startup))
            .note("They start with the session. An empty command removes the program."),
        Group::new("Add a program", new),
        Group::new("Environment", ENVIRONMENT.fields(&config.environment))
            .note("Programs started from now on get these variables. Empty removes the variable."),
        Group::new("Add a variable", variable),
    ];
    listed("Startup", groups)
}

fn rules(config: &Config) -> Page {
    let new = vec![
        Field::text(RULES.name, "App", "", "")
            .help("The class that zwmctl clients shows, such as discord."),
        Field::text(RULES.value, "Workspace", "", "").help("Such as 7."),
    ];
    let fullscreen = vec![
        Field::text(
            "windows.over-fullscreen",
            "Apps that open windows above themselves",
            &config.windows.over_fullscreen,
            &config::Windows::default().over_fullscreen,
        )
        .help("While the app is in fullscreen, its new windows float above it. Classes from zwmctl clients, separated by commas."),
    ];
    let groups = vec![
        Group::new("Workspaces of apps", RULES.fields(&config.rules))
            .note("New windows of the app open there. An empty workspace removes the rule."),
        Group::new("Add an app", new),
        Group::new("Fullscreen", fullscreen),
    ];
    listed("Apps", groups)
}

fn picker(config: &Config) -> Page {
    let (own, usual) = (&config.picker, config::Picker::default());
    let formats = Format::ALL.map(|format| Choice::new(format.name(), format.write(EXAMPLE)));
    let fields = vec![
        Field::choice(
            "picker.format",
            "Colours are copied as",
            own.format.name(),
            usual.format.name(),
            formats.into(),
        ),
        Field::number(
            "picker.zoom",
            "Magnification",
            own.zoom.into(),
            usual.zoom.into(),
            range(ZOOMS, 1),
        )
        .help("The mouse wheel changes it while you pick."),
        Field::number(
            "picker.size",
            "Size of the lens",
            own.size.into(),
            usual.size.into(),
            range(SIZES, 10),
        )
        .unit("px"),
    ];
    Page::new("Colour picker", vec![Group::new("", fields)])
}

fn pages(config: &Config, screens: &[Screen], is_tried: bool) -> Vec<Page> {
    let displays = config.displays.page(screens, is_tried);
    let others = [
        shortcuts(config),
        windows(config),
        effects(config),
        animations(config),
        keyboard(config),
        pointer(config),
        startup(config),
        rules(config),
        picker(config),
    ];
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

fn listed_value(id: &str, text: &str) -> Result<toml_edit::Value, String> {
    if !id.starts_with(RULES.table) {
        return Ok(text.into());
    }
    let number: Result<u32, _> = text.trim().parse();
    match number {
        Ok(number) if number > 0 => Ok(i64::from(number).into()),
        _ => Err(format!("{text} is not the number of a workspace")),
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
        let mut added: Vec<Change> = Vec::new();
        for list in LISTS {
            let (name, value) = (new(list.name), new(list.value));
            if name.is_empty() != value.is_empty() {
                return Err(list.wants.into());
            }
            let id = list.id(&name);
            if description.field(&id).is_some() {
                return Err(format!("{name} is there already"));
            }
            if !name.is_empty() {
                let value = listed_value(&id, &value)?;
                added.push((id, Some(value)));
            }
        }
        for (id, value) in &wanted {
            if let Some(text) = value.as_str().filter(|text| !text.is_empty())
                && is_listed(id)
            {
                listed_value(id, text)?;
            }
        }
        let now = self.load()?.displays;
        let changes = wanted.iter().map(|(id, value)| {
            let is_usual = description
                .field(id)
                .is_some_and(|field| is_same(&field.usual, value));
            let value = if displays::is_own(id) {
                now.written(id, value)
            } else {
                match value.as_str().filter(|_| is_listed(id)) {
                    Some(text) => listed_value(id, text).ok(),
                    None => written(value),
                }
            };
            (id.clone(), value.filter(|_| !is_usual))
        });
        let (risky, mut changes): (Vec<Change>, Vec<Change>) =
            changes.partition(|(id, _)| displays::is_risky(id));
        changes.append(&mut added);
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
    pub(crate) fn read_settings(&mut self, file: PathBuf) {
        self.file = Some(file);
        self.reload();
    }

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
        self.read_settings(file);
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

    #[test]
    fn apps_and_variables_are_added_and_removed() {
        let folder = Folder::new("rules");
        let mut settings = folder.settings();
        for changes in [
            json!({"new.app": "discord"}),
            json!({"new.app": "discord", "new.workspace": "seven"}),
            json!({"new.app": "discord", "new.workspace": "0"}),
            json!({"new.variable": "A=B", "new.value": "c"}),
        ] {
            assert!(apply(&mut settings, changes).is_err());
        }
        let new = json!({
            "new.app": "org.telegram.desktop", "new.workspace": "7",
            "new.variable": "GBM_BACKEND", "new.value": "nvidia-drm",
        });
        apply(&mut settings, new).unwrap();
        let id = "rules.org.telegram.desktop";
        assert_eq!(value(&mut settings, id), json!("7"));
        assert!(apply(&mut settings, json!({ id: "x" })).is_err());
        apply(&mut settings, json!({ id: "8" })).unwrap();
        let config = Config::read(&file(&settings)).unwrap();
        assert_eq!(config.rules["org.telegram.desktop"], 8);
        assert_eq!(config.environment["GBM_BACKEND"], "nvidia-drm");
        assert_eq!(settings.describe().mistakes(), Vec::<String>::new());
        let nothing = json!({ id: "", "environment.GBM_BACKEND": "" });
        apply(&mut settings, nothing).unwrap();
        assert_eq!(file(&settings).trim(), "");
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
        let usual = [
            "Shortcuts",
            "Windows",
            "Effects",
            "Animations",
            "Keyboard",
            "Mouse",
            "Startup",
            "Apps",
            "Colour picker",
        ];
        assert_eq!(titles(&mut settings), usual);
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
            "displays.DP-3.rotation": "90", "displays.DP-3.vrr": "always", "windows.gap": 20,
        });
        apply(&mut settings, changes).unwrap();
        assert!(can_keep(&mut settings));
        assert_eq!(value(&mut settings, "displays.DP-3.scale"), json!("1.25"));
        assert_eq!(file(&settings), "[windows]\ngap = 20\n");
        apply(&mut settings, json!({"windows.gap": null})).unwrap();
        apply(&mut settings, json!({"displays.DP-3.vrr": "off"})).unwrap();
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
        settings.undone_after = Duration::from_millis(1200);
        apply(&mut settings, json!({ id: "2" })).unwrap();
        assert_eq!(value(&mut settings, id), json!("2"));
        std::thread::sleep(Duration::from_millis(700));
        apply(&mut settings, json!({"displays.DP-1.rotation": "180"})).unwrap();
        std::thread::sleep(Duration::from_millis(700));
        assert_eq!(value(&mut settings, id), json!("2"));
        std::thread::sleep(Duration::from_millis(600));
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
