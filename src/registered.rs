use crate::binds::Keys;
use crate::config::Config;
use crate::state::State;
use serde_json::{Value, json};
use smithay::backend::input::InputTime;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tokio::sync::mpsc::UnboundedSender;

pub(crate) const TABLE: &str = "app-shortcuts.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    pub id: String,
    pub label: String,
    pub suggested: String,
}

#[derive(Clone, Debug)]
pub struct Session {
    pub handle: String,
    pub app: String,
    pub asked: Vec<Asked>,
}

#[derive(Debug)]
pub enum Told {
    Pressed(String, String, u64, String),
    Released(String, String, u64),
    Changed,
}

#[derive(Default)]
struct Known {
    sessions: Vec<Session>,
    keys: BTreeMap<String, String>,
    offered: HashMap<String, String>,
    told: Option<UnboundedSender<Told>>,
}

#[derive(Clone, Default)]
pub struct Registered(Arc<Mutex<Known>>);

#[derive(Debug, Default)]
pub struct Offers {
    pub free: Vec<(Asked, String)>,
    pub declined: Vec<(Asked, String)>,
}

pub struct Listed {
    pub name: String,
    pub app: String,
    pub asked: Asked,
}

pub(crate) fn full_name(app: &str, id: &str) -> String {
    format!("{app}:{id}")
}

pub fn spelled(trigger: &str) -> Option<String> {
    let mut words: Vec<&str> = trigger.split('+').map(str::trim).collect();
    let key = words.pop()?;
    let mut spelled: Vec<&str> = Vec::new();
    for word in words {
        spelled.push(match word.to_ascii_uppercase().as_str() {
            "LOGO" | "SUPER" => "Super",
            "CTRL" => "Ctrl",
            "ALT" => "Alt",
            "SHIFT" => "Shift",
            "NUM" => continue,
            _ => return None,
        });
    }
    spelled.push(key);
    let text = spelled.join("+");
    Keys::read(&text).ok().map(|_| text)
}

pub fn title_of(app: &str) -> String {
    let own = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let home = std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share"));
    let shared = std::env::var_os("XDG_DATA_DIRS").unwrap_or("/usr/local/share:/usr/share".into());
    let folders = own
        .or(home)
        .into_iter()
        .chain(std::env::split_paths(&shared));
    let file = format!("applications/{app}.desktop");
    let name = folders.into_iter().find_map(|folder| {
        let entry = std::fs::read_to_string(folder.join(&file)).ok()?;
        let mut lines = entry.lines();
        lines.find_map(|line| line.strip_prefix("Name=").map(str::to_owned))
    });
    match name {
        Some(name) => name,
        None if app.is_empty() => "Other programs".into(),
        None => app.into(),
    }
}

impl Offers {
    pub fn is_empty(&self) -> bool {
        self.free.is_empty() && self.declined.is_empty()
    }
}

impl Registered {
    fn known(&self) -> MutexGuard<'_, Known> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn connect(&self, told: UnboundedSender<Told>) {
        self.known().told = Some(told);
    }

    fn tell(&self, told: Told) {
        if let Some(sender) = &self.known().told {
            let _ = sender.send(told);
        }
    }

    pub fn open(&self, handle: &str, app: &str) {
        self.known().sessions.push(Session {
            handle: handle.to_owned(),
            app: app.to_owned(),
            asked: Vec::new(),
        });
    }

    pub fn close(&self, handle: &str) {
        self.known().sessions.retain(|own| own.handle != handle);
    }

    pub(crate) fn close_all(&self) -> Vec<String> {
        let closed = std::mem::take(&mut self.known().sessions);
        closed.into_iter().map(|session| session.handle).collect()
    }

    pub fn bind(&self, handle: &str, asked: Vec<Asked>) -> bool {
        let mut known = self.known();
        let mut sessions = known.sessions.iter_mut();
        let session = sessions.find(|session| session.handle == handle);
        session.map(|session| session.asked = asked).is_some()
    }

    pub(crate) fn sessions(&self) -> Vec<Session> {
        self.known().sessions.clone()
    }

    pub fn keys_of(&self, app: &str, id: &str) -> String {
        let keys = &self.known().keys;
        keys.get(&full_name(app, id)).cloned().unwrap_or_default()
    }

    pub(crate) fn has(&self, name: &str) -> bool {
        !self.handles_of(name).is_empty()
    }

    fn handles_of(&self, name: &str) -> Vec<(String, String)> {
        let known = self.known();
        let asked = known.sessions.iter().flat_map(|session| {
            let ids = session.asked.iter().map(|asked| &asked.id);
            ids.map(move |id| (session, id))
        });
        asked
            .filter(|(session, id)| full_name(&session.app, id) == name)
            .map(|(session, id)| (session.handle.clone(), id.clone()))
            .collect()
    }

    pub fn listed(&self) -> Vec<Listed> {
        let known = self.known();
        let mut listed: BTreeMap<String, Listed> = BTreeMap::new();
        for session in &known.sessions {
            for asked in &session.asked {
                let name = full_name(&session.app, &asked.id);
                listed.entry(name.clone()).or_insert_with(|| Listed {
                    name,
                    app: session.app.clone(),
                    asked: asked.clone(),
                });
            }
        }
        listed.into_values().collect()
    }

    pub fn dropped(&self, handle: &str) -> Vec<String> {
        let mut known = self.known();
        let mut sessions = known.sessions.iter();
        let own = sessions.find(|session| session.handle == handle);
        let app = own.map(|session| session.app.clone()).unwrap_or_default();
        if app.is_empty() {
            return Vec::new();
        }
        let sessions = known.sessions.iter().filter(|session| session.app == app);
        let asked: HashSet<String> = sessions
            .flat_map(|session| &session.asked)
            .map(|asked| full_name(&app, &asked.id))
            .collect();
        let of_app = full_name(&app, "");
        let is_dropped = |name: &String| name.starts_with(&of_app) && !asked.contains(name);
        let mut dropped: Vec<String> = known.offered.keys().cloned().collect();
        dropped.retain(is_dropped);
        for name in &dropped {
            known.offered.remove(name);
        }
        dropped
    }

    pub fn is_offered(&self, app: &str, asked: &Asked) -> bool {
        self.known().offered.get(&full_name(app, &asked.id)) == Some(&asked.suggested)
    }

    pub fn offers(&self, handle: &str, config: &Config) -> Offers {
        let mut used: HashSet<Keys> = config.keys().unwrap_or_default().into_keys().collect();
        let mut known = self.known();
        let mut sessions = known.sessions.iter();
        let Some(session) = sessions.find(|session| session.handle == handle).cloned() else {
            return Offers::default();
        };
        let mut offers = Offers::default();
        for asked in session.asked {
            let name = full_name(&session.app, &asked.id);
            let own = config.app_shortcuts.get(&name);
            let suggested = asked.suggested.clone();
            let is_wanted = match known.offered.insert(name, suggested) {
                Some(before) => before != asked.suggested,
                None => own.is_none(),
            };
            let Some(text) = spelled(&asked.suggested).filter(|_| is_wanted) else {
                continue;
            };
            let Ok(keys) = Keys::read(&text) else {
                continue;
            };
            if own.is_some_and(|own| Keys::read(own) == Ok(keys)) {
                continue;
            }
            if keys.are_for_writing() {
                offers
                    .declined
                    .push((asked, format!("{text} is for typing")));
            } else if used.insert(keys) {
                offers.free.push((asked, text));
            } else {
                offers.declined.push((asked, format!("{text} is in use")));
            }
        }
        offers
    }

    pub(crate) fn set_keys(&self, keys: &BTreeMap<String, String>) {
        let mut known = self.known();
        if known.keys != *keys {
            known.keys.clone_from(keys);
            drop(known);
            self.tell(Told::Changed);
        }
    }
}

fn milliseconds(time: InputTime) -> u64 {
    time.millis().into()
}

impl State {
    pub(crate) fn press_registered(&mut self, name: &str, time: InputTime) {
        for (handle, id) in self.registered.handles_of(name) {
            let (token, _) = self.protocols.activation.create_external_token(None);
            let token = token.to_string();
            let told = Told::Pressed(handle, id, milliseconds(time), token);
            self.registered.tell(told);
        }
    }

    pub(crate) fn release_registered(&mut self, name: &str, time: InputTime) {
        for (handle, id) in self.registered.handles_of(name) {
            let told = Told::Released(handle, id, milliseconds(time));
            self.registered.tell(told);
        }
    }

    pub(crate) fn known_shortcuts(&self) -> Value {
        let listed = self.registered.listed().into_iter().map(|own| {
            json!({
                "app": own.app,
                "id": own.asked.id,
                "label": own.asked.label,
                "suggested": own.asked.suggested,
                "keys": self.config.app_shortcuts.get(&own.name),
            })
        });
        listed.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(id: &str, suggested: &str) -> Asked {
        Asked {
            id: id.into(),
            label: id.to_uppercase(),
            suggested: suggested.into(),
        }
    }

    #[test]
    fn suggested_keys_are_spelled_as_in_the_settings() {
        assert_eq!(spelled("LOGO+SHIFT+a").unwrap(), "Super+Shift+a");
        assert_eq!(spelled("CTRL+NUM+F9").unwrap(), "Ctrl+F9");
        assert_eq!(spelled("XF86AudioMute").unwrap(), "XF86AudioMute");
        for wrong in ["", "CTRL+", "HYPER+a", "CTRL+nokey"] {
            assert_eq!(spelled(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn only_free_keys_that_write_nothing_are_offered_once() {
        let registered = Registered::default();
        registered.open("/one", "app");
        let wanted = vec![
            asked("talk", "CTRL+F9"),
            asked("again", "CTRL+F9"),
            asked("letter", "a"),
            asked("close", "LOGO+q"),
            asked("mute", "XF86AudioMute"),
            asked("known", "CTRL+F10"),
            asked("plain", ""),
        ];
        assert!(registered.bind("/one", wanted));
        assert!(!registered.bind("/two", Vec::new()));
        let config = Config::read("[app-shortcuts]\n\"app:known\" = \"\"").unwrap();
        let offers = registered.offers("/one", &config);
        let told = |offers: &[(Asked, String)]| -> Vec<String> {
            offers.iter().map(|(_, text)| text.clone()).collect()
        };
        assert_eq!(told(&offers.free), ["Ctrl+F9", "XF86AudioMute"]);
        assert_eq!(
            told(&offers.declined),
            ["Ctrl+F9 is in use", "a is for typing", "Super+q is in use"]
        );
        assert!(registered.offers("/one", &config).is_empty());
        registered.close("/one");
        assert!(registered.listed().is_empty());
    }

    fn rebound(registered: &Registered, handle: &str, asked: Vec<Asked>) -> Vec<String> {
        registered.open(handle, "app");
        assert!(registered.bind(handle, asked));
        registered.dropped(handle)
    }

    fn free(registered: &Registered, handle: &str, config: &str) -> Vec<String> {
        let offers = registered.offers(handle, &Config::read(config).unwrap());
        offers.free.into_iter().map(|(_, keys)| keys).collect()
    }

    #[test]
    fn a_shortcut_that_is_removed_is_forgotten_and_offered_again() {
        let registered = Registered::default();
        let talk = || asked("talk", "CTRL+F9");
        let mute = || asked("mute", "CTRL+F8");
        let saved = "[app-shortcuts]\n\"app:mute\" = \"Ctrl+F8\"";
        assert!(rebound(&registered, "/one", vec![talk(), mute()]).is_empty());
        assert_eq!(free(&registered, "/one", saved), ["Ctrl+F9"]);
        assert!(registered.is_offered("app", &talk()));
        registered.close("/one");
        assert!(rebound(&registered, "/two", vec![talk(), mute()]).is_empty());
        assert!(free(&registered, "/two", saved).is_empty());
        registered.close("/two");
        assert_eq!(rebound(&registered, "/three", vec![talk()]), ["app:mute"]);
        assert!(!registered.is_offered("app", &mute()));
        assert!(free(&registered, "/three", "").is_empty());
        registered.close("/three");
        assert!(rebound(&registered, "/four", vec![talk(), mute()]).is_empty());
        assert_eq!(free(&registered, "/four", ""), ["Ctrl+F8"]);
    }

    #[test]
    fn other_sessions_and_programs_keep_their_shortcuts() {
        let registered = Registered::default();
        let talk = || vec![asked("talk", "CTRL+F9")];
        for (handle, app) in [("/a", "app"), ("/b", "other"), ("/c", "")] {
            registered.open(handle, app);
            registered.bind(handle, talk());
            registered.offers(handle, &Config::default());
        }
        assert!(rebound(&registered, "/d", vec![asked("mute", "CTRL+F8")]).is_empty());
        registered.close("/c");
        registered.open("/e", "");
        registered.bind("/e", Vec::new());
        assert!(registered.dropped("/e").is_empty());
        registered.close("/a");
        assert_eq!(rebound(&registered, "/f", Vec::new()), ["app:talk"]);
    }

    #[test]
    fn a_new_suggestion_is_offered_in_place_of_the_old_one() {
        let registered = Registered::default();
        let saved = "[app-shortcuts]\n\"app:talk\" = \"Ctrl+F9\"";
        rebound(&registered, "/one", vec![asked("talk", "CTRL+F9")]);
        assert!(free(&registered, "/one", saved).is_empty());
        registered.bind("/one", vec![asked("talk", "CTRL+F7")]);
        assert_eq!(free(&registered, "/one", saved), ["Ctrl+F7"]);
        assert!(!registered.is_offered("app", &asked("talk", "CTRL+F9")));
        registered.bind("/one", vec![asked("talk", "CTRL+F9")]);
        assert!(
            registered
                .offers("/one", &Config::read(saved).unwrap())
                .is_empty()
        );
    }
}
