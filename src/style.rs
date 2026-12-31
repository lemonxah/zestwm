use crate::config::{BORDERS, Config, ROUNDINGS, Windows, within};
use crate::css::{Mood, Off, Sheet, Style, Tree, file_beside, section, usual};
use crate::dress::{Facts, panel_in};
use crate::measured::measured;
use crate::palette::{self, Palette, check, is_light};
use crate::pictures::{Pictures, pictures_in};
use crate::presets;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

pub const BAR_HEIGHTS: (i32, i32) = (18, 60);
pub const MARGINS: (i32, i32) = (0, 60);
pub const FONT_SIZES: (i32, i32) = (0, 40);
pub const BUTTON_SIZES: (i32, i32) = (8, 60);
pub const BUTTON_SPACES: (i32, i32) = (0, 40);
pub const LINES: (i32, i32) = (0, 6);
pub const EDGES: (i32, i32) = (0, 400);
pub const PERCENTS: (i32, i32) = (0, 100);
const DEEPEST: usize = 8;
const FILE: &str = "theme.toml";
const THEMES: &str = "zestwm/themes";
pub(crate) const SAMPLE: &str = "sample";
const STYLES_OF_THE_SHELL: [&str; 7] = [
    "glass",
    "flat",
    "transparent",
    "neon",
    "outline",
    "gradient",
    "round",
];
const PARTS_OF_THE_SHELL: [&str; 2] = ["bar", "notifications"];

const OWN_THEMES: [(&str, &str); 13] = [
    ("glass", include_str!("themes/glass.toml")),
    ("flat", include_str!("themes/flat.toml")),
    ("dots", include_str!("themes/dots.toml")),
    ("wide", include_str!("themes/wide.toml")),
    ("catppuccin", include_str!("themes/catppuccin.toml")),
    ("dracula", include_str!("themes/dracula.toml")),
    ("everforest", include_str!("themes/everforest.toml")),
    ("gruvbox", include_str!("themes/gruvbox.toml")),
    ("nord", include_str!("themes/nord.toml")),
    ("one", include_str!("themes/one.toml")),
    ("rose-pine", include_str!("themes/rose-pine.toml")),
    ("solarized", include_str!("themes/solarized.toml")),
    ("tokyo-night", include_str!("themes/tokyo-night.toml")),
];

pub type Sketch = Map<String, Value>;

macro_rules! choices {
    ($kind:ident: $($one:ident $name:literal $label:literal),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
        pub enum $kind {
            $(#[serde(rename = $name)] $one),+
        }

        impl $kind {
            pub const ALL: &[(Self, &'static str, &'static str)] =
                &[$((Self::$one, $name, $label)),+];

            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$one => $name),+
                }
            }
        }
    };
}

choices!(Side: Left "left" "Left", Right "right" "Right");

choices!(Align:
    Left "left" "Left",
    Centre "centre" "In the middle",
    Right "right" "Right",
    Hidden "hidden" "Not shown",
);

choices!(Slope:
    None "none" "None",
    Down "down" "From top to bottom",
    Across "across" "From left to right",
);

choices!(Shape:
    Round "round" "Round",
    Rounded "rounded" "Rounded square",
    Square "square" "Square",
    Full "full" "As high as the bar",
);

choices!(When:
    Always "always" "Always",
    Hover "hover" "Below the pointer",
    Never "never" "Never",
);

choices!(Button:
    Icon "icon" "Icon of the program",
    Aside "aside" "Put aside",
    Maximise "maximise" "Maximise",
    Fullscreen "fullscreen" "Fullscreen",
    Tab "tab" "Into a tab",
    Close "close" "Close",
    Space "space" "Space",
);

choices!(Deed:
    None "none" "Nothing",
    Maximise "maximise" "Maximise",
    Aside "aside" "Put aside",
    Fullscreen "fullscreen" "Fullscreen",
    Tab "tab" "Into a tab",
    Close "close" "Close",
);

choices!(Wheel:
    None "none" "Nothing",
    Maximise "maximise" "Maximise and back",
);

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Bars {
    pub preset: String,
    pub tabs: bool,
    pub height: i32,
    pub margin: i32,
    pub title: Align,
    pub font: String,
    pub font_size: i32,
    pub bold: bool,
    pub text: String,
    pub inactive_text: String,
    pub text_shadow: i32,
    pub active: String,
    pub active_end: String,
    pub inactive: String,
    pub inactive_end: String,
    pub gradient: Slope,
    pub opacity: i32,
    pub inactive_opacity: i32,
    pub blur: bool,
    pub shine: i32,
    pub line: i32,
    pub line_colour: String,
    pub buttons: Option<Side>,
    pub left: String,
    pub right: String,
    pub button_shape: Shape,
    pub button_size: i32,
    pub button_space: i32,
    pub button_plate: When,
    pub button_sign: When,
    pub button: String,
    pub button_opacity: i32,
    pub inactive_button: String,
    pub aside: String,
    pub maximise: String,
    pub fullscreen: String,
    pub tab: String,
    pub close: String,
    pub double_click: Deed,
    pub middle_click: Deed,
    pub right_click: Deed,
    pub wheel: Wheel,
    pub picture_edge: i32,
}

#[derive(Clone)]
pub struct Look {
    pub bars: Bars,
    pub palette: Arc<Palette>,
    pub sheet: Rc<Sheet>,
    pub text: Arc<str>,
    pub ground: [f32; 4],
    pub theme: Arc<Value>,
    watched: Vec<PathBuf>,
    seen: u64,
    mark: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Theme {
    pub name: String,
    pub label: String,
    pub about: String,
    pub origin: Origin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Zestwm,
    Installed,
    User,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
struct About {
    name: Option<String>,
    about: String,
    based_on: Option<String>,
    bars: Sketch,
    windows: Shapes,
    colours: Option<Texts>,
    light: Option<Texts>,
    shell: Texts,
}

type Texts = BTreeMap<String, String>;

#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
struct Shapes {
    border: Option<i32>,
    rounding: Option<i32>,
    active: Option<String>,
    inactive: Option<String>,
}

#[derive(Default)]
struct Colours {
    own: Option<Palette>,
    light: Option<Palette>,
}

struct Found {
    name: String,
    about: About,
    folder: Option<PathBuf>,
    sheet: Option<PathBuf>,
}

impl Default for Bars {
    fn default() -> Self {
        Self {
            preset: presets::OF_THE_THEME.into(),
            tabs: true,
            height: 30,
            margin: 6,
            title: Align::Centre,
            font: String::new(),
            font_size: 0,
            bold: false,
            text: "text".into(),
            inactive_text: "text-muted".into(),
            text_shadow: 45,
            active: "accent 45% surface".into(),
            active_end: "accent-second 30% surface".into(),
            inactive: "surface".into(),
            inactive_end: "surface".into(),
            gradient: Slope::Across,
            opacity: 74,
            inactive_opacity: 72,
            blur: true,
            shine: 22,
            line: 0,
            line_colour: "accent 50% surface".into(),
            buttons: None,
            left: "icon".into(),
            right: "aside, maximise, close".into(),
            button_shape: Shape::Round,
            button_size: 22,
            button_space: 6,
            button_plate: When::Hover,
            button_sign: When::Always,
            button: "text".into(),
            button_opacity: 20,
            inactive_button: String::new(),
            aside: String::new(),
            maximise: String::new(),
            fullscreen: String::new(),
            tab: String::new(),
            close: "danger".into(),
            double_click: Deed::Maximise,
            middle_click: Deed::None,
            right_click: Deed::None,
            wheel: Wheel::None,
            picture_edge: 0,
        }
    }
}

pub fn listed(text: &str) -> Result<Vec<Button>, String> {
    let names = text.split(',').map(str::trim);
    let button = |name: &str| {
        let own = Button::ALL.iter().find(|(_, known, _)| *known == name);
        own.map(|(button, ..)| *button)
            .ok_or_else(|| format!("{name} is not a button"))
    };
    names.filter(|name| !name.is_empty()).map(button).collect()
}

impl Bars {
    pub fn of<'a>(layers: impl IntoIterator<Item = &'a Sketch>) -> Result<Self, String> {
        let mut whole = Sketch::new();
        for layer in layers {
            if layer.contains_key("buttons") {
                whole.remove("left");
                whole.remove("right");
            }
            whole.extend(layer.clone());
        }
        let has_lists = ["left", "right"].map(|name| whole.contains_key(name));
        for (name, value) in &whole {
            let one = Sketch::from_iter([(name.clone(), value.clone())]);
            serde_json::from_value::<Self>(Value::Object(one))
                .map_err(|error| format!("bars.{name}: {error}"))?;
        }
        let mut own: Self = serde_json::from_value(Value::Object(whole))
            .map_err(|error| format!("bars: {error}"))?;
        if let Some(side) = own.buttons {
            let lists = match side {
                Side::Left => ["close, maximise, aside", ""],
                Side::Right => ["icon", "aside, maximise, close"],
            };
            let own = [&mut own.left, &mut own.right];
            for ((own, list), is_set) in own.into_iter().zip(lists).zip(has_lists) {
                if !is_set {
                    list.clone_into(own);
                }
            }
        }
        own.check().map_err(|error| format!("bars.{error}"))?;
        Ok(own)
    }

    fn check(&self) -> Result<(), String> {
        if !presets::is_known(&self.preset) {
            return Err(format!("preset: {} is not a preset", self.preset));
        }
        for (name, number, range) in [
            ("height", self.height, BAR_HEIGHTS),
            ("margin", self.margin, MARGINS),
            ("font-size", self.font_size, FONT_SIZES),
            ("text-shadow", self.text_shadow, PERCENTS),
            ("opacity", self.opacity, PERCENTS),
            ("inactive-opacity", self.inactive_opacity, PERCENTS),
            ("shine", self.shine, PERCENTS),
            ("line", self.line, LINES),
            ("button-size", self.button_size, BUTTON_SIZES),
            ("button-space", self.button_space, BUTTON_SPACES),
            ("button-opacity", self.button_opacity, PERCENTS),
            ("picture-edge", self.picture_edge, EDGES),
        ] {
            within(name, number, range)?;
        }
        let mut own = self.clone();
        for (name, text, can_be_empty) in own.colours() {
            if !can_be_empty || !text.is_empty() {
                check(text).map_err(|error| format!("{name}: {error}"))?;
            }
        }
        listed(&self.left).map_err(|error| format!("left: {error}"))?;
        listed(&self.right).map_err(|error| format!("right: {error}"))?;
        Ok(())
    }

    pub(crate) fn colours(&mut self) -> [(&'static str, &mut String, bool); 14] {
        [
            ("text", &mut self.text, false),
            ("inactive-text", &mut self.inactive_text, false),
            ("active", &mut self.active, false),
            ("active-end", &mut self.active_end, false),
            ("inactive", &mut self.inactive, false),
            ("inactive-end", &mut self.inactive_end, false),
            ("line-colour", &mut self.line_colour, false),
            ("button", &mut self.button, false),
            ("inactive-button", &mut self.inactive_button, true),
            ("aside", &mut self.aside, true),
            ("maximise", &mut self.maximise, true),
            ("fullscreen", &mut self.fullscreen, true),
            ("tab", &mut self.tab, true),
            ("close", &mut self.close, true),
        ]
    }

    pub fn dyed(mut self, palette: &Palette) -> Self {
        for (_, text, _) in self.colours() {
            if !text.is_empty() {
                *text = palette.dyed(text);
            }
        }
        self
    }

    pub fn text_of(&self, button: Button) -> &str {
        match button {
            Button::Aside => &self.aside,
            Button::Maximise => &self.maximise,
            Button::Fullscreen => &self.fullscreen,
            Button::Tab => &self.tab,
            Button::Close => &self.close,
            Button::Icon | Button::Space => "",
        }
    }
}

fn folders() -> Vec<PathBuf> {
    std::iter::once(palette::folder())
        .chain(palette::data())
        .map(|folder| folder.join(THEMES))
        .collect()
}

fn is_a_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\0'])
}

fn read(text: &str) -> Result<About, String> {
    toml_edit::de::from_str(text).map_err(|error| error.message().to_owned())
}

fn own_theme(at: usize) -> Result<Found, String> {
    let (name, text) = OWN_THEMES[at];
    Ok(Found {
        name: name.to_owned(),
        about: read(text)?,
        folder: None,
        sheet: None,
    })
}

fn found_in(folder: &Path, name: &str) -> Option<Result<Found, String>> {
    let (own, alone) = (folder.join(name), folder.join(format!("{name}.css")));
    let (file, sheet) = (own.join(FILE), file_beside(&own));
    let text = std::fs::read_to_string(&file);
    let has_sheet = sheet.is_file();
    let found = |about: About, folder: Option<PathBuf>, sheet: Option<PathBuf>| Found {
        name: name.to_owned(),
        about,
        folder,
        sheet,
    };
    if text.is_ok() || has_sheet {
        let about = read(&text.unwrap_or_default());
        let about = about.map_err(|error| format!("{}: {error}", file.display()));
        return Some(about.map(|about| found(about, Some(own), has_sheet.then_some(sheet))));
    }
    let is_there = alone.is_file();
    is_there.then(|| Ok(found(About::default(), None, Some(alone))))
}

fn found(name: &str, folders: &[PathBuf]) -> Result<Found, String> {
    if !is_a_name(name) {
        return Err(format!("{name:?} is not the name of a theme"));
    }
    let mut known = folders.iter().filter_map(|folder| found_in(folder, name));
    let own = || OWN_THEMES.iter().position(|(known, ..)| *known == name);
    match (known.next(), own()) {
        (Some(found), _) => found,
        (None, Some(at)) => own_theme(at),
        (None, None) => Err(format!("the theme {name} is not there")),
    }
}

fn chain(name: &str, folders: &[PathBuf]) -> Result<Vec<Found>, String> {
    let mut all: Vec<Found> = Vec::new();
    let mut names = vec![name.to_owned()];
    while let Some(name) = names.last().cloned() {
        let one = found(&name, folders)?;
        let next = one.about.based_on.clone();
        all.push(one);
        let Some(next) = next else {
            break;
        };
        if names.contains(&next) || names.len() >= DEEPEST {
            return Err(format!("the theme {name} is based on itself"));
        }
        names.push(next);
    }
    all.reverse();
    Ok(all)
}

fn seen_in(paths: &[PathBuf]) -> u64 {
    let when = |path: &Path| path.metadata().ok()?.modified().ok();
    let mut all = DefaultHasher::new();
    for path in paths {
        when(path).hash(&mut all);
        let files = std::fs::read_dir(path).into_iter().flatten().flatten();
        let mut files: Vec<PathBuf> = files.map(|file| file.path()).collect();
        files.sort_unstable();
        for file in files {
            when(&file).hash(&mut all);
            file.hash(&mut all);
        }
    }
    all.finish()
}

fn labelled(name: &str) -> String {
    let words = name.replace(['-', '_'], " ");
    let mut letters = words.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(letters).collect()
}

fn themes_in(folders: &[PathBuf]) -> Vec<Theme> {
    let mut names = BTreeSet::new();
    for folder in folders {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let name = name.strip_suffix(".css").unwrap_or(&name);
            if is_a_name(name) && found_in(folder, name).is_some() {
                names.insert(name.to_owned());
            }
        }
    }
    let own = OWN_THEMES.iter().map(|(name, ..)| (*name).to_owned());
    let own: Vec<String> = own.filter(|name| !names.contains(name)).collect();
    let origin = |name: &str| {
        let mut places = folders.iter().take(1);
        if own.iter().any(|known| known == name) {
            Origin::Zestwm
        } else if places.any(|folder| found_in(folder, name).is_some()) {
            Origin::User
        } else {
            Origin::Installed
        }
    };
    let all = own.iter().chain(&names).map(|name| {
        let about = found(name, folders).map(|found| found.about);
        let (label, about) = match about {
            Ok(about) => (about.name, about.about),
            Err(error) => (None, error),
        };
        Theme {
            label: label.unwrap_or_else(|| labelled(name)),
            name: name.clone(),
            about,
            origin: origin(name),
        }
    });
    all.collect()
}

pub fn themes() -> Vec<Theme> {
    themes_in(&folders())
}

pub fn own_folder() -> PathBuf {
    palette::folder().join(THEMES)
}

#[cfg(test)]
pub fn own_bars() -> Vec<(&'static str, Bars)> {
    let all = OWN_THEMES.iter().map(|(name, ..)| {
        let themes = chain(name, &[]).unwrap();
        let bars = Bars::of(themes.iter().map(|theme| &theme.about.bars));
        (*name, bars.unwrap())
    });
    all.collect()
}

fn ground_of(sheet: &Sheet) -> [f32; 4] {
    let [red, green, blue, _] = sheet.desktop().ground;
    let part = |own: u8| f32::from(own) / 255.0;
    [part(red), part(green), part(blue), 1.0]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Uses {
    pub shadows: bool,
    pub glow: bool,
    pub gradient: bool,
    pub blur_in_windows: bool,
    pub blur_in_panels: bool,
}

impl Uses {
    pub const NAMES: [&str; 5] = [
        "shadow.enabled",
        "glow.enabled",
        "gradient.enabled",
        "blur.windows",
        "blur.panels",
    ];

    pub fn named(self) -> [(&'static str, bool); 5] {
        let [shadows, glow, gradient, windows, panels] = Self::NAMES;
        [
            (shadows, self.shadows),
            (glow, self.glow),
            (gradient, self.gradient),
            (windows, self.blur_in_windows),
            (panels, self.blur_in_panels),
        ]
    }

    pub fn of(self, id: &str) -> Option<bool> {
        let all = self.named();
        all.iter()
            .find(|(name, _)| *name == id)
            .map(|(_, own)| *own)
    }
}

fn texts_of(themes: &[Found], of: fn(&About) -> Option<&Texts>) -> Option<Texts> {
    let all = themes.iter().filter_map(|theme| of(&theme.about));
    all.cloned().reduce(|mut whole, own| {
        whole.extend(own);
        whole
    })
}

fn mistakes(theme: &Found) -> Vec<String> {
    let (name, about) = (&theme.name, &theme.about);
    let tables = [("colours", &about.colours), ("light", &about.light)];
    let colours = tables.iter().flat_map(|(table, all)| {
        let own = all.iter().flatten();
        own.filter_map(move |(own, text)| {
            let is_known = palette::NAMES.iter().any(|(known, _)| known == own);
            let is_right = palette::dye(text).is_some();
            let place = format!("{name}: {table}.{own}");
            if !is_known {
                Some(format!("{place} is not the name of a colour"))
            } else if is_right {
                None
            } else {
                Some(format!("{place}: {text} is not a colour such as #00d9fb"))
            }
        })
    });
    let shell = about.shell.iter().filter_map(|(part, style)| {
        let place = format!("{name}: shell.{part}");
        if !PARTS_OF_THE_SHELL.contains(&part.as_str()) {
            Some(format!("{place} is not known"))
        } else if STYLES_OF_THE_SHELL.contains(&style.as_str()) {
            None
        } else {
            let known = STYLES_OF_THE_SHELL.join(", ");
            Some(format!("{place}: {style} is not one of {known}"))
        }
    });
    colours.chain(shell).collect()
}

impl Colours {
    fn of(themes: &[Found]) -> Self {
        let palette = |texts: Texts| {
            let mut own = Palette::default();
            own.follow(|name| palette::dye(texts.get(name)?));
            own
        };
        Self {
            own: texts_of(themes, |about| about.colours.as_ref()).map(palette),
            light: texts_of(themes, |about| about.light.as_ref()).map(palette),
        }
    }

    fn chosen(&self, config: &Config) -> Palette {
        let of_the_file = Palette::load(palette::file_of(&config.theme.colours).as_deref());
        if config.theme.dynamic {
            return of_the_file;
        }
        let is_light = of_the_file.named("background").is_some_and(is_light);
        let light = self.light.as_ref().filter(|_| is_light);
        light.or(self.own.as_ref()).cloned().unwrap_or_default()
    }

    fn told(&self, name: &str, config: &Config, themes: &[Found]) -> Value {
        let written = |own: &Option<Palette>| own.as_ref().map(Palette::told);
        let shell = texts_of(themes, |about| Some(&about.shell)).unwrap_or_default();
        let style = |part: &str| {
            let own = shell.get(part);
            own.filter(|own| STYLES_OF_THE_SHELL.contains(&own.as_str()))
        };
        let shell = PARTS_OF_THE_SHELL.map(|part| (part.to_owned(), json!(style(part))));
        json!({
            "name": name,
            "dynamic": config.theme.dynamic,
            "colours": written(&self.own),
            "light": written(&self.light),
            "shell": Map::from_iter(shell),
        })
    }
}

impl Shapes {
    fn check(&self) -> Result<(), String> {
        for (name, number, range) in [
            ("windows.border", self.border, BORDERS),
            ("windows.rounding", self.rounding, ROUNDINGS),
        ] {
            number.map_or(Ok(()), |number| within(name, number, range))?;
        }
        let mut colours = [&self.active, &self.inactive].into_iter().flatten();
        colours.try_for_each(|colour| check(colour))
    }

    fn shape(&self, own: &mut Windows, is_set: impl Fn(&str) -> bool) {
        fn take<T: Clone>(own: &mut T, wanted: &Option<T>, is_set: bool) {
            if let Some(wanted) = wanted.as_ref().filter(|_| !is_set) {
                own.clone_from(wanted);
            }
        }
        take(&mut own.border, &self.border, is_set("windows.border"));
        take(
            &mut own.rounding,
            &self.rounding,
            is_set("windows.rounding"),
        );
        take(&mut own.active, &self.active, is_set("windows.active"));
        take(
            &mut own.inactive,
            &self.inactive,
            is_set("windows.inactive"),
        );
    }
}

fn shaped<'a>(config: &'a Config, themes: &[Found]) -> Cow<'a, Config> {
    let mut own = Cow::Borrowed(config);
    for theme in themes {
        let windows = &mut own.to_mut().windows;
        let shapes = &theme.about.windows;
        shapes.shape(windows, |id| config.set.contains(id));
    }
    own
}

pub fn windows_of(config: &Config) -> [Windows; 2] {
    let themes = chain(&config.theme.name, &folders()).unwrap_or_default();
    let plain = Config {
        windows: Windows::default(),
        set: BTreeSet::new(),
        ..config.clone()
    };
    [config, &plain].map(|config| shaped(config, &themes).windows.clone())
}

impl Look {
    fn with(config: &Config, themes: &[Found]) -> Result<(Self, Option<String>), String> {
        let config = &*shaped(config, themes);
        for theme in themes {
            theme.about.windows.check()?;
        }
        let of_themes = themes
            .iter()
            .flat_map(|theme| presets::layers(&theme.about.bars));
        let of_themes: Vec<Sketch> = of_themes.collect();
        let own = presets::layers(&config.bars);
        let base = Bars::of(&of_themes)?;
        let settings = Bars::of(of_themes.iter().chain(&own))?;
        let colours = Colours::of(themes);
        let palette = colours.chosen(config);
        let folders = themes.iter().filter_map(|theme| theme.folder.as_deref());
        let pictures: Pictures = folders.flat_map(pictures_in).collect();
        let style = palette::file_of(&config.theme.style);
        let sheets = themes.iter().filter_map(|theme| theme.sheet.clone());
        let sheets: Vec<PathBuf> = sheets
            .chain(style.iter().filter(|file| file.is_file()).cloned())
            .collect();
        let ground = is_light(palette.named("background").unwrap_or_default());
        let is_styled = !sheets.is_empty() || !pictures.is_empty();
        let bars = if is_styled {
            let seen = |pictures: &Pictures, sheets: &[PathBuf]| {
                let text = usual(config, &base, &palette, pictures);
                Sheet::layered(&text, sheets, &[], ground, config.off)
            };
            let of_the_sheets = measured(&seen(&Pictures::new(), &[]), &seen(&pictures, &sheets));
            Bars::of(of_themes.iter().chain([&of_the_sheets]).chain(&own))?
        } else {
            settings.clone()
        };
        let of_the_theme = themes
            .iter()
            .rev()
            .map(|theme| presets::sheet_of(&theme.about.bars));
        let of_the_theme = of_the_theme.into_iter().find(|text| !text.is_empty());
        let mut text = usual(config, &settings, &palette, &pictures);
        text.extend(of_the_theme);
        let keys = |own: &Sketch| own.keys().cloned().collect::<BTreeSet<String>>();
        let [preset, explicit] = &own;
        let of_the_preset = presets::sheet_of(&config.bars);
        let mut sections = Vec::new();
        if !of_the_preset.is_empty() {
            let mut own = String::new();
            if is_styled {
                own = section(config, &bars, &keys(preset));
            }
            sections.push(own + &of_the_preset);
        }
        if is_styled || !sections.is_empty() {
            let own = section(config, &bars, &keys(explicit));
            sections.extend(Some(own).filter(|own| !own.is_empty()));
        }
        let sheet = Sheet::layered(&text, &sheets, &sections, ground, config.off);
        text.extend(sections);
        let palette = sheet.palette(&palette);
        let problems = themes.iter().flat_map(mistakes).chain(sheet.problem());
        let problem = problems.collect::<Vec<_>>().join("\n");
        let look = Self {
            bars: bars.dyed(&palette),
            palette: Arc::new(palette),
            watched: sheet.files().iter().cloned().chain(style).collect(),
            ground: ground_of(&sheet),
            sheet: Rc::new(sheet),
            text: text.into(),
            theme: Arc::new(colours.told(&config.theme.name, config, themes)),
            seen: 0,
            mark: 0,
        };
        Ok((look, Some(problem).filter(|problem| !problem.is_empty())))
    }

    pub fn of(config: &Config) -> (Self, Option<String>) {
        let name = &config.theme.name;
        let folders = folders();
        let wanted = chain(name, &folders).and_then(|themes| {
            let look = Self::with(config, &themes)?;
            Ok((look, themes))
        });
        let ((mut look, problem), themes) = match wanted {
            Ok(known) => known,
            Err(error) => {
                let plain =
                    Self::with(config, &[]).or_else(|_| Self::with(&Config::default(), &[]));
                let (look, _) = plain.unwrap_or_default();
                ((look, Some(format!("theme.name: {error}"))), Vec::new())
            }
        };
        let names = themes.iter().map(|theme| theme.name.as_str());
        let files = names.chain([&**name]).filter(|name| is_a_name(name));
        let files = files.flat_map(|name| {
            let own =
                move |folder: &PathBuf| [folder.join(name), folder.join(format!("{name}.css"))];
            folders.iter().flat_map(own)
        });
        let palette = palette::file_of(&config.theme.colours);
        look.watched.extend(palette.into_iter().chain(files));
        look.watched.extend(folders.iter().cloned());
        look.watched.sort_unstable();
        look.watched.dedup();
        look.seen = seen_in(&look.watched);
        let mut mark = DefaultHasher::new();
        (&look.text, look.seen, name, config.off).hash(&mut mark);
        look.palette.hash(&mut mark);
        look.theme.to_string().hash(&mut mark);
        look.mark = mark.finish();
        (look, problem)
    }

    pub fn uses(&self) -> Uses {
        let window = |is_focused: bool| {
            let mut own = Facts {
                app: SAMPLE.into(),
                ways: vec![Mood::Stacked],
                moods: vec![Mood::Stacked],
                ..Facts::default()
            };
            own.moods.extend(is_focused.then_some(Mood::Focus));
            own.window_style(&self.sheet)
        };
        let (focused, other) = (window(true), window(false));
        let mut tree = Tree::default();
        let panel = panel_in(&mut tree, "", SAMPLE, None);
        let has = |fits: fn(&Style) -> bool| fits(&focused) || fits(&other);
        Uses {
            shadows: has(|style| !style.shadows.is_empty()),
            glow: has(|style| !style.glow.is_empty()),
            gradient: has(|style| style.ring.is_some()),
            blur_in_windows: has(|style| style.blur.is_some()),
            blur_in_panels: self.sheet.styles(&tree, panel).blur.is_some(),
        }
    }

    pub fn mark(&self) -> u64 {
        self.mark
    }

    pub fn seen(&self) -> u64 {
        self.seen
    }

    pub fn is_same(&self, other: &Self) -> bool {
        self.mark == other.mark && self.bars == other.bars
    }

    pub fn has_changed(&self) -> bool {
        self.seen != seen_in(&self.watched)
    }
}

impl Default for Look {
    fn default() -> Self {
        let config = Config::default();
        let (bars, palette) = (Bars::default(), Palette::default());
        let text = usual(&config, &bars, &palette, &Pictures::new());
        let sheet = Sheet::layered(&text, &[], &[], false, Off::default());
        Self {
            ground: ground_of(&sheet),
            sheet: Rc::new(sheet),
            bars: bars.dyed(&palette),
            palette: Arc::new(palette),
            text: text.into(),
            theme: Arc::new(Colours::default().told(&config.theme.name, &config, &[])),
            watched: Vec::new(),
            seen: seen_in(&[]),
            mark: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dress::{Row, What};

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str, files: &[(&str, &str)]) -> Self {
            let folder = format!("zestwm-style-{name}-{}", std::process::id());
            let own = Self(std::env::temp_dir().join(folder));
            for (name, text) in files {
                let file = own.0.join(name);
                std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                std::fs::write(file, text).unwrap();
            }
            own
        }

        fn bars(&self, name: &str) -> Result<Bars, String> {
            let themes = chain(name, std::slice::from_ref(&self.0))?;
            Bars::of(themes.iter().map(|theme| &theme.about.bars))
        }

        fn look(&self, name: &str, config: &str) -> (Look, Option<String>) {
            let config = Config::read(config).unwrap();
            let themes = chain(name, std::slice::from_ref(&self.0)).unwrap();
            Look::with(&config, &themes).unwrap()
        }
    }

    const OCEAN: &str = "
window { border: 5px solid #112233; }
titlebar { height: 41px; background: #102030; buttons: close / icon; }
window:focus titlebar { background: linear-gradient(90deg, #203040, #304050); }
titlebar title { color: #aabbcc; }
window:focus title { color: #ddeeff; }
button { width: 17px; height: 17px; border-radius: 0; }
button.close { background: #cc0000; }
button.close:hover { background: #ee0000; }
";

    fn part(look: &Look, has_focus: bool, wanted: What) -> Arc<Style> {
        let row = Row {
            id: 1,
            title: SAMPLE.into(),
            app: SAMPLE.into(),
            icon: String::new(),
            is_shown: true,
        };
        let mut facts = Facts {
            moods: vec![Mood::Stacked],
            rows: vec![row],
            has_bar: true,
            has_buttons: true,
            ..Facts::default()
        };
        facts.moods.extend(has_focus.then_some(Mood::Focus));
        let plan = facts.plan(&look.sheet);
        let fits = |what: What| match (what, wanted) {
            (What::Button(one, _), What::Button(other, _)) => one == other,
            _ => what == wanted,
        };
        plan.style_of(fits).unwrap().clone()
    }

    #[test]
    fn a_stylesheet_is_read_back_into_the_settings() {
        let folder = Folder::new("read", &[("ocean.css", OCEAN)]);
        let (look, problem) = folder.look("ocean", "");
        assert_eq!(problem, None);
        let own = &look.bars;
        assert_eq!((own.height, own.button_size), (41, 17));
        assert_eq!((&*own.left, &*own.right), ("close", "icon"));
        assert_eq!((&*own.active, &*own.active_end), ("#203040", "#304050"));
        assert_eq!((&*own.inactive, own.opacity), ("#102030", 100));
        assert_eq!((&*own.text, &*own.inactive_text), ("#ddeeff", "#aabbcc"));
        assert_eq!(
            (own.button_shape, own.button_plate),
            (Shape::Square, When::Always)
        );
        assert_eq!((&*own.close, own.shine), ("#cc0000", 0));
    }

    #[test]
    fn what_is_set_wins_over_the_stylesheet_of_the_theme() {
        let folder = Folder::new("wins", &[("ocean.css", OCEAN)]);
        let bar = |look: &Look, has_focus| part(look, has_focus, What::Bar);
        let (plain, _) = folder.look("ocean", "");
        let (look, problem) = folder.look(
            "ocean",
            "[bars]\nright = \"maximise, close\"\nbutton-size = 30\nbutton-shape = \"round\"\nclose = \"#00aa00\"\n",
        );
        assert_eq!(problem, None);
        let (before, after) = (bar(&plain, true), bar(&look, true));
        assert_eq!((after.left.len(), after.right.len()), (1, 2));
        assert_eq!(after.height, before.height);
        assert_eq!(after.layers, before.layers);
        assert_eq!(bar(&look, false).ground, [0x10, 0x20, 0x30, 255]);
        let close = part(&look, true, What::Button(Button::Close, 0));
        assert_eq!(close.ground, [0, 0xaa, 0, 255]);
        assert_eq!(close.width, Some(crate::css::Size::Px(30.0)));
        assert_eq!(close.corners[0], crate::css::Size::Part(0.5));
        let title = part(&look, true, What::Title(1));
        assert_eq!(title.colour, [0xdd, 0xee, 0xff, 255]);
        let window = |look: &Look| {
            let facts = Facts::default();
            facts.window_style(&look.sheet).border
        };
        assert_eq!(window(&look), window(&plain));
    }

    #[test]
    fn a_preset_is_between_the_theme_and_the_settings() {
        let folder = Folder::new("preset", &[("ocean.css", OCEAN)]);
        let (neon, problem) = folder.look("ocean", "[bars]\npreset = \"neon\"\n");
        assert_eq!(problem, None);
        assert_eq!((neon.bars.line, neon.bars.height), (2, 41));
        assert_eq!(neon.bars.left, "close");
        let bar = part(&neon, true, What::Bar);
        assert_eq!((bar.border[2].width, bar.glow.len()), (2.0, 1));
        assert!(part(&neon, false, What::Bar).glow.is_empty());
        let title = |look: &Look| part(look, true, What::Title(1)).text_shadow;
        assert_eq!(title(&neon).unwrap().range, 10.0);
        let (own, _) = folder.look(
            "ocean",
            "[bars]\npreset = \"neon\"\nline = 0\ntext-shadow = 50\n",
        );
        assert_eq!(part(&own, true, What::Bar).border[2].width, 0.0);
        assert_ne!(title(&own).unwrap().range, 10.0);
        let (plain, _) = folder.look("glass", "[bars]\npreset = \"neon\"\nline = 5\n");
        let bar = part(&plain, true, What::Bar);
        assert_eq!((bar.border[2].width, bar.glow.len()), (5.0, 1));
        let error = Config::read("[bars]\npreset = \"pink\"\n").unwrap_err();
        assert!(error.contains("pink is not a preset"), "{error}");
    }

    #[test]
    fn an_own_theme_can_use_a_preset() {
        let text = "[bars]\npreset = \"neon\"\nheight = 40\n";
        let folder = Folder::new("theme-preset", &[("mine/theme.toml", text)]);
        let (look, _) = folder.look("mine", "");
        assert_eq!((look.bars.line, look.bars.height), (2, 40));
        assert_eq!(part(&look, true, What::Bar).glow.len(), 1);
        let (flat, _) = folder.look("mine", "[bars]\npreset = \"flat\"\n");
        assert_eq!(flat.bars.line, 0);
        assert!(part(&flat, true, What::Bar).glow.is_empty());
    }

    #[test]
    fn a_theme_has_colours_of_its_own() {
        let files = [
            (
                "mine/theme.toml",
                "[colours]\naccent = \"#010203\"\ntext = \"#ffffff\"\n[light]\naccent = \"#040506\"\n[shell]\nbar = \"neon\"\n",
            ),
            (
                "child/theme.toml",
                "based-on = \"mine\"\n[colours]\ntext = \"#eeeeee\"\n[shell]\nnotifications = \"flat\"\n",
            ),
            (
                "wrong/theme.toml",
                "[colours]\naccent = \"pink\"\npink = \"#ff00ff\"\n[shell]\nbar = \"wood\"\ndock = \"flat\"\n",
            ),
            ("plain/theme.toml", ""),
            (
                "dark.toml",
                "background = \"#000000\"\naccent = \"#0a0b0c\"\n",
            ),
            ("light.toml", "background = \"#ffffff\"\n"),
        ];
        let folder = Folder::new("colours", &files);
        let look = |name: &str, dynamic: bool, wallpaper: &str| {
            let file = folder.0.join(wallpaper);
            let text = format!("[theme]\ndynamic = {dynamic}\ncolours = {file:?}\n");
            folder.look(name, &text)
        };
        let accent = |look: &Look| look.palette.named("accent").unwrap();
        assert_eq!(accent(&look("mine", true, "dark.toml").0), [10, 11, 12]);
        assert_eq!(accent(&look("mine", false, "dark.toml").0), [1, 2, 3]);
        assert_eq!(accent(&look("mine", false, "light.toml").0), [4, 5, 6]);
        let usual = Palette::default();
        assert_eq!(*look("plain", false, "dark.toml").0.palette, usual);
        let (child, problem) = look("child", false, "dark.toml");
        assert_eq!((accent(&child), problem), ([1, 2, 3], None));
        assert_eq!(child.palette.named("text"), Some([238, 238, 238]));
        assert_eq!(
            child.palette.named("danger"),
            usual.named("danger"),
            "missing names have the fixed colours"
        );
        let told = &child.theme;
        assert_eq!(
            (&told["name"], &told["dynamic"]),
            (&json!("glass"), &json!(false))
        );
        assert_eq!(
            told["shell"],
            json!({"bar": "neon", "notifications": "flat"})
        );
        assert_eq!(told["colours"].as_object().unwrap().len(), 12);
        assert_eq!(told["light"]["accent"], "#040506");
        let plain = look("plain", true, "dark.toml").0.theme;
        assert_eq!(
            (&plain["colours"], &plain["light"]),
            (&Value::Null, &Value::Null)
        );
        assert_eq!(plain["shell"], json!({"bar": null, "notifications": null}));
        let (wrong, problem) = look("wrong", false, "dark.toml");
        let problem = problem.unwrap();
        for word in [
            "colours.accent: pink",
            "colours.pink",
            "shell.bar: wood",
            "shell.dock",
        ] {
            assert!(problem.contains(word), "{word}: {problem}");
        }
        assert_eq!(wrong.theme["shell"]["bar"], Value::Null);
        assert_eq!(accent(&wrong), usual.named("accent").unwrap());
    }

    #[test]
    fn a_theme_shapes_windows_until_the_settings_do() {
        let text = "[windows]\nborder = 4\nrounding = 0\nactive = \"danger\"\n";
        let folder = Folder::new("shapes", &[("mine/theme.toml", text)]);
        let window = |config: &str| {
            let (look, problem) = folder.look("mine", config);
            assert_eq!(problem, None);
            let facts = Facts {
                moods: vec![Mood::Focus],
                ..Facts::default()
            };
            let own = facts.window_style(&look.sheet);
            (own.border[0].width, own.corners[0])
        };
        let px = crate::css::Size::Px;
        assert_eq!(window(""), (4.0, px(0.0)));
        assert_eq!(window("[windows]\nrounding = 8\n"), (4.0, px(12.0)));
        let wrong = "[windows]\nborder = 900\n";
        let folder = Folder::new("shapes-wrong", &[("mine/theme.toml", wrong)]);
        let themes = chain("mine", std::slice::from_ref(&folder.0)).unwrap();
        let error = Look::with(&Config::default(), &themes).err().unwrap();
        assert!(error.contains("windows.border"), "{error}");
    }

    fn light_of([red, green, blue]: palette::Dye) -> f64 {
        let part = |own: u8| {
            let own = f64::from(own) / 255.0;
            if own <= 0.03928 {
                own / 12.92
            } else {
                ((own + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * part(red) + 0.7152 * part(green) + 0.0722 * part(blue)
    }

    #[test]
    fn the_colours_of_the_own_themes_can_be_read() {
        for (name, _) in OWN_THEMES {
            let themes = chain(name, &[]).unwrap();
            assert_eq!(mistakes(&themes[0]), Vec::<String>::new());
            let about = &themes[0].about;
            assert!(about.name.is_some() && !about.about.is_empty(), "{name}");
            assert_eq!(about.shell.len(), 2, "{name}");
            assert_eq!(about.colours.as_ref().unwrap().len(), 12, "{name}");
            let all = Colours::of(&themes);
            for palette in [all.own, all.light].into_iter().flatten() {
                let of = |name: &str| light_of(palette.named(name).unwrap());
                let contrast = |one: &str, other: &str| {
                    let (one, other) = (of(one), of(other));
                    (one.max(other) + 0.05) / (one.min(other) + 0.05)
                };
                for ground in ["background", "surface", "surface-raised"] {
                    for (text, least) in [
                        ("text", 4.5),
                        ("text-muted", 4.5),
                        ("accent", 3.0),
                        ("accent-second", 3.0),
                        ("success", 3.0),
                        ("warning", 3.0),
                        ("danger", 3.0),
                    ] {
                        let own = contrast(text, ground);
                        assert!(own >= least, "{name}: {text} on {ground} has {own:.2}");
                    }
                }
                assert!(contrast("accent-text", "accent") >= 4.5, "{name}");
            }
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_own_themes_are_whole() {
        for (name, _) in OWN_THEMES {
            let themes = chain(name, &[]).unwrap();
            let bars = Bars::of(themes.iter().map(|theme| &theme.about.bars)).unwrap();
            assert_eq!(bars == Bars::default(), name == "glass", "{name}");
            let mut dyed = bars.dyed(&Palette::default());
            for (own, text, _) in dyed.colours() {
                assert!(
                    text.is_empty() || palette::dye(text).is_some(),
                    "{name}: {own}"
                );
            }
        }
        assert!(Bars::of([]).unwrap() == Bars::default());
    }

    #[test]
    fn the_readme_has_the_usual_values() {
        let text = include_str!("../README.md");
        let (_, own) = text.split_once("### Title bars").unwrap();
        let (_, own) = own.split_once("```toml\n[bars]\n").unwrap();
        let own = own.split_once("```").unwrap().0;
        let sketch = read(&format!("[bars]\n{own}")).unwrap().bars;
        assert_eq!(sketch.len(), 42);
        assert!(Bars::of([&sketch]).unwrap() == Bars::default());
    }

    #[test]
    fn themes_are_based_on_others() {
        let files = [
            (
                "mine/theme.toml",
                "based-on = \"dots\"\n[bars]\nheight = 40\n",
            ),
            (
                "small/theme.toml",
                "name = \"Very small\"\nabout = \"Text.\"\nbased-on = \"mine\"\n[bars]\nbutton-size = 10\n",
            ),
            ("ring/theme.toml", "based-on = \"ring\"\n"),
            ("broken/theme.toml", "[bars]\nheight = \"high\"\n"),
            ("wrong/theme.toml", "height = \n"),
            ("odd/theme.toml", "height = 5\n"),
            ("tokyo-night.css", "window { opacity: 1 }\n"),
            ("both/style.css", ""),
            ("notes.txt", ""),
            ("empty/notes.txt", ""),
        ];
        let folder = Folder::new("based", &files);
        let bars = folder.bars("small").unwrap();
        assert_eq!((bars.height, bars.button_size), (40, 10));
        assert_eq!(bars.left, "close, aside, maximise");
        assert_eq!(bars.opacity, Bars::default().opacity);
        for (name, word) in [
            ("ring", "based on itself"),
            ("broken", "bars.height"),
            ("wrong", "wrong/theme.toml"),
            ("odd", "height"),
            ("other", "not there"),
            ("../mine", "not the name"),
        ] {
            let error = folder.bars(name).unwrap_err();
            assert!(error.contains(word), "{name}: {error}");
        }
        let all = themes_in(std::slice::from_ref(&folder.0));
        let told = |name: &str| {
            let own = all.iter().find(|theme| theme.name == name)?;
            Some((own.label.as_str(), own.about.as_str(), own.origin))
        };
        assert_eq!(told("small"), Some(("Very small", "Text.", Origin::User)));
        assert_eq!(told("tokyo-night"), Some(("Tokyo night", "", Origin::User)));
        assert_eq!(told("both"), Some(("Both", "", Origin::User)));
        assert_eq!(told("glass").unwrap().2, Origin::Zestwm);
        assert_eq!(all[0].name, "glass");
        let system = [PathBuf::from("/no-such"), folder.0.clone()];
        let all = themes_in(&system);
        let small = all.iter().find(|theme| theme.name == "small").unwrap();
        assert_eq!(small.origin, Origin::Installed);
        assert_eq!([told("notes"), told("empty")], [None, None]);
        let sheets = chain("tokyo-night", std::slice::from_ref(&folder.0)).unwrap();
        assert!(
            sheets[0]
                .sheet
                .as_ref()
                .unwrap()
                .ends_with("tokyo-night.css")
        );
    }

    #[test]
    fn all_buttons_are_moved_to_one_side() {
        let bars = |text: &str| Bars::of([&toml_edit::de::from_str(text).unwrap()]).unwrap();
        let left = bars("buttons = \"left\"");
        assert_eq!((&*left.left, &*left.right), ("close, maximise, aside", ""));
        let right = bars("buttons = \"right\"");
        assert_eq!(
            (&*right.left, &*right.right),
            ("icon", "aside, maximise, close")
        );
        let own = bars("buttons = \"left\"\nright = \"tab\"");
        assert_eq!((&*own.left, &*own.right), ("close, maximise, aside", "tab"));
    }

    #[test]
    fn wrong_settings_are_told() {
        for (text, word) in [
            ("height = 5", "bars.height"),
            ("active = \"pink\"", "bars.active: pink"),
            ("active = \"\"", "bars.active"),
            ("left = \"close, print\"", "bars.left: print"),
            ("title = \"middle\"", "bars.title"),
            ("double-click = 5", "bars.double-click"),
        ] {
            let error = Config::read(&format!("[bars]\n{text}\n")).unwrap_err();
            assert!(error.contains(word), "{text}: {error}");
        }
        assert!(Config::read("[bars]\nclose = \"\"\nright = \"\"\n").is_ok());
    }

    #[test]
    fn changed_files_are_seen() {
        assert!(!Look::default().has_changed());
        assert!(!Look::of(&Config::default()).0.has_changed());
        let folder = Folder::new("seen", &[("mine/theme.toml", ""), ("mine/bar.svg", "")]);
        let paths = [folder.0.join("mine"), folder.0.join("mine.toml")];
        let before = seen_in(&paths);
        assert_eq!(seen_in(&paths), before);
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        let file = std::fs::File::options()
            .append(true)
            .open(folder.0.join("mine/bar.svg"));
        file.unwrap().set_modified(later).unwrap();
        assert_ne!(seen_in(&paths), before);
    }
}
