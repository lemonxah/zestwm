use crate::buffers::Buffers;
use crate::hdr::{self, Canvas, Finish};
use crate::lens::font;
use crate::monitors::Name;
use crate::render::{BACKGROUND, Viewer};
use crate::restart::{self, Last};
use crate::state::State;
use crate::text;
use crate::{config, control};
use smithay::backend::SwapBuffersError;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::renderer::ImportDma;
use smithay::backend::renderer::damage::{Error as DamageError, OutputDamageTracker};
use smithay::backend::renderer::gles::{GlesRenderer, ffi};
use smithay::backend::winit::{self, WinitEvent, WinitGraphicsBackend};
use smithay::input::pointer::CursorImageStatus;
use smithay::reexports::calloop::{EventLoop, LoopSignal};
use smithay::reexports::wayland_protocols::wp::presentation_time::server::wp_presentation_feedback::Kind;
use smithay::reexports::wayland_server::Display;
use smithay::reexports::winit::cursor::Cursor;
use smithay::reexports::winit::dpi::LogicalSize;
use smithay::reexports::winit::platform::wayland::WindowAttributesWayland;
use smithay::reexports::winit::window::WindowAttributes;
use smithay::utils::{Physical, Size, Transform};
use smithay::wayland::presentation::Refresh;
use std::ffi::OsString;
use std::time::Duration;

const NAME: &str = "zestwm";
const SIZE: LogicalSize<f64> = LogicalSize::new(1280.0, 800.0);
const FRAME: Duration = Duration::from_micros(16_667);

pub struct Nested {
    window: WinitGraphicsBackend<GlesRenderer>,
    tracker: OutputDamageTracker,
    canvas: Option<Canvas>,
    frames: u64,
}

fn tracker(size: Size<i32, Physical>, scale: f64) -> OutputDamageTracker {
    OutputDamageTracker::new(size, scale, Transform::Flipped180)
}

#[allow(unsafe_code)]
fn leave_canvas(renderer: &mut GlesRenderer) -> Result<(), String> {
    renderer
        .with_context(|gl| unsafe { gl.BindFramebuffer(ffi::FRAMEBUFFER, 0) })
        .map_err(text)
}

impl Nested {
    pub fn ask_for_redraw(&self) {
        self.window.window().request_redraw();
    }

    pub fn show_cursor(&self, image: &CursorImageStatus) {
        let window = self.window.window();
        if let CursorImageStatus::Named(icon) = image {
            window.set_cursor(Cursor::Icon(*icon));
        }
        window.set_cursor_visible(matches!(image, CursorImageStatus::Named(_)));
    }

    pub fn can_import(&mut self, dmabuf: &Dmabuf) -> bool {
        self.window.renderer().import_dmabuf(dmabuf, None).is_ok()
    }

    pub(crate) fn renderer(&mut self) -> &mut GlesRenderer {
        self.window.renderer()
    }

    fn draw(&mut self, state: &mut State, name: &Name) -> Result<(), String> {
        state.photograph_for_picker(self.window.renderer(), name);
        let Some(monitor) = state.monitor_named(name) else {
            return Ok(());
        };
        let elements = state.elements(self.window.renderer(), monitor, Viewer::Screen);
        let ramp = state.ramp_on(name);
        let finish = Finish {
            glow: None,
            ramp,
            profile: state.profile_on(name),
            view: state.view_on(monitor),
        };
        let mut states = None;
        let elements = if finish.is_needed() {
            let renderer = self.window.renderer();
            let drawn = hdr::drawn(&mut self.canvas, renderer, elements, monitor, finish);
            if drawn.is_err() {
                state.refuse_ramp_on(name);
            }
            let (elements, own) = drawn?;
            states = own;
            elements
        } else {
            self.canvas = None;
            elements
        };
        leave_canvas(self.window.renderer())?;
        let shown = {
            let (renderer, mut target) = self.window.bind().map_err(text)?;
            self.tracker
                .render_output(renderer, &mut target, 0, &elements, BACKGROUND)
                .map_err(|error| match error {
                    DamageError::Rendering(error) => SwapBuffersError::from(error).to_string(),
                    error => error.to_string(),
                })?
                .states
        };
        let states = states.unwrap_or(shown);
        self.window.submit(None).map_err(text)?;
        if let Some(mut feedback) = state.take_feedback(name, &states) {
            self.frames += 1;
            let refresh = Refresh::fixed(FRAME);
            feedback.presented(state.clock.now(), refresh, self.frames, Kind::empty());
        }
        Ok(())
    }
}

struct Host(LoopSignal);

impl Drop for Host {
    fn drop(&mut self) {
        self.0.stop();
    }
}

impl State {
    fn draw(&mut self) {
        let Some(mut nested) = self.nested.take() else {
            return;
        };
        let name = self.monitors[0].name.clone();
        self.monitors[0].redraw = false;
        self.moment = self.now();
        if let Err(error) = nested.draw(self, &name) {
            eprintln!("zestwm: {error}");
        }
        self.nested = Some(nested);
        self.is_drawn(&name);
        self.send_frames(&name);
    }

    fn handle_window(&mut self, event: WinitEvent) {
        match event {
            WinitEvent::Resized { size, .. } => {
                let Some(nested) = &mut self.nested else {
                    return;
                };
                let scale = nested.window.scale_factor();
                nested.tracker = tracker(size, scale);
                self.resize(size, scale);
            }
            WinitEvent::Focus(false) => self.release_keys(),
            WinitEvent::Focus(true) => {}
            WinitEvent::Input(event) => self.handle_input(event),
            WinitEvent::Redraw => self.draw(),
            WinitEvent::CloseRequested => self.signal.stop(),
        }
    }
}

pub fn run(command: Vec<OsString>) -> Result<Last, String> {
    let attributes = WindowAttributes::default()
        .with_title(NAME)
        .with_surface_size(SIZE)
        .with_platform_attributes(Box::new(
            WindowAttributesWayland::default().with_name(NAME, NAME),
        ));
    let (window, source) = winit::init_from_attributes::<GlesRenderer>(attributes).map_err(text)?;
    let mut events: EventLoop<'static, State> = EventLoop::try_new().map_err(text)?;
    let display: Display<State> = Display::new().map_err(text)?;
    let (size, scale) = (window.window_size(), window.scale_factor());
    let mut state = State::new(&events, display, size, scale)?;
    let mut nested = Nested {
        window,
        tracker: tracker(size, scale),
        canvas: None,
        frames: 0,
    };
    let buffers = Buffers::of(nested.renderer());
    state.nested = Some(nested);
    state.offer_buffers(buffers)?;
    let before = restart::before()?;
    state.listen_like(before.as_ref())?;
    if let (Some(folder), Some(display)) = (control::folder(), state.socket.clone()) {
        state.offer_control(&folder, &display)?;
    }
    state.offer_settings(config::file())?;
    let host = Host(events.get_signal());
    events
        .handle()
        .insert_source(source, move |event, (), state| {
            let _ = &host;
            state.handle_window(event);
        })
        .map_err(text)?;
    if let Some(before) = before {
        state.take_up(before)?;
    }
    state.start_x11(command);
    std::thread::spawn(font);
    let ended = events.run(None, &mut state, State::refresh);
    let last = state.last(ended);
    drop(state);
    Ok(last)
}
