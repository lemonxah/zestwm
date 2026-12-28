use crate::state::State;
use crate::text;
use crate::{config, control};
use smithay::backend::SwapBuffersError;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::drm::DrmDeviceFd;
use smithay::backend::egl::EGLDevice;
use smithay::backend::renderer::ImportDma;
use smithay::backend::renderer::damage::{Error as DamageError, OutputDamageTracker};
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::backend::winit::{self, WinitEvent, WinitGraphicsBackend};
use smithay::input::pointer::CursorImageStatus;
use smithay::reexports::calloop::{EventLoop, LoopSignal};
use smithay::reexports::wayland_server::Display;
use smithay::reexports::winit::cursor::Cursor;
use smithay::reexports::winit::dpi::LogicalSize;
use smithay::reexports::winit::platform::wayland::WindowAttributesWayland;
use smithay::reexports::winit::window::WindowAttributes;
use smithay::utils::{DeviceFd, Physical, Size, Transform};
use smithay::wayland::dmabuf::DmabufFeedbackBuilder;
use smithay::wayland::drm_syncobj::{DrmSyncobjState, supports_syncobj_eventfd};
use std::ffi::OsString;
use std::fs::File;
use std::os::fd::OwnedFd;

const NAME: &str = "zestwm";
const SIZE: LogicalSize<f64> = LogicalSize::new(1280.0, 800.0);
const BACKGROUND: [f32; 4] = [0.02, 0.063, 0.075, 1.0];

pub struct Nested {
    window: WinitGraphicsBackend<GlesRenderer>,
    tracker: OutputDamageTracker,
}

fn tracker(size: Size<i32, Physical>, scale: f64) -> OutputDamageTracker {
    OutputDamageTracker::new(size, scale, Transform::Flipped180)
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

    fn draw(&mut self, state: &State) -> Result<(), String> {
        let elements = state.elements(self.window.renderer());
        {
            let (renderer, mut target) = self.window.bind().map_err(text)?;
            self.tracker
                .render_output(renderer, &mut target, 0, &elements, BACKGROUND)
                .map_err(|error| match error {
                    DamageError::Rendering(error) => SwapBuffersError::from(error).to_string(),
                    error => error.to_string(),
                })?;
        }
        self.window.submit(None).map_err(text)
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
        self.redraw = false;
        let Some(mut nested) = self.nested.take() else {
            return;
        };
        if let Err(error) = nested.draw(self) {
            eprintln!("zestwm: {error}");
        }
        self.nested = Some(nested);
        self.presented();
        self.send_frames();
    }

    fn offer_gpu_buffers(&mut self) -> Result<(), String> {
        let Some(nested) = &mut self.nested else {
            return Ok(());
        };
        let renderer = nested.window.renderer();
        let formats = renderer.dmabuf_formats();
        let node = EGLDevice::device_for_display(renderer.egl_context().display())
            .ok()
            .and_then(|device| device.try_get_render_node().ok().flatten());
        let server = self.display.clone();
        let dmabuf = &mut self.protocols.dmabuf;
        if let Some(node) = node {
            let feedback = DmabufFeedbackBuilder::new(node.dev_id(), formats)
                .build()
                .map_err(text)?;
            dmabuf.create_global_with_default_feedback::<Self>(&server, &feedback);
            self.protocols.sync = node
                .dev_path()
                .and_then(|path| File::options().read(true).write(true).open(path).ok())
                .map(|file| DrmDeviceFd::new(DeviceFd::from(OwnedFd::from(file))))
                .filter(supports_syncobj_eventfd)
                .map(|device| DrmSyncobjState::new::<Self>(&server, device));
        } else {
            dmabuf.create_global::<Self>(&server, formats);
        }
        Ok(())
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

pub fn run(command: Vec<OsString>) -> Result<(), String> {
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
    state.nested = Some(Nested {
        window,
        tracker: tracker(size, scale),
    });
    state.offer_gpu_buffers()?;
    state.listen()?;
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
    state.start_x11(command);
    events.run(None, &mut state, State::refresh).map_err(text)
}
