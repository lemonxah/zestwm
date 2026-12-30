use crate::config::{Config, within};
use crate::css::{Mood, Off, Sheet, Style, Tree, file_beside, usual};
use crate::dress::{Facts, panel_in};
use crate::palette::{self, Palette, check, is_light};
use crate::pictures::{Pictures, pictures_in};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::collections::BTreeSet;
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

const OWN_THEMES: [(&str, &str, &str, &str); 4] = [
    (
        "glass",
        "Dynamic",
        "Glass in the colours of the wallpaper.",
        "",
    ),
    (
        "flat",
        "Flat",
        "Opaque title bars in the colours of the wallpaper.",
        r##"
height = 28
active = "accent 25% surface"
inactive = "background"
gradient = "none"
opacity = 100
inactive-opacity = 100
blur = false
shine = 0
line = 0
text-shadow = 0
left = ""
"##,
    ),
    (
        "dots",
        "Coloured dots",
        "Glass with round, coloured buttons on the left.",
        r##"
left = "close, aside, maximise"
right = ""
button-size = 14
button-space = 8
margin = 8
button-plate = "always"
button-sign = "hover"
close = "#ff5f57"
aside = "#febc2e"
maximise = "#28c840"
fullscreen = "#0a84ff"
tab = "#bf5af2"
inactive-button = "text-muted 35% surface"
"##,
    ),
    (
        "wide",
        "Wide buttons",
        "Glass with buttons as high as the bar.",
        r##"
height = 32
title = "left"
button-shape = "full"
button-size = 46
button-space = 0
margin = 0
close = "#c42b1c"
"##,
    ),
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

    fn colours(&mut self) -> [(&'static str, &mut String, bool); 14] {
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
    let (name, label, about, bars) = OWN_THEMES[at];
    Ok(Found {
        name: name.to_owned(),
        about: About {
            name: Some(label.to_owned()),
            about: about.to_owned(),
            ..read(&format!("[bars]\n{bars}"))?
        },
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

impl Look {
    fn with(config: &Config, themes: &[Found]) -> Result<(Self, Option<String>), String> {
        let layers = themes.iter().map(|theme| &theme.about.bars);
        let bars = Bars::of(layers.chain([&config.bars]))?;
        let palette = Palette::load(palette::file_of(&config.theme.colours).as_deref());
        let folders = themes.iter().filter_map(|theme| theme.folder.as_deref());
        let pictures: Pictures = folders.flat_map(pictures_in).collect();
        let text = usual(config, &bars, &palette, &pictures);
        let own = palette::file_of(&config.theme.style);
        let sheets = themes.iter().filter_map(|theme| theme.sheet.clone());
        let sheets: Vec<PathBuf> = sheets
            .chain(own.iter().filter(|file| file.is_file()).cloned())
            .collect();
        let ground = palette.named("background").unwrap_or_default();
        let sheet = Sheet::new(&text, &sheets, is_light(ground), config.off);
        let palette = sheet.palette(&palette);
        let problem = sheet.problem();
        let look = Self {
            bars: bars.dyed(&palette),
            palette: Arc::new(palette),
            watched: sheet.files().iter().cloned().chain(own).collect(),
            ground: ground_of(&sheet),
            sheet: Rc::new(sheet),
            text: text.into(),
            seen: 0,
            mark: 0,
        };
        Ok((look, problem))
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
        let sheet = Sheet::new(&text, &[], false, Off::default());
        Self {
            ground: ground_of(&sheet),
            sheet: Rc::new(sheet),
            bars: bars.dyed(&palette),
            palette: Arc::new(palette),
            text: text.into(),
            watched: Vec::new(),
            seen: seen_in(&[]),
            mark: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_own_themes_are_whole() {
        for (name, ..) in OWN_THEMES {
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
        assert_eq!(sketch.len(), 41);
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
