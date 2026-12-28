use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub const FOLDER: &str = "zestshell/settings";

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Registration {
    pub id: String,
    pub name: String,
    pub bus: String,
    pub within: Option<String>,
    pub guests: Vec<Self>,
}

#[derive(Deserialize)]
struct File {
    name: String,
    bus: String,
    #[serde(default)]
    program: Option<String>,
    #[serde(default)]
    within: Option<String>,
}

pub fn folders() -> Vec<PathBuf> {
    let variable = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    let own = variable("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(variable("HOME")?).join(".local/share")));
    let common = variable("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    own.into_iter()
        .chain(std::env::split_paths(&common))
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(FOLDER))
        .collect()
}

fn is_a_bus_name(name: &str) -> bool {
    let is_a_part = |part: &str| {
        let fits = |byte: u8| byte.is_ascii_alphanumeric() || b"_-".contains(&byte);
        part.bytes().all(fits)
            && part
                .bytes()
                .next()
                .is_some_and(|byte| !byte.is_ascii_digit())
    };
    name.len() <= 255 && name.contains('.') && name.split('.').all(is_a_part)
}

fn is_installed(program: &str) -> bool {
    let folders = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&folders).any(|folder| folder.join(program).is_file())
}

fn read(id: &str, path: &Path) -> Result<Option<Registration>, String> {
    let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    let file: File = toml::from_str(&text).map_err(|error| error.message().to_owned())?;
    if !file.bus.is_empty() && !is_a_bus_name(&file.bus) {
        return Err(format!("{} is not a D-Bus name", file.bus));
    }
    let is_there = file.program.as_deref().is_none_or(is_installed);
    Ok(is_there.then(|| Registration {
        id: id.to_owned(),
        name: file.name,
        bus: file.bus,
        within: file.within,
        guests: Vec::new(),
    }))
}

pub fn find(
    folders: &[PathBuf],
    on_the_bus: impl Fn(&str) -> bool,
) -> (Vec<Registration>, Vec<String>) {
    let mut found = BTreeMap::new();
    let mut mistakes = Vec::new();
    for folder in folders {
        let entries = std::fs::read_dir(folder).into_iter().flatten();
        for path in entries.filter_map(Result::ok).map(|entry| entry.path()) {
            let is_a_file = path.extension().is_some_and(|ending| ending == "toml");
            let Some(id) = path.file_stem().and_then(|name| name.to_str()) else {
                continue;
            };
            if !is_a_file || found.contains_key(id) {
                continue;
            }
            let registration = read(id, &path)
                .inspect_err(|error| mistakes.push(format!("{}: {error}", path.display())));
            found.insert(id.to_owned(), registration.ok().flatten());
        }
    }
    let mut found: Vec<Registration> = found
        .into_values()
        .flatten()
        .filter(|registration| !registration.bus.is_empty() && on_the_bus(&registration.bus))
        .collect();
    found.sort_by_key(|registration| registration.name.to_lowercase());
    (joined(found), mistakes)
}

fn joined(found: Vec<Registration>) -> Vec<Registration> {
    let hosts: BTreeSet<String> = found
        .iter()
        .filter(|one| one.within.is_none())
        .map(|one| one.id.clone())
        .collect();
    let is_guest = |one: &Registration| one.within.as_ref().is_some_and(|id| hosts.contains(id));
    let (guests, mut places): (Vec<_>, Vec<_>) = found.into_iter().partition(is_guest);
    for guest in guests {
        let host = places
            .iter_mut()
            .find(|place| guest.within.as_ref() == Some(&place.id));
        if let Some(host) = host {
            host.guests.push(guest);
        }
    }
    places
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_are_found_and_the_first_folder_wins() {
        let folder = tempfile::tempdir().unwrap();
        let place = |name: &str| folder.path().join(name);
        std::fs::create_dir(place("own")).unwrap();
        std::fs::create_dir(place("common")).unwrap();
        let write = |file: &str, name: &str, bus: &str| {
            let text = format!("name = \"{name}\"\nbus = \"{bus}\"\n");
            std::fs::write(place(file), text).unwrap();
        };
        write("own/a.toml", "Mine", "org.zest.Mine");
        write("own/hidden.toml", "Hidden", "");
        write("common/a.toml", "Theirs", "org.zest.Theirs");
        write("common/hidden.toml", "Hidden", "org.zest.Hidden");
        write("common/b.toml", "Clock", "org.zest.Clock");
        write("common/gone.toml", "Gone", "org.zest.Gone");
        write("common/wrong.toml", "Wrong", "not a name");
        std::fs::write(place("common/broken.toml"), "name = 1").unwrap();
        std::fs::write(place("common/notes.txt"), "").unwrap();
        let there = |name: &str| name != "org.zest.Gone";
        let (found, mistakes) = find(&[place("own"), place("common")], there);
        let names: Vec<_> = found.iter().map(|one| one.name.as_str()).collect();
        assert_eq!(names, ["Clock", "Mine"]);
        assert_eq!(found[1].bus, "org.zest.Mine");
        assert_eq!(mistakes.len(), 2, "{mistakes:?}");
    }

    #[test]
    fn a_program_that_is_not_installed_is_not_listed() {
        let folder = tempfile::tempdir().unwrap();
        for (id, program) in [("there", "sh"), ("gone", "no-program-has-this-name")] {
            let text = format!("name = \"{id}\"\nbus = \"org.zest.A\"\nprogram = \"{program}\"\n");
            std::fs::write(folder.path().join(format!("{id}.toml")), text).unwrap();
        }
        let (found, mistakes) = find(&[folder.path().to_owned()], |_| true);
        let ids: Vec<_> = found.iter().map(|one| one.id.as_str()).collect();
        assert_eq!(ids, ["there"]);
        assert_eq!(mistakes, Vec::<String>::new());
    }

    #[test]
    fn a_guest_is_part_of_its_host_or_stands_alone() {
        let folder = tempfile::tempdir().unwrap();
        let write = |id: &str, more: &str| {
            let text = format!("name = \"{id}\"\nbus = \"org.zest.{id}\"\n{more}");
            std::fs::write(folder.path().join(format!("{id}.toml")), text).unwrap();
        };
        write("login", "");
        write("lock", "within = \"login\"\n");
        write("deeper", "within = \"lock\"\n");
        let folders = [folder.path().to_owned()];
        let ids = |places: &[Registration]| -> Vec<String> {
            places.iter().map(|place| place.id.clone()).collect()
        };
        let (found, _) = find(&folders, |_| true);
        assert_eq!(ids(&found), ["deeper", "login"]);
        assert_eq!(ids(&found[1].guests), ["lock"]);
        let (found, _) = find(&folders, |name| name == "org.zest.lock");
        assert_eq!(ids(&found), ["lock"]);
    }

    #[test]
    fn names_on_the_bus_are_checked() {
        for name in ["org.zest.Login", "a.b", "org.zest-2._x"] {
            assert!(is_a_bus_name(name), "{name}");
        }
        for name in [
            "",
            "org",
            "org..zest",
            ".org.zest",
            "org.2zest",
            "org.zest/x",
            ":1.5",
        ] {
            assert!(!is_a_bus_name(name), "{name}");
        }
    }
}
