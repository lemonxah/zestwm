use crate::config::{Config, Opening};
use crate::palette::{NAMES, Palette};
use crate::pictures::Pictures;
use crate::style::{Align, Bars, Button, Shape, Slope, When};
use std::collections::BTreeSet;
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

struct Line {
    keys: String,
    name: &'static str,
    value: String,
}

fn line(keys: impl Into<String>, name: &'static str, value: impl Into<String>) -> Line {
    Line {
        keys: keys.into(),
        name,
        value: value.into(),
    }
}

struct Out<'a> {
    text: String,
    only: Option<&'a BTreeSet<String>>,
}

impl Out<'_> {
    fn rule(&mut self, selector: &str, lines: &[(&str, String)]) {
        let _ = writeln!(self.text, "{selector} {{");
        for (name, value) in lines {
            let _ = writeln!(self.text, "  {name}: {value};");
        }
        let _ = writeln!(self.text, "}}\n");
    }

    fn own(&mut self, selector: &str, lines: impl IntoIterator<Item = Line>) {
        let is_wanted = |line: &Line| {
            self.only
                .is_none_or(|only| line.keys.split(' ').any(|key| only.contains(key)))
        };
        let lines = lines.into_iter().filter(is_wanted);
        let lines: Vec<_> = lines.map(|line| (line.name, line.value)).collect();
        if !lines.is_empty() {
            self.rule(selector, &lines);
        }
    }

    fn is_section(&self) -> bool {
        self.only.is_some()
    }

    fn on(&self, usual: &'static str, section: &'static str) -> &'static str {
        if self.is_section() { section } else { usual }
    }
}

pub fn usual(config: &Config, bars: &Bars, palette: &Palette, pictures: &Pictures) -> String {
    let mut out = Out {
        text: String::new(),
        only: None,
    };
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
    out.rule("window", &[("backdrop-filter", haze(config, blur.windows))]);
    out.rule("panel", &[("backdrop-filter", haze(config, blur.panels))]);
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
    titlebars(&mut out, config, bars, pictures);
    texts(&mut out, bars);
    plates(&mut out, bars, pictures);
    marks(&mut out, config);
    out.text
}

pub fn section(config: &Config, bars: &Bars, only: &BTreeSet<String>) -> String {
    let mut out = Out {
        text: String::new(),
        only: Some(only),
    };
    let pictures = Pictures::new();
    titlebars(&mut out, config, bars, &pictures);
    texts(&mut out, bars);
    plates(&mut out, bars, &pictures);
    out.text
}

fn haze(config: &Config, is_on: bool) -> String {
    let blur = &config.blur;
    if !is_on {
        return "none".into();
    }
    format!(
        "blur({}px {}) saturate({}%) noise({}%)",
        blur.size,
        blur.passes,
        100 + blur.vibrancy,
        blur.noise
    )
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
    let dim = if config.dim.enabled {
        part(config.dim.strength).to_string()
    } else {
        "none".into()
    };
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
            ("dim", dim),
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
            ("dim", "none".into()),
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

fn titlebars(out: &mut Out, config: &Config, own: &Bars, pictures: &Pictures) {
    let curve = config.animations.curve.name();
    let names = |all: &str| {
        let all: Vec<&str> = all.split(',').map(str::trim).collect();
        let all = all.join(" ");
        if all.is_empty() { "none".into() } else { all }
    };
    out.own(
        "titlebar, buttons, button, tab, title, icon, mark",
        [line("", "transition", format!("look 300ms {curve}"))],
    );
    out.own(
        "button:hover, tab:hover",
        [line("", "transition", format!("look 100ms {curve}"))],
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
    let below = |by: i32| {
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
    let is_glass = own.blur && own.opacity.min(own.inactive_opacity) < 100;
    let buttons = format!("{} / {}", names(&own.left), names(&own.right));
    let slice = format!("{}px", own.picture_edge);
    out.own(
        "titlebar",
        [
            line("height", "height", format!("{}px", own.height)),
            line("left right buttons", "buttons", buttons),
            line("picture-edge", "background-slice", slice),
            line(
                "blur opacity inactive-opacity",
                "backdrop-filter",
                haze(config, is_glass),
            ),
        ],
    );
    let edges = "line line-colour";
    out.own(
        out.on("titlebar", "window:not(:focus) titlebar, titlebar.tabs"),
        [
            line(
                "inactive inactive-end inactive-opacity gradient shine",
                "background",
                quiet,
            ),
            line(edges, "border-bottom", below(35)),
        ],
    );
    let bright = ground(&own.active, &own.active_end, own.opacity, "active");
    out.own(
        "window:focus titlebar:not(.tabs)",
        [
            line(
                "active active-end opacity gradient shine",
                "background",
                bright,
            ),
            line(edges, "border-bottom", below(100)),
        ],
    );
    let chosen = |opacity: i32| {
        let ground = seen(&own.active, opacity);
        if own.shine > 0 && has_bar("inactive").is_none() {
            format!("{}, {ground}", shine(own.shine))
        } else {
            ground
        }
    };
    let of_tabs = "active opacity shine";
    out.own(
        "tab:selected",
        [line(of_tabs, "background", chosen(own.opacity * 2 / 5))],
    );
    out.own(
        "window:focus tab:selected",
        [line(of_tabs, "background", chosen(own.opacity))],
    );
    let between = format!("1px solid {}", seen(&own.inactive_text, 25));
    out.own("tab + tab", [line("inactive-text", "border-left", between)]);
    out.own(
        "tab:selected, tab:selected + tab",
        [line("inactive-text", "border-left", "none")],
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
    let size = match own.font_size {
        0 => "auto".into(),
        size => format!("{size}px"),
    };
    let weight = if own.bold { "bold" } else { "normal" };
    out.own(
        out.on(
            "titlebar",
            "window:not(:focus) title, tab:not(:selected) title",
        ),
        [
            line("inactive-text", "color", coloured(&own.inactive_text)),
            line("text-shadow", "text-shadow", shadow(&own.inactive_text)),
        ],
    );
    out.own(
        out.on("titlebar", "titlebar, tab, title"),
        [
            line("font", "font-family", font),
            line("font-size", "font-size", size),
            line("bold", "font-weight", weight),
            line("title", "text-align", align),
        ],
    );
    let display = if own.title == Align::Hidden {
        "none"
    } else {
        "block"
    };
    out.own(
        "title",
        [
            line("", "padding", "0 10px"),
            line("title", "display", display),
        ],
    );
    out.own(
        "window:focus titlebar > title, window:focus tab:selected title",
        [
            line("text", "color", coloured(&own.text)),
            line("text-shadow", "text-shadow", shadow(&own.text)),
        ],
    );
    let length = sign_size(own) * EMBLEM_PART;
    let spare = f64::from(own.button_size + own.button_space) - length;
    let beside = (f64::from(own.height) - length) / 2.0;
    let sizes = "button-size button-shape";
    let side = format!("{}px", number(length));
    out.own(
        "icon",
        [
            line(sizes, "width", side.clone()),
            line(sizes, "height", side),
            line(
                format!("{sizes} button-space margin"),
                "margin",
                format!("0 {}px", number(spare / 2.0)),
            ),
            line("", "opacity", "0.6"),
        ],
    );
    let left = number(beside + f64::from(own.margin));
    out.own(
        "titlebar > icon, tab icon",
        [line(
            format!("{sizes} button-space margin"),
            "margin",
            format!("0 {}px 0 {left}px", number(beside)),
        )],
    );
    out.own(
        "window:focus titlebar:not(.tabs) icon, window:focus tab:selected icon",
        [line("", "opacity", "1")],
    );
}

fn plates(out: &mut Out, own: &Bars, pictures: &Pictures) {
    let cell = own.button_size + own.button_space;
    let margin = format!("{}px", own.margin);
    out.own(
        "spacer",
        [line(
            "button-size button-space",
            "width",
            format!("{}px", number(f64::from(cell) / 2.0)),
        )],
    );
    if out.is_section() {
        out.own(
            "titlebar, buttons",
            [
                line("margin", "padding-left", "0px"),
                line("margin", "padding-right", "0px"),
            ],
        );
        out.own("buttons", [line("button-space", "gap", "0px")]);
    }
    out.own(
        "buttons.left",
        [line("margin", "margin-left", margin.clone())],
    );
    out.own("buttons.right", [line("margin", "margin-right", margin)]);
    let is_full = own.button_shape == Shape::Full;
    let size = format!("{}px", own.button_size);
    let high = if is_full {
        "100%".to_owned()
    } else {
        size.clone()
    };
    let round = match own.button_shape {
        Shape::Round => "50%".to_owned(),
        Shape::Rounded => format!("{ROUNDED_PART}%"),
        Shape::Square | Shape::Full => "0".to_owned(),
    };
    let sign = if is_full {
        format!("{}px", number(sign_size(own)))
    } else {
        "auto".to_owned()
    };
    let content = if own.button_sign == When::Never {
        "none"
    } else {
        "normal"
    };
    let sizes = "button-size button-shape";
    let space = format!("0 {}px", number(f64::from(own.button_space) / 2.0));
    out.own(
        "button",
        [
            line("button-size", "width", size),
            line(sizes, "height", high),
            line("button-space", "margin", space),
            line("button-shape", "border-radius", round),
            line(sizes, "sign-size", sign),
            line("button-sign", "content", content),
        ],
    );
    out.own(
        out.on("button", "window:not(:focus) button:not(:hover)"),
        [line("inactive-text", "color", coloured(&own.inactive_text))],
    );
    out.own(
        "window:focus button, button:hover",
        [line("text", "color", coloured(&own.text))],
    );
    for button in BUTTONS {
        plate(out, own, button);
    }
    if own.button_sign == When::Hover {
        out.own(
            "window titlebar:not(:has(button:hover)) buttons button",
            [line("button-sign", "content", "none")],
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
    let keys = if is_coloured {
        format!("button-plate {name}")
    } else {
        format!("button-plate {name} button button-opacity")
    };
    let text = if is_coloured { text } else { &own.button };
    let opacity = if is_coloured { 100 } else { own.button_opacity };
    let is_section = out.is_section();
    let shown = |keys: &str, opacity: i32, sign: &str| {
        let mut lines = vec![line(keys, "background", seen(text, opacity))];
        if opacity >= 100 {
            let colour = format!("contrast-color({})", coloured(text));
            lines.push(line(format!("{keys} text"), "color", colour));
        } else if is_section {
            lines.push(line(keys, "color", coloured(sign)));
        }
        lines
    };
    let quiet = format!("{keys} inactive-button");
    let elsewhere = format!("window:not(:focus) button.{name}");
    let focused = if is_section {
        format!("window:focus button.{name}")
    } else {
        format!("window button.{name}")
    };
    if is_always {
        out.own(&focused, shown(&keys, opacity, &own.text));
        if !own.inactive_button.is_empty() {
            out.own(
                &elsewhere,
                [
                    line(&*quiet, "background", coloured(&own.inactive_button)),
                    line(&*quiet, "color", coloured(&own.inactive_text)),
                ],
            );
        } else if is_section {
            out.own(&elsewhere, shown(&quiet, opacity, &own.inactive_text));
        }
    } else if is_section {
        for (selector, sign) in [(&focused, &own.text), (&elsewhere, &own.inactive_text)] {
            out.own(
                selector,
                [
                    line(&*keys, "background", "none"),
                    line(&*keys, "color", coloured(sign)),
                ],
            );
        }
    }
    if own.button_plate == When::Never {
        return;
    }
    let over = if is_always && !is_coloured {
        (opacity * 2).min(100)
    } else {
        opacity
    };
    out.own(
        &format!("window button.{name}:hover"),
        shown(&keys, over, &own.text),
    );
    let pressed = format!(
        "color-mix(in srgb, {} 75%, {})",
        seen(text, over),
        if over >= 100 { "black" } else { "#00000080" }
    );
    out.own(
        &format!("window button.{name}:hover:active"),
        [line(&*keys, "background", pressed)],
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
