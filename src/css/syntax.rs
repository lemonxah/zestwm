use super::selectors::{Selector, read_selectors};
use std::fmt::{Display, Formatter};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    pub file: Arc<str>,
    pub line: usize,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub name: String,
    pub value: String,
    pub is_important: bool,
    pub origin: Origin,
}

#[derive(Clone, Debug)]
pub struct Block {
    pub selectors: Vec<Selector>,
    pub lines: Vec<Line>,
}

pub type Steps = Vec<(f64, Vec<Line>)>;

#[derive(Debug, Default)]
pub struct Text {
    pub blocks: Vec<Block>,
    pub frames: Vec<(String, Steps)>,
    pub imports: Vec<(String, Origin)>,
    pub mistakes: Vec<String>,
}

struct Reader<'a> {
    text: &'a str,
    at: usize,
    file: Arc<str>,
    starts: Vec<usize>,
    is_light: bool,
    found: Text,
}

impl Display for Origin {
    fn fmt(&self, out: &mut Formatter<'_>) -> std::fmt::Result {
        write!(out, "{}:{}", self.file, self.line)
    }
}

fn without_notes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut letters = text.chars().peekable();
    let mut quote = None;
    while let Some(letter) = letters.next() {
        if quote.is_none() && letter == '/' && letters.peek() == Some(&'*') {
            letters.next();
            out.push(' ');
            let mut before = ' ';
            for letter in letters.by_ref() {
                if letter == '\n' {
                    out.push('\n');
                }
                if before == '*' && letter == '/' {
                    break;
                }
                before = letter;
            }
            continue;
        }
        out.push(letter);
        match letter {
            '\\' => out.extend(letters.next()),
            '"' | '\'' if quote.is_none() => quote = Some(letter),
            '\n' => quote = None,
            _ if quote == Some(letter) => quote = None,
            _ => {}
        }
    }
    out
}

fn is_name(text: &str) -> bool {
    let is_fine = |letter: char| letter.is_alphanumeric() || matches!(letter, '-' | '_');
    !text.is_empty() && text.chars().all(is_fine)
}

fn unquoted(text: &str) -> &str {
    let text = text.trim();
    let inner = |quote: char| text.strip_prefix(quote)?.strip_suffix(quote);
    inner('"').or_else(|| inner('\'')).unwrap_or(text)
}

pub fn read(text: &str, file: &Arc<str>, is_light: bool) -> Text {
    let text = without_notes(text);
    let ends = text.match_indices('\n').map(|(at, _)| at + 1);
    let mut reader = Reader {
        at: 0,
        file: file.clone(),
        starts: std::iter::once(0).chain(ends).collect(),
        is_light,
        found: Text::default(),
        text: &text,
    };
    reader.items(None, None, false);
    reader.found
}

impl<'a> Reader<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    fn origin(&self, at: usize) -> Origin {
        Origin {
            file: self.file.clone(),
            line: self.starts.partition_point(|start| *start <= at),
        }
    }

    fn mistake(&mut self, at: usize, text: &str) {
        let origin = self.origin(at);
        self.found.mistakes.push(format!("{origin}: {text}"));
    }

    fn skip(&mut self) {
        let is_blank = |letter: char| letter.is_whitespace() || letter == ';';
        self.at = self.text.len() - self.rest().trim_start_matches(is_blank).len();
    }

    fn chunk(&mut self) -> (&'a str, Option<char>) {
        let rest = self.rest();
        let (mut depth, mut quote) = (0_u32, None);
        let mut letters = rest.char_indices();
        while let Some((at, letter)) = letters.next() {
            match letter {
                '\\' => {
                    letters.next();
                }
                '\n' => quote = None,
                _ if quote == Some(letter) => quote = None,
                _ if quote.is_some() => {}
                '"' | '\'' => quote = Some(letter),
                '(' | '[' => depth += 1,
                ')' | ']' => depth = depth.saturating_sub(1),
                '{' | '}' => {
                    self.at += at;
                    return (&rest[..at], Some(letter));
                }
                ';' if depth == 0 => {
                    self.at += at;
                    return (&rest[..at], Some(letter));
                }
                _ => {}
            }
        }
        self.at = self.text.len();
        (rest, None)
    }

    fn skip_block(&mut self) {
        let mut depth = 1_u32;
        while depth > 0 {
            let (_, end) = self.chunk();
            match end {
                Some('{') => depth += 1,
                Some('}') => depth -= 1,
                Some(_) => {}
                None => return,
            }
            self.at += 1;
        }
    }

    fn items(&mut self, parents: Option<&[Selector]>, own: Option<usize>, is_inside: bool) {
        loop {
            self.skip();
            let start = self.at;
            match self.rest().chars().next() {
                None if is_inside => return self.mistake(start, "a } is missing at the end"),
                None => return,
                Some('}') => {
                    self.at += 1;
                    if is_inside {
                        return;
                    }
                    self.mistake(start, "this } has no {");
                }
                Some('@') => self.special(parents, own),
                Some(_) => {
                    let (text, end) = self.chunk();
                    if end == Some('{') {
                        self.at += 1;
                        self.rule(text, start, parents);
                    } else {
                        self.line(text, start, own);
                    }
                }
            }
        }
    }

    fn rule(&mut self, text: &str, start: usize, parents: Option<&[Selector]>) {
        match read_selectors(text, parents) {
            Ok(selectors) => {
                let own = self.found.blocks.len();
                self.found.blocks.push(Block {
                    selectors: selectors.clone(),
                    lines: Vec::new(),
                });
                self.items(Some(&selectors), Some(own), true);
            }
            Err(error) => {
                self.mistake(start, &error);
                self.skip_block();
            }
        }
    }

    fn read_line(&mut self, text: &str, start: usize) -> Option<Line> {
        let text = text.trim();
        let Some((name, value)) = text.split_once(':') else {
            self.mistake(start, &format!("\"{text}\" is not like name: value;"));
            return None;
        };
        let name = name.trim();
        if !is_name(name) {
            self.mistake(start, &format!("\"{name}\" is not the name of a property"));
            return None;
        }
        let value = value.trim();
        let plain = value
            .strip_suffix("important")
            .and_then(|value| value.trim_end().strip_suffix('!'));
        Some(Line {
            name: if name.starts_with("--") {
                name.to_owned()
            } else {
                name.to_ascii_lowercase()
            },
            value: plain.unwrap_or(value).trim().to_owned(),
            is_important: plain.is_some(),
            origin: self.origin(start),
        })
    }

    fn line(&mut self, text: &str, start: usize, own: Option<usize>) {
        let Some(line) = self.read_line(text, start) else {
            return;
        };
        match own {
            Some(own) => self.found.blocks[own].lines.push(line),
            None => self.mistake(start, &format!("{} is outside of a rule", line.name)),
        }
    }

    fn special(&mut self, parents: Option<&[Selector]>, own: Option<usize>) {
        let start = self.at;
        let (text, end) = self.chunk();
        let has_block = end == Some('{');
        if has_block {
            self.at += 1;
        }
        let text = text[1..].trim();
        let (name, rest) =
            text.split_at(text.find([' ', '\n', '\t', '(', '"']).unwrap_or(text.len()));
        let rest = rest.trim();
        match (name, has_block) {
            ("charset", false) => {}
            ("import", false) if parents.is_none() => {
                let inner = rest
                    .strip_prefix("url(")
                    .and_then(|rest| rest.strip_suffix(')'));
                let file = unquoted(inner.unwrap_or(rest)).to_owned();
                let origin = self.origin(start);
                self.found.imports.push((file, origin));
            }
            ("define-color", false) => {
                let (name, value) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
                if !is_name(name) || value.is_empty() {
                    return self.mistake(start, "this is not like @define-color name colour;");
                }
                let selectors = read_selectors(":root", None).unwrap_or_default();
                let line = Line {
                    name: format!("--{name}"),
                    value: value.trim().to_owned(),
                    is_important: false,
                    origin: self.origin(start),
                };
                let lines = vec![line];
                self.found.blocks.push(Block { selectors, lines });
            }
            ("media", true) => match self.fits(rest) {
                Some(true) => self.items(parents, own, true),
                Some(false) => self.skip_block(),
                None => {
                    self.mistake(
                        start,
                        "only @media (prefers-color-scheme: dark) and light are known",
                    );
                    self.skip_block();
                }
            },
            ("keyframes", true) if is_name(rest) => self.frames(rest.to_owned()),
            (_, true) => {
                self.mistake(start, &format!("@{name} is not known"));
                self.skip_block();
            }
            (_, false) => self.mistake(start, &format!("@{name} is not known here")),
        }
    }

    fn fits(&self, wanted: &str) -> Option<bool> {
        let inner = wanted.strip_prefix('(')?.strip_suffix(')')?;
        let (name, value) = inner.split_once(':')?;
        match (name.trim(), value.trim()) {
            ("prefers-color-scheme", "light") => Some(self.is_light),
            ("prefers-color-scheme", "dark") => Some(!self.is_light),
            _ => None,
        }
    }

    fn frames(&mut self, name: String) {
        let mut steps = Steps::new();
        loop {
            self.skip();
            let start = self.at;
            let (text, end) = self.chunk();
            match end {
                None => return self.mistake(start, "a } is missing at the end"),
                Some('}') => {
                    self.at += 1;
                    break;
                }
                Some('{') => self.at += 1,
                Some(_) => {
                    self.mistake(start, "a step is like 50% { … }");
                    continue;
                }
            }
            let places: Option<Vec<f64>> = text.split(',').map(step).collect();
            let mut lines = Vec::new();
            loop {
                self.skip();
                let start = self.at;
                let (text, end) = self.chunk();
                if !text.trim().is_empty() {
                    lines.extend(self.read_line(text, start));
                }
                match end {
                    None => return self.mistake(start, "a } is missing at the end"),
                    Some('}') => break,
                    Some(_) => {}
                }
            }
            self.at += 1;
            match places {
                Some(places) => steps.extend(places.into_iter().map(|at| (at, lines.clone()))),
                None => self.mistake(
                    start,
                    &format!("\"{}\" is not from, to or a percentage", text.trim()),
                ),
            }
        }
        steps.sort_by(|one, other| one.0.total_cmp(&other.0));
        self.found.frames.push((name, steps));
    }
}

fn step(text: &str) -> Option<f64> {
    match text.trim() {
        "from" => Some(0.0),
        "to" => Some(1.0),
        text => {
            let part: f64 = text.strip_suffix('%')?.trim().parse().ok()?;
            (0.0..=100.0).contains(&part).then_some(part / 100.0)
        }
    }
}
