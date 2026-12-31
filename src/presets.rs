use crate::style::Sketch;
use std::collections::BTreeSet;

pub(crate) const KEY: &str = "preset";
pub(crate) const OF_THE_THEME: &str = "theme";

const OF_THE_BAR: &str = r#"
text = "text"
inactive-text = "text-muted"
text-shadow = 0
active = "surface"
active-end = "surface"
inactive = "surface"
inactive-end = "surface"
gradient = "none"
opacity = 100
inactive-opacity = 100
blur = false
shine = 0
line = 0
line-colour = "accent"
"#;

const OF_THE_BUTTONS: &str = r#"
button-shape = "round"
button-size = 22
button-space = 6
button-plate = "hover"
button-sign = "always"
button = "text"
button-opacity = 20
inactive-button = ""
aside = ""
maximise = ""
fullscreen = ""
tab = ""
close = "danger"
"#;

const PLAIN_BAR: &str = "
titlebar, buttons, button, tab, title {
  box-shadow: none;
  glow: none;
}

buttons, button, title {
  border: none;
}

button {
  opacity: 1;
}
";

const PLAIN_BUTTONS: &str = "
button {
  border: none;
  box-shadow: none;
  glow: none;
  opacity: 1;
}
";

pub(crate) struct Preset {
    pub name: &'static str,
    pub label: &'static str,
    pub about: &'static str,
    has_bar: bool,
    bars: &'static str,
    sheet: &'static str,
}

pub(crate) const PRESETS: [Preset; 7] = [
    Preset {
        name: "flat",
        label: "Flat",
        about: "One opaque colour.",
        has_bar: true,
        bars: r#"
active = "accent 25% surface"
inactive = "background"
"#,
        sheet: "",
    },
    Preset {
        name: "transparent",
        label: "Transparent",
        about: "Only the title and the buttons.",
        has_bar: true,
        bars: r#"
opacity = 0
inactive-opacity = 0
text-shadow = 80
button-plate = "always"
button = "background"
button-opacity = 60
"#,
        sheet: "",
    },
    Preset {
        name: "glass",
        label: "Glass",
        about: "Blurred, with light on the upper part.",
        has_bar: true,
        bars: r#"
active = "accent 45% surface"
active-end = "accent-second 30% surface"
gradient = "across"
opacity = 55
inactive-opacity = 45
blur = true
shine = 30
text-shadow = 45
"#,
        sheet: "",
    },
    Preset {
        name: "neon",
        label: "Neon",
        about: "Dark, with a glow in the accent colour.",
        has_bar: true,
        bars: r#"
active = "background"
active-end = "accent 22% background"
inactive = "background"
gradient = "down"
opacity = 92
inactive-opacity = 85
text = "accent"
line = 2
button = "accent"
button-opacity = 30
"#,
        sheet: "
window:focus titlebar:not(.tabs) {
  glow: 0 0 16px alpha(var(--accent), 55%);
}

window:focus titlebar > title, window:focus tab:selected title {
  text-shadow: 0 0 10px var(--accent);
}

window:focus button:hover {
  glow: 0 0 10px alpha(var(--accent), 80%);
}
",
    },
    Preset {
        name: "underline",
        label: "Underline",
        about: "A line in the accent colour below the bar.",
        has_bar: true,
        bars: r#"
line = 3
button-shape = "rounded"
"#,
        sheet: "",
    },
    Preset {
        name: "dots",
        label: "Coloured dots on the left",
        about: "Only the buttons are changed.",
        has_bar: false,
        bars: r##"
left = "close, aside, maximise"
right = ""
margin = 8
button-size = 14
button-space = 8
button-plate = "always"
button-sign = "hover"
close = "#ff5f57"
aside = "#febc2e"
maximise = "#28c840"
fullscreen = "#0a84ff"
tab = "#bf5af2"
inactive-button = "text-muted 35% surface"
"##,
        sheet: "",
    },
    Preset {
        name: "wide",
        label: "Wide buttons",
        about: "Buttons as high as the bar. The bar itself is not changed.",
        has_bar: false,
        bars: r##"
margin = 0
button-shape = "full"
button-size = 46
button-space = 0
close = "#c42b1c"
"##,
        sheet: "",
    },
];

fn read(text: &str) -> Sketch {
    toml_edit::de::from_str(text).unwrap_or_default()
}

fn found(name: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|preset| preset.name == name)
}

fn named(bars: &Sketch) -> Option<&'static Preset> {
    bars.get(KEY)?.as_str().and_then(found)
}

pub(crate) fn chosen(bars: &Sketch) -> &str {
    let own = bars.get(KEY).and_then(serde_json::Value::as_str);
    own.unwrap_or(OF_THE_THEME)
}

pub(crate) fn is_known(name: &str) -> bool {
    name == OF_THE_THEME || found(name).is_some()
}

impl Preset {
    fn sketch(&self) -> Sketch {
        let mut own = Sketch::new();
        if self.has_bar {
            own.extend(read(OF_THE_BAR));
        }
        own.extend(read(OF_THE_BUTTONS));
        let bars = read(self.bars);
        for (from, to) in [("active", "active-end"), ("inactive", "inactive-end")] {
            let colour = bars.get(from).filter(|_| !bars.contains_key(to));
            own.extend(colour.map(|colour| (to.to_owned(), colour.clone())));
        }
        own.extend(bars);
        own
    }
}

pub(crate) fn layers(bars: &Sketch) -> [Sketch; 2] {
    let preset = named(bars).map(Preset::sketch).unwrap_or_default();
    [preset, bars.clone()]
}

pub(crate) fn sheet_of(bars: &Sketch) -> String {
    named(bars).map_or_else(String::new, |preset| {
        let plain = if preset.has_bar {
            PLAIN_BAR
        } else {
            PLAIN_BUTTONS
        };
        format!("{plain}{}", preset.sheet)
    })
}

pub(crate) fn replaced_by(name: &str) -> BTreeSet<String> {
    let own = match found(name) {
        Some(preset) => preset.sketch(),
        None => read(&format!("{OF_THE_BAR}{OF_THE_BUTTONS}")),
    };
    let mut own: BTreeSet<String> = own.into_iter().map(|(name, _)| name).collect();
    if own.contains("left") {
        own.insert("buttons".into());
    }
    own
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::{self, Palette};
    use crate::style::Bars;

    fn whole(name: &str) -> Bars {
        Bars::of([&found(name).unwrap().sketch()]).unwrap()
    }

    #[test]
    fn every_preset_is_whole() {
        for text in [OF_THE_BAR, OF_THE_BUTTONS] {
            assert!(toml_edit::de::from_str::<Sketch>(text).is_ok());
        }
        for preset in &PRESETS {
            let own: Sketch = toml_edit::de::from_str(preset.bars).unwrap();
            assert!(!own.is_empty(), "{}", preset.name);
            let mut dyed = whole(preset.name).dyed(&Palette::default());
            assert_eq!(dyed.preset, OF_THE_THEME);
            for (name, text, _) in dyed.colours() {
                let is_colour = text.is_empty() || palette::dye(text).is_some();
                assert!(is_colour, "{}: {name}", preset.name);
            }
            assert!(is_known(preset.name));
        }
        assert!(is_known(OF_THE_THEME) && !is_known("pink"));
    }

    #[test]
    fn a_preset_replaces_what_it_sets() {
        let dots = replaced_by("dots");
        assert!(
            ["left", "right", "buttons", "close"]
                .iter()
                .all(|name| dots.contains(*name))
        );
        assert!(!dots.contains("active"));
        for name in ["flat", OF_THE_THEME] {
            let own = replaced_by(name);
            assert!(own.contains("active") && own.contains("button-plate"));
            assert!(
                ["left", "tabs", "wheel", "title", "font"]
                    .iter()
                    .all(|name| !own.contains(*name))
            );
        }
    }

    #[test]
    fn a_flat_preset_has_one_colour() {
        let flat = whole("flat");
        assert_eq!((flat.active == flat.active_end, flat.opacity), (true, 100));
    }
}
