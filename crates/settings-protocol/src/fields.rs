use crate::{
    Button, Choice, Field, Free, Group, Health, Input, Item, Kind, Live, Monitor, Page, Sets, Step,
    Tab, Typed, When,
};
use serde_json::Value;
use std::path::PathBuf;

impl Choice {
    pub fn note(mut self, note: &str) -> Self {
        self.note = Some(note.into());
        self
    }

    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            ..Self::default()
        }
    }

    pub fn sign(mut self, sign: &str) -> Self {
        self.sign = Some(sign.into());
        self
    }

    pub fn group(mut self, group: impl Into<String>) -> Self {
        self.group = Some(group.into());
        self
    }

    pub fn picture(mut self, picture: Option<PathBuf>) -> Self {
        self.picture = picture;
        self
    }

    pub fn list(pairs: &[(&str, &str)]) -> Vec<Self> {
        pairs
            .iter()
            .map(|(value, label)| Self::new(*value, *label))
            .collect()
    }
}

impl Button {
    pub fn new(id: impl Into<String>, label: &str) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            ..Self::default()
        }
    }

    pub fn or(mut self, label: &str) -> Self {
        self.other = Some(label.into());
        self
    }

    pub fn only_if(mut self, is_ready: bool) -> Self {
        self.disabled = !is_ready;
        self
    }

    pub fn opens(mut self, item: impl Into<String>) -> Self {
        self.opens = Some(item.into());
        self
    }

    pub fn sends(mut self) -> Self {
        self.sends = true;
        self
    }

    pub fn undoes(mut self) -> Self {
        self.undoes = true;
        self
    }

    pub fn closes(mut self) -> Self {
        self.closes = true;
        self
    }

    pub fn sets(mut self, field: &str, value: &str) -> Self {
        self.sets = Some(Sets {
            id: field.into(),
            value: value.into(),
        });
        self
    }
}

impl Input {
    pub fn hint(mut self, hint: &str) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn tall(mut self) -> Self {
        self.tall = true;
        self
    }

    pub fn keys(mut self) -> Self {
        self.keys = true;
        self
    }

    pub fn new(id: &str, label: &str, kind: Typed) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            kind,
            ..Self::default()
        }
    }

    pub fn least(mut self, least: usize) -> Self {
        self.least = least;
        self
    }

    pub fn value(mut self, value: &str) -> Self {
        self.value = value.into();
        self
    }

    pub fn help(mut self, help: &str) -> Self {
        self.help = Some(help.into());
        self
    }

    pub fn when(mut self, id: &str, values: &[&str]) -> Self {
        self.when = Some(When::new(id, values));
        self
    }
}

impl When {
    pub fn new(id: &str, values: &[&str]) -> Self {
        Self {
            id: id.into(),
            values: values.iter().map(ToString::to_string).collect(),
            hides: false,
        }
    }
}

impl Item {
    pub fn new(id: impl Into<String>, title: &str, tabs: Vec<Tab>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            tabs,
            ..Self::default()
        }
    }

    pub fn named(mut self) -> Self {
        self.named = true;
        self
    }

    pub fn sign(mut self, sign: &str) -> Self {
        self.sign = Some(sign.into());
        self
    }

    pub fn state(mut self, state: impl Into<String>) -> Self {
        self.state = Some(state.into());
        self
    }

    pub fn about(mut self, about: impl Into<String>) -> Self {
        self.about = Some(about.into());
        self
    }

    pub fn within(mut self, item: &str) -> Self {
        self.within = Some(item.into());
        self
    }

    pub fn switch(mut self, field: &str) -> Self {
        self.switch = Some(field.into());
        self
    }
}

impl Tab {
    pub fn new(title: &str, groups: Vec<Group>) -> Self {
        Self {
            title: title.into(),
            groups,
        }
    }
}

impl Step {
    pub fn new(label: &str, value: impl Into<String>, state: Health) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            state,
        }
    }
}

impl Group {
    pub fn new(title: &str, fields: Vec<Field>) -> Self {
        Self {
            title: Some(title.to_owned()).filter(|title| !title.is_empty()),
            fields,
            ..Self::default()
        }
    }

    pub fn note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }

    pub fn named(mut self) -> Self {
        self.named = true;
        self
    }

    pub fn admin(mut self) -> Self {
        self.admin = true;
        self
    }
}

impl Page {
    pub fn under(self, entry: &str) -> Self {
        Self {
            under: Some(entry.into()),
            ..self
        }
    }

    pub fn first(self) -> Self {
        Self {
            first: true,
            ..self
        }
    }

    pub fn last(self) -> Self {
        Self { last: true, ..self }
    }

    pub fn new(title: &str, groups: Vec<Group>) -> Self {
        Self {
            title: title.into(),
            groups,
            ..Self::default()
        }
    }

    pub fn note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }
}

const PICTURES: [&str; 14] = [
    "png", "jpg", "jpeg", "webp", "gif", "bmp", "avif", "jxl", "mp4", "m4v", "mkv", "webm", "mov",
    "avi",
];

fn is_picture(file: &str) -> bool {
    let ending = file.rsplit('.').next().unwrap_or_default().to_lowercase();
    PICTURES.contains(&ending.as_str())
}

impl Field {
    pub fn new(id: &str, label: &str, value: Value, usual: Value, kind: Kind) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            named: false,
            help: None,
            hint: None,
            value,
            usual,
            when: None,
            at_once: false,
            spread: false,
            drawn: false,
            keys: false,
            second: None,
            free: None,
            kind,
        }
    }

    pub fn fact(id: &str, label: &str, value: &str) -> Self {
        Self::new(id, label, value.into(), Value::Null, Kind::Fact)
    }

    pub fn when(mut self, id: &str, values: &[&str]) -> Self {
        self.when = Some(When::new(id, values));
        self
    }

    pub fn hint(mut self, hint: &str) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn keys(mut self) -> Self {
        self.keys = true;
        self
    }

    pub fn at_once(mut self) -> Self {
        self.at_once = true;
        self
    }

    pub fn form(
        id: &str,
        label: &str,
        sign: &str,
        inputs: Vec<Input>,
        buttons: Vec<Button>,
    ) -> Self {
        let kind = Kind::Form {
            sign: Some(sign.into()),
            note: None,
            about: None,
            problem: None,
            on: false,
            inputs,
            buttons,
        };
        Self::new(id, label, Value::Null, Value::Null, kind)
    }

    pub fn noted(mut self, words: &str) -> Self {
        if let Kind::Form { note, .. } = &mut self.kind {
            *note = Some(words.into());
        }
        self
    }

    pub fn telling(mut self, words: &str, wrong: Option<&str>) -> Self {
        if let Kind::Form { about, problem, .. } = &mut self.kind {
            *about = Some(words.to_owned()).filter(|words| !words.is_empty());
            *problem = wrong.map(str::to_owned);
        }
        self
    }

    pub fn lit_if(mut self, is_on: bool) -> Self {
        if let Kind::Form { on, .. } = &mut self.kind {
            *on = is_on;
        }
        self
    }

    pub fn named(mut self) -> Self {
        self.named = true;
        self
    }

    pub fn toggle(id: &str, label: &str, value: bool, usual: bool) -> Self {
        Self::new(id, label, value.into(), usual.into(), Kind::Toggle)
    }

    pub fn text(id: &str, label: &str, value: &str, usual: &str) -> Self {
        Self::new(id, label, value.into(), usual.into(), Kind::Text)
    }

    pub fn font(id: &str, label: &str, value: &str, usual: &str) -> Self {
        let kind = Kind::Font {
            fixed: false,
            sized: false,
            unset: None,
        };
        Self::new(id, label, value.into(), usual.into(), kind)
    }

    pub fn number(id: &str, label: &str, value: f64, usual: f64, range: (f64, f64, f64)) -> Self {
        let (min, max, step) = range;
        let kind = Kind::Number {
            min,
            max,
            step,
            unit: None,
        };
        Self::new(id, label, value.into(), usual.into(), kind)
    }

    pub fn choice(id: &str, label: &str, value: &str, usual: &str, options: Vec<Choice>) -> Self {
        let mut options = options;
        if !options.iter().any(|option| option.value == value) {
            options.push(Choice::new(value, value));
        }
        let usual = if options.iter().any(|option| option.value == usual) {
            usual.into()
        } else {
            Value::Null
        };
        let kind = Kind::Choice {
            options,
            unset: None,
        };
        Self::new(id, label, value.into(), usual, kind)
    }

    pub fn free_choice(
        id: &str,
        label: &str,
        value: &str,
        usual: &str,
        options: Vec<Choice>,
        free: Free,
    ) -> Self {
        let mut options = options;
        if !options.iter().any(|option| option.value == value) {
            let number = free.shown(value).unwrap_or_else(|| value.to_owned());
            let unit = free.unit.as_deref().unwrap_or_default();
            options.push(Choice {
                hidden: true,
                ..Choice::new(value, format!("{number}{unit}"))
            });
        }
        let kind = Kind::Choice {
            options,
            unset: None,
        };
        Self {
            free: Some(free),
            ..Self::new(id, label, value.into(), usual.into(), kind)
        }
    }

    pub fn spread(mut self) -> Self {
        self.spread = true;
        self
    }

    pub fn drawn(mut self) -> Self {
        self.drawn = true;
        self
    }

    pub fn second(mut self, label: &str) -> Self {
        self.second = Some(label.into());
        self
    }

    pub fn share(
        id: &str,
        label: &str,
        value: &[String],
        options: Vec<Choice>,
        holders: Vec<Choice>,
    ) -> Self {
        let kind = Kind::Share { options, holders };
        let none: [String; 0] = [];
        Self::new(id, label, value.into(), none.as_slice().into(), kind)
    }

    pub fn several(
        id: &str,
        label: &str,
        value: &[String],
        usual: &[String],
        options: Vec<Choice>,
    ) -> Self {
        Self::new(
            id,
            label,
            value.into(),
            usual.into(),
            Kind::Several { options },
        )
    }

    pub fn list(
        id: &str,
        label: &str,
        value: &[String],
        usual: &[String],
        options: Vec<Choice>,
        add: &str,
    ) -> Self {
        let mut options = options;
        for name in value.iter().chain(usual) {
            if !options.iter().any(|option| option.value == *name) {
                options.push(Choice::new(name, name));
            }
        }
        let kind = Kind::List {
            options,
            add: Some(add.into()),
        };
        Self::new(id, label, value.into(), usual.into(), kind)
    }

    pub fn file(id: &str, label: &str, value: Option<&str>, endings: &[&str]) -> Self {
        let kind = Kind::File {
            endings: endings.iter().map(|ending| (*ending).to_owned()).collect(),
            picture: value.filter(|file| is_picture(file)).map(Into::into),
            offers: false,
            round: false,
            chooser: None,
        };
        Self::new(id, label, value.into(), Value::Null, kind)
    }

    pub fn monitors(id: &str, label: &str, value: &[Vec<String>], monitors: Vec<Monitor>) -> Self {
        Self::new(
            id,
            label,
            value
                .iter()
                .map(|row| Value::from(row.as_slice()))
                .collect(),
            Value::Null,
            Kind::Monitors {
                monitors,
                main: None,
                live: None,
                fixed: false,
            },
        )
    }

    pub fn windows(id: &str, label: &str, live: Live) -> Self {
        let live = Box::new(live);
        Self::new(id, label, Value::Null, Value::Null, Kind::Windows { live })
    }

    pub fn action(id: &str, label: &str, button: &str) -> Self {
        let kind = Kind::Action {
            button: button.into(),
            disabled: false,
        };
        Self::new(id, label, Value::Null, Value::Null, kind)
    }

    pub fn buttons(id: &str, label: &str, buttons: Vec<Button>) -> Self {
        Self::new(
            id,
            label,
            Value::Null,
            Value::Null,
            Kind::Buttons { buttons },
        )
    }

    pub fn only_if(mut self, is_ready: bool) -> Self {
        if let Kind::Action { disabled, .. } = &mut self.kind {
            *disabled = !is_ready;
        }
        self
    }

    pub fn help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into()).filter(|help| !help.is_empty());
        self
    }

    pub fn fixed(mut self) -> Self {
        if let Kind::Font { fixed, .. } = &mut self.kind {
            *fixed = true;
        }
        self
    }

    pub fn sized(mut self) -> Self {
        if let Kind::Font { sized, .. } = &mut self.kind {
            *sized = true;
        }
        self
    }

    pub fn unset(mut self, label: &str) -> Self {
        if let Kind::Font { unset, .. } | Kind::Choice { unset, .. } = &mut self.kind {
            *unset = Some(label.into());
            for value in [&mut self.value, &mut self.usual] {
                if value.as_str() == Some("") {
                    *value = Value::Null;
                }
            }
        }
        self
    }

    pub fn unit(mut self, name: &str) -> Self {
        if let Kind::Number { unit, .. } = &mut self.kind {
            *unit = Some(name.into());
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Description, PROTOCOL};

    #[test]
    fn built_fields_have_no_mistakes() {
        let names = ["A".to_owned()];
        let fields = vec![
            Field::toggle("a", "A", true, false).help("Help"),
            Field::text("b", "B", "x", ""),
            Field::number("c", "C", 1.0, 2.0, (0.0, 4.0, 0.5)).unit("px"),
            Field::choice("d", "D", "other", "one", Choice::list(&[("one", "One")])),
            Field::several("e", "E", &names, &[], Choice::list(&[("A", "One")])),
            Field::file("f", "F", None, &["png"]),
            Field::action("g", "G", "Go"),
            Field::list("i", "I", &names, &["B".into()], Vec::new(), "Add"),
            Field::font("h", "H", "Fira Code 11", "").fixed().sized(),
            Field::font("j", "J", "", "").unset("None"),
        ];
        let page = Page::new("P", vec![Group::new("G", fields).note("N").admin()]).note("N");
        let description = Description {
            protocol: PROTOCOL,
            problem: None,
            pages: vec![page],
        };
        assert_eq!(description.mistakes(), Vec::<String>::new());
        let text = serde_json::to_vec(&description).unwrap();
        assert_eq!(Description::read(&text).unwrap(), description);
    }

    #[test]
    fn a_free_value_is_a_hidden_option() {
        let field = |value: &str| {
            let free = Free {
                min: 0.5,
                max: 4.0,
                times: 100.0,
                unit: Some("%".into()),
            };
            let options = Choice::list(&[("1", "100%")]);
            Field::free_choice("a", "A", value, "1", options, free)
        };
        let options = |value: &str| match field(value).kind {
            Kind::Choice { options, .. } => options,
            _ => Vec::new(),
        };
        assert_eq!(options("1").len(), 1);
        for (value, label) in [("1.3", "130%"), ("5", "500%")] {
            let options = options(value);
            assert_eq!((options.len(), options[1].hidden), (2, true));
            assert_eq!(options[1].label, label);
            let page = Page::new("P", vec![Group::new("", vec![field(value)])]);
            let known = Description {
                protocol: PROTOCOL,
                problem: None,
                pages: vec![page],
            };
            assert_eq!(known.mistakes(), Vec::<String>::new());
        }
    }

    #[test]
    fn pictures_and_videos_are_shown() {
        let picture = |file| match Field::file("f", "F", Some(file), &["png", "icc"]).kind {
            Kind::File { picture, .. } => picture,
            _ => None,
        };
        assert_eq!(picture("/a.PNG"), Some("/a.PNG".into()));
        assert_eq!(picture("/a.mp4"), Some("/a.mp4".into()));
        assert_eq!(picture("/a.icc"), None);
    }
}
