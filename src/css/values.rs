use super::named::NAMED;
use crate::motion::{Curve, Easing};
use crate::palette::is_light;
use std::collections::BTreeMap;
use std::time::Duration;

pub type Tint = [u8; 4];
pub type Variables = BTreeMap<String, String>;

pub const CLEAR: Tint = [0; 4];
const DARK: Tint = [18, 18, 18, 255];
const LIGHT: Tint = [250, 250, 250, 255];
const DEEPEST: usize = 24;
const LONGEST: usize = 16 * 1024;
const MOST_STOPS: usize = 8;

#[derive(Clone, Debug, PartialEq)]
pub enum Token {
    Number(f64, String),
    Word(String),
    Text(String),
    Hash(String),
    Function(String, Vec<Self>),
    Comma,
    Slash,
    Sign(char),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Along {
    Part(i32),
    Px(i32),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Gradient {
    pub angle: i32,
    pub stops: Vec<(Tint, Option<Along>)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Size {
    Px(f64),
    Part(f64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timing {
    pub length: Duration,
    pub easing: Easing,
}

impl Size {
    pub fn of(self, whole: f64) -> f64 {
        match self {
            Self::Px(own) => own,
            Self::Part(part) => part * whole,
        }
    }
}

impl Timing {
    pub const NONE: Self = Self {
        length: Duration::ZERO,
        easing: Easing::LINEAR,
    };
}

fn call_at(text: &str, name: &str) -> Option<usize> {
    let is_inside = |letter: char| letter.is_alphanumeric() || matches!(letter, '-' | '_');
    let mut all = text.match_indices(name);
    all.find(|(at, _)| !text[..*at].ends_with(is_inside))
        .map(|(at, _)| at)
}

fn closing(text: &str) -> Option<usize> {
    let mut depth = 0_u32;
    for (at, letter) in text.char_indices() {
        match letter {
            '(' => depth += 1,
            ')' if depth == 0 => return Some(at),
            ')' => depth -= 1,
            _ => {}
        }
    }
    None
}

fn with_calls(text: &str) -> String {
    if !text.contains('@') {
        return text.to_owned();
    }
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('@') {
        out += &rest[..at];
        rest = &rest[at + 1..];
        let is_name = |letter: char| letter.is_alphanumeric() || matches!(letter, '-' | '_');
        let end = rest.find(|letter| !is_name(letter)).unwrap_or(rest.len());
        out += &format!("var(--{})", &rest[..end]);
        rest = &rest[end..];
    }
    out + rest
}

pub fn filled(text: &str, variables: &Variables) -> Result<String, String> {
    let mut text = with_calls(text);
    for _ in 0..DEEPEST * DEEPEST {
        let Some(start) = call_at(&text, "var(") else {
            return Ok(text);
        };
        let inner = &text[start + 4..];
        let end = closing(inner).ok_or("a ) is missing after var(")?;
        let (name, usual) = match inner[..end].split_once(',') {
            Some((name, usual)) => (name.trim(), Some(usual.trim())),
            None => (inner[..end].trim(), None),
        };
        let value = variables.get(name).map(String::as_str).or(usual);
        let value = value.ok_or_else(|| format!("{name} is not set"))?;
        let value = with_calls(value);
        text.replace_range(start..start + 4 + end + 1, &value);
        if text.len() > LONGEST {
            break;
        }
    }
    Err("a variable is made from itself".into())
}

pub fn tokens(text: &str) -> Result<Vec<Token>, String> {
    let mut at = 0;
    let all = tokens_in(text, &mut at, 0)?;
    if at < text.len() {
        return Err(format!("this ) has no ( in \"{text}\""));
    }
    Ok(all)
}

fn tokens_in(text: &str, at: &mut usize, depth: usize) -> Result<Vec<Token>, String> {
    if depth > DEEPEST {
        return Err("there are too many ( in each other".into());
    }
    let mut all = Vec::new();
    while let Some(letter) = text[*at..].chars().next() {
        let next = text[*at + letter.len_utf8()..].chars().next();
        let is_digit = |letter: Option<char>| letter.is_some_and(|one| one.is_ascii_digit());
        match letter {
            _ if letter.is_whitespace() => *at += letter.len_utf8(),
            ')' if depth == 0 => return Ok(all),
            ')' => {
                *at += 1;
                return Ok(all);
            }
            ',' | '/' | '*' => {
                *at += 1;
                all.push(match letter {
                    ',' => Token::Comma,
                    '/' => Token::Slash,
                    _ => Token::Sign('*'),
                });
            }
            '"' | '\'' => {
                let rest = &text[*at + 1..];
                let end = rest
                    .find(letter)
                    .ok_or_else(|| format!("a {letter} is missing"))?;
                all.push(Token::Text(rest[..end].to_owned()));
                *at += end + 2;
            }
            '#' => {
                *at += 1;
                all.push(Token::Hash(word(text, at)));
            }
            '0'..='9' => all.push(number(text, at)?),
            '.' if is_digit(next) => all.push(number(text, at)?),
            '+' | '-' if is_digit(next) || next == Some('.') => all.push(number(text, at)?),
            '+' => {
                *at += 1;
                all.push(Token::Sign('+'));
            }
            '-' if next.is_none_or(char::is_whitespace) => {
                *at += 1;
                all.push(Token::Sign('-'));
            }
            _ if letter.is_alphabetic() || matches!(letter, '-' | '_') => {
                let name = word(text, at);
                if !text[*at..].starts_with('(') {
                    all.push(Token::Word(name));
                    continue;
                }
                *at += 1;
                let inner = text[*at..].trim_start();
                if name.eq_ignore_ascii_case("url") && !inner.starts_with(['"', '\'']) {
                    let rest = &text[*at..];
                    let end = rest.find(')').ok_or("a ) is missing after url(")?;
                    let file = Token::Text(rest[..end].trim().to_owned());
                    all.push(Token::Function("url".into(), vec![file]));
                    *at += end + 1;
                    continue;
                }
                let is_open = !text[*at..].is_empty();
                let start = *at;
                let inner = tokens_in(text, at, depth + 1)?;
                if !is_open || !text[start..*at].ends_with(')') {
                    return Err(format!("a ) is missing after {name}("));
                }
                all.push(Token::Function(name.to_ascii_lowercase(), inner));
            }
            _ => return Err(format!("{letter} is not expected in \"{text}\"")),
        }
    }
    Ok(all)
}

fn word(text: &str, at: &mut usize) -> String {
    let is_name = |letter: char| letter.is_alphanumeric() || matches!(letter, '-' | '_');
    let rest = &text[*at..];
    let end = rest.find(|letter| !is_name(letter)).unwrap_or(rest.len());
    *at += end;
    rest[..end].to_owned()
}

fn number(text: &str, at: &mut usize) -> Result<Token, String> {
    let rest = &text[*at..];
    let signs = usize::from(rest.starts_with(['+', '-']));
    let is_digit = |letter: char| letter.is_ascii_digit() || letter == '.';
    let end = rest[signs..].find(|letter| !is_digit(letter));
    let end = end.map_or(rest.len(), |end| end + signs);
    let own = rest[..end].parse();
    let own = own.map_err(|_| format!("{} is not a number", &rest[..end]))?;
    *at += end;
    let unit = if text[*at..].starts_with('%') {
        *at += 1;
        "%".to_owned()
    } else {
        word(text, at).to_ascii_lowercase()
    };
    Ok(Token::Number(own, unit))
}

pub fn split(all: &[Token]) -> Vec<&[Token]> {
    all.split(|token| *token == Token::Comma).collect()
}

pub fn told(token: &Token) -> String {
    match token {
        Token::Number(own, unit) => format!("{own}{unit}"),
        Token::Word(own) | Token::Text(own) => own.clone(),
        Token::Hash(own) => format!("#{own}"),
        Token::Function(name, _) => format!("{name}()"),
        Token::Comma => ",".into(),
        Token::Slash => "/".into(),
        Token::Sign(own) => own.to_string(),
    }
}

fn sum(all: &[Token]) -> Result<(f64, String), String> {
    let wrong = || "calc() is like calc(2px * 3 + 1px)".to_owned();
    let value = |token: &Token| match token {
        Token::Number(own, unit) => Ok((*own, unit.clone())),
        Token::Function(name, inner) if name == "calc" => sum(inner),
        _ => Err(wrong()),
    };
    let mut parts = Vec::new();
    let mut rest = all.iter();
    let mut own = value(rest.next().ok_or_else(wrong)?)?;
    while let Some(token) = rest.next() {
        let next = value(rest.next().ok_or_else(wrong)?);
        match token {
            Token::Sign('*') => {
                let (by, unit) = next?;
                if !own.1.is_empty() && !unit.is_empty() {
                    return Err(wrong());
                }
                own = (own.0 * by, own.1 + &unit);
            }
            Token::Slash => match next? {
                (by, unit) if unit.is_empty() && by != 0.0 => own.0 /= by,
                _ => return Err(wrong()),
            },
            Token::Sign(sign) => {
                let sign = if *sign == '-' { -1.0 } else { 1.0 };
                let (more, unit) = next?;
                parts.push(std::mem::replace(&mut own, (sign * more, unit)));
            }
            _ => return Err(wrong()),
        }
    }
    parts.push(own);
    let units = parts.iter().filter(|(own, _)| *own != 0.0);
    let mut units = units.map(|(_, unit)| unit);
    let unit = units.next().cloned().unwrap_or_default();
    if units.any(|other| *other != unit) {
        return Err("calc() cannot mix units".into());
    }
    Ok((parts.iter().map(|(own, _)| own).sum(), unit))
}

fn plain(token: &Token) -> Result<(f64, String), String> {
    match token {
        Token::Number(own, unit) => Ok((*own, unit.clone())),
        Token::Function(name, inner) if name == "calc" => sum(inner),
        _ => Err(format!("{} is not a number", told(token))),
    }
}

pub fn px(token: &Token) -> Result<f64, String> {
    match plain(token)? {
        (own, unit) if unit.is_empty() || unit == "px" => Ok(own),
        (own, unit) => Err(format!("{own}{unit} is not in px")),
    }
}

pub fn size(token: &Token) -> Result<Size, String> {
    match plain(token)? {
        (own, unit) if unit == "%" => Ok(Size::Part(own / 100.0)),
        (own, unit) if unit.is_empty() || unit == "px" => Ok(Size::Px(own)),
        (own, unit) => Err(format!("{own}{unit} is not in px or %")),
    }
}

pub fn part(token: &Token) -> Result<f64, String> {
    match plain(token)? {
        (own, unit) if unit == "%" => Ok(own / 100.0),
        (own, unit) if unit.is_empty() => Ok(own),
        (own, unit) => Err(format!("{own}{unit} is not a number or a percentage")),
    }
}

pub fn degrees(token: &Token) -> Result<f64, String> {
    let (own, unit) = plain(token)?;
    match unit.as_str() {
        "deg" => Ok(own),
        "turn" => Ok(own * 360.0),
        "rad" => Ok(own.to_degrees()),
        "grad" => Ok(own * 0.9),
        "" if own == 0.0 => Ok(own),
        _ => Err(format!("{own}{unit} is not an angle such as 45deg")),
    }
}

fn length(token: &Token) -> Option<Duration> {
    let Token::Number(own, unit) = token else {
        return None;
    };
    let seconds = match unit.as_str() {
        "s" => *own,
        "ms" => own / 1000.0,
        _ => return None,
    };
    Duration::try_from_secs_f64(seconds.clamp(0.0, 3600.0)).ok()
}

fn easing(token: &Token) -> Option<Easing> {
    match token {
        Token::Word(name) => {
            let css = match name.as_str() {
                "ease" => Some([0.25, 0.1, 0.25, 1.0]),
                "ease-in" => Some([0.42, 0.0, 1.0, 1.0]),
                "ease-out" => Some([0.0, 0.0, 0.58, 1.0]),
                "ease-in-out" => Some([0.42, 0.0, 0.58, 1.0]),
                _ => None,
            };
            let mut own = Curve::ALL.into_iter();
            css.map(Easing).or_else(|| {
                let own = own.find(|own| own.name() == name)?;
                Some(own.into())
            })
        }
        Token::Function(name, inner) if name == "cubic-bezier" => {
            let points = split(inner).into_iter().map(|one| match one {
                [Token::Number(own, unit)] if unit.is_empty() => Some(*own),
                _ => None,
            });
            let points: Vec<f64> = points.collect::<Option<_>>()?;
            let points: [f64; 4] = points.try_into().ok()?;
            let is_fine = [points[0], points[2]]
                .iter()
                .all(|own| (0.0..=1.0).contains(own));
            is_fine.then_some(Easing(points))
        }
        _ => None,
    }
}

pub fn timing(all: &[Token], usual: Easing) -> Result<(Option<Timing>, Vec<&Token>), String> {
    let (mut own, mut curve, mut rest) = (None, None, Vec::new());
    for token in all {
        if let Some(length) = length(token) {
            if own.is_some() {
                return Err("a delay is not possible".into());
            }
            own = Some(length);
        } else if let Some(easing) = easing(token) {
            curve = Some(easing);
        } else {
            rest.push(token);
        }
    }
    let easing = curve.unwrap_or(usual);
    let own = own.map(|length| Timing { length, easing });
    Ok((own, rest))
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn byte(part: f64) -> u8 {
    (part.clamp(0.0, 1.0) * 255.0).round() as u8
}

pub fn mix(one: Tint, other: Tint, part: f64) -> Tint {
    let share = |tint: Tint, by: f64| f64::from(tint[3]) / 255.0 * by;
    let (first, second) = (share(one, 1.0 - part), share(other, part));
    let whole = first + second;
    if whole <= 0.0 {
        return [other[0], other[1], other[2], 0];
    }
    let own = |at: usize| {
        let all = f64::from(one[at]) * first + f64::from(other[at]) * second;
        byte(all / whole / 255.0)
    };
    [own(0), own(1), own(2), byte(whole)]
}

pub fn faded([red, green, blue, alpha]: Tint, by: f64) -> Tint {
    [red, green, blue, byte(f64::from(alpha) / 255.0 * by)]
}

fn hash(text: &str) -> Option<Tint> {
    let digits: Vec<u8> = text
        .chars()
        .map(|digit| {
            digit
                .to_digit(16)
                .and_then(|digit| u8::try_from(digit).ok())
        })
        .collect::<Option<_>>()?;
    Some(match *digits.as_slice() {
        [r, g, b] => [r * 17, g * 17, b * 17, 255],
        [r, g, b, a] => [r * 17, g * 17, b * 17, a * 17],
        [a, b, c, d, e, f] => [a * 16 + b, c * 16 + d, e * 16 + f, 255],
        [a, b, c, d, e, f, g, h] => [a * 16 + b, c * 16 + d, e * 16 + f, g * 16 + h],
        _ => return None,
    })
}

fn named(name: &str) -> Option<Tint> {
    let mut all = NAMED.split_whitespace();
    while let (Some(known), Some(own)) = (all.next(), all.next()) {
        if known.eq_ignore_ascii_case(name) {
            return hash(own);
        }
    }
    None
}

fn from_hsl(hue: f64, strength: f64, light: f64) -> [f64; 3] {
    let own = |by: f64| {
        let at = (by + hue / 30.0).rem_euclid(12.0);
        let reach = strength * light.min(1.0 - light);
        light - reach * (at - 3.0).min(9.0 - at).clamp(-1.0, 1.0)
    };
    [own(0.0), own(8.0), own(4.0)]
}

fn channels(name: &str, inner: &[Token], own: Tint) -> Result<Tint, String> {
    let wrong = || format!("{name}() is like {name}(0 217 252 / 50%)");
    let (base, rest) = match inner {
        [Token::Word(from), colour, rest @ ..] if from == "from" => {
            (Some(tint(colour, own)?), rest)
        }
        _ => (None, inner),
    };
    let is_kept = |token: &&Token| !matches!(token, Token::Comma | Token::Slash);
    let all: Vec<&Token> = rest.iter().filter(is_kept).collect();
    let is_hue = name.starts_with("hsl");
    if is_hue && base.is_some() {
        return Err("hsl(from …) is not known: use rgb(from …)".into());
    }
    let one = |at: usize| -> Result<f64, String> {
        let token = *all.get(at).ok_or_else(wrong)?;
        if let (Some(base), Token::Word(word)) = (base, token) {
            let mut names = ["r", "g", "b", "alpha"].iter();
            let known = names.position(|known| known == word);
            return known
                .map(|known| f64::from(base[known]) / 255.0)
                .ok_or_else(wrong);
        }
        let (own, unit) = plain(token)?;
        match (unit.as_str(), at) {
            ("%", _) => Ok(own / 100.0),
            (_, 0) if is_hue => degrees(token).or(Ok(own)),
            ("", 3) => Ok(own),
            ("", _) if is_hue => Ok(own / 100.0),
            ("", _) => Ok(own / 255.0),
            _ => Err(wrong()),
        }
    };
    let cover = match all.len() {
        3 => base.map_or(1.0, |base| f64::from(base[3]) / 255.0),
        4 => one(3)?,
        _ => return Err(wrong()),
    };
    let first = [one(0)?, one(1)?, one(2)?];
    let [red, green, blue] = if is_hue {
        from_hsl(first[0], first[1].clamp(0.0, 1.0), first[2].clamp(0.0, 1.0))
    } else {
        first
    };
    Ok([byte(red), byte(green), byte(blue), byte(cover)])
}

fn mixture(inner: &[Token], own: Tint) -> Result<Tint, String> {
    let wrong = || "color-mix() is like color-mix(in srgb, red 40%, blue)".to_owned();
    let parts = split(inner);
    let [[Token::Word(word), Token::Word(space)], one, other] = *parts.as_slice() else {
        return Err(wrong());
    };
    if word != "in" || space != "srgb" {
        return Err("color-mix() works in srgb only".into());
    }
    let read = |all: &[Token]| -> Result<(Tint, Option<f64>), String> {
        match all {
            [colour] => Ok((tint(colour, own)?, None)),
            [colour, share] if part(share).is_ok() => Ok((tint(colour, own)?, Some(part(share)?))),
            [share, colour] => Ok((tint(colour, own)?, Some(part(share)?))),
            _ => Err(wrong()),
        }
    };
    let ((one, first), (other, second)) = (read(one)?, read(other)?);
    let (first, second) = match (first, second) {
        (None, None) => (0.5, 0.5),
        (Some(first), None) => (first, 1.0 - first),
        (None, Some(second)) => (1.0 - second, second),
        (Some(first), Some(second)) => (first, second),
    };
    let whole = first + second;
    if whole <= 0.0 {
        return Err(wrong());
    }
    Ok(faded(mix(one, other, second / whole), whole.min(1.0)))
}

pub fn tint(token: &Token, own: Tint) -> Result<Tint, String> {
    match token {
        Token::Hash(text) => hash(text).ok_or_else(|| format!("#{text} is not a colour")),
        Token::Word(name) if name.eq_ignore_ascii_case("transparent") => Ok(CLEAR),
        Token::Word(name) if name.eq_ignore_ascii_case("currentcolor") => Ok(own),
        Token::Word(name) => named(name).ok_or_else(|| format!("{name} is not a colour")),
        Token::Function(name, inner) => {
            let pair = || -> Result<(Tint, f64), String> {
                match split(inner).as_slice() {
                    [[colour], [by]] => Ok((tint(colour, own)?, part(by)?)),
                    _ => Err(format!("{name}() is like {name}(red, 0.5)")),
                }
            };
            match name.as_str() {
                "rgb" | "rgba" | "hsl" | "hsla" => channels(name, inner, own),
                "color-mix" => mixture(inner, own),
                "contrast-color" => match inner.as_slice() {
                    [colour] => {
                        let [red, green, blue, _] = tint(colour, own)?;
                        Ok(if is_light([red, green, blue]) {
                            DARK
                        } else {
                            LIGHT
                        })
                    }
                    _ => Err("contrast-color() is like contrast-color(red)".into()),
                },
                "alpha" => pair().map(|(colour, by)| faded(colour, by)),
                "shade" => pair().map(|(colour, by)| {
                    let to = if by > 1.0 { u8::MAX } else { 0 };
                    let part = if by > 1.0 { by - 1.0 } else { 1.0 - by };
                    mix(colour, [to, to, to, colour[3]], part.min(1.0))
                }),
                "lighter" | "darker" => match inner.as_slice() {
                    [colour] => {
                        let to = if name == "lighter" { u8::MAX } else { 0 };
                        let colour = tint(colour, own)?;
                        Ok(mix(colour, [to, to, to, colour[3]], 0.3))
                    }
                    _ => Err(format!("{name}() is like {name}(red)")),
                },
                "mix" => match split(inner).as_slice() {
                    [[one], [other], [by]] => {
                        Ok(mix(tint(one, own)?, tint(other, own)?, part(by)?))
                    }
                    _ => Err("mix() is like mix(red, blue, 0.5)".into()),
                },
                _ => Err(format!("{name}() is not a colour")),
            }
        }
        _ => Err(format!("{} is not a colour", told(token))),
    }
}

#[allow(clippy::cast_possible_truncation)]
fn along(token: &Token) -> Result<Along, String> {
    Ok(match size(token)? {
        Size::Part(own) => Along::Part((own * 10_000.0).round() as i32),
        Size::Px(own) => Along::Px((own * 64.0).round() as i32),
    })
}

#[allow(clippy::cast_possible_truncation)]
pub fn gradient(token: &Token, own: Tint) -> Result<Gradient, String> {
    let inner = match token {
        Token::Function(name, inner) if name == "linear-gradient" => inner,
        Token::Function(name, _) if name.ends_with("-gradient") => {
            return Err(format!("{name}() is not known: use linear-gradient()"));
        }
        _ => return Err(format!("{} is not a gradient", told(token))),
    };
    let mut parts = split(inner);
    let mut angle = 180.0;
    match parts.first() {
        Some([Token::Word(to), sides @ ..]) if to == "to" => {
            let sides: Vec<String> = sides.iter().map(told).collect();
            let sides: Vec<&str> = sides.iter().map(String::as_str).collect();
            angle = match *sides.as_slice() {
                ["top"] => 0.0,
                ["right"] => 90.0,
                ["bottom"] => 180.0,
                ["left"] => 270.0,
                ["top", "right"] | ["right", "top"] => 45.0,
                ["bottom", "right"] | ["right", "bottom"] => 135.0,
                ["bottom", "left"] | ["left", "bottom"] => 225.0,
                ["top", "left"] | ["left", "top"] => 315.0,
                _ => return Err(format!("to {} is not a side", sides.join(" "))),
            };
            parts.remove(0);
        }
        Some([token @ Token::Number(..)]) => {
            angle = degrees(token)?;
            parts.remove(0);
        }
        _ => {}
    }
    let mut stops = Vec::new();
    for one in parts {
        match one {
            [colour] => stops.push((tint(colour, own)?, None)),
            [colour, at] => stops.push((tint(colour, own)?, Some(along(at)?))),
            [colour, at, end] => {
                let colour = tint(colour, own)?;
                stops.push((colour, Some(along(at)?)));
                stops.push((colour, Some(along(end)?)));
            }
            _ => return Err("a stop is like red 20%".into()),
        }
    }
    if stops.len() < 2 {
        return Err("a gradient needs two colours".into());
    }
    Ok(Gradient {
        angle: (angle.rem_euclid(360.0) * 100.0).round() as i32,
        stops,
    })
}

impl Gradient {
    pub fn flat(colour: Tint) -> Self {
        Self {
            angle: 0,
            stops: vec![(colour, None), (colour, None)],
        }
    }

    pub fn radians(&self) -> f64 {
        (f64::from(self.angle) / 100.0 - 90.0).to_radians()
    }

    pub fn reach(&self, width: f64, height: f64) -> f64 {
        let angle = self.radians();
        (angle.cos().abs() * width + angle.sin().abs() * height).max(1.0)
    }

    pub fn has_px(&self) -> bool {
        let mut stops = self.stops.iter();
        stops.any(|(_, at)| matches!(at, Some(Along::Px(_))))
    }

    pub fn placed(&self, reach: f64) -> Vec<(Tint, f64)> {
        let last = self.stops.len() - 1;
        let mut places: Vec<Option<f64>> = self
            .stops
            .iter()
            .enumerate()
            .map(|(at, (_, place))| match place {
                Some(Along::Part(own)) => Some(f64::from(*own) / 10_000.0),
                Some(Along::Px(own)) => Some(f64::from(*own) / 64.0 / reach),
                None if at == 0 => Some(0.0),
                None if at == last => Some(1.0),
                None => None,
            })
            .collect();
        let mut most = f64::MIN;
        for place in places.iter_mut().flatten() {
            most = most.max(*place);
            *place = most;
        }
        let mut at = 1;
        while at < places.len() {
            if places[at].is_none() {
                let end = (at..places.len()).find(|at| places[*at].is_some());
                let end = end.unwrap_or(last);
                let from = places[at - 1].unwrap_or(0.0);
                let to = places[end].unwrap_or(1.0);
                let count = u32::try_from(end - at + 1).unwrap_or(1);
                for step in 1..count {
                    let part = f64::from(step) / f64::from(count);
                    places[at] = Some(from + (to - from) * part);
                    at += 1;
                }
            }
            at += 1;
        }
        let colours = self.stops.iter().map(|(colour, _)| *colour);
        colours
            .zip(places.into_iter().map(Option::unwrap_or_default))
            .collect()
    }

    pub fn has_room(&self) -> bool {
        self.stops.len() <= MOST_STOPS
    }

    pub fn mixed(&self, to: &Self, part: f64) -> Option<Self> {
        let fits = self.angle == to.angle
            && self.stops.len() == to.stops.len()
            && self
                .stops
                .iter()
                .map(|(_, at)| at)
                .eq(to.stops.iter().map(|(_, at)| at));
        let stops = self.stops.iter().zip(&to.stops);
        let stops = stops.map(|((one, at), (other, _))| (mix(*one, *other, part), *at));
        fits.then(|| Self {
            angle: to.angle,
            stops: stops.collect(),
        })
    }
}

pub fn at_stops(stops: &[(Tint, f64)], place: f64) -> Tint {
    let next = stops.partition_point(|(_, own)| *own <= place);
    match (next.checked_sub(1).map(|at| stops[at]), stops.get(next)) {
        (Some((one, from)), Some((other, to))) => mix(one, *other, (place - from) / (to - from)),
        (Some((one, _)), None) => one,
        (None, Some((other, _))) => *other,
        (None, None) => CLEAR,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written([red, green, blue, alpha]: Tint) -> String {
        let own = format!("#{red:02x}{green:02x}{blue:02x}");
        if alpha == u8::MAX {
            own
        } else {
            format!("{own}{alpha:02x}")
        }
    }

    fn colour(text: &str) -> Result<String, String> {
        let variables = Variables::from([
            ("--accent".into(), "#00d9fc".into()),
            ("--quiet".into(), "alpha(var(--accent), 50%)".into()),
            ("--ring".into(), "var(--ring)".into()),
        ]);
        let all = tokens(&filled(text, &variables)?)?;
        match all.as_slice() {
            [one] => tint(one, [1, 2, 3, 255]).map(written),
            _ => Err("several".into()),
        }
    }

    #[test]
    fn colours_are_read() {
        for (text, wanted) in [
            ("#fff", "#ffffff"),
            ("#12345678", "#12345678"),
            ("HotPink", "#ff69b4"),
            ("currentColor", "#010203"),
            ("rgb(255, 128, 0)", "#ff8000"),
            ("rgba(255, 128, 0, 0.5)", "#ff800080"),
            ("rgb(100% 0% 0% / 20%)", "#ff000033"),
            ("hsl(120 100% 25%)", "#008000"),
            ("hsla(240deg, 100%, 50%, .5)", "#0000ff80"),
            ("var(--accent)", "#00d9fc"),
            ("@accent", "#00d9fc"),
            ("var(--quiet)", "#00d9fc80"),
            ("var(--none, red)", "#ff0000"),
            ("color-mix(in srgb, #ff0000 25%, #0000ff)", "#4000bf"),
            (
                "color-mix(in srgb, var(--accent) 40%, transparent)",
                "#00d9fc66",
            ),
            ("rgb(from var(--accent) r g b / 50%)", "#00d9fc80"),
            ("contrast-color(white)", "#121212"),
            ("shade(#808080, 0.5)", "#404040"),
            ("mix(black, white, 0.5)", "#808080"),
        ] {
            assert_eq!(colour(text).as_deref(), Ok(wanted), "{text}");
        }
        for (text, word) in [
            ("#12", "#12 is not a colour"),
            ("pinkish", "pinkish is not a colour"),
            ("var(--none)", "--none is not set"),
            ("var(--ring)", "made from itself"),
            ("rgb(1 2)", "rgb() is like"),
            ("color-mix(in oklab, red, blue)", "srgb only"),
            ("rgb(1 2 3", ") is missing"),
            ("12px", "is not a colour"),
        ] {
            let error = colour(text).unwrap_err();
            assert!(error.contains(word), "{text}: {error}");
        }
    }

    #[test]
    fn numbers_can_be_calculated() {
        let own = |text: &str| px(&tokens(text).unwrap()[0]);
        assert_eq!(own("calc(2px * 3 + 1px)"), Ok(7.0));
        assert_eq!(own("calc(20px / 4 - calc(1px + 1px))"), Ok(3.0));
        assert_eq!(own("-3.5px"), Ok(-3.5));
        assert!(own("calc(2px + 3%)").is_err());
        assert!(own("2em").unwrap_err().contains("not in px"));
        assert_eq!(size(&tokens("50%").unwrap()[0]), Ok(Size::Part(0.5)));
        assert_eq!(degrees(&tokens("0.25turn").unwrap()[0]), Ok(90.0));
    }

    #[test]
    fn stops_without_a_place_are_spread() {
        let own = tokens("linear-gradient(to right, red, lime, blue 50%, white)").unwrap();
        let own = gradient(&own[0], CLEAR).unwrap();
        assert_eq!(own.angle, 9000);
        let places: Vec<f64> = own.placed(100.0).iter().map(|(_, at)| *at).collect();
        assert_eq!(places, [0.0, 0.25, 0.5, 1.0]);
        let stops = own.placed(100.0);
        assert_eq!(at_stops(&stops, 0.125), [128, 128, 0, 255]);
        assert_eq!(at_stops(&stops, 2.0), [255; 4]);
        let own = tokens("linear-gradient(red 10px, blue 10px 20px)").unwrap();
        let own = gradient(&own[0], CLEAR).unwrap();
        let places: Vec<f64> = own.placed(40.0).iter().map(|(_, at)| *at).collect();
        assert_eq!(places, [0.25, 0.25, 0.5]);
        assert_eq!(at_stops(&own.placed(40.0), 0.25), [0, 0, 255, 255]);
    }
}
