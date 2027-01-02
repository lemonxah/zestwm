use crate::bars::Bars;
use crate::binds::{Keys, Shortcut};
use crate::capture::{self, Captures};
use crate::carried::Carried;
use crate::colour::Colours;
use crate::config::{self, Config};
use crate::control::{Control, VARIABLE};
use crate::cursor::Cursors;
use crate::displays::Shared;
use crate::extras::is_trusted;
use crate::fingers::Fingers;
use crate::gamma::Gamma;
use crate::gestures::Swipe;
use crate::graphics::Graphics;
use crate::headless::Headless;
use crate::lock::Lock;
use crate::looks::{Ghost, PanelLook};
use crate::memory::{Tidy, hide_drivers};
use crate::monitors::{Monitor, Name, Shown, Space};
use crate::nested::Nested;
use crate::pads::Pads;
use crate::pager::Pagers;
use crate::palette::Palette;
use crate::particles::Particles;
use crate::pens::Pens;
use crate::picker::Picker;
use crate::places::{Arrangement, Returning};
use crate::profiles::Profiles;
use crate::programs::{Launch, Opener};
use crate::registered::Registered;
use crate::screens::Viewers;
use crate::shutdown::{Program, Shutdown, Started};
use crate::style::Look;
use crate::tabs::Tabs;
use crate::taskbars::Taskbars;
use crate::text;
use crate::titles;
use crate::tree::Area;
use crate::watch::Watch;
use crate::watched;
use crate::windows::{Drag, Edges, Pane, Waiting};
use smithay::backend::renderer::element::RenderElementStates;
use smithay::desktop::utils::{
    OutputPresentationFeedback, send_frames_surface_tree,
    surface_presentation_feedback_flags_from_states, take_presentation_feedback_surface_tree,
};
use smithay::desktop::{LayerSurface, PopupManager, Window};
use smithay::input::keyboard::KeymapFileId;
use smithay::input::keyboard::{KeyboardHandle, Keycode};
use smithay::input::pointer::{CursorIcon, CursorImageStatus, PointerHandle};
use smithay::input::{Seat, SeatState};
use smithay::output::{Mode, Output};
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::{
    EventLoop, Interest, LoopHandle, LoopSignal, PostAction, RegistrationToken,
};
use smithay::reexports::input::Device;
use smithay::reexports::wayland_server::backend::{ClientData, ClientId, DisconnectReason};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{self, Display, DisplayHandle};
use smithay::utils::{Clock, IsAlive, Logical, Monotonic, Physical, Point, Size};
use smithay::wayland::alpha_modifier::AlphaModifierState;
use smithay::wayland::background_effect::BackgroundEffectState;
use smithay::wayland::commit_timing::CommitTimingManagerState;
use smithay::wayland::compositor::{
    CompositorClientState, CompositorState, get_parent, send_surface_state, with_states,
};
use smithay::wayland::cursor_shape::CursorShapeManagerState;
use smithay::wayland::dmabuf::DmabufState;
use smithay::wayland::drm_syncobj::DrmSyncobjState;
use smithay::wayland::fifo::FifoManagerState;
use smithay::wayland::fixes::FixesState;
use smithay::wayland::foreign_toplevel_list::ForeignToplevelListState;
use smithay::wayland::fractional_scale::{FractionalScaleManagerState, with_fractional_scale};
use smithay::wayland::idle_inhibit::IdleInhibitManagerState;
use smithay::wayland::idle_notify::IdleNotifierState;
use smithay::wayland::image_capture_source::{
    ImageCaptureSourceState, OutputCaptureSourceState, ToplevelCaptureSourceState,
};
use smithay::wayland::image_copy_capture::ImageCopyCaptureState;
use smithay::wayland::input_method::InputMethodManagerState;
use smithay::wayland::keyboard_shortcuts_inhibit::KeyboardShortcutsInhibitState;
use smithay::wayland::output::OutputManagerState;
use smithay::wayland::pointer_constraints::PointerConstraintsState;
use smithay::wayland::pointer_gestures::PointerGesturesState;
use smithay::wayland::pointer_warp::PointerWarpManager;
use smithay::wayland::presentation::PresentationState;
use smithay::wayland::relative_pointer::RelativePointerManagerState;
use smithay::wayland::security_context::SecurityContextState;
use smithay::wayland::selection::data_device::DataDeviceState;
use smithay::wayland::selection::ext_data_control::DataControlState;
use smithay::wayland::selection::primary_selection::PrimarySelectionState;
use smithay::wayland::session_lock::SessionLockManagerState;
use smithay::wayland::shell::wlr_layer::WlrLayerShellState;
use smithay::wayland::shell::xdg::XdgShellState;
use smithay::wayland::shell::xdg::decoration::XdgDecorationState;
use smithay::wayland::shm::ShmState;
use smithay::wayland::single_pixel_buffer::SinglePixelBufferState;
use smithay::wayland::socket::ListeningSocketSource;
use smithay::wayland::text_input::TextInputManagerState;
use smithay::wayland::viewporter::ViewporterState;
use smithay::wayland::virtual_keyboard::{VirtualKeyboardDevice, VirtualKeyboardManagerState};
use smithay::wayland::virtual_pointer::VirtualPointerManagerState;
use smithay::wayland::xdg_activation::XdgActivationState;
use smithay::wayland::xdg_foreign::XdgForeignState;
use smithay::wayland::xdg_system_bell::XdgSystemBellState;
use smithay::wayland::xdg_toplevel_tag::XdgToplevelTagManager;
use smithay::wayland::xwayland_keyboard_grab::XWaylandKeyboardGrabState;
use smithay::wayland::xwayland_shell::XWaylandShellState;
use smithay::xwayland::{X11Surface, X11Wm};
use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, mpsc};
use std::time::{Duration, SystemTime};
use zestshell_settings_protocol::service::Tell;

const REFRESH: i32 = 60_000;
const NESTED: &str = "nested";
const TERMINAL: &str = "zestterm";
const HEARTBEAT: Duration = Duration::from_secs(1);

#[derive(Default)]
pub struct Client {
    pub compositor: CompositorClientState,
    pub(crate) sandbox: Option<String>,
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
    pub capture: ImageCopyCaptureState,
    pub monitor_sources: OutputCaptureSourceState,
    pub window_sources: ToplevelCaptureSourceState,
    pub windows: ForeignToplevelListState,
    _sources: ImageCaptureSourceState,
    pub dmabuf: DmabufState,
    pub sync: Option<DrmSyncobjState>,
    pub x11: XWaylandShellState,
    pub panels: WlrLayerShellState,
    pub lock: SessionLockManagerState,
    pub idle: IdleNotifierState<State>,
    pub activation: XdgActivationState,
    _idle_inhibit: IdleInhibitManagerState,
    _constraints: PointerConstraintsState,
    _relative: RelativePointerManagerState,
    _presentation: PresentationState,
    _outputs: OutputManagerState,
    _decoration: XdgDecorationState,
    _viewporter: ViewporterState,
    _scale: FractionalScaleManagerState,
    _cursor: CursorShapeManagerState,
    _gestures: PointerGesturesState,
    pub(crate) inhibit: KeyboardShortcutsInhibitState,
    pub(crate) foreign: XdgForeignState,
    _text: TextInputManagerState,
    _input_methods: InputMethodManagerState,
    _virtual_keyboards: VirtualKeyboardManagerState,
    _virtual_pointers: VirtualPointerManagerState,
    _fifo: FifoManagerState,
    _timing: CommitTimingManagerState,
    _single_pixels: SinglePixelBufferState,
    _alpha: AlphaModifierState,
    _tags: XdgToplevelTagManager,
    _bell: XdgSystemBellState,
    _sandboxes: SecurityContextState,
    _warp: PointerWarpManager,
    _x11_grabs: XWaylandKeyboardGrabState,
    _background: BackgroundEffectState,
    _fixes: FixesState,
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
    pub monitors: Vec<Monitor>,
    pub spaces: Vec<Space>,
    pub(crate) shown_before: HashMap<Name, u32>,
    pub panes: Vec<Pane>,
    pub waiting: Vec<Waiting>,
    pub(crate) shown_again: Vec<(Window, u8)>,
    pub unmanaged: Vec<X11Surface>,
    pub xwm: Option<X11Wm>,
    pub x11_display: Option<u32>,
    pub(crate) x11_client: Option<wayland_server::Client>,
    pub cursor: CursorImageStatus,
    pub(crate) cursors: Cursors,
    pub nested: Option<Nested>,
    pub(crate) graphics: Option<Graphics>,
    pub(crate) profiles: Profiles,
    pub(crate) headless: Option<Headless>,
    pub(crate) devices: Vec<Device>,
    pub(crate) pads: Pads,
    pub(crate) mapped: HashMap<String, String>,
    pub(crate) pens: Pens,
    pub(crate) fingers: Fingers,
    pub(crate) swiped: Option<Swipe>,
    pub(crate) carried: Option<Carried>,
    pub(crate) typed_with: Option<VirtualKeyboardDevice>,
    pub(crate) keymap: Option<KeymapFileId>,
    pub(crate) tags: HashMap<WlSurface, String>,
    pub redraw: bool,
    pub config: Config,
    undyed: Config,
    pub(crate) look: Look,
    pub(crate) look_problem: Option<String>,
    pub displays: Shared,
    pub(crate) shortcuts: HashMap<Keys, Shortcut>,
    pub(crate) repeated: HashSet<Keys>,
    pub(crate) unlocked: HashSet<Keys>,
    pub(crate) repeating: Option<RegistrationToken>,
    pub(crate) file: Option<PathBuf>,
    pub(crate) tell: Option<Tell>,
    read_at: Option<SystemTime>,
    pub(crate) written: String,
    pub(crate) problem: Option<String>,
    pub(crate) control: Option<Control>,
    pub(crate) windows_seen: u64,
    pub(crate) swallowed: HashSet<Keycode>,
    pub(crate) held_shortcuts: HashMap<Keycode, String>,
    pub registered: Registered,
    pub(crate) swallowed_buttons: HashSet<u32>,
    pub(crate) hovered: Option<Window>,
    pub(crate) drag: Option<Drag>,
    pub(crate) captures: Captures,
    pub(crate) is_dark: bool,
    has_grip: bool,
    pub(crate) pointer_at: Point<f64, Logical>,
    pub(crate) device_at: Option<Point<f64, Logical>>,
    pub(crate) unlock_at: Option<(WlSurface, Point<f64, Logical>)>,
    pub(crate) is_pointer_stale: bool,
    pub(crate) looks_for_late_sizes: bool,
    pub(crate) focused: Option<Window>,
    pub(crate) recent: Vec<Window>,
    pub(crate) panel: Option<LayerSurface>,
    pub(crate) shown_panels: Vec<LayerSurface>,
    pub(crate) moment: Duration,
    pub(crate) jumps: bool,
    pub(crate) ghosts: Vec<Ghost>,
    pub(crate) particles: Particles,
    pub(crate) panel_looks: Vec<PanelLook>,
    pub(crate) colours: Colours,
    pub(crate) gamma: Gamma,
    has_moving_pointer: bool,
    pub(crate) tabs: Tabs,
    pub(crate) bars: Bars,
    titles_seen: u64,
    pub(crate) asides: u64,
    pub(crate) taskbars: Taskbars,
    pub(crate) pagers: Pagers,
    pub(crate) viewers: Viewers,
    pub(crate) lock: Option<Lock>,
    pub(crate) awake: Vec<WlSurface>,
    pub(crate) socket: Option<OsString>,
    pub(crate) picker: Option<Picker>,
    pub(crate) recorder: Option<mpsc::Sender<Option<String>>>,
    pub(crate) picks: u64,
    pub(crate) started: Started,
    pub(crate) shutdown: Option<Shutdown>,
    pub(crate) returning: Option<Returning>,
    pub(crate) told_commands: HashMap<u32, (Program, Launch)>,
    pub(crate) tidy: Tidy,
    pub(crate) watch: Option<Watch>,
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
        crate::pads::offer_tablets(&server);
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
        let clock = Clock::new();
        let primary = PrimarySelectionState::new::<Self>(&server);
        let protocols = Protocols {
            compositor: CompositorState::new_v6::<Self>(&server),
            shell: XdgShellState::new::<Self>(&server),
            shm: ShmState::new::<Self>(&server, capture::FORMATS),
            seats,
            data: DataDeviceState::new::<Self>(&server),
            clipboard: DataControlState::new::<Self, _>(&server, Some(&primary), is_trusted),
            capture: ImageCopyCaptureState::new_with_filter::<Self, _>(&server, is_trusted),
            monitor_sources: OutputCaptureSourceState::new_with_filter::<Self, _>(
                &server, is_trusted,
            ),
            window_sources: ToplevelCaptureSourceState::new_with_filter::<Self, _>(
                &server, is_trusted,
            ),
            windows: ForeignToplevelListState::new_with_filter::<Self>(&server, is_trusted),
            _sources: ImageCaptureSourceState::new(),
            primary,
            dmabuf: DmabufState::new(),
            sync: None,
            x11: XWaylandShellState::new::<Self>(&server),
            panels: WlrLayerShellState::new_with_filter::<Self, _>(&server, is_trusted),
            lock: SessionLockManagerState::new::<Self, _>(&server, is_trusted),
            idle: IdleNotifierState::new(&server, handle.clone()),
            activation: XdgActivationState::new::<Self>(&server),
            _idle_inhibit: IdleInhibitManagerState::new::<Self>(&server),
            _constraints: PointerConstraintsState::new::<Self>(&server),
            _relative: RelativePointerManagerState::new::<Self>(&server),
            _presentation: PresentationState::new::<Self>(&server, clock.id() as u32),
            _outputs: OutputManagerState::new_with_xdg_output::<Self>(&server),
            _decoration: XdgDecorationState::new::<Self>(&server),
            _viewporter: ViewporterState::new::<Self>(&server),
            _scale: FractionalScaleManagerState::new::<Self>(&server),
            _cursor: CursorShapeManagerState::new::<Self>(&server),
            _gestures: PointerGesturesState::new::<Self>(&server),
            inhibit: KeyboardShortcutsInhibitState::new::<Self>(&server),
            foreign: XdgForeignState::new::<Self>(&server),
            _text: TextInputManagerState::new::<Self>(&server),
            _input_methods: InputMethodManagerState::new::<Self, _>(&server, is_trusted),
            _virtual_keyboards: VirtualKeyboardManagerState::new::<Self, _>(&server, is_trusted),
            _virtual_pointers: VirtualPointerManagerState::new::<Self, _>(&server, is_trusted),
            _fifo: FifoManagerState::new::<Self>(&server),
            _timing: CommitTimingManagerState::new::<Self>(&server),
            _single_pixels: SinglePixelBufferState::new::<Self>(&server),
            _alpha: AlphaModifierState::new::<Self>(&server),
            _tags: XdgToplevelTagManager::new::<Self>(&server),
            _bell: XdgSystemBellState::new::<Self>(&server),
            _sandboxes: SecurityContextState::new::<Self, _>(&server, is_trusted),
            _warp: PointerWarpManager::new::<Self>(&server),
            _x11_grabs: XWaylandKeyboardGrabState::new::<Self>(&server),
            _background: BackgroundEffectState::new::<Self>(&server),
            _fixes: FixesState::new::<Self>(&server),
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
            monitors: Vec::new(),
            spaces: Vec::new(),
            shown_before: HashMap::new(),
            panes: Vec::new(),
            waiting: Vec::new(),
            shown_again: Vec::new(),
            unmanaged: Vec::new(),
            xwm: None,
            x11_display: None,
            x11_client: None,
            cursor: CursorImageStatus::default_named(),
            cursors: Cursors::default(),
            nested: None,
            graphics: None,
            profiles: Profiles::default(),
            headless: None,
            devices: Vec::new(),
            pads: Pads::default(),
            mapped: HashMap::new(),
            pens: Pens::default(),
            fingers: Fingers::default(),
            swiped: None,
            carried: None,
            typed_with: None,
            keymap: None,
            tags: HashMap::new(),
            redraw: true,
            undyed: config.clone(),
            config: config.dyed(&Palette::default()),
            look: Look::default(),
            look_problem: None,
            displays: Shared::default(),
            shortcuts,
            repeated: HashSet::new(),
            unlocked: HashSet::new(),
            repeating: None,
            file: None,
            tell: None,
            read_at: None,
            written: String::new(),
            problem: None,
            control: None,
            windows_seen: 0,
            swallowed: HashSet::new(),
            held_shortcuts: HashMap::new(),
            registered: Registered::default(),
            swallowed_buttons: HashSet::new(),
            hovered: None,
            drag: None,
            captures: Captures::default(),
            is_dark: false,
            has_grip: false,
            pointer_at: Point::default(),
            device_at: None,
            unlock_at: None,
            is_pointer_stale: false,
            looks_for_late_sizes: false,
            focused: None,
            recent: Vec::new(),
            panel: None,
            shown_panels: Vec::new(),
            moment: Duration::ZERO,
            jumps: false,
            ghosts: Vec::new(),
            particles: Particles::new(),
            panel_looks: Vec::new(),
            colours: Colours::default(),
            gamma: Gamma::default(),
            has_moving_pointer: false,
            tabs: Tabs::default(),
            bars: Bars::default(),
            titles_seen: 0,
            asides: 0,
            taskbars: Taskbars::default(),
            pagers: Pagers::default(),
            viewers: Viewers::default(),
            lock: None,
            awake: Vec::new(),
            socket: None,
            picker: None,
            recorder: None,
            picks: 0,
            started: Started::default(),
            shutdown: None,
            returning: None,
            told_commands: HashMap::new(),
            tidy: Tidy::default(),
            watch: Watch::new(),
        };
        state
            .handle
            .insert_source(Timer::from_duration(HEARTBEAT), |_, (), state| {
                state.send_hidden_frames();
                state.confirm_lock();
                state.keep_tidy();
                state.keep_for_a_crash();
                let titles = titles::changes();
                state.redraw |= std::mem::replace(&mut state.titles_seen, titles) != titles;
                if state.changed_at() != state.read_at {
                    state.reload();
                } else if state.look.has_changed() {
                    state.follow_theme();
                }
                TimeoutAction::ToDuration(HEARTBEAT)
            })
            .map_err(text)?;
        state.offer_colours();
        state.offer_copies();
        state.offer_previews();
        state.offer_gamma();
        state.offer_tearing();
        state.offer_icons();
        state.offer_taskbars();
        state.offer_pagers();
        state.offer_screens();
        state.resize(size, scale);
        Ok(state)
    }

    fn changed_at(&self) -> Option<SystemTime> {
        self.file.as_ref()?.metadata().ok()?.modified().ok()
    }

    pub(crate) fn tell_settings(&self) {
        if let Some(tell) = &self.tell {
            tell.tell();
        }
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
        self.tell_problems();
        self.tell_reloaded();
        self.tell_settings();
    }

    fn follow_theme(&mut self) {
        if let Err(error) = self.configure(self.undyed.clone()) {
            eprintln!("zestwm: the theme: {error}");
        }
        self.tell_problems();
        self.tell_reloaded();
        self.tell_settings();
    }

    pub(crate) fn problems(&self) -> Vec<&str> {
        let look = self.look_problem.as_deref().unwrap_or_default();
        self.problem
            .as_deref()
            .into_iter()
            .chain(self.undyed.left_out.iter().map(String::as_str))
            .chain(look.lines())
            .collect()
    }

    pub(crate) fn problem(&self) -> Option<String> {
        let all = self.problems();
        (!all.is_empty()).then(|| all.join("\n"))
    }

    fn tell_problems(&self) {
        for problem in self.problems() {
            eprintln!("zestwm: {problem}");
        }
    }

    pub fn configure(&mut self, config: Config) -> Result<(), String> {
        let [repeated, unlocked] = config.special_keys()?;
        let shortcuts = config.keys()?;
        let keyboard = self.keyboard.clone();
        if !config.keyboard.has_keymap_of(&self.config.keyboard) {
            keyboard
                .set_xkb_config(self, config.keyboard.keymap())
                .map_err(|error| format!("the keyboard layout: {error}"))?;
            self.typed_with = None;
            self.keymap = None;
        }
        keyboard.change_repeat_info(config.keyboard.repeat_rate, config.keyboard.repeat_delay);
        self.profiles.forget();
        self.pads.forget_codes();
        let (look, problem) = Look::of(&config);
        let dyed = config.clone().dyed(&look.palette);
        self.undyed = config;
        self.look_problem = problem;
        let is_dressed_anew = !self.look.is_same(&look);
        self.look = look;
        let had = std::mem::replace(&mut self.config, dyed);
        self.shortcuts = shortcuts;
        self.registered.set_keys(&self.config.app_shortcuts);
        self.repeated = repeated;
        self.unlocked = unlocked;
        if had.windows.focus_follows_mouse != self.config.windows.focus_follows_mouse {
            self.hovered = None;
        }
        if had.pointer != self.config.pointer {
            self.tune_devices();
            self.redraw = true;
        }
        if had.displays != self.config.displays {
            self.light_monitors();
            self.light_headless();
        }
        self.follow_layouts(&had);
        self.arrange();
        if is_dressed_anew {
            self.look_at_bars(Some(self.pointer_at));
            self.redraw = true;
        }
        self.follow_x11_scale();
        Ok(())
    }

    pub fn listen(&mut self) -> Result<(), String> {
        self.listen_like(None)
    }

    pub(crate) fn listen_like(&mut self, before: Option<&Arrangement>) -> Result<(), String> {
        let source = before
            .and_then(|before| ListeningSocketSource::with_name(&before.socket).ok())
            .map_or_else(ListeningSocketSource::new_auto, Ok)
            .map_err(text)?;
        self.socket = Some(source.socket_name().to_owned());
        self.handle
            .insert_source(source, |stream, (), state| {
                if state.is_restarting() {
                    return;
                }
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
        self.command(command)
            .and_then(|command| self.started.run(command));
    }

    pub(crate) fn terminal(&self) -> OsString {
        Some(OsString::from(&self.config.terminal))
            .filter(|terminal| !terminal.is_empty())
            .or_else(|| std::env::var_os("TERMINAL"))
            .filter(|terminal| !terminal.is_empty())
            .unwrap_or_else(|| OsString::from(TERMINAL))
    }

    pub(crate) fn open(&self, opener: Opener) {
        let own = opener.command.into_iter().map(OsString::from);
        let terminal = opener
            .is_in_terminal
            .then(|| [self.terminal(), "-e".into()]);
        let command: Vec<OsString> = terminal.into_iter().flatten().chain(own).collect();
        self.spawn(&command);
    }

    pub(crate) fn command<S: AsRef<OsStr>>(&self, command: &[S]) -> Option<Command> {
        let ((program, arguments), socket) = (command.split_first()?, self.socket.as_ref()?);
        let mut started = Command::new(program);
        started
            .args(arguments)
            .env("WAYLAND_DISPLAY", socket)
            .env_remove("WAYLAND_SOCKET")
            .env_remove("HYPRLAND_INSTANCE_SIGNATURE")
            .env_remove(VARIABLE)
            .env_remove(watched::VARIABLE);
        hide_drivers(&mut started);
        started.envs(&self.config.environment).stdin(Stdio::null());
        if let Some(control) = &self.control {
            started.env(VARIABLE, &control.path);
        }
        match self.x11_display {
            Some(number) => started.env("DISPLAY", format!(":{number}")),
            None => started.env_remove("DISPLAY"),
        };
        if self.graphics.is_some() {
            started.env("XDG_SESSION_TYPE", "wayland");
            if std::env::var_os("XDG_CURRENT_DESKTOP").is_none() {
                started.env("XDG_CURRENT_DESKTOP", "zestwm");
            }
        }
        Some(started)
    }

    pub fn resize(&mut self, size: Size<i32, Physical>, scale: f64) {
        let mode = Mode {
            size,
            refresh: REFRESH,
        };
        let area = Area::from_size(size.to_f64().to_logical(scale).to_i32_round());
        self.set_monitors(vec![Shown::plain(NESTED, mode, scale, area)]);
    }

    pub(crate) fn shows_frames(&self) -> bool {
        self.nested.is_some()
            || self.headless.is_some()
            || self.graphics.as_ref().is_some_and(Graphics::is_active)
    }

    pub(crate) fn set_scale_of(&self, surface: &WlSurface, output: &Output) {
        let scale = output.current_scale().fractional_scale();
        let transform = output.current_transform();
        with_states(surface, |states| {
            #[allow(clippy::cast_possible_truncation)]
            send_surface_state(surface, states, scale.ceil() as i32, transform);
            with_fractional_scale(states, |fractional| fractional.set_preferred_scale(scale));
        });
    }

    pub fn set_scale(&self, surface: &WlSurface) {
        let root = root(surface);
        let panel = self.panel_of(&root).map(|(_, name)| name);
        let monitor = self
            .pane_of(&root)
            .map(|pane| self.monitor_of(pane.space))
            .or_else(|| self.monitor_named(&panel?))
            .unwrap_or_else(|| self.active_monitor());
        self.set_scale_of(surface, &monitor.output);
    }

    pub fn show_on_output(&self, window: &Window) {
        let Some(pane) = self.pane(window) else {
            return;
        };
        let own = self.monitor_of(pane.space);
        let mut surfaces = Vec::new();
        window.with_surfaces(|surface, _| surfaces.push(surface.clone()));
        for surface in &surfaces {
            for monitor in &self.monitors {
                if monitor.name == own.name {
                    monitor.output.enter(surface);
                } else {
                    monitor.output.leave(surface);
                }
            }
            self.set_scale_of(surface, &own.output);
        }
    }

    fn send_frame(&self, surface: &WlSurface, output: &Output) {
        send_frames_surface_tree(
            surface,
            output,
            self.clock.now(),
            Some(Duration::ZERO),
            |_, _| Some(output.clone()),
        );
    }

    fn send_window_frame(&self, window: &Window, output: &Output) {
        window.send_frame(output, self.clock.now(), Some(Duration::ZERO), |_, _| {
            Some(output.clone())
        });
    }

    pub(crate) fn panes_on(&self, monitor: &Name) -> impl Iterator<Item = &Pane> {
        self.front_to_back()
            .filter(move |pane| self.monitor_of(pane.space).name == *monitor)
    }

    pub(crate) fn unmanaged_on(&self, monitor: &Name) -> impl Iterator<Item = WlSurface> {
        self.unmanaged
            .iter()
            .filter(move |surface| {
                let middle = crate::monitors::middle(surface.last_configure());
                self.monitor_at(middle).name == *monitor
            })
            .filter_map(X11Surface::wl_surface)
    }

    pub fn send_frames(&self, name: &Name) {
        self.let_shown_on(name);
        let Some(monitor) = self.monitor_named(name) else {
            return;
        };
        let output = &monitor.output;
        if self.active_monitor().name == *name
            && let CursorImageStatus::Surface(surface) = &self.cursor
        {
            self.send_frame(surface, output);
        }
        if let Some((surface, _)) = self.picture_carried() {
            self.send_frame(surface, output);
        }
        if let Some(lock) = &self.lock {
            if let Some(screen) = lock.screen_on(name) {
                self.send_frame(screen.wl_surface(), output);
            }
            return;
        }
        for pane in self.panes_on(name) {
            self.send_window_frame(&pane.window, output);
        }
        for surface in self.unmanaged_on(name) {
            self.send_frame(&surface, output);
        }
        for panel in monitor.panels() {
            panel.send_frame(output, self.clock.now(), Some(Duration::ZERO), |_, _| {
                Some(output.clone())
            });
        }
    }

    pub(crate) fn let_previewed_on(&self, id: u64) {
        let hidden = |pane: &&Pane| pane.id == id && !self.is_visible(pane);
        if let Some(pane) = self.panes.iter().find(hidden) {
            self.let_window_on(&pane.window);
            self.send_window_frame(&pane.window, &self.monitor_of(pane.space).output);
        }
    }

    fn send_hidden_frames(&self) {
        self.let_hidden_on();
        for pane in &self.panes {
            if self.is_unseen(pane) && !self.is_resting(pane) {
                self.send_window_frame(&pane.window, &self.monitor_of(pane.space).output);
            }
        }
    }

    pub(crate) fn take_feedback(
        &self,
        name: &Name,
        states: &RenderElementStates,
    ) -> Option<OutputPresentationFeedback> {
        let monitor = self.monitor_named(name)?;
        let mut feedback = OutputPresentationFeedback::new(&monitor.output);
        let own = |_: &WlSurface, _: &_| Some(monitor.output.clone());
        let flags = |surface: &WlSurface, _: &_| {
            surface_presentation_feedback_flags_from_states(surface, None, states)
        };
        for pane in self.panes_on(name) {
            pane.window
                .take_presentation_feedback(&mut feedback, own, flags);
        }
        for surface in self.unmanaged_on(name) {
            take_presentation_feedback_surface_tree(&surface, &mut feedback, own, flags);
        }
        for panel in monitor.panels() {
            panel.take_presentation_feedback(&mut feedback, own, flags);
        }
        Some(feedback)
    }

    pub(crate) fn redraw_monitor(&mut self, name: &str) {
        if let Some(monitor) = self.monitor_mut(name) {
            monitor.redraw = true;
        }
    }

    pub(crate) fn redraw_for(&mut self, root: &WlSurface) {
        let Some(pane) = self.pane_of(root) else {
            self.redraw = true;
            return;
        };
        let id = pane.id;
        if let Some(pane) = self.panes.iter_mut().find(|pane| pane.id == id) {
            pane.commits += 1;
        }
        let Some(pane) = self.pane_of(root).filter(|pane| self.is_visible(pane)) else {
            return;
        };
        let own = self.monitor_of(pane.space).name.clone();
        let area = self.drawn_area(pane);
        for monitor in &mut self.monitors {
            monitor.redraw |= monitor.name == own || monitor.area.overlaps(area);
        }
    }

    pub fn refresh(&mut self) {
        if matches!(&self.cursor, CursorImageStatus::Surface(surface) if !surface.alive()) {
            self.set_cursor(CursorImageStatus::default_named());
        }
        self.popups.cleanup();
        self.collapse_spaces();
        self.tell_late_sizes();
        self.tell_who_is_hidden();
        if std::mem::take(&mut self.is_pointer_stale) {
            self.refresh_pointer();
        }
        self.tell_listeners();
        self.tell_taskbars();
        self.tell_pagers();
        self.tell_screens();
        self.moment = self.now();
        self.keep_styles_fresh();
        self.finish_movements();
        if std::mem::take(&mut self.redraw) {
            for monitor in &mut self.monitors {
                monitor.redraw = true;
            }
        }
        self.show_moved_pointer();
        self.tell_colours();
        if let Some(nested) = &self.nested {
            if self.monitors.iter().any(|monitor| monitor.redraw) {
                nested.ask_for_redraw();
            }
        } else {
            self.draw_monitors();
            self.draw_headless();
        }
        self.take_captures();
        self.take_copies();
        if let Err(error) = self.display.flush_clients() {
            eprintln!("zestwm: {error}");
        }
    }

    pub(crate) fn show_cursor(&self) {
        if let Some(nested) = &self.nested {
            let hidden = CursorImageStatus::Hidden;
            let is_picking = self.picker.is_some();
            nested.show_cursor(if is_picking { &hidden } else { &self.cursor });
        }
    }

    pub(crate) fn redraw_pointer(&mut self) {
        let is_hidden = matches!(self.cursor, CursorImageStatus::Hidden) && self.picker.is_none();
        let at = self.pointer_at;
        for monitor in &mut self.monitors {
            let is_zoomed = monitor.zoom.end() > 1.0;
            if monitor.area.to_f64().contains(at) {
                monitor.pointer_at = at;
            }
            monitor.pointer_moved |= monitor.is_near(at) && (is_zoomed || !is_hidden);
        }
    }

    fn show_moved_pointer(&mut self) {
        for at in 0..self.monitors.len() {
            let monitor = &self.monitors[at];
            if !monitor.pointer_moved || self.pointer_can_wait(&monitor.name.clone()) {
                continue;
            }
            self.monitors[at].pointer_moved = false;
            self.monitors[at].redraw = true;
        }
    }

    pub(crate) fn show_grip(&mut self, edges: Option<Edges>) {
        let icon = edges.map(|edges| match (edges.x, edges.y) {
            (0, 0) => CursorIcon::Grabbing,
            (_, 0) => CursorIcon::EwResize,
            (0, _) => CursorIcon::NsResize,
            (x, y) if x == y => CursorIcon::NwseResize,
            _ => CursorIcon::NeswResize,
        });
        if icon.is_some() || self.has_grip {
            self.has_grip = icon.is_some();
            let wanted = CursorImageStatus::Named(icon.unwrap_or(CursorIcon::Default));
            let is_free = self.pointer.current_focus().is_none();
            if self.cursor != wanted && (icon.is_some() || is_free) {
                self.set_cursor(wanted);
            }
        }
    }

    pub fn set_cursor(&mut self, image: CursorImageStatus) {
        self.redraw_pointer();
        self.cursor = image;
        self.show_cursor();
        self.redraw_pointer();
        self.move_pointer_picture();
    }

    fn next_pointer_picture(&self) -> Option<Duration> {
        let CursorImageStatus::Named(icon) = &self.cursor else {
            return None;
        };
        let scale = self.monitor_at(self.pointer_at).scale();
        let pointer = self.cursors.pointer(*icon, scale);
        pointer.at(self.now()).1.filter(|_| self.nested.is_none())
    }

    pub(crate) fn move_pointer_picture(&mut self) {
        let next = self.next_pointer_picture();
        let Some(next) = next.filter(|_| !self.has_moving_pointer) else {
            return;
        };
        let timer = Timer::from_duration(next);
        let added = self.handle.insert_source(timer, |_, (), state| {
            state.redraw_pointer();
            let next = state.next_pointer_picture();
            state.has_moving_pointer = next.is_some();
            next.map_or(TimeoutAction::Drop, TimeoutAction::ToDuration)
        });
        self.has_moving_pointer = added.is_ok();
    }
}

pub(crate) fn root(surface: &WlSurface) -> WlSurface {
    let mut root = surface.clone();
    while let Some(parent) = get_parent(&root) {
        root = parent;
    }
    root
}
