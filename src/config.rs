use crate::binds::{Action, Keys, Shortcut};
use crate::displays::Displays;
use crate::motion::Curve;
use crate::picker::{Format, SIZES, ZOOMS};
use serde::Deserialize;
use smithay::input::keyboard::{XkbConfig, xkb};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use toml_edit::{DocumentMut, Item, Table, value};

pub const GAPS: (i32, i32) = (0, 200);
pub const BORDERS: (i32, i32) = (0, 50);
pub const ROUNDINGS: (i32, i32) = (0, 60);
pub const OPACITIES: (i32, i32) = (10, 100);
pub const PERCENTS: (i32, i32) = (0, 100);
pub const SHADOW_RANGES: (i32, i32) = (1, 100);
pub const FALLOFFS: (i32, i32) = (1, 8);
pub const BLUR_SIZES: (i32, i32) = (1, 20);
pub const BLUR_PASSES: (i32, i32) = (1, 6);
pub const NOISES: (i32, i32) = (0, 20);
pub const PACES: (i32, i32) = (20, 400);
pub const DELAYS: (i32, i32) = (100, 2000);
pub const RATES: (i32, i32) = (1, 100);
pub const SPEEDS: (i32, i32) = (-100, 100);
const DISPLAYS: &str = "displays";

pub type Change = (String, Option<toml_edit::Value>);

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Config {
    pub terminal: String,
    pub windows: Windows,
    pub shadow: Shadow,
    pub blur: Blur,
    pub animations: Animations,
    pub panels: Panels,
    pub keyboard: Keyboard,
    pub picker: Picker,
    pub pointer: Pointer,
    pub shortcuts: BTreeMap<String, String>,
    pub commands: BTreeMap<String, String>,
    pub startup: BTreeMap<String, String>,
    pub rules: BTreeMap<String, u32>,
    pub environment: BTreeMap<String, String>,
    pub displays: Displays,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Windows {
    pub gap: i32,
    pub outer_gap: i32,
    pub border: i32,
    pub rounding: i32,
    pub opacity: i32,
    pub inactive_opacity: i32,
    pub active: String,
    pub inactive: String,
    pub focus_follows_mouse: bool,
    pub resize_on_border: bool,
    pub over_fullscreen: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Shadow {
    pub enabled: bool,
    pub range: i32,
    pub falloff: i32,
    pub opacity: i32,
    pub colour: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Blur {
    pub windows: bool,
    pub panels: bool,
    pub size: i32,
    pub passes: i32,
    pub vibrancy: i32,
    pub noise: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Opening {
    #[default]
    Grow,
    Fade,
    None,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Switching {
    #[default]
    Slide,
    SlideVertical,
    Fade,
    None,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Animations {
    pub enabled: bool,
    pub speed: i32,
    pub curve: Curve,
    pub windows: Opening,
    pub movement: bool,
    pub workspaces: Switching,
    pub panels: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Panels {
    pub plain: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Keyboard {
    pub layout: String,
    pub variant: String,
    pub options: String,
    pub repeat_delay: i32,
    pub repeat_rate: i32,
    pub repeated_shortcuts: String,
    pub locked_shortcuts: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Picker {
    pub format: Format,
    pub zoom: i32,
    pub size: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Pointer {
    pub hardware_cursor: bool,
    pub speed: i32,
    pub acceleration: bool,
    pub natural_scroll: bool,
    pub tap: bool,
}

impl Default for Pointer {
    fn default() -> Self {
        Self {
            hardware_cursor: false,
            speed: 0,
            acceleration: true,
            natural_scroll: false,
            tap: true,
        }
    }
}

impl Default for Picker {
    fn default() -> Self {
        Self {
            format: Format::Hex,
            zoom: 10,
            size: 200,
        }
    }
}

impl Default for Windows {
    fn default() -> Self {
        Self {
            gap: 12,
            outer_gap: 12,
            border: 2,
            rounding: 10,
            opacity: 100,
            inactive_opacity: 100,
            active: "#00d9fb".into(),
            inactive: "#3d494c".into(),
            focus_follows_mouse: true,
            resize_on_border: true,
            over_fullscreen: String::new(),
        }
    }
}

impl Default for Shadow {
    fn default() -> Self {
        Self {
            enabled: true,
            range: 18,
            falloff: 3,
            opacity: 73,
            colour: "#000000".into(),
        }
    }
}

impl Default for Blur {
    fn default() -> Self {
        Self {
            windows: true,
            panels: true,
            size: 5,
            passes: 2,
            vibrancy: 12,
            noise: 1,
        }
    }
}

impl Default for Animations {
    fn default() -> Self {
        Self {
            enabled: true,
            speed: 100,
            curve: Curve::default(),
            windows: Opening::default(),
            movement: true,
            workspaces: Switching::default(),
            panels: true,
        }
    }
}

impl Default for Panels {
    fn default() -> Self {
        Self {
            plain: "selection, hyprpicker".into(),
        }
    }
}

impl Opening {
    pub const ALL: [(Self, &'static str, &'static str); 3] = [
        (Self::Grow, "grow", "Grow and fade"),
        (Self::Fade, "fade", "Fade"),
        (Self::None, "none", "None"),
    ];

    pub fn name(self) -> &'static str {
        let own = Self::ALL.iter().find(|(known, ..)| *known == self);
        own.map_or("none", |(_, name, _)| name)
    }
}

impl Switching {
    pub const ALL: [(Self, &'static str, &'static str); 4] = [
        (Self::Slide, "slide", "Slide to the side"),
        (Self::SlideVertical, "slide-vertical", "Slide up and down"),
        (Self::Fade, "fade", "Fade"),
        (Self::None, "none", "None"),
    ];

    pub fn name(self) -> &'static str {
        let own = Self::ALL.iter().find(|(known, ..)| *known == self);
        own.map_or("none", |(_, name, _)| name)
    }
}

impl Windows {
    pub fn is_over_fullscreen(&self, app: &str) -> bool {
        let mut known = self.over_fullscreen.split(',').map(str::trim);
        !app.is_empty() && known.any(|known| known.eq_ignore_ascii_case(app))
    }
}

impl Panels {
    pub fn is_plain(&self, name: &str) -> bool {
        let mut known = self.plain.split(',').map(str::trim);
        known.any(|known| known == name)
    }
}

impl Default for Keyboard {
    fn default() -> Self {
        Self {
            layout: String::new(),
            variant: String::new(),
            options: String::new(),
            repeat_delay: 600,
            repeat_rate: 25,
            repeated_shortcuts: String::new(),
            locked_shortcuts: String::new(),
        }
    }
}

impl Keyboard {
    pub fn keymap(&self) -> XkbConfig<'_> {
        XkbConfig {
            layout: &self.layout,
            variant: &self.variant,
            options: Some(self.options.clone()).filter(|options| !options.is_empty()),
            ..XkbConfig::default()
        }
    }

    pub fn has_keymap_of(&self, other: &Self) -> bool {
        let names = |of: &Self| (of.layout.clone(), of.variant.clone(), of.options.clone());
        names(self) == names(other)
    }

    fn is_known(&self) -> bool {
        let config = self.keymap();
        xkb::Keymap::new_from_names(
            &xkb::Context::new(xkb::CONTEXT_NO_FLAGS),
            config.rules,
            config.model,
            config.layout,
            config.variant,
            config.options,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
        .is_some()
    }
}

pub fn colour(text: &str) -> Option<[f32; 4]> {
    let digits = text.strip_prefix('#').filter(|digits| digits.len() == 6)?;
    let number = u32::from_str_radix(digits, 16).ok()?;
    let [_, red, green, blue] = number.to_be_bytes();
    let part = |part: u8| f32::from(part) / 255.0;
    Some([part(red), part(green), part(blue), 1.0])
}

pub(crate) fn within(name: &str, number: i32, (min, max): (i32, i32)) -> Result<(), String> {
    if (min..=max).contains(&number) {
        Ok(())
    } else {
        Err(format!("{name} has to be between {min} and {max}"))
    }
}

impl Config {
    pub fn read(text: &str) -> Result<Self, String> {
        let config: Self =
            toml_edit::de::from_str(text).map_err(|error| error.message().to_owned())?;
        within("windows.gap", config.windows.gap, GAPS)?;
        within("windows.outer-gap", config.windows.outer_gap, GAPS)?;
        within("windows.border", config.windows.border, BORDERS)?;
        within("windows.rounding", config.windows.rounding, ROUNDINGS)?;
        within("windows.opacity", config.windows.opacity, OPACITIES)?;
        within(
            "windows.inactive-opacity",
            config.windows.inactive_opacity,
            OPACITIES,
        )?;
        within("shadow.range", config.shadow.range, SHADOW_RANGES)?;
        within("shadow.falloff", config.shadow.falloff, FALLOFFS)?;
        within("shadow.opacity", config.shadow.opacity, PERCENTS)?;
        within("blur.size", config.blur.size, BLUR_SIZES)?;
        within("blur.passes", config.blur.passes, BLUR_PASSES)?;
        within("blur.vibrancy", config.blur.vibrancy, PERCENTS)?;
        within("blur.noise", config.blur.noise, NOISES)?;
        within("animations.speed", config.animations.speed, PACES)?;
        within(
            "keyboard.repeat-delay",
            config.keyboard.repeat_delay,
            DELAYS,
        )?;
        within("keyboard.repeat-rate", config.keyboard.repeat_rate, RATES)?;
        if let Some((app, _)) = config.rules.iter().find(|(_, number)| **number == 0) {
            return Err(format!("rules.{app}: workspaces start with 1"));
        }
        let is_name = |name: &str| !name.is_empty() && !name.contains(['=', '\0']);
        if let Some(name) = config.environment.keys().find(|name| !is_name(name)) {
            return Err(format!("environment: {name:?} is not a name"));
        }
        within("pointer.speed", config.pointer.speed, SPEEDS)?;
        within("picker.zoom", config.picker.zoom, ZOOMS)?;
        within("picker.size", config.picker.size, SIZES)?;
        for text in [
            &config.windows.active,
            &config.windows.inactive,
            &config.shadow.colour,
        ] {
            colour(text).ok_or_else(|| format!("{text} is not a colour such as #00d9fb"))?;
        }
        if !config.keyboard.is_known() {
            return Err("this keyboard layout, variant or option is not known".into());
        }
        config.keys()?;
        config.special_keys()?;
        config.displays.check()?;
        Ok(config)
    }

    pub fn keys_of(&self, action: Action) -> &str {
        self.shortcuts
            .get(action.name())
            .map_or(action.usual(), String::as_str)
    }

    pub fn special_keys(&self) -> Result<[HashSet<Keys>; 2], String> {
        let read = |list: &str| -> Result<HashSet<Keys>, String> {
            let all = list.split(',').map(str::trim);
            all.filter(|keys| !keys.is_empty())
                .map(Keys::read)
                .collect()
        };
        let own = &self.keyboard;
        Ok([read(&own.repeated_shortcuts)?, read(&own.locked_shortcuts)?])
    }

    pub fn keys(&self) -> Result<HashMap<Keys, Shortcut>, String> {
        if let Some(name) = self
            .shortcuts
            .keys()
            .find(|name| Action::ALL.iter().all(|action| action.name() != *name))
        {
            return Err(format!("shortcuts.{name} is not known"));
        }
        let actions = Action::ALL
            .into_iter()
            .map(|action| (self.keys_of(action), Shortcut::Action(action)))
            .filter(|(keys, _)| !keys.is_empty());
        let commands = self
            .commands
            .iter()
            .map(|(keys, command)| (keys.as_str(), Shortcut::Command(command.clone())));
        let mut known = HashMap::new();
        for (text, shortcut) in actions.chain(commands) {
            if known.insert(Keys::read(text)?, shortcut).is_some() {
                return Err(format!("{text} is used for two things"));
            }
        }
        Ok(known)
    }
}

pub fn written(file: &Path) -> std::io::Result<String> {
    match fs::read_to_string(file) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(String::new()),
        read => read,
    }
}

pub fn file() -> PathBuf {
    let folder = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    folder("XDG_CONFIG_HOME")
        .or_else(|| folder("HOME").map(|home| home.join(".config")))
        .unwrap_or_default()
        .join("zestwm/config.toml")
}

fn place<'a>(
    document: &'a mut DocumentMut,
    id: &'a str,
) -> Result<(&'a mut Table, &'a str), String> {
    let Some((section, name)) = id.split_once('.') else {
        return Ok((document.as_table_mut(), id));
    };
    match name.split_once('.').filter(|_| section == DISPLAYS) {
        Some((screen, name)) => {
            let displays = inside(document.as_table_mut(), section, true)?;
            Ok((inside(displays, screen, false)?, name))
        }
        None => Ok((inside(document.as_table_mut(), section, false)?, name)),
    }
}

fn inside<'a>(
    table: &'a mut Table,
    section: &str,
    is_implicit: bool,
) -> Result<&'a mut Table, String> {
    let new = || {
        let mut table = Table::new();
        table.set_implicit(is_implicit);
        Item::Table(table)
    };
    table
        .entry(section)
        .or_insert_with(new)
        .as_table_mut()
        .ok_or_else(|| format!("{section} has to be a section of the file"))
}

fn remove_empty(table: &mut Table) {
    for (_, item) in table.iter_mut() {
        if let Some(table) = item.as_table_mut() {
            remove_empty(table);
        }
    }
    let emptied: Vec<String> = table
        .iter()
        .filter(|(_, item)| item.as_table().is_some_and(Table::is_empty))
        .map(|(name, _)| name.to_owned())
        .collect();
    for name in emptied {
        table.remove(&name);
    }
}

pub fn changed(text: &str, changes: &[Change]) -> Result<String, String> {
    let mut document: DocumentMut = text
        .parse()
        .map_err(|error: toml_edit::TomlError| error.message().to_owned())?;
    for (id, wanted) in changes {
        let (table, name) = place(&mut document, id)?;
        match (wanted, table.get_mut(name)) {
            (None, _) => {
                table.remove(name);
            }
            (Some(wanted), Some(Item::Value(old))) => {
                let mut wanted = wanted.clone();
                *wanted.decor_mut() = old.decor().clone();
                *old = wanted;
            }
            (Some(wanted), _) => {
                table.insert(name, value(wanted.clone()));
            }
        }
    }
    remove_empty(document.as_table_mut());
    let text = document.to_string();
    Config::read(&text)?;
    Ok(text)
}

pub fn save(file: &Path, text: &str) -> std::io::Result<()> {
    let target = fs::canonicalize(file).unwrap_or_else(|_| file.to_owned());
    let folder = target.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(folder)?;
    let draft = folder.join(format!(".config.toml.{}", std::process::id()));
    let written = fs::File::create(&draft).and_then(|mut draft| {
        draft.write_all(text.as_bytes())?;
        draft.sync_all()
    });
    written
        .and_then(|()| fs::rename(&draft, &target))
        .inspect_err(|_| {
            let _ = fs::remove_file(&draft);
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_file_gives_the_usual_settings() {
        let config = Config::read("").unwrap();
        assert_eq!(config, Config::default());
        assert_eq!(config.keys().unwrap().len(), Action::ALL.len());
    }

    #[test]
    fn mistakes_are_told() {
        for (text, word) in [
            ("[windows]\ngap = -1", "windows.gap"),
            ("[windows]\nborder = 90", "windows.border"),
            ("[windows]\nouter-gap = 201", "windows.outer-gap"),
            ("[windows]\nrounding = 61", "windows.rounding"),
            ("[windows]\nopacity = 5", "windows.opacity"),
            ("[windows]\ninactive-opacity = 101", "inactive-opacity"),
            ("[shadow]\nrange = 0", "shadow.range"),
            ("[shadow]\ncolour = \"black\"", "black"),
            ("[blur]\npasses = 9", "blur.passes"),
            ("[blur]\nsize = 0", "blur.size"),
            ("[animations]\nspeed = 0", "animations.speed"),
            ("[animations]\ncurve = \"round\"", "round"),
            ("[animations]\nworkspaces = \"spin\"", "spin"),
            ("[windows]\nactive = \"red\"", "red"),
            ("[keyboard]\nlayout = \"nowhere\"", "layout"),
            ("[keyboard]\nrepeat-rate = 0", "repeat-rate"),
            ("[pointer]\nspeed = 101", "pointer.speed"),
            ("[keyboard]\nrepeated-shortcuts = \"Super+Nokey\"", "Nokey"),
            ("[keyboard]\nlocked-shortcuts = \"Super+Nokey\"", "Nokey"),
            ("[rules]\nsteam = 0", "rules.steam"),
            ("[environment]\n\"A=B\" = \"c\"", "A=B"),
            (
                "[displays.DP-1]\nworkspaces = [0]",
                "displays.DP-1.workspaces",
            ),
            ("[picker]\nformat = \"lab\"", "lab"),
            ("[picker]\nzoom = 1", "picker.zoom"),
            ("[picker]\nsize = 601", "picker.size"),
            ("[shortcuts]\nclose = \"Super+Nokey\"", "Nokey"),
            ("[shortcuts]\nclose = \"Super+F\"", "two things"),
            ("[shortcuts]\nfly = \"Super+Y\"", "shortcuts.fly"),
            ("[commands]\n\"super+q\" = \"true\"", "two things"),
            ("windows = 5", "invalid type"),
            ("[displays]\nmain = \"a b\"", "a b"),
            ("[displays]\narrangement = [[\"DP/1\"]]", "DP/1"),
            ("[displays.DP-1]\nscale = 9", "displays.DP-1.scale"),
            ("[displays.DP-1]\nmode = \"big\"", "big is not a mode"),
            ("[displays.DP-1]\nmode = \"0x0\"", "0x0 is not a mode"),
            ("[displays.DP-1]\nrotation = 45", "rotation 45"),
            ("[displays]\nDP-1 = 5", "invalid type"),
        ] {
            let error = Config::read(text).unwrap_err();
            assert!(error.contains(word), "{text}: {error}");
        }
    }

    #[test]
    fn an_empty_shortcut_turns_it_off() {
        let config = Config::read("[shortcuts]\nexit = \"\"").unwrap();
        assert_eq!(config.keys().unwrap().len(), Action::ALL.len() - 1);
    }

    #[test]
    fn colours_are_read() {
        assert_eq!(colour("#ff0000"), Some([1.0, 0.0, 0.0, 1.0]));
        for wrong in ["ff0000", "#ff00", "#gg0000", "#ff00000"] {
            assert_eq!(colour(wrong), None);
        }
    }

    #[test]
    fn apps_are_listed_with_commas() {
        let is_over = |list: &str, app: &str| {
            let text = format!("[windows]\nover-fullscreen = \"{list}\"");
            Config::read(&text).unwrap().windows.is_over_fullscreen(app)
        };
        assert!(is_over("steam_app_220, Game", "game"));
        assert!(is_over("steam_app_220, Game", "steam_app_220"));
        assert!(!is_over("steam_app_220, Game", "steam"));
        assert!(!is_over("", ""));
    }

    #[test]
    fn a_change_keeps_the_rest_of_the_file() {
        let before =
            "terminal = \"kitty\" # mine\n\n# spacing\n[windows]\ngap = 5 # small\nborder = 1\n";
        let after = changed(
            before,
            &[
                ("windows.gap".into(), Some(20.into())),
                ("windows.border".into(), None),
                ("shortcuts.close".into(), Some("Super+C".into())),
            ],
        )
        .unwrap();
        assert_eq!(
            after,
            "terminal = \"kitty\" # mine\n\n# spacing\n[windows]\ngap = 20 # small\n\n[shortcuts]\nclose = \"Super+C\"\n"
        );
        let without = changed(&after, &[("shortcuts.close".into(), None)]).unwrap();
        assert!(!without.contains("shortcuts"));
    }

    #[test]
    fn a_screen_has_a_section_of_its_own() {
        let scale = |scale: f64| ("displays.DP-3.scale".into(), Some(scale.into()));
        let after = changed("[windows]\ngap = 5\n", &[scale(1.5)]).unwrap();
        assert_eq!(
            after,
            "[windows]\ngap = 5\n\n[displays.DP-3]\nscale = 1.5\n"
        );
        let main = ("displays.main".into(), Some("DP-3".into()));
        let both = changed(&after, &[main, scale(2.0)]).unwrap();
        let displays = Config::read(&both).unwrap().displays;
        assert_eq!(displays.main.as_deref(), Some("DP-3"));
        assert_eq!(displays.screens["DP-3"].scale, 2.0);
        assert!(both.contains("[displays]\nmain = \"DP-3\"\n"), "{both}");
        let none = [
            ("displays.main".into(), None),
            ("displays.DP-3.scale".into(), None),
        ];
        assert_eq!(changed(&both, &none).unwrap(), "[windows]\ngap = 5\n");
    }

    #[test]
    fn a_wrong_change_is_refused() {
        let wrong = [("shortcuts.close".into(), Some("Super+F".into()))];
        assert!(changed("", &wrong).is_err());
        assert!(changed("windows = 1", &[("windows.gap".into(), Some(1.into()))]).is_err());
    }
}
