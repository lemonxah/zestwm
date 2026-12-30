use crate::{Button, Field, Group, Input, Typed};
use serde_json::Value;

const WORD: &str = "word";
const SECOND: &str = "second";
const REMOVE: &str = ".remove";
const SAVE: &str = ".save";

pub type Word = (String, String);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Words {
    pub id: &'static str,
    pub title: &'static str,
    pub note: &'static str,
    pub sign: &'static str,
    pub add: &'static str,
    pub about: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
    pub second: Option<(&'static str, &'static str)>,
    pub keys: bool,
}

fn name((word, second): &Word) -> String {
    format!("{word} {second}").trim().to_owned()
}

impl Words {
    fn start(&self) -> String {
        format!("{}:", self.id)
    }

    pub fn new_id(&self) -> String {
        format!("new.{}", self.id)
    }

    pub fn owns(&self, id: &str) -> bool {
        id == self.new_id() || id.starts_with(&self.start())
    }

    fn id_of(&self, word: &Word) -> String {
        format!("{}{}", self.start(), name(word))
    }

    fn form(&self, id: &str, label: &str, sign: &str, word: &Word, is_new: bool) -> Field {
        let first = Input::new(WORD, self.label, Typed::Text);
        let first = first.hint(self.hint).value(&word.0).least(1);
        let first = if self.keys { first.keys() } else { first };
        let second = self.second.map(|(label, hint)| {
            let input = Input::new(SECOND, label, Typed::Text);
            input.hint(hint).value(&word.1)
        });
        let save = if is_new { "Add" } else { "Save" };
        let mut buttons = vec![Button::new(format!("{id}{SAVE}"), save).sends().closes()];
        if !is_new {
            buttons.push(Button::new(format!("{id}{REMOVE}"), "Remove"));
        }
        let inputs = std::iter::once(first).chain(second).collect();
        Field::form(id, label, sign, inputs, buttons).telling(self.about, None)
    }

    pub fn group(&self, words: &[Word]) -> Group {
        let empty = Word::default();
        let new = self.form(&self.new_id(), self.add, "plus", &empty, true);
        let own = words.iter().map(|word| {
            let id = self.id_of(word);
            self.form(&id, &name(word), self.sign, word, false).named()
        });
        let group = Group::new(self.title, std::iter::once(new).chain(own).collect());
        if self.note.is_empty() {
            group
        } else {
            group.note(self.note)
        }
    }

    pub fn sent(&self, words: &[Word], id: &str, form: &Value) -> Result<Vec<Word>, String> {
        let read = |input: &str| form[input].as_str().unwrap_or_default().trim().to_owned();
        let word = (read(WORD), read(SECOND));
        if word.0.is_empty() {
            return Err(format!("{} is needed", self.label));
        }
        let at = words.iter().position(|word| self.id_of(word) == id);
        let mut others = words.iter().enumerate();
        if others.any(|(other, known)| Some(other) != at && *known == word) {
            return Err(format!("{} is there already", name(&word)));
        }
        let mut words = words.to_vec();
        match at {
            Some(at) => words[at] = word,
            None if id == self.new_id() => words.push(word),
            None => return Err(format!("{id} is not there")),
        }
        Ok(words)
    }

    pub fn removed(&self, words: &[Word], action: &str) -> Option<Vec<Word>> {
        let id = action.strip_suffix(REMOVE)?;
        let at = words.iter().position(|word| self.id_of(word) == id)?;
        let mut words = words.to_vec();
        words.remove(at);
        Some(words)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Changes, Description, PROTOCOL, Page};
    use serde_json::json;

    const FOLDERS: Words = Words {
        id: "a.folders",
        title: "Folders",
        note: "",
        sign: "folder",
        add: "Add a folder",
        about: "It works at once.",
        label: "Folder",
        hint: "~/Pictures",
        second: Some(("Depth", "1")),
        keys: false,
    };

    fn word(first: &str, second: &str) -> Word {
        (first.into(), second.into())
    }

    #[test]
    fn words_are_added_changed_and_removed() {
        let form = |first: &str, second: &str| json!({"word": first, "second": second});
        let new = FOLDERS.new_id();
        let one = FOLDERS.sent(&[], &new, &form(" ~/a ", "")).unwrap();
        assert_eq!(one, [word("~/a", "")]);
        let two = FOLDERS.sent(&one, &new, &form("~/a", "2")).unwrap();
        assert_eq!(two, [word("~/a", ""), word("~/a", "2")]);
        assert!(FOLDERS.sent(&two, &new, &form("~/a", "2")).is_err());
        assert!(FOLDERS.sent(&two, &new, &form(" ", "2")).is_err());
        assert!(
            FOLDERS
                .sent(&two, "a.folders:~/z", &form("~/b", ""))
                .is_err()
        );
        let same = FOLDERS.sent(&two, "a.folders:~/a 2", &form("~/a", "2"));
        assert_eq!(same.unwrap(), two);
        let changed = FOLDERS.sent(&two, "a.folders:~/a", &form("~/b", ""));
        assert_eq!(changed.unwrap(), [word("~/b", ""), word("~/a", "2")]);
        let left = FOLDERS.removed(&two, "a.folders:~/a.remove");
        assert_eq!(left.unwrap(), [word("~/a", "2")]);
        assert_eq!(FOLDERS.removed(&two, "a.folders:~/z.remove"), None);
        assert!(FOLDERS.owns(&new) && FOLDERS.owns("a.folders:~/a"));
        assert!(!FOLDERS.owns("a.folders"));
    }

    #[test]
    fn the_forms_are_valid_and_can_be_sent() {
        let words = [word("~/a.b", ""), word("~/c", "2")];
        let description = Description {
            protocol: PROTOCOL,
            problem: None,
            pages: vec![Page::new("A", vec![FOLDERS.group(&words)])],
        };
        assert_eq!(description.mistakes(), Vec::<String>::new());
        let labels: Vec<&str> = description
            .fields()
            .map(|(_, field)| field.label.as_str())
            .collect();
        assert_eq!(labels, ["Add a folder", "~/a.b", "~/c 2"]);
        let form = json!({"word": "~/d", "second": ""});
        let changes = Changes::from([("a.folders:~/a.b".into(), form)]);
        assert!(description.settled(changes).is_ok());
    }
}
