use crate::Changes;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;

const DRAW: &str = "draw";

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct Draw {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub option: Option<String>,
    pub width: f64,
    pub height: f64,
    pub scale: f64,
    #[serde(default)]
    pub changes: Changes,
    #[serde(default)]
    pub titles: Vec<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct Drawn {
    pub picture: PathBuf,
    #[serde(default)]
    pub values: Changes,
    #[serde(default, skip_serializing_if = "Changes::is_empty")]
    pub usual: Changes,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

impl Draw {
    pub fn question(&self) -> Value {
        json!({DRAW: self})
    }

    pub fn of(question: &Value) -> Option<Result<Self, String>> {
        let own = question.get(DRAW)?;
        Some(Self::deserialize(own).map_err(|error| error.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_is_read_again() {
        let draw = Draw {
            id: "theme.name".into(),
            option: Some("flat".into()),
            width: 320.0,
            height: 180.0,
            scale: 1.5,
            changes: Changes::from([("glow.enabled".into(), true.into())]),
            titles: vec!["One".into()],
        };
        assert_eq!(Draw::of(&draw.question()), Some(Ok(draw)));
        assert_eq!(Draw::of(&json!({"say": "a"})), None);
        assert!(Draw::of(&json!({"draw": {"id": 5}})).unwrap().is_err());
    }
}
