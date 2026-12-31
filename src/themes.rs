use crate::config::{Blur, Config, Glow, Gradient, Shadow, Theme as Own};
use crate::palette::{USUAL_FILE, data};
use crate::programs::Opener;
use crate::style::{Look, Origin, Uses, own_folder, themes};
use crate::text;
use std::fs;
use zestshell_settings_protocol::{Button, Choice, Field, Group, Live, Page};

pub(crate) const NAME: &str = "theme.name";
pub(crate) const EFFECTS: &str = "effects.preview";
const OF_EFFECTS: [&str; 2] = ["dim.enabled", "particles.enabled"];
pub(crate) const APPEARANCE: &str = "Appearance";
const DYNAMIC: &str = "theme.dynamic";
const PREVIEW: &str = "theme.preview";
const NEW: &str = "theme.new";
const FOLDER: &str = "theme.folder";
const TIP: &str =
    "Sizes are as on the screen. The window with focus is see-through here to show the blur.";
const NEW_THEME: &str = "my-theme";
const START: &str = "\
window {
  border: 2px solid var(--border);
  border-radius: 12px;
}

window:focus {
  border-color: var(--accent);
  glow: 0 0 20px alpha(var(--accent), 40%);
}

titlebar {
  height: 32px;
  background: alpha(var(--surface), 80%);
}

window:focus titlebar {
  background: linear-gradient(90deg, alpha(var(--accent), 60%), alpha(var(--surface), 80%));
}

button:hover {
  background: var(--accent);
  color: contrast-color(var(--accent));
}
";

fn choices(own: &str) -> Vec<Choice> {
    let mut known: Vec<Choice> = themes()
        .into_iter()
        .map(|theme| {
            let group = match theme.origin {
                Origin::Zestwm => "Built in",
                Origin::Installed => "Installed",
                Origin::User => "Your own",
            };
            Choice {
                group: Some(group.into()),
                note: Some(theme.about).filter(|about| !about.is_empty()),
                ..Choice::new(theme.name, theme.label)
            }
        })
        .collect();
    if known.iter().all(|choice| choice.value != own) {
        known.push(Choice::new(own, own));
    }
    known
}

pub(crate) fn preview(id: &str) -> Field {
    let own: &[&str] = if id == EFFECTS { &OF_EFFECTS } else { &[] };
    let switches = Uses::NAMES.iter().chain(own);
    let live = Live {
        switches: switches.map(|id| (*id).to_owned()).collect(),
        tip: Some(TIP.into()),
        ..Live::default()
    };
    Field::windows(id, "Preview", live).drawn()
}

pub(crate) fn page(config: &Config) -> Page {
    let (own, usual) = (&config.theme, Own::default());
    let button = |id: &str, label: &str| Button {
        id: id.into(),
        label: label.into(),
        ..Button::default()
    };
    let theme = Field::choice(NAME, "Theme", &own.name, &usual.name, choices(&own.name)).drawn();
    let buttons = vec![
        button(NEW, "New stylesheet"),
        button(FOLDER, "Open the folder"),
    ];
    let folder = Field::buttons("theme.files", "Files", buttons)
        .help("In ~/.config/zestwm/themes: a stylesheet such as ocean.css, or a folder with theme.toml, style.css and pictures.");
    let files = vec![
        Field::text(
            "theme.style",
            "Changes for all themes",
            &own.style,
            &usual.style,
        )
        .help("A stylesheet that is read after the theme. Inside ~/.config, or a whole path."),
        Field::text(
            "theme.colours",
            "File with the colours",
            &own.colours,
            USUAL_FILE,
        )
        .help("Inside ~/.config, or a whole path. Empty uses fixed colours."),
    ];
    let dynamic = Field::toggle(DYNAMIC, "Dynamic", own.dynamic, usual.dynamic)
        .help("The colours follow the wallpaper. Otherwise the theme has its own.");
    Page::new(
        "Theme",
        vec![
            Group::new("", vec![preview(PREVIEW)]),
            Group::new("Colours", vec![dynamic]),
            Group::new("Own themes", vec![folder]),
            Group::new("Theme", vec![theme]).note(
                "A theme sets the colours of windows, the bar, popups and apps, and the shape of windows and title bars.",
            ),
            Group::new("Files", files),
        ],
    )
    .under(APPEARANCE)
}

pub(crate) fn uses_of_the_theme(config: &Config) -> Uses {
    let plain = Config {
        off: config.off.of_effects(),
        shadow: Shadow {
            enabled: Shadow::default().enabled,
            ..config.shadow.clone()
        },
        glow: Glow {
            enabled: Glow::default().enabled,
            ..config.glow.clone()
        },
        gradient: Gradient {
            enabled: Gradient::default().enabled,
            ..config.gradient.clone()
        },
        blur: Blur {
            windows: Blur::default().windows,
            panels: Blur::default().panels,
            ..config.blur.clone()
        },
        ..config.clone()
    };
    Look::of(&plain).0.uses()
}

fn new_theme() -> Result<Opener, String> {
    let folder = own_folder();
    fs::create_dir_all(&folder).map_err(text)?;
    let taken = |name: &str| {
        let own = data().map(|folder| folder.join("zestwm/themes"));
        let mut places = own.chain([folder.clone()]);
        places.any(|place| place.join(name).exists() || place.join(format!("{name}.css")).exists())
    };
    let more = (2..).map(|number| format!("{NEW_THEME}-{number}"));
    let mut names = std::iter::once(NEW_THEME.to_owned()).chain(more);
    let name = names.find(|name| !taken(name)).unwrap_or_default();
    let file = folder.join(format!("{name}.css"));
    fs::write(&file, START).map_err(text)?;
    Ok(Opener::of_text(&file))
}

pub(crate) fn opened(id: &str) -> Option<Result<Opener, String>> {
    match id {
        NEW => Some(new_theme()),
        FOLDER => {
            let folder = own_folder();
            let made = fs::create_dir_all(&folder).map_err(text);
            Some(made.map(|()| Opener::usual(&folder)))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::{Off, Sheet, usual};
    use crate::palette::Palette;
    use crate::pictures::Pictures;
    use crate::style::Bars;

    #[test]
    fn the_start_of_an_own_theme_has_no_mistakes() {
        let file = format!("zestwm-start-{}.css", std::process::id());
        let file = std::env::temp_dir().join(file);
        fs::write(&file, START).unwrap();
        let (config, bars) = (Config::default(), Bars::default());
        let base = usual(&config, &bars, &Palette::default(), &Pictures::new());
        let files = [file.clone()];
        let sheet = Sheet::new(&base, &files, false, Off::default());
        fs::remove_file(file).unwrap();
        assert_eq!(sheet.problem(), None);
        assert!(sheet.sets("glow"));
    }
}
