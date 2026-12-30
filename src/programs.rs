use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const LONGEST_LINE: usize = 64;
const DEEPEST: usize = 4;
const DATA: &str = "/usr/local/share:/usr/share";
const BEFORE_A_PROGRAM: [&str; 4] = ["env", "exec", "nohup", "setsid"];
const SERVICE: &str = "--gapplication-service";
const PART: &str = "--type=";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Launch {
    pub command: Vec<String>,
    pub folder: Option<PathBuf>,
    #[serde(default)]
    pub is_told: bool,
}

struct Entry {
    id: String,
    class: String,
    icon: String,
    command: Vec<String>,
    is_in_terminal: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opener {
    pub command: Vec<String>,
    pub is_in_terminal: bool,
}

pub(crate) struct Entries(Vec<Entry>);

fn parent_of(id: u32) -> Option<u32> {
    let about = fs::read_to_string(format!("/proc/{id}/stat")).ok()?;
    let (_, rest) = about.rsplit_once(')')?;
    rest.split_whitespace().nth(1)?.parse().ok()
}

pub(crate) fn started_at(id: u32) -> Option<u64> {
    let about = fs::read_to_string(format!("/proc/{id}/stat")).ok()?;
    let (_, rest) = about.rsplit_once(')')?;
    rest.split_whitespace().nth(19)?.parse().ok()
}

pub(crate) fn line_of(id: u32) -> Vec<u32> {
    let own = std::process::id();
    std::iter::successors(Some(id), |id| parent_of(*id))
        .take_while(|id| *id > 1 && *id != own)
        .take(LONGEST_LINE)
        .collect()
}

pub(crate) fn children_of(id: u32) -> Vec<u32> {
    let tasks = fs::read_dir(format!("/proc/{id}/task"));
    let tasks = tasks.into_iter().flatten().flatten();
    let children = tasks.filter_map(|task| fs::read_to_string(task.path().join("children")).ok());
    let children: Vec<String> = children.collect();
    let numbers = children.iter().flat_map(|text| text.split_whitespace());
    numbers.filter_map(|number| number.parse().ok()).collect()
}

fn words_of(id: u32) -> Vec<String> {
    let line = fs::read(format!("/proc/{id}/cmdline")).unwrap_or_default();
    let line = line.strip_suffix(&[0]).unwrap_or(&line);
    line.split(|byte| *byte == 0)
        .map(|word| String::from_utf8_lossy(word).into_owned())
        .collect()
}

fn file_of(word: &str, folder: &Path) -> Option<PathBuf> {
    if word.is_empty() {
        return None;
    }
    let file = if word.contains('/') {
        folder.join(word)
    } else {
        let folders = std::env::var_os("PATH")?;
        let mut files = std::env::split_paths(&folders).map(|folder| folder.join(word));
        files.find(|file| file.is_file())?
    };
    fs::canonicalize(file).ok()
}

fn is_assignment(word: &str) -> bool {
    word.split_once('=')
        .is_some_and(|(name, _)| !name.is_empty() && !name.contains(['/', '-']))
}

pub(crate) fn name_in<'a>(words: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let mut words = words.into_iter().map(|word| word.trim_matches(['"', '\'']));
    let program = words.find(|word| !BEFORE_A_PROGRAM.contains(word) && !is_assignment(word))?;
    let name = program.rsplit('/').next()?;
    (!name.is_empty()).then(|| name.to_owned())
}

pub(crate) fn names_in_line(line: &str) -> Vec<String> {
    line.split([';', '&', '|', '\n'])
        .filter_map(|part| name_in(part.split_whitespace()))
        .collect()
}

pub(crate) fn name_of(command: &[String]) -> Option<String> {
    name_in(command.iter().map(String::as_str))
}

pub(crate) fn mains_of(id: u32, name: &str) -> Vec<u32> {
    let mut line = line_of(id);
    line.retain(|id| {
        let own = words_of(*id);
        own.first()
            .is_some_and(|word| word.rsplit('/').next() == Some(name))
    });
    line
}

fn unescaped(text: &str) -> String {
    let mut plain = String::new();
    let mut letters = text.chars();
    while let Some(letter) = letters.next() {
        if letter != '\\' {
            plain.push(letter);
            continue;
        }
        match letters.next() {
            Some('s') => plain.push(' '),
            Some('t') => plain.push('\t'),
            Some('n') => plain.push('\n'),
            Some('r') => plain.push('\r'),
            Some('\\') | None => plain.push('\\'),
            Some(other) => plain.extend(['\\', other]),
        }
    }
    plain
}

fn split(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut is_quoted = false;
    let mut letters = line.chars().peekable();
    while let Some(letter) = letters.next() {
        match letter {
            '"' => {
                is_quoted = !is_quoted;
                word.get_or_insert_default();
            }
            '\\' if is_quoted => word.get_or_insert_default().extend(letters.next()),
            '%' if !is_quoted => match letters.next() {
                Some('%') => word.get_or_insert_default().push('%'),
                _ => continue,
            },
            letter if letter.is_whitespace() && !is_quoted => words.extend(word.take()),
            letter => word.get_or_insert_default().push(letter),
        }
    }
    words.extend(word);
    words
}

impl Entry {
    fn read(id: &str, text: &str) -> Option<Self> {
        let lines = text.lines().map(str::trim);
        let own = lines
            .skip_while(|line| *line != "[Desktop Entry]")
            .skip(1)
            .take_while(|line| !line.starts_with('['));
        let (mut command, mut class, mut icon) = (Vec::new(), String::new(), String::new());
        let mut is_in_terminal = false;
        for (name, value) in own.filter_map(|line| line.split_once('=')) {
            match name.trim_end() {
                "Exec" => command = split(&unescaped(value.trim_start())),
                "StartupWMClass" => value.trim_start().clone_into(&mut class),
                "Icon" => value.trim().clone_into(&mut icon),
                "Terminal" => is_in_terminal = value.trim() == "true",
                "Hidden" if value.trim() == "true" => return None,
                _ => {}
            }
        }
        (!command.is_empty()).then(|| Self {
            id: id.to_owned(),
            class,
            icon,
            command,
            is_in_terminal,
        })
    }

    fn collect(folder: &Path, deep: usize, all: &mut Vec<Self>) {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if deep < DEEPEST && path.is_dir() {
                Self::collect(&path, deep + 1, all);
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(id) = name.strip_suffix(".desktop") else {
                continue;
            };
            let text = fs::read_to_string(path).ok();
            all.extend(text.and_then(|text| Self::read(id, &text)));
        }
    }
}

impl Entries {
    pub fn read() -> Self {
        let set = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
        let own = set("XDG_DATA_HOME").map(PathBuf::from).or_else(|| {
            let home = set("HOME")?;
            Some(Path::new(&home).join(".local/share"))
        });
        let shared = set("XDG_DATA_DIRS").unwrap_or_else(|| DATA.into());
        let folders = own.into_iter().chain(std::env::split_paths(&shared));
        let mut all = Vec::new();
        for folder in folders {
            Entry::collect(&folder.join("applications"), 0, &mut all);
        }
        Self(all)
    }

    pub fn command_for(&self, class: &str) -> Option<&[String]> {
        self.entry_for(class).map(|entry| entry.command.as_slice())
    }

    pub fn icon_for(&self, class: &str) -> Option<&str> {
        self.entry_for(class).map(|entry| entry.icon.as_str())
    }

    fn opener(&self, id: &str, path: &Path) -> Option<Opener> {
        let entry = self.0.iter().find(|entry| entry.id == id)?;
        let mut command = entry.command.clone();
        command.push(path.to_string_lossy().into_owned());
        Some(Opener {
            command,
            is_in_terminal: entry.is_in_terminal,
        })
    }

    fn entry_for(&self, class: &str) -> Option<&Entry> {
        if class.is_empty() {
            return None;
        }
        let with = |is_it: fn(&Entry, &str) -> bool| {
            let mut own = self.0.iter();
            own.find(|entry| is_it(entry, class))
        };
        with(|entry, class| entry.id.eq_ignore_ascii_case(class))
            .or_else(|| with(|entry, class| entry.class.eq_ignore_ascii_case(class)))
    }
}

impl Opener {
    pub fn usual(path: &Path) -> Self {
        Self {
            command: vec!["xdg-open".into(), path.to_string_lossy().into_owned()],
            is_in_terminal: false,
        }
    }

    pub fn of_text(path: &Path) -> Self {
        let mut ask = Command::new("xdg-mime");
        let answer = ask.args(["query", "default", "text/plain"]).output();
        let answer = answer.map(|answer| answer.stdout).unwrap_or_default();
        let answer = String::from_utf8_lossy(&answer);
        let id = answer.trim().trim_end_matches(".desktop");
        let opener = Entries::read().opener(id, path);
        opener.unwrap_or_else(|| Self::usual(path))
    }
}

impl Launch {
    pub fn of(id: Option<u32>, usual: &[String]) -> Self {
        let folder = id.and_then(|id| fs::read_link(format!("/proc/{id}/cwd")).ok());
        let own = id.map(words_of).unwrap_or_default();
        let from = folder.as_deref().unwrap_or(Path::new("/"));
        let program = usual.first().and_then(|word| file_of(word, Path::new("/")));
        let is_whole = !own
            .iter()
            .any(|word| word == SERVICE || word.starts_with(PART));
        let is_same = is_whole
            && program.is_some()
            && own
                .iter()
                .take(2)
                .any(|word| file_of(word, from) == program);
        Self {
            command: if is_same { own } else { usual.to_vec() },
            folder: folder.filter(|folder| is_same && folder != Path::new("/")),
            is_told: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split(' ').map(str::to_owned).collect()
    }

    #[test]
    fn desktop_entries_are_read() {
        let text = "[Desktop Entry]\nName=Mail\nIcon=mail-icon\nExec=env A=1 \"/opt/my mail/mail\" --open=%% %U\nStartupWMClass = Mail-App\n[Desktop Action new]\nExec=other\n";
        let entry = Entry::read("mail", text).unwrap();
        assert_eq!(
            entry.command,
            ["env", "A=1", "/opt/my mail/mail", "--open=%"]
        );
        assert_eq!(entry.class, "Mail-App");
        let editor = "[Desktop Entry]\nExec=micro %F\nTerminal=true\n";
        let editor = Entries(vec![Entry::read("micro", editor).unwrap()]);
        let opener = editor.opener("micro", Path::new("/a b.css")).unwrap();
        assert_eq!(opener.command, ["micro", "/a b.css"]);
        assert!(opener.is_in_terminal && editor.opener("", Path::new("/a")).is_none());
        let all = Entries(vec![entry]);
        assert!(all.command_for("mail").is_some());
        assert_eq!(all.icon_for("mail"), Some("mail-icon"));
        assert!(all.command_for("mail-app").is_some());
        assert!(all.command_for("").is_none());
        assert!(all.command_for("other").is_none());
        assert!(Entry::read("gone", "[Desktop Entry]\nExec=a\nHidden=true").is_none());
        assert!(Entry::read("empty", "[Desktop Entry]\nName=a").is_none());
        assert_eq!(
            split(&unescaped(r#"a "b \\"c" d\\se"#)),
            ["a", "b \"c", "d\\se"]
        );
    }

    #[test]
    fn programs_are_named() {
        let name = |line: &str| name_of(&words(line));
        assert_eq!(name("/usr/bin/discord --url"), Some("discord".into()));
        assert_eq!(name("env WINEPREFIX=/a wine b.exe"), Some("wine".into()));
        assert_eq!(name(""), None);
        assert_eq!(
            names_in_line("sleep 5; exec 'steam' -silent & A=1 /opt/a/b"),
            ["sleep", "steam", "b"]
        );
    }

    #[test]
    fn a_program_starts_again_with_its_own_words() {
        let mut child = Command::new("sleep").arg("60").spawn().unwrap();
        let id = child.id();
        while words_of(id) != ["sleep", "60"] {
            std::thread::yield_now();
        }
        let own = Launch::of(Some(id), &words("/usr/bin/sleep 1"));
        let other = Launch::of(Some(id), &words("/usr/bin/true 1"));
        let line = line_of(id);
        let mains = mains_of(id, "sleep");
        let children = children_of(std::process::id());
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(own.command, ["sleep", "60"]);
        assert_eq!(own.folder, std::env::current_dir().ok());
        assert_eq!(other.command, ["/usr/bin/true", "1"]);
        assert_eq!(other.folder, None);
        assert_eq!(line, [id]);
        assert_eq!(mains, [id]);
        assert!(children.contains(&id));
        assert_eq!(Launch::of(None, &words("a b")).command, ["a", "b"]);
    }

    #[test]
    fn a_program_that_moved_to_the_root_starts_in_the_usual_folder() {
        let mut sleep = Command::new("sleep");
        let mut child = sleep.arg("61").current_dir("/").spawn().unwrap();
        let own = Launch::of(Some(child.id()), &words("/usr/bin/sleep 1"));
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(own.folder, None);
    }
}
