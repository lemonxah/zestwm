use crate::control::close;
use crate::memory::hide_drivers;
use crate::restart::Last;
use crate::session::is_done_soon;
use crate::state::State;
use crate::{text, watch};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal};
use smithay::desktop::{Window, WindowSurface};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::{Error, RegistrationToken};
use smithay::reexports::wayland_server::Resource;
use std::os::fd::OwnedFd;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

const LOOK_AGAIN: Duration = Duration::from_millis(100);
const SHOWN_AFTER: Duration = Duration::from_secs(1);
const GIVEN_UP_AFTER: Duration = Duration::from_secs(60);
const TOLD_AFTER: Duration = Duration::from_secs(2);
const LEFT_AFTER: Duration = Duration::from_secs(7);
const LEFT_BEFORE_A_RESTART: Duration = Duration::from_secs(15);

pub(crate) struct Program {
    id: u32,
    process: OwnedFd,
    is_told: bool,
}

#[derive(Clone, Default)]
pub(crate) struct Started(Arc<Mutex<Vec<Program>>>);

#[derive(Default)]
struct Course {
    windows: Option<usize>,
    since: Option<Instant>,
    is_told: bool,
    is_restart: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Wait,
    ShowWindow,
    GiveUp,
    EndBackground,
    EndPrograms,
    End,
}

pub(crate) struct Shutdown {
    after: Last,
    programs: Vec<Program>,
    course: Course,
    timer: RegistrationToken,
}

impl Program {
    pub fn of(id: u32) -> Option<Self> {
        if id == std::process::id() {
            return None;
        }
        let pid = Pid::from_raw(id.try_into().ok()?)?;
        let process = pidfd_open(pid, PidfdFlags::empty()).ok()?;
        Some(Self {
            id,
            process,
            is_told: false,
        })
    }

    pub fn id(&self) -> u32 {
        self.id
    }

    pub fn is_running(&self) -> bool {
        let mut ended = [PollFd::new(&self.process, PollFlags::IN)];
        matches!(poll(&mut ended, Some(&Timespec::default())), Ok(0))
    }

    pub fn end(&mut self) {
        if !std::mem::replace(&mut self.is_told, true) {
            let _ = pidfd_send_signal(&self.process, Signal::TERM);
        }
    }
}

impl Started {
    fn known(&self) -> std::sync::MutexGuard<'_, Vec<Program>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn ids(&self) -> Vec<u32> {
        let mut known = self.known();
        known.retain(Program::is_running);
        known.iter().map(Program::id).collect()
    }

    pub fn run(&self, mut command: Command) -> Option<u32> {
        let name = command.get_program().to_string_lossy().into_owned();
        match command.spawn() {
            Ok(mut child) => {
                let id = child.id();
                let mut known = self.known();
                known.retain(Program::is_running);
                known.extend(Program::of(id));
                drop(known);
                std::thread::spawn(move || child.wait());
                Some(id)
            }
            Err(error) => {
                eprintln!("zestwm: {name}: {error}");
                None
            }
        }
    }
}

impl Course {
    fn next(&mut self, windows: usize, are_running: bool, now: Instant) -> Step {
        if self.windows != Some(windows) {
            *self = Self {
                windows: Some(windows),
                since: Some(now),
                is_told: false,
                is_restart: self.is_restart,
            };
            return if windows > 0 {
                Step::Wait
            } else {
                Step::EndBackground
            };
        }
        let waited = self.since.map_or(Duration::ZERO, |since| now - since);
        let (told_after, telling, given_up_after, giving_up) = if windows > 0 {
            (SHOWN_AFTER, Step::ShowWindow, GIVEN_UP_AFTER, Step::GiveUp)
        } else if are_running {
            let left_after = if self.is_restart {
                LEFT_BEFORE_A_RESTART
            } else {
                LEFT_AFTER
            };
            (TOLD_AFTER, Step::EndPrograms, left_after, Step::End)
        } else {
            return Step::End;
        };
        if waited >= given_up_after {
            giving_up
        } else if waited >= told_after && !self.is_told {
            self.is_told = true;
            telling
        } else {
            Step::Wait
        }
    }
}

impl Shutdown {
    fn remember(&mut self, id: u32) {
        if self.programs.iter().all(|known| known.id != id) {
            self.programs.extend(Program::of(id));
        }
    }
}

impl State {
    pub(crate) fn shut_down(&mut self, after: Option<String>) -> Result<(), String> {
        if self.is_restarting() {
            return Err("zestwm restarts already".into());
        }
        self.leave_for(after.map_or(Last::Nothing, Last::Run))?;
        for pane in &self.panes {
            close(&pane.window);
        }
        Ok(())
    }

    pub(crate) fn leave_for(&mut self, after: Last) -> Result<(), String> {
        let timer = self
            .handle
            .insert_source(Timer::from_duration(LOOK_AGAIN), |_, (), state| {
                state.go_on_with_shutdown()
            })
            .map_err(text)?;
        let before = self.stop_shutdown();
        self.shutdown = Some(Shutdown {
            course: Course {
                is_restart: after == Last::Restart,
                ..Course::default()
            },
            after,
            programs: before.map(|before| before.programs).unwrap_or_default(),
            timer,
        });
        self.remember_programs();
        Ok(())
    }

    pub(crate) fn is_restarting(&self) -> bool {
        let mut shutdown = self.shutdown.iter();
        shutdown.any(|shutdown| shutdown.after == Last::Restart)
    }

    fn stop_shutdown(&mut self) -> Option<Shutdown> {
        let shutdown = self.shutdown.take()?;
        self.handle.remove(shutdown.timer);
        Some(shutdown)
    }

    pub(crate) fn cancel_shutdown(&mut self) -> Result<(), String> {
        if self.is_restarting() {
            return Err("the windows are closed already, zestwm restarts".into());
        }
        let stopped = self.stop_shutdown();
        stopped.map(drop).ok_or("there is no shutdown".into())
    }

    pub fn is_shutting_down(&self) -> bool {
        self.shutdown.is_some()
    }

    pub(crate) fn program_of(&self, window: &Window) -> Option<u32> {
        match window.underlying_surface() {
            WindowSurface::Wayland(toplevel) => {
                let client = toplevel.wl_surface().client()?;
                let about = client.get_credentials(&self.display).ok()?;
                about.pid.try_into().ok()
            }
            WindowSurface::X11(surface) => surface.get_client_pid().ok(),
        }
    }

    fn remember_programs(&mut self) {
        let programs: Vec<u32> = self
            .panes
            .iter()
            .filter_map(|pane| self.program_of(&pane.window))
            .collect();
        self.wait_for_programs(programs);
    }

    pub(crate) fn wait_for_programs(&mut self, programs: Vec<u32>) {
        if let Some(shutdown) = &mut self.shutdown {
            programs.into_iter().for_each(|id| shutdown.remember(id));
        }
    }

    fn go_on_with_shutdown(&mut self) -> TimeoutAction {
        if self.is_restarting() && !self.panes.is_empty() {
            self.cut_off();
        }
        let windows = self.panes.len();
        let Some(shutdown) = &mut self.shutdown else {
            return TimeoutAction::Drop;
        };
        let known = shutdown.course.windows;
        let are_running = shutdown.programs.iter().any(Program::is_running);
        match shutdown.course.next(windows, are_running, Instant::now()) {
            Step::Wait if known != Some(windows) => self.remember_programs(),
            Step::Wait => {}
            Step::ShowWindow => {
                if self.focused().is_none()
                    && let Some(window) = self.recent.last().cloned()
                {
                    self.show(&window);
                }
            }
            Step::GiveUp => {
                eprintln!("zestwm: the session goes on, windows that did not close: {windows}");
                self.shutdown = None;
                return TimeoutAction::Drop;
            }
            Step::EndBackground => {
                for mut program in self.started.known().drain(..) {
                    if shutdown.programs.iter().all(|known| known.id != program.id) {
                        program.end();
                        shutdown.programs.push(program);
                    }
                }
            }
            Step::EndPrograms => shutdown.programs.iter_mut().for_each(Program::end),
            Step::End => {
                self.signal.stop();
                return TimeoutAction::Drop;
            }
        }
        TimeoutAction::ToDuration(LOOK_AGAIN)
    }

    pub(crate) fn last(&mut self, ended: Result<(), Error>) -> Last {
        if let Err(error) = ended {
            return Last::Failed(error.to_string());
        }
        let after = self.shutdown.take().map(|shutdown| shutdown.after);
        let after = after.unwrap_or_default();
        if after != Last::Restart {
            watch::forget();
        }
        after
    }
}

pub(crate) fn run_last(command: &str) {
    let mut last = Command::new("sh");
    last.args(["-c", command]).stdin(Stdio::null());
    hide_drivers(&mut last);
    match last.spawn() {
        Ok(mut child) => {
            is_done_soon(&mut child);
        }
        Err(error) => eprintln!("zestwm: {command}: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn windows_are_waited_for_and_shown_once() {
        let (mut course, start) = (Course::default(), Instant::now());
        assert_eq!(course.next(2, true, start), Step::Wait);
        assert_eq!(course.next(2, true, start + SECOND / 2), Step::Wait);
        assert_eq!(course.next(2, true, start + SECOND), Step::ShowWindow);
        assert_eq!(course.next(2, true, start + 2 * SECOND), Step::Wait);
        let later = start + 50 * SECOND;
        assert_eq!(course.next(1, true, later), Step::Wait);
        assert_eq!(course.next(1, true, later + SECOND), Step::ShowWindow);
        assert_eq!(course.next(1, true, later + 59 * SECOND), Step::Wait);
        assert_eq!(course.next(1, true, later + 60 * SECOND), Step::GiveUp);
    }

    #[test]
    fn programs_without_windows_get_time_to_end() {
        let (mut course, start) = (Course::default(), Instant::now());
        assert_eq!(course.next(0, true, start), Step::EndBackground);
        assert_eq!(course.next(0, true, start + SECOND), Step::Wait);
        assert_eq!(course.next(0, true, start + 2 * SECOND), Step::EndPrograms);
        assert_eq!(course.next(0, true, start + 3 * SECOND), Step::Wait);
        assert_eq!(course.next(1, true, start + 4 * SECOND), Step::Wait);
        assert_eq!(
            course.next(0, true, start + 9 * SECOND),
            Step::EndBackground
        );
        assert_eq!(course.next(0, true, start + 16 * SECOND), Step::End);
        assert_eq!(course.next(0, false, start + 10 * SECOND), Step::End);
    }

    #[test]
    fn programs_get_more_time_before_a_restart() {
        let start = Instant::now();
        let mut course = Course {
            is_restart: true,
            ..Course::default()
        };
        assert_eq!(course.next(0, true, start), Step::EndBackground);
        assert_eq!(course.next(0, true, start + 2 * SECOND), Step::EndPrograms);
        assert_eq!(course.next(0, true, start + 14 * SECOND), Step::Wait);
        assert_eq!(course.next(0, true, start + 15 * SECOND), Step::End);
        assert_eq!(course.next(0, false, start + 3 * SECOND), Step::End);
    }

    #[test]
    fn programs_are_ended_and_never_zestwm_itself() {
        assert!(Program::of(std::process::id()).is_none());
        assert!(Program::of(0).is_none());
        let started = Started::default();
        let mut sleep = Command::new("sleep");
        sleep.arg("60");
        assert!(started.run(sleep).is_some());
        let mut program = started.known().pop().unwrap();
        assert!(program.is_running());
        program.end();
        let start = Instant::now();
        while program.is_running() && start.elapsed() < 10 * SECOND {
            std::thread::sleep(LOOK_AGAIN / 10);
        }
        assert!(!program.is_running());
    }
}
