use std::iter::successors;

macro_rules! words {
    ($kind:ident: $($one:ident $name:literal),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $kind {
            $($one),+
        }

        impl $kind {
            pub const ALL: &[(Self, &'static str)] = &[$((Self::$one, $name)),+];

            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$one => $name),+
                }
            }

            fn named(name: &str) -> Option<Self> {
                let mut all = Self::ALL.iter();
                all.find(|(_, known)| *known == name).map(|(own, _)| *own)
            }
        }
    };
}

words!(Kind:
    Desktop "desktop",
    Monitor "monitor",
    Workspace "workspace",
    Window "window",
    Titlebar "titlebar",
    Buttons "buttons",
    Button "button",
    Spacer "spacer",
    Tab "tab",
    Icon "icon",
    Title "title",
    Mark "mark",
    Panel "panel",
);

words!(Mood:
    Focus "focus",
    Hover "hover",
    Active "active",
    Selected "selected",
    Maximised "maximised",
    Fullscreen "fullscreen",
    Floating "floating",
    Tiled "tiled",
    Tabbed "tabbed",
    Stacked "stacked",
    Dragged "dragged",
    Opening "opening",
    Closing "closing",
);

const ATTRIBUTES: [&str; 4] = ["app", "title", "name", "number"];
const ALIASES: [(&str, Mood); 4] = [
    ("maximized", Mood::Maximised),
    ("checked", Mood::Selected),
    ("focus-within", Mood::Focus),
    ("focus-visible", Mood::Focus),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Join {
    Inside,
    Child,
    Next,
    After,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Test {
    There,
    Same,
    Starts,
    Ends,
    Holds,
    Word,
    Dashed,
}

#[derive(Clone, Debug, PartialEq)]
enum Simple {
    Any,
    Root,
    Kind(Kind),
    Class(String),
    Mood(Mood),
    Attribute {
        name: String,
        test: Test,
        value: String,
        is_loose: bool,
    },
    Nth {
        every: i64,
        first: i64,
        is_from_end: bool,
    },
    Not(Vec<Selector>),
    Is(Vec<Selector>),
    Where(Vec<Selector>),
    Has(Vec<Selector>),
}

pub type Weight = (usize, usize);

#[derive(Clone, Debug, PartialEq)]
pub struct Selector {
    parts: Vec<(Join, Vec<Simple>)>,
}

#[derive(Clone, Debug, Default)]
pub struct Tree(Vec<Node>);

#[derive(Clone, Debug)]
pub struct Node {
    pub kind: Kind,
    pub classes: Vec<String>,
    pub moods: Vec<Mood>,
    pub attributes: Vec<(&'static str, String)>,
    parent: Option<usize>,
}

impl Node {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            classes: Vec::new(),
            moods: Vec::new(),
            attributes: Vec::new(),
            parent: None,
        }
    }

    pub fn class(mut self, name: &str, is_set: bool) -> Self {
        if is_set {
            self.classes.push(name.to_owned());
        }
        self
    }

    pub fn mood(mut self, mood: Mood, is_set: bool) -> Self {
        if is_set {
            self.moods.push(mood);
        }
        self
    }

    pub fn attribute(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.attributes.push((name, value.into()));
        self
    }
}

struct Cursor<'a> {
    text: &'a str,
    at: usize,
}

pub fn read_selectors(text: &str, parents: Option<&[Selector]>) -> Result<Vec<Selector>, String> {
    let mut cursor = Cursor { text, at: 0 };
    let all = cursor.list(parents, false)?;
    match cursor.peek() {
        None => Ok(all),
        Some(letter) => Err(format!("{letter} is not expected in \"{}\"", text.trim())),
    }
}

impl Cursor<'_> {
    fn peek(&self) -> Option<char> {
        self.text[self.at..].chars().next()
    }

    fn take(&mut self, wanted: char) -> bool {
        let is_there = self.peek() == Some(wanted);
        if is_there {
            self.at += wanted.len_utf8();
        }
        is_there
    }

    fn skip(&mut self) -> bool {
        let rest = &self.text[self.at..];
        let blank = rest.len() - rest.trim_start().len();
        self.at += blank;
        blank > 0
    }

    fn name(&mut self) -> Result<String, String> {
        let mut name = String::new();
        while let Some(letter) = self.peek() {
            if letter == '\\' {
                self.at += 1;
                let Some(next) = self.peek() else { break };
                name.push(next);
                self.at += next.len_utf8();
            } else if letter.is_alphanumeric() || matches!(letter, '-' | '_') {
                name.push(letter);
                self.at += letter.len_utf8();
            } else {
                break;
            }
        }
        if name.is_empty() {
            return Err(format!("a name is missing in \"{}\"", self.text.trim()));
        }
        Ok(name)
    }

    fn list(
        &mut self,
        parents: Option<&[Selector]>,
        is_inside: bool,
    ) -> Result<Vec<Selector>, String> {
        let mut all = Vec::new();
        loop {
            all.push(self.selector(parents, is_inside)?);
            self.skip();
            if !self.take(',') {
                return Ok(all);
            }
        }
    }

    fn join(&mut self) -> Option<Join> {
        let has_blank = self.skip();
        let found = match self.peek() {
            Some('>') => Join::Child,
            Some('+') => Join::Next,
            Some('~') => Join::After,
            Some(',' | ')') | None => return None,
            Some(_) => return has_blank.then_some(Join::Inside),
        };
        self.at += 1;
        self.skip();
        Some(found)
    }

    fn selector(
        &mut self,
        parents: Option<&[Selector]>,
        is_inside: bool,
    ) -> Result<Selector, String> {
        self.skip();
        let first = match self.peek() {
            Some('>' | '+' | '~') if parents.is_some() || is_inside => self.join(),
            _ => None,
        };
        let has_join = first.is_some();
        let mut join = first.unwrap_or(Join::Inside);
        let (mut parts, mut has_parent) = (Vec::new(), false);
        loop {
            let (simples, is_with_parent) = self.compound(parents)?;
            has_parent |= is_with_parent;
            parts.push((join, simples));
            match self.join() {
                Some(next) => join = next,
                None => break,
            }
        }
        if let Some(parents) = parents.filter(|_| !is_inside && (!has_parent || has_join)) {
            parts.insert(0, (Join::Inside, vec![Simple::Is(parents.to_vec())]));
        }
        Ok(Selector { parts })
    }

    fn compound(&mut self, parents: Option<&[Selector]>) -> Result<(Vec<Simple>, bool), String> {
        let (mut all, mut has_parent) = (Vec::new(), false);
        while let Some(letter) = self.peek() {
            match letter {
                '*' => {
                    self.at += 1;
                    all.push(Simple::Any);
                }
                '&' => {
                    self.at += 1;
                    let Some(parents) = parents else {
                        return Err("& is outside of a rule".into());
                    };
                    has_parent = true;
                    all.push(Simple::Is(parents.to_vec()));
                }
                '.' => {
                    self.at += 1;
                    all.push(Simple::Class(self.name()?));
                }
                '#' => {
                    self.at += 1;
                    let name = self.name()?;
                    return Err(format!("#{name} is not known: use [name=\"{name}\"]"));
                }
                '[' => {
                    self.at += 1;
                    all.push(self.attribute()?);
                }
                ':' => {
                    self.at += 1;
                    all.push(self.state(parents)?);
                }
                _ if letter.is_alphabetic() && all.is_empty() => {
                    let name = self.name()?;
                    let kind = Kind::named(&name.to_ascii_lowercase());
                    let kind = kind.ok_or_else(|| {
                        let known: Vec<&str> = Kind::ALL.iter().map(|(_, name)| *name).collect();
                        format!("{name} is not known. There are {}", known.join(", "))
                    })?;
                    all.push(Simple::Kind(kind));
                }
                _ => break,
            }
        }
        if all.is_empty() {
            return Err(format!("\"{}\" is not a selector", self.text.trim()));
        }
        Ok((all, has_parent))
    }

    fn attribute(&mut self) -> Result<Simple, String> {
        self.skip();
        let name = self.name()?.to_ascii_lowercase();
        if !ATTRIBUTES.contains(&name.as_str()) {
            let known = ATTRIBUTES.join(", ");
            return Err(format!("[{name}] is not known. There are {known}"));
        }
        self.skip();
        let test = match self.peek() {
            Some(']') => Test::There,
            Some('=') => Test::Same,
            Some('^') => Test::Starts,
            Some('$') => Test::Ends,
            Some('*') => Test::Holds,
            Some('~') => Test::Word,
            Some('|') => Test::Dashed,
            _ => return Err(format!("[{name}] needs an = or a ]")),
        };
        self.at += 1;
        if test == Test::There {
            let value = String::new();
            let is_loose = false;
            return Ok(Simple::Attribute {
                name,
                test,
                value,
                is_loose,
            });
        }
        if test != Test::Same && !self.take('=') {
            return Err(format!("[{name}] needs an ="));
        }
        self.skip();
        let quote = self.peek().filter(|letter| matches!(letter, '"' | '\''));
        let value = if let Some(quote) = quote {
            self.at += 1;
            let mut value = String::new();
            loop {
                let Some(letter) = self.peek() else {
                    return Err(format!("a {quote} is missing in [{name}]"));
                };
                self.at += letter.len_utf8();
                if letter == quote {
                    break value;
                }
                let letter = if letter == '\\' {
                    let next = self.peek().unwrap_or(letter);
                    self.at += next.len_utf8();
                    next
                } else {
                    letter
                };
                value.push(letter);
            }
        } else {
            self.name()?
        };
        self.skip();
        let is_loose = self.take('i') || self.take('I');
        self.skip();
        if !self.take(']') {
            return Err(format!("a ] is missing after [{name}"));
        }
        Ok(Simple::Attribute {
            name,
            test,
            value,
            is_loose,
        })
    }

    fn state(&mut self, parents: Option<&[Selector]>) -> Result<Simple, String> {
        if self.take(':') {
            let name = self.name()?;
            return Err(format!("::{name} is not known"));
        }
        let name = self.name()?.to_ascii_lowercase();
        let nth = |every: i64, first: i64, is_from_end: bool| Simple::Nth {
            every,
            first,
            is_from_end,
        };
        let has_inner = self.take('(');
        let found = match (name.as_str(), has_inner) {
            ("root", false) => Simple::Root,
            ("first-child" | "first-of-type", false) => nth(0, 1, false),
            ("last-child" | "last-of-type", false) => nth(0, 1, true),
            ("only-child" | "only-of-type", false) => {
                let one = |is_from_end| vec![(Join::Inside, vec![nth(0, 1, is_from_end)])];
                let both = [false, true].map(|end| Simple::Is(vec![Selector { parts: one(end) }]));
                let parts = vec![(Join::Inside, both.to_vec())];
                Simple::Is(vec![Selector { parts }])
            }
            ("nth-child" | "nth-of-type" | "nth-last-child" | "nth-last-of-type", true) => {
                let rest = &self.text[self.at..];
                let end = rest.find(')').ok_or("a ) is missing")?;
                let (every, first) = counted(&rest[..end])
                    .ok_or_else(|| format!("{} is not like 2, odd or 2n+1", &rest[..end]))?;
                self.at += end;
                nth(every, first, name.starts_with("nth-last"))
            }
            ("not", true) => Simple::Not(self.list(parents, true)?),
            ("is" | "matches", true) => Simple::Is(self.list(parents, true)?),
            ("where", true) => Simple::Where(self.list(parents, true)?),
            ("has", true) => Simple::Has(self.list(parents, true)?),
            (name, false) => {
                let mut aliases = ALIASES.iter();
                let alias = aliases.find(|(known, _)| *known == name);
                let mood = Mood::named(name).or(alias.map(|(_, mood)| *mood));
                let mood = mood.ok_or_else(|| {
                    let known: Vec<&str> = Mood::ALL.iter().map(|(_, name)| *name).collect();
                    format!(":{name} is not known. There are {}", known.join(", "))
                })?;
                Simple::Mood(mood)
            }
            (name, true) => return Err(format!(":{name}() is not known")),
        };
        if has_inner {
            self.skip();
            if !self.take(')') {
                return Err(format!("a ) is missing after :{name}("));
            }
        }
        Ok(found)
    }
}

fn counted(text: &str) -> Option<(i64, i64)> {
    let text: String = text
        .chars()
        .filter(|letter| !letter.is_whitespace())
        .collect();
    match text.as_str() {
        "odd" => return Some((2, 1)),
        "even" => return Some((2, 0)),
        _ => {}
    }
    let Some((every, first)) = text.split_once('n') else {
        return Some((0, text.parse().ok()?));
    };
    let every = match every {
        "" | "+" => 1,
        "-" => -1,
        every => every.parse().ok()?,
    };
    let first = if first.is_empty() {
        0
    } else {
        first.parse().ok()?
    };
    Some((every, first))
}

impl Selector {
    pub fn weight(&self) -> Weight {
        let heaviest = |all: &[Self]| all.iter().map(Self::weight).max().unwrap_or_default();
        let simples = self.parts.iter().flat_map(|(_, simples)| simples);
        simples.fold((0, 0), |(classes, kinds), simple| {
            let (more, other) = match simple {
                Simple::Any | Simple::Where(_) => (0, 0),
                Simple::Kind(_) => (0, 1),
                Simple::Not(all) | Simple::Is(all) | Simple::Has(all) => heaviest(all),
                _ => (1, 0),
            };
            (classes + more, kinds + other)
        })
    }

    pub fn subject(&self) -> Option<Kind> {
        let (_, simples) = self.parts.last()?;
        simples.iter().find_map(|simple| match simple {
            Simple::Kind(kind) => Some(*kind),
            Simple::Root => Some(Kind::Desktop),
            Simple::Is(all) => {
                let first = all.first()?.subject()?;
                let is_same = |one: &Self| one.subject() == Some(first);
                all.iter().all(is_same).then_some(first)
            }
            _ => None,
        })
    }
}

impl Tree {
    pub fn add(&mut self, mut node: Node, parent: Option<usize>) -> usize {
        node.parent = parent;
        self.0.push(node);
        self.0.len() - 1
    }

    pub fn node(&self, at: usize) -> &Node {
        &self.0[at]
    }

    pub fn node_mut(&mut self, at: usize) -> &mut Node {
        &mut self.0[at]
    }

    pub fn count(&self) -> usize {
        self.0.len()
    }

    pub fn path(&self, at: usize) -> Vec<usize> {
        let mut path: Vec<usize> = std::iter::once(at).chain(self.parents(at)).collect();
        path.reverse();
        path
    }

    fn parents(&self, at: usize) -> impl Iterator<Item = usize> {
        successors(self.0[at].parent, |at| self.0[*at].parent)
    }

    fn beside(&self, at: usize) -> impl DoubleEndedIterator<Item = usize> {
        let parent = self.0[at].parent;
        (0..self.0.len()).filter(move |other| self.0[*other].parent == parent)
    }

    pub fn depth(&self, at: usize) -> usize {
        self.parents(at).count()
    }

    pub fn fits(&self, selector: &Selector, at: usize) -> bool {
        self.fits_parts(&selector.parts, at)
    }

    fn fits_parts(&self, parts: &[(Join, Vec<Simple>)], at: usize) -> bool {
        let Some(((join, simples), before)) = parts.split_last() else {
            return true;
        };
        if !simples.iter().all(|simple| self.is(simple, at)) {
            return false;
        }
        if before.is_empty() {
            return true;
        }
        match join {
            Join::Inside => self.parents(at).any(|at| self.fits_parts(before, at)),
            Join::Child => {
                let mut parents = self.parents(at);
                parents.next().is_some_and(|at| self.fits_parts(before, at))
            }
            Join::Next => {
                let last = self.beside(at).rfind(|other| *other < at);
                last.is_some_and(|at| self.fits_parts(before, at))
            }
            Join::After => {
                let mut others = self.beside(at).filter(|other| *other < at);
                others.any(|at| self.fits_parts(before, at))
            }
        }
    }

    fn holds(&self, selector: &Selector, at: usize) -> bool {
        let is_child = matches!(selector.parts.as_slice(), [(Join::Child, _)]);
        (0..self.0.len()).any(|other| {
            let is_inside = if is_child {
                self.0[other].parent == Some(at)
            } else {
                self.parents(other).any(|parent| parent == at)
            };
            is_inside && self.fits(selector, other)
        })
    }

    fn is(&self, simple: &Simple, at: usize) -> bool {
        let node = &self.0[at];
        match simple {
            Simple::Any => true,
            Simple::Root => node.parent.is_none(),
            Simple::Kind(kind) => node.kind == *kind,
            Simple::Class(name) => node.classes.contains(name),
            Simple::Mood(mood) => node.moods.contains(mood),
            Simple::Attribute {
                name,
                test,
                value,
                is_loose,
            } => {
                let mut all = node.attributes.iter();
                let own = all.find(|(known, _)| known == name);
                own.is_some_and(|(_, own)| {
                    if *is_loose {
                        test.fits(&own.to_lowercase(), &value.to_lowercase())
                    } else {
                        test.fits(own, value)
                    }
                })
            }
            Simple::Nth {
                every,
                first,
                is_from_end,
            } => {
                let alike = |other: &usize| self.0[*other].kind == node.kind;
                let before = self.beside(at).filter(alike).filter(|other| {
                    if *is_from_end {
                        *other > at
                    } else {
                        *other < at
                    }
                });
                let own = i64::try_from(before.count()).unwrap_or(0) + 1 - first;
                if *every == 0 {
                    own == 0
                } else {
                    own % every == 0 && own / every >= 0
                }
            }
            Simple::Not(all) => !all.iter().any(|one| self.fits(one, at)),
            Simple::Is(all) | Simple::Where(all) => all.iter().any(|one| self.fits(one, at)),
            Simple::Has(all) => all.iter().any(|one| self.holds(one, at)),
        }
    }

    pub fn written(&self, at: usize) -> String {
        let node = &self.0[at];
        let mut text = node.kind.name().to_owned();
        for class in &node.classes {
            text += &format!(".{class}");
        }
        for (name, value) in &node.attributes {
            let value = value.replace('\\', "\\\\").replace('"', "\\\"");
            text += &format!("[{name}=\"{value}\"]");
        }
        for mood in &node.moods {
            text += &format!(":{}", mood.name());
        }
        text
    }
}

impl Test {
    fn fits(self, own: &str, value: &str) -> bool {
        match self {
            Self::There => true,
            Self::Same => own == value,
            Self::Starts => !value.is_empty() && own.starts_with(value),
            Self::Ends => !value.is_empty() && own.ends_with(value),
            Self::Holds => !value.is_empty() && own.contains(value),
            Self::Word => own.split_whitespace().any(|word| word == value),
            Self::Dashed => own
                .strip_prefix(value)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('-')),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> Tree {
        let mut tree = Tree::default();
        let desktop = tree.add(Node::new(Kind::Desktop), None);
        let window = Node::new(Kind::Window)
            .attribute("app", "Firefox")
            .attribute("title", "Mozilla Firefox")
            .mood(Mood::Focus, true);
        let window = tree.add(window, Some(desktop));
        let bar = tree.add(Node::new(Kind::Titlebar).class("tabs", true), Some(window));
        for at in 0..3 {
            let tab = Node::new(Kind::Tab).mood(Mood::Selected, at == 1);
            let tab = tree.add(tab, Some(bar));
            tree.add(Node::new(Kind::Title), Some(tab));
        }
        let button = Node::new(Kind::Button)
            .class("close", true)
            .mood(Mood::Hover, true);
        tree.add(button, Some(bar));
        tree
    }

    fn found(text: &str) -> Vec<usize> {
        let all = read_selectors(text, None).unwrap();
        let tree = tree();
        let fits = |at: &usize| all.iter().any(|one| tree.fits(one, *at));
        (0..tree.count()).filter(fits).collect()
    }

    #[test]
    fn selectors_find_their_elements() {
        for (text, wanted) in [
            ("*", vec![0, 1, 2, 3, 4, 5, 6, 7, 8, 9]),
            (":root", vec![0]),
            ("window:focus > titlebar.tabs tab", vec![3, 5, 7]),
            ("window title", vec![4, 6, 8]),
            ("titlebar > title", vec![]),
            ("tab:selected, button", vec![5, 9]),
            ("tab:selected + tab", vec![7]),
            ("tab ~ tab", vec![5, 7]),
            ("tab:not(:selected)", vec![3, 7]),
            ("tab:first-child title", vec![4]),
            ("tab:last-of-type", vec![7]),
            ("tab:nth-child(odd)", vec![3, 7]),
            ("tab:nth-child(-n+2)", vec![3, 5]),
            ("tab:only-child", vec![]),
            ("button:only-child", vec![9]),
            ("[app=firefox]", vec![]),
            ("[app=firefox i]", vec![1]),
            ("window[app^=\"Fire\"][title$='fox']", vec![1]),
            ("window[title*=\"illa F\"]", vec![1]),
            ("window[title~=Mozilla]", vec![1]),
            ("titlebar:has(button:hover)", vec![2]),
            ("titlebar:has(> title)", vec![]),
            ("window:has(button.aside)", vec![]),
            (":is(tab, button):where(:selected, .close)", vec![5, 9]),
        ] {
            assert_eq!(found(text), wanted, "{text}");
        }
    }

    #[test]
    fn rules_inside_rules_belong_to_the_outer_one() {
        let outer = read_selectors("window:focus, panel", None).unwrap();
        let tree = tree();
        for (text, wanted) in [
            ("tab", vec![3, 5, 7]),
            ("> tab", vec![]),
            ("> titlebar", vec![2]),
            ("&[app=Firefox]", vec![1]),
            ("&:not(:focus) tab", vec![]),
        ] {
            let all = read_selectors(text, Some(&outer)).unwrap();
            let fits = |at: &usize| all.iter().any(|one| tree.fits(one, *at));
            let found: Vec<usize> = (0..tree.count()).filter(fits).collect();
            assert_eq!(found, wanted, "{text}");
        }
    }

    #[test]
    fn heavier_selectors_win() {
        let weight = |text: &str| read_selectors(text, None).unwrap()[0].weight();
        assert_eq!(weight("window titlebar"), (0, 2));
        assert_eq!(weight("window:focus button.close:hover"), (3, 2));
        assert_eq!(weight("*:not(button.close):where(:hover)"), (1, 1));
        let subject = |text: &str| read_selectors(text, None).unwrap()[0].subject();
        assert_eq!(subject("window > :is(tab, tab.x)"), Some(Kind::Tab));
        assert_eq!(subject("window .close"), None);
    }

    #[test]
    fn wrong_selectors_are_told() {
        for (text, word) in [
            ("windows", "windows is not known"),
            ("window:focussed", ":focussed is not known"),
            ("window[class=x]", "[class] is not known"),
            ("#kitty", "[name=\"kitty\"]"),
            ("window::before", "::before"),
            ("window >", "is not a selector"),
            ("tab:nth-child(x)", "odd"),
            ("tab:not(:hover", ") is missing"),
            ("& tab", "outside of a rule"),
            ("", "is not a selector"),
        ] {
            let error = read_selectors(text, None).unwrap_err();
            assert!(error.contains(word), "{text}: {error}");
        }
    }
}
