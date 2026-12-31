use super::selectors::Kind;
use super::values::{
    CLEAR, Gradient, Size, Timing, Tint, Token, Variables, degrees, faded, gradient, mix, part, px,
    size, split, timing, tint, tokens, told,
};
use crate::blur::Amount;
use crate::motion::{Easing, Mix};
use crate::style::{Align, Button};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

pub const MOST_SHADOWS: usize = 6;
const FARTHEST: f64 = 400.0;
const LARGEST: f64 = 4096.0;
const LARGEST_BLUR: f64 = 320.0;
const DEEPEST_BLUR: f64 = 6.0;
const TRACKS: usize = 8;
const USUAL_TRACKS: [f64; TRACKS] = [1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0];

static SERIAL: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Side {
    pub width: f64,
    pub colour: Tint,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cast {
    pub x: f64,
    pub y: f64,
    pub range: f64,
    pub spread: f64,
    pub colour: Tint,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Layer {
    Slope(Gradient),
    Picture(Arc<Path>, f64),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    Usual,
    None,
    Picture(Arc<Path>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Case {
    Usual,
    Upper,
    Lower,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shift {
    pub opacity: f64,
    pub scale: [f64; 2],
    pub by: [f64; 2],
    pub part: [f64; 2],
    pub turn: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frames([Vec<(f64, f64)>; TRACKS]);

#[derive(Clone, Debug, PartialEq)]
pub struct Animation {
    pub name: String,
    pub frames: Arc<Frames>,
    pub timing: Timing,
    pub is_endless: bool,
    pub is_back: bool,
    pub turns_back: bool,
}

pub type Known = HashMap<String, Arc<Frames>>;

pub struct Around<'a> {
    pub folder: &'a Path,
    pub frames: &'a Known,
    pub is_firm: bool,
}

#[derive(Clone, Debug)]
pub struct Style {
    pub serial: u64,
    pub variables: Arc<Variables>,
    pub colour: Tint,
    pub font: Arc<str>,
    pub font_size: f64,
    pub weight: i32,
    pub is_slanted: bool,
    pub align: Align,
    pub case: Case,
    pub text_shadow: Option<Cast>,
    pub is_hidden: bool,
    pub width: Option<Size>,
    pub height: Option<Size>,
    pub margin: [f64; 4],
    pub padding: [f64; 4],
    pub gap: f64,
    pub left: Vec<Button>,
    pub right: Vec<Button>,
    pub ground: Tint,
    pub layers: Vec<Layer>,
    pub slice: f64,
    pub border: [Side; 4],
    pub ring: Option<Gradient>,
    pub corners: [Size; 4],
    pub shadows: Vec<Cast>,
    pub falloffs: Vec<f64>,
    pub glow: Vec<Cast>,
    pub glow_falloffs: Vec<f64>,
    pub opacity: f64,
    pub dim: f64,
    pub blur: Option<Amount>,
    pub is_blur_firm: bool,
    pub content: Content,
    pub sign_size: Option<f64>,
    pub moves: Timing,
    pub fades: Timing,
    pub animations: Vec<Animation>,
    pub wobbles: bool,
}

const BOXES: &[Kind] = &[
    Kind::Titlebar,
    Kind::Buttons,
    Kind::Button,
    Kind::Tab,
    Kind::Icon,
    Kind::Title,
];
const FRAMED: &[Kind] = &[
    Kind::Window,
    Kind::Titlebar,
    Kind::Buttons,
    Kind::Button,
    Kind::Tab,
    Kind::Icon,
    Kind::Title,
];
const ROUNDED: &[Kind] = &[
    Kind::Window,
    Kind::Titlebar,
    Kind::Buttons,
    Kind::Button,
    Kind::Tab,
    Kind::Icon,
    Kind::Title,
    Kind::Mark,
];
const COLOURED: &[Kind] = &[
    Kind::Desktop,
    Kind::Titlebar,
    Kind::Buttons,
    Kind::Button,
    Kind::Tab,
    Kind::Icon,
    Kind::Title,
    Kind::Mark,
];
const SIZED: &[Kind] = &[
    Kind::Titlebar,
    Kind::Buttons,
    Kind::Button,
    Kind::Spacer,
    Kind::Icon,
    Kind::Mark,
];
const SPACED: &[Kind] = &[
    Kind::Titlebar,
    Kind::Buttons,
    Kind::Button,
    Kind::Spacer,
    Kind::Tab,
    Kind::Icon,
    Kind::Title,
    Kind::Mark,
];
const PADDED: &[Kind] = &[
    Kind::Workspace,
    Kind::Titlebar,
    Kind::Buttons,
    Kind::Tab,
    Kind::Title,
];
const SHOWN: &[Kind] = &[
    Kind::Titlebar,
    Kind::Button,
    Kind::Icon,
    Kind::Title,
    Kind::Mark,
];
const SEEN: &[Kind] = &[
    Kind::Window,
    Kind::Titlebar,
    Kind::Buttons,
    Kind::Button,
    Kind::Tab,
    Kind::Icon,
    Kind::Title,
    Kind::Mark,
    Kind::Panel,
];

const PROPERTIES: &[(&str, &[Kind])] = &[
    ("color", &[]),
    ("font-family", &[]),
    ("font-size", &[]),
    ("font-weight", &[]),
    ("font-style", &[]),
    ("text-align", &[]),
    ("text-transform", &[]),
    ("text-shadow", &[]),
    ("display", SHOWN),
    ("width", SIZED),
    ("height", SIZED),
    ("margin", SPACED),
    ("margin-top", SPACED),
    ("margin-right", SPACED),
    ("margin-bottom", SPACED),
    ("margin-left", SPACED),
    ("padding", PADDED),
    ("padding-top", PADDED),
    ("padding-right", PADDED),
    ("padding-bottom", PADDED),
    ("padding-left", PADDED),
    ("gap", &[Kind::Workspace, Kind::Buttons]),
    ("buttons", &[Kind::Titlebar]),
    ("buttons-left", &[Kind::Titlebar]),
    ("buttons-right", &[Kind::Titlebar]),
    ("background", COLOURED),
    ("background-color", COLOURED),
    ("background-image", BOXES),
    ("background-slice", BOXES),
    ("border", FRAMED),
    ("border-top", BOXES),
    ("border-right", BOXES),
    ("border-bottom", BOXES),
    ("border-left", BOXES),
    ("border-width", FRAMED),
    ("border-style", FRAMED),
    ("border-color", FRAMED),
    ("border-image", &[Kind::Window]),
    ("border-radius", ROUNDED),
    ("border-top-left-radius", ROUNDED),
    ("border-top-right-radius", ROUNDED),
    ("border-bottom-right-radius", ROUNDED),
    ("border-bottom-left-radius", ROUNDED),
    ("box-shadow", FRAMED),
    ("shadow-falloff", FRAMED),
    ("glow", FRAMED),
    ("glow-falloff", FRAMED),
    ("opacity", SEEN),
    ("dim", &[Kind::Window]),
    (
        "backdrop-filter",
        &[Kind::Window, Kind::Titlebar, Kind::Panel],
    ),
    ("content", &[Kind::Button, Kind::Icon]),
    ("sign-size", &[Kind::Button]),
    ("transition", SEEN),
    ("animation", &[Kind::Window, Kind::Workspace, Kind::Panel]),
    ("wobble", &[Kind::Window]),
];

const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];
const CORNERS: [&str; 4] = ["top-left", "top-right", "bottom-right", "bottom-left"];

pub fn check(name: &str, kind: Option<Kind>) -> Result<(), String> {
    let known = PROPERTIES.iter().find(|(known, _)| *known == name);
    let (_, kinds) = known.ok_or_else(|| {
        let near = PROPERTIES.iter().map(|(known, _)| *known);
        let near = near.min_by_key(|known| distance(name, known));
        let near = near.filter(|known| distance(name, known) <= 3);
        let near = near.map_or(String::new(), |near| format!(". Is it {near}?"));
        format!("{name} is not known{near}")
    })?;
    match kind {
        Some(kind) if !kinds.is_empty() && !kinds.contains(&kind) => {
            let kinds: Vec<&str> = kinds.iter().map(|kind| kind.name()).collect();
            Err(format!(
                "{name} does nothing on {}. It works on {}",
                kind.name(),
                kinds.join(", ")
            ))
        }
        _ => Ok(()),
    }
}

fn distance(one: &str, other: &str) -> usize {
    let mut row: Vec<usize> = (0..=other.chars().count()).collect();
    for (at, letter) in one.chars().enumerate() {
        let mut before = std::mem::replace(&mut row[0], at + 1);
        for (place, wanted) in other.chars().enumerate() {
            let change = before + usize::from(letter != wanted);
            before = row[place + 1];
            row[place + 1] = change.min(before + 1).min(row[place] + 1);
        }
    }
    row.last().copied().unwrap_or_default()
}

impl PartialEq for Style {
    fn eq(&self, other: &Self) -> bool {
        self.serial == other.serial
    }
}

impl Default for Style {
    fn default() -> Self {
        Self {
            serial: 0,
            variables: Arc::default(),
            colour: [250, 250, 250, 255],
            font: "".into(),
            font_size: 0.0,
            weight: 400,
            is_slanted: false,
            align: Align::Left,
            case: Case::Usual,
            text_shadow: None,
            is_hidden: false,
            width: None,
            height: None,
            margin: [0.0; 4],
            padding: [0.0; 4],
            gap: 0.0,
            left: Vec::new(),
            right: Vec::new(),
            ground: CLEAR,
            layers: Vec::new(),
            slice: 0.0,
            border: [Side::default(); 4],
            ring: None,
            corners: [Size::Px(0.0); 4],
            shadows: Vec::new(),
            falloffs: vec![3.0],
            glow: Vec::new(),
            glow_falloffs: vec![3.0],
            opacity: 1.0,
            dim: 0.0,
            blur: None,
            is_blur_firm: false,
            content: Content::Usual,
            sign_size: None,
            moves: Timing::NONE,
            fades: Timing::NONE,
            animations: Vec::new(),
            wobbles: false,
        }
    }
}

fn words(all: &[Token]) -> Vec<&str> {
    fn word(token: &Token) -> &str {
        match token {
            Token::Word(word) => word,
            _ => "",
        }
    }
    all.iter().map(word).collect()
}

fn listed(all: &[Token]) -> String {
    all.iter().map(told).collect::<Vec<_>>().join(" ")
}

fn around<T: Copy>(all: &[T]) -> Option<[T; 4]> {
    Some(match *all {
        [one] => [one; 4],
        [one, two] => [one, two, one, two],
        [one, two, three] => [one, two, three, two],
        [one, two, three, four] => [one, two, three, four],
        _ => return None,
    })
}

fn lengths(all: &[Token]) -> Result<[f64; 4], String> {
    let own: Vec<f64> = all.iter().map(px).collect::<Result<_, _>>()?;
    let own = around(&own).ok_or("one to four lengths are needed")?;
    Ok(own.map(|own| own.clamp(-LARGEST, LARGEST)))
}

fn one(all: &[Token]) -> Result<&Token, String> {
    match all {
        [one] => Ok(one),
        _ => Err(format!("\"{}\" is not one value", listed(all))),
    }
}

fn file(token: &Token, folder: &Path) -> Option<Arc<Path>> {
    let Token::Function(name, inner) = token else {
        return None;
    };
    let [Token::Text(text)] = inner.as_slice() else {
        return None;
    };
    let text = text.strip_prefix("file://").unwrap_or(text);
    let path = match text.strip_prefix("~/") {
        Some(rest) => PathBuf::from(std::env::var_os("HOME")?).join(rest),
        None => folder.join(text),
    };
    (name == "url").then(|| path.into())
}

fn picture(token: &Token, folder: &Path) -> Result<Arc<Path>, String> {
    let file = file(token, folder).ok_or_else(|| format!("{} is not url(…)", told(token)))?;
    let ending = file.extension().and_then(|ending| ending.to_str());
    if !matches!(ending, Some("svg" | "png")) {
        return Err(format!("{} is not an SVG or PNG file", file.display()));
    }
    if !file.is_file() {
        return Err(format!("{} is not there", file.display()));
    }
    Ok(file)
}

fn cast(all: &[Token], own: Tint, has_spread: bool) -> Result<Cast, String> {
    if words(all).contains(&"inset") {
        return Err("inset is not known".into());
    }
    let (mut lengths, mut colour) = (Vec::new(), own);
    for token in all {
        match px(token) {
            Ok(length) => lengths.push(length.clamp(-FARTHEST, FARTHEST)),
            Err(_) => colour = tint(token, own)?,
        }
    }
    let most = if has_spread { 4 } else { 3 };
    if !(2..=most).contains(&lengths.len()) {
        return Err("a shadow is like 0 4px 20px #00000080".into());
    }
    let length = |at: usize| lengths.get(at).copied().unwrap_or_default();
    Ok(Cast {
        x: length(0),
        y: length(1),
        range: length(2).max(0.0),
        spread: length(3),
        colour,
    })
}

#[allow(clippy::cast_possible_truncation)]
fn blurred(all: &[Token]) -> Result<Option<Amount>, String> {
    if words(all) == ["none"] {
        return Ok(None);
    }
    let mut own = Amount {
        size: 5.0,
        passes: 2,
        vibrancy: 0.0,
        noise: 0.0,
    };
    for token in all {
        let Token::Function(name, inner) = token else {
            return Err(format!("{} is not like blur(20px)", told(token)));
        };
        match (name.as_str(), inner.as_slice()) {
            ("blur", [length]) => {
                let length = px(length)?.clamp(0.0, LARGEST_BLUR);
                let passes = (length / 6.0)
                    .max(1.0)
                    .log2()
                    .ceil()
                    .clamp(1.0, DEEPEST_BLUR);
                own.size = (length / passes.exp2()) as f32;
                own.passes = passes as usize;
            }
            ("blur", [length, Token::Number(passes, unit)]) if unit.is_empty() => {
                own.size = px(length)?.clamp(0.0, 40.0) as f32;
                own.passes = passes.clamp(1.0, DEEPEST_BLUR) as usize;
            }
            ("saturate", [by]) => own.vibrancy = (part(by)?.clamp(1.0, 2.0) - 1.0) as f32,
            ("noise", [by]) => own.noise = part(by)?.clamp(0.0, 1.0) as f32,
            _ => {
                return Err(format!(
                    "{name}() is not known: there are blur(), saturate() and noise()"
                ));
            }
        }
    }
    Ok(Some(own))
}

fn families(all: &[Token]) -> String {
    let names = split(all).into_iter().map(listed);
    let names = names.map(|name| match name.as_str() {
        "sans-serif" | "system-ui" => "sans".to_owned(),
        _ => {
            let is_sign = |letter| matches!(letter, '-' | ':' | ',' | '\\');
            let own = name.chars().flat_map(|letter| {
                let before = is_sign(letter).then_some('\\');
                before.into_iter().chain([letter])
            });
            own.collect()
        }
    });
    names.collect::<Vec<_>>().join(",")
}

fn buttons(all: &[Token]) -> Result<Vec<Button>, String> {
    if words(all) == ["none"] {
        return Ok(Vec::new());
    }
    let named = |token: &Token| {
        let name = told(token);
        let own = Button::ALL.iter().find(|(_, known, _)| *known == name);
        own.map(|(button, ..)| *button).ok_or_else(|| {
            let known: Vec<&str> = Button::ALL.iter().map(|(_, name, _)| *name).collect();
            format!("{name} is not a button. There are {}", known.join(", "))
        })
    };
    let kept = all.iter().filter(|token| **token != Token::Comma);
    kept.map(named).collect()
}

fn animations(all: &[Token], known: &Known) -> Result<Vec<Animation>, String> {
    if words(all) == ["none"] {
        return Ok(Vec::new());
    }
    let read = |all: &[Token]| {
        let (own, rest) = timing(all, Easing([0.25, 0.1, 0.25, 1.0]))?;
        let timing = own.ok_or("an animation needs a time, such as grow 300ms")?;
        let mut found = Animation {
            name: String::new(),
            frames: Arc::default(),
            timing,
            is_endless: false,
            is_back: false,
            turns_back: false,
        };
        for token in rest {
            let Token::Word(word) = token else {
                return Err(format!("{} is not expected", told(token)));
            };
            match word.as_str() {
                "infinite" => found.is_endless = true,
                "reverse" => found.is_back = true,
                "alternate" => found.turns_back = true,
                "normal" | "both" | "forwards" | "backwards" | "running" => {}
                name => {
                    let frames = known.get(name);
                    found.frames = frames
                        .ok_or_else(|| format!("there is no @keyframes {name}"))?
                        .clone();
                    name.clone_into(&mut found.name);
                }
            }
        }
        if found.name.is_empty() {
            return Err("an animation needs a name, such as grow".to_owned());
        }
        Ok(found)
    };
    split(all).into_iter().map(read).collect()
}

impl Shift {
    pub const NONE: Self = Self {
        opacity: 1.0,
        scale: [1.0; 2],
        by: [0.0; 2],
        part: [0.0; 2],
        turn: 0.0,
    };

    #[must_use]
    pub fn and(self, other: Self) -> Self {
        let sum = |one: [f64; 2], other: [f64; 2]| [one[0] + other[0], one[1] + other[1]];
        Self {
            opacity: self.opacity * other.opacity,
            scale: [
                self.scale[0] * other.scale[0],
                self.scale[1] * other.scale[1],
            ],
            by: sum(self.by, other.by),
            part: sum(self.part, other.part),
            turn: self.turn + other.turn,
        }
    }

    pub fn is_in_place(&self) -> bool {
        let usual = Self {
            turn: self.turn,
            opacity: self.opacity,
            ..Self::NONE
        };
        *self == usual
    }

    pub fn is_still(&self) -> bool {
        self.is_in_place() && self.opacity >= 1.0
    }
}

impl Frames {
    pub fn read(steps: &[(f64, Vec<(String, String)>)]) -> Result<Self, String> {
        let mut own = Self::default();
        for (at, lines) in steps {
            for (name, text) in lines {
                let all = tokens(text)?;
                own.add(*at, name, &all)
                    .map_err(|error| format!("{name}: {error}"))?;
            }
        }
        Ok(own)
    }

    fn add(&mut self, at: f64, name: &str, all: &[Token]) -> Result<(), String> {
        let mut put = |track: usize, value: f64| self.0[track].push((at, value));
        match name {
            "opacity" => put(0, part(one(all)?)?.clamp(0.0, 1.0)),
            "border-angle" => put(7, degrees(one(all)?)?),
            "transform" if words(all) == ["none"] => {
                (1..7).for_each(|track| put(track, USUAL_TRACKS[track]));
            }
            "transform" => {
                for token in all {
                    let Token::Function(name, inner) = token else {
                        return Err(format!("{} is not like scale(0.9)", told(token)));
                    };
                    let inner = split(inner);
                    let inner: Vec<&Token> =
                        inner.into_iter().map(one).collect::<Result<_, _>>()?;
                    let mut moved = |side: usize, token: &Token| -> Result<(), String> {
                        let (by, part) = match size(token)? {
                            Size::Px(by) => (by, 0.0),
                            Size::Part(part) => (0.0, part),
                        };
                        put(3 + side, by.clamp(-LARGEST, LARGEST));
                        put(5 + side, part.clamp(-10.0, 10.0));
                        Ok(())
                    };
                    match (name.as_str(), inner.as_slice()) {
                        ("translate", [x]) => moved(0, x)?,
                        ("translate", [x, y]) => {
                            moved(0, x)?;
                            moved(1, y)?;
                        }
                        ("translatex", [x]) => moved(0, x)?,
                        ("translatey", [y]) => moved(1, y)?,
                        ("scale", [both]) => {
                            put(1, part(both)?.clamp(0.0, 10.0));
                            put(2, part(both)?.clamp(0.0, 10.0));
                        }
                        ("scale", [x, y]) => {
                            put(1, part(x)?.clamp(0.0, 10.0));
                            put(2, part(y)?.clamp(0.0, 10.0));
                        }
                        ("scalex", [x]) => put(1, part(x)?.clamp(0.0, 10.0)),
                        ("scaley", [y]) => put(2, part(y)?.clamp(0.0, 10.0)),
                        _ => {
                            return Err(format!(
                                "{name}() is not known: there are translate() and scale()"
                            ));
                        }
                    }
                }
            }
            _ => return Err("steps can change opacity, transform and border-angle".into()),
        }
        Ok(())
    }

    fn track(&self, track: usize, at: f64, easing: Easing) -> f64 {
        let (steps, usual) = (&self.0[track], USUAL_TRACKS[track]);
        if steps.is_empty() {
            return usual;
        }
        let next = steps.partition_point(|(own, _)| *own <= at);
        let (from, start) = next.checked_sub(1).map_or((0.0, usual), |at| steps[at]);
        let (to, end) = steps.get(next).copied().unwrap_or((1.0, usual));
        if at >= to {
            return if next == steps.len() && from >= 1.0 {
                start
            } else {
                end
            };
        }
        start + (end - start) * easing.at((at - from) / (to - from))
    }

    pub fn at(&self, at: f64, easing: Easing) -> Shift {
        let own = |track: usize| self.track(track, at, easing);
        Shift {
            opacity: own(0).clamp(0.0, 1.0),
            scale: [own(1).max(0.0), own(2).max(0.0)],
            by: [own(3), own(4)],
            part: [own(5), own(6)],
            turn: own(7),
        }
    }
}

impl Animation {
    pub fn at(&self, part: f64) -> Shift {
        let part = if self.is_back { 1.0 - part } else { part };
        self.frames.at(part, self.timing.easing)
    }

    pub fn round(&self, now: std::time::Duration) -> Shift {
        let length = self.timing.length.as_secs_f64();
        if length <= 0.0 {
            return Shift::NONE;
        }
        let part = now.as_secs_f64() / length;
        let is_odd = part.rem_euclid(2.0) >= 1.0;
        let part = part.fract();
        self.at(if self.turns_back && is_odd {
            1.0 - part
        } else {
            part
        })
    }
}

impl Style {
    pub fn fresh(mut self) -> Arc<Self> {
        self.serial = SERIAL.fetch_add(1, Ordering::Relaxed);
        Arc::new(self)
    }

    pub fn below(parent: &Self) -> Self {
        Self {
            variables: parent.variables.clone(),
            colour: parent.colour,
            font: parent.font.clone(),
            font_size: parent.font_size,
            weight: parent.weight,
            is_slanted: parent.is_slanted,
            align: parent.align,
            case: parent.case,
            text_shadow: parent.text_shadow,
            ..Self::default()
        }
    }

    pub fn set(
        &mut self,
        name: &str,
        text: &str,
        parent: &Self,
        around: &Around,
    ) -> Result<(), String> {
        let all = tokens(text)?;
        if all.is_empty() {
            return Err("a value is missing".into());
        }
        match *words(&all).as_slice() {
            ["inherit"] => self.take(name, parent),
            ["initial" | "unset" | "revert"] => self.take(name, &Self::default()),
            _ => self.put(name, &all, around)?,
        }
        Ok(())
    }

    fn take(&mut self, name: &str, from: &Self) {
        match name {
            "color" => self.colour = from.colour,
            "font-family" => self.font = from.font.clone(),
            "font-size" => self.font_size = from.font_size,
            "font-weight" => self.weight = from.weight,
            "font-style" => self.is_slanted = from.is_slanted,
            "text-align" => self.align = from.align,
            "text-transform" => self.case = from.case,
            "text-shadow" => self.text_shadow = from.text_shadow,
            "display" => self.is_hidden = from.is_hidden,
            "width" => self.width = from.width,
            "height" => self.height = from.height,
            "gap" => self.gap = from.gap,
            "buttons" => (self.left, self.right) = (from.left.clone(), from.right.clone()),
            "buttons-left" => self.left = from.left.clone(),
            "buttons-right" => self.right = from.right.clone(),
            "background" => {
                self.ground = from.ground;
                self.layers = from.layers.clone();
            }
            "background-color" => self.ground = from.ground,
            "background-image" => self.layers = from.layers.clone(),
            "background-slice" => self.slice = from.slice,
            "border-image" => self.ring = from.ring.clone(),
            "box-shadow" => self.shadows = from.shadows.clone(),
            "shadow-falloff" => self.falloffs = from.falloffs.clone(),
            "glow" => self.glow = from.glow.clone(),
            "glow-falloff" => self.glow_falloffs = from.glow_falloffs.clone(),
            "opacity" => self.opacity = from.opacity,
            "dim" => self.dim = from.dim,
            "backdrop-filter" => self.blur = from.blur,
            "content" => self.content = from.content.clone(),
            "sign-size" => self.sign_size = from.sign_size,
            "transition" => (self.moves, self.fades) = (from.moves, from.fades),
            "animation" => self.animations = from.animations.clone(),
            "wobble" => self.wobbles = from.wobbles,
            _ => self.take_sides(name, from),
        }
    }

    fn take_sides(&mut self, name: &str, from: &Self) {
        for at in 0..4 {
            let is_own = |start: &str, end: &str, side: &str| {
                name == format!("{start}{end}") || name == format!("{start}-{side}{end}")
            };
            if is_own("margin", "", SIDES[at]) {
                self.margin[at] = from.margin[at];
            }
            if is_own("padding", "", SIDES[at]) {
                self.padding[at] = from.padding[at];
            }
            if is_own("border", "-radius", CORNERS[at]) {
                self.corners[at] = from.corners[at];
            }
            if is_own("border", "", SIDES[at]) {
                self.border[at] = from.border[at];
            }
            if name == "border-width" {
                self.border[at].width = from.border[at].width;
            }
            if name == "border-color" {
                self.border[at].colour = from.border[at].colour;
            }
        }
        if matches!(name, "border" | "border-color") {
            self.ring = from.ring.clone();
        }
    }

    fn put(&mut self, name: &str, all: &[Token], around: &Around) -> Result<(), String> {
        let wrong = || Err(format!("\"{}\" is not known here", listed(all)));
        let word = words(all).join(" ");
        match name {
            "color" => self.colour = tint(one(all)?, self.colour)?,
            "font-family" => self.font = families(all).into(),
            "font-size" => {
                self.font_size = match word.as_str() {
                    "auto" => 0.0,
                    _ => px(one(all)?)?.clamp(1.0, 200.0),
                }
            }
            "font-weight" => {
                self.weight = match (word.as_str(), all) {
                    ("normal", _) => 400,
                    ("bold", _) => 700,
                    #[allow(clippy::cast_possible_truncation)]
                    (_, [Token::Number(own, unit)]) if unit.is_empty() => {
                        own.clamp(100.0, 900.0) as i32
                    }
                    _ => return wrong(),
                }
            }
            "font-style" => {
                self.is_slanted = match word.as_str() {
                    "normal" => false,
                    "italic" | "oblique" => true,
                    _ => return wrong(),
                }
            }
            "text-align" => {
                self.align = match word.as_str() {
                    "left" | "start" => Align::Left,
                    "center" | "centre" => Align::Centre,
                    "right" | "end" => Align::Right,
                    _ => return wrong(),
                }
            }
            "text-transform" => {
                self.case = match word.as_str() {
                    "none" => Case::Usual,
                    "uppercase" => Case::Upper,
                    "lowercase" => Case::Lower,
                    _ => return wrong(),
                }
            }
            "text-shadow" => {
                self.text_shadow = match word.as_str() {
                    "none" => None,
                    _ => Some(cast(all, self.colour, false)?),
                }
            }
            "display" => {
                self.is_hidden = match word.as_str() {
                    "none" => true,
                    "block" | "flex" | "inline" | "inline-block" => false,
                    _ => return wrong(),
                }
            }
            "width" | "height" => {
                let own = match word.as_str() {
                    "auto" => None,
                    _ => Some(match size(one(all)?)? {
                        Size::Px(own) => Size::Px(own.clamp(0.0, LARGEST)),
                        Size::Part(own) => Size::Part(own.clamp(0.0, 1.0)),
                    }),
                };
                if name == "width" {
                    self.width = own;
                } else {
                    self.height = own;
                }
            }
            "gap" => self.gap = px(one(all)?)?.clamp(0.0, FARTHEST),
            "margin" => self.margin = lengths(all)?,
            "padding" => self.padding = lengths(all)?.map(|own| own.max(0.0)),
            "buttons" => {
                let mut sides = all.split(|token| *token == Token::Slash);
                let (left, right) = (sides.next(), sides.next());
                let right = right.ok_or("buttons is like icon / maximise close")?;
                self.left = buttons(left.unwrap_or_default())?;
                self.right = buttons(right)?;
            }
            "buttons-left" => self.left = buttons(all)?,
            "buttons-right" => self.right = buttons(all)?,
            "background" | "background-color" | "background-image" => {
                self.put_ground(name, all, around)?;
            }
            "background-slice" => self.slice = px(one(all)?)?.clamp(0.0, FARTHEST),
            "border-image" => {
                self.ring = match (word.as_str(), all) {
                    ("none", _) => None,
                    (_, [own] | [own, Token::Number(..)]) => Some(gradient(own, self.colour)?),
                    _ => return wrong(),
                }
            }
            "box-shadow" | "glow" => {
                let own = match word.as_str() {
                    "none" => Vec::new(),
                    _ => {
                        let all = split(all).into_iter();
                        let all = all.map(|one| cast(one, self.colour, true));
                        all.collect::<Result<Vec<_>, _>>()?
                    }
                };
                if own.len() > MOST_SHADOWS {
                    return Err(format!("there are at most {MOST_SHADOWS} of them"));
                }
                if name == "glow" {
                    self.glow = own;
                } else {
                    self.shadows = own;
                }
            }
            "shadow-falloff" | "glow-falloff" => {
                let own = split(all).into_iter().map(|own| part(one(own)?));
                let own: Vec<f64> = own.collect::<Result<_, _>>()?;
                let own = own.into_iter().map(|own| own.clamp(0.1, 10.0)).collect();
                if name == "glow-falloff" {
                    self.glow_falloffs = own;
                } else {
                    self.falloffs = own;
                }
            }
            "opacity" => self.opacity = part(one(all)?)?.clamp(0.0, 1.0),
            "dim" => {
                self.dim = match word.as_str() {
                    "none" => 0.0,
                    _ => part(one(all)?)?.clamp(0.0, 1.0),
                }
            }
            "backdrop-filter" => {
                self.blur = blurred(all)?;
                self.is_blur_firm = around.is_firm;
            }
            "content" => {
                self.content = match word.as_str() {
                    "normal" => Content::Usual,
                    "none" => Content::None,
                    _ => Content::Picture(picture(one(all)?, around.folder)?),
                }
            }
            "sign-size" => {
                self.sign_size = match word.as_str() {
                    "auto" => None,
                    _ => Some(px(one(all)?)?.clamp(0.0, FARTHEST)),
                }
            }
            "transition" => {
                if word == "none" {
                    (self.moves, self.fades) = (Timing::NONE, Timing::NONE);
                    return Ok(());
                }
                for one in split(all) {
                    let (own, rest) = timing(one, Easing([0.25, 0.1, 0.25, 1.0]))?;
                    let own = own.ok_or("a transition needs a time, such as 200ms")?;
                    let name = rest.first().map_or("all".to_owned(), |token| told(token));
                    if matches!(name.as_str(), "all" | "place") {
                        self.moves = own;
                    }
                    if name != "place" {
                        self.fades = own;
                    }
                }
            }
            "animation" => self.animations = animations(all, around.frames)?,
            "wobble" => {
                self.wobbles = match word.as_str() {
                    "on" => true,
                    "off" | "none" => false,
                    _ => return wrong(),
                }
            }
            _ => self.put_sides(name, all)?,
        }
        Ok(())
    }

    fn put_ground(&mut self, name: &str, all: &[Token], around: &Around) -> Result<(), String> {
        let has_colour = name != "background-image";
        let (mut layers, mut ground) = (Vec::new(), CLEAR);
        if words(all) != ["none"] {
            let parts = split(all);
            let last = parts.len() - 1;
            for (at, own) in parts.into_iter().enumerate() {
                for token in own {
                    match token {
                        Token::Function(kind, _) if kind.ends_with("-gradient") => {
                            layers.push(Layer::Slope(gradient(token, self.colour)?));
                        }
                        Token::Function(kind, _) if kind == "url" => {
                            layers.push(Layer::Picture(picture(token, around.folder)?, 1.0));
                        }
                        _ if has_colour && at == last => ground = tint(token, self.colour)?,
                        _ => return Err(format!("{} is not a gradient or url(…)", told(token))),
                    }
                }
            }
        }
        if name == "background-color" && !layers.is_empty() {
            return Err("background-color is one colour".into());
        }
        if has_colour {
            self.ground = ground;
        }
        if name != "background-color" {
            self.layers = layers;
        }
        Ok(())
    }

    fn put_sides(&mut self, name: &str, all: &[Token]) -> Result<(), String> {
        let sided = |start: &str| {
            let side = name.strip_prefix(start)?.strip_prefix('-')?;
            SIDES.iter().position(|known| *known == side)
        };
        let limited = |own: f64| own.clamp(0.0, FARTHEST);
        if let Some(at) = sided("margin") {
            self.margin[at] = px(one(all)?)?.clamp(-LARGEST, LARGEST);
        } else if let Some(at) = sided("padding") {
            self.padding[at] = px(one(all)?)?.clamp(0.0, LARGEST);
        } else if name == "border" || sided("border").is_some() {
            let (mut own, mut ring) = (Side::default(), None);
            own.colour = self.colour;
            let mut is_shown = true;
            for token in all {
                match token {
                    Token::Word(word) if word == "solid" => {}
                    Token::Word(word) if word == "none" || word == "hidden" => is_shown = false,
                    Token::Word(word)
                        if matches!(word.as_str(), "dashed" | "dotted" | "double") =>
                    {
                        return Err(format!("{word} is not known: borders are solid"));
                    }
                    Token::Function(kind, _) if kind.ends_with("-gradient") && name == "border" => {
                        ring = Some(gradient(token, self.colour)?);
                    }
                    _ => match px(token) {
                        Ok(width) => own.width = limited(width),
                        Err(_) => own.colour = tint(token, self.colour)?,
                    },
                }
            }
            if !is_shown {
                own.width = 0.0;
            }
            match sided("border") {
                Some(at) => self.border[at] = own,
                None => {
                    self.border = [own; 4];
                    self.ring = ring;
                }
            }
        } else if name == "border-width" {
            let widths = lengths(all)?;
            for (side, width) in self.border.iter_mut().zip(widths) {
                side.width = limited(width);
            }
        } else if name == "border-style" {
            match *words(all).as_slice() {
                ["solid"] => {}
                ["none" | "hidden"] => self.border.iter_mut().for_each(|side| side.width = 0.0),
                _ => return Err("borders are solid or none".into()),
            }
        } else if name == "border-color" {
            if let [token @ Token::Function(kind, _)] = all
                && kind.ends_with("-gradient")
            {
                self.ring = Some(gradient(token, self.colour)?);
                return Ok(());
            }
            let own = all.iter().map(|token| tint(token, self.colour));
            let own: Vec<Tint> = own.collect::<Result<_, _>>()?;
            let own = around(&own).ok_or("one to four colours are needed")?;
            self.ring = None;
            for (side, colour) in self.border.iter_mut().zip(own) {
                side.colour = colour;
            }
        } else if name == "border-radius" {
            let own: Vec<Size> = all.iter().map(size).collect::<Result<_, _>>()?;
            self.corners = around(&own).ok_or("one to four lengths are needed")?;
        } else if let Some(at) = CORNERS
            .iter()
            .position(|corner| name == format!("border-{corner}-radius"))
        {
            self.corners[at] = size(one(all)?)?;
        } else {
            return Err("this property is not known".into());
        }
        Ok(())
    }

    pub fn casts(&self) -> impl Iterator<Item = (Cast, f64)> {
        fn each<'a>(all: &'a [Cast], falloffs: &'a [f64]) -> impl Iterator<Item = (Cast, f64)> {
            let usual = if falloffs.is_empty() {
                &[3.0][..]
            } else {
                falloffs
            };
            let falloffs = usual.iter().copied().cycle();
            all.iter().copied().zip(falloffs)
        }
        each(&self.glow, &self.glow_falloffs).chain(each(&self.shadows, &self.falloffs))
    }

    pub fn reach(&self) -> f64 {
        let own = self.glow.iter().chain(&self.shadows);
        let own =
            own.map(|cast| cast.range + cast.spread.max(0.0) + cast.x.abs().max(cast.y.abs()));
        own.fold(0.0, f64::max)
    }

    pub fn corners_in(&self, width: f64, height: f64, unit: f64) -> [f64; 4] {
        let most = width.min(height).max(0.0);
        self.corners.map(|corner| {
            let own = match corner {
                Size::Px(own) => own * unit,
                Size::Part(part) => part * most,
            };
            own.clamp(0.0, most / 2.0)
        })
    }

    pub fn endless(&self, now: std::time::Duration) -> Shift {
        let endless = self.animations.iter().filter(|own| own.is_endless);
        endless.fold(Shift::NONE, |all, own| all.and(own.round(now)))
    }

    pub fn is_endless(&self) -> bool {
        self.animations.iter().any(|own| own.is_endless)
    }

    pub fn once(&self) -> Option<&Animation> {
        self.animations.iter().find(|own| !own.is_endless)
    }

    fn mixed(&self, to: &Self, part: f64) -> Self {
        let number = |one: f64, other: f64| one + (other - one) * part;
        let mut own = to.clone();
        own.colour = mix(self.colour, to.colour, part);
        own.ground = mix(self.ground, to.ground, part);
        own.opacity = number(self.opacity, to.opacity).clamp(0.0, 1.0);
        own.dim = number(self.dim, to.dim).clamp(0.0, 1.0);
        for (side, from) in own.border.iter_mut().zip(self.border) {
            side.colour = mix(from.colour, side.colour, part);
        }
        for (corner, from) in own.corners.iter_mut().zip(self.corners) {
            *corner = match (from, *corner) {
                (Size::Px(from), Size::Px(to)) => Size::Px(number(from, to).max(0.0)),
                (Size::Part(from), Size::Part(to)) => Size::Part(number(from, to).max(0.0)),
                (_, to) => to,
            };
        }
        own.shadows = casts(&self.shadows, &to.shadows, part);
        own.glow = casts(&self.glow, &to.glow, part);
        own.text_shadow = match (self.text_shadow, to.text_shadow) {
            (Some(one), Some(other)) => Some(Cast {
                colour: mix(one.colour, other.colour, part),
                ..other
            }),
            (Some(one), None) if part < 1.0 => Some(Cast {
                colour: faded(one.colour, 1.0 - part),
                ..one
            }),
            (None, Some(other)) => Some(Cast {
                colour: faded(other.colour, part),
                ..other
            }),
            (_, other) => other,
        };
        own.ring = match (&self.ring, &to.ring) {
            (None, None) => None,
            (Some(one), Some(other)) => one.mixed(other, part).or_else(|| Some(other.clone())),
            (Some(one), None) => {
                let flat = one.with(to.border[0].colour);
                one.mixed(&flat, part)
            }
            (None, Some(other)) => other.with(self.border[0].colour).mixed(other, part),
        };
        own.layers = layers(&self.layers, &to.layers, part);
        own
    }
}

fn casts(from: &[Cast], to: &[Cast], part: f64) -> Vec<Cast> {
    let number = |one: f64, other: f64| one + (other - one) * part;
    let gone = |cast: Cast| Cast {
        colour: faded(cast.colour, 0.0),
        ..cast
    };
    let both = (0..from.len().max(to.len())).filter_map(|at| {
        let one = from.get(at).copied();
        let other = to.get(at).copied();
        let one = one.or_else(|| other.map(gone))?;
        let other = other.unwrap_or_else(|| gone(one));
        Some(Cast {
            x: number(one.x, other.x),
            y: number(one.y, other.y),
            range: number(one.range, other.range).max(0.0),
            spread: number(one.spread, other.spread),
            colour: mix(one.colour, other.colour, part),
        })
    });
    both.collect()
}

fn layers(from: &[Layer], to: &[Layer], part: f64) -> Vec<Layer> {
    if from == to {
        return to.to_vec();
    }
    let mut both = Vec::new();
    if from.len() == to.len() {
        for own in from.iter().zip(to) {
            let own = match own {
                (Layer::Slope(one), Layer::Slope(other)) => {
                    one.mixed(other, part).map(Layer::Slope)
                }
                (one, other) => (one == other).then(|| other.clone()),
            };
            both.extend(own);
        }
        if both.len() == to.len() {
            return both;
        }
        both.clear();
    }
    let fade = |all: &[Layer], by: f64| -> Vec<Layer> {
        let one = |layer: &Layer| match layer {
            Layer::Picture(file, own) => Layer::Picture(file.clone(), own * by),
            Layer::Slope(own) => {
                let stops = own.stops.iter();
                let stops = stops.map(|(colour, at)| (faded(*colour, by), *at));
                Layer::Slope(Gradient {
                    angle: own.angle,
                    stops: stops.collect(),
                })
            }
        };
        all.iter().map(one).collect()
    };
    both.extend(fade(to, part));
    both.extend(fade(from, 1.0 - part));
    both
}

impl Gradient {
    fn with(&self, colour: Tint) -> Self {
        let stops = self.stops.iter().map(|(_, at)| (colour, *at));
        Self {
            angle: self.angle,
            stops: stops.collect(),
        }
    }
}

impl Mix for Arc<Style> {
    fn mix(self, to: Self, part: f64) -> Self {
        if part <= 0.0 {
            self
        } else if part >= 1.0 {
            to
        } else {
            self.mixed(&to, part).fresh()
        }
    }
}
