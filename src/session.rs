use crate::lens::font;
use crate::state::State;
use crate::text;
use crate::{config, control};
use smithay::backend::input::InputEvent;
use smithay::backend::libinput::{LibinputInputBackend, LibinputSessionInterface};
use smithay::backend::session::libseat::{LibSeatSession, LibSeatSessionNotifier};
use smithay::backend::session::{Event, Session};
use smithay::reexports::calloop::EventLoop;
use smithay::reexports::input::{AccelProfile, Device, DeviceCapability, Libinput};
use smithay::reexports::wayland_server::Display;
use std::ffi::OsString;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const SIZE: (i32, i32) = (1280, 800);
const PATIENCE: Duration = Duration::from_secs(5);
const LOOK_AGAIN: Duration = Duration::from_millis(10);
const TARGET: &str = "zestwm-session.target";
const TOLD: [&str; 5] = [
    "WAYLAND_DISPLAY",
    "DISPLAY",
    "XDG_CURRENT_DESKTOP",
    "XDG_SESSION_TYPE",
    control::VARIABLE,
];
const LEFT_BY_OTHERS: [&str; 2] = ["HYPRLAND_INSTANCE_SIGNATURE", "HYPRLAND_CMD"];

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
    let end = Instant::now() + PATIENCE;
    while matches!(child.try_wait(), Ok(None)) {
        if Instant::now() > end {
            eprintln!("zestwm: {name} does not answer");
            let _ = child.kill();
            let _ = child.wait();
            return;
        }
        std::thread::sleep(LOOK_AGAIN);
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
        let first = self.command(command);
        if self.graphics.is_none() {
            first.into_iter().for_each(run_alone);
            return;
        }
        let Some(tell) = self.command(&["dbus-update-activation-environment"]) else {
            return;
        };
        let startup = self.config.startup.values();
        let programs: Vec<Command> = startup
            .filter_map(|line| self.command(&["sh", "-c", line]))
            .chain(first)
            .collect();
        let names: Vec<String> = self.config.environment.keys().cloned().collect();
        std::thread::spawn(move || {
            start_services(tell, &names);
            programs.into_iter().for_each(run_alone);
        });
    }

    fn tune(&self, device: &mut Device) {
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
        if device.config_scroll_has_natural_scroll() {
            let _ = device.config_scroll_set_natural_scroll_enabled(own.natural_scroll);
        }
        if device.config_tap_finger_count() > 0 {
            let _ = device.config_tap_set_enabled(own.tap);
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
        let source = LibinputInputBackend::new(library.clone());
        self.handle
            .insert_source(source, |event, (), state| match event {
                InputEvent::DeviceAdded { mut device } => {
                    state.tune(&mut device);
                    if device.has_capability(DeviceCapability::Keyboard) {
                        device.led_update(state.keyboard.led_state().into());
                    }
                    state.devices.push(device);
                }
                InputEvent::DeviceRemoved { device } => {
                    state.devices.retain(|known| *known != device);
                }
                event => state.handle_input(event),
            })
            .map_err(text)?;
        self.handle
            .insert_source(notifier, move |event, (), state| match event {
                Event::PauseSession => {
                    library.suspend();
                    state.release_keys();
                    state.pause();
                }
                Event::ActivateSession => {
                    if library.resume().is_err() {
                        eprintln!("zestwm: the input devices do not return");
                    }
                    state.resume();
                }
            })
            .map(drop)
            .map_err(text)
    }
}

pub(crate) fn run_alone(mut command: Command) {
    let name = command.get_program().to_string_lossy().into_owned();
    match command.spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(error) => eprintln!("zestwm: {name}: {error}"),
    }
}

pub fn run(command: Vec<OsString>) -> Result<(), String> {
    let (session, notifier) = LibSeatSession::new().map_err(|error| {
        format!("the screen and the keyboard are not free, start it from the login screen or a console: {error}")
    })?;
    let mut events: EventLoop<'static, State> = EventLoop::try_new().map_err(text)?;
    let display: Display<State> = Display::new().map_err(text)?;
    let mut state = State::new(&events, display, SIZE.into(), 1.0)?;
    state.listen()?;
    if let (Some(folder), Some(display)) = (control::folder(), state.socket.clone()) {
        state.offer_control(&folder, &display)?;
    }
    state.offer_settings(config::file())?;
    state.start_graphics(&session)?;
    state.start_input(&session, notifier)?;
    state.start_x11(command);
    std::thread::spawn(font);
    let ended = events.run(None, &mut state, State::refresh).map_err(text);
    drop(state);
    end_services();
    ended
}
