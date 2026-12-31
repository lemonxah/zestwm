use crate::config::colour;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use toml_edit::DocumentMut;

const DATA: &str = "/usr/local/share:/usr/share";
pub const USUAL_FILE: &str = "zestshell/theme.toml";
pub const NAMES: [(&str, &str); 12] = [
    ("background", "#051013"),
    ("surface", "#162125"),
    ("surface-raised", "#202c2f"),
    ("text", "#e6f1f3"),
    ("text-muted", "#b9c9cf"),
    ("accent", "#00d9fb"),
    ("accent-second", "#a4caf5"),
    ("accent-text", "#003640"),
    ("border", "#3d494c"),
    ("success", "#00dfc7"),
    ("warning", "#e3c600"),
    ("danger", "#ffafd2"),
];

pub type Dye = [u8; 3];

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Palette([Dye; NAMES.len()]);

pub fn dye(text: &str) -> Option<Dye> {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let part = |part: f32| (part * 255.0).round() as u8;
    let [red, green, blue, _] = colour(text)?;
    Some([part(red), part(green), part(blue)])
}

pub fn written(dye: Dye) -> String {
    let [red, green, blue] = dye;
    format!("#{red:02x}{green:02x}{blue:02x}")
}

pub fn mixed(one: Dye, other: Dye, percent: i32) -> Dye {
    let part = |at: usize| {
        let whole = i32::from(one[at]) * percent + i32::from(other[at]) * (100 - percent);
        u8::try_from((whole + 50) / 100).unwrap_or(u8::MAX)
    };
    [part(0), part(1), part(2)]
}

pub fn is_light([red, green, blue]: Dye) -> bool {
    2126 * u32::from(red) + 7152 * u32::from(green) + 722 * u32::from(blue) > 1_275_000
}

pub fn folder() -> PathBuf {
    let set = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    set("XDG_CONFIG_HOME")
        .or_else(|| set("HOME").map(|home| home.join(".config")))
        .unwrap_or_default()
}

pub fn data() -> impl Iterator<Item = PathBuf> {
    let set = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    let own = set("XDG_DATA_HOME").map(PathBuf::from).or_else(|| {
        let home = set("HOME")?;
        Some(Path::new(&home).join(".local/share"))
    });
    let shared = set("XDG_DATA_DIRS").unwrap_or_else(|| DATA.into());
    let shared: Vec<PathBuf> = std::env::split_paths(&shared).collect();
    own.into_iter().chain(shared)
}

pub fn file_of(text: &str) -> Option<PathBuf> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    if let Some(rest) = text.strip_prefix("~/") {
        return std::env::var_os("HOME").map(|home| Path::new(&home).join(rest));
    }
    Some(folder().join(text))
}

impl Default for Palette {
    fn default() -> Self {
        Self(NAMES.map(|(_, usual)| dye(usual).unwrap_or_default()))
    }
}

impl Palette {
    pub fn read(text: &str) -> Self {
        let mut own = Self::default();
        let Ok(document) = text.parse::<DocumentMut>() else {
            return own;
        };
        for ((name, _), known) in NAMES.iter().zip(&mut own.0) {
            let wanted = document.get(name).and_then(|item| item.as_str());
            if let Some(wanted) = wanted.and_then(dye) {
                *known = wanted;
            }
        }
        own
    }

    pub fn load(file: Option<&Path>) -> Self {
        file.and_then(|file| std::fs::read_to_string(file).ok())
            .map_or_else(Self::default, |text| Self::read(&text))
    }

    pub fn named(&self, text: &str) -> Option<Dye> {
        let at = NAMES.iter().position(|(name, _)| *name == text);
        at.map(|at| self.0[at]).or_else(|| dye(text))
    }

    pub fn dye(&self, text: &str) -> Option<Dye> {
        let words: Vec<&str> = text.split_whitespace().collect();
        match *words {
            [one] => self.named(one),
            [one, part, other] => {
                let percent = part.strip_suffix('%')?.parse().ok()?;
                (0..=100)
                    .contains(&percent)
                    .then_some(())
                    .and_then(|()| Some(mixed(self.named(one)?, self.named(other)?, percent)))
            }
            _ => None,
        }
    }

    pub fn dyed(&self, text: &str) -> String {
        self.dye(text).map_or_else(|| text.to_owned(), written)
    }

    pub fn told(&self) -> Map<String, Value> {
        let own = NAMES.iter().zip(self.0);
        own.map(|((name, _), dye)| ((*name).to_owned(), written(dye).into()))
            .collect()
    }

    pub fn follow(&mut self, wanted: impl Fn(&str) -> Option<Dye>) {
        for ((name, _), known) in NAMES.iter().zip(&mut self.0) {
            if let Some(wanted) = wanted(name) {
                *known = wanted;
            }
        }
    }

    pub fn style_sheet(&self) -> String {
        let rules = NAMES.iter().zip(self.0);
        rules
            .map(|((name, _), dye)| format!(".{name}{{color:{}}}", written(dye)))
            .collect()
    }
}

pub fn check(text: &str) -> Result<(), String> {
    Palette::default().dye(text).map(drop).ok_or_else(|| {
        format!("{text} is not a colour such as #00d9fb, accent or \"accent 40% surface\"")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_have_names_and_can_be_mixed() {
        let own = Palette::read("accent = \"#ff0000\"\nsurface = \"#000040\"\ntext = 5\n");
        assert_eq!(own.dyed("accent"), "#ff0000");
        assert_eq!(own.dyed("accent 25% surface"), "#400030");
        assert_eq!(own.dyed("#ffffff 50% #000000"), "#808080");
        assert_eq!(own.dyed("text"), "#e6f1f3");
        assert_eq!(own.dyed("#123456"), "#123456");
        for wrong in ["", "pink", "accent 40 surface", "accent 101% text", "a b"] {
            assert!(check(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_broken_file_gives_the_usual_colours() {
        assert_eq!(Palette::read("accent = "), Palette::default());
        assert_eq!(Palette::load(None), Palette::default());
        assert_eq!(
            Palette::load(Some(Path::new("/nowhere"))),
            Palette::default()
        );
        assert!(
            Palette::default()
                .style_sheet()
                .contains(".accent{color:#00d9fb}")
        );
    }

    #[test]
    fn light_colours_are_told_from_dark_ones() {
        assert!(is_light([255, 175, 210]) && is_light([0, 217, 251]));
        assert!(!is_light([196, 43, 28]) && !is_light([22, 33, 37]));
    }
}
