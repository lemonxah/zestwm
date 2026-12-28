use crate::buffers::Buffers;
use crate::displays::{Hdr, Placed, Rotation, Screen, Shape, Vrr};
use crate::hdr::{self, Canvas, Glow, Panel};
use crate::monitors::{Name, Shown};
use crate::render::{BACKGROUND, Element, Viewer};
use crate::state::State;
use crate::text;
use smithay::backend::allocator::{Fourcc, Modifier};
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::gbm::{GbmAllocator, GbmBufferFlags, GbmDevice};
use smithay::backend::drm::compositor::{FrameFlags, PrimaryPlaneElement};
use smithay::backend::drm::exporter::gbm::GbmFramebufferExporter;
use smithay::backend::drm::output::{DrmOutput, DrmOutputManager, DrmOutputRenderElements};
use smithay::backend::drm::{
    DrmDevice, DrmDeviceFd, DrmDeviceNotifier, DrmEvent, DrmEventMetadata, DrmEventTime, DrmNode,
    NodeType, VrrSupport,
};
use smithay::backend::egl::context::ContextPriority;
use smithay::backend::egl::{EGLContext, EGLDevice, EGLDisplay};
use smithay::backend::renderer::ImportDma;
use smithay::backend::renderer::element::RenderElementStates;
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::backend::session::Session;
use smithay::backend::session::libseat::LibSeatSession;
use smithay::backend::udev::{UdevBackend, UdevEvent, primary_gpu};
use smithay::desktop::utils::OutputPresentationFeedback;
use smithay::output::{Mode, Output};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::drm::control::{
    Device as _, Mode as Timing, ModeTypeFlags, ResourceHandle, connector, crtc, property,
};
use smithay::reexports::rustix::fs::OFlags;
use smithay::reexports::wayland_protocols::wp::presentation_time::server::wp_presentation_feedback::Kind;
use smithay::utils::{DeviceFd, Raw, Size, Transform};
use smithay::wayland::presentation::Refresh;
use smithay_drm_extras::drm_scanner::{DrmScanEvent, DrmScanner};
use std::path::{Path, PathBuf};
use std::time::Duration;

type Allocator = GbmAllocator<DrmDeviceFd>;
type Exporter = GbmFramebufferExporter<DrmDeviceFd>;
type Feedback = Option<OutputPresentationFeedback>;
type Drawing = DrmOutput<Allocator, Exporter, Feedback, DrmDeviceFd>;
type Manager = DrmOutputManager<Allocator, Exporter, Feedback, DrmDeviceFd>;

const FORMATS: [Fourcc; 2] = [Fourcc::Argb8888, Fourcc::Abgr8888];
const DEEP_FORMATS: [Fourcc; 4] = [
    Fourcc::Xbgr2101010,
    Fourcc::Xrgb2101010,
    Fourcc::Abgr2101010,
    Fourcc::Argb2101010,
];
const PAUSE: Duration = Duration::from_millis(200);
const SLOWEST: Duration = Duration::from_micros(20_833);
const LEFT_BY_SESSIONS: [&str; 5] = [
    "HDR_OUTPUT_METADATA",
    "Colorspace",
    "CTM",
    "DEGAMMA_LUT",
    "GAMMA_LUT",
];

struct Head {
    name: Name,
    connector: connector::Handle,
    crtc: crtc::Handle,
    make: String,
    model: String,
    serial: String,
    millimetres: Size<i32, Raw>,
    modes: Vec<Timing>,
    can_vrr: bool,
    vrr: Vrr,
    lit: Option<(Drawing, Timing)>,
    is_waiting: bool,
    is_led: bool,
    is_timed: bool,
    drawn_at: Duration,
    problem: Option<String>,
    panel: Option<Panel>,
    hdr: Option<Hdr>,
    glow: Option<Glow>,
    canvas: Option<Canvas>,
    refused: Option<Option<Glow>>,
    is_lit: bool,
}

pub struct Graphics {
    pub(crate) session: LibSeatSession,
    is_active: bool,
    card: u64,
    manager: Manager,
    memory: Allocator,
    scanner: DrmScanner,
    renderer: GlesRenderer,
    heads: Vec<Head>,
}

struct Card {
    id: u64,
    device: DrmDevice,
    events: DrmDeviceNotifier,
    file: DrmDeviceFd,
}

fn reset(device: &DrmDevice, handle: impl ResourceHandle) {
    let Ok(properties) = device.get_properties(handle) else {
        return;
    };
    for (id, value) in properties {
        let Ok(info) = device.get_property(id) else {
            continue;
        };
        let name = info.name().to_string_lossy().into_owned();
        let is_known = LEFT_BY_SESSIONS.contains(&name.as_str());
        let can_be_unset = matches!(
            info.value_type(),
            property::ValueType::Blob | property::ValueType::Enum(_)
        );
        if is_known
            && can_be_unset
            && value != 0
            && let Err(error) = device.set_property(handle, id, 0)
        {
            eprintln!("zestwm: {name} of the last session stays: {error}");
        }
    }
}

fn property_of(device: &DrmDevice, connector: connector::Handle, name: &str) -> Option<u64> {
    let properties = device.get_properties(connector).ok()?;
    properties.into_iter().find_map(|(id, value)| {
        let info = device.get_property(id).ok()?;
        (info.name().to_str() == Ok(name)).then_some(value)
    })
}

fn is_on(device: &DrmDevice, connector: connector::Handle, name: &str) -> bool {
    property_of(device, connector, name).is_some_and(|value| value != 0)
}

pub fn read_edid(data: &[u8]) -> Option<(String, String, String)> {
    let maker = u16::from_be_bytes([*data.get(8)?, *data.get(9)?]);
    let letter = |shift: u16| {
        let number = u8::try_from(maker >> shift & 0x1f).unwrap_or_default();
        char::from(b'@' + number)
    };
    let make: String = [10, 5, 0].map(letter).iter().collect();
    let words = |kind: u8| {
        (54..126).step_by(18).find_map(|at| {
            let part = data.get(at..at + 18)?;
            let text = (part[..3] == [0, 0, 0] && part[3] == kind).then(|| &part[5..])?;
            let text = String::from_utf8_lossy(text);
            Some(text.lines().next().unwrap_or_default().trim().to_owned())
        })
    };
    Some((
        make,
        words(0xfc).unwrap_or_default(),
        words(0xff).unwrap_or_default(),
    ))
}

fn edid(device: &DrmDevice, connector: connector::Handle) -> Vec<u8> {
    property_of(device, connector, "EDID")
        .filter(|blob| *blob != 0)
        .and_then(|blob| device.get_property_blob(blob).ok())
        .unwrap_or_default()
}

fn use_formats(
    drawing: &Drawing,
    memory: &Allocator,
    renderer: &GlesRenderer,
    codes: &[Fourcc],
) -> Result<(), String> {
    let known = renderer.egl_context().dmabuf_render_formats();
    let mut problem = "the graphics driver has no fitting format".to_owned();
    for code in codes {
        let own = known.iter().filter(|format| format.code == *code);
        let modifiers: Vec<Modifier> = own.map(|format| format.modifier).collect();
        if modifiers.is_empty() {
            continue;
        }
        let done = drawing
            .with_compositor(|compositor| compositor.set_format(memory.clone(), *code, modifiers));
        match done {
            Ok(()) => return Ok(()),
            Err(error) => problem = text(error),
        }
    }
    Err(problem)
}

pub(crate) fn turned(rotation: Rotation) -> Transform {
    match rotation {
        Rotation::None => Transform::Normal,
        Rotation::Quarter => Transform::_90,
        Rotation::Half => Transform::_180,
        Rotation::ThreeQuarters => Transform::_270,
    }
}

impl Card {
    fn open(session: &mut LibSeatSession, id: u64, path: &Path) -> Result<Self, String> {
        let flags = OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK;
        let file = session.open(path, flags).map_err(text)?;
        let file = DrmDeviceFd::new(DeviceFd::from(file));
        let (device, events) = DrmDevice::new(file.clone(), true).map_err(text)?;
        Ok(Self {
            id,
            device,
            events,
            file,
        })
    }

    fn has_a_monitor(&self) -> bool {
        self.device.resource_handles().is_ok_and(|handles| {
            handles.connectors().iter().any(|connector| {
                self.device
                    .get_connector(*connector, false)
                    .is_ok_and(|info| info.state() == connector::State::Connected)
            })
        })
    }
}

impl Head {
    fn new(device: &DrmDevice, info: &connector::Info, crtc: crtc::Handle) -> Self {
        let edid = edid(device, info.handle());
        let (make, model, serial) = read_edid(&edid).unwrap_or_default();
        let panel = hdr::panel_of(&edid).filter(|_| hdr::can_switch(device, info.handle()));
        let (width, height) = info.size().unwrap_or((0, 0));
        Self {
            name: info.to_string().into(),
            connector: info.handle(),
            crtc,
            make,
            model,
            serial,
            millimetres: (width.cast_signed(), height.cast_signed()).into(),
            modes: info.modes().to_vec(),
            can_vrr: is_on(device, info.handle(), "vrr_capable"),
            vrr: Vrr::Off,
            lit: None,
            is_waiting: false,
            is_led: false,
            is_timed: false,
            drawn_at: Duration::ZERO,
            problem: None,
            panel,
            hdr: None,
            glow: None,
            canvas: None,
            refused: None,
            is_lit: false,
        }
    }

    fn screen(&self) -> Screen {
        let shape = |timing: &Timing| {
            let mode = Mode::from(*timing);
            Shape {
                width: mode.size.w,
                height: mode.size.h,
                refresh: mode.refresh,
                is_preferred: timing.mode_type().contains(ModeTypeFlags::PREFERRED),
            }
        };
        Screen {
            name: self.name.to_string(),
            make: self.make.clone(),
            model: self.model.clone(),
            modes: self.modes.iter().map(shape).collect(),
            can_vrr: self.can_vrr,
            can_hdr: self.panel.is_some(),
        }
    }

    fn shown(&self, placed: &Placed) -> Option<Shown> {
        Some(Shown {
            name: placed.name.clone(),
            make: self.make.clone(),
            model: self.model.clone(),
            serial: self.serial.clone(),
            millimetres: self.millimetres,
            mode: Mode::from(*self.modes.get(placed.mode?)?),
            scale: placed.scale,
            transform: turned(placed.rotation),
            area: placed.area,
            is_main: placed.is_main,
            spaces: placed.workspaces.clone(),
        })
    }

    fn go_dark(&mut self, device: &DrmDevice) {
        if self.glow.take().is_some()
            && let Err(error) = hdr::switch(device, self.connector, None)
        {
            eprintln!("zestwm: {}: HDR stays on: {error}", self.name);
        }
        self.canvas = None;
        self.is_lit = false;
        self.is_waiting = false;
        self.lit = None;
    }

    fn switch_hdr(
        &mut self,
        device: &DrmDevice,
        memory: &Allocator,
        renderer: &GlesRenderer,
    ) -> Result<(), String> {
        let wanted = self.hdr.zip(self.panel);
        let wanted = wanted.map(|(hdr, panel)| Glow::new(hdr, panel));
        let Some((drawing, _)) = self.lit.as_ref().filter(|_| wanted != self.glow) else {
            return Ok(());
        };
        if wanted.is_some() == self.glow.is_some() {
            self.glow = wanted;
            return Ok(());
        }
        if !self.is_lit || self.refused == Some(wanted) {
            return Ok(());
        }
        self.refused = Some(wanted);
        if wanted.is_some() {
            use_formats(drawing, memory, renderer, &DEEP_FORMATS)?;
        }
        let panel = wanted.map(|glow| glow.panel);
        if let Err(error) = hdr::switch(device, self.connector, panel) {
            if wanted.is_some() {
                use_formats(drawing, memory, renderer, &FORMATS)?;
            }
            return Err(error);
        }
        if wanted.is_none() {
            self.canvas = None;
            self.glow = None;
            use_formats(drawing, memory, renderer, &FORMATS)?;
        }
        self.glow = wanted;
        self.refused = None;
        Ok(())
    }

    fn frame(&self) -> Duration {
        let refresh = self
            .lit
            .as_ref()
            .map_or(0, |(_, timing)| Mode::from(*timing).refresh);
        let refresh = u64::try_from(refresh).unwrap_or(0).max(1000);
        Duration::from_nanos(1_000_000_000_000 / refresh)
    }
}

impl Graphics {
    fn new(session: LibSeatSession, card: Card) -> Result<(Self, DrmDeviceNotifier), String> {
        let gbm = GbmDevice::new(card.file.clone()).map_err(text)?;
        #[allow(unsafe_code)]
        let display = unsafe { EGLDisplay::new(gbm.clone()) }.map_err(text)?;
        let context =
            EGLContext::new_with_priority(&display, ContextPriority::High).map_err(text)?;
        #[allow(unsafe_code)]
        let renderer = unsafe { GlesRenderer::new(context) }.map_err(text)?;
        let formats = renderer.egl_context().dmabuf_render_formats().clone();
        let node = EGLDevice::device_for_display(&display)
            .ok()
            .and_then(|device| device.try_get_render_node().ok().flatten());
        let flags = GbmBufferFlags::RENDERING | GbmBufferFlags::SCANOUT;
        let memory = GbmAllocator::new(gbm.clone(), flags);
        let manager = DrmOutputManager::new(
            card.device,
            memory.clone(),
            GbmFramebufferExporter::new(gbm.clone(), node.into()),
            Some(gbm),
            FORMATS,
            formats,
        );
        let graphics = Self {
            is_active: session.is_active(),
            session,
            card: card.id,
            manager,
            memory,
            scanner: DrmScanner::new(),
            renderer,
            heads: Vec::new(),
        };
        Ok((graphics, card.events))
    }

    pub fn is_active(&self) -> bool {
        self.is_active
    }

    pub fn can_import(&mut self, dmabuf: &Dmabuf) -> bool {
        self.renderer.import_dmabuf(dmabuf, None).is_ok()
    }

    pub(crate) fn renderer(&mut self) -> &mut GlesRenderer {
        &mut self.renderer
    }

    fn head(&mut self, name: &str) -> Option<&mut Head> {
        self.heads.iter_mut().find(|head| *head.name == *name)
    }

    fn is_ready(&self, name: &str) -> bool {
        self.heads
            .iter()
            .any(|head| *head.name == *name && head.lit.is_some() && !head.is_waiting)
    }

    fn look(&mut self) -> Result<(), String> {
        let found = self
            .scanner
            .scan_connectors(self.manager.device())
            .map_err(|error| format!("the monitors are not found: {error}"))?;
        let device = self.manager.device();
        for event in found {
            match event {
                DrmScanEvent::Connected {
                    connector,
                    crtc: Some(crtc),
                } => {
                    if is_on(device, connector.handle(), "non-desktop") {
                        continue;
                    }
                    reset(device, connector.handle());
                    reset(device, crtc);
                    self.heads.push(Head::new(device, &connector, crtc));
                }
                DrmScanEvent::Connected {
                    connector,
                    crtc: None,
                } => eprintln!("zestwm: {connector} is one monitor too many"),
                DrmScanEvent::Changed { connector, .. } => {
                    let mut heads = self.heads.iter_mut();
                    if let Some(head) = heads.find(|head| head.connector == connector.handle()) {
                        head.modes = connector.modes().to_vec();
                    }
                }
                DrmScanEvent::Disconnected { connector, .. } => {
                    self.heads
                        .retain(|head| head.connector != connector.handle());
                }
            }
        }
        Ok(())
    }

    fn light_all(&mut self, state: &mut State) {
        loop {
            let screens: Vec<Screen> = self.heads.iter().map(Head::screen).collect();
            let placed = state.config.displays.resolve(&screens);
            state.displays.set_screens(screens);
            let mut shown = Vec::new();
            for (head, placed) in self.heads.iter_mut().zip(&placed) {
                head.vrr = placed.vrr;
                head.hdr = placed.hdr;
                head.refused = None;
                match placed.is_on.then(|| head.shown(placed)).flatten() {
                    Some(new) => shown.push(new),
                    None => head.go_dark(self.manager.device()),
                }
            }
            state.set_monitors(shown);
            let is_done = placed.iter().filter(|placed| placed.is_on).all(|placed| {
                let output = state
                    .monitor_named(&placed.name)
                    .map(|monitor| monitor.output.clone());
                let (Some(output), Some(at)) = (output, placed.mode) else {
                    return true;
                };
                match self.light(&placed.name, at, &output) {
                    Ok(()) => true,
                    Err(error) => {
                        eprintln!("zestwm: {} does not show this mode: {error}", placed.name);
                        let heads = self.heads.iter_mut();
                        for head in heads.filter(|head| *head.name == *placed.name) {
                            head.go_dark(self.manager.device());
                            head.modes.remove(at);
                        }
                        false
                    }
                }
            });
            if is_done {
                break;
            }
        }
    }

    fn light(&mut self, name: &str, at: usize, output: &Output) -> Result<(), String> {
        let Some(head) = self.heads.iter_mut().find(|head| *head.name == *name) else {
            return Ok(());
        };
        let Some(timing) = head.modes.get(at).copied() else {
            return Ok(());
        };
        let nothing = DrmOutputRenderElements::<GlesRenderer, Element>::default();
        if let Some((drawing, now)) = &mut head.lit {
            if *now == timing {
                return Ok(());
            }
            if drawing
                .use_mode(timing, &mut self.renderer, &nothing)
                .is_ok()
            {
                *now = timing;
                return Ok(());
            }
            head.go_dark(self.manager.device());
        }
        let mut planes = self.manager.device().planes(&head.crtc).map_err(text)?;
        planes.overlay.clear();
        let drawing = self
            .manager
            .lock()
            .initialize_output(
                head.crtc,
                timing,
                &[head.connector],
                output,
                Some(planes),
                &mut self.renderer,
                &nothing,
            )
            .map_err(text)?;
        head.lit = Some((drawing, timing));
        head.is_waiting = false;
        head.is_lit = false;
        Ok(())
    }

    fn draw(
        &mut self,
        state: &mut State,
        name: &Name,
    ) -> Result<Option<RenderElementStates>, String> {
        let renderer = &mut self.renderer;
        if let Some(head) = self.heads.iter_mut().find(|head| head.name == *name) {
            let device = self.manager.device();
            if let Err(error) = head.switch_hdr(device, &self.memory, renderer) {
                eprintln!("zestwm: {name}: HDR does not change: {error}");
            }
            let glow = head.glow;
            state.set_glow(name, glow);
        }
        state.photograph_for_picker(renderer, name);
        let Some(monitor) = state.monitor_named(name) else {
            return Ok(None);
        };
        let elements = state.elements(renderer, monitor, Viewer::Screen);
        let is_fullscreen = !state.is_locked() && state.fullscreen_in(monitor.space).is_some();
        let Some(head) = self.heads.iter_mut().find(|head| head.name == *name) else {
            return Ok(None);
        };
        let Some((drawing, _)) = &mut head.lit else {
            return Ok(None);
        };
        let (connector, wanted) = (head.connector, head.vrr);
        let is_variable = drawing.with_compositor(|compositor| {
            let support = compositor.vrr_supported(connector);
            let vrr = match support.unwrap_or(VrrSupport::NotSupported) {
                VrrSupport::NotSupported => false,
                VrrSupport::RequiresModeset => wanted != Vrr::Off,
                VrrSupport::Supported => match wanted {
                    Vrr::Off => false,
                    Vrr::Fullscreen => is_fullscreen,
                    Vrr::Always => true,
                },
            };
            if compositor.vrr_enabled() != vrr
                && let Err(error) = compositor.use_vrr(vrr)
            {
                eprintln!("zestwm: {name}: variable refresh rate: {error}");
            }
            compositor.vrr_enabled()
        });
        head.is_led = is_variable && is_fullscreen;
        let mut flags = FrameFlags::ALLOW_PRIMARY_PLANE_SCANOUT;
        let mut states = None;
        let elements = if let Some(glow) = head.glow {
            let drawn = hdr::drawn(&mut head.canvas, renderer, elements, monitor, glow)
                .inspect_err(|_| head.hdr = None)?;
            states = drawn.1;
            drawn.0
        } else {
            if state.config.pointer.hardware_cursor {
                flags |= FrameFlags::ALLOW_CURSOR_PLANE_SCANOUT;
            }
            elements
        };
        let frame = drawing
            .render_frame(renderer, &elements, BACKGROUND, flags)
            .map_err(text)?;
        if frame.is_empty {
            return Ok(None);
        }
        if frame.needs_sync()
            && let PrimaryPlaneElement::Swapchain(element) = &frame.primary_element
        {
            element.sync.wait().map_err(text)?;
        }
        let states = states.unwrap_or_else(|| frame.states.clone());
        drop(frame);
        let feedback = state.take_feedback(name, &states);
        drawing.queue_frame(feedback).map_err(text)?;
        head.is_waiting = true;
        head.drawn_at = state.moment;
        Ok(Some(states))
    }

    fn leave_hdr(&mut self) {
        let device = self.manager.device();
        for head in &mut self.heads {
            if head.glow.is_some() {
                let _ = hdr::switch(device, head.connector, None);
            }
        }
    }

    fn darken(&mut self) {
        for head in &mut self.heads {
            if let Some((drawing, _)) = &mut head.lit {
                let name = &head.name;
                drawing.with_compositor(|compositor| {
                    if let Err(error) = compositor.clear() {
                        eprintln!("zestwm: {name} stays on: {error}");
                    }
                });
            }
        }
    }

    fn start_again(&mut self) {
        let mut manager = self.manager.lock();
        let _ = manager.device_mut().reset_state();
        for compositor in manager.compositors().values() {
            if let Ok(mut compositor) = compositor.lock() {
                let _ = compositor.reset_state();
            }
        }
    }
}

impl Drop for Graphics {
    fn drop(&mut self) {
        if self.is_active {
            self.leave_hdr();
        }
    }
}

impl State {
    pub(crate) fn start_graphics(&mut self, session: &LibSeatSession) -> Result<(), String> {
        let seat = session.seat();
        let udev = UdevBackend::new(&seat).map_err(text)?;
        let first = primary_gpu(&seat).ok().flatten();
        let mut cards: Vec<(u64, PathBuf)> = udev
            .device_list()
            .map(|(id, path)| (id, path.to_owned()))
            .collect();
        cards.sort_by_key(|(id, path)| {
            let renders = DrmNode::from_dev_id(*id)
                .ok()
                .and_then(|node| node.node_with_type(NodeType::Render))
                .is_some_and(|node| node.is_ok());
            (!renders, Some(path) != first.as_ref(), path.clone())
        });
        let mut own = session.clone();
        let mut problems = Vec::new();
        let mut opened = Vec::new();
        for (id, path) in cards {
            match Card::open(&mut own, id, &path) {
                Ok(card) => opened.push((path, card)),
                Err(error) => problems.push(format!("{}: {error}", path.display())),
            }
        }
        opened.sort_by_key(|(_, card)| !card.has_a_monitor());
        let mut started = None;
        for (path, card) in opened {
            match Graphics::new(session.clone(), card) {
                Ok(new) => {
                    started = Some(new);
                    break;
                }
                Err(error) => problems.push(format!("{}: {error}", path.display())),
            }
        }
        let (graphics, events) = started.ok_or_else(|| {
            let problems = problems.join(", ");
            format!("there is no graphics card that can be used. {problems}")
        })?;
        for problem in &problems {
            eprintln!("zestwm: {problem}");
        }
        let card = graphics.card;
        let buffers = Buffers::of(&graphics.renderer);
        self.graphics = Some(graphics);
        self.handle
            .insert_source(events, |event, about, state| match event {
                DrmEvent::VBlank(crtc) => state.frame_is_shown(crtc, about.as_ref()),
                DrmEvent::Error(error) => eprintln!("zestwm: graphics card: {error}"),
            })
            .map_err(text)?;
        self.handle
            .insert_source(udev, move |event, _, state| match event {
                UdevEvent::Changed { device_id } if device_id == card => state.look_for_monitors(),
                UdevEvent::Removed { device_id } if device_id == card => {
                    eprintln!("zestwm: the graphics card was removed");
                    state.signal.stop();
                }
                _ => {}
            })
            .map_err(text)?;
        self.offer_buffers(buffers)?;
        self.look_for_monitors();
        self.warp_to_main();
        Ok(())
    }

    fn look_for_monitors(&mut self) {
        let Some(graphics) = self.graphics.as_mut().filter(|own| own.is_active) else {
            return;
        };
        if let Err(error) = graphics.look() {
            eprintln!("zestwm: {error}");
        }
        self.light_monitors();
        if let Some(tell) = &self.tell {
            tell.tell();
        }
    }

    pub(crate) fn light_monitors(&mut self) {
        let Some(mut graphics) = self.graphics.take_if(|own| own.is_active) else {
            return;
        };
        graphics.light_all(self);
        self.graphics = Some(graphics);
        self.redraw = true;
    }

    pub(crate) fn pause(&mut self) {
        if let Some(graphics) = &mut self.graphics {
            graphics.is_active = false;
            graphics.leave_hdr();
            graphics.manager.pause();
        }
        self.confirm_lock();
    }

    pub(crate) fn resume(&mut self) {
        let Some(graphics) = &mut self.graphics else {
            return;
        };
        graphics.is_active = true;
        if let Err(error) = graphics.manager.lock().activate(true) {
            eprintln!("zestwm: the graphics card does not return: {error}");
        }
        let device = graphics.manager.device();
        for head in &mut graphics.heads {
            reset(device, head.connector);
            reset(device, head.crtc);
            if let Ok(info) = device.get_connector(head.connector, false)
                && !info.modes().is_empty()
            {
                head.modes = info.modes().to_vec();
            }
            head.is_waiting = false;
            head.is_lit = false;
            head.canvas = None;
            if head.glow.take().is_some()
                && let Some((drawing, _)) = &head.lit
                && let Err(error) =
                    use_formats(drawing, &graphics.memory, &graphics.renderer, &FORMATS)
            {
                eprintln!("zestwm: {}: {error}", head.name);
            }
        }
        self.redraw = true;
        self.look_for_monitors();
    }

    fn frame_is_shown(&mut self, crtc: crtc::Handle, about: Option<&DrmEventMetadata>) {
        let now = self.clock.now();
        let Some(graphics) = &mut self.graphics else {
            return;
        };
        let Some(head) = graphics.heads.iter_mut().find(|head| head.crtc == crtc) else {
            return;
        };
        head.is_waiting = false;
        if !std::mem::replace(&mut head.is_lit, true) && head.hdr.is_some() {
            let name = head.name.clone();
            self.redraw_monitor(&name);
        }
        let Some(graphics) = &mut self.graphics else {
            return;
        };
        let Some(head) = graphics.heads.iter_mut().find(|head| head.crtc == crtc) else {
            return;
        };
        let frame = head.frame();
        let Some((drawing, _)) = &mut head.lit else {
            return;
        };
        let sequence = about.map_or(0, |about| about.sequence);
        let flipped = about.and_then(|about| match about.time {
            DrmEventTime::Monotonic(time) if !time.is_zero() => Some(time),
            _ => None,
        });
        let (time, flags) = match flipped {
            Some(time) => (
                time.into(),
                Kind::Vsync | Kind::HwClock | Kind::HwCompletion,
            ),
            None => (now, Kind::Vsync),
        };
        let refresh = if drawing.with_compositor(|compositor| compositor.vrr_enabled()) {
            Refresh::variable(frame)
        } else {
            Refresh::fixed(frame)
        };
        match drawing.frame_submitted() {
            Ok(Some(Some(mut feedback))) => {
                feedback.presented(time, refresh, sequence.into(), flags);
            }
            Ok(_) => {}
            Err(error) => {
                eprintln!("zestwm: {}: {error}", head.name);
                let name = head.name.clone();
                self.redraw_monitor(&name);
            }
        }
    }

    pub(crate) fn turn_screens(&mut self, is_on: bool) {
        if self.is_dark != is_on {
            return;
        }
        self.is_dark = !is_on;
        let Some(graphics) = self.graphics.as_mut().filter(|own| own.is_active) else {
            return;
        };
        if is_on {
            for head in &mut graphics.heads {
                head.is_waiting = false;
            }
            self.redraw = true;
        } else {
            graphics.darken();
        }
    }

    pub(crate) fn draw_monitors(&mut self) {
        let is_ready = |own: &&Graphics| own.is_active && !self.is_dark;
        let Some(graphics) = self.graphics.as_ref().filter(is_ready) else {
            return;
        };
        let due: Vec<Name> = self
            .monitors
            .iter()
            .filter(|monitor| monitor.redraw && graphics.is_ready(&monitor.name))
            .map(|monitor| monitor.name.clone())
            .collect();
        for name in due {
            self.draw_monitor(&name);
        }
    }

    pub(crate) fn pointer_can_wait(&mut self, name: &Name) -> bool {
        let now = self.moment;
        let Some(head) = self.graphics.as_mut().and_then(|own| own.head(name)) else {
            return false;
        };
        let left = (head.drawn_at + SLOWEST).saturating_sub(now);
        if !head.is_led || left.is_zero() {
            return false;
        }
        if std::mem::replace(&mut head.is_timed, true) {
            return true;
        }
        let name = name.clone();
        let timer = Timer::from_duration(left);
        let waiting = self.handle.insert_source(timer, move |_, (), state| {
            if let Some(head) = state.graphics.as_mut().and_then(|own| own.head(&name)) {
                head.is_timed = false;
            }
            TimeoutAction::Drop
        });
        waiting.is_ok()
    }

    fn draw_monitor(&mut self, name: &Name) {
        let Some(mut graphics) = self.graphics.take() else {
            return;
        };
        if let Some(monitor) = self.monitor_mut(name) {
            monitor.redraw = false;
        }
        let drawn = graphics.draw(self, name);
        let mut later = None;
        if let Some(head) = graphics.head(name) {
            match &drawn {
                Ok(Some(_)) => head.problem = None,
                Ok(None) => later = Some(head.frame()),
                Err(error) => {
                    later = Some(PAUSE);
                    let is_known = head.problem.as_ref() == Some(error);
                    head.problem = Some(error.clone());
                    if is_known {
                        graphics.start_again();
                    } else {
                        eprintln!("zestwm: {name} shows nothing: {error}");
                    }
                }
            }
        }
        if later.is_some()
            && let Some(head) = graphics.head(name)
        {
            head.is_waiting = true;
        }
        self.graphics = Some(graphics);
        if drawn.is_ok() {
            self.is_drawn(name);
        } else {
            self.redraw_monitor(name);
        }
        match later {
            Some(time) => self.answer_later(name, time),
            None => self.send_frames(name),
        }
    }

    fn answer_later(&mut self, name: &Name, after: Duration) {
        let name = name.clone();
        let waiting =
            self.handle
                .insert_source(Timer::from_duration(after), move |_, (), state| {
                    if let Some(head) = state.graphics.as_mut().and_then(|own| own.head(&name)) {
                        head.is_waiting = false;
                    }
                    state.send_frames(&name);
                    TimeoutAction::Drop
                });
        if let Err(error) = waiting {
            eprintln!("zestwm: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_monitor_tells_its_name() {
        let mut data = vec![0; 128];
        data[8..10].copy_from_slice(&[0x10, 0xac]);
        data[72..77].copy_from_slice(&[0, 0, 0, 0xfc, 0]);
        data[77..90].copy_from_slice(b"DELL S2340L\n ");
        data[90..95].copy_from_slice(&[0, 0, 0, 0xff, 0]);
        data[95..108].copy_from_slice(b"C3W4T2B8\n    ");
        assert_eq!(
            read_edid(&data),
            Some(("DEL".into(), "DELL S2340L".into(), "C3W4T2B8".into()))
        );
        assert_eq!(read_edid(&data[..5]), None);
    }
}
