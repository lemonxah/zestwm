use crate::control::{folder, names};
use crate::memory::hide_drivers;
use crate::places::Arrangement;
use crate::programs::{Entries, Launch, children_of, mains_of, name_of};
use crate::session::is_done_soon;
use crate::shutdown::{Program, run_last};
use crate::state::{Client, State};
use crate::text;
use crate::watch::{after_crash, begin};
use crate::windows::surface_of;
use rustix::process::{Pid, WaitOptions, waitpid};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::{ClientId, DisconnectReason};
use std::collections::HashSet;
use std::fs;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, OnceLock};

static OWN: OnceLock<PathBuf> = OnceLock::new();

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Last {
    #[default]
    Nothing,
    Run(String),
    Restart,
    Failed(String),
}

pub fn prepare() {
    if let Ok(own) = std::env::current_exe() {
        OWN.get_or_init(|| own);
    }
}

fn file() -> Option<PathBuf> {
    Some(folder()?.join(format!("{}.restart", std::process::id())))
}

fn check(program: &Path) -> Result<(), String> {
    let name = program.display();
    let mut child = Command::new(program)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .map_err(|error| format!("{name}: {error}"))?;
    let is_done = is_done_soon(&mut child);
    if !is_done {
        let _ = child.kill();
    }
    match child.wait() {
        Ok(status) if is_done && status.success() => Ok(()),
        Ok(_) => Err(format!("{name} does not start")),
        Err(error) => Err(format!("{name}: {error}")),
    }
}

fn wait_for_children() {
    for id in children_of(std::process::id()) {
        let id = id.try_into().ok().and_then(Pid::from_raw);
        std::thread::spawn(move || id.map(|id| waitpid(Some(id), WaitOptions::empty())));
    }
}

fn before_a_restart() -> Option<Arrangement> {
    let file = file()?;
    let written = fs::read(&file).ok()?;
    let _ = fs::remove_file(&file);
    wait_for_children();
    serde_json::from_slice(&written)
        .inspect_err(|error| eprintln!("zestwm: the windows do not return: {error}"))
        .ok()
}

pub fn before() -> Result<Option<Arrangement>, String> {
    let before = before_a_restart().map_or_else(after_crash, |before| Ok(Some(before)))?;
    begin();
    Ok(before)
}

impl Last {
    pub fn run(self) -> Result<(), String> {
        match self {
            Self::Nothing => Ok(()),
            Self::Failed(error) => Err(error),
            Self::Run(command) => {
                run_last(&command);
                Ok(())
            }
            Self::Restart => {
                let program = OWN.get().ok_or("the program is not known")?;
                let mut words = std::env::args_os();
                let mut again = Command::new(program);
                if let Some(name) = words.next() {
                    again.arg0(name);
                }
                hide_drivers(&mut again);
                let error = again.args(words).exec();
                if let Some(file) = file() {
                    let _ = fs::remove_file(file);
                }
                Err(format!("{}: {error}", program.display()))
            }
        }
    }
}

impl State {
    pub(crate) fn remember_command(&mut self, id: &str, command: &[String]) -> Result<(), String> {
        let id: u32 = id.parse().map_err(|_| format!("{id} is not a number"))?;
        let program = Program::of(id).ok_or_else(|| format!("there is no process {id}"))?;
        self.told_commands
            .retain(|_, (program, _)| program.is_running());
        let command = Launch {
            command: command.to_vec(),
            folder: None,
            is_told: true,
        };
        self.told_commands.insert(id, (program, command));
        Ok(())
    }

    pub(crate) fn restart(&mut self) -> Result<(), String> {
        if self.is_locked() {
            return Err("the screen is locked".into());
        }
        if self.is_shutting_down() {
            return Err("the session ends already".into());
        }
        check(OWN.get().ok_or("this session cannot start again")?)?;
        let file = file().ok_or("XDG_RUNTIME_DIR is not set")?;
        let written = serde_json::to_string(&self.arrangement()).map_err(text)?;
        fs::write(&file, written).map_err(text)?;
        self.leave_for(Last::Restart)?;
        self.remember_mains();
        self.cut_off();
        Ok(())
    }

    fn remember_mains(&mut self) {
        let entries = Entries::read();
        let mut mains = Vec::new();
        for pane in &self.panes {
            let (_, class) = names(&pane.window);
            let name = entries.command_for(&class).and_then(name_of);
            if let (Some(name), Some(id)) = (name, self.program_of(&pane.window)) {
                mains.extend(mains_of(id, &name));
            }
        }
        self.wait_for_programs(mains);
    }

    pub(crate) fn cut_off(&mut self) {
        let display = self.display.backend_handle();
        let waiting = self.waiting.iter().map(|waiting| &waiting.window);
        let windows = self.panes.iter().map(|pane| &pane.window).chain(waiting);
        let own = windows.filter(|window| window.is_wayland());
        let own = own.filter_map(|window| Some(surface_of(window)?.client()?.id()));
        let clients: HashSet<ClientId> = own.collect();
        let x11 = self.x11_client.take().map(|client| client.id());
        for client in clients.into_iter().chain(x11) {
            display.kill_client(client, DisconnectReason::ConnectionClosed);
        }
        if let Ok((own, _)) = UnixStream::pair() {
            let _ = self.display.insert_client(own, Arc::new(Client::default()));
        }
    }
}
