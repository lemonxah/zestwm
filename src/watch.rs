use crate::control::{folder, make_folder, names};
use crate::layouts::Tiles;
use crate::places::Arrangement;
use crate::programs::{Entries, started_at};
use crate::shutdown::Program;
use crate::state::State;
use crate::tree::Area;
use crate::watched::{VARIABLE, Watched};
use rustix::process::{Pid, Signal, getppid, set_parent_process_death_signal};
use serde::{Deserialize, Serialize};
use smithay::desktop::Window;
use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

const FRESH_FOR: Duration = Duration::from_secs(30);
const LOOK_AGAIN: Duration = Duration::from_millis(50);
const TOLD_AFTER: Duration = Duration::from_secs(2);
const LEFT_AFTER: Duration = Duration::from_secs(7);

static WATCHED: OnceLock<Option<Watched>> = OnceLock::new();

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Left {
    id: u32,
    since: u64,
}

#[derive(Serialize, Deserialize)]
enum Kept {
    Locked,
    Open(Arrangement),
}

type Stands = (u64, u32, [bool; 4], Area, Option<u64>);

#[derive(PartialEq)]
struct Standing {
    windows: Vec<Stands>,
    tiles: Vec<(u32, String, Tiles<u64>)>,
    screens: Vec<(String, u32)>,
    focused: Option<u64>,
    programs: Vec<u32>,
    commands: usize,
}

type Known = Arc<Mutex<Option<(BTreeSet<String>, Arc<Entries>)>>>;

pub(crate) struct Watch {
    file: PathBuf,
    crashes: u32,
    standing: Option<(Standing, Instant)>,
    is_locked: bool,
    entries: Known,
    asked: Option<BTreeSet<String>>,
}

fn read(text: &str) -> Option<Watched> {
    let (by, crashes) = text.split_once(' ')?;
    Some(Watched {
        by: by.parse().ok()?,
        crashes: crashes.parse().ok()?,
    })
}

pub fn prepare() {
    let own = || {
        let watched = read(&std::env::var(VARIABLE).ok()?)?;
        let is_own = || {
            getppid()
                .map(Pid::as_raw_nonzero)
                .map(|id| id.get().cast_unsigned())
                == Some(watched.by)
        };
        if !is_own() {
            return None;
        }
        let _ = set_parent_process_death_signal(Some(Signal::TERM));
        if !is_own() {
            std::process::exit(0);
        }
        Some(watched)
    };
    WATCHED.get_or_init(own);
}

fn watched() -> Option<Watched> {
    WATCHED.get().copied().flatten()
}

fn file() -> Option<PathBuf> {
    Some(folder()?.join(format!("{}.kept", watched()?.by)))
}

pub(crate) fn has_crashed() -> bool {
    watched().is_some_and(|watched| watched.crashes > 0)
}

pub(crate) fn after_crash() -> Result<Option<Arrangement>, String> {
    let (Some(watched), Some(file)) = (watched(), file()) else {
        return Ok(None);
    };
    let written = fs::read(&file);
    let _ = fs::remove_file(&file);
    if watched.crashes == 0 {
        return Ok(None);
    }
    let written = written.map_err(|_| "the session was over before the crash")?;
    match serde_json::from_slice(&written) {
        Ok(Kept::Open(arrangement)) if watched.crashes == 1 => Ok(Some(arrangement)),
        Ok(Kept::Open(arrangement)) => Ok(Some(arrangement.without_windows())),
        Ok(Kept::Locked) => Err("the screen was locked during the crash, the session ends".into()),
        Err(error) => Err(format!(
            "the windows before the crash are not known: {error}"
        )),
    }
}

pub(crate) fn begin() {
    if let Some(file) = file().filter(|file| !file.exists())
        && let Err(error) = write(&file, &Kept::Open(Arrangement::default()))
    {
        eprintln!("zestwm: {}: {error}", file.display());
    }
}

pub fn forget() {
    if let Some(file) = file() {
        let _ = fs::remove_file(file);
    }
}

fn write(file: &Path, kept: &Kept) -> std::io::Result<()> {
    file.parent().map_or(Ok(()), make_folder)?;
    let new = file.with_extension("new");
    let mut written = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&new)?;
    written.write_all(&serde_json::to_vec(kept)?)?;
    drop(written);
    fs::rename(new, file)
}

pub(crate) fn end_programs(left: &[Left]) {
    let is_same = |one: &&Left| started_at(one.id) == Some(one.since);
    let own = left.iter().filter(is_same);
    let mut programs: Vec<Program> = own.filter_map(|one| Program::of(one.id)).collect();
    let start = Instant::now();
    while programs.iter().any(Program::is_running) && start.elapsed() < LEFT_AFTER {
        if start.elapsed() >= TOLD_AFTER {
            programs.iter_mut().for_each(Program::end);
        }
        std::thread::sleep(LOOK_AGAIN);
    }
}

impl Left {
    fn of(id: u32) -> Option<Self> {
        let since = started_at(id)?;
        Some(Self { id, since })
    }
}

impl Watch {
    pub fn new() -> Option<Self> {
        Some(Self {
            file: file()?,
            crashes: watched()?.crashes,
            standing: None,
            is_locked: false,
            entries: Known::default(),
            asked: None,
        })
    }

    fn known_entries(&mut self, classes: BTreeSet<String>) -> Option<Arc<Entries>> {
        let known = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((of, entries)) = known.as_ref()
            && classes.is_subset(of)
        {
            return Some(entries.clone());
        }
        drop(known);
        if self.asked.as_ref() != Some(&classes) {
            self.asked = Some(classes.clone());
            let known = self.entries.clone();
            std::thread::spawn(move || {
                let entries = Arc::new(Entries::read());
                *known.lock().unwrap_or_else(PoisonError::into_inner) = Some((classes, entries));
            });
        }
        None
    }

    fn keep(&self, kept: &Kept) {
        if let Err(error) = write(&self.file, kept) {
            eprintln!("zestwm: {}: {error}", self.file.display());
            let _ = fs::remove_file(&self.file);
        }
    }
}

impl State {
    fn standing(&self) -> Standing {
        let id = |window: &Window| self.pane(window).map(|pane| pane.id);
        let windows = self.panes.iter().map(|pane| {
            (
                pane.id,
                pane.space,
                [
                    pane.is_in_tree(),
                    pane.is_fullscreen,
                    pane.is_large,
                    pane.tiles_again,
                ],
                pane.floating(),
                pane.aside,
            )
        });
        let spaces = self.spaces.iter();
        Standing {
            windows: windows.collect(),
            tiles: spaces
                .map(|space| (space.number, space.home.to_string(), space.tiles.mapped(id)))
                .collect(),
            screens: self
                .monitors
                .iter()
                .map(|monitor| (monitor.name.to_string(), monitor.space))
                .collect(),
            focused: self.focused().and_then(id),
            programs: self.started.ids(),
            commands: self.told_commands.len(),
        }
    }

    fn left_after_a_crash(&self) -> Vec<Left> {
        let windows = self.panes.iter();
        let mut ids: BTreeSet<u32> = windows
            .filter_map(|pane| self.program_of(&pane.window))
            .collect();
        ids.extend(self.started.ids());
        ids.into_iter().filter_map(Left::of).collect()
    }

    pub(crate) fn keep_for_a_crash(&mut self) {
        if self.is_shutting_down() || self.is_locked() {
            return;
        }
        let Some(mut watch) = self.watch.take() else {
            return;
        };
        let standing = self.standing();
        let is_known = watch.standing.as_ref().is_some_and(|(known, since)| {
            *known == standing && since.elapsed() < FRESH_FOR && !watch.is_locked
        });
        if !is_known {
            let classes = self.panes.iter().map(|pane| names(&pane.window).1);
            if let Some(entries) = watch.known_entries(classes.collect()) {
                let mut arrangement = self.arrangement_from(&entries);
                arrangement.left = self.left_after_a_crash();
                watch.keep(&Kept::Open(arrangement));
                watch.standing = Some((standing, Instant::now()));
                watch.is_locked = false;
            }
        }
        self.watch = Some(watch);
    }

    pub(crate) fn keep_the_lock(&mut self) {
        if let Some(watch) = &mut self.watch {
            watch.is_locked = true;
            watch.keep(&Kept::Locked);
        }
    }

    pub(crate) fn follows_a_crash(&self) -> bool {
        self.watch.as_ref().is_some_and(|watch| watch.crashes > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn the_count_of_crashes_is_read() {
        let watched = Watched { by: 71, crashes: 2 };
        assert_eq!(read(&watched.written()), Some(watched));
        for wrong in ["", "71", "71 x", "x 2"] {
            assert_eq!(read(wrong), None);
        }
    }

    #[test]
    fn programs_of_the_crashed_session_are_ended() {
        let mut sleep = Command::new("sleep").arg("60").spawn().unwrap();
        let own = Left::of(sleep.id()).unwrap();
        let other = Left {
            since: own.since + 1,
            ..own
        };
        end_programs(&[other]);
        assert!(sleep.try_wait().unwrap().is_none());
        let waited = std::thread::spawn(move || sleep.wait());
        end_programs(&[own]);
        assert!(!waited.join().unwrap().unwrap().success());
    }

    #[test]
    fn only_the_user_can_read_what_is_kept() {
        use std::os::unix::fs::PermissionsExt;
        let name = format!("zestwm-kept-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let file = folder.join("1.kept");
        write(&file, &Kept::Open(Arrangement::default())).unwrap();
        let mode = |of: &Path| fs::metadata(of).unwrap().permissions().mode() & 0o777;
        let modes = [mode(&folder), mode(&file)];
        let read: Kept = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        fs::remove_dir_all(&folder).unwrap();
        assert_eq!(modes, [0o700, 0o600]);
        assert!(matches!(read, Kept::Open(_)));
    }
}
