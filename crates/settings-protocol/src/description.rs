use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

pub const PROTOCOL: u32 = 1;

pub type Changes = BTreeMap<String, Value>;

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct Description {
    pub protocol: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    #[serde(default)]
    pub pages: Vec<Page>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct Page {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default)]
    pub groups: Vec<Group>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct Group {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default)]
    pub admin: bool,
    #[serde(default)]
    pub fields: Vec<Field>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Field {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
    #[serde(default)]
    pub value: Value,
    #[serde(default)]
    pub usual: Value,
    #[serde(flatten)]
    pub kind: Kind,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Kind {
    Toggle,
    Text,
    Font {
        #[serde(default)]
        fixed: bool,
        #[serde(default)]
        sized: bool,
        #[serde(default)]
        unset: Option<String>,
    },
    Number {
        min: f64,
        max: f64,
        step: f64,
        #[serde(default)]
        unit: Option<String>,
    },
    Choice {
        options: Vec<Choice>,
        #[serde(default)]
        unset: Option<String>,
    },
    Several {
        options: Vec<Choice>,
    },
    List {
        options: Vec<Choice>,
        #[serde(default)]
        add: Option<String>,
    },
    Colour,
    File {
        #[serde(default)]
        endings: Vec<String>,
        #[serde(default)]
        picture: Option<PathBuf>,
    },
    Monitors {
        monitors: Vec<Monitor>,
    },
    Action {
        button: String,
        #[serde(default)]
        disabled: bool,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct Choice {
    pub value: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<PathBuf>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Monitor {
    pub name: String,
    #[serde(default)]
    pub label: Option<String>,
    pub width: f64,
    pub height: f64,
}

pub fn is_a_colour(text: &str) -> bool {
    text.strip_prefix('#')
        .is_some_and(|digits| digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn texts(value: &Value) -> Option<Vec<&str>> {
    value.as_array()?.iter().map(Value::as_str).collect()
}

impl Field {
    pub fn accepts(&self, value: &Value) -> bool {
        let text = value.as_str();
        match &self.kind {
            Kind::Toggle => value.is_boolean(),
            Kind::Text | Kind::Font { .. } => text.is_some(),
            Kind::Number { min, max, .. } => value
                .as_f64()
                .is_some_and(|number| (*min..=*max).contains(&number)),
            Kind::Choice { options, .. } => {
                text.is_some_and(|text| options.iter().any(|option| option.value == text))
            }
            Kind::Several { options } | Kind::List { options, .. } => {
                texts(value).is_some_and(|chosen| {
                    chosen
                        .iter()
                        .all(|text| options.iter().any(|option| option.value == *text))
                })
            }
            Kind::Colour => text.is_some_and(is_a_colour),
            Kind::File { .. } => text.is_some_and(|text| text.starts_with('/')),
            Kind::Monitors { monitors } => {
                let rows: Option<Vec<_>> = value
                    .as_array()
                    .and_then(|rows| rows.iter().map(texts).collect());
                rows.is_some_and(|rows| {
                    let mut placed: Vec<&str> = rows.into_iter().flatten().collect();
                    let mut known: Vec<&str> = monitors.iter().map(|m| m.name.as_str()).collect();
                    placed.sort_unstable();
                    known.sort_unstable();
                    placed == known
                })
            }
            Kind::Action { .. } | Kind::Unknown => false,
        }
    }

    pub fn can_be_empty(&self) -> bool {
        matches!(
            self.kind,
            Kind::File { .. }
                | Kind::Choice { unset: Some(_), .. }
                | Kind::Font { unset: Some(_), .. }
        )
    }

    fn mistake(&self) -> Option<String> {
        let id = &self.id;
        match &self.kind {
            Kind::Action { .. } | Kind::Unknown => return None,
            Kind::Number { min, max, step, .. } if min >= max || *step <= 0.0 => {
                return Some(format!("{id} has a wrong range"));
            }
            Kind::Monitors { monitors } => {
                let is_wrong = |side: f64| !(1.0..=100_000.0).contains(&side);
                if monitors
                    .iter()
                    .any(|monitor| is_wrong(monitor.width) || is_wrong(monitor.height))
                {
                    return Some(format!("{id} has a monitor with a wrong size"));
                }
            }
            _ => {}
        }
        if !(self.accepts(&self.value) || self.value.is_null() && self.can_be_empty()) {
            return Some(format!("the value of {id} does not fit its type"));
        }
        if !(self.usual.is_null() || self.accepts(&self.usual)) {
            return Some(format!("the usual value of {id} does not fit its type"));
        }
        None
    }
}

impl Description {
    pub fn read(text: &[u8]) -> Result<Self, String> {
        #[derive(Deserialize)]
        struct Version {
            protocol: u32,
        }
        let wrong = |error: serde_json::Error| format!("the description cannot be read: {error}");
        let Version { protocol } = serde_json::from_slice(text).map_err(wrong)?;
        if protocol != PROTOCOL {
            return Err(format!(
                "the program uses version {protocol} of the settings protocol, and this settings app version {PROTOCOL}"
            ));
        }
        let description: Self = serde_json::from_slice(text).map_err(wrong)?;
        description
            .mistakes()
            .into_iter()
            .next()
            .map_or(Ok(description), Err)
    }

    pub fn fields(&self) -> impl Iterator<Item = (&Group, &Field)> {
        self.pages
            .iter()
            .flat_map(|page| &page.groups)
            .flat_map(|group| group.fields.iter().map(move |field| (group, field)))
    }

    pub fn field(&self, id: &str) -> Option<&Field> {
        self.fields()
            .map(|(_, field)| field)
            .find(|field| field.id == id)
    }

    pub fn settled(&self, changes: Changes) -> Result<Changes, String> {
        let settle = |(id, value): (String, Value)| {
            let field = self
                .field(&id)
                .ok_or_else(|| format!("{id} is not known"))?;
            let value = if value.is_null() {
                field.usual.clone()
            } else {
                value
            };
            if field.accepts(&value) || (value.is_null() && field.can_be_empty()) {
                Ok((id, value))
            } else {
                Err(format!("the value of {} does not fit", field.label))
            }
        };
        changes.into_iter().map(settle).collect()
    }

    pub fn mistakes(&self) -> Vec<String> {
        let mut known = BTreeSet::new();
        self.fields()
            .flat_map(|(_, field)| {
                let twice =
                    (!known.insert(&field.id)).then(|| format!("{} is there twice", field.id));
                twice.into_iter().chain(field.mistake())
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read(fields: &Value) -> Result<Description, String> {
        let description =
            json!({"protocol": 1, "pages": [{"title": "A", "groups": [{"fields": fields}]}]});
        Description::read(description.to_string().as_bytes())
    }

    #[test]
    fn every_type_is_read() {
        let description = read(&json!([
            {"id": "a", "label": "A", "type": "toggle", "value": true},
            {"id": "b", "label": "B", "type": "text", "value": "", "usual": "x"},
            {"id": "c", "label": "C", "type": "number", "value": 3, "min": 0, "max": 5, "step": 0.5},
            {"id": "d", "label": "D", "type": "choice", "value": "1", "options": [{"value": "1", "label": "One"}]},
            {"id": "e", "label": "E", "type": "choice", "value": null, "unset": "None", "options": []},
            {"id": "f", "label": "F", "type": "several", "value": ["1"], "options": [{"value": "1", "label": "One"}]},
            {"id": "g", "label": "G", "type": "colour", "value": "#aAbbcc"},
            {"id": "h", "label": "H", "type": "file"},
            {"id": "i", "label": "I", "type": "monitors", "value": [["DP-2"], ["DP-1"]], "monitors": [
                {"name": "DP-1", "width": 1920, "height": 1080}, {"name": "DP-2", "width": 1920, "height": 1080}]},
            {"id": "j", "label": "J", "type": "action", "button": "Go"},
            {"id": "k", "label": "K", "type": "hologram", "value": 5, "depth": 2},
            {"id": "l", "label": "L", "type": "font", "value": "Inter"},
            {"id": "n", "label": "N", "type": "list", "value": ["1"], "add": "Add", "options": [{"value": "1", "label": "One", "picture": "/a.svg"}]},
            {"id": "m", "label": "M", "type": "font", "value": "Fira Code 11", "fixed": true, "sized": true},
        ]))
        .unwrap();
        assert_eq!(description.fields().count(), 14);
        assert_eq!(description.field("k").unwrap().kind, Kind::Unknown);
        let again = serde_json::to_vec(&description).unwrap();
        assert_eq!(Description::read(&again).unwrap(), description);
    }

    #[test]
    fn mistakes_are_told() {
        let choice = json!([{"value": "1", "label": "One"}]);
        for (wrong, word) in [
            (
                json!([{"id": "a", "label": "A", "type": "toggle", "value": "yes"}]),
                "value of a",
            ),
            (
                json!([{"id": "a", "label": "A", "type": "text"}]),
                "value of a",
            ),
            (
                json!([{"id": "a", "label": "A", "type": "choice", "value": "2", "options": choice}]),
                "value of a",
            ),
            (
                json!([{"id": "a", "label": "A", "type": "choice", "value": null, "options": choice}]),
                "value of a",
            ),
            (
                json!([{"id": "a", "label": "A", "type": "list", "value": ["2"], "options": choice}]),
                "value of a",
            ),
            (
                json!([{"id": "a", "label": "A", "type": "colour", "value": "red"}]),
                "value of a",
            ),
            (
                json!([{"id": "a", "label": "A", "type": "colour", "value": "#ffffff", "usual": 1}]),
                "usual value of a",
            ),
            (
                json!([{"id": "a", "label": "A", "type": "number", "value": 1, "min": 2, "max": 2, "step": 1}]),
                "range",
            ),
            (
                json!([{"id": "a", "label": "A", "type": "monitors", "value": [], "monitors": [{"name": "B", "width": 1, "height": 1}]}]),
                "value of a",
            ),
            (
                json!([{"id": "a", "label": "A", "type": "monitors", "value": [["B"]], "monitors": [{"name": "B", "width": 0, "height": 1}]}]),
                "wrong size",
            ),
            (
                json!([{"id": "a", "label": "A", "type": "file"}, {"id": "a", "label": "B", "type": "file"}]),
                "twice",
            ),
            (json!([{"label": "A", "type": "file"}]), "id"),
        ] {
            let error = read(&wrong).unwrap_err();
            assert!(error.contains(word), "{wrong}: {error}");
        }
    }

    #[test]
    fn an_empty_change_is_the_usual_value() {
        let description = read(&json!([
            {"id": "a", "label": "A", "type": "number", "value": 0.05, "usual": 0, "min": -1, "max": 1, "step": 0.05},
            {"id": "b", "label": "B", "type": "toggle", "value": true, "usual": false},
            {"id": "c", "label": "C", "type": "file", "value": "/a.png"},
            {"id": "d", "label": "D", "type": "text", "value": "x"},
        ]))
        .unwrap();
        let settled = |id: &str, value: Value| {
            let changes = description.settled(Changes::from([(id.to_owned(), value)]))?;
            Ok::<_, String>(changes[id].clone())
        };
        assert_eq!(settled("a", Value::Null), Ok(json!(0)));
        assert_eq!(settled("a", json!(0.5)), Ok(json!(0.5)));
        assert_eq!(settled("b", Value::Null), Ok(json!(false)));
        assert_eq!(settled("c", Value::Null), Ok(Value::Null));
        for (id, value) in [("a", json!(2)), ("d", Value::Null), ("e", json!(1))] {
            assert!(settled(id, value).is_err(), "{id}");
        }
    }

    #[test]
    fn another_version_is_refused() {
        let error = Description::read(b"{\"protocol\": 2, \"pages\": 5}").unwrap_err();
        assert!(error.contains("version 2"), "{error}");
    }
}
