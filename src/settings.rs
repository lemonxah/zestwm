use crate::binds::{Action, typing_problem};
use crate::config::{
    self, AMOUNTS, ANGLES, BLUR_PASSES, BLUR_SIZES, BORDERS, Change, Config, DELAYS, DIMS,
    FALLOFFS, FINGERS, GAPS, NOISES, OPACITIES, Opening, PACES, PERCENTS, RATES, ROUNDINGS,
    SHADOW_RANGES, SPEEDS, Switching,
};
use crate::control::names;
use crate::devices;
use crate::displays::{self, Displays, Screen, Shared};
use crate::layouts::{Layout, Way};
use crate::lists::{
    COMMANDS, DEVICES, EFFECTS, ENVIRONMENT, LAYOUTS, LISTS, LOCKED, Listed, OVER, PLAIN, REPEATED,
    SHORTCUTS, START, STARTUP, Told, WINDOWS, group_of, removed_words, sent_words, texts,
};
use crate::motion::Curve;
use crate::palette::Palette;
use crate::particles::Falling;
use crate::picker::{Format, SIZES, ZOOMS};
use crate::portal::{self, Portal};
use crate::presets;
use crate::programs::Opener;
use crate::registered::{self, Registered, spelled, title_of};
use crate::rules;
use crate::sample::{Sample, Wish};
use crate::screenshot;
use crate::state::State;
use crate::style::{Look, Uses, windows_of};
use crate::text;
use crate::themes;
use crate::titlebars;
use serde_json::{Value, json};
use smithay::reexports::calloop::channel::{self, Event, Sender};
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;
use zbus::Connection;
use zestshell_settings_protocol::service::{Answer, Provider, Tell, serve};
use zestshell_settings_protocol::{
    Button, Changes, Choice, Description, Draw, Drawn, Field, Group, Kind, PROTOCOL, Page, Pressed,
    Record, joined,
};

const SETTINGS: &str = "zestshell-settings";
const WORKSPACES: &str = "workspaces.";
const NAME: &str = "org.zest.Wm";
const EXAMPLE: [u8; 3] = [0, 217, 251];
const CAN_UNDO: [Told; 6] = [SHORTCUTS, START, rules::RULES, WINDOWS, EFFECTS, DEVICES];
const UNDONE_AFTER: Duration = Duration::from_secs(20);
const LONGEST_RECORD: Duration = Duration::from_secs(15);
const APPS_PATIENCE: Duration = Duration::from_millis(500);
const PATIENCE: Duration = Duration::from_secs(5);
const MOST_TRIES: u32 = 40;
const PAUSE: Duration = Duration::from_millis(40);
const MOST_PICTURES: usize = 48;
const OF_THE_LOOK: [&str; 10] = [
    "theme.",
    "bars.",
    "windows.",
    "shadow.",
    "glow.",
    "gradient.",
    "blur.",
    "dim.",
    "particles.",
    "panels.",
];

pub(crate) enum Message {
    Reload,
    Registered,
    Show,
    Tell(Tell),
    Open(Opener),
    Draw(Box<Wish>, mpsc::Sender<Result<Sample, String>>),
    Apps(mpsc::Sender<Vec<String>>),
    Record(Option<mpsc::Sender<Option<String>>>),
}

struct Undo {
    told: Told,
    before: String,
    after: String,
}

pub struct Settings {
    file: PathBuf,
    displays: Shared,
    registered: Registered,
    undone_after: Duration,
    sender: Option<Sender<Message>>,
    undo: Option<Undo>,
}

fn range((min, max): (i32, i32), step: i32) -> (f64, f64, f64) {
    (min.into(), max.into(), step.into())
}

pub(crate) fn is_listed(id: &str) -> bool {
    LISTS.iter().any(|list| id.starts_with(list.table))
        || [devices::ID, rules::TABLE, rules::SIMPLE, WORKSPACES]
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
        )
        .keys();
        let field = match spelled(&own.asked.suggested) {
            Some(suggested) => field.help(
                typing_problem(&suggested).unwrap_or_else(|| format!("Suggested: {suggested}")),
            ),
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
        let field = Field::text(&id_of_field, id, keys, "")
            .keys()
            .help("The program is not running.");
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
        .keys()
    });
    let groups = vec![
        COMMANDS.group("Programs", config),
        Group::new("Windows and workspaces", actions.collect())
            .note("Super, Alt, Ctrl, Shift and a key, with + between them. Empty turns it off."),
    ];
    let groups = groups.into_iter().chain(app_shortcuts(config, registered));
    let last = [
        group_of(REPEATED, config),
        group_of(LOCKED, config),
        Group::new("Remote desktops", uses_of_shortcuts(config)),
    ];
    listed(SHORTCUTS.page, groups.chain(last).collect())
}

fn uses_of_shortcuts(config: &Config) -> Vec<Field> {
    let (own, usual) = (&config.keyboard, config::Keyboard::default());
    vec![
        Field::toggle(
            "keyboard.programs-take-shortcuts",
            "Programs may take all shortcuts",
            own.programs_take_shortcuts,
            usual.programs_take_shortcuts,
        )
        .help("Remote desktops and virtual machines ask for this while they have the focus. A shortcut on this page takes them back."),
    ]
}

fn number(id: &str, label: &str, (own, usual): (i32, i32), range: (f64, f64, f64)) -> Field {
    Field::number(id, label, own.into(), usual.into(), range)
}

fn windows(config: &Config) -> Page {
    let [own, usual] = windows_of(config);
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
        Group::new("Look", look).note("Windows in fullscreen have no border or corners."),
        Group::new("Colour gradient", gradient(config))
            .note("The border with focus goes from its own colour over the middle to the end."),
        Group::new("Use", use_of),
        group_of(OVER, config),
    ];
    Page::new(WINDOWS.page, groups)
}

fn layouts(config: &Config, screens: &[Screen]) -> Page {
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
    let grows = Field::toggle(
        "layout.dynamic-workspaces",
        "One empty workspace after the used ones",
        own.dynamic_workspaces,
        usual.dynamic_workspaces,
    )
    .help("Each display has the workspaces up to the last one with windows and one empty one after them. The number of workspaces is not used.");
    let spaces = (1..=10).map(|number| {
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
    let groups = vec![
        Group::new("Layout", start)
            .note("What a workspace starts with. Shortcuts change it until the session ends."),
        Group::new("Layout of single workspaces", spaces.collect()),
    ];
    let split = config.displays.split(screens).into_iter();
    let grows = Group::new("Workspaces as needed", vec![grows]);
    Page::new(
        "Workspaces",
        [grows].into_iter().chain(split).chain(groups).collect(),
    )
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

fn opacity(config: &Config) -> Vec<Field> {
    let (own, usual) = (&config.windows, config::Windows::default());
    let (dim, plain) = (&config.dim, config::Dim::default());
    vec![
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
        Field::toggle(
            "dim.enabled",
            "Dim windows without focus",
            dim.enabled,
            plain.enabled,
        ),
        number(
            "dim.strength",
            "Strength of the dimming",
            (dim.strength, plain.strength),
            range(DIMS, 1),
        )
        .unit("%"),
    ]
}

fn particles(config: &Config) -> Vec<Field> {
    let (own, usual) = (&config.particles, config::Particles::default());
    vec![
        Field::toggle("particles.enabled", "Particles", own.enabled, usual.enabled)
            .help("They fall from the sides and the bottom of the window with focus."),
        Field::choice(
            "particles.kind",
            "Kind",
            own.kind.name(),
            usual.kind.name(),
            Falling::ALL
                .map(|(_, name, label)| Choice::new(name, label))
                .into(),
        ),
        number(
            "particles.amount",
            "Amount",
            (own.amount, usual.amount),
            range(AMOUNTS, 5),
        )
        .help("About as many are in the air at once."),
        colour("particles.colour", "Colour", &own.colour, &usual.colour),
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
    let groups = vec![
        Group::new("", vec![themes::preview(themes::EFFECTS)]),
        Group::new("Opacity", opacity(config)).note("Windows in fullscreen are always opaque. A window rule can set the opacity of single windows."),
        Group::new("Shadows", shadows),
        Group::new("Glow", glow(config)),
        Group::new("Blur", blur),
        Group::new("Particles", particles(config)).note("Particles need animations, and space beside or below the window. There are none in fullscreen."),
        group_of(PLAIN, config),
    ];
    Page::new(EFFECTS.page, groups).under(themes::APPEARANCE)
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
        Field::toggle(
            "animations.dodge",
            "Windows make way for one that comes to the front",
            own.dodge,
            usual.dodge,
        )
        .help("In the mode Stacked. The windows that cover it slide aside and go back behind it."),
    ];
    Page::new(
        "Effects",
        vec![
            Group::new("Animations", all),
            Group::new("Kinds of animations", kinds),
        ],
    )
    .under(themes::APPEARANCE)
}

fn colour(id: &str, label: &str, value: &str, usual: &str) -> Field {
    Field::new(id, label, value.into(), usual.into(), Kind::Colour)
}

fn keyboard(config: &Config) -> Page {
    let (own, usual) = (&config.keyboard, config::Keyboard::default());
    let fields = vec![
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
        Field::text("keyboard.bell", "Command for the bell", &own.bell, "")
            .help("Runs when a program rings the bell, such as canberra-gtk-play -i bell."),
    ];
    let groups = vec![group_of(LAYOUTS, config), Group::new("Keyboard", fields)];
    Page::new(DEVICES.page, groups)
}

fn pointer(config: &Config) -> Page {
    let (own, usual) = (&config.pointer, config::Pointer::default());
    let shared = vec![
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
            "pointer.left-handed",
            "Left-handed buttons",
            own.left_handed,
            usual.left_handed,
        ),
    ];
    let mouse = vec![
        Field::toggle(
            "pointer.natural-scroll",
            "Reverse the scroll direction",
            own.natural_scroll,
            usual.natural_scroll,
        ),
        Field::toggle(
            "pointer.zoom-wheel",
            "Super and the wheel zoom the screen",
            own.zoom_wheel,
            usual.zoom_wheel,
        ),
    ];
    let touchpad = vec![
        Field::toggle(
            "pointer.touchpad-natural-scroll",
            "Reverse the scroll direction",
            own.touchpad_natural_scroll,
            usual.touchpad_natural_scroll,
        ),
        Field::toggle("pointer.tap", "Tap a touchpad to click", own.tap, usual.tap),
        number(
            "pointer.swipe-fingers",
            "Fingers that change the workspace",
            (own.swipe_fingers, usual.swipe_fingers),
            range(FINGERS, 1),
        )
        .help("Swipe left or right on a touchpad with this many fingers. 0 leaves swipes to the programs."),
    ];
    let groups = vec![
        Group::new("Mouse and touchpad", shared),
        Group::new("Mouse", mouse),
        Group::new("Touchpad", touchpad),
    ];
    Page::new(DEVICES.page, groups)
}

fn startup(config: &Config) -> Page {
    let groups = vec![
        STARTUP
            .group("Start with the session", config)
            .note("Commands that run when the session starts."),
        ENVIRONMENT
            .group("Environment variables", config)
            .note("Programs started from now on get these."),
    ];
    listed(START.page, groups)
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
    Page::new("Screenshots", vec![Group::new("Colour picker", fields)]).last()
}

fn pages(
    config: &Config,
    shared: &Shared,
    registered: &Registered,
    open_apps: &[String],
) -> Vec<Page> {
    let (look, _) = Look::of(config);
    let screens = shared.screens();
    let displays = config.displays.page(&screens, shared.is_tried());
    let pads = shared.pads();
    let pads = pads.iter().map(|pad| pad.fields(&config.pads)).collect();
    let placed = devices::page(&shared.devices(), &config.devices, &screens, pads);
    let others = [
        shortcuts(config, registered),
        windows(config),
        layouts(config, &screens),
        themes::page(config),
        titlebars::page(config, &look),
        effects(config),
        animations(config),
        keyboard(config),
        pointer(config),
    ];
    let last = [
        startup(config),
        rules::page(config, open_apps),
        picker(config),
    ];
    let first = displays.into_iter().chain(others);
    let mut all = joined(first.chain(placed).chain(last).collect());
    let (uses, usual) = (look.uses(), themes::uses_of_the_theme(config));
    let fields = all.iter_mut().flat_map(|page| &mut page.groups);
    for field in fields.flat_map(|group| &mut group.fields) {
        if let (Some(own), Some(usual)) = (uses.of(&field.id), usual.of(&field.id)) {
            (field.value, field.usual) = (own.into(), usual.into());
        }
    }
    dye(&mut all, &look.palette);
    all
}

pub fn values(
    config: &Config,
    shared: &Shared,
    registered: &Registered,
) -> impl Iterator<Item = Value> {
    let pages = pages(config, shared, registered, &[]);
    let fields = pages.iter().flat_map(Page::fields);
    let has_value = |field: &&Field| {
        !matches!(field.kind, Kind::Action { .. } | Kind::Form { .. })
            && rules::simple_app(&field.id).is_none()
    };
    let fields = fields
        .filter(has_value)
        .map(|field| json!({"id": field.id, "value": field.value, "usual": field.usual}));
    let entry = |id: String, value: &str| json!({"id": id, "value": value, "usual": ""});
    let mut values: Vec<Value> = fields.collect();
    for list in LISTS {
        let entries = list.entries(config).iter();
        values.extend(entries.map(|(name, value)| entry(list.id(name), value)));
    }
    let texts = texts(config);
    values
        .extend(texts.map(|(id, value, usual)| json!({"id": id, "value": value, "usual": usual})));
    let simple = config.rules.iter();
    values.extend(
        simple.map(|(app, space)| entry(format!("{}{app}", rules::SIMPLE), &space.to_string())),
    );
    values.into_iter()
}

#[allow(clippy::cast_possible_truncation)]
fn written(value: &Value) -> Option<toml_edit::Value> {
    match value {
        Value::Bool(value) => Some((*value).into()),
        Value::Number(number) => number.as_f64().map(|number| (number.round() as i64).into()),
        Value::String(text) => Some(text.as_str().into()),
        Value::Array(all) => {
            let names: Vec<&str> = all.iter().filter_map(Value::as_str).collect();
            Some(names.join(", ").into())
        }
        _ => None,
    }
}

fn listed_value(id: &str, text: &str) -> Result<toml_edit::Value, String> {
    if id.starts_with(rules::TABLE) {
        return rules::value_of(id, text);
    }
    Ok(text.into())
}

fn with_effects(text: &str, wanted: &Changes) -> Result<String, String> {
    let is_wanted = |id: &&str| wanted.contains_key(*id);
    if !Uses::NAMES.iter().any(is_wanted) {
        return Ok(text.to_owned());
    }
    let usual = themes::uses_of_the_theme(&Config::read(text)?);
    let changes = usual.named().into_iter().filter_map(|(id, usual)| {
        let own = wanted.get(id)?.as_bool()?;
        Some((id.to_owned(), (own != usual).then(|| own.into())))
    });
    config::changed(text, &changes.collect::<Vec<Change>>())
}

fn folder_of_pictures() -> Result<PathBuf, String> {
    let folder = std::env::var_os("XDG_RUNTIME_DIR").ok_or("there is no XDG_RUNTIME_DIR")?;
    let folder = PathBuf::from(folder).join("zestwm/drawn");
    std::fs::create_dir_all(&folder).map_err(text)?;
    Ok(folder)
}

fn forget_old_pictures(folder: &Path) {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut files: Vec<_> = files
        .filter_map(|file| Some((file.metadata().ok()?.modified().ok()?, file.path())))
        .collect();
    files.sort_unstable();
    let old = files.len().saturating_sub(MOST_PICTURES);
    for (_, file) in &files[..old] {
        let _ = std::fs::remove_file(file);
    }
}

fn is_of_the_theme(field: &Field) -> bool {
    field.kind == Kind::Colour
        || field.id.starts_with("bars.")
        || ["windows.border", "windows.rounding"].contains(&&*field.id)
}

fn chooses_a_look(id: &str) -> bool {
    id.starts_with("theme.") || id == titlebars::PRESET
}

fn dye(pages: &mut [Page], palette: &Palette) {
    let groups = pages.iter_mut().flat_map(|page| &mut page.groups);
    let fields = groups.flat_map(|group| &mut group.fields);
    for field in fields.filter(|field| field.kind == Kind::Colour) {
        for value in [&mut field.value, &mut field.usual] {
            if let Some(text) = value.as_str() {
                *value = palette.dyed(text).into();
            }
        }
    }
}

fn of_the_look(config: &Config) -> [Changes; 2] {
    let (look, _) = Look::of(config);
    let mut pages = [
        windows(config),
        effects(config),
        titlebars::page(config, &look),
    ];
    dye(&mut pages, &look.palette);
    let fields = pages.iter().flat_map(Page::fields);
    let own = fields.filter(|field| is_of_the_theme(field) && !field.drawn);
    let (mut values, mut usual) = (Changes::new(), Changes::new());
    for field in own {
        values.insert(field.id.clone(), field.value.clone());
        usual.insert(field.id.clone(), field.usual.clone());
    }
    values.append(&mut switches(look.uses()));
    usual.append(&mut switches(themes::uses_of_the_theme(config)));
    [values, usual]
}

fn switches(uses: Uses) -> Changes {
    let own = uses.named().into_iter();
    own.map(|(id, own)| (id.to_owned(), own.into())).collect()
}

fn of_the_look_in(text: &str) -> Result<[Changes; 2], String> {
    Ok(of_the_look(&Config::read(text)?))
}

fn replaced(config: &Config, wanted: &Changes) -> Vec<Change> {
    let preset = wanted.get(titlebars::PRESET).and_then(Value::as_str);
    let is_new = |name: &&str| *name != presets::chosen(&config.bars);
    let names = preset.filter(is_new).map(presets::replaced_by);
    let names = names.into_iter().flatten();
    names
        .filter(|name| config.bars.contains_key(name))
        .map(|name| (format!("bars.{name}"), None))
        .collect()
}

fn drawn(sender: &Sender<Message>, wish: &Wish) -> Result<Value, String> {
    let ask = || {
        let (answer, answers) = mpsc::channel();
        let message = Message::Draw(Box::new(wish.clone()), answer);
        sender.send(message).map_err(text)?;
        answers.recv_timeout(PATIENCE).map_err(text)?
    };
    let mut sample = ask()?;
    for _ in 0..MOST_TRIES {
        if sample.is_whole {
            break;
        }
        std::thread::sleep(PAUSE);
        sample = ask()?;
    }
    let mut mark = DefaultHasher::new();
    let size = sample.image.size;
    (size.w, size.h, &sample.image.pixels).hash(&mut mark);
    let folder = folder_of_pictures()?;
    let picture = folder.join(format!("{:016x}.png", mark.finish()));
    let draft = picture.with_extension(format!("{:?}", std::thread::current().id()));
    screenshot::write(&sample.image, &draft)?;
    std::fs::rename(&draft, &picture).map_err(text)?;
    forget_old_pictures(&folder);
    let [values, usual] = wish.fields.clone();
    let drawn = Drawn {
        picture,
        values,
        usual,
        problem: sample.problem,
    };
    serde_json::to_value(drawn).map_err(text)
}

fn recorded(sender: &Sender<Message>) -> Result<Value, String> {
    let (answer, answers) = mpsc::channel();
    sender.send(Message::Record(Some(answer))).map_err(text)?;
    let keys = match answers.recv_timeout(LONGEST_RECORD) {
        Ok(keys) => keys,
        Err(RecvTimeoutError::Timeout) => {
            sender.send(Message::Record(None)).map_err(text)?;
            None
        }
        Err(RecvTimeoutError::Disconnected) => None,
    };
    serde_json::to_value(Pressed { keys }).map_err(text)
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
            undo: None,
        }
    }

    fn load(&self) -> Result<Config, String> {
        let written = config::written(&self.file).map_err(text)?;
        Config::read(&self.displays.tried(&written)?)
    }

    fn wish(&mut self, draw: Draw) -> Result<Wish, String> {
        let mut changes = draw.changes;
        changes.retain(|id, _| OF_THE_LOOK.iter().any(|start| id.starts_with(start)));
        if let Some(option) = &draw.option {
            if ![themes::NAME, titlebars::PRESET].contains(&&*draw.id) {
                return Err(format!("{} is not drawn", draw.id));
            }
            changes.insert(draw.id.clone(), option.as_str().into());
        }
        let resets: BTreeSet<String> = changes
            .iter()
            .filter(|(id, value)| value.is_null() && !chooses_a_look(id))
            .map(|(id, _)| id.clone())
            .collect();
        let wanted = self.known(&[]).settled(changes)?;
        let own = wanted.iter().map(|(id, value)| {
            let is_usual = Uses::NAMES.contains(&&**id) || resets.contains(id);
            (id.clone(), written(value).filter(|_| !is_usual))
        });
        let (of_the_look, own): (Vec<Change>, Vec<Change>) =
            own.partition(|(id, _)| chooses_a_look(id));
        let before = config::written(&self.file).map_err(text)?;
        let replaced = replaced(&Config::read(&before)?, &wanted);
        let before = config::changed(&before, &[replaced, of_the_look].concat())?;
        let fields = if draw.option.is_none() {
            of_the_look_in(&before)?
        } else {
            let look = Look::of(&Config::read(&before)?).0;
            [switches(look.uses()), Changes::new()]
        };
        let after = config::changed(&before, &own)?;
        let config = Config::read(&with_effects(&after, &wanted)?)?;
        let mut titles = draw.titles.into_iter();
        Ok(Wish {
            config,
            size: (draw.width, draw.height).into(),
            scale: draw.scale,
            is_small: draw.option.is_some(),
            is_of_bars: draw.id.starts_with("bars."),
            titles: std::array::from_fn(|_| titles.next().unwrap_or_default()),
            fields,
        })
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

    fn open_apps(&self) -> Vec<String> {
        let (answer, answers) = mpsc::channel();
        self.send(Message::Apps(answer));
        answers.recv_timeout(APPS_PATIENCE).unwrap_or_default()
    }

    fn known(&self, open_apps: &[String]) -> Description {
        let (config, problem) = match self.load() {
            Ok(config) => (config, None),
            Err(error) => (
                Config::default(),
                Some(format!("{}: {error}", self.file.display())),
            ),
        };
        let mut pages = pages(&config, &self.displays, &self.registered, open_apps);
        let now = config::written(&self.file).unwrap_or_default();
        let undo = self.undo.as_ref().filter(|undo| undo.after == now);
        for page in &mut pages {
            let told = CAN_UNDO.iter().find(|told| told.page == page.title);
            page.buttons.extend(told.map(|told| {
                let can = undo.is_some_and(|undo| undo.told.undo == told.undo);
                Button::new(told.undo, "Undo").undoes().only_if(can)
            }));
        }
        Description {
            protocol: PROTOCOL,
            problem,
            pages,
        }
    }

    fn keep(&mut self, told: Option<Told>, before: String, after: String) -> Result<(), String> {
        if after != before {
            config::save(&self.file, &after).map_err(text)?;
            if let Some(told) = told {
                self.undo = Some(Undo {
                    told,
                    before,
                    after,
                });
            }
        }
        Ok(())
    }

    fn sent(&self, wanted: &mut Changes) -> Result<(Vec<Change>, Option<Told>), String> {
        let is_form = |value: &Value| value.is_object();
        let config = self.load()?;
        let mut changes = Vec::new();
        let mut last = None;
        for (id, form) in wanted.extract_if(.., |_, value| is_form(value)) {
            if let Some(words) = sent_words(&config, &id, &form) {
                let (own, told) = words?;
                changes.extend(own);
                last = Some(told);
                continue;
            }
            let list = LISTS
                .into_iter()
                .find(|list| list.new == id || id.starts_with(list.table));
            let (own, told) = match list {
                Some(list) => (list.sent(&config, &id, &form)?, list.told),
                None => (rules::sent(&config, &form)?, rules::RULES),
            };
            changes.extend(own);
            last = Some(told);
        }
        let of_simple = |id: &String| rules::simple_app(id).is_some();
        let own = wanted.extract_if(.., |id, _| of_simple(id));
        let own = own.map(|(id, value)| (id, value.as_str().unwrap_or_default().to_owned()));
        changes.extend(rules::of_simple(&config, &own.collect())?);
        Ok((changes, last))
    }

    fn remove(&mut self, id: &str) -> Result<(), String> {
        let config = self.load()?;
        let of_list = |list: Listed| Some((vec![list.removed(&config, id)?], list.told));
        let removed = LISTS.into_iter().find_map(of_list);
        let of_rules = || Some((vec![rules::removed(&config, id)?], rules::RULES));
        let removed = removed.or_else(of_rules);
        let removed = removed.or_else(|| removed_words(&config, id));
        let (changes, told) = removed.ok_or_else(|| format!("{id} is not known"))?;
        let before = config::written(&self.file).map_err(text)?;
        let after = config::changed(&before, &changes)?;
        self.keep(Some(told), before, after)
    }

    fn undo(&mut self, id: &str) -> Result<(), String> {
        let now = config::written(&self.file).map_err(text)?;
        let undo = self.undo.take();
        let undo = undo.filter(|undo| undo.told.undo == id && undo.after == now);
        let undo = undo.ok_or("the settings have changed since then")?;
        config::save(&self.file, &undo.before).map_err(text)
    }
}

impl Provider for Settings {
    fn describe(&mut self) -> Description {
        self.known(&self.open_apps())
    }

    fn apply(&mut self, changes: Changes) -> Result<(), String> {
        let description = self.describe();
        let is_reset = |(id, value): (&String, &Value)| value.is_null().then(|| id.clone());
        let resets: BTreeSet<String> = changes.iter().filter_map(is_reset).collect();
        let mut wanted = description.settled(changes)?;
        let (mut added, told) = self.sent(&mut wanted)?;
        for (id, value) in &wanted {
            if let Some(text) = value.as_str().filter(|text| !text.is_empty())
                && is_listed(id)
            {
                listed_value(id, text)?;
            }
        }
        let now = self.load()?.displays;
        let before = config::written(&self.file).map_err(text)?;
        let replaced = replaced(&Config::read(&before)?, &wanted);
        let mut usual = Changes::new();
        if wanted.keys().any(|id| chooses_a_look(id)) {
            let looks = wanted.iter().filter(|(id, _)| chooses_a_look(id));
            let looks: Vec<Change> = looks.map(|(id, own)| (id.clone(), written(own))).collect();
            let text = config::changed(&before, &looks)?;
            [_, usual] = of_the_look_in(&text)?;
        }
        let changes = wanted.iter().map(|(id, value)| {
            let known = description.field(id).map(|field| &field.usual);
            let known = usual.get(id).or(known);
            let is_usual = match usual.get(id) {
                Some(_) if resets.contains(id) => true,
                _ => known.is_some_and(|known| is_same(known, value)),
            };
            let value = if displays::is_own(id) {
                now.written(id, value)
            } else {
                match value.as_str().filter(|_| is_listed(id)) {
                    Some(text) => listed_value(id, text).ok(),
                    None => written(value),
                }
            };
            let is_kept = id.starts_with(registered::TABLE);
            let value = value.filter(|_| is_kept || !is_usual);
            (id.clone(), value.filter(|_| !Uses::NAMES.contains(&&**id)))
        });
        let changes = changes.filter(|(id, _)| !Displays::is_split(id));
        let (risky, own): (Vec<Change>, Vec<Change>) =
            changes.partition(|(id, _)| displays::is_risky(id));
        let split = now.resplit(&self.displays.screens(), &wanted);
        let mut changes = [replaced, own, split].concat();
        changes.append(&mut added);
        let after = with_effects(&config::changed(&before, &changes)?, &wanted)?;
        let trial = [self.displays.trial(), risky.clone()].concat();
        let kept = Config::read(&after)?.displays;
        let tried = Config::read(&config::changed(&after, &trial)?)?.displays;
        if !risky.is_empty() && !tried.leaves_one_on(&self.displays.screens()) {
            return Err("one screen has to stay in use".into());
        }
        self.keep(told, before, after)?;
        if tried == kept {
            self.displays.end();
        } else if !risky.is_empty() {
            self.try_out(risky);
        }
        self.send(Message::Reload);
        Ok(())
    }

    fn ask(&mut self, question: Value) -> Result<Answer, String> {
        let sender = self.sender.clone().ok_or("nothing is drawn here")?;
        if let Some(record) = Record::of(&question) {
            let wants = record? == Record::Start;
            return Ok(Box::new(move || {
                if wants {
                    return recorded(&sender);
                }
                sender.send(Message::Record(None)).map_err(text)?;
                Ok(Value::Null)
            }));
        }
        let draw = Draw::of(&question).ok_or_else(|| format!("{question} is not known"))??;
        let wish = Box::new(self.wish(draw)?);
        Ok(Box::new(move || drawn(&sender, &wish)))
    }

    fn run(&mut self, id: &str) -> Result<(), String> {
        if let Some(opened) = themes::opened(id) {
            self.send(Message::Open(opened?));
            return Ok(());
        }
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
                if CAN_UNDO.iter().any(|told| told.undo == id) {
                    self.undo(id)?;
                } else {
                    self.remove(id)?;
                }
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
    fn open_apps(&self) -> Vec<String> {
        let apps = self.panes.iter().map(|pane| names(&pane.window).1);
        let mut apps: Vec<String> = apps.filter(|app| !app.is_empty()).collect();
        apps.sort_by_key(|app| app.to_lowercase());
        apps.dedup();
        apps
    }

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
                Event::Msg(Message::Open(opener)) => state.open(opener),
                Event::Msg(Message::Draw(wish, answer)) => {
                    let _ = answer.send(state.draw_sample(*wish));
                }
                Event::Msg(Message::Apps(answer)) => {
                    let _ = answer.send(state.open_apps());
                }
                Event::Msg(Message::Record(recorder)) => state.recorder = recorder,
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
        let changes = json!({"windows.gap": 20, "windows.active": "#ff0000", "shortcuts.close": "Super+C", "keyboard.options": "caps:escape"});
        apply(&mut settings, changes).unwrap();
        assert_eq!(value(&mut settings, "windows.gap"), json!(20.0));
        assert_eq!(value(&mut settings, "shortcuts.close"), json!("Super+C"));
        let changes = json!({"windows.gap": 12, "windows.active": null, "shortcuts.close": null, "keyboard.options": ""});
        apply(&mut settings, changes).unwrap();
        assert_eq!(fs::read_to_string(&settings.file).unwrap().trim(), "");
    }

    #[test]
    fn switches_show_what_the_theme_does() {
        let folder = Folder::new("switches");
        let mut settings = folder.settings();
        let style = folder.0.join("own.css");
        fs::create_dir_all(&folder.0).unwrap();
        fs::write(&style, "window:focus { glow: 0 0 9px red; }").unwrap();
        let file = |settings: &Settings| fs::read_to_string(&settings.file).unwrap();
        assert_eq!(value(&mut settings, "glow.enabled"), json!(false));
        let changes = json!({"theme.style": style, "glow.enabled": false});
        apply(&mut settings, changes).unwrap();
        assert!(file(&settings).contains("[glow]\nenabled = false"));
        assert_eq!(value(&mut settings, "glow.enabled"), json!(false));
        apply(&mut settings, json!({"glow.enabled": true})).unwrap();
        assert!(!file(&settings).contains("glow"));
        assert_eq!(value(&mut settings, "glow.enabled"), json!(true));
        apply(&mut settings, json!({"shadow.enabled": false})).unwrap();
        assert_eq!(value(&mut settings, "shadow.enabled"), json!(false));
        apply(
            &mut settings,
            json!({"shadow.enabled": null, "theme.style": null}),
        )
        .unwrap();
        assert_eq!(value(&mut settings, "glow.enabled"), json!(false));
        assert_eq!(file(&settings).trim(), "");
        let changes = json!({"glow.enabled": true, "windows.gap": 12});
        apply(&mut settings, changes).unwrap();
        assert!(file(&settings).contains("[glow]\nenabled = true"));
    }

    #[test]
    fn a_theme_is_tried_without_a_change_of_the_file() {
        let folder = Folder::new("wish");
        let mut settings = folder.settings();
        let draw = |changes: Value, option: Option<&str>| Draw {
            id: "theme.name".into(),
            option: option.map(str::to_owned),
            width: 300.0,
            height: 200.0,
            scale: 1.0,
            changes: serde_json::from_value(changes).unwrap(),
            titles: vec!["One".into()],
        };
        let changes = json!({"glow.enabled": true, "displays.main": 5, "bars.height": 40});
        let wish = settings.wish(draw(changes, Some("flat"))).unwrap();
        assert_eq!(wish.config.theme.name, "flat");
        assert!(wish.config.glow.enabled && wish.is_small);
        assert_eq!(Look::of(&wish.config).0.bars.height, 40);
        assert_eq!(wish.titles[..2], ["One", ""]);
        assert!(!wish.is_of_bars && wish.fields[1].is_empty());
        assert_eq!(wish.fields[0].len(), Uses::NAMES.len());
        assert!(!settings.wish(draw(json!({}), None)).unwrap().is_small);
        let wrong = json!({"glow.enabled": 5});
        assert!(settings.wish(draw(wrong, None)).is_err());
        assert!(settings.wish(draw(json!({}), Some("no-such"))).is_err());
        assert!(!settings.file.exists());
    }

    fn draw(id: &str, changes: Value, option: Option<&str>) -> Draw {
        Draw {
            id: id.into(),
            option: option.map(str::to_owned),
            width: 300.0,
            height: 200.0,
            scale: 1.0,
            changes: serde_json::from_value(changes).unwrap(),
            titles: Vec::new(),
        }
    }

    #[test]
    fn the_fields_follow_a_preset_that_is_not_applied() {
        let folder = Folder::new("follow");
        let mut settings = folder.settings();
        let changes = json!({"bars.line": 4, "bars.left": ["close"]});
        apply(&mut settings, changes).unwrap();
        let changes = json!({"bars.preset": "neon", "bars.button-size": 30, "glow.enabled": true});
        let wish = settings.wish(draw("bars.preview", changes, None)).unwrap();
        assert!(wish.is_of_bars && !wish.is_small);
        let [values, usual] = &wish.fields;
        for (id, value, plain) in [
            ("bars.line", json!(2.0), json!(2.0)),
            ("bars.left", json!(["close"]), json!(["icon"])),
            ("bars.button-size", json!(22.0), json!(22.0)),
            ("bars.gradient", json!("down"), json!("down")),
        ] {
            assert_eq!((&values[id], &usual[id]), (&value, &plain), "{id}");
        }
        assert_eq!(
            (&values["glow.enabled"], &usual["glow.enabled"]),
            (&json!(false), &json!(false))
        );
        assert!(!values.contains_key("bars.preset") && !values.contains_key("bars.preview"));
        let own = Look::of(&wish.config).0.bars;
        assert_eq!((own.line, own.button_size, &*own.left), (2, 30, "close"));
        let changes = json!({"bars.button-size": 30});
        let card = settings
            .wish(draw("bars.preset", changes, Some("dots")))
            .unwrap();
        let own = Look::of(&card.config).0.bars;
        assert_eq!(
            (own.line, own.button_size, &*own.left),
            (4, 30, "close, aside, maximise")
        );
        let changes = json!({"theme.name": "nord", "theme.dynamic": false});
        let wish = settings.wish(draw("theme.preview", changes, None)).unwrap();
        let [values, usual] = &wish.fields;
        assert_eq!(
            (&values["windows.border"], &usual["windows.rounding"]),
            (&json!(1.0), &json!(5.0))
        );
        assert_eq!(values["windows.active"], json!("#88c0d0"));
        assert_eq!(values["shadow.colour"], usual["shadow.colour"]);
        assert!(
            settings
                .wish(draw("bars.preset", json!({}), Some("pink")))
                .is_err()
        );
    }

    #[test]
    fn a_preset_replaces_only_what_it_sets() {
        let folder = Folder::new("preset");
        let mut settings = folder.settings();
        let file = |settings: &Settings| fs::read_to_string(&settings.file).unwrap();
        let changes = json!({"bars.line": 4, "bars.left": ["close"], "bars.wheel": "maximise"});
        apply(&mut settings, changes).unwrap();
        let changes = json!({"bars.preset": "neon", "bars.close": "#112233", "bars.opacity": null});
        apply(&mut settings, changes).unwrap();
        let written = file(&settings);
        for line in [
            "preset = \"neon\"",
            "left = \"close\"",
            "wheel = \"maximise\"",
            "close = \"#112233\"",
        ] {
            assert!(written.contains(line), "{line}: {written}");
        }
        assert!(
            !written.contains("line") && !written.contains("opacity"),
            "{written}"
        );
        assert_eq!(value(&mut settings, "bars.line"), json!(2.0));
        apply(
            &mut settings,
            json!({"bars.preset": "dots", "bars.line": 0}),
        )
        .unwrap();
        let written = file(&settings);
        assert!(
            !written.contains("left") && !written.contains("line"),
            "{written}"
        );
        apply(
            &mut settings,
            json!({"bars.preset": null, "bars.close": "#445566"}),
        )
        .unwrap();
        let written = file(&settings);
        assert!(
            !written.contains("preset") && written.contains("#445566"),
            "{written}"
        );
        apply(
            &mut settings,
            json!({"bars.close": null, "bars.wheel": null}),
        )
        .unwrap();
        assert_eq!(file(&settings).trim(), "");
    }

    #[test]
    fn the_shape_of_a_theme_is_usual_for_windows() {
        let folder = Folder::new("shape");
        let mut settings = folder.settings();
        let changes = json!({"theme.name": "gruvbox", "windows.rounding": 10, "windows.border": 3});
        apply(&mut settings, changes).unwrap();
        let written = fs::read_to_string(&settings.file).unwrap();
        assert!(
            written.contains("rounding = 10") && !written.contains("border"),
            "{written}"
        );
        let field = |settings: &mut Settings, id: &str| {
            let field = settings.describe().field(id).unwrap().clone();
            (field.value, field.usual)
        };
        assert_eq!(
            field(&mut settings, "windows.rounding"),
            (json!(10.0), json!(0.0))
        );
        assert_eq!(
            field(&mut settings, "windows.border"),
            (json!(3.0), json!(3.0))
        );
        apply(&mut settings, json!({"windows.rounding": 0})).unwrap();
        let written = fs::read_to_string(&settings.file).unwrap();
        assert_eq!(written.trim(), "[theme]\nname = \"gruvbox\"");
    }

    #[test]
    fn title_bars_are_changed() {
        let folder = Folder::new("bars");
        let mut settings = folder.settings();
        let usual = value(&mut settings, "bars.active");
        assert!(usual.as_str().unwrap().starts_with('#'));
        assert_eq!(value(&mut settings, "bars.left"), json!(["icon"]));
        let changes = json!({"theme.name": "dots", "bars.right": ["tab", "space"], "bars.font": "Inter", "bars.close": "#112233"});
        apply(&mut settings, changes).unwrap();
        let written = fs::read_to_string(&settings.file).unwrap();
        assert!(written.contains("right = \"tab, space\""), "{written}");
        assert_eq!(value(&mut settings, "bars.right"), json!(["tab", "space"]));
        assert_eq!(value(&mut settings, "bars.button-size"), json!(14.0));
        assert_eq!(settings.describe().mistakes(), Vec::<String>::new());
        let changes =
            json!({"bars.right": [], "bars.font": null, "bars.close": null, "bars.active": usual});
        apply(&mut settings, changes).unwrap();
        let written = fs::read_to_string(&settings.file).unwrap();
        assert_eq!(written.trim(), "[theme]\nname = \"dots\"");
        assert!(apply(&mut settings, json!({"theme.colours": 5})).is_err());
    }

    fn entry(name: &str, value: &str) -> Value {
        json!({"name": name, "value": value})
    }

    fn told_of(settings: &mut Settings, id: &str) -> Value {
        let config = settings.load().unwrap();
        let mut all = values(&config, &settings.displays, &settings.registered);
        all.find(|value| value["id"] == id).unwrap()["value"].clone()
    }

    #[test]
    fn programs_get_a_shortcut() {
        let folder = Folder::new("programs");
        let mut settings = folder.settings();
        for (keys, command, error) in [
            ("", "zestfiles", "does not fit"),
            ("Super+E", " ", "are needed"),
            ("Super+Nokey", "zestfiles", "is not the name of a key"),
            (
                "super+q",
                "zestfiles",
                "super+q is in use: Close the window",
            ),
        ] {
            let new = json!({"new.command": entry(keys, command)});
            let told = apply(&mut settings, new).unwrap_err();
            assert!(told.contains(error), "{keys}: {told}");
        }
        let new = json!({"new.command": entry("Super+E", "zestfiles --new")});
        apply(&mut settings, new.clone()).unwrap();
        assert!(apply(&mut settings, new).is_err());
        let id = "commands.Super+E";
        let field = settings.describe().field(id).unwrap().clone();
        assert_eq!(field.help.as_deref(), Some("zestfiles --new"));
        assert_eq!(told_of(&mut settings, id), json!("zestfiles --new"));
        assert_eq!(settings.describe().mistakes(), Vec::<String>::new());

        apply(&mut settings, json!({ id: entry("Super+E", "zestfiles") })).unwrap();
        assert_eq!(told_of(&mut settings, id), json!("zestfiles"));
        let taken = json!({ id: entry("Super+F", "zestfiles") });
        assert!(apply(&mut settings, taken).is_err());
        apply(&mut settings, json!({ id: entry("Super+N", "zestfiles") })).unwrap();
        assert!(settings.describe().field(id).is_none());
        assert_eq!(file(&settings), "[commands]\n\"Super+N\" = \"zestfiles\"\n");
        assert!(settings.run("commands.Super+E.remove").is_err());
        settings.run("commands.Super+N.remove").unwrap();
        assert_eq!(file(&settings).trim(), "");
    }

    #[test]
    fn a_command_takes_the_keys_of_an_action_that_gives_way() {
        let folder = Folder::new("way");
        let mut settings = folder.settings();
        let new = json!({"new.command": entry("Super+D", "launcher")});
        apply(&mut settings, new).unwrap();
        assert_eq!(
            told_of(&mut settings, "commands.Super+D"),
            json!("launcher")
        );
    }

    #[test]
    fn what_was_added_or_removed_can_be_undone() {
        let folder = Folder::new("undo");
        let mut settings = folder.settings();
        let can = |settings: &mut Settings| -> Vec<bool> {
            let pages = settings.describe().pages;
            let of = |told: Told| {
                let page = pages.iter().find(|page| page.title == told.page).unwrap();
                let undo = page.buttons.iter().find(|button| button.id == told.undo);
                !undo.unwrap().disabled
            };
            CAN_UNDO.map(of).into()
        };
        assert_eq!(can(&mut settings), [false; 6]);
        let new = json!({"new.command": entry("Super+E", "zestfiles")});
        apply(&mut settings, new).unwrap();
        assert_eq!(
            can(&mut settings),
            [true, false, false, false, false, false]
        );
        let before = file(&settings);
        settings.run("commands.Super+E.remove").unwrap();
        settings.run("commands.Super+E.remove").unwrap_err();
        let new = json!({"new.program": entry("mail", "thunderbird")});
        apply(&mut settings, new).unwrap();
        assert_eq!(
            can(&mut settings),
            [false, true, false, false, false, false]
        );
        settings.run("undo.startup").unwrap();
        assert_eq!(file(&settings).trim(), "");
        assert_eq!(can(&mut settings), [false; 6]);
        config::save(&settings.file, &before).unwrap();
        settings.run("commands.Super+E.remove").unwrap();
        settings.run("undo.shortcuts").unwrap();
        assert_eq!(file(&settings), before);
        settings.run("commands.Super+E.remove").unwrap();
        apply(&mut settings, json!({"windows.gap": 20})).unwrap();
        assert_eq!(can(&mut settings), [false; 6]);
        assert!(settings.run("undo.shortcuts").is_err());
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
        let error = apply(&mut settings, json!({ id: "Shift+m" })).unwrap_err();
        assert!(error.contains("Shift+m is for typing"), "{error}");
        assert_eq!(value(&mut settings, id), json!(""));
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
    fn programs_and_variables_are_added_and_removed() {
        let folder = Folder::new("variables");
        let mut settings = folder.settings();
        let wrong = json!({"new.variable": entry("A=B", "c")});
        assert!(apply(&mut settings, wrong).is_err());
        let new = json!({
            "new.variable": entry("GBM_BACKEND", "nvidia-drm"),
            "new.program": entry("mail", "thunderbird"),
        });
        apply(&mut settings, new).unwrap();
        let config = Config::read(&file(&settings)).unwrap();
        assert_eq!(config.environment["GBM_BACKEND"], "nvidia-drm");
        assert_eq!(config.startup["mail"], "thunderbird");
        assert_eq!(settings.describe().mistakes(), Vec::<String>::new());
        settings.run("environment.GBM_BACKEND.remove").unwrap();
        settings.run("startup.mail.remove").unwrap();
        assert_eq!(file(&settings).trim(), "");
    }

    #[test]
    fn lists_in_one_text_are_added_to_and_removed_from() {
        let folder = Folder::new("words");
        let mut settings = folder.settings();
        let word = |word: &str| json!({"word": word});
        for (id, first, other, written) in [
            (
                "windows.over-fullscreen",
                "steam",
                "krita",
                "[windows]\nover-fullscreen = \"steam, krita\"\n",
            ),
            (
                "keyboard.repeated-shortcuts",
                "Super+F11",
                "Super+F12",
                "[keyboard]\nrepeated-shortcuts = \"Super+F11, Super+F12\"\n",
            ),
            (
                "keyboard.locked-shortcuts",
                "Super+F11",
                "Super+F12",
                "[keyboard]\nlocked-shortcuts = \"Super+F11, Super+F12\"\n",
            ),
        ] {
            let new = format!("new.{id}");
            apply(&mut settings, json!({ &new: word(first) })).unwrap();
            apply(&mut settings, json!({ &new: word(other) })).unwrap();
            assert_eq!(file(&settings), written);
            assert_eq!(settings.describe().mistakes(), Vec::<String>::new());
            assert_eq!(
                told_of(&mut settings, id),
                json!(format!("{first}, {other}"))
            );
            for wrong in [first, "", "a, b"] {
                assert!(apply(&mut settings, json!({ &new: word(wrong) })).is_err());
            }
            settings.run(&format!("{id}:{first}.remove")).unwrap();
            assert_eq!(told_of(&mut settings, id), json!(other));
            settings.run(&format!("{id}:{other}.remove")).unwrap();
            assert_eq!(file(&settings).trim(), "");
        }
        let wrong = json!({"new.keyboard.repeated-shortcuts": word("Super+Nokey")});
        assert!(apply(&mut settings, wrong).is_err());
    }

    #[test]
    fn a_layout_keeps_its_variant() {
        let folder = Folder::new("layouts");
        let mut settings = folder.settings();
        let word = |word: &str, second: &str| json!({"word": word, "second": second});
        for (layout, variant) in [("us", "intl"), ("de", ""), ("fr", "bepo")] {
            let new = json!({"new.keyboard.layout": word(layout, variant)});
            apply(&mut settings, new).unwrap();
        }
        let keyboard = |settings: &Settings| settings.load().unwrap().keyboard;
        let own = keyboard(&settings);
        assert_eq!(
            (&*own.layout, &*own.variant),
            ("us, de, fr", "intl, , bepo")
        );
        settings.run("keyboard.layout:us intl.remove").unwrap();
        let own = keyboard(&settings);
        assert_eq!((&*own.layout, &*own.variant), ("de, fr", ", bepo"));
        settings.run("undo.devices").unwrap();
        assert_eq!(keyboard(&settings).layout, "us, de, fr");
        let change = json!({"keyboard.layout:fr bepo": word("fr", "")});
        apply(&mut settings, change).unwrap();
        settings.run("keyboard.layout:us intl.remove").unwrap();
        let own = keyboard(&settings);
        assert_eq!((&*own.layout, &*own.variant), ("de, fr", ""));
    }

    #[test]
    fn a_list_with_usual_words_can_be_empty() {
        let folder = Folder::new("plain");
        let mut settings = folder.settings();
        settings.run("panels.plain:selection.remove").unwrap();
        settings.run("panels.plain:hyprpicker.remove").unwrap();
        assert_eq!(settings.load().unwrap().panels.plain, "");
        for name in ["selection", "hyprpicker"] {
            let new = json!({"new.panels.plain": {"word": name}});
            apply(&mut settings, new).unwrap();
        }
        assert_eq!(file(&settings).trim(), "");
    }

    fn rule(which: &str, name: &str, workspace: &str, float: &str) -> Value {
        let mut form = json!({"which": which, "workspace": workspace, "float": float});
        if !which.starts_with("app:") {
            form[which] = name.into();
        }
        json!({"new.rule": form})
    }

    fn told_of_rules(settings: &mut Settings) -> Vec<(String, String, String)> {
        let page = settings.describe().pages.into_iter();
        let page = page.filter(|page| page.title == "Window rules");
        let items = page.flat_map(|page| page.items);
        items
            .filter(|item| !item.adds)
            .map(|item| (item.id, item.title, item.state.unwrap_or_default()))
            .collect()
    }

    #[test]
    fn rules_for_windows_are_added_changed_and_removed() {
        let folder = Folder::new("windows");
        let mut settings = folder.settings();
        apply(&mut settings, rule("app", "mpv", "", "true")).unwrap();
        apply(&mut settings, rule("title", "*Picture*", "3", "")).unwrap();
        for wrong in [
            rule("app", "MPV", "2", ""),
            rule("app", "", "2", ""),
            rule("app:never-open", "", "2", ""),
            rule("app", "vlc", "ten", ""),
        ] {
            assert!(apply(&mut settings, wrong.clone()).is_err(), "{wrong}");
        }
        let changes = json!({
            "window.0.size": "960x540", "window.0.place": "-20, -20",
            "window.1.app": "firefox", "window.1.focus": "false", "window.1.opacity": "80",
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
        assert_eq!(told_of(&mut settings, "window.1.workspace"), json!("3"));
        let told = told_of_rules(&mut settings);
        let told: Vec<&str> = told.iter().map(|(.., state)| state.as_str()).collect();
        assert_eq!(told, ["Floats", "Workspace 3 · Opacity 80%"]);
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
    fn short_rules_of_the_file_are_rules_as_the_others() {
        let folder = Folder::new("short");
        let mut settings = folder.settings();
        let own = "[rules]\ndiscord = 7\n\"net.lutris.Lutris\" = 9\nsteam = 12\n";
        config::save(&settings.file, own).unwrap();
        let told = |settings: &mut Settings| -> Vec<(String, String)> {
            let rules = told_of_rules(settings).into_iter();
            rules.map(|(id, _, state)| (id, state)).collect()
        };
        let is = |all: &[(&str, &str)]| -> Vec<(String, String)> {
            let all = all.iter();
            all.map(|(id, state)| ((*id).into(), (*state).into()))
                .collect()
        };
        let wanted = is(&[
            ("rule.discord", "Workspace 7"),
            ("rule.net.lutris.Lutris", "Workspace 9"),
            ("rule.steam", "Workspace 12"),
        ]);
        assert_eq!(told(&mut settings), wanted);
        assert_eq!(settings.describe().mistakes(), Vec::<String>::new());
        assert_eq!(told_of(&mut settings, "rules.discord"), json!("7"));
        assert_eq!(value(&mut settings, "rule.steam.workspace"), json!("12"));
        assert!(apply(&mut settings, rule("app", "Discord", "2", "")).is_err());

        let changes = json!({"rule.discord.workspace": "8", "rule.steam.app": "steam_app"});
        apply(&mut settings, changes).unwrap();
        let config = Config::read(&file(&settings)).unwrap();
        assert_eq!(
            (config.rules["discord"], config.rules["steam_app"]),
            (8, 12)
        );
        assert!(config.window.is_empty());

        let id = "rule.net.lutris.Lutris";
        let changes = json!({ format!("{id}.float"): "true", "rule.discord.app": "disc*" });
        apply(&mut settings, changes).unwrap();
        let wanted = is(&[
            ("rule.steam_app", "Workspace 12"),
            ("window.0", "Workspace 8"),
            ("window.1", "Workspace 9 · Floats"),
        ]);
        assert_eq!(told(&mut settings), wanted);
        assert!(apply(&mut settings, json!({"rule.steam_app.size": "wide"})).is_err());
        settings.run("rule.steam_app.remove").unwrap();
        assert!(settings.run("rule.steam_app.remove").is_err());
        settings.run("undo.rules").unwrap();
        assert_eq!(told(&mut settings), wanted);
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
            "Workspaces",
            "Theme",
            "Title bars",
            "Effects",
            "Keyboard and mouse",
            "Apps & startup",
            "Window rules",
            "Screenshots",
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
    fn a_scale_between_the_offered_ones_is_kept() {
        let folder = Folder::new("custom-scale");
        let mut settings = with_screens(&folder);
        let id = "displays.DP-3.scale";
        for wrong in ["0.4", "4.1", "", "wide"] {
            let refused = apply(&mut settings, json!({ id: wrong }));
            assert!(refused.is_err(), "{wrong}");
        }
        assert!(!can_keep(&mut settings));
        apply(&mut settings, json!({ id: "1.3" })).unwrap();
        assert_eq!(value(&mut settings, id), json!("1.3"));
        assert_eq!(settings.describe().mistakes(), Vec::<String>::new());
        settings.run(displays::KEEP).unwrap();
        assert_eq!(file(&settings), "[displays.DP-3]\nscale = 1.3\n");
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
            json!({"windows.gap": 20, "new.keyboard.layout": {"word": "nowhere", "second": ""}}),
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
