use crate::control::names;
use crate::monitors::Name;
use crate::previews::{Preview, shrunk};
use crate::render::{BACKGROUND, Element, Viewer};
use crate::screencopy::{Copy, Reel};
use crate::state::State;
use crate::text;
use serde_json::{Value, json};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::gles::{GlesRenderer, GlesTarget, GlesTexture};
use smithay::backend::renderer::{Bind, ExportMem, Offscreen};
use smithay::desktop::Window;
use smithay::output::{Output, WeakOutput};
use smithay::reexports::wayland_server::Client;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_shm::Format;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Buffer, Physical, Rectangle, Size, Transform};
use smithay::wayland::dmabuf::get_dmabuf;
use smithay::wayland::foreign_toplevel_list::{
    ForeignToplevelHandle, ForeignToplevelListHandler, ForeignToplevelListState,
};
use smithay::wayland::image_capture_source::{
    ImageCaptureSource, ImageCaptureSourceHandler, OutputCaptureSourceHandler,
    OutputCaptureSourceState, ToplevelCaptureSourceHandler, ToplevelCaptureSourceState,
};
use smithay::wayland::image_copy_capture::{
    BufferConstraints, CaptureFailureReason, DmabufConstraints, Frame, FrameRef,
    ImageCopyCaptureHandler, ImageCopyCaptureState, Session, SessionRef,
};
use smithay::wayland::shm::{with_buffer_contents, with_buffer_contents_mut};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

pub(crate) const FORMATS: [Format; 4] = [
    Format::Argb8888,
    Format::Xrgb8888,
    Format::Abgr8888,
    Format::Xbgr8888,
];
pub(crate) const PLANE_FORMATS: [Fourcc; 4] = [
    Fourcc::Argb8888,
    Fourcc::Xrgb8888,
    Fourcc::Abgr8888,
    Fourcc::Xbgr8888,
];
pub(crate) const DEPTH: i32 = 4;
const STARTING: Duration = Duration::from_secs(2);

#[derive(Clone)]
enum Subject {
    Monitor(WeakOutput),
    Window(u64),
}

struct Known {
    session: Session,
    subject: Subject,
    preview: Option<Preview>,
    drawn: Option<u64>,
    since: Instant,
    stream: Option<u64>,
}

#[derive(Default)]
pub struct Captures {
    known: Vec<Known>,
    waiting: Vec<(SessionRef, Frame)>,
    pub(crate) copies: Vec<Copy>,
    pub(crate) reels: Vec<Reel>,
    streams: u64,
    pub(crate) planes: Option<DmabufConstraints>,
}

struct View {
    monitor: Name,
    size: Size<i32, Physical>,
    shown: Size<i32, Physical>,
    scale: f64,
    drawn: u64,
}

#[derive(Clone, Copy)]
pub(crate) struct Shot {
    pub(crate) size: Size<i32, Physical>,
    pub(crate) scale: f64,
    pub(crate) turn: Transform,
    pub(crate) part: Rectangle<i32, Buffer>,
}

impl Shot {
    pub(crate) fn whole(size: Size<i32, Physical>, scale: f64, turn: Transform) -> Self {
        Self {
            size,
            scale,
            turn,
            part: Rectangle::from_size((size.w, size.h).into()),
        }
    }

    pub(crate) fn tracker(&self) -> OutputDamageTracker {
        OutputDamageTracker::new(self.size, self.scale, self.turn)
    }
}

fn fill(
    renderer: &mut GlesRenderer,
    buffer: &WlBuffer,
    elements: &[Element],
    shot: &Shot,
) -> Result<(), String> {
    let mut texture: GlesTexture = renderer
        .create_buffer(Fourcc::Abgr8888, (shot.size.w, shot.size.h).into())
        .map_err(text)?;
    let mut target = renderer.bind(&mut texture).map_err(text)?;
    shot.tracker()
        .render_output(renderer, &mut target, 0, elements, BACKGROUND)
        .map_err(text)?;
    read(renderer, &target, buffer, shot.part)
}

fn read(
    renderer: &mut GlesRenderer,
    target: &GlesTarget<'_>,
    buffer: &WlBuffer,
    part: Rectangle<i32, Buffer>,
) -> Result<(), String> {
    let format = with_buffer_contents(buffer, |_, _, about| about.format).map_err(text)?;
    let order = match format {
        Format::Argb8888 | Format::Xrgb8888 => Fourcc::Argb8888,
        _ => Fourcc::Abgr8888,
    };
    let copy = renderer
        .copy_framebuffer(target, part, order)
        .map_err(text)?;
    let pixels = renderer.map_texture(&copy).map_err(text)?;
    let filled = with_buffer_contents_mut(buffer, |start, length, about| {
        let number = |value: i32| usize::try_from(value).unwrap_or_default();
        let row = number(part.size.w * DEPTH).max(1);
        for (at, line) in pixels.chunks_exact(row).enumerate() {
            let offset = number(about.offset) + at * number(about.stride);
            if offset + row > length {
                return Err("the buffer is too small");
            }
            #[allow(unsafe_code)]
            unsafe {
                std::ptr::copy_nonoverlapping(line.as_ptr(), start.add(offset), row);
            }
        }
        Ok(())
    });
    filled.map_err(text)?.map_err(str::to_owned)
}

pub(crate) fn draw(
    renderer: &mut GlesRenderer,
    buffer: &WlBuffer,
    elements: &[Element],
    shot: &Shot,
) -> Result<(), String> {
    let Ok(dmabuf) = get_dmabuf(buffer) else {
        return fill(renderer, buffer, elements, shot);
    };
    let mut dmabuf = dmabuf.clone();
    let mut target = renderer.bind(&mut dmabuf).map_err(text)?;
    let mut tracker = shot.tracker();
    let drawn = tracker
        .render_output(renderer, &mut target, 0, elements, BACKGROUND)
        .map_err(text)?;
    drawn.sync.wait().map_err(text)
}

pub(crate) fn copy_subject(from: &ImageCaptureSource, to: &ImageCaptureSource) {
    if let Some(subject) = from.user_data().get::<Subject>().cloned() {
        to.user_data().insert_if_missing_threadsafe(|| subject);
    }
}

impl Captures {
    pub(crate) fn next_stream(&mut self) -> u64 {
        self.streams += 1;
        self.streams
    }
}

impl State {
    pub(crate) fn known_captures(&self) -> BTreeMap<u64, Value> {
        let told = |id: u64, monitor: Option<&str>, window: Option<u64>, client: Option<Client>| {
            let about = client.and_then(|client| client.get_credentials(&self.display).ok());
            let pid = about.map(|about| about.pid);
            let capture = json!({"id": id, "monitor": monitor, "window": window, "pid": pid});
            (id, capture)
        };
        let sessions = self.captures.known.iter().filter_map(|known| {
            let client = known.session.client();
            Some(match &known.subject {
                Subject::Monitor(output) => {
                    let monitor = self.monitor_with(&output.upgrade()?)?;
                    told(known.stream?, Some(&monitor.name), None, client)
                }
                Subject::Window(window) => told(known.stream?, None, Some(*window), client),
            })
        });
        let reels = self.captures.reels.iter().filter_map(|reel| {
            let client = Some(reel.client.clone());
            Some(told(reel.stream?, Some(&reel.monitor), None, client))
        });
        sessions.chain(reels).collect()
    }

    fn view(&self, subject: &Subject, preview: Option<Preview>) -> Option<View> {
        let shown = |size| preview.map_or(size, |preview| preview.size(size));
        match subject {
            Subject::Monitor(output) => {
                let monitor = self.monitor_with(&output.upgrade()?)?;
                let size = monitor.shown_size();
                Some(View {
                    monitor: monitor.name.clone(),
                    size,
                    shown: shown(size),
                    scale: monitor.scale(),
                    drawn: monitor.drawn,
                })
            }
            Subject::Window(id) => {
                let pane = self.panes.iter().find(|pane| pane.id == *id)?;
                let monitor = self.monitor_of(pane.space);
                let size = pane.window.geometry().size;
                let size = size.to_physical_precise_round(monitor.scale());
                Some(View {
                    monitor: monitor.name.clone(),
                    size,
                    shown: shown(size),
                    scale: monitor.scale(),
                    drawn: preview.map_or(monitor.drawn, |_| pane.commits),
                })
            }
        }
    }

    fn constraints(&self, view: &View, preview: Option<Preview>) -> BufferConstraints {
        let planes = self.captures.planes.as_ref();
        BufferConstraints {
            size: (view.shown.w, view.shown.h).into(),
            shm: FORMATS.to_vec(),
            dma: planes.filter(|_| preview.is_none()).cloned(),
        }
    }

    fn capture(
        &mut self,
        subject: &Subject,
        view: &View,
        preview: Option<Preview>,
        has_pointer: bool,
        buffer: &WlBuffer,
    ) -> Result<(), String> {
        let gone = "there is nothing to capture";
        let viewer = preview.map_or(Viewer::Picture, |preview| Viewer::Preview(preview.by));
        self.with_renderer(|state, renderer| {
            let elements = match subject {
                Subject::Monitor(_) => {
                    let monitor = state.monitor_named(&view.monitor).ok_or(gone)?;
                    if has_pointer {
                        state.elements(renderer, monitor, viewer)
                    } else {
                        state.scene(renderer, monitor, viewer)
                    }
                }
                Subject::Window(id) => {
                    let mut panes = state.panes.iter();
                    let pane = panes.find(|pane| pane.id == *id).ok_or(gone)?;
                    state.window_alone(renderer, pane, view.scale, has_pointer)
                }
            };
            let shot = Shot::whole(view.size, view.scale, Transform::Normal);
            if preview.is_none() {
                return draw(renderer, buffer, &elements, &shot);
            }
            let mut picture = shrunk(renderer, &elements, &shot, view.shown)?;
            let target = renderer.bind(&mut picture).map_err(text)?;
            let all = Rectangle::from_size((view.shown.w, view.shown.h).into());
            read(renderer, &target, buffer, all)
        })
    }

    pub(crate) fn take_captures(&mut self) {
        if self.captures.waiting.is_empty() {
            return;
        }
        for (session, frame) in std::mem::take(&mut self.captures.waiting) {
            let mut known = self.captures.known.iter();
            let Some(at) = known.position(|known| known.session == session) else {
                frame.fail(CaptureFailureReason::Stopped);
                continue;
            };
            let known = &self.captures.known[at];
            let (subject, preview) = (known.subject.clone(), known.preview);
            let has_started = preview.is_some() || known.since.elapsed() > STARTING;
            let drawn = known.drawn.filter(|_| has_started);
            let Some(view) = self.view(&subject, preview) else {
                frame.fail(CaptureFailureReason::Stopped);
                self.captures.known.remove(at);
                continue;
            };
            let is_hidden = self.is_locked() && matches!(subject, Subject::Window(_));
            if drawn == Some(view.drawn) || is_hidden {
                self.captures.waiting.push((session, frame));
                continue;
            }
            let size = (view.shown.w, view.shown.h).into();
            let agreed = session.current_constraints();
            if agreed.is_none_or(|agreed| agreed.size != size) {
                session.update_constraints(self.constraints(&view, preview));
                frame.fail(CaptureFailureReason::BufferConstraints);
                continue;
            }
            self.captures.known[at].drawn = Some(view.drawn);
            let has_pointer = session.draw_cursor();
            match self.capture(&subject, &view, preview, has_pointer, &frame.buffer()) {
                Ok(()) => {
                    let all = vec![Rectangle::from_size(size)];
                    frame.success(Transform::Normal, all, self.clock.now());
                    if let (Subject::Window(id), Some(_)) = (&subject, preview) {
                        self.let_previewed_on(*id);
                    }
                }
                Err(error) => {
                    eprintln!("zestwm: {}: no picture: {error}", view.monitor);
                    frame.fail(CaptureFailureReason::Unknown);
                }
            }
        }
    }

    pub(crate) fn is_captured(&self, id: u64) -> bool {
        let mut known = self.captures.known.iter();
        known.any(|known| matches!(known.subject, Subject::Window(own) if own == id))
    }

    pub(crate) fn drop_captures(&mut self) {
        let known = std::mem::take(&mut self.captures.known);
        let is_there = |known: &Known| self.view(&known.subject, None).is_some();
        self.captures.known = known.into_iter().filter(is_there).collect();
    }

    pub(crate) fn announce(&mut self, window: &Window) {
        let (title, app) = names(window);
        let list = &mut self.protocols.windows;
        let handle = list.new_toplevel::<Self>(title, app);
        let id = self.pane(window).map(|pane| pane.id);
        if let Some(id) = id {
            handle.user_data().insert_if_missing_threadsafe(|| id);
        }
        if let Some(pane) = self.pane_mut(window) {
            pane.handle = Some(handle);
        }
    }

    pub(crate) fn tell_names_of(&mut self, surface: &WlSurface) {
        self.redraw = true;
        let Some(pane) = self.pane_of(surface) else {
            return;
        };
        let Some(handle) = &pane.handle else {
            return;
        };
        let (title, app) = names(&pane.window);
        if handle.title() == title && handle.app_id() == app {
            return;
        }
        handle.send_title(&title);
        handle.send_app_id(&app);
        handle.send_done();
    }

    fn subject_of(&self, source: &ImageCaptureSource) -> Option<Subject> {
        source.user_data().get::<Subject>().cloned()
    }
}

impl ImageCopyCaptureHandler for State {
    fn image_copy_capture_state(&mut self) -> &mut ImageCopyCaptureState {
        &mut self.protocols.capture
    }

    fn capture_constraints(&mut self, source: &ImageCaptureSource) -> Option<BufferConstraints> {
        let preview = Preview::of(source);
        let view = self.view(&self.subject_of(source)?, preview)?;
        Some(self.constraints(&view, preview))
    }

    fn new_session(&mut self, session: Session) {
        let source = session.source();
        if let Some(subject) = self.subject_of(&source) {
            self.captures.known.push(Known {
                session,
                subject,
                preview: Preview::of(&source),
                drawn: None,
                since: Instant::now(),
                stream: None,
            });
        }
    }

    fn frame(&mut self, session: &SessionRef, frame: Frame) {
        let mut known = self.captures.known.iter();
        let goes_on = |known: &Known| {
            known.session == *session
                && known.preview.is_none()
                && known.drawn.is_some()
                && known.stream.is_none()
        };
        if let Some(at) = known.position(goes_on) {
            self.captures.known[at].stream = Some(self.captures.next_stream());
        }
        self.captures.waiting.push((session.clone(), frame));
    }

    fn frame_aborted(&mut self, frame: FrameRef) {
        self.captures.waiting.retain(|(_, known)| *known != frame);
    }

    fn session_destroyed(&mut self, session: SessionRef) {
        self.captures.waiting.retain(|(known, _)| *known != session);
        self.captures.known.retain(|known| known.session != session);
    }
}

impl ImageCaptureSourceHandler for State {}

impl OutputCaptureSourceHandler for State {
    fn output_capture_source_state(&mut self) -> &mut OutputCaptureSourceState {
        &mut self.protocols.monitor_sources
    }

    fn output_source_created(&mut self, source: ImageCaptureSource, output: &Output) {
        let subject = Subject::Monitor(output.downgrade());
        source.user_data().insert_if_missing_threadsafe(|| subject);
    }
}

impl ToplevelCaptureSourceHandler for State {
    fn toplevel_capture_source_state(&mut self) -> &mut ToplevelCaptureSourceState {
        &mut self.protocols.window_sources
    }

    fn toplevel_source_created(
        &mut self,
        source: ImageCaptureSource,
        window: ForeignToplevelHandle,
    ) {
        if let Some(id) = window.user_data().get::<u64>() {
            let subject = Subject::Window(*id);
            source.user_data().insert_if_missing_threadsafe(|| subject);
        }
    }
}

impl ForeignToplevelListHandler for State {
    fn foreign_toplevel_list_state(&mut self) -> &mut ForeignToplevelListState {
        &mut self.protocols.windows
    }
}
