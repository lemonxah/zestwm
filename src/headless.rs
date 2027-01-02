use crate::buffers::Buffers;
use crate::control;
use crate::displays::{Hdr, Mode as Wanted, Placed, Screen, Shape};
use crate::graphics::turned;
use crate::hdr::{self, Canvas, Finish, Glow, Panel};
use crate::lens::font;
use crate::monitors::{Name, Shown};
use crate::render::{BACKGROUND, Viewer, photograph};
use crate::restart::{self, Last};
use crate::state::State;
use crate::text;
use libloading::Library;
use smithay::backend::allocator::Fourcc;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::egl::{EGLContext, EGLDevice, EGLDisplay};
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexture};
use smithay::backend::renderer::{Bind, ImportDma, Offscreen};
use smithay::output::Mode;
use smithay::reexports::calloop::EventLoop;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_protocols::wp::presentation_time::server::wp_presentation_feedback::Kind;
use smithay::reexports::wayland_server::Display;
use smithay::wayland::presentation::Refresh;
use std::ffi::OsString;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const EGL: &str = "libEGL.so.1";
const RATE: f64 = 60.0;
const USUAL: Wanted = Wanted {
    width: 1920,
    height: 1080,
    rate: None,
};

struct Head {
    name: Name,
    mode: Mode,
    target: Option<(GlesTexture, OutputDamageTracker)>,
    hdr: Option<Hdr>,
    canvas: Option<Canvas>,
    is_waiting: bool,
    due: Option<Instant>,
}

pub struct Headless {
    renderer: GlesRenderer,
    heads: Vec<Head>,
}

fn next_due(last: Option<Instant>, now: Instant, frame: Duration) -> Instant {
    last.map(|last| last + frame)
        .filter(|due| *due > now)
        .unwrap_or(now + frame)
}

pub(crate) fn renderer() -> Result<GlesRenderer, String> {
    #[allow(unsafe_code)]
    unsafe { Library::new(EGL) }.map_err(text)?;
    let mut devices: Vec<EGLDevice> = EGLDevice::enumerate().map_err(text)?.collect();
    devices.sort_by_key(EGLDevice::is_software);
    let mut problem = "there is no graphics driver".to_owned();
    for device in devices {
        #[allow(unsafe_code)]
        let started = unsafe { EGLDisplay::new(device) }
            .and_then(|display| EGLContext::new(&display))
            .map_err(text)
            .and_then(|context| unsafe { GlesRenderer::new(context) }.map_err(text));
        match started {
            Ok(renderer) => return Ok(renderer),
            Err(error) => problem = error,
        }
    }
    Err(problem)
}

impl Head {
    #[allow(clippy::cast_possible_truncation)]
    fn new(number: usize, wanted: Wanted) -> Self {
        Self {
            name: format!("HEADLESS-{number}").into(),
            mode: Mode {
                size: (wanted.width, wanted.height).into(),
                refresh: (wanted.rate.unwrap_or(RATE) * 1000.0).round() as i32,
            },
            target: None,
            hdr: None,
            canvas: None,
            is_waiting: false,
            due: None,
        }
    }

    fn screen(&self) -> Screen {
        Screen {
            name: self.name.to_string(),
            make: String::new(),
            model: String::new(),
            modes: vec![Shape {
                width: self.mode.size.w,
                height: self.mode.size.h,
                refresh: self.mode.refresh,
                is_preferred: true,
            }],
            can_vrr: false,
            can_tear: false,
            can_hdr: true,
        }
    }

    fn format(&self) -> Fourcc {
        if self.hdr.is_some() {
            Fourcc::Abgr2101010
        } else {
            Fourcc::Abgr8888
        }
    }

    fn shown(&self, placed: &Placed) -> Shown {
        Shown {
            transform: turned(placed.rotation),
            is_main: placed.is_main,
            profile: placed.profile.clone(),
            spaces: placed.workspaces.clone(),
            ..Shown::plain(&placed.name, self.mode, placed.scale, placed.area)
        }
    }

    fn frame(&self) -> Duration {
        let refresh = u64::try_from(self.mode.refresh).unwrap_or(0).max(1000);
        Duration::from_nanos(1_000_000_000_000 / refresh)
    }
}

impl Headless {
    pub fn can_import(&mut self, dmabuf: &Dmabuf) -> bool {
        self.renderer.import_dmabuf(dmabuf, None).is_ok()
    }

    pub(crate) fn renderer(&mut self) -> &mut GlesRenderer {
        &mut self.renderer
    }

    fn draw(&mut self, state: &mut State, name: &Name) -> Result<(), String> {
        let renderer = &mut self.renderer;
        let wanted = self.heads.iter().find(|head| head.name == *name);
        let glow = wanted
            .and_then(|head| head.hdr)
            .map(|hdr| Glow::new(hdr, Panel::usual()));
        state.set_glow(name, glow);
        state.photograph_for_picker(renderer, name);
        let (Some(monitor), Some(head)) = (
            state.monitor_named(name),
            self.heads.iter_mut().find(|head| head.name == *name),
        ) else {
            return Ok(());
        };
        let elements = state.elements(renderer, monitor, Viewer::Screen);
        let size = head.mode.size;
        let mut target = match head.target.take() {
            Some(target) => target,
            None => {
                let size = (size.w, size.h).into();
                let texture = renderer.create_buffer(head.format(), size).map_err(text)?;
                (texture, OutputDamageTracker::from_output(&monitor.output))
            }
        };
        let ramp = state.ramp_on(name);
        let finish = Finish {
            glow,
            ramp,
            profile: state.profile_on(name),
            view: state.view_on(monitor),
        };
        let mut states = None;
        let elements = if finish.is_needed() {
            let drawn = hdr::drawn(&mut head.canvas, renderer, elements, monitor, finish);
            if drawn.is_err() && glow.is_none() {
                state.refuse_ramp_on(name);
            }
            let (elements, own) = drawn?;
            states = own;
            elements
        } else {
            head.canvas = None;
            elements
        };
        let (texture, tracker) = &mut target;
        let shown = {
            let mut bound = renderer.bind(texture).map_err(text)?;
            tracker
                .render_output(renderer, &mut bound, 1, &elements, BACKGROUND)
                .map_err(text)?
                .states
        };
        let states = states.unwrap_or(shown);
        head.target = Some(target);
        if let Some(mut feedback) = state.take_feedback(name, &states) {
            let refresh = Refresh::fixed(head.frame());
            feedback.presented(state.clock.now(), refresh, 0, Kind::empty());
        }
        Ok(())
    }
}

impl State {
    pub(crate) fn light_headless(&mut self) {
        let Some(mut headless) = self.headless.take() else {
            return;
        };
        let screens: Vec<Screen> = headless.heads.iter().map(Head::screen).collect();
        let placed = self.config.displays.resolve(&screens);
        self.displays.set_screens(screens);
        let shown = headless
            .heads
            .iter_mut()
            .zip(&placed)
            .filter(|(_, placed)| placed.is_on)
            .map(|(head, placed)| {
                head.target = None;
                head.canvas = None;
                head.hdr = placed.hdr;
                head.shown(placed)
            })
            .collect();
        self.headless = Some(headless);
        self.set_monitors(shown);
        self.redraw = true;
    }

    pub(crate) fn draw_headless(&mut self) {
        let Some(mut headless) = self.headless.take() else {
            return;
        };
        for at in 0..headless.heads.len() {
            let head = &mut headless.heads[at];
            let (name, frame) = (head.name.clone(), head.frame());
            let is_due = !head.is_waiting
                && self
                    .monitor_mut(&name)
                    .is_some_and(|monitor| std::mem::take(&mut monitor.redraw));
            if !is_due {
                continue;
            }
            head.is_waiting = true;
            let due = next_due(head.due, Instant::now(), frame);
            head.due = Some(due);
            if let Err(error) = headless.draw(self, &name) {
                eprintln!("zestwm: {name}: {error}");
            }
            self.is_drawn(&name);
            let timer = Timer::from_deadline(due);
            let waiting = self.handle.insert_source(timer, move |_, (), state| {
                let heads = state.headless.iter_mut().flat_map(|own| &mut own.heads);
                for head in heads.filter(|head| head.name == name) {
                    head.is_waiting = false;
                }
                state.send_frames(&name);
                TimeoutAction::Drop
            });
            if let Err(error) = waiting {
                eprintln!("zestwm: {error}");
            }
        }
        self.headless = Some(headless);
    }

    pub(crate) fn photograph_for_picker(&mut self, renderer: &mut GlesRenderer, name: &Name) {
        if !self.wants_photograph_of(name) {
            return;
        }
        let Some(monitor) = self.monitor_named(name) else {
            return;
        };
        let (size, scale) = (monitor.shown_size(), monitor.scale());
        let scene = self.scene(renderer, monitor, Viewer::Picture);
        match photograph(renderer, &scene, BACKGROUND, size, scale) {
            Ok((image, texture)) => self.freeze(image, Some(texture)),
            Err(error) => self.end_pick(Err(error)),
        }
    }
}

pub fn read_screens(words: &[String]) -> Result<Vec<Wanted>, String> {
    if words.is_empty() {
        return Ok(vec![USUAL]);
    }
    words
        .iter()
        .map(|word| Wanted::try_from(word.clone()))
        .collect()
}

pub fn run(screens: &[Wanted], file: PathBuf, command: Vec<OsString>) -> Result<Last, String> {
    let mut events: EventLoop<'static, State> = EventLoop::try_new().map_err(text)?;
    let display: Display<State> = Display::new().map_err(text)?;
    let renderer = renderer()?;
    let first = screens.first().unwrap_or(&USUAL);
    let size = (first.width, first.height).into();
    let mut state = State::new(&events, display, size, 1.0)?;
    let buffers = Buffers::of(&renderer);
    state.headless = Some(Headless {
        renderer,
        heads: (1..)
            .zip(screens)
            .map(|(number, wanted)| Head::new(number, *wanted))
            .collect(),
    });
    state.offer_buffers(buffers)?;
    let before = restart::before()?;
    state.listen_like(before.as_ref())?;
    let name = state.socket.clone().unwrap_or_default();
    if let Some(folder) = control::folder() {
        state.offer_control(&folder, &name)?;
    }
    state.offer_settings(file)?;
    state.light_headless();
    state.warp_to_main();
    if let Some(before) = before {
        state.take_up(before)?;
    } else {
        println!("{}", name.to_string_lossy());
    }
    state.start_x11(command);
    std::thread::spawn(font);
    let ended = events.run(None, &mut state, State::refresh);
    let last = state.last(ended);
    drop(state);
    Ok(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screens_are_read() {
        let read = |words: &[&str]| {
            let words: Vec<String> = words.iter().map(|word| (*word).to_owned()).collect();
            read_screens(&words)
        };
        assert_eq!(read(&[]), Ok(vec![USUAL]));
        let two = read(&["1920x1080", "2560x1440@120"]).unwrap();
        assert_eq!(two[1].rate, Some(120.0));
        assert_eq!(two.len(), 2);
        assert!(read(&["big"]).is_err());
    }

    #[test]
    fn time_spent_drawing_does_not_slow_the_pictures() {
        let frame = Duration::from_millis(16);
        let start = Instant::now();
        let first = next_due(None, start, frame);
        assert_eq!(first, start + frame);
        let drawn = first + Duration::from_millis(3);
        assert_eq!(next_due(Some(first), drawn, frame), first + frame);
        let much_later = first + Duration::from_secs(1);
        assert_eq!(next_due(Some(first), much_later, frame), much_later + frame);
    }
}
