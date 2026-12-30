use crate::config::{Config, Opening};
use crate::palette::{NAMES, Palette};
use crate::pictures::Pictures;
use crate::style::{Align, Bars, Button, Shape, Slope, When};
use std::fmt::Write;
use std::path::Path;

const ROUNDED_PART: i32 = 28;
const HIGHEST_PART: f64 = 0.75;
const EMBLEM_PART: f64 = 0.8;
const TEXT_PART: f64 = 0.6;
const SPARE_PART: f64 = 0.4;
const BUTTONS: [Button; 5] = [
    Button::Aside,
    Button::Maximise,
    Button::Fullscreen,
    Button::Tab,
    Button::Close,
];

fn named(text: &str) -> String {
    if text.starts_with('#') {
        text.to_owned()
    } else {
        format!("var(--{text})")
    }
}

fn coloured(text: &str) -> String {
    match *text.split_whitespace().collect::<Vec<_>>().as_slice() {
        [one, part, other] => {
            format!(
                "color-mix(in srgb, {} {part}, {})",
                named(one),
                named(other)
            )
        }
        _ => named(text.trim()),
    }
}

fn seen(text: &str, percent: i32) -> String {
    if percent >= 100 {
        coloured(text)
    } else {
        format!(
            "color-mix(in srgb, {} {percent}%, transparent)",
            coloured(text)
        )
    }
}

fn part(percent: i32) -> f64 {
    f64::from(percent) / 100.0
}

fn url(file: &Path) -> String {
    format!("url(\"{}\")", file.display())
}

fn number(own: f64) -> f64 {
    (own * 100.0).round() / 100.0
}

struct Out(String);

impl Out {
    fn rule(&mut self, selector: &str, lines: &[(&str, String)]) {
        let _ = writeln!(self.0, "{selector} {{");
        for (name, value) in lines {
            let _ = writeln!(self.0, "  {name}: {value};");
        }
        let _ = writeln!(self.0, "}}\n");
    }
}

pub fn usual(config: &Config, bars: &Bars, palette: &Palette, pictures: &Pictures) -> String {
    let mut out = Out(String::new());
    let names = NAMES.map(|(name, _)| (format!("--{name}"), palette.dyed(name)));
    let names: Vec<(&str, String)> = names
        .iter()
        .map(|(name, value)| (name.as_str(), value.clone()))
        .collect();
    out.rule(":root", &names);
    out.rule(
        "desktop",
        &[("background-color", "var(--background)".into())],
    );
    windows(&mut out, config);
    let blur = &config.blur;
    let haze = format!(
        "blur({}px {}) saturate({}%) noise({}%)",
        blur.size,
        blur.passes,
        100 + blur.vibrancy,
        blur.noise
    );
    let hazed = |is_on: bool| {
        if is_on { haze.clone() } else { "none".into() }
    };
    out.rule("window", &[("backdrop-filter", hazed(blur.windows))]);
    out.rule("panel", &[("backdrop-filter", hazed(blur.panels))]);
    if config.animations.panels {
        let curve = config.animations.curve.name();
        out.rule(
            "panel:opening",
            &[("animation", format!("fade-in 200ms {curve}"))],
        );
        out.rule(
            "panel:closing",
            &[("animation", format!("fade-out 200ms {curve}"))],
        );
    }
    let plain = config.panels.plain.split(',').map(str::trim);
    for name in plain.filter(|name| !name.is_empty()) {
        let name = name.replace('\\', "\\\\").replace('"', "\\\"");
        out.rule(
            &format!("panel[name=\"{name}\"]"),
            &[
                ("animation", "none".into()),
                ("backdrop-filter", "none".into()),
            ],
        );
    }
    let is_glass = bars.blur && bars.opacity.min(bars.inactive_opacity) < 100;
    titlebars(&mut out, config, bars, pictures, hazed(is_glass));
    texts(&mut out, bars);
    plates(&mut out, bars, pictures);
    marks(&mut out, config);
    out.0
}

fn windows(out: &mut Out, config: &Config) {
    let (own, moving) = (&config.windows, &config.animations);
    let curve = moving.curve.name();
    out.rule(
        "workspace",
        &[
            ("gap", format!("{}px", own.gap)),
            ("padding", format!("{}px", own.outer_gap)),
            (
                "animation",
                match moving.workspaces.name() {
                    "none" => "none".into(),
                    name => format!("{name} 300ms {curve}"),
                },
            ),
        ],
    );
    let (shadow, glow) = (&config.shadow, &config.glow);
    let cast = |is_on: bool, range: i32, colour: &str, opacity: i32| {
        if is_on {
            format!("0 0 {range}px {}", seen(colour, opacity))
        } else {
            "none".into()
        }
    };
    let outer = if own.rounding > 0 {
        own.rounding + own.border
    } else {
        0
    };
    let places = if moving.movement { 350 } else { 0 };
    out.rule(
        "window",
        &[
            (
                "border",
                format!("{}px solid {}", own.border, coloured(&own.inactive)),
            ),
            ("border-radius", format!("{outer}px")),
            (
                "box-shadow",
                cast(shadow.enabled, shadow.range, &shadow.colour, shadow.opacity),
            ),
            ("shadow-falloff", shadow.falloff.to_string()),
            ("glow-falloff", glow.falloff.to_string()),
            ("opacity", part(own.inactive_opacity).to_string()),
            (
                "transition",
                format!("place {places}ms {curve}, look 300ms {curve}"),
            ),
            ("wobble", if moving.wobble { "on" } else { "off" }.into()),
        ],
    );
    let gradient = &config.gradient;
    let border = if gradient.enabled {
        format!(
            "linear-gradient({}deg, {}, {}, {})",
            90 + gradient.angle,
            coloured(&own.active),
            coloured(&gradient.middle),
            coloured(&gradient.end)
        )
    } else {
        coloured(&own.active)
    };
    out.rule(
        "window:focus",
        &[
            ("border-color", border),
            (
                "glow",
                cast(glow.enabled, glow.range, &glow.colour, glow.opacity),
            ),
            ("opacity", part(own.opacity).to_string()),
        ],
    );
    let (opens, closes) = match moving.windows {
        Opening::Grow => ("grow", "shrink"),
        Opening::Fade => ("fade-in", "fade-out"),
        Opening::None => ("none", "none"),
    };
    let animation = |name: &str, length: i32| match name {
        "none" => "none".into(),
        name => format!("{name} {length}ms {curve}"),
    };
    out.rule("window:opening", &[("animation", animation(opens, 300))]);
    out.rule("window:closing", &[("animation", animation(closes, 200))]);
    for (at, rule) in config.window.iter().enumerate() {
        if let Some(opacity) = rule.opacity {
            out.rule(
                &format!("window.rule-{at}"),
                &[("opacity", part(opacity).to_string())],
            );
        }
    }
}

fn shine(percent: i32) -> String {
    let white = |by: f64| {
        #[allow(clippy::cast_possible_truncation)]
        let cover = (part(percent) * by * 255.0).round() as i32;
        format!("#ffffff{cover:02x}")
    };
    format!(
        "linear-gradient({} 0 1px, {} 1px, {} 25%, {} 50%, {} 75%, {})",
        white(1.0),
        white(0.5),
        white(0.28),
        white(0.125),
        white(0.03),
        white(0.0)
    )
}

fn titlebars(out: &mut Out, config: &Config, own: &Bars, pictures: &Pictures, haze: String) {
    let curve = config.animations.curve.name();
    let names = |all: &str| {
        let all: Vec<&str> = all.split(',').map(str::trim).collect();
        let all = all.join(" ");
        if all.is_empty() { "none".into() } else { all }
    };
    out.rule(
        "titlebar, buttons, button, tab, title, icon, mark",
        &[("transition", format!("look 300ms {curve}"))],
    );
    out.rule(
        "button:hover, tab:hover",
        &[("transition", format!("look 100ms {curve}"))],
    );
    let has_bar = |state: &str| {
        pictures
            .get(&format!("bar-{state}"))
            .or_else(|| pictures.get("bar"))
    };
    let ground = |from: &str, to: &str, opacity: i32, state: &str| {
        if let Some(file) = has_bar(state) {
            return url(file);
        }
        let to = if own.gradient == Slope::None {
            from
        } else {
            to
        };
        let angle = if own.gradient == Slope::Down { 180 } else { 90 };
        let (from, to) = (seen(from, opacity), seen(to, opacity));
        let mut layers = Vec::new();
        if own.shine > 0 {
            layers.push(shine(own.shine));
        }
        if own.gradient == Slope::None {
            layers.push(from);
        } else {
            layers.push(format!("linear-gradient({angle}deg, {from}, {to})"));
        }
        layers.join(", ")
    };
    let line = |by: i32| {
        if own.line == 0 {
            return "none".into();
        }
        format!("{}px solid {}", own.line, seen(&own.line_colour, by))
    };
    let quiet = ground(
        &own.inactive,
        &own.inactive_end,
        own.inactive_opacity,
        "inactive",
    );
    out.rule(
        "titlebar",
        &[
            ("height", format!("{}px", own.height)),
            (
                "buttons",
                format!("{} / {}", names(&own.left), names(&own.right)),
            ),
            ("background", quiet),
            ("background-slice", format!("{}px", own.picture_edge)),
            ("backdrop-filter", haze),
            ("border-bottom", line(35)),
        ],
    );
    let bright = ground(&own.active, &own.active_end, own.opacity, "active");
    out.rule(
        "window:focus titlebar:not(.tabs)",
        &[("background", bright), ("border-bottom", line(100))],
    );
    let chosen = |opacity: i32| {
        let ground = seen(&own.active, opacity);
        if own.shine > 0 && has_bar("inactive").is_none() {
            format!("{}, {ground}", shine(own.shine))
        } else {
            ground
        }
    };
    out.rule(
        "tab:selected",
        &[("background", chosen(own.opacity * 2 / 5))],
    );
    out.rule(
        "window:focus tab:selected",
        &[("background", chosen(own.opacity))],
    );
    out.rule(
        "tab + tab",
        &[(
            "border-left",
            format!("1px solid {}", seen(&own.inactive_text, 25)),
        )],
    );
    out.rule(
        "tab:selected, tab:selected + tab",
        &[("border-left", "none".into())],
    );
}

fn sign_size(own: &Bars) -> f64 {
    let size = f64::from(own.button_size);
    if own.button_shape == Shape::Full {
        size.min(f64::from(own.height) * HIGHEST_PART)
    } else {
        size
    }
}

fn texts(out: &mut Out, own: &Bars) {
    let align = match own.title {
        Align::Left => "left",
        Align::Right => "right",
        _ => "center",
    };
    let font = if own.font.trim().is_empty() {
        "sans-serif".to_owned()
    } else {
        format!("\"{}\"", own.font.replace('"', ""))
    };
    let written = match own.font_size {
        0 => f64::from(own.height) * TEXT_PART,
        size => size.into(),
    };
    let range = number((written * SPARE_PART / 2.0).max(1.0));
    let shadow = |text: &str| match own.text_shadow {
        0 => "none".into(),
        percent => format!(
            "0 0 {range}px color-mix(in srgb, contrast-color({}) {percent}%, transparent)",
            coloured(text)
        ),
    };
    out.rule(
        "titlebar",
        &[
            ("color", coloured(&own.inactive_text)),
            ("font-family", font),
            (
                "font-size",
                match own.font_size {
                    0 => "auto".into(),
                    size => format!("{size}px"),
                },
            ),
            (
                "font-weight",
                if own.bold { "bold" } else { "normal" }.into(),
            ),
            ("text-align", align.into()),
            ("text-shadow", shadow(&own.inactive_text)),
        ],
    );
    out.rule(
        "title",
        &[
            ("padding", "0 10px".into()),
            (
                "display",
                if own.title == Align::Hidden {
                    "none"
                } else {
                    "block"
                }
                .into(),
            ),
        ],
    );
    let bright = [
        ("color", coloured(&own.text)),
        ("text-shadow", shadow(&own.text)),
    ];
    out.rule(
        "window:focus titlebar > title, window:focus tab:selected title",
        &bright,
    );
    let length = sign_size(own) * EMBLEM_PART;
    let spare = f64::from(own.button_size + own.button_space) - length;
    let beside = (f64::from(own.height) - length) / 2.0;
    out.rule(
        "icon",
        &[
            ("width", format!("{}px", number(length))),
            ("height", format!("{}px", number(length))),
            ("margin", format!("0 {}px", number(spare / 2.0))),
            ("opacity", "0.6".into()),
        ],
    );
    let left = number(beside + f64::from(own.margin));
    out.rule(
        "titlebar > icon, tab icon",
        &[("margin", format!("0 {}px 0 {left}px", number(beside)))],
    );
    out.rule(
        "window:focus titlebar:not(.tabs) icon, window:focus tab:selected icon",
        &[("opacity", "1".into())],
    );
}

fn plates(out: &mut Out, own: &Bars, pictures: &Pictures) {
    let cell = own.button_size + own.button_space;
    out.rule(
        "spacer",
        &[("width", format!("{}px", number(f64::from(cell) / 2.0)))],
    );
    out.rule(
        "buttons.left",
        &[("margin-left", format!("{}px", own.margin))],
    );
    out.rule(
        "buttons.right",
        &[("margin-right", format!("{}px", own.margin))],
    );
    let is_full = own.button_shape == Shape::Full;
    let mut lines = vec![
        ("width", format!("{}px", own.button_size)),
        (
            "height",
            if is_full {
                "100%".into()
            } else {
                format!("{}px", own.button_size)
            },
        ),
        (
            "margin",
            format!("0 {}px", number(f64::from(own.button_space) / 2.0)),
        ),
        (
            "border-radius",
            match own.button_shape {
                Shape::Round => "50%".into(),
                Shape::Rounded => format!("{ROUNDED_PART}%"),
                Shape::Square | Shape::Full => "0".into(),
            },
        ),
        ("color", coloured(&own.inactive_text)),
    ];
    if is_full {
        lines.push(("sign-size", format!("{}px", number(sign_size(own)))));
    }
    if own.button_sign == When::Never {
        lines.push(("content", "none".into()));
    }
    out.rule("button", &lines);
    let text = coloured(&own.text);
    out.rule("window:focus button, button:hover", &[("color", text)]);
    if own.button_plate != When::Never {
        for button in BUTTONS {
            plate(out, own, button);
        }
    }
    if own.button_sign == When::Hover {
        out.rule(
            "window titlebar:not(:has(button:hover)) buttons button",
            &[("content", "none".into())],
        );
    }
    for button in BUTTONS {
        for (name, is_small) in [(button.name(), false), ("restore", true)] {
            if is_small && button != Button::Maximise {
                continue;
            }
            for (state, mood) in [
                ("", ""),
                ("-active", ""),
                ("-inactive", ""),
                ("-over", ":hover"),
                ("-down", ":hover:active"),
            ] {
                let Some(file) = pictures.get(&format!("{name}{state}")) else {
                    continue;
                };
                let window = match (state, is_small) {
                    ("-inactive", false) => "window:not(:focus)",
                    ("-inactive", true) => "window:maximised:not(:focus)",
                    (_, true) => "window:maximised",
                    _ => "window",
                };
                out.rule(
                    &format!("{window} titlebar button.{}{mood}", button.name()),
                    &[("background", url(file)), ("content", "none".into())],
                );
            }
        }
    }
}

fn plate(out: &mut Out, own: &Bars, button: Button) {
    let name = button.name();
    let text = own.text_of(button);
    let (is_always, is_coloured) = (own.button_plate == When::Always, !text.is_empty());
    let text = if is_coloured { text } else { &own.button };
    let opacity = if is_coloured { 100 } else { own.button_opacity };
    let shown = |opacity: i32| {
        let mut lines = vec![("background", seen(text, opacity))];
        if opacity >= 100 {
            lines.push(("color", format!("contrast-color({})", coloured(text))));
        }
        lines
    };
    if is_always {
        out.rule(&format!("button.{name}"), &shown(opacity));
        if !own.inactive_button.is_empty() {
            out.rule(
                &format!("window:not(:focus) button.{name}"),
                &[
                    ("background", coloured(&own.inactive_button)),
                    ("color", coloured(&own.inactive_text)),
                ],
            );
        }
    }
    let over = if is_always && !is_coloured {
        (opacity * 2).min(100)
    } else {
        opacity
    };
    out.rule(&format!("window button.{name}:hover"), &shown(over));
    out.rule(
        &format!("window button.{name}:hover:active"),
        &[(
            "background",
            format!(
                "color-mix(in srgb, {} 75%, {})",
                seen(text, over),
                if over >= 100 { "black" } else { "#00000080" }
            ),
        )],
    );
}

fn marks(out: &mut Out, config: &Config) {
    out.rule(
        "mark",
        &[
            ("width", "24px".into()),
            ("height", "4px".into()),
            ("margin", "0 3px 4px".into()),
            ("border-radius", "2px".into()),
            ("background", coloured(&config.windows.inactive)),
        ],
    );
    let bright = coloured(&config.windows.active);
    out.rule("mark:selected", &[("background", bright)]);
}
