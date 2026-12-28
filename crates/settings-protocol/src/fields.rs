use crate::{Choice, Field, Group, Kind, Monitor, Page};
use serde_json::Value;
use std::path::PathBuf;

impl Choice {
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            picture: None,
        }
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

    pub fn admin(mut self) -> Self {
        self.admin = true;
        self
    }
}

impl Page {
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

const PICTURES: [&str; 5] = ["png", "jpg", "jpeg", "webp", "gif"];

fn is_picture(file: &str) -> bool {
    let ending = file.rsplit('.').next().unwrap_or_default().to_lowercase();
    PICTURES.contains(&ending.as_str())
}

impl Field {
    pub fn new(id: &str, label: &str, value: Value, usual: Value, kind: Kind) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            help: None,
            value,
            usual,
            kind,
        }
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
            Kind::Monitors { monitors },
        )
    }

    pub fn action(id: &str, label: &str, button: &str) -> Self {
        let kind = Kind::Action {
            button: button.into(),
            disabled: false,
        };
        Self::new(id, label, Value::Null, Value::Null, kind)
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
    fn only_pictures_are_shown() {
        let picture = |file| match Field::file("f", "F", Some(file), &["png", "mp4"]).kind {
            Kind::File { picture, .. } => picture,
            _ => None,
        };
        assert_eq!(picture("/a.PNG"), Some("/a.PNG".into()));
        assert_eq!(picture("/a.mp4"), None);
    }
}
