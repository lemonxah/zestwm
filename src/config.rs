use crate::binds::{Action, Keys, Shortcut, typing_problem};
use crate::css::Off;
use crate::displays::Displays;
use crate::layouts::{Layout, Way};
use crate::motion::Curve;
use crate::palette::{self, Palette, USUAL_FILE};
use crate::particles::Falling;
use crate::picker::{Format, SIZES, ZOOMS};
use crate::player::keys_in;
use crate::rules::{self, Rule};
use crate::style::{Bars, Sketch};
use serde::Deserialize;
use smithay::input::keyboard::{XkbConfig, xkb};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, value};

const NAME: &str = "zestwm/config.toml";
pub const GAPS: (i32, i32) = (0, 200);
pub const BORDERS: (i32, i32) = (0, 50);
pub const ROUNDINGS: (i32, i32) = (0, 60);
pub const OPACITIES: (i32, i32) = (10, 100);
pub const PERCENTS: (i32, i32) = (0, 100);
pub const SHADOW_RANGES: (i32, i32) = (1, 100);
pub const FALLOFFS: (i32, i32) = (1, 8);
pub const ANGLES: (i32, i32) = (0, 359);
pub const BLUR_SIZES: (i32, i32) = (1, 20);
pub const BLUR_PASSES: (i32, i32) = (1, 6);
pub const NOISES: (i32, i32) = (0, 20);
pub const PACES: (i32, i32) = (20, 400);
pub const DIMS: (i32, i32) = (5, 80);
pub const AMOUNTS: (i32, i32) = (10, 200);
pub const DELAYS: (i32, i32) = (100, 2000);
pub const RATES: (i32, i32) = (1, 100);
pub const SPEEDS: (i32, i32) = (-100, 100);
pub const FINGERS: (i32, i32) = (0, 5);
const DISPLAYS: &str = "displays";
const WINDOWS: &str = "window";

pub type Change = (String, Option<toml_edit::Value>);

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Config {
    pub terminal: String,
    pub theme: Theme,
    pub windows: Windows,
    pub gradient: Gradient,
    pub shadow: Shadow,
    pub glow: Glow,
    pub blur: Blur,
    pub dim: Dim,
    pub particles: Particles,
    pub animations: Animations,
    pub panels: Panels,
    pub keyboard: Keyboard,
    pub picker: Picker,
    pub pointer: Pointer,
    pub shortcuts: BTreeMap<String, String>,
    pub commands: BTreeMap<String, String>,
    pub app_shortcuts: BTreeMap<String, String>,
    pub startup: BTreeMap<String, String>,
    pub rules: BTreeMap<String, u32>,
    pub layout: Layouts,
    pub workspaces: BTreeMap<String, String>,
    pub bars: Sketch,
    pub x11: X11,
    pub window: Vec<Rule>,
    pub devices: BTreeMap<String, String>,
    pub pads: BTreeMap<String, String>,
    pub environment: BTreeMap<String, String>,
    pub displays: Displays,
    #[serde(skip)]
    pub off: Off,
    #[serde(skip)]
    pub set: BTreeSet<String>,
    #[serde(skip)]
    pub left_out: Vec<String>,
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

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Layouts {
    pub mode: Way,
    pub tiles: Layout,
    pub dynamic_workspaces: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Theme {
    pub name: String,
    pub dynamic: bool,
    pub colours: String,
    pub style: String,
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
pub struct Gradient {
    pub enabled: bool,
    pub middle: String,
    pub end: String,
    pub angle: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Glow {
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

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Dim {
    pub enabled: bool,
    pub strength: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Particles {
    pub enabled: bool,
    pub kind: Falling,
    pub amount: i32,
    pub colour: String,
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
    pub wobble: bool,
    pub dodge: bool,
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
    pub programs_take_shortcuts: bool,
    pub bell: String,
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
    pub touchpad_natural_scroll: bool,
    pub tap: bool,
    pub left_handed: bool,
    pub swipe_fingers: i32,
    pub zoom_wheel: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct X11 {
    pub sharp: bool,
}

impl Default for X11 {
    fn default() -> Self {
        Self { sharp: true }
    }
}

impl Default for Pointer {
    fn default() -> Self {
        Self {
            hardware_cursor: false,
            speed: 0,
            acceleration: true,
            natural_scroll: false,
            touchpad_natural_scroll: false,
            tap: true,
            left_handed: false,
            swipe_fingers: 3,
            zoom_wheel: true,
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
            active: "accent".into(),
            inactive: "border".into(),
            focus_follows_mouse: true,
            resize_on_border: true,
            over_fullscreen: String::new(),
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            name: "glass".into(),
            dynamic: true,
            colours: USUAL_FILE.into(),
            style: "zestwm/style.css".into(),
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

impl Default for Gradient {
    fn default() -> Self {
        Self {
            enabled: false,
            middle: "accent 50% accent-second".into(),
            end: "accent-second".into(),
            angle: 45,
        }
    }
}

impl Default for Glow {
    fn default() -> Self {
        Self {
            enabled: false,
            range: 7,
            falloff: 3,
            opacity: 13,
            colour: "accent".into(),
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

impl Default for Dim {
    fn default() -> Self {
        Self {
            enabled: false,
            strength: 25,
        }
    }
}

impl Default for Particles {
    fn default() -> Self {
        Self {
            enabled: false,
            kind: Falling::default(),
            amount: 60,
            colour: "accent".into(),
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
            wobble: false,
            dodge: true,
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
            programs_take_shortcuts: true,
            bell: String::new(),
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

fn set_in(text: &str) -> BTreeSet<String> {
    let document = text.parse::<DocumentMut>().unwrap_or_default();
    let own = document.get("windows").and_then(Item::as_table_like);
    let own = own.into_iter().flat_map(|own| own.iter());
    own.map(|(name, _)| format!("windows.{name}")).collect()
}

fn switched_off(text: &str) -> Off {
    let document = text.parse::<DocumentMut>().unwrap_or_default();
    let is_off = |section: &str, name: &str| {
        let own = document.get(section).and_then(|section| section.get(name));
        own.and_then(Item::as_bool) == Some(false)
    };
    Off {
        shadows: is_off("shadow", "enabled"),
        glow: is_off("glow", "enabled"),
        gradients: is_off("gradient", "enabled"),
        blur_in_windows: is_off("blur", "windows"),
        blur_in_panels: is_off("blur", "panels"),
        wobble: is_off("animations", "wobble"),
    }
}

impl Config {
    pub fn read(text: &str) -> Result<Self, String> {
        let mut config: Self =
            toml_edit::de::from_str(text).map_err(|error| error.message().to_owned())?;
        config.off = switched_off(text);
        config.set = set_in(text);
        config.leave_out_keys_for_typing();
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
        within("gradient.angle", config.gradient.angle, ANGLES)?;
        within("glow.range", config.glow.range, SHADOW_RANGES)?;
        within("glow.falloff", config.glow.falloff, FALLOFFS)?;
        within("glow.opacity", config.glow.opacity, PERCENTS)?;
        within("blur.size", config.blur.size, BLUR_SIZES)?;
        within("blur.passes", config.blur.passes, BLUR_PASSES)?;
        within("blur.vibrancy", config.blur.vibrancy, PERCENTS)?;
        within("blur.noise", config.blur.noise, NOISES)?;
        within("dim.strength", config.dim.strength, DIMS)?;
        within("particles.amount", config.particles.amount, AMOUNTS)?;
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
        for (number, name) in &config.workspaces {
            if number.parse::<u32>().ok().is_none_or(|number| number == 0) {
                return Err(format!("workspaces.{number}: workspaces start with 1"));
            }
            if Layout::named(name).is_none() && Way::named(name).is_none() {
                return Err(format!("workspaces.{number}: {name} is not a layout"));
            }
        }
        Bars::of([&config.bars])?;
        config.window.iter().try_for_each(Rule::check)?;
        let is_name = |name: &str| !name.is_empty() && !name.contains(['=', '\0']);
        if let Some(name) = config.environment.keys().find(|name| !is_name(name)) {
            return Err(format!("environment: {name:?} is not a name"));
        }
        for (name, keys) in config.pads.iter().filter(|(_, keys)| !keys.is_empty()) {
            keys_in(keys).map_err(|error| format!("pads: {name}: {error}"))?;
        }
        within("pointer.speed", config.pointer.speed, SPEEDS)?;
        within(
            "pointer.swipe-fingers",
            config.pointer.swipe_fingers,
            FINGERS,
        )?;
        within("picker.zoom", config.picker.zoom, ZOOMS)?;
        within("picker.size", config.picker.size, SIZES)?;
        for text in [
            &config.windows.active,
            &config.windows.inactive,
            &config.gradient.middle,
            &config.gradient.end,
            &config.shadow.colour,
            &config.glow.colour,
            &config.particles.colour,
        ] {
            palette::check(text)?;
        }
        if !config.keyboard.is_known() {
            return Err("this keyboard layout, variant or option is not known".into());
        }
        config.keys()?;
        config.special_keys()?;
        config.displays.check()?;
        Ok(config)
    }

    pub fn dyed(mut self, palette: &Palette) -> Self {
        for text in [
            &mut self.windows.active,
            &mut self.windows.inactive,
            &mut self.gradient.middle,
            &mut self.gradient.end,
            &mut self.shadow.colour,
            &mut self.glow.colour,
            &mut self.particles.colour,
        ] {
            *text = palette.dyed(text);
        }
        self
    }

    fn leave_out_keys_for_typing(&mut self) {
        let left_out = &mut self.left_out;
        let mut is_kept = |id: String, keys: &str| {
            let problem = typing_problem(keys);
            let is_kept = problem.is_none();
            left_out.extend(problem.map(|problem| format!("{id}: {problem}")));
            is_kept
        };
        self.shortcuts
            .retain(|name, keys| is_kept(format!("shortcuts.{name}"), keys));
        self.commands
            .retain(|keys, _| is_kept(format!("commands.{keys}"), keys));
        self.app_shortcuts
            .retain(|name, keys| is_kept(format!("app-shortcuts.{name}"), keys));
    }

    pub fn keys_of(&self, action: Action) -> &str {
        self.shortcuts
            .get(action.name())
            .map_or(action.usual(), String::as_str)
    }

    fn gives_way(&self, action: Action) -> bool {
        action.gives_way() && !self.shortcuts.contains_key(action.name())
    }

    pub fn user_of(&self, keys: &Keys) -> Option<String> {
        match self.keys().ok()?.get(keys)? {
            Shortcut::Action(action) if self.gives_way(*action) => None,
            Shortcut::Action(action) => Some(action.label().into()),
            Shortcut::Command(command) => Some(command.clone()),
            Shortcut::App(name) => Some(name.clone()),
        }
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
        let gives_way = |action: &Action| self.gives_way(*action);
        let (late, actions): (Vec<Action>, Vec<Action>) =
            Action::ALL.into_iter().partition(gives_way);
        let of = |action: Action| (self.keys_of(action), Shortcut::Action(action));
        let commands = self
            .commands
            .iter()
            .map(|(keys, command)| (keys.as_str(), Shortcut::Command(command.clone())));
        let apps = self
            .app_shortcuts
            .iter()
            .map(|(name, keys)| (keys.as_str(), Shortcut::App(name.clone())));
        let own = actions.into_iter().map(of).chain(commands).chain(apps);
        let mut known = HashMap::new();
        for (text, shortcut) in own {
            let is_empty = text.is_empty() && !matches!(shortcut, Shortcut::Command(_));
            if !is_empty && known.insert(Keys::read(text)?, shortcut).is_some() {
                return Err(format!("{text} is used for two things"));
            }
        }
        for (text, shortcut) in late.into_iter().map(of) {
            known.entry(Keys::read(text)?).or_insert(shortcut);
        }
        Ok(known)
    }
}

fn common_folders() -> Vec<PathBuf> {
    let folders = std::env::var_os("XDG_CONFIG_DIRS")
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "/etc/xdg".into());
    std::env::split_paths(&folders)
        .filter(|folder| folder.is_absolute())
        .collect()
}

fn read_or_common(file: &Path, own: &Path, folders: &[PathBuf]) -> std::io::Result<String> {
    match fs::read_to_string(file) {
        Err(error) if error.kind() == ErrorKind::NotFound => {
            let folders = if file == own { folders } else { &[] };
            folders
                .iter()
                .map(|folder| fs::read_to_string(folder.join(NAME)))
                .find(|read| !matches!(read, Err(error) if error.kind() == ErrorKind::NotFound))
                .unwrap_or_else(|| Ok(String::new()))
        }
        read => read,
    }
}

pub fn written(own: &Path) -> std::io::Result<String> {
    read_or_common(own, &file(), &common_folders())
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
        .join(NAME)
}

fn window_rules(document: &mut DocumentMut) -> Result<&mut ArrayOfTables, String> {
    document
        .entry(WINDOWS)
        .or_insert_with(|| Item::ArrayOfTables(ArrayOfTables::new()))
        .as_array_of_tables_mut()
        .ok_or_else(|| "the rules for windows have to be sections [[window]]".into())
}

fn place<'a>(
    document: &'a mut DocumentMut,
    id: &'a str,
) -> Result<(&'a mut Table, &'a str), String> {
    let Some((section, name)) = id.split_once('.') else {
        return Ok((document.as_table_mut(), id));
    };
    if section == WINDOWS {
        let (index, name) = name.split_once('.').ok_or("the rule has no such setting")?;
        let index: usize = index.parse().map_err(|_| "there is no such rule")?;
        let rules = window_rules(document)?;
        if index == rules.len() {
            rules.push(Table::new());
        }
        let rule = rules.get_mut(index).ok_or("there is no such rule")?;
        return Ok((rule, name));
    }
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

fn check_keys(id: &str, wanted: &toml_edit::Value) -> Result<(), String> {
    let (section, name) = id.split_once('.').unwrap_or_default();
    let keys = match section {
        "commands" => Some(name),
        "shortcuts" | "app-shortcuts" => wanted.as_str(),
        _ => None,
    };
    keys.and_then(typing_problem).map_or(Ok(()), Err)
}

pub fn changed(text: &str, changes: &[Change]) -> Result<String, String> {
    let mut document: DocumentMut = text
        .parse()
        .map_err(|error: toml_edit::TomlError| error.message().to_owned())?;
    for (id, wanted) in changes {
        if let Some(index) = id.strip_prefix(rules::TABLE).and_then(|id| id.parse().ok()) {
            let rules = window_rules(&mut document)?;
            if index < rules.len() {
                rules.remove(index);
            }
            continue;
        }
        if let Some(wanted) = wanted {
            check_keys(id, wanted)?;
        }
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
    fn a_missing_file_gives_the_common_settings() {
        let folder = std::env::temp_dir().join(format!("zestwm-common-{}", std::process::id()));
        let own = folder.join("own/config.toml");
        let folders = ["none", "first", "second"].map(|name| folder.join(name));
        let read = |file: &Path| read_or_common(file, &own, &folders).unwrap();
        assert_eq!(read(&own), "");
        for name in ["first", "second"] {
            let common = folder.join(name).join(NAME);
            save(&common, &format!("terminal = \"{name}\"\n")).unwrap();
        }
        assert_eq!(read(&own), "terminal = \"first\"\n");
        assert_eq!(read(&folder.join("other.toml")), "");
        save(&own, "").unwrap();
        assert_eq!(read(&own), "");
        fs::remove_dir_all(&folder).unwrap();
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
    fn the_way_out_of_a_program_gives_way_to_own_commands() {
        let config = Config::read("[commands]\n\"Super+Escape\" = \"true\"").unwrap();
        let keys = config.keys().unwrap();
        let own = keys.get(&Keys::read("Super+Escape").unwrap());
        assert_eq!(own, Some(&Shortcut::Command("true".into())));
        let twice = "[shortcuts]\nshortcuts = \"Super+E\"\n[commands]\n\"Super+E\" = \"true\"";
        assert!(Config::read(twice).is_err());
    }

    #[test]
    fn keys_for_typing_are_left_out_and_not_written() {
        let text = "[shortcuts]\nclose = \"Shift+q\"\n[commands]\n\"g\" = \"true\"\n\"F9\" = \"true\"\n[app-shortcuts]\n\"app:talk\" = \"Shift+g\"\n\"app:mute\" = \"Ctrl+g\"\n";
        let config = Config::read(text).unwrap();
        assert_eq!(config.keys_of(Action::Close), Action::Close.usual());
        assert_eq!(config.commands.len(), 1);
        assert_eq!(config.app_shortcuts.len(), 1);
        assert_eq!(config.left_out.len(), 3);
        assert!(config.left_out[2].starts_with("app-shortcuts.app:talk: Shift+g is for typing"));
        for (id, keys) in [
            ("shortcuts.close", "Shift+q"),
            ("commands.Shift+g", "true"),
            ("app-shortcuts.app:mute", "g"),
        ] {
            let error = changed(text, &[(id.into(), Some(keys.into()))]).unwrap_err();
            assert!(error.contains("is for typing"), "{id}: {error}");
        }
        let after = changed(
            text,
            &[("app-shortcuts.app:talk".into(), Some("F8".into()))],
        );
        assert!(after.unwrap().contains("\"app:talk\" = \"F8\""));
        let after = changed(text, &[("commands.g".into(), None)]).unwrap();
        assert!(!after.contains("\"g\""));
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
