use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const RECORD: &str = "record";

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Record {
    Start,
    Stop,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct Pressed {
    #[serde(default)]
    pub keys: Option<String>,
}

impl Record {
    pub fn question(self) -> Value {
        json!({RECORD: self})
    }

    pub fn of(question: &Value) -> Option<Result<Self, String>> {
        let own = question.get(RECORD)?;
        Some(Self::deserialize(own).map_err(|error| error.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_for_keys_is_read_again() {
        for record in [Record::Start, Record::Stop] {
            assert_eq!(Record::of(&record.question()), Some(Ok(record)));
        }
        assert_eq!(Record::of(&json!({"draw": 1})), None);
        assert!(Record::of(&json!({"record": "later"})).unwrap().is_err());
        let pressed: Pressed = serde_json::from_value(json!({"keys": "Super+E"})).unwrap();
        assert_eq!(pressed.keys.as_deref(), Some("Super+E"));
        assert_eq!(
            serde_json::from_value(json!({})).ok(),
            Some(Pressed::default())
        );
    }
}
