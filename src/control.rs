use crate::binds::{Action, Shortcut};
use crate::config;
use crate::settings;
use crate::state::State;
use crate::text;
use crate::tree::Area;
use crate::windows::{Mode, Pane};
use serde_json::{Value, json};
use smithay::desktop::{Window, WindowSurface};
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{Interest, Mode as Wake, PostAction};
use smithay::reexports::wayland_server::Resource;
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::xdg::XdgToplevelSurfaceData;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

pub const VARIABLE: &str = "ZESTWM_SOCKET";
const LONGEST: usize = 64 * 1024;

pub struct Control {
    pub path: PathBuf,
    listeners: Vec<UnixStream>,
    told: BTreeMap<u64, Value>,
}

impl Drop for Control {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

pub fn folder() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR").map(|folder| Path::new(&folder).join("zestwm"))
}

fn socket_in(folder: &Path, display: &OsStr) -> PathBuf {
    let mut name = display.to_owned();
    name.push(".sock");
    folder.join(name)
}

fn send(mut stream: &UnixStream, message: &Value) -> std::io::Result<()> {
    stream.write_all(format!("{message}\n").as_bytes())
}

fn numbers<const N: usize>(words: &[String]) -> Result<[i32; N], String> {
    let numbers: Vec<i32> = words
        .iter()
        .map(|word| word.parse().map_err(|_| format!("{word} is not a number")))
        .collect::<Result<_, _>>()?;
    numbers
        .try_into()
        .map_err(|_| format!("this needs {N} numbers"))
}

impl State {
    pub fn offer_control(&mut self, folder: &Path, display: &OsStr) -> Result<(), String> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(folder)
            .map_err(text)?;
        let path = socket_in(folder, display);
        let _ = fs::remove_file(&path);
        let listener = UnixListener::bind(&path).map_err(text)?;
        listener.set_nonblocking(true).map_err(text)?;
        self.control = Some(Control {
            path,
            listeners: Vec::new(),
            told: BTreeMap::new(),
        });
        let source = Generic::new(listener, Interest::READ, Wake::Level);
        self.handle
            .insert_source(source, |_, listener, state| {
                match listener.accept() {
                    Ok((stream, _)) => state.greet(stream),
                    Err(error) if error.kind() == ErrorKind::WouldBlock => {}
                    Err(error) => eprintln!("zestwm: zwmctl could not connect: {error}"),
                }
                Ok(PostAction::Continue)
            })
            .map(drop)
            .map_err(text)
    }

    fn greet(&mut self, stream: UnixStream) {
        if stream.set_nonblocking(true).is_err() {
            return;
        }
        let source = Generic::new(stream, Interest::READ, Wake::Level);
        let mut said = Vec::new();
        let _ = self.handle.insert_source(source, move |_, stream, state| {
            let mut part = [0; 4096];
            let mut stream: &UnixStream = stream;
            match stream.read(&mut part) {
                Ok(0) => return Ok(PostAction::Remove),
                Ok(count) => said.extend_from_slice(&part[..count]),
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    return Ok(PostAction::Continue);
                }
                Err(_) => return Ok(PostAction::Remove),
            }
            if let Some(end) = said.iter().position(|byte| *byte == b'\n') {
                state.reply(stream, &said[..end]);
                return Ok(PostAction::Remove);
            }
            Ok(if said.len() > LONGEST {
                PostAction::Remove
            } else {
                PostAction::Continue
            })
        });
    }

    fn reply(&mut self, stream: &UnixStream, said: &[u8]) {
        let words: Vec<String> = match serde_json::from_slice(said) {
            Ok(words) => words,
            Err(error) => {
                let _ = send(stream, &json!({"error": error.to_string()}));
                return;
            }
        };
        if words.first().is_some_and(|word| word == "events") {
            let known = self.known_windows();
            if let (Some(control), Ok(listener)) = (&mut self.control, stream.try_clone())
                && send(stream, &json!({"ok": null})).is_ok()
            {
                if control.listeners.is_empty() {
                    control.told = known;
                }
                control.listeners.push(listener);
            }
            return;
        }
        let answer = match self.answer(&words) {
            Ok(answer) => json!({"ok": answer}),
            Err(error) => json!({"error": error}),
        };
        let _ = send(stream, &answer);
    }

    pub fn answer(&mut self, words: &[String]) -> Result<Value, String> {
        let (command, rest) = words.split_first().ok_or("no command")?;
        match (command.as_str(), rest) {
            ("version", []) => Ok(json!({"version": env!("CARGO_PKG_VERSION")})),
            ("clients", []) => Ok(self.known_windows().into_values().collect()),
            ("activewindow", []) => Ok(self
                .focused()
                .and_then(|window| self.pane(window))
                .map_or(Value::Null, |pane| self.told_of(pane))),
            ("monitors", []) => Ok(json!([self.told_of_screen()])),
            ("cursorpos", []) => {
                let at = self.pointer.current_location();
                Ok(json!({"x": at.x, "y": at.y}))
            }
            ("binds", []) => Ok(self.told_of_shortcuts()),
            ("options", []) => {
                Ok(settings::values(&self.config, &self.displays.screens()).collect())
            }
            ("getoption", [id]) => settings::values(&self.config, &self.displays.screens())
                .find(|value| value["id"] == id.as_str())
                .ok_or_else(|| format!("{id} is not known")),
            ("keyword", [id, value]) => self.keyword(id, value).map(|()| Value::Null),
            ("configerrors", []) => Ok(self.problem.iter().map(String::as_str).collect()),
            ("reload", []) => {
                self.reload();
                self.problem.clone().map_or(Ok(Value::Null), Err)
            }
            ("dispatch", [action, rest @ ..]) => self.dispatch(action, rest).map(|()| Value::Null),
            _ => Err(format!("{} is not known", words.join(" "))),
        }
    }

    fn keyword(&mut self, id: &str, value: &str) -> Result<(), String> {
        if settings::values(&self.config, &self.displays.screens()).all(|known| known["id"] != id)
            && !id.starts_with(settings::COMMANDS)
        {
            return Err(format!("{id} is not known"));
        }
        let value = value
            .parse()
            .unwrap_or_else(|_| toml_edit::Value::from(value));
        let written = config::changed(&self.written, &[(id.to_owned(), Some(value))])?;
        self.configure(config::Config::read(&written)?)?;
        self.written = written;
        Ok(())
    }

    fn window_with(&self, id: &str) -> Result<Window, String> {
        self.panes
            .iter()
            .find(|pane| pane.id.to_string() == id)
            .map(|pane| pane.window.clone())
            .ok_or_else(|| format!("there is no window {id}"))
    }

    fn dispatch(&mut self, action: &str, rest: &[String]) -> Result<(), String> {
        let floats = |moved: bool| {
            moved
                .then_some(())
                .ok_or("the window does not float".into())
        };
        match (action, rest) {
            ("exec", [_, ..]) => {
                self.spawn(&["sh", "-c", &rest.join(" ")]);
                Ok(())
            }
            ("focus", [id]) => {
                let window = self.window_with(id)?;
                self.show(&window);
                Ok(())
            }
            ("move", [id, place @ ..]) => {
                let window = self.window_with(id)?;
                let [x, y] = numbers(place)?;
                let size = self.pane(&window).map(|pane| pane.area.size);
                floats(self.place(&window, Area::new((x, y).into(), size.unwrap_or_default())))
            }
            ("resize", [id, size @ ..]) => {
                let window = self.window_with(id)?;
                let [width, height] = numbers(size)?;
                if width < 1 || height < 1 {
                    return Err("the size has to be larger than 0".into());
                }
                let place = self.pane(&window).map(|pane| pane.area.loc);
                let area = Area::new(place.unwrap_or_default(), (width, height).into());
                floats(self.place(&window, area))
            }
            (name, rest) => {
                let action = Action::ALL
                    .into_iter()
                    .find(|action| action.name() == name)
                    .ok_or_else(|| format!("{name} is not known"))?;
                match (action, rest) {
                    (_, []) => self.perform(action),
                    (Action::Close, [id]) => self.window_with(id).map(|window| close(&window))?,
                    (Action::Fullscreen, [id]) => {
                        let window = self.window_with(id)?;
                        self.toggle_fullscreen_of(&window);
                    }
                    (Action::Float, [id]) => {
                        let window = self.window_with(id)?;
                        self.toggle_floating_of(&window);
                    }
                    _ => return Err(format!("{name} takes no window")),
                }
                Ok(())
            }
        }
    }

    fn told_of(&self, pane: &Pane) -> Value {
        let (title, class) = names(&pane.window);
        let Area { loc, size } = pane.area;
        json!({
            "id": pane.id,
            "title": title,
            "class": class,
            "pid": self.process_of(&pane.window),
            "x11": pane.window.is_x11(),
            "floating": pane.mode == Mode::Floating,
            "fullscreen": pane.is_fullscreen,
            "focused": self.focused() == Some(&pane.window),
            "visible": self.is_visible(pane),
            "x": loc.x,
            "y": loc.y,
            "width": size.w,
            "height": size.h,
        })
    }

    fn known_windows(&self) -> BTreeMap<u64, Value> {
        self.panes
            .iter()
            .map(|pane| (pane.id, self.told_of(pane)))
            .collect()
    }

    fn process_of(&self, window: &Window) -> Option<i64> {
        match window.underlying_surface() {
            WindowSurface::Wayland(toplevel) => toplevel
                .wl_surface()
                .client()
                .and_then(|client| client.get_credentials(&self.display).ok())
                .map(|credentials| credentials.pid.into()),
            WindowSurface::X11(surface) => surface.pid().map(Into::into),
        }
    }

    fn told_of_screen(&self) -> Value {
        let mode = self.output.current_mode();
        let about = self.output.physical_properties();
        let place = self.output.current_location();
        json!({
            "name": self.output.name(),
            "make": about.make,
            "model": about.model,
            "width": mode.map(|mode| mode.size.w),
            "height": mode.map(|mode| mode.size.h),
            "refresh": mode.map(|mode| f64::from(mode.refresh) / 1000.0),
            "scale": self.scale(),
            "x": place.x,
            "y": place.y,
        })
    }

    fn told_of_shortcuts(&self) -> Value {
        let actions = Action::ALL
            .into_iter()
            .map(|action| (self.config.keys_of(action), Shortcut::Action(action)))
            .filter(|(keys, _)| !keys.is_empty());
        let commands = self
            .config
            .commands
            .iter()
            .map(|(keys, command)| (keys.as_str(), Shortcut::Command(command.clone())));
        actions
            .chain(commands)
            .map(|(keys, shortcut)| match shortcut {
                Shortcut::Action(action) => json!({"keys": keys, "dispatch": action.name()}),
                Shortcut::Command(command) => {
                    json!({"keys": keys, "dispatch": format!("exec {command}")})
                }
            })
            .collect()
    }

    pub(crate) fn tell_listeners(&mut self) {
        if self
            .control
            .as_ref()
            .is_none_or(|control| control.listeners.is_empty())
        {
            return;
        }
        let known = self.known_windows();
        let Some(control) = &mut self.control else {
            return;
        };
        let mut events = Vec::new();
        for (id, window) in &control.told {
            if !known.contains_key(id) {
                events.push(json!({"event": "closed", "window": window}));
            }
        }
        for (id, window) in &known {
            match control.told.get(id) {
                None => events.push(json!({"event": "opened", "window": window})),
                Some(before) if before != window => {
                    events.push(json!({"event": "changed", "window": window}));
                }
                Some(_) => {}
            }
        }
        control.told = known;
        control.tell(&events);
    }

    pub(crate) fn tell_reloaded(&mut self) {
        let event = json!({"event": "reloaded", "problem": self.problem});
        if let Some(control) = &mut self.control {
            control.tell(&[event]);
        }
    }
}

impl Control {
    fn tell(&mut self, events: &[Value]) {
        self.listeners
            .retain(|listener| events.iter().all(|event| send(listener, event).is_ok()));
    }
}

fn names(window: &Window) -> (String, String) {
    match window.underlying_surface() {
        WindowSurface::Wayland(toplevel) => with_states(toplevel.wl_surface(), |states| {
            states
                .data_map
                .get::<XdgToplevelSurfaceData>()
                .and_then(|data| data.lock().ok())
                .map(|data| {
                    let text = |text: &Option<String>| text.clone().unwrap_or_default();
                    (text(&data.title), text(&data.app_id))
                })
                .unwrap_or_default()
        }),
        WindowSurface::X11(surface) => (surface.title(), surface.class()),
    }
}

pub fn close(window: &Window) {
    match window.underlying_surface() {
        WindowSurface::Wayland(toplevel) => toplevel.send_close(),
        WindowSurface::X11(surface) => {
            let _ = surface.close();
        }
    }
}
