use crate::binds::Keys;
use crate::config::{Change, Config};
use serde_json::Value;
use std::collections::BTreeMap;
use zestshell_settings_protocol::{Button, Field, Group, Input, Typed, Word, Words};

const NAME: &str = "name";
const VALUE: &str = "value";
const REMOVE: &str = ".remove";
const SAVE: &str = ".save";

#[derive(Clone, Copy)]
pub(crate) struct Listed {
    pub table: &'static str,
    pub new: &'static str,
    pub told: Told,
    sign: &'static str,
    add: &'static str,
    about: &'static str,
    name: &'static str,
    name_hint: &'static str,
    value: &'static str,
    value_hint: &'static str,
    has_keys: bool,
    is_there: &'static str,
}

#[derive(Clone, Copy)]
pub(crate) struct Told {
    pub page: &'static str,
    pub undo: &'static str,
}

pub(crate) const SHORTCUTS: Told = Told {
    page: "Shortcuts",
    undo: "undo.shortcuts",
};
pub(crate) const START: Told = Told {
    page: "Apps & startup",
    undo: "undo.startup",
};

pub(crate) const EFFECTS: Told = Told {
    page: "Effects",
    undo: "undo.effects",
};
pub(crate) const DEVICES: Told = Told {
    page: "Keyboard and mouse",
    undo: "undo.devices",
};
pub(crate) const WINDOWS: Told = Told {
    page: "Windows",
    undo: "undo.windows",
};

const VARIANT: &str = "keyboard.variant";
pub(crate) const LAYOUTS: Words = Words {
    id: "keyboard.layout",
    title: "Keyboard layouts",
    note: "The first one is used at the start. Without a layout it is us.",
    sign: "keyboard",
    add: "Add a layout",
    about: "Codes such as us, de or za. A variant is such as intl.",
    label: "Layout",
    hint: "de",
    second: Some(("Variant", "intl")),
    keys: false,
};
pub(crate) const REPEATED: Words = Words {
    id: "keyboard.repeated-shortcuts",
    title: "Shortcuts that repeat",
    note: "They repeat while the keys are held.",
    sign: "repeat",
    add: "Add keys that repeat",
    about: "Super, Alt, Ctrl, Shift and a key, with + between them.",
    label: "Keys",
    hint: "Super+F11",
    second: None,
    keys: true,
};
pub(crate) const LOCKED: Words = Words {
    id: "keyboard.locked-shortcuts",
    title: "Shortcuts for the lock screen",
    note: "They also work while the screen is locked. Media keys always do.",
    sign: "lock",
    add: "Add keys for the lock screen",
    ..REPEATED
};
pub(crate) const OVER: Words = Words {
    id: "windows.over-fullscreen",
    title: "Apps that open windows above themselves",
    note: "While the app is in fullscreen, its new windows float above it.",
    sign: "app-window",
    add: "Add an app",
    about: "The class that zwmctl clients shows.",
    label: "App",
    hint: "steam",
    second: None,
    keys: false,
};
pub(crate) const PLAIN: Words = Words {
    id: "panels.plain",
    title: "Panels without effects",
    note: "They get no blur and no animation.",
    sign: "panel-top",
    add: "Add a panel",
    about: "The name that the program gives its panel.",
    label: "Panel",
    hint: "selection",
    second: None,
    keys: false,
};
const WORDS: [(Words, Told); 5] = [
    (LAYOUTS, DEVICES),
    (REPEATED, SHORTCUTS),
    (LOCKED, SHORTCUTS),
    (OVER, WINDOWS),
    (PLAIN, EFFECTS),
];

fn text_of<'a>(config: &'a Config, id: &str) -> &'a str {
    match id {
        VARIANT => &config.keyboard.variant,
        "keyboard.layout" => &config.keyboard.layout,
        "keyboard.repeated-shortcuts" => &config.keyboard.repeated_shortcuts,
        "keyboard.locked-shortcuts" => &config.keyboard.locked_shortcuts,
        "windows.over-fullscreen" => &config.windows.over_fullscreen,
        _ => &config.panels.plain,
    }
}

fn words_of(config: &Config, id: &str) -> Vec<Word> {
    let own = text_of(config, id).split(',').map(str::trim);
    let others = if id == LAYOUTS.id {
        text_of(config, VARIANT)
    } else {
        ""
    };
    let others = others
        .split(',')
        .map(str::trim)
        .chain(std::iter::repeat(""));
    own.zip(others)
        .filter(|(word, _)| !word.is_empty())
        .map(|(word, other)| (word.to_owned(), other.to_owned()))
        .collect()
}

fn written(id: &str, words: &[Word]) -> Vec<Change> {
    let usual = Config::default();
    let change = |id: &str, parts: Vec<&str>| {
        let is_empty = parts.iter().all(|part| part.is_empty());
        let text = if is_empty {
            String::new()
        } else {
            parts.join(", ")
        };
        let is_usual = text == text_of(&usual, id);
        (id.to_owned(), (!is_usual).then(|| text.into()))
    };
    let own = change(id, words.iter().map(|(word, _)| word.as_str()).collect());
    let others = words.iter().map(|(_, other)| other.as_str()).collect();
    let others = (id == LAYOUTS.id).then(|| change(VARIANT, others));
    std::iter::once(own).chain(others).collect()
}

pub(crate) fn group_of(words: Words, config: &Config) -> Group {
    words.group(&words_of(config, words.id))
}

pub(crate) fn texts(config: &Config) -> impl Iterator<Item = (&'static str, &str, String)> {
    let usual = Config::default();
    let ids = WORDS.iter().map(|(words, _)| words.id).chain([VARIANT]);
    ids.map(move |id| (id, text_of(config, id), text_of(&usual, id).to_owned()))
}

pub(crate) fn sent_words(
    config: &Config,
    id: &str,
    form: &Value,
) -> Option<Result<(Vec<Change>, Told), String>> {
    let (words, told) = WORDS.into_iter().find(|(words, _)| words.owns(id))?;
    let own = words_of(config, words.id);
    let sent = words.sent(&own, id, form).and_then(|sent| {
        for (word, other) in &sent {
            if word.contains(',') || other.contains(',') {
                return Err("a comma is not possible here".into());
            }
            if words.keys {
                Keys::read(word)?;
            }
        }
        Ok((written(words.id, &sent), told))
    });
    Some(sent)
}

pub(crate) fn removed_words(config: &Config, action: &str) -> Option<(Vec<Change>, Told)> {
    WORDS.into_iter().find_map(|(words, told)| {
        let left = words.removed(&words_of(config, words.id), action)?;
        Some((written(words.id, &left), told))
    })
}

pub(crate) const COMMANDS: Listed = Listed {
    table: "commands.",
    new: "new.command",
    told: SHORTCUTS,
    sign: "keyboard",
    add: "Add a shortcut",
    about: "Super, Alt, Ctrl, Shift and a key, with + between them. It works at once.",
    name: "Keys",
    name_hint: "Super+E",
    value: "Command",
    value_hint: "zestfiles",
    has_keys: true,
    is_there: "has a command already",
};
pub(crate) const STARTUP: Listed = Listed {
    table: "startup.",
    new: "new.program",
    told: START,
    sign: "rocket",
    add: "Add a program",
    about: "It starts with the next session.",
    name: "Name",
    name_hint: "mail",
    value: "Command",
    value_hint: "thunderbird",
    has_keys: false,
    is_there: "is there already",
};
pub(crate) const ENVIRONMENT: Listed = Listed {
    table: "environment.",
    new: "new.variable",
    told: START,
    sign: "hash",
    add: "Add a variable",
    about: "Programs started from now on get it.",
    name: "Name",
    name_hint: "QT_QPA_PLATFORMTHEME",
    value: "Value",
    value_hint: "xdgdesktopportal",
    has_keys: false,
    is_there: "is there already",
};
pub(crate) const LISTS: [Listed; 3] = [COMMANDS, STARTUP, ENVIRONMENT];

pub(crate) fn word<'a>(form: &'a Value, input: &str) -> &'a str {
    form[input].as_str().unwrap_or_default().trim()
}

impl Listed {
    pub fn entries(self, config: &Config) -> &BTreeMap<String, String> {
        match self.table {
            "commands." => &config.commands,
            "startup." => &config.startup,
            _ => &config.environment,
        }
    }

    pub fn id(self, name: &str) -> String {
        format!("{}{name}", self.table)
    }

    fn form(self, id: &str, label: &str, sign: &str, entry: (&str, &str)) -> Field {
        let is_new = id == self.new;
        let input = |id: &str, label: &str, hint: &str, own: &str| {
            Input::new(id, label, Typed::Text)
                .hint(hint)
                .value(own)
                .least(1)
        };
        let name = input(NAME, self.name, self.name_hint, entry.0);
        let name = if self.has_keys { name.keys() } else { name };
        let value = input(VALUE, self.value, self.value_hint, entry.1);
        let save = if is_new { "Add" } else { "Save" };
        let mut buttons = vec![Button::new(format!("{id}{SAVE}"), save).sends().closes()];
        if !is_new {
            buttons.push(Button::new(format!("{id}{REMOVE}"), "Remove"));
        }
        Field::form(id, label, sign, vec![name, value], buttons).telling(self.about, None)
    }

    pub fn group(self, title: &str, config: &Config) -> Group {
        let new = self.form(self.new, self.add, "plus", ("", ""));
        let entries = self.entries(config).iter();
        let entries = entries.map(|(name, value)| {
            let form = self.form(&self.id(name), name, self.sign, (name, value));
            form.help(value.as_str()).named()
        });
        Group::new(title, std::iter::once(new).chain(entries).collect())
    }

    pub fn sent(self, config: &Config, id: &str, form: &Value) -> Result<Vec<Change>, String> {
        let old = id.strip_prefix(self.table).filter(|_| id != self.new);
        let (name, value) = (word(form, NAME), word(form, VALUE));
        if name.is_empty() || value.is_empty() {
            return Err(format!("{} and {} are needed", self.name, self.value));
        }
        let is_other = old != Some(name);
        if is_other && self.entries(config).contains_key(name) {
            return Err(format!("{name} {}", self.is_there));
        }
        if self.has_keys {
            let keys = Keys::read(name)?;
            let is_own = old.and_then(|old| Keys::read(old).ok()) == Some(keys);
            if let Some(user) = config.user_of(&keys).filter(|_| !is_own) {
                return Err(format!("{name} is in use: {user}"));
            }
        }
        let gone = old.filter(|_| is_other).map(|old| (self.id(old), None));
        let new = (self.id(name), Some(value.into()));
        Ok(gone.into_iter().chain([new]).collect())
    }

    pub fn removed(self, config: &Config, id: &str) -> Option<Change> {
        let id = id.strip_suffix(REMOVE)?;
        let name = id.strip_prefix(self.table)?;
        let is_there = self.entries(config).contains_key(name);
        is_there.then(|| (id.to_owned(), None))
    }
}
