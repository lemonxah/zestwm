use crate::lens::font;
use crate::restart::{self, Last};
use crate::state::State;
use crate::text;
use crate::watch::{end_programs, has_crashed};
use crate::{config, control};
use smithay::backend::input::InputTime;
use smithay::backend::libinput::LibinputSessionInterface;
use smithay::backend::session::libseat::{LibSeatSession, LibSeatSessionNotifier};
use smithay::backend::session::{Event, Session};
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::{EventLoop, Interest, Mode, PostAction};
use smithay::reexports::input::{AccelProfile, Device, Libinput};
use smithay::reexports::wayland_server::Display;
use std::ffi::OsString;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const SIZE: (i32, i32) = (1280, 800);
const PATIENCE: Duration = Duration::from_secs(5);
const LOOK_AGAIN: Duration = Duration::from_millis(10);
const SEAT_AGAIN: Duration = Duration::from_millis(200);
const TARGET: &str = "zestwm-session.target";
const TOLD: [&str; 5] = [
    "WAYLAND_DISPLAY",
    "DISPLAY",
    "XDG_CURRENT_DESKTOP",
    "XDG_SESSION_TYPE",
    control::VARIABLE,
];
const LEFT_BY_OTHERS: [&str; 2] = ["HYPRLAND_INSTANCE_SIGNATURE", "HYPRLAND_CMD"];

pub(crate) fn is_done_soon(child: &mut Child) -> bool {
    let end = Instant::now() + PATIENCE;
    while matches!(child.try_wait(), Ok(None)) {
        if Instant::now() > end {
            return false;
        }
        std::thread::sleep(LOOK_AGAIN);
    }
    true
}

fn finish(mut command: Command) {
    let name = command.get_program().to_string_lossy().into_owned();
    let started = command.stdin(Stdio::null()).stdout(Stdio::null()).spawn();
    let mut child = match started {
        Ok(child) => child,
        Err(error) => {
            eprintln!("zestwm: {name}: {error}");
            return;
        }
    };
    if !is_done_soon(&mut child) {
        eprintln!("zestwm: {name} does not answer");
        let _ = child.kill();
        let _ = child.wait();
    }
}

fn systemctl(words: &[&str]) -> Command {
    let mut command = Command::new("systemctl");
    command.arg("--user").args(words);
    command
}

fn start_services(mut tell: Command, names: &[String]) {
    tell.args(["--systemd"]).args(TOLD).args(names);
    finish(tell);
    let mut forget = systemctl(&["unset-environment"]);
    forget.args(LEFT_BY_OTHERS);
    finish(forget);
    finish(systemctl(&["start", TARGET]));
}

fn end_services() {
    finish(systemctl(&["stop", TARGET]));
    let mut forget = systemctl(&["unset-environment"]);
    forget.args(["WAYLAND_DISPLAY", "DISPLAY", control::VARIABLE]);
    finish(forget);
}

impl State {
    pub(crate) fn begin(&self, command: &[OsString]) {
        let again = self.again();
        let left = self.left_by_a_crash();
        let first = self.command(command).filter(|_| again.is_none());
        if self.graphics.is_none() {
            let started = self.started.clone();
            let run = move || {
                end_programs(&left);
                first.map(|command| started.run(command));
                if let Some(again) = again {
                    again.run(&started);
                }
            };
            if self.follows_a_crash() {
                std::thread::spawn(run);
            } else {
                run();
            }
            return;
        }
        let Some(tell) = self.command(&["dbus-update-activation-environment"]) else {
            return;
        };
        let startup = self.config.startup.iter();
        let programs: Vec<Command> = startup
            .filter(|(name, _)| !self.is_replaced(name))
            .filter_map(|(_, line)| self.command(&["sh", "-c", line]))
            .chain(first)
            .collect();
        let names: Vec<String> = self.config.environment.keys().cloned().collect();
        let started = self.started.clone();
        let follows_a_crash = self.follows_a_crash();
        std::thread::spawn(move || {
            if follows_a_crash {
                finish(systemctl(&["stop", TARGET]));
                end_programs(&left);
            }
            start_services(tell, &names);
            for command in programs {
                started.run(command);
            }
            if let Some(again) = again {
                again.run(&started);
            }
        });
    }

    pub(crate) fn tune(&self, device: &mut Device) {
        let own = &self.config.pointer;
        if device.config_accel_is_available() {
            let _ = device.config_accel_set_speed(f64::from(own.speed) / 100.0);
            let profile = if own.acceleration {
                AccelProfile::Adaptive
            } else {
                AccelProfile::Flat
            };
            let _ = device.config_accel_set_profile(profile);
        }
        let is_touchpad = device.config_tap_finger_count() > 0;
        if device.config_scroll_has_natural_scroll() {
            let natural = if is_touchpad {
                own.touchpad_natural_scroll
            } else {
                own.natural_scroll
            };
            let _ = device.config_scroll_set_natural_scroll_enabled(natural);
        }
        if is_touchpad {
            let _ = device.config_tap_set_enabled(own.tap);
        }
        if device.config_left_handed_is_available() {
            let _ = device.config_left_handed_set(own.left_handed);
        }
    }

    pub(crate) fn tune_devices(&mut self) {
        let mut devices = std::mem::take(&mut self.devices);
        for device in &mut devices {
            self.tune(device);
        }
        self.devices = devices;
    }

    fn start_input(
        &mut self,
        session: &LibSeatSession,
        notifier: LibSeatSessionNotifier,
    ) -> Result<(), String> {
        let interface = LibinputSessionInterface::from(session.clone());
        let mut library = Libinput::new_with_udev(interface);
        library
            .udev_assign_seat(&session.seat())
            .map_err(|()| "libinput does not open the seat")?;
        let mut reader = library.clone();
        let source = Generic::new(library.clone(), Interest::READ, Mode::Level);
        self.handle
            .insert_source(source, move |_, _, state| {
                state.hear(&mut reader);
                Ok(PostAction::Continue)
            })
            .map_err(text)?;
        let mut first = library.clone();
        self.handle
            .insert_source(Timer::immediate(), move |_, (), state| {
                state.hear(&mut first);
                TimeoutAction::Drop
            })
            .map_err(text)?;
        self.handle
            .insert_source(notifier, move |event, (), state| match event {
                Event::PauseSession => {
                    library.suspend();
                    state.release_keys();
                    state.lift_all(InputTime::now());
                    state.pause();
                    state.hear(&mut library);
                }
                Event::ActivateSession => {
                    if library.resume().is_err() {
                        eprintln!("zestwm: the input devices do not return");
                    }
                    state.resume();
                    state.hear(&mut library);
                }
            })
            .map(drop)
            .map_err(text)
    }
}

fn open_seat() -> Result<(LibSeatSession, LibSeatSessionNotifier), String> {
    let start = Instant::now();
    loop {
        match LibSeatSession::new() {
            Ok(opened) => return Ok(opened),
            Err(_) if has_crashed() && start.elapsed() < PATIENCE => {
                std::thread::sleep(SEAT_AGAIN);
            }
            Err(error) => {
                return Err(format!(
                    "the screen and the keyboard are not free, start it from the login screen or a console: {error}"
                ));
            }
        }
    }
}

pub fn run(command: Vec<OsString>) -> Result<Last, String> {
    let (session, notifier) = open_seat()?;
    let mut events: EventLoop<'static, State> = EventLoop::try_new().map_err(text)?;
    let display: Display<State> = Display::new().map_err(text)?;
    let mut state = State::new(&events, display, SIZE.into(), 1.0)?;
    let before = restart::before()?;
    state.listen_like(before.as_ref())?;
    if let (Some(folder), Some(display)) = (control::folder(), state.socket.clone()) {
        state.offer_control(&folder, &display)?;
    }
    state.offer_settings(config::file())?;
    state.start_graphics(&session)?;
    state.start_input(&session, notifier)?;
    if let Some(before) = before {
        state.take_up(before)?;
    }
    state.start_x11(command);
    std::thread::spawn(font);
    let ended = events.run(None, &mut state, State::refresh);
    let last = state.last(ended);
    drop(state);
    end_services();
    Ok(last)
}
