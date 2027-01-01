use crate::binds::{Action, Shortcut};
use crate::config;
use crate::icons::icon_of;
use crate::layouts::{Layout, Way};
use crate::monitors::keep_inside;
use crate::picker::Wish;
use crate::settings;
use crate::state::State;
use crate::text;
use crate::tree::Area;
use crate::windows::{Mode, Pane, surface_of};
use serde_json::{Value, json};
use smithay::backend::input::{ButtonState, InputTime};
use smithay::desktop::{Window, WindowSurface};
use smithay::input::keyboard::xkb;
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{Interest, Mode as Wake, PostAction};
use smithay::reexports::wayland_server::Resource;
use smithay::wayland::compositor::with_states;
use smithay::wayland::foreign_toplevel_list::ForeignToplevelHandle;
use smithay::wayland::shell::xdg::XdgToplevelSurfaceData;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const VARIABLE: &str = "ZESTWM_SOCKET";
const LONGEST: usize = 64 * 1024;

pub struct Control {
    pub path: PathBuf,
    listeners: Vec<UnixStream>,
    told: BTreeMap<u64, Value>,
    captures: BTreeMap<u64, Value>,
    screens: Value,
    theme: Arc<Value>,
}

impl Drop for Control {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

pub fn folder() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR").map(|folder| Path::new(&folder).join("zestwm"))
}

pub(crate) fn make_folder(folder: &Path) -> std::io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)
}

fn socket_in(folder: &Path, display: &OsStr) -> PathBuf {
    let mut name = display.to_owned();
    name.push(".sock");
    folder.join(name)
}

fn send(mut stream: &UnixStream, message: &Value) -> std::io::Result<()> {
    stream.write_all(format!("{message}\n").as_bytes())
}

fn space_number(word: &str) -> Result<u32, String> {
    word.parse()
        .ok()
        .filter(|number| *number > 0)
        .ok_or_else(|| format!("{word} is not the number of a workspace"))
}

fn button_named(name: &str) -> Result<u32, String> {
    match name {
        "left" => Ok(0x110),
        "right" => Ok(0x111),
        "middle" => Ok(0x112),
        _ => Err(format!("{name} is not left, right or middle")),
    }
}

pub(crate) fn number(word: &str) -> Result<f64, String> {
    word.parse().map_err(|_| format!("{word} is not a number"))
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
        make_folder(folder).map_err(text)?;
        let path = socket_in(folder, display);
        let _ = fs::remove_file(&path);
        let listener = UnixListener::bind(&path).map_err(text)?;
        listener.set_nonblocking(true).map_err(text)?;
        self.control = Some(Control {
            path,
            listeners: Vec::new(),
            told: BTreeMap::new(),
            captures: BTreeMap::new(),
            screens: Value::Null,
            theme: Arc::default(),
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
        let mut pick = None;
        let _ = self.handle.insert_source(source, move |_, stream, state| {
            let mut part = [0; 4096];
            let mut stream: &UnixStream = stream;
            match stream.read(&mut part) {
                Ok(0) => {
                    if let Some(number) = pick {
                        state.give_up(number);
                    }
                    return Ok(PostAction::Remove);
                }
                Ok(_) if pick.is_some() => return Ok(PostAction::Continue),
                Ok(count) => said.extend_from_slice(&part[..count]),
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    return Ok(PostAction::Continue);
                }
                Err(_) => return Ok(PostAction::Remove),
            }
            if let Some(end) = said.iter().position(|byte| *byte == b'\n') {
                pick = state.reply(stream, &said[..end]);
                return Ok(match pick {
                    Some(_) => PostAction::Continue,
                    None => PostAction::Remove,
                });
            }
            Ok(if said.len() > LONGEST {
                PostAction::Remove
            } else {
                PostAction::Continue
            })
        });
    }

    fn reply(&mut self, stream: &UnixStream, said: &[u8]) -> Option<u64> {
        let words: Vec<String> = match serde_json::from_slice(said) {
            Ok(words) => words,
            Err(error) => {
                let _ = send(stream, &json!({"error": error.to_string()}));
                return None;
            }
        };
        if words.first().is_some_and(|word| word == "events") {
            let known = self.known_windows();
            let captures = self.known_captures();
            let screens = json!([self.known_monitors(), self.known_workspaces()]);
            let theme = self.look.theme.clone();
            if let (Some(control), Ok(listener)) = (&mut self.control, stream.try_clone())
                && send(stream, &json!({"ok": null})).is_ok()
            {
                if control.listeners.is_empty() {
                    control.told = known;
                    control.captures = captures;
                    control.screens = screens;
                    control.theme = theme;
                }
                control.listeners.push(listener);
            }
            return None;
        }
        if let Some((_, rest)) = words.split_first().filter(|(word, _)| *word == "pick") {
            let started = Wish::read(rest, self.config.picker.format)
                .and_then(|wish| Ok((wish, stream.try_clone().map_err(text)?)))
                .and_then(|(wish, asker)| self.pick(wish, Some(asker)));
            return started
                .inspect_err(|error| {
                    let _ = send(stream, &json!({"error": error}));
                })
                .ok();
        }
        let answer = match self.answer(&words) {
            Ok(answer) => json!({"ok": answer}),
            Err(error) => json!({"error": error}),
        };
        let _ = send(stream, &answer);
        None
    }

    pub fn answer(&mut self, words: &[String]) -> Result<Value, String> {
        let (command, rest) = words.split_first().ok_or("no command")?;
        match (command.as_str(), rest) {
            ("version", []) => Ok(json!({"version": env!("CARGO_PKG_VERSION")})),
            ("clients", []) => Ok(self.clients()),
            ("activewindow", []) => Ok(self
                .focused()
                .and_then(|window| self.pane(window))
                .map_or(Value::Null, |pane| self.told_of(pane))),
            ("monitors", []) => Ok(self.known_monitors()),
            ("workspaces", []) => Ok(self.known_workspaces()),
            ("devices", []) => Ok(self.known_devices()),
            ("app-shortcuts", []) => Ok(self.known_shortcuts()),
            ("captures", []) => Ok(self.known_captures().into_values().collect()),
            ("locked", []) => Ok(json!({"locked": self.is_locked()})),
            ("screenshot", [file, rest @ ..]) if rest.len() < 2 => {
                let monitor = rest.first().map(String::as_str);
                self.screenshot(monitor, Path::new(file))
                    .map(|()| Value::Null)
            }
            ("input", rest) => self.play_from_outside(rest).map(|()| Value::Null),
            ("cursorpos", []) => {
                let at = self.pointer.current_location();
                Ok(json!({"x": at.x, "y": at.y}))
            }
            ("binds", []) => Ok(self.told_of_shortcuts()),
            ("options", []) => {
                Ok(settings::values(&self.config, &self.displays, &self.registered).collect())
            }
            ("getoption", [id]) => settings::values(&self.config, &self.displays, &self.registered)
                .find(|value| value["id"] == id.as_str())
                .ok_or_else(|| format!("{id} is not known")),
            ("keyword", [id, value]) => self.keyword(id, value).map(|()| Value::Null),
            ("stylesheet", []) => Ok(json!(&*self.look.text)),
            ("theme", []) => Ok((*self.look.theme).clone()),
            ("elements", rest @ ([] | [_])) => {
                let window = match rest.first() {
                    Some(id) => Some(self.window_with(id)?),
                    None => self.focused().cloned(),
                };
                let window = window.ok_or("no window has focus")?;
                let pane = self.pane(&window).ok_or("this window is gone")?;
                Ok(json!(self.facts_of(pane).told(&self.look.sheet)))
            }
            ("configerrors", []) => Ok(json!(self.problems())),
            ("reload", []) => {
                self.reload();
                self.problem().map_or(Ok(Value::Null), Err)
            }
            ("shutdown", []) => self.shut_down(None).map(|()| Value::Null),
            ("shutdown", [word]) if word == "cancel" => {
                self.cancel_shutdown().map(|()| Value::Null)
            }
            ("restart", []) => self.restart().map(|()| Value::Null),
            ("restart", [word]) if word == "list" => Ok(self.told_of_returns()),
            ("restart", [word, id, command @ ..]) if word == "with" && !command.is_empty() => {
                self.remember_command(id, command).map(|()| Value::Null)
            }
            ("shutdown", [word, command @ ..]) if word == "then" && !command.is_empty() => {
                let command = Some(command.join(" "));
                self.shut_down(command).map(|()| Value::Null)
            }
            ("dispatch", [action, rest @ ..]) => self.dispatch(action, rest).map(|()| Value::Null),
            _ => Err(format!("{} is not known", words.join(" "))),
        }
    }

    fn keyword(&mut self, id: &str, value: &str) -> Result<(), String> {
        if settings::values(&self.config, &self.displays, &self.registered)
            .all(|known| known["id"] != id)
            && !settings::is_listed(id)
        {
            return Err(format!("{id} is not known"));
        }
        let value = value
            .parse()
            .unwrap_or_else(|_| toml_edit::Value::from(value));
        let written = config::changed(&self.written, &[(id.to_owned(), Some(value))])?;
        self.configure(config::Config::read(&written)?)?;
        self.written = written;
        self.look_problem.clone().map_or(Ok(()), Err)
    }

    fn follow_mouse(&mut self, follows: bool) -> Result<(), String> {
        let id = "windows.focus-follows-mouse";
        let Some(file) = self.file.clone() else {
            return self.keyword(id, &follows.to_string());
        };
        let is_usual = follows == config::Windows::default().focus_follows_mouse;
        let value = (!is_usual).then(|| follows.into());
        let before = config::written(&file).map_err(text)?;
        let after = config::changed(&before, &[(id.to_owned(), value)])?;
        if after != before {
            config::save(&file, &after).map_err(text)?;
        }
        self.reload();
        self.problem().map_or(Ok(()), Err)
    }

    fn play_from_outside(&mut self, words: &[String]) -> Result<(), String> {
        if self.headless.is_none() {
            return Err("input works in a headless session only".into());
        }
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        self.play(&words)
    }

    pub fn play(&mut self, words: &[&str]) -> Result<(), String> {
        let now = InputTime::now();
        self.is_used();
        match *words {
            ["point", x, y] => {
                let at = keep_inside(&self.areas(), (number(x)?, number(y)?).into());
                self.point(at, now);
            }
            ["push", x, y] => {
                let by = (number(x)?, number(y)?).into();
                self.push(by, by, now);
            }
            ["press", button] => self.press(button_named(button)?, ButtonState::Pressed, now),
            ["release", button] => self.press(button_named(button)?, ButtonState::Released, now),
            ["click", button] => {
                let button = button_named(button)?;
                self.press(button, ButtonState::Pressed, now);
                self.press(button, ButtonState::Released, now);
            }
            ["scroll", steps] => self.turn_wheel(number(steps)?, now),
            ["key", name] => self.strike(name)?,
            ["hold", name] => {
                let codes = self.codes_for(name)?;
                self.hold(&codes);
            }
            ["let-go", name] => {
                let codes = self.codes_for(name)?;
                self.let_go(&codes);
            }
            ["type", text] => {
                for letter in text.chars() {
                    self.strike(&xkb::keysym_get_name(xkb::utf32_to_keysym(letter.into())))?;
                }
            }
            ["pen", ref words @ ..] => self.play_pen(words, now)?,
            ["pad", ref words @ ..] => self.play_pad(words, now)?,
            ["touch", ref words @ ..] => self.play_touch(words, now)?,
            ["swipe", fingers, x, y] => {
                let fingers = fingers
                    .parse()
                    .map_err(|_| "the fingers are not a number")?;
                self.swipe_begins(fingers, now);
                self.swipe_moves((number(x)?, number(y)?).into(), now);
                self.swipe_ends(false, now);
            }
            _ => return Err(format!("{} is not known", words.join(" "))),
        }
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
            ("screens", [wanted]) if wanted == "on" || wanted == "off" => {
                self.turn_screens(wanted == "on");
                Ok(())
            }
            ("focus-mode", []) => self.follow_mouse(!self.config.windows.focus_follows_mouse),
            ("focus-mode", [wanted]) if wanted == "click" || wanted == "pointer" => {
                self.follow_mouse(wanted == "pointer")
            }
            ("workspace", [number]) => {
                self.go_to_space(space_number(number)?);
                Ok(())
            }
            ("move-to-workspace", [number, rest @ ..]) if rest.len() < 2 => {
                let number = space_number(number)?;
                let window = match rest.first() {
                    Some(id) => self.window_with(id)?,
                    None => self.focused().cloned().ok_or("no window has focus")?,
                };
                self.move_to_space(&window, number);
                Ok(())
            }
            ("mode" | "layout", [name, rest @ ..]) if rest.len() < 2 => {
                let number = match rest.first() {
                    Some(number) => space_number(number)?,
                    None => self.active_monitor().space,
                };
                self.open_space(number);
                match (action, Way::named(name), Layout::named(name)) {
                    ("mode", Some(way), _) => self.set_way(number, way),
                    ("layout", _, Some(layout)) => self.set_layout(number, layout),
                    _ => return Err(format!("{name} is not known")),
                }
                Ok(())
            }
            ("zoom", [wanted]) => {
                let zoom: f64 = wanted
                    .parse()
                    .ok()
                    .filter(|zoom| (1.0..=16.0).contains(zoom))
                    .ok_or_else(|| format!("{wanted} is not a number from 1 to 16"))?;
                self.zoom_to(zoom);
                Ok(())
            }
            ("map-device", [name, screen]) => self.map_device(name, screen),
            ("focus-monitor", [name]) => {
                let monitor = self.monitor_named(name);
                let space = monitor
                    .ok_or_else(|| format!("there is no screen {name}"))?
                    .space;
                self.go_to_space(space);
                Ok(())
            }
            ("move", [id, place @ ..]) => {
                let window = self.window_with(id)?;
                let [x, y] = numbers(place)?;
                let size = self.pane(&window).map(|pane| pane.floating().size);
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
                    (Action::PutAside, [id]) => {
                        let window = self.window_with(id)?;
                        self.put_aside(&window);
                    }
                    (Action::Maximise, [id]) => {
                        let window = self.window_with(id)?;
                        self.maximise(&window, None);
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
        let surface = surface_of(&pane.window);
        let space = self.shown_tab_of(pane).unwrap_or(pane).space;
        let tabs = self.tabs_of(pane).iter();
        let tabs = tabs.filter_map(|tab| Some(self.pane(&tab.window)?.id));
        let tabs: Vec<u64> = tabs.collect();
        json!({
            "id": pane.id,
            "title": title,
            "class": class,
            "icon": surface.as_ref().and_then(icon_of),
            "tag": surface.as_ref().and_then(|surface| self.tags.get(surface)),
            "pid": self.process_of(&pane.window),
            "x11": pane.window.is_x11(),
            "floating": pane.mode == Mode::Floating,
            "fullscreen": pane.is_fullscreen,
            "maximised": pane.fills_the_screen(),
            "focused": self.focused() == Some(&pane.window),
            "workspace": space,
            "monitor": *self.monitor_of(self.space_to_list(pane)).name,
            "aside": pane.is_aside(),
            "from": pane.is_aside().then_some(pane.came_from),
            "tabs": tabs,
            "visible": self.is_visible(pane),
            "x": loc.x,
            "y": loc.y,
            "width": size.w,
            "height": size.h,
        })
    }

    fn clients(&self) -> Value {
        let told = self.panes.iter().map(|pane| {
            let mut told = self.told_of(pane);
            let newer = self.recent.iter().rev();
            told["recent"] = newer
                .take_while(|other| **other != pane.window)
                .count()
                .into();
            told["identifier"] = pane
                .handle
                .as_ref()
                .map(ForeignToplevelHandle::identifier)
                .into();
            told
        });
        told.collect()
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

    fn known_monitors(&self) -> Value {
        let (main, active) = (&self.main_monitor().name, &self.active_monitor().name);
        self.monitors
            .iter()
            .map(|monitor| {
                let mode = monitor.output.current_mode();
                let about = monitor.output.physical_properties();
                let transform = monitor.output.current_transform();
                json!({
                    "name": *monitor.name,
                    "make": about.make,
                    "model": about.model,
                    "width": mode.map(|mode| mode.size.w),
                    "height": mode.map(|mode| mode.size.h),
                    "refresh": mode.map(|mode| f64::from(mode.refresh) / 1000.0),
                    "scale": monitor.scale(),
                    "rotation": transform.degrees(),
                    "x": monitor.area.loc.x,
                    "y": monitor.area.loc.y,
                    "workspace": monitor.space,
                    "workspaces": monitor.spaces,
                    "on": !self.is_dark,
                    "main": monitor.name == *main,
                    "hdr": monitor.glow.is_some(),
                    "zoom": monitor.zoom.end(),
                    "tearing": self.graphics.as_ref().is_some_and(|own| own.tears_on(&monitor.name)),
                    "gamma": self.way_of_ramp_on(&monitor.name),
                    "focused": monitor.name == *active,
                })
            })
            .collect()
    }

    fn known_workspaces(&self) -> Value {
        self.spaces
            .iter()
            .filter(|space| self.is_listed(space.number))
            .map(|space| {
                let windows = self.panes.iter().filter(|pane| pane.space == space.number);
                let asides = self.panes.iter().filter(|pane| pane.is_aside());
                let asides = asides.filter(|pane| pane.came_from == space.number);
                json!({
                    "id": space.number,
                    "monitor": *self.monitor_of(space.number).name,
                    "windows": windows.count(),
                    "aside": asides.count(),
                    "last": self.newest_in(space.number).map(|pane| pane.id),
                    "visible": self.is_shown(space.number),
                    "mode": space.tiles.way.name(),
                    "layout": space.tiles.layout.name(),
                    "fullscreen": self.fullscreen_in(space.number).is_some(),
                })
            })
            .collect()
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
        let apps = self
            .config
            .app_shortcuts
            .iter()
            .filter(|(_, keys)| !keys.is_empty())
            .map(|(name, keys)| (keys.as_str(), Shortcut::App(name.clone())));
        actions
            .chain(commands)
            .chain(apps)
            .map(|(keys, shortcut)| match shortcut {
                Shortcut::Action(action) => json!({"keys": keys, "dispatch": action.name()}),
                Shortcut::Command(command) => {
                    json!({"keys": keys, "dispatch": format!("exec {command}")})
                }
                Shortcut::App(name) => json!({"keys": keys, "app": name}),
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
        let captures = self.known_captures();
        let (monitors, workspaces) = (self.known_monitors(), self.known_workspaces());
        let screens = json!([monitors, workspaces]);
        let theme = self.look.theme.clone();
        let Some(control) = &mut self.control else {
            return;
        };
        let mut events = Vec::new();
        if control.theme != theme {
            events.push(json!({"event": "theme", "name": theme["name"]}));
            control.theme = theme;
        }
        if control.screens != screens {
            control.screens = screens;
            events.push(json!({
                "event": "monitors",
                "monitors": monitors,
                "workspaces": workspaces,
            }));
        }
        for (id, window) in &control.told {
            if !known.contains_key(id) {
                events.push(json!({"event": "closed", "window": window}));
            }
        }
        for (id, window) in &known {
            match control.told.get(id) {
                None => events.push(json!({"event": "opened", "window": window})),
                Some(before) if before != window => {
                    let changes: Vec<&String> = window
                        .as_object()
                        .into_iter()
                        .flatten()
                        .filter(|(name, value)| before[name.as_str()] != **value)
                        .map(|(name, _)| name)
                        .collect();
                    events.push(json!({
                        "event": "changed",
                        "window": window,
                        "changes": changes,
                    }));
                }
                Some(_) => {}
            }
        }
        for (name, one, other) in [
            ("capture-stopped", &control.captures, &captures),
            ("capture-started", &captures, &control.captures),
        ] {
            let new = one.iter().filter(|(id, _)| !other.contains_key(id));
            events.extend(new.map(|(_, capture)| json!({"event": name, "capture": capture})));
        }
        control.told = known;
        control.captures = captures;
        control.tell(&events);
    }

    pub(crate) fn tell_reloaded(&mut self) {
        let event = json!({"event": "reloaded", "problem": self.problem()});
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

pub(crate) fn names(window: &Window) -> (String, String) {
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
