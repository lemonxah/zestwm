use crate::buffers::Buffers;
use crate::displays::{Hdr, Placed, Rotation, Screen, Shape, Vrr};
use crate::gamma::{Ramp, Table};
use crate::hdr::{self, Canvas, Finish, Glow, Panel};
use crate::monitors::{Name, Shown};
use crate::render::{BACKGROUND, Element, Viewer};
use crate::state::State;
use crate::tearing::{self, Direct, can_tear};
use crate::text;
use smithay::backend::allocator::{Format, Fourcc, Modifier};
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
use smithay::backend::renderer::element::{Id, RenderElementStates};
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::backend::session::Session;
use smithay::backend::session::libseat::LibSeatSession;
use smithay::backend::udev::{UdevBackend, UdevEvent, primary_gpu};
use smithay::desktop::utils::OutputPresentationFeedback;
use smithay::output::{Mode, Output};
use smithay::reexports::calloop::RegistrationToken;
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
use std::rc::Rc;
use std::time::Duration;

type Allocator = GbmAllocator<DrmDeviceFd>;
type Exporter = GbmFramebufferExporter<DrmDeviceFd>;
pub(crate) type Feedback = Option<OutputPresentationFeedback>;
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
    can_tear: bool,
    tearing: bool,
    direct: Option<Direct>,
    untearable: Option<Id>,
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
    table: Option<Table>,
    is_lit: bool,
}

pub struct Graphics {
    pub(crate) session: LibSeatSession,
    is_active: bool,
    renderer: GlesRenderer,
    boards: Vec<Board>,
}

struct Board {
    id: u64,
    is_main: bool,
    manager: Manager,
    memory: Allocator,
    formats: Vec<Format>,
    scanner: DrmScanner,
    heads: Vec<Head>,
    events: Option<RegistrationToken>,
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
    known: &[Format],
    codes: &[Fourcc],
) -> Result<(), String> {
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
            can_tear: false,
            tearing: false,
            direct: None,
            untearable: None,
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
            table: Table::of(device, crtc),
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
            can_tear: self.can_tear,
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
            profile: placed.profile.clone(),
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
        self.direct = None;
    }

    fn switch_hdr(
        &mut self,
        device: &DrmDevice,
        memory: &Allocator,
        formats: &[Format],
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
            use_formats(drawing, memory, formats, &DEEP_FORMATS)?;
        }
        let panel = wanted.map(|glow| glow.panel);
        if let Err(error) = hdr::switch(device, self.connector, panel) {
            if wanted.is_some() {
                use_formats(drawing, memory, formats, &FORMATS)?;
            }
            return Err(error);
        }
        if wanted.is_none() {
            self.canvas = None;
            self.glow = None;
            use_formats(drawing, memory, formats, &FORMATS)?;
        }
        self.glow = wanted;
        self.refused = None;
        Ok(())
    }

    fn left_to_draw(&mut self, device: &DrmDevice, ramp: Option<Rc<Ramp>>) -> Option<Rc<Ramp>> {
        let Some(table) = &mut self.table else {
            return ramp;
        };
        let wanted = ramp.as_ref().filter(|_| self.glow.is_none());
        let Err(error) = table.set(device, wanted) else {
            return ramp.filter(|_| self.glow.is_some());
        };
        eprintln!(
            "zestwm: {}: the graphics card does not take the gamma ramp: {error}",
            self.name
        );
        if wanted.is_some() && self.is_lit && table.set(device, None).is_ok() {
            self.table = None;
        }
        ramp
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

impl Board {
    fn new(
        card: Card,
        is_main: bool,
        gbm: GbmDevice<DrmDeviceFd>,
        memory: Allocator,
        node: Option<DrmNode>,
        formats: Vec<Format>,
    ) -> (Self, DrmDeviceNotifier) {
        let manager = DrmOutputManager::new(
            card.device,
            memory.clone(),
            GbmFramebufferExporter::new(gbm.clone(), node.into()),
            Some(gbm),
            FORMATS,
            formats.iter().copied(),
        );
        let board = Self {
            id: card.id,
            is_main,
            manager,
            memory,
            formats,
            scanner: DrmScanner::new(),
            heads: Vec::new(),
            events: None,
        };
        (board, card.events)
    }

    fn look(&mut self) -> Result<(), String> {
        let device = self.manager.device();
        let found = self
            .scanner
            .scan_connectors(device)
            .map_err(|error| format!("the monitors are not found: {error}"))?;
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
                    let mut head = Head::new(device, &connector, crtc);
                    head.can_tear = self.is_main && can_tear(device);
                    self.heads.push(head);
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

    fn start_again(&mut self) {
        let mut manager = self.manager.lock();
        let _ = manager.device_mut().reset_state();
        for compositor in manager.compositors().values() {
            if let Ok(mut compositor) = compositor.lock() {
                let _ = compositor.reset_state();
            }
        }
    }

    fn return_to_session(&mut self) {
        if let Err(error) = self.manager.lock().activate(true) {
            eprintln!("zestwm: the graphics card does not return: {error}");
        }
        let device = self.manager.device();
        for head in &mut self.heads {
            reset(device, head.connector);
            reset(device, head.crtc);
            if let Some(table) = &mut head.table {
                table.forget();
            }
            if let Ok(info) = device.get_connector(head.connector, false)
                && !info.modes().is_empty()
            {
                head.modes = info.modes().to_vec();
            }
            head.is_waiting = false;
            head.is_lit = false;
            head.canvas = None;
            if let Some(direct) = &mut head.direct {
                direct.leave();
            }
            if head.glow.take().is_some()
                && let Some((drawing, _)) = &head.lit
                && let Err(error) = use_formats(drawing, &self.memory, &self.formats, &FORMATS)
            {
                eprintln!("zestwm: {}: {error}", head.name);
            }
        }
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
        let formats = renderer.egl_context().dmabuf_render_formats();
        let formats = formats.iter().copied().collect();
        let node = EGLDevice::device_for_display(&display)
            .ok()
            .and_then(|device| device.try_get_render_node().ok().flatten());
        let flags = GbmBufferFlags::RENDERING | GbmBufferFlags::SCANOUT;
        let memory = GbmAllocator::new(gbm.clone(), flags);
        let (board, events) = Board::new(card, true, gbm, memory, node, formats);
        let graphics = Self {
            is_active: session.is_active(),
            session,
            renderer,
            boards: vec![board],
        };
        Ok((graphics, events))
    }

    fn add(&mut self, card: Card) -> Result<DrmDeviceNotifier, String> {
        let gbm = GbmDevice::new(card.file.clone()).map_err(text)?;
        let memory = self.boards[0].memory.clone();
        let formats = self.boards[0].formats.iter().copied();
        let formats = formats.filter(|format| format.modifier != Modifier::Invalid);
        let (board, events) = Board::new(card, false, gbm, memory, None, formats.collect());
        self.boards.push(board);
        Ok(events)
    }

    fn knows(&self, card: u64) -> bool {
        self.boards.iter().any(|board| board.id == card)
    }

    fn heads(&self) -> impl Iterator<Item = &Head> {
        self.boards.iter().flat_map(|board| &board.heads)
    }

    fn board_of(&mut self, name: &str) -> Option<&mut Board> {
        let mut boards = self.boards.iter_mut();
        boards.find(|board| board.heads.iter().any(|head| *head.name == *name))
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

    fn heads_mut(&mut self) -> impl Iterator<Item = &mut Head> {
        let boards = self.boards.iter_mut();
        boards.flat_map(|board| &mut board.heads)
    }

    fn head(&mut self, name: &str) -> Option<&mut Head> {
        self.heads_mut().find(|head| *head.name == *name)
    }

    fn head_at(&mut self, card: u64, crtc: crtc::Handle) -> Option<&mut Head> {
        let mut boards = self.boards.iter_mut();
        let board = boards.find(|board| board.id == card)?;
        board.heads.iter_mut().find(|head| head.crtc == crtc)
    }

    pub(crate) fn table_on(&self, name: &str) -> Option<&Table> {
        let mut heads = self.heads();
        heads.find(|head| *head.name == *name)?.table.as_ref()
    }

    pub(crate) fn sets_ramps(&self, name: &str) -> bool {
        let mut heads = self.heads();
        heads.any(|head| *head.name == *name && head.table.is_some() && head.glow.is_none())
    }

    pub(crate) fn tears_on(&self, name: &str) -> bool {
        let head = self.heads().find(|head| *head.name == *name);
        head.and_then(|head| head.direct.as_ref())
            .is_some_and(Direct::tears)
    }

    pub(crate) fn frame_on(&self, name: &str) -> Option<Duration> {
        let head = self.heads().find(|head| *head.name == *name)?;
        let (drawing, _) = head.lit.as_ref()?;
        let is_variable = drawing.with_compositor(|compositor| compositor.vrr_enabled());
        (!is_variable && !self.tears_on(name)).then(|| head.frame())
    }

    fn is_ready(&self, name: &str) -> bool {
        self.heads()
            .any(|head| *head.name == *name && head.lit.is_some() && !head.is_waiting)
    }

    fn look(&mut self) {
        for board in &mut self.boards {
            if let Err(error) = board.look() {
                eprintln!("zestwm: {error}");
            }
        }
    }

    fn light_all(&mut self, state: &mut State) {
        loop {
            let screens: Vec<Screen> = self.heads().map(Head::screen).collect();
            let placed = state.config.displays.resolve(&screens);
            state.displays.set_screens(screens);
            let mut shown = Vec::new();
            let mut wishes = placed.iter();
            for board in &mut self.boards {
                for (head, placed) in board.heads.iter_mut().zip(wishes.by_ref()) {
                    head.vrr = placed.vrr;
                    head.tearing = placed.tearing;
                    head.untearable = None;
                    head.hdr = placed.hdr;
                    head.refused = None;
                    match placed.is_on.then(|| head.shown(placed)).flatten() {
                        Some(new) => shown.push(new),
                        None => head.go_dark(board.manager.device()),
                    }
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
                        if let Some(board) = self.board_of(&placed.name) {
                            let heads = board.heads.iter_mut();
                            for head in heads.filter(|head| *head.name == *placed.name) {
                                head.go_dark(board.manager.device());
                                head.modes.remove(at);
                            }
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
        let mut boards = self.boards.iter_mut();
        let found = boards.find_map(|board| {
            let at = board.heads.iter().position(|head| *head.name == *name)?;
            Some((&mut board.heads[at], &mut board.manager))
        });
        let Some((head, manager)) = found else {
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
            head.go_dark(manager.device());
        }
        let mut planes = manager.device().planes(&head.crtc).map_err(text)?;
        planes.overlay.clear();
        let drawing = manager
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
        let mut finish = Finish::default();
        let mut boards = self.boards.iter_mut();
        let board = boards.find(|board| board.heads.iter().any(|head| head.name == *name));
        let Some(board) = board else {
            return Ok(None);
        };
        let device = board.manager.device();
        if let Some(head) = board.heads.iter_mut().find(|head| head.name == *name) {
            if let Err(error) = head.switch_hdr(device, &board.memory, &board.formats) {
                eprintln!("zestwm: {name}: HDR does not change: {error}");
            }
            finish.glow = head.glow;
            finish.profile = state.profile_on(name).filter(|_| head.glow.is_none());
            finish.ramp = head.left_to_draw(device, state.ramp_on(name));
            state.set_glow(name, finish.glow);
        }
        state.photograph_for_picker(renderer, name);
        let Some(monitor) = state.monitor_named(name) else {
            return Ok(None);
        };
        finish.view = state.view_on(monitor);
        let elements = state.elements(renderer, monitor, Viewer::Screen);
        let is_fullscreen = !state.is_locked() && state.fullscreen_in(monitor.space).is_some();
        let Some(head) = board.heads.iter_mut().find(|head| head.name == *name) else {
            return Ok(None);
        };
        let Some((drawing, timing)) = &mut head.lit else {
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
        let size = Mode::from(*timing).size.to_logical(1).to_physical(1);
        let picture = (head.tearing && !finish.is_needed())
            .then(|| tearing::whole_picture(renderer, &elements, size, monitor.scale()))
            .flatten()
            .filter(|(id, _)| {
                head.untearable.as_ref() != Some(id) && state.may_tear(monitor.space, id)
            });
        let is_changing =
            drawing.with_compositor(|compositor| compositor.surface().commit_pending());
        let mut starts_tearing = picture.is_some() && head.direct.is_none() && !is_changing;
        if let Some(direct) = head.direct.as_mut().filter(|direct| !direct.is_leaving()) {
            if let Some((id, buffer)) = picture.filter(|_| !is_changing) {
                let states = tearing::told(id.clone(), size);
                let feedback = state.take_feedback(name, &states);
                match direct.show(board.memory.as_ref(), device, buffer, feedback) {
                    Ok(()) => {
                        head.is_waiting = true;
                        head.drawn_at = state.moment;
                        return Ok(Some(states));
                    }
                    Err(error) => {
                        eprintln!("zestwm: {name}: pictures cannot be shown at once: {error}");
                        head.untearable = Some(id);
                    }
                }
            }
            direct.leave();
            starts_tearing = false;
            drawing
                .with_compositor(|compositor| compositor.reset_state())
                .map_err(text)?;
        }
        let mut flags = if starts_tearing {
            FrameFlags::empty()
        } else {
            FrameFlags::ALLOW_PRIMARY_PLANE_SCANOUT
        };
        let mut states = None;
        let elements = if finish.is_needed() {
            match hdr::drawn(&mut head.canvas, renderer, elements, monitor, finish) {
                Ok((elements, own)) => {
                    states = own;
                    elements
                }
                Err(error) => {
                    if head.glow.is_some() {
                        head.hdr = None;
                    } else {
                        state.refuse_ramp_on(name);
                    }
                    return Err(error);
                }
            }
        } else {
            head.canvas = None;
            if state.config.pointer.hardware_cursor && !starts_tearing {
                flags |= FrameFlags::ALLOW_CURSOR_PLANE_SCANOUT;
            }
            elements
        };
        let frame = drawing
            .render_frame(renderer, &elements, BACKGROUND, flags)
            .map_err(text)?;
        if starts_tearing {
            let plane = drawing.with_compositor(|compositor| compositor.plane());
            head.direct = Direct::on(device, plane);
        }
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
        for board in &mut self.boards {
            let device = board.manager.device();
            for head in board.heads.iter().filter(|head| head.glow.is_some()) {
                let _ = hdr::switch(device, head.connector, None);
            }
        }
    }

    fn leave_ramps(&mut self) {
        for board in &mut self.boards {
            let device = board.manager.device();
            let heads = board.heads.iter_mut();
            for table in heads.filter_map(|head| head.table.as_mut()) {
                let _ = table.set(device, None);
            }
        }
    }

    fn darken(&mut self) {
        for head in self.heads_mut() {
            if let Some((drawing, _)) = &mut head.lit {
                let name = &head.name;
                drawing.with_compositor(|compositor| {
                    if let Err(error) = compositor.clear() {
                        eprintln!("zestwm: {name} stays on: {error}");
                    }
                });
            }
            head.direct = None;
        }
    }
}

impl Drop for Graphics {
    fn drop(&mut self) {
        if self.is_active {
            self.leave_hdr();
            self.leave_ramps();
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
        let mut others = Vec::new();
        for (path, card) in opened {
            if started.is_some() {
                others.extend(card.has_a_monitor().then_some(card));
                continue;
            }
            match Graphics::new(session.clone(), card) {
                Ok(new) => started = Some(new),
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
        let main = graphics.boards[0].id;
        let buffers = Buffers::of(&graphics.renderer);
        self.graphics = Some(graphics);
        self.listen_to(main, events)?;
        for card in others {
            self.add_card(card);
        }
        self.handle
            .insert_source(udev, move |event, _, state| match event {
                UdevEvent::Changed { device_id } | UdevEvent::Added { device_id, .. } => {
                    state.look_at_card(device_id);
                }
                UdevEvent::Removed { device_id } if device_id == main => {
                    eprintln!("zestwm: the graphics card was removed");
                    state.signal.stop();
                }
                UdevEvent::Removed { device_id } => state.remove_card(device_id),
            })
            .map_err(text)?;
        self.offer_buffers(buffers)?;
        self.look_for_monitors();
        self.warp_to_main();
        Ok(())
    }

    fn listen_to(&mut self, card: u64, events: DrmDeviceNotifier) -> Result<(), String> {
        let source = self
            .handle
            .insert_source(events, move |event, about, state| match event {
                DrmEvent::VBlank(crtc) => state.frame_is_shown(card, crtc, about.as_ref()),
                DrmEvent::Error(error) => eprintln!("zestwm: graphics card: {error}"),
            })
            .map_err(text)?;
        let boards = self.graphics.iter_mut().flat_map(|own| &mut own.boards);
        for board in boards.filter(|board| board.id == card) {
            board.events = Some(source);
        }
        Ok(())
    }

    fn add_card(&mut self, card: Card) {
        let id = card.id;
        let Some(graphics) = &mut self.graphics else {
            return;
        };
        let added = graphics.add(card);
        if let Err(error) = added.and_then(|events| self.listen_to(id, events)) {
            eprintln!("zestwm: another graphics card cannot be used: {error}");
            self.remove_card(id);
        }
    }

    fn look_at_card(&mut self, id: u64) {
        let Some(graphics) = self.graphics.as_mut().filter(|own| own.is_active) else {
            return;
        };
        if !graphics.knows(id) {
            let node = DrmNode::from_dev_id(id).ok();
            let Some(path) = node.and_then(|node| node.dev_path()) else {
                return;
            };
            match Card::open(&mut graphics.session, id, &path) {
                Ok(card) if card.has_a_monitor() => self.add_card(card),
                Ok(_) => return,
                Err(error) => {
                    eprintln!("zestwm: {}: {error}", path.display());
                    return;
                }
            }
        }
        self.look_for_monitors();
    }

    fn remove_card(&mut self, id: u64) {
        let Some(graphics) = &mut self.graphics else {
            return;
        };
        let gone = graphics.boards.extract_if(.., |board| board.id == id);
        let sources: Vec<RegistrationToken> = gone.filter_map(|board| board.events).collect();
        for source in sources {
            self.handle.remove(source);
        }
        self.light_monitors();
    }

    fn look_for_monitors(&mut self) {
        let Some(graphics) = self.graphics.as_mut().filter(|own| own.is_active) else {
            return;
        };
        graphics.look();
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
            graphics.leave_ramps();
            for board in &mut graphics.boards {
                board.manager.pause();
            }
        }
        self.confirm_lock();
    }

    pub(crate) fn resume(&mut self) {
        let Some(graphics) = &mut self.graphics else {
            return;
        };
        graphics.is_active = true;
        for board in &mut graphics.boards {
            board.return_to_session();
        }
        self.redraw = true;
        self.look_for_monitors();
    }

    fn frame_is_shown(&mut self, card: u64, crtc: crtc::Handle, about: Option<&DrmEventMetadata>) {
        let now = self.clock.now();
        let Some(graphics) = &mut self.graphics else {
            return;
        };
        let Some(head) = graphics.head_at(card, crtc) else {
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
        let Some(head) = graphics.head_at(card, crtc) else {
            return;
        };
        let frame = head.frame();
        let Some((drawing, _)) = &mut head.lit else {
            return;
        };
        let sequence = about.map_or(0, |about| about.sequence);
        let is_torn = head.direct.as_mut().and_then(Direct::is_shown);
        if head.direct.as_ref().is_some_and(Direct::is_leaving) {
            head.direct = None;
        }
        let flipped = about.and_then(|about| match about.time {
            DrmEventTime::Monotonic(time) if !time.is_zero() => Some(time),
            _ => None,
        });
        let (time, flags) = match flipped {
            Some(time) => (time.into(), Kind::HwClock | Kind::HwCompletion),
            None => (now, Kind::empty()),
        };
        let is_variable = drawing.with_compositor(|compositor| compositor.vrr_enabled());
        let refresh = if is_variable {
            Refresh::variable(frame)
        } else {
            Refresh::fixed(frame)
        };
        if let Some(feedback) = is_torn {
            if let Some(mut feedback) = feedback {
                feedback.presented(time, refresh, sequence.into(), flags);
            }
            return;
        }
        let flags = flags | Kind::Vsync;
        let name = head.name.clone();
        match drawing.frame_submitted() {
            Ok(Some(Some(mut feedback))) => {
                feedback.presented(time, refresh, sequence.into(), flags);
            }
            Ok(_) => {}
            Err(error) => {
                eprintln!("zestwm: {name}: {error}");
                self.redraw_monitor(&name);
            }
        }
        if !is_variable {
            self.let_due_on(&name, Duration::from(time) + frame);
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
            for head in graphics.heads_mut() {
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
                    if is_known && let Some(board) = graphics.board_of(name) {
                        board.start_again();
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
