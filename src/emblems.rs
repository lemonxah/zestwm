use crate::palette;
use crate::programs::Entries;
use crate::titles::{Search, has_changed};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

const LAST: &str = "hicolor";
const SETTINGS: [&str; 2] = ["gtk-4.0/settings.ini", "gtk-3.0/settings.ini"];
const PIXMAPS: &str = "/usr/share/pixmaps";
const APPS: &str = "apps";
const FITTING: u32 = 48;
const ANY_SIZE: u32 = 1000;

type Known = HashMap<(String, String), Option<Arc<Path>>>;

static KNOWN: LazyLock<Mutex<Known>> = LazyLock::new(Mutex::default);

fn value_in(text: &str, name: &str) -> Option<String> {
    text.lines()
        .filter_map(|line| line.split_once('='))
        .find(|(known, _)| known.trim() == name)
        .map(|(_, value)| value.trim().trim_matches('"').to_owned())
        .filter(|value| !value.is_empty())
}

fn folders() -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = std::env::var_os("HOME")
        .map(|home| Path::new(&home).join(".icons"))
        .into_iter()
        .collect();
    all.extend(palette::data().map(|folder| folder.join("icons")));
    all
}

fn themes(folders: &[PathBuf]) -> Vec<String> {
    let chosen = SETTINGS.iter().find_map(|file| {
        let text = std::fs::read_to_string(palette::folder().join(file)).ok()?;
        value_in(&text, "gtk-icon-theme-name")
    });
    let mut all: Vec<String> = Vec::new();
    let mut next: Vec<String> = chosen.into_iter().collect();
    while let Some(name) = next.pop() {
        if name == LAST || all.contains(&name) {
            continue;
        }
        let mut about = folders.iter().filter_map(|folder| {
            std::fs::read_to_string(folder.join(&name).join("index.theme")).ok()
        });
        let parents = about.find_map(|text| value_in(&text, "Inherits"));
        let parents = parents.unwrap_or_default();
        next.extend(parents.split(',').rev().map(|name| name.trim().to_owned()));
        all.push(name);
    }
    all.push(LAST.into());
    all
}

fn inside(folder: &Path) -> impl Iterator<Item = (String, PathBuf)> {
    let all = std::fs::read_dir(folder).into_iter().flatten().flatten();
    all.map(|entry| {
        let name = entry.file_name().to_string_lossy().into_owned();
        (name, entry.path())
    })
}

fn size_in(name: &str) -> Option<u32> {
    if name.contains('@') {
        return None;
    }
    if name == "scalable" {
        return Some(ANY_SIZE);
    }
    let digits: String = name.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

fn picture_in(theme: &Path, icon: &str) -> Option<PathBuf> {
    let mut all = BTreeSet::new();
    for (name, folder) in inside(theme) {
        let sizes: Vec<(u32, PathBuf)> = if name == APPS {
            inside(&folder)
                .filter_map(|(name, folder)| Some((size_in(&name)?, folder)))
                .collect()
        } else {
            let size = size_in(&name);
            size.map(|size| (size, folder.join(APPS)))
                .into_iter()
                .collect()
        };
        for (size, folder) in sizes {
            let far = if size >= FITTING {
                size - FITTING
            } else {
                2 * ANY_SIZE - size
            };
            for ending in ["svg", "png"] {
                let file = folder.join(format!("{icon}.{ending}"));
                if file.is_file() {
                    all.insert((far, file));
                }
            }
        }
    }
    all.pop_first().map(|(_, file)| file)
}

fn picture_of(icon: &str, themes: &[String], folders: &[PathBuf]) -> Option<PathBuf> {
    if icon.is_empty() {
        return None;
    }
    if icon.starts_with('/') {
        return Some(PathBuf::from(icon)).filter(|file| file.is_file());
    }
    let places = themes
        .iter()
        .flat_map(|theme| folders.iter().map(move |folder| folder.join(theme)));
    let mut found = places.filter_map(|theme| picture_in(&theme, icon));
    found.next().or_else(|| {
        let mut plain = ["svg", "png"]
            .into_iter()
            .map(|ending| Path::new(PIXMAPS).join(format!("{icon}.{ending}")));
        plain.find(|file| file.is_file())
    })
}

fn find(app: &str, icon: &str) -> Option<PathBuf> {
    let folders = folders();
    let themes = themes(&folders);
    let of = |icon: &str| picture_of(icon, &themes, &folders);
    let small = app.to_lowercase();
    of(icon)
        .or_else(|| Entries::read().icon_for(app).and_then(of))
        .or_else(|| of(app))
        .or_else(|| of(&small))
}

pub(crate) fn emblem(app: &str, icon: &str) -> Option<Arc<Path>> {
    let wanted = (app.to_owned(), icon.to_owned());
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(found) = known.get(&wanted) {
        return found.clone();
    }
    known.insert(wanted.clone(), None);
    drop(known);
    let search = Search::new();
    std::thread::spawn(move || {
        let _search = search;
        let found = find(&wanted.0, &wanted.1).map(|file| Arc::from(file.as_path()));
        if found.is_some() {
            let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
            known.insert(wanted, found);
            drop(known);
            has_changed();
        }
    });
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icon_that_fits_best_is_found() {
        let folder = std::env::temp_dir().join(format!("zestwm-emblems-{}", std::process::id()));
        for file in [
            "one/16x16/apps/mail.png",
            "one/64x64/apps/mail.png",
            "one/256x256/apps/mail.png",
            "one/64x64@2x/apps/mail.png",
            "two/apps/48/notes.svg",
            "two/apps/16/notes.svg",
        ] {
            let file = folder.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "").unwrap();
        }
        let folders = [folder.clone()];
        let themes = ["one".to_owned(), "two".to_owned()];
        let of = |icon: &str| {
            let file = picture_of(icon, &themes, &folders)?;
            Some(file.strip_prefix(&folder).unwrap().to_owned())
        };
        assert_eq!(of("mail"), Some("one/64x64/apps/mail.png".into()));
        assert_eq!(of("notes"), Some("two/apps/48/notes.svg".into()));
        assert_eq!(of("other"), None);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn values_are_read() {
        let text = "[Settings]\ngtk-icon-theme-name = \"Papirus\"\nempty=\n";
        assert_eq!(
            value_in(text, "gtk-icon-theme-name").as_deref(),
            Some("Papirus")
        );
        assert_eq!(value_in(text, "empty"), None);
    }
}
