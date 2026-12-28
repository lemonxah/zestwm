use crate::binds::{Keys, Shortcut};
use crate::config::{self, Config};
use crate::control::{Control, VARIABLE};
use crate::displays::Shared;
use crate::nested::Nested;
use crate::text;
use crate::tree::{Area, Tree};
use crate::windows::{Drag, Pane, Waiting};
use smithay::backend::renderer::element::solid::SolidColorBuffer;
use smithay::desktop::utils::{OutputPresentationFeedback, send_frames_surface_tree};
use smithay::desktop::{PopupManager, Window};
use smithay::input::keyboard::{KeyboardHandle, Keycode};
use smithay::input::pointer::{CursorImageStatus, PointerHandle};
use smithay::input::{Seat, SeatState};
use smithay::output::{Mode, Output, PhysicalProperties, Scale, Subpixel};
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::{EventLoop, Interest, LoopHandle, LoopSignal, PostAction};
use smithay::reexports::wayland_protocols::wp::presentation_time::server::wp_presentation_feedback;
use smithay::reexports::wayland_server::backend::{ClientData, ClientId, DisconnectReason};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Display, DisplayHandle};
use smithay::utils::{Clock, IsAlive, Logical, Monotonic, Physical, Point, Size, Transform};
use smithay::wayland::compositor::{
    CompositorClientState, CompositorState, send_surface_state, with_states,
};
use smithay::wayland::cursor_shape::CursorShapeManagerState;
use smithay::wayland::dmabuf::DmabufState;
use smithay::wayland::drm_syncobj::DrmSyncobjState;
use smithay::wayland::fractional_scale::{FractionalScaleManagerState, with_fractional_scale};
use smithay::wayland::output::OutputManagerState;
use smithay::wayland::pointer_constraints::PointerConstraintsState;
use smithay::wayland::presentation::{PresentationState, Refresh};
use smithay::wayland::relative_pointer::RelativePointerManagerState;
use smithay::wayland::selection::data_device::DataDeviceState;
use smithay::wayland::selection::ext_data_control::DataControlState;
use smithay::wayland::selection::primary_selection::PrimarySelectionState;
use smithay::wayland::shell::xdg::XdgShellState;
use smithay::wayland::shell::xdg::decoration::XdgDecorationState;
use smithay::wayland::shm::ShmState;
use smithay::wayland::socket::ListeningSocketSource;
use smithay::wayland::viewporter::ViewporterState;
use smithay::wayland::xwayland_shell::XWaylandShellState;
use smithay::xwayland::{X11Surface, X11Wm};
use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use zestshell_settings_protocol::service::Tell;

const REFRESH: i32 = 60_000;
const FRAME: Duration = Duration::from_micros(16_667);
const HEARTBEAT: Duration = Duration::from_secs(1);

#[derive(Default)]
pub struct Client {
    pub compositor: CompositorClientState,
}

impl ClientData for Client {
    fn initialized(&self, _: ClientId) {}

    fn disconnected(&self, _: ClientId, reason: DisconnectReason) {
        if let DisconnectReason::ProtocolError(error) = reason {
            eprintln!("zestwm: a program broke the protocol: {error}");
        }
    }
}

pub struct Protocols {
    pub compositor: CompositorState,
    pub shell: XdgShellState,
    pub shm: ShmState,
    pub seats: SeatState<State>,
    pub data: DataDeviceState,
    pub primary: PrimarySelectionState,
    pub clipboard: DataControlState,
    pub dmabuf: DmabufState,
    pub sync: Option<DrmSyncobjState>,
    pub x11: XWaylandShellState,
    _constraints: PointerConstraintsState,
    _relative: RelativePointerManagerState,
    _presentation: PresentationState,
    _outputs: OutputManagerState,
    _decoration: XdgDecorationState,
    _viewporter: ViewporterState,
    _scale: FractionalScaleManagerState,
    _cursor: CursorShapeManagerState,
}

pub struct State {
    pub handle: LoopHandle<'static, State>,
    pub signal: LoopSignal,
    pub display: DisplayHandle,
    pub clock: Clock<Monotonic>,
    pub protocols: Protocols,
    pub seat: Seat<State>,
    pub keyboard: KeyboardHandle<State>,
    pub pointer: PointerHandle<State>,
    pub popups: PopupManager,
    pub output: Output,
    pub panes: Vec<Pane>,
    pub waiting: Vec<Waiting>,
    pub unmanaged: Vec<X11Surface>,
    pub xwm: Option<X11Wm>,
    pub x11_display: Option<u32>,
    pub cursor: CursorImageStatus,
    pub nested: Option<Nested>,
    pub redraw: bool,
    pub config: Config,
    pub(crate) displays: Shared,
    pub(crate) shortcuts: HashMap<Keys, Shortcut>,
    pub(crate) file: Option<PathBuf>,
    pub(crate) tell: Option<Tell>,
    read_at: Option<SystemTime>,
    pub(crate) written: String,
    pub(crate) problem: Option<String>,
    pub(crate) control: Option<Control>,
    pub(crate) windows_seen: u64,
    pub(crate) swallowed: HashSet<Keycode>,
    pub(crate) swallowed_buttons: HashSet<u32>,
    pub(crate) hovered: Option<Window>,
    pub(crate) drag: Option<Drag>,
    pub(crate) device_at: Option<Point<f64, Logical>>,
    pub(crate) unlock_at: Option<(WlSurface, Point<f64, Logical>)>,
    pub(crate) is_pointer_stale: bool,
    pub(crate) backdrop: SolidColorBuffer,
    pub(crate) tree: Tree<Window>,
    pub(crate) recent: Vec<Window>,
    pub(crate) socket: Option<OsString>,
    frames: u64,
}

impl State {
    pub fn new(
        events: &EventLoop<'static, Self>,
        display: Display<Self>,
        size: Size<i32, Physical>,
        scale: f64,
    ) -> Result<Self, String> {
        let handle = events.handle();
        let server = display.handle();
        let config = Config::default();
        let shortcuts = config.keys()?;
        let mut seats = SeatState::new();
        let mut seat: Seat<Self> = seats.new_wl_seat(&server, "seat0");
        let keyboard = seat
            .add_keyboard(
                config.keyboard.keymap(),
                config.keyboard.repeat_delay,
                config.keyboard.repeat_rate,
            )
            .map_err(|error| format!("the keyboard layout: {error}"))?;
        let pointer = seat.add_pointer();
        let output = Output::new(
            "nested".into(),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "zestwm".into(),
                model: "nested".into(),
                serial_number: String::new(),
            },
        );
        output.create_global::<Self>(&server);
        let clock = Clock::new();
        let primary = PrimarySelectionState::new::<Self>(&server);
        let protocols = Protocols {
            compositor: CompositorState::new_v6::<Self>(&server),
            shell: XdgShellState::new::<Self>(&server),
            shm: ShmState::new::<Self>(&server, []),
            seats,
            data: DataDeviceState::new::<Self>(&server),
            clipboard: DataControlState::new::<Self, _>(&server, Some(&primary), |_| true),
            primary,
            dmabuf: DmabufState::new(),
            sync: None,
            x11: XWaylandShellState::new::<Self>(&server),
            _constraints: PointerConstraintsState::new::<Self>(&server),
            _relative: RelativePointerManagerState::new::<Self>(&server),
            _presentation: PresentationState::new::<Self>(&server, clock.id() as u32),
            _outputs: OutputManagerState::new_with_xdg_output::<Self>(&server),
            _decoration: XdgDecorationState::new::<Self>(&server),
            _viewporter: ViewporterState::new::<Self>(&server),
            _scale: FractionalScaleManagerState::new::<Self>(&server),
            _cursor: CursorShapeManagerState::new::<Self>(&server),
        };
        let source = Generic::new(
            display,
            Interest::READ,
            smithay::reexports::calloop::Mode::Level,
        );
        handle
            .insert_source(source, |_, display, state| {
                #[allow(unsafe_code)]
                let display = unsafe { display.get_mut() };
                display.dispatch_clients(state)?;
                Ok(PostAction::Continue)
            })
            .map_err(text)?;
        let mut state = Self {
            handle,
            signal: events.get_signal(),
            display: server,
            clock,
            protocols,
            seat,
            keyboard,
            pointer,
            popups: PopupManager::default(),
            output,
            panes: Vec::new(),
            waiting: Vec::new(),
            unmanaged: Vec::new(),
            xwm: None,
            x11_display: None,
            cursor: CursorImageStatus::default_named(),
            nested: None,
            redraw: true,
            config,
            displays: Shared::default(),
            shortcuts,
            file: None,
            tell: None,
            read_at: None,
            written: String::new(),
            problem: None,
            control: None,
            windows_seen: 0,
            swallowed: HashSet::new(),
            swallowed_buttons: HashSet::new(),
            hovered: None,
            drag: None,
            device_at: None,
            unlock_at: None,
            is_pointer_stale: false,
            backdrop: SolidColorBuffer::default(),
            tree: Tree::default(),
            recent: Vec::new(),
            socket: None,
            frames: 0,
        };
        state
            .handle
            .insert_source(Timer::from_duration(HEARTBEAT), |_, (), state| {
                state.send_hidden_frames();
                if state.changed_at() != state.read_at {
                    state.reload();
                }
                TimeoutAction::ToDuration(HEARTBEAT)
            })
            .map_err(text)?;
        state.resize(size, scale);
        Ok(state)
    }

    fn changed_at(&self) -> Option<SystemTime> {
        self.file.as_ref()?.metadata().ok()?.modified().ok()
    }

    pub(crate) fn reload(&mut self) {
        let Some(file) = self.file.clone() else {
            return;
        };
        self.read_at = self.changed_at();
        let loaded = config::written(&file)
            .map_err(text)
            .and_then(|written| self.displays.tried(&written))
            .and_then(|written| {
                self.configure(Config::read(&written)?)?;
                self.written = written;
                Ok(())
            });
        self.problem = loaded
            .err()
            .map(|error| format!("{}: {error}", file.display()));
        if let Some(problem) = &self.problem {
            eprintln!("zestwm: {problem}");
        }
        self.tell_reloaded();
        if let Some(tell) = &self.tell {
            tell.tell();
        }
    }

    pub fn configure(&mut self, config: Config) -> Result<(), String> {
        let shortcuts = config.keys()?;
        let keyboard = self.keyboard.clone();
        if !config.keyboard.has_keymap_of(&self.config.keyboard) {
            keyboard
                .set_xkb_config(self, config.keyboard.keymap())
                .map_err(|error| format!("the keyboard layout: {error}"))?;
        }
        keyboard.change_repeat_info(config.keyboard.repeat_rate, config.keyboard.repeat_delay);
        self.shortcuts = shortcuts;
        self.config = config;
        self.arrange();
        Ok(())
    }

    pub fn listen(&mut self) -> Result<(), String> {
        let source = ListeningSocketSource::new_auto().map_err(text)?;
        self.socket = Some(source.socket_name().to_owned());
        self.handle
            .insert_source(source, |stream, (), state| {
                if let Err(error) = state
                    .display
                    .insert_client(stream, Arc::new(Client::default()))
                {
                    eprintln!("zestwm: a program could not connect: {error}");
                }
            })
            .map(drop)
            .map_err(text)
    }

    pub fn spawn<S: AsRef<OsStr>>(&self, command: &[S]) {
        let (Some((program, arguments)), Some(socket)) = (command.split_first(), &self.socket)
        else {
            return;
        };
        let mut started = Command::new(program);
        started
            .args(arguments)
            .env("WAYLAND_DISPLAY", socket)
            .env_remove("WAYLAND_SOCKET")
            .env_remove("HYPRLAND_INSTANCE_SIGNATURE")
            .env_remove(VARIABLE)
            .stdin(Stdio::null());
        if let Some(control) = &self.control {
            started.env(VARIABLE, &control.path);
        }
        match self.x11_display {
            Some(number) => started.env("DISPLAY", format!(":{number}")),
            None => started.env_remove("DISPLAY"),
        };
        let started = started.spawn();
        match started {
            Ok(mut child) => {
                std::thread::spawn(move || child.wait());
            }
            Err(error) => eprintln!("zestwm: {}: {error}", program.as_ref().display()),
        }
    }

    pub fn screen(&self) -> Area {
        let size = self
            .output
            .current_mode()
            .map(|mode| mode.size)
            .unwrap_or_default()
            .to_f64()
            .to_logical(self.scale())
            .to_i32_round();
        Area::from_size(size)
    }

    pub fn scale(&self) -> f64 {
        self.output.current_scale().fractional_scale()
    }

    pub fn resize(&mut self, size: Size<i32, Physical>, scale: f64) {
        let mode = Mode {
            size,
            refresh: REFRESH,
        };
        if let Some(old) = self.output.current_mode()
            && old != mode
        {
            self.output.delete_mode(old);
        }
        self.output.change_current_state(
            Some(mode),
            Some(Transform::Normal),
            Some(Scale::Fractional(scale)),
            Some((0, 0).into()),
        );
        self.output.set_preferred(mode);
        for pane in &self.panes {
            self.show_on_output(&pane.window);
        }
        self.arrange();
    }

    pub fn set_scale(&self, surface: &WlSurface) {
        let scale = self.scale();
        with_states(surface, |states| {
            #[allow(clippy::cast_possible_truncation)]
            send_surface_state(surface, states, scale.ceil() as i32, Transform::Normal);
            with_fractional_scale(states, |fractional| fractional.set_preferred_scale(scale));
        });
    }

    pub fn show_on_output(&self, window: &Window) {
        let mut surfaces = Vec::new();
        window.with_surfaces(|surface, _| surfaces.push(surface.clone()));
        for surface in &surfaces {
            self.output.enter(surface);
            self.set_scale(surface);
        }
    }

    fn send_frame(&self, surface: &WlSurface) {
        send_frames_surface_tree(
            surface,
            &self.output,
            self.clock.now(),
            Some(Duration::ZERO),
            |_, _| Some(self.output.clone()),
        );
    }

    fn send_window_frame(&self, window: &Window) {
        window.send_frame(
            &self.output,
            self.clock.now(),
            Some(Duration::ZERO),
            |_, _| Some(self.output.clone()),
        );
    }

    pub fn send_frames(&self) {
        for pane in self.front_to_back() {
            self.send_window_frame(&pane.window);
        }
        for surface in self.unmanaged.iter().filter_map(X11Surface::wl_surface) {
            self.send_frame(&surface);
        }
        if let CursorImageStatus::Surface(surface) = &self.cursor {
            self.send_frame(surface);
        }
    }

    fn send_hidden_frames(&self) {
        for pane in self.panes.iter().filter(|pane| !self.is_visible(pane)) {
            self.send_window_frame(&pane.window);
        }
    }

    pub fn presented(&mut self) {
        let mut feedback = OutputPresentationFeedback::new(&self.output);
        for pane in self.front_to_back() {
            pane.window.take_presentation_feedback(
                &mut feedback,
                |_, _| Some(self.output.clone()),
                |_, _| wp_presentation_feedback::Kind::empty(),
            );
        }
        self.frames += 1;
        feedback.presented(
            self.clock.now(),
            Refresh::fixed(FRAME),
            self.frames,
            wp_presentation_feedback::Kind::empty(),
        );
    }

    pub fn refresh(&mut self) {
        if matches!(&self.cursor, CursorImageStatus::Surface(surface) if !surface.alive()) {
            self.set_cursor(CursorImageStatus::default_named());
        }
        self.popups.cleanup();
        if std::mem::take(&mut self.is_pointer_stale) {
            self.refresh_pointer();
        }
        self.tell_listeners();
        if let Err(error) = self.display.flush_clients() {
            eprintln!("zestwm: {error}");
        }
        if self.redraw
            && let Some(nested) = &self.nested
        {
            nested.ask_for_redraw();
        }
    }

    pub fn set_cursor(&mut self, image: CursorImageStatus) {
        if let Some(nested) = &self.nested {
            nested.show_cursor(&image);
        }
        self.cursor = image;
        self.redraw = true;
    }
}
