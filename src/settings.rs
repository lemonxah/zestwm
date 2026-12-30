use crate::binds::Action;
use crate::config::{
    self, ANGLES, BAR_HEIGHTS, BLUR_PASSES, BLUR_SIZES, BORDERS, Change, Config, DELAYS, FALLOFFS,
    FINGERS, GAPS, NOISES, OPACITIES, Opening, PACES, PERCENTS, RATES, ROUNDINGS, SHADOW_RANGES,
    SPEEDS, Side, Switching,
};
use crate::devices;
use crate::displays::{self, Shared};
use crate::layouts::{Layout, Way};
use crate::motion::Curve;
use crate::picker::{Format, SIZES, ZOOMS};
use crate::portal::{self, Portal};
use crate::registered::{self, Registered, spelled, title_of};
use crate::rules;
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

const SETTINGS: &str = "zestshell-settings";
const WORKSPACES: &str = "workspaces.";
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
    Registered,
    Show,
    Tell(Tell),
}

pub struct Settings {
    file: PathBuf,
    displays: Shared,
    registered: Registered,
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
        || [devices::ID, rules::TABLE, WORKSPACES]
            .iter()
            .any(|table| id.starts_with(table))
}

fn listed(title: &str, groups: Vec<Group>) -> Page {
    let is_used = |group: &Group| !group.fields.is_empty();
    Page::new(title, groups.into_iter().filter(is_used).collect())
}

fn app_shortcuts(config: &Config, registered: &Registered) -> Vec<Group> {
    let mut apps: BTreeMap<String, Vec<Field>> = BTreeMap::new();
    let running = registered.listed();
    for own in &running {
        let keys = config.app_shortcuts.get(&own.name);
        let field = Field::text(
            &format!("{}{}", registered::TABLE, own.name),
            &own.asked.label,
            keys.map_or("", String::as_str),
            "",
        );
        let field = match spelled(&own.asked.suggested) {
            Some(suggested) => field.help(format!("Suggested: {suggested}")),
            None => field,
        };
        apps.entry(title_of(&own.app)).or_default().push(field);
    }
    for (name, keys) in &config.app_shortcuts {
        let is_running = running.iter().any(|own| own.name == *name);
        if is_running || keys.is_empty() {
            continue;
        }
        let (app, id) = name.split_once(':').unwrap_or(("", name));
        let id_of_field = format!("{}{name}", registered::TABLE);
        let field = Field::text(&id_of_field, id, keys, "").help("The program is not running.");
        apps.entry(title_of(app)).or_default().push(field);
    }
    let groups = apps.into_iter().map(|(app, fields)| {
        Group::new(&app, fields)
            .note("The program asked for these global shortcuts. They work while other windows have the focus. Empty turns one off.")
    });
    groups.collect()
}

fn shortcuts(config: &Config, registered: &Registered) -> Page {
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
    let groups = groups.into_iter().chain(app_shortcuts(config, registered));
    listed("Shortcuts", groups.collect())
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
        Field::toggle(
            "x11.sharp",
            "Sharp X11 programs on scaled screens",
            config.x11.sharp,
            config::X11::default().sharp,
        )
        .help("X11 programs draw with all pixels and choose their own size. Turn it off if a program is too small: it is then enlarged and less sharp."),
    ];
    let groups = vec![
        Group::new("Gaps", layout),
        Group::new("Look", look).note("Windows in fullscreen have no border, corners or opacity."),
        Group::new("Colour gradient", gradient(config))
            .note("The border with focus goes from its own colour over the middle to the end."),
        Group::new("Use", use_of),
    ];
    Page::new("Windows", groups)
}

fn layouts(config: &Config) -> Page {
    let (own, usual) = (&config.layout, config::Layouts::default());
    let modes = || Way::ALL.map(|(_, name, label)| Choice::new(name, label));
    let tiles = || Layout::ALL.map(|(_, name, label)| Choice::new(name, label));
    let start = vec![
        Field::choice(
            "layout.mode",
            "Mode",
            own.mode.name(),
            usual.mode.name(),
            modes().into(),
        ),
        Field::choice(
            "layout.tiles",
            "Layout for tiles",
            own.tiles.name(),
            usual.tiles.name(),
            tiles().into(),
        ),
    ];
    let spaces = (1..=9).map(|number| {
        let own = config.workspaces.get(&number.to_string());
        let own = own.map_or("", String::as_str);
        let both = tiles().into_iter().chain(modes().into_iter().skip(1));
        let options = [Choice::new("", "As above")].into_iter().chain(both);
        Field::choice(
            &format!("{WORKSPACES}{number}"),
            &format!("Workspace {number}"),
            own,
            "",
            options.collect(),
        )
    });
    let (own, usual) = (&config.bars, config::Bars::default());
    let bars = vec![
        number(
            "bars.height",
            "Height",
            (own.height, usual.height),
            range(BAR_HEIGHTS, 1),
        )
        .unit("px"),
        Field::choice(
            "bars.buttons",
            "Side of the buttons",
            own.buttons.name(),
            usual.buttons.name(),
            Side::ALL
                .map(|(_, name, label)| Choice::new(name, label))
                .into(),
        ),
        Field::toggle(
            "bars.tabs",
            "Titles above tiles with tabs",
            own.tabs,
            usual.tabs,
        )
        .help("Off shows small marks above the window."),
        colour("bars.active", "Bar with focus", &own.active, &usual.active),
        colour(
            "bars.inactive",
            "Bar without focus",
            &own.inactive,
            &usual.inactive,
        ),
        colour("bars.text", "Text with focus", &own.text, &usual.text),
        colour(
            "bars.inactive-text",
            "Text without focus",
            &own.inactive_text,
            &usual.inactive_text,
        ),
    ];
    let groups = vec![
        Group::new("All workspaces", start)
            .note("What a workspace starts with. Shortcuts change it until the session ends."),
        Group::new("Single workspaces", spaces.collect()),
        Group::new("Title bars", bars).note(
            "In stacked mode for programs that do not draw their own, and in tabbed mode. A window rule decides for a single program.",
        ),
    ];
    Page::new("Layout", groups)
}

fn gradient(config: &Config) -> Vec<Field> {
    let (own, usual) = (&config.gradient, config::Gradient::default());
    vec![
        Field::toggle("gradient.enabled", "Gradient", own.enabled, usual.enabled),
        colour("gradient.middle", "Middle", &own.middle, &usual.middle),
        colour("gradient.end", "End", &own.end, &usual.end),
        number(
            "gradient.angle",
            "Angle",
            (own.angle, usual.angle),
            range(ANGLES, 1),
        )
        .unit("°")
        .help("0 goes from left to right, 90 from top to bottom."),
    ]
}

fn glow(config: &Config) -> Vec<Field> {
    let (own, usual) = (&config.glow, config::Glow::default());
    vec![
        Field::toggle("glow.enabled", "Glow", own.enabled, usual.enabled)
            .help("Around the window with focus."),
        number(
            "glow.range",
            "Size",
            (own.range, usual.range),
            range(SHADOW_RANGES, 1),
        )
        .unit("px"),
        number(
            "glow.falloff",
            "Falloff",
            (own.falloff, usual.falloff),
            range(FALLOFFS, 1),
        )
        .help("Higher values keep the glow closer to the window."),
        number(
            "glow.opacity",
            "Strength",
            (own.opacity, usual.opacity),
            range(PERCENTS, 1),
        )
        .unit("%"),
        colour("glow.colour", "Colour", &own.colour, &usual.colour),
    ]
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
        Group::new("Glow", glow(config)),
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
        Field::toggle(
            "animations.wobble",
            "Windows wobble while they are dragged",
            own.wobble,
            usual.wobble,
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
        Field::toggle(
            "keyboard.programs-take-shortcuts",
            "Programs may take all shortcuts",
            own.programs_take_shortcuts,
            usual.programs_take_shortcuts,
        )
        .help("Remote desktops and virtual machines ask for this while they have the focus. A shortcut on the Shortcuts page takes them back."),
        Field::text("keyboard.bell", "Command for the bell", &own.bell, "")
            .help("Runs when a program rings the bell, such as canberra-gtk-play -i bell."),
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
        Field::toggle(
            "pointer.left-handed",
            "Left-handed buttons",
            own.left_handed,
            usual.left_handed,
        ),
        number(
            "pointer.swipe-fingers",
            "Fingers that change the workspace",
            (own.swipe_fingers, usual.swipe_fingers),
            range(FINGERS, 1),
        )
        .help("Swipe left or right on a touchpad with this many fingers. 0 leaves swipes to the programs."),
        Field::toggle(
            "pointer.zoom-wheel",
            "Super and the wheel zoom the screen",
            own.zoom_wheel,
            usual.zoom_wheel,
        ),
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

fn apps(config: &Config) -> Page {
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

fn pages(config: &Config, shared: &Shared, registered: &Registered) -> Vec<Page> {
    let screens = shared.screens();
    let displays = config.displays.page(&screens, shared.is_tried());
    let pads = shared.pads();
    let pads = pads.iter().map(|pad| pad.fields(&config.pads)).collect();
    let placed = devices::page(&shared.devices(), &config.devices, &screens, pads);
    let others = [
        shortcuts(config, registered),
        windows(config),
        layouts(config),
        effects(config),
        animations(config),
        keyboard(config),
        pointer(config),
    ];
    let last = [
        startup(config),
        apps(config),
        rules::page(&config.window),
        picker(config),
    ];
    let first = displays.into_iter().chain(others);
    first.chain(placed).chain(last).collect()
}

pub fn values(
    config: &Config,
    shared: &Shared,
    registered: &Registered,
) -> impl Iterator<Item = Value> {
    pages(config, shared, registered)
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
    if id.starts_with(rules::TABLE) {
        return rules::value_of(id, text);
    }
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
    pub fn new(file: &Path, displays: Shared, registered: Registered) -> Self {
        Self {
            file: file.to_owned(),
            displays,
            registered,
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
            pages: pages(&config, &self.displays, &self.registered),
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
        for (id, name) in [(rules::NEW_APP, "app"), (rules::NEW_TITLE, "title")] {
            let value = new(id);
            if !value.is_empty() {
                let index = self.load()?.window.len();
                added.push((
                    format!("{}{index}.{name}", rules::TABLE),
                    Some(value.into()),
                ));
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
            let is_kept = id.starts_with(registered::TABLE);
            (id.clone(), value.filter(|_| is_kept || !is_usual))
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
            _ => {
                let rule = rules::removed(id).filter(|_| self.describe().field(id).is_some());
                let rule = rule.ok_or_else(|| format!("{id} is not known"))?;
                let before = config::written(&self.file).map_err(text)?;
                let after = config::changed(&before, &[(rule.to_owned(), None)])?;
                config::save(&self.file, &after).map_err(text)?;
                self.send(Message::Reload);
                return Ok(());
            }
        }
        self.displays.end();
        self.send(Message::Reload);
        Ok(())
    }

    fn connect(&mut self, tell: Tell) {
        self.send(Message::Tell(tell));
    }
}

async fn stay(settings: Settings, portal: Portal) -> zbus::Result<()> {
    let bus = Connection::session().await?;
    let is_offered = portal::offer(portal, &bus).await;
    serve(&bus, NAME, settings).await?;
    if let Err(error) = is_offered {
        eprintln!("zestwm: programs cannot register global shortcuts: {error}");
    }
    std::future::pending().await
}

fn serve_settings(settings: Settings, portal: Portal) -> Result<(), String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(text)?
        .block_on(stay(settings, portal))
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
                Event::Msg(Message::Registered) => state.tell_settings(),
                Event::Msg(Message::Show) => state.spawn(&[SETTINGS, "zestwm"]),
                Event::Msg(Message::Tell(tell)) => state.tell = Some(tell),
                Event::Closed => {}
            })
            .map_err(text)?;
        let registered = self.registered.clone();
        let portal = Portal {
            registered: registered.clone(),
            file: file.clone(),
            sender: sender.clone(),
        };
        let settings = Settings {
            sender: Some(sender),
            ..Settings::new(&file, self.displays.clone(), registered)
        };
        self.read_settings(file);
        std::thread::spawn(move || {
            if let Err(error) = serve_settings(settings, portal) {
                eprintln!("zestwm: no connection to the settings app: {error}");
            }
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::displays::{Screen, Shape};
    use std::fs;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder = format!("zestwm-{name}-{}", std::process::id());
            Self(std::env::temp_dir().join(folder))
        }

        fn settings(&self) -> Settings {
            let file = self.0.join("zestwm/config.toml");
            Settings::new(&file, Shared::default(), Registered::default())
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
    fn shortcuts_that_programs_asked_for_are_listed_and_changed() {
        let folder = Folder::new("asked");
        let mut settings = folder.settings();
        let registered = settings.registered.clone();
        registered.open("/session", "org.example.Talk");
        let asked = registered::Asked {
            id: "mute".into(),
            label: "Mute the microphone".into(),
            suggested: "LOGO+m".into(),
        };
        registered.bind("/session", vec![asked]);
        let id = "app-shortcuts.org.example.Talk:mute";
        let field = settings.describe().field(id).unwrap().clone();
        assert_eq!(field.label, "Mute the microphone");
        assert_eq!(field.value, json!(""));
        assert_eq!(field.help.as_deref(), Some("Suggested: Super+m"));
        apply(&mut settings, json!({ id: "Ctrl+Alt+M" })).unwrap();
        assert_eq!(value(&mut settings, id), json!("Ctrl+Alt+M"));
        registered.close("/session");
        let field = settings.describe().field(id).unwrap().clone();
        assert_eq!(field.help.as_deref(), Some("The program is not running."));
        apply(&mut settings, json!({ id: "" })).unwrap();
        assert!(settings.describe().field(id).is_none());
        assert_eq!(settings.describe().mistakes(), Vec::<String>::new());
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

    #[test]
    fn rules_for_windows_are_added_changed_and_removed() {
        let folder = Folder::new("windows");
        let mut settings = folder.settings();
        apply(&mut settings, json!({"new.window-app": "mpv"})).unwrap();
        let new = json!({"new.window-title": "*Picture*", "new.window-app": "firefox"});
        apply(&mut settings, new).unwrap();
        let changes = json!({
            "window.0.float": "true", "window.0.size": "960x540", "window.0.place": "-20, -20",
            "window.1.workspace": "3", "window.1.focus": "false", "window.1.opacity": "80",
        });
        apply(&mut settings, changes).unwrap();
        let config = Config::read(&file(&settings)).unwrap();
        let [mpv, firefox] = &config.window[..] else {
            panic!("{:?}", config.window);
        };
        assert_eq!((mpv.app.as_str(), mpv.float), ("mpv", Some(true)));
        assert_eq!((mpv.size, mpv.place), (Some((960, 540)), Some((-20, -20))));
        assert_eq!(firefox.title, "*Picture*");
        assert_eq!((firefox.workspace, firefox.opacity), (Some(3), Some(80)));
        assert_eq!(firefox.focus, Some(false));
        assert_eq!(value(&mut settings, "window.0.size"), json!("960x540"));
        assert_eq!(value(&mut settings, "window.0.place"), json!("-20, -20"));
        assert_eq!(settings.describe().mistakes(), Vec::<String>::new());
        let before = file(&settings);
        for wrong in [
            json!({"window.0.size": "wide"}),
            json!({"window.0.workspace": "0"}),
            json!({"window.0.opacity": "5"}),
            json!({"window.0.app": ""}),
            json!({"window.7.app": "mpv"}),
        ] {
            assert!(apply(&mut settings, wrong.clone()).is_err(), "{wrong}");
        }
        assert_eq!(file(&settings), before);
        apply(&mut settings, json!({"window.0.float": ""})).unwrap();
        settings.run("window.0.remove").unwrap();
        assert!(settings.run("window.5.remove").is_err());
        let config = Config::read(&file(&settings)).unwrap();
        assert_eq!(config.window.len(), 1);
        assert_eq!(config.window[0].app, "firefox");
        settings.run("window.0.remove").unwrap();
        assert_eq!(file(&settings).trim(), "");
    }

    #[test]
    fn rules_in_another_form_are_not_touched() {
        let folder = Folder::new("inline");
        let mut settings = folder.settings();
        let own = "window = [{ app = \"mpv\", float = true }]\n";
        config::save(&settings.file, own).unwrap();
        assert!(apply(&mut settings, json!({"window.0.float": "false"})).is_err());
        assert_eq!(file(&settings), own);
    }

    #[test]
    fn the_buttons_of_a_tablet_get_keys() {
        let folder = Folder::new("pads");
        let mut settings = folder.settings();
        let group = crate::pads::Group {
            buttons: vec![0, 1],
            rings: vec![0],
            modes: 1,
            ..crate::pads::Group::default()
        };
        settings.displays.set_pads(vec![crate::pads::Layout {
            name: "Tablet 2.0 Pad".into(),
            path: None,
            buttons: 2,
            groups: vec![group],
        }]);
        let id = "pads.Tablet 2.0 Pad:button-2";
        assert_eq!(value(&mut settings, id), json!(""));
        apply(&mut settings, json!({ id: "Ctrl+Shift+Z" })).unwrap();
        assert_eq!(value(&mut settings, id), json!("Ctrl+Shift+Z"));
        assert!(apply(&mut settings, json!({ id: "Ctrl+Nokey" })).is_err());
        let turned = "pads.Tablet 2.0 Pad:ring-1-left";
        apply(&mut settings, json!({ turned: "minus", id: "" })).unwrap();
        let config = Config::read(&file(&settings)).unwrap();
        assert_eq!(config.pads.len(), 1);
        assert_eq!(settings.describe().mistakes(), Vec::<String>::new());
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
            can_tear: can_vrr,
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
            "Layout",
            "Effects",
            "Animations",
            "Keyboard",
            "Mouse",
            "Startup",
            "Apps",
            "Window rules",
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
