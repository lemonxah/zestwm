use crate::config::{Change, changed, Config};
use crate::displays::{Mode, Rotation, Screen, Shape, Vrr, merged, size};
use crate::extras::is_trusted;
use crate::graphics::turned;
use crate::state::State;
use crate::tree::Area;
use smithay::reexports::wayland_protocols_wlr::output_management::v1::server::zwlr_output_configuration_head_v1::{
    self, ZwlrOutputConfigurationHeadV1,
};
use smithay::reexports::wayland_protocols_wlr::output_management::v1::server::zwlr_output_configuration_v1::{
    self, ZwlrOutputConfigurationV1,
};
use smithay::reexports::wayland_protocols_wlr::output_management::v1::server::zwlr_output_head_v1::{
    self, AdaptiveSyncState, ZwlrOutputHeadV1,
};
use smithay::reexports::wayland_protocols_wlr::output_management::v1::server::zwlr_output_manager_v1::{
    self, ZwlrOutputManagerV1,
};
use smithay::reexports::wayland_protocols_wlr::output_management::v1::server::zwlr_output_mode_v1::{
    self, ZwlrOutputModeV1,
};
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_output::Transform as Turn;
use smithay::reexports::wayland_server::{Client, DataInit, DisplayHandle, New, Resource, WEnum};
use smithay::utils::Transform;
use smithay::wayland::{Dispatch2, GlobalDispatch2};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

const VERSION: u32 = 4;
const WITH_MAKER: u32 = 2;
const WITH_VRR: u32 = 4;

#[derive(Clone, Debug, PartialEq)]
struct Told {
    screen: Screen,
    is_on: bool,
    mode: Option<usize>,
    scale: f64,
    rotation: Rotation,
    has_vrr: bool,
    area: Area,
    millimetres: (i32, i32),
}

struct Head {
    handle: ZwlrOutputHeadV1,
    modes: Vec<ZwlrOutputModeV1>,
    told: Told,
}

struct Viewer {
    manager: ZwlrOutputManagerV1,
    heads: Vec<Head>,
}

#[derive(Default)]
pub(crate) struct Viewers {
    all: Vec<Viewer>,
    told: Vec<Told>,
    number: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Wish {
    mode: Option<Mode>,
    place: Option<(i32, i32)>,
    rotation: Option<Rotation>,
    scale: Option<f64>,
    has_vrr: Option<bool>,
    is_mirrored: bool,
}

type Plan = Vec<(String, Option<Arc<Mutex<Wish>>>)>;

pub struct Offer;
pub struct Manager;
pub struct Named(String);
pub struct Shaped(Shape);
pub struct Draft {
    number: u32,
    plan: Mutex<Plan>,
    is_used: AtomicBool,
}
pub struct Part(Arc<Mutex<Wish>>);

fn lock<T>(shared: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

fn rotation_of(turn: Turn) -> Option<Rotation> {
    let wanted = Transform::from(turn);
    let mut all = Rotation::ALL.into_iter();
    all.find(|rotation| turned(*rotation) == wanted)
}

fn in_rows(mut screens: Vec<(String, Area)>) -> Vec<Vec<String>> {
    screens.sort_by_key(|(_, area)| (area.loc.y, area.loc.x));
    let mut rows: Vec<Vec<(String, Area)>> = Vec::new();
    for (name, area) in screens {
        let is_beside = |row: &&mut Vec<(String, Area)>| {
            let first = row[0].1;
            let shared = (first.loc.y + first.size.h).min(area.loc.y + area.size.h) - area.loc.y;
            2 * shared > first.size.h.min(area.size.h)
        };
        match rows.iter_mut().find(is_beside) {
            Some(row) => row.push((name, area)),
            None => rows.push(vec![(name, area)]),
        }
    }
    for row in &mut rows {
        row.sort_by_key(|(_, area)| area.loc.x);
    }
    let names = |row: Vec<(String, Area)>| row.into_iter().map(|(name, _)| name).collect();
    rows.into_iter().map(names).collect()
}

impl Head {
    fn new(display: &DisplayHandle, manager: &ZwlrOutputManagerV1, told: &Told) -> Option<Self> {
        let client = manager.client()?;
        let version = manager.version();
        let screen = &told.screen;
        let handle = client
            .create_resource::<ZwlrOutputHeadV1, _, State>(
                display,
                version,
                Named(screen.name.clone()),
            )
            .ok()?;
        manager.head(&handle);
        handle.name(screen.name.clone());
        let about = [&screen.make, &screen.model].map(String::as_str);
        let about = about.join(" ");
        let about = about.trim();
        handle.description(
            if about.is_empty() {
                &screen.name
            } else {
                about
            }
            .to_owned(),
        );
        if told.millimetres.0 > 0 && told.millimetres.1 > 0 {
            handle.physical_size(told.millimetres.0, told.millimetres.1);
        }
        let modes = screen.modes.iter().filter_map(|shape| {
            let mode = client
                .create_resource::<ZwlrOutputModeV1, _, State>(display, version, Shaped(*shape))
                .ok()?;
            handle.mode(&mode);
            mode.size(shape.width, shape.height);
            mode.refresh(shape.refresh);
            if shape.is_preferred {
                mode.preferred();
            }
            Some(mode)
        });
        let modes = modes.collect();
        if version >= WITH_MAKER {
            if !screen.make.is_empty() {
                handle.make(screen.make.clone());
            }
            if !screen.model.is_empty() {
                handle.model(screen.model.clone());
            }
        }
        let head = Self {
            handle,
            modes,
            told: told.clone(),
        };
        head.tell_place();
        Some(head)
    }

    fn tell_place(&self) {
        let (handle, told) = (&self.handle, &self.told);
        handle.enabled(told.is_on.into());
        if told.is_on {
            let mode = told.mode.and_then(|at| self.modes.get(at));
            if let Some(mode) = mode.filter(|mode| mode.is_alive()) {
                handle.current_mode(mode);
            }
            handle.position(told.area.loc.x, told.area.loc.y);
            handle.transform(turned(told.rotation).into());
            handle.scale(told.scale);
        }
        if handle.version() >= WITH_VRR {
            handle.adaptive_sync(if told.has_vrr {
                AdaptiveSyncState::Enabled
            } else {
                AdaptiveSyncState::Disabled
            });
        }
    }

    fn end(&self) {
        for mode in self.modes.iter().filter(|mode| mode.is_alive()) {
            mode.finished();
        }
        if self.handle.is_alive() {
            self.handle.finished();
        }
    }
}

impl Viewer {
    fn tell(&mut self, display: &DisplayHandle, now: &[Told], number: u32) {
        self.heads.retain(|head| {
            let is_same = now.iter().any(|told| told.screen == head.told.screen);
            if !is_same {
                head.end();
            }
            is_same
        });
        for told in now {
            let mut heads = self.heads.iter_mut();
            match heads.find(|head| head.told.screen == told.screen) {
                Some(head) if head.told != *told => {
                    head.told = told.clone();
                    if head.handle.is_alive() {
                        head.tell_place();
                    }
                }
                Some(_) => {}
                None => self.heads.extend(Head::new(display, &self.manager, told)),
            }
        }
        self.manager.done(number);
    }
}

impl Wish {
    fn changes(&self, name: &str, has_vrr: bool) -> Vec<Change> {
        let id = |part: &str| format!("displays.{name}.{part}");
        let mut changes: Vec<Change> = vec![(id("on"), Some(true.into()))];
        if let Some(mode) = self.mode {
            changes.push((id("mode"), Some(mode.text().into())));
        }
        if let Some(rotation) = self.rotation {
            changes.push((id("rotation"), Some(rotation.degrees().into())));
        }
        if let Some(scale) = self.scale {
            changes.push((id("scale"), Some(scale.into())));
        }
        if let Some(wanted) = self.has_vrr.filter(|wanted| *wanted != has_vrr) {
            changes.push((id("vrr"), Some(wanted.into())));
        }
        changes
    }
}

impl State {
    pub(crate) fn offer_screens(&self) {
        self.display
            .create_global::<Self, ZwlrOutputManagerV1, _>(VERSION, Offer);
    }

    fn told_screens(&self) -> Vec<Told> {
        let screens = self.displays.screens();
        let placed = self.config.displays.resolve(&screens);
        let told = screens.into_iter().zip(placed).map(|(screen, placed)| {
            let monitor = self.monitor_named(&screen.name);
            let size = monitor.map(|monitor| monitor.output.physical_properties().size);
            Told {
                is_on: placed.is_on,
                mode: placed.mode,
                scale: placed.scale,
                rotation: placed.rotation,
                has_vrr: placed.vrr != Vrr::Off,
                area: placed.area,
                millimetres: size.map(|size| (size.w, size.h)).unwrap_or_default(),
                screen,
            }
        });
        told.collect()
    }

    pub(crate) fn tell_screens(&mut self) {
        if self.viewers.all.is_empty() {
            return;
        }
        let now = self.told_screens();
        if self.viewers.told == now {
            return;
        }
        let viewers = &mut self.viewers;
        viewers.number = viewers.number.wrapping_add(1);
        for viewer in &mut viewers.all {
            viewer.tell(&self.display, &now, viewers.number);
        }
        viewers.told = now;
    }

    fn rows_for(&self, plan: &Plan) -> Option<Vec<Vec<String>>> {
        let mut is_moved = false;
        let mut screens = Vec::new();
        for told in self.told_screens() {
            let wish = plan.iter().find(|(name, _)| *name == told.screen.name);
            let mut area = told.area;
            match wish {
                Some((_, None)) => continue,
                Some((_, Some(wish))) => {
                    let wish = lock(wish).clone();
                    if let Some(place) = wish.place {
                        is_moved = true;
                        area.loc = place.into();
                    }
                    let mode = wish
                        .mode
                        .and_then(|mode| told.screen.fitting(mode))
                        .or(told.mode);
                    if let Some(shape) = mode.and_then(|at| told.screen.modes.get(at)) {
                        area.size = size(
                            shape,
                            wish.scale.unwrap_or(told.scale),
                            wish.rotation.unwrap_or(told.rotation),
                        );
                    }
                }
                None if !told.is_on => continue,
                None => {}
            }
            screens.push((told.screen.name, area));
        }
        is_moved.then(|| merged(&self.config.displays.arrangement, in_rows(screens)))
    }

    fn planned(&self, plan: &Plan) -> Result<String, String> {
        let screens = self.displays.screens();
        let placed = self.config.displays.resolve(&screens);
        let mut changes = Vec::new();
        for (name, wish) in plan {
            let mut both = screens.iter().zip(&placed);
            let found = both.find(|(screen, _)| screen.name == *name);
            let (screen, placed) = found.ok_or_else(|| format!("there is no screen {name}"))?;
            let Some(wish) = wish else {
                changes.push((format!("displays.{name}.on"), Some(false.into())));
                continue;
            };
            let wish = lock(wish).clone();
            if wish.is_mirrored {
                return Err(format!("{name} cannot be mirrored"));
            }
            if wish.mode.is_some_and(|mode| screen.fitting(mode).is_none()) {
                return Err(format!("{name} does not have the mode"));
            }
            changes.extend(wish.changes(name, placed.vrr != Vrr::Off));
        }
        if let Some(rows) = self.rows_for(plan) {
            let row = |row: Vec<String>| row.into_iter().collect::<toml_edit::Array>();
            let rows: toml_edit::Array = rows.into_iter().map(row).collect();
            changes.push(("displays.arrangement".into(), Some(rows.into())));
        }
        changed(&self.written, &changes)
    }

    fn try_plan(&mut self, draft: &Draft, is_test: bool) -> Result<(), String> {
        let written = self.planned(&lock(&draft.plan))?;
        let config = Config::read(&written)?;
        if !config.displays.leaves_one_on(&self.displays.screens()) {
            return Err("one screen has to stay on".into());
        }
        if !is_test {
            self.configure(config)?;
            self.written = written;
            self.tell_settings();
        }
        Ok(())
    }
}

impl GlobalDispatch2<ZwlrOutputManagerV1, State> for Offer {
    fn bind(
        &self,
        state: &mut State,
        display: &DisplayHandle,
        _: &Client,
        manager: New<ZwlrOutputManagerV1>,
        data: &mut DataInit<'_, State>,
    ) {
        let manager = data.init(manager, Manager);
        state.tell_screens();
        let now = state.told_screens();
        let viewers = &mut state.viewers;
        if viewers.told != now {
            viewers.number = viewers.number.wrapping_add(1);
            viewers.told = now;
        }
        let mut viewer = Viewer {
            manager,
            heads: Vec::new(),
        };
        viewer.tell(display, &viewers.told, viewers.number);
        viewers.all.push(viewer);
    }

    fn can_view(&self, client: &Client) -> bool {
        is_trusted(client)
    }
}

impl Dispatch2<ZwlrOutputManagerV1, State> for Manager {
    fn request(
        &self,
        state: &mut State,
        _: &Client,
        manager: &ZwlrOutputManagerV1,
        request: zwlr_output_manager_v1::Request,
        _: &DisplayHandle,
        data: &mut DataInit<'_, State>,
    ) {
        use zwlr_output_manager_v1::Request;
        match request {
            Request::CreateConfiguration { id, serial } => {
                let draft = Draft {
                    number: serial,
                    plan: Mutex::default(),
                    is_used: AtomicBool::new(false),
                };
                data.init(id, draft);
            }
            Request::Stop => {
                state
                    .viewers
                    .all
                    .retain(|viewer| viewer.manager != *manager);
                manager.finished();
            }
            _ => {}
        }
    }

    fn destroyed(&self, state: &mut State, _: ClientId, manager: &ZwlrOutputManagerV1) {
        state
            .viewers
            .all
            .retain(|viewer| viewer.manager != *manager);
    }
}

impl Dispatch2<ZwlrOutputHeadV1, State> for Named {
    fn request(
        &self,
        _: &mut State,
        _: &Client,
        _: &ZwlrOutputHeadV1,
        _: zwlr_output_head_v1::Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, State>,
    ) {
    }
}

impl Dispatch2<ZwlrOutputModeV1, State> for Shaped {
    fn request(
        &self,
        _: &mut State,
        _: &Client,
        _: &ZwlrOutputModeV1,
        _: zwlr_output_mode_v1::Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, State>,
    ) {
    }
}

impl Dispatch2<ZwlrOutputConfigurationV1, State> for Draft {
    fn request(
        &self,
        state: &mut State,
        _: &Client,
        configuration: &ZwlrOutputConfigurationV1,
        request: zwlr_output_configuration_v1::Request,
        _: &DisplayHandle,
        data: &mut DataInit<'_, State>,
    ) {
        use zwlr_output_configuration_v1::{Error, Request};
        if matches!(request, Request::Destroy) {
            return;
        }
        if self.is_used.load(Ordering::Acquire) {
            configuration.post_error(Error::AlreadyUsed, "the configuration was used already");
            return;
        }
        let add = |head: &ZwlrOutputHeadV1, wish: Option<Arc<Mutex<Wish>>>| {
            let Some(Named(name)) = head.data::<Named>() else {
                return;
            };
            let mut plan = lock(&self.plan);
            if plan.iter().any(|(known, _)| known == name) {
                configuration.post_error(
                    Error::AlreadyConfiguredHead,
                    "the head was configured already",
                );
            }
            plan.push((name.clone(), wish));
        };
        match request {
            Request::EnableHead { id, head } => {
                let wish = Arc::new(Mutex::new(Wish::default()));
                data.init(id, Part(wish.clone()));
                add(&head, Some(wish));
            }
            Request::DisableHead { head } => add(&head, None),
            Request::Apply | Request::Test => {
                self.is_used.store(true, Ordering::Release);
                state.tell_screens();
                if self.number != state.viewers.number {
                    configuration.cancelled();
                    return;
                }
                match state.try_plan(self, matches!(request, Request::Test)) {
                    Ok(()) => configuration.succeeded(),
                    Err(error) => {
                        eprintln!("zestwm: the screens do not change: {error}");
                        configuration.failed();
                    }
                }
            }
            _ => {}
        }
    }
}

impl Dispatch2<ZwlrOutputConfigurationHeadV1, State> for Part {
    fn request(
        &self,
        _: &mut State,
        _: &Client,
        head: &ZwlrOutputConfigurationHeadV1,
        request: zwlr_output_configuration_head_v1::Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, State>,
    ) {
        use zwlr_output_configuration_head_v1::{Error, Request};
        let mut wish = lock(&self.0);
        let mut is_set = false;
        match request {
            Request::SetMode { mode } => {
                is_set = wish.mode.is_some();
                wish.mode = mode.data::<Shaped>().map(|Shaped(shape)| shape.mode());
            }
            Request::SetCustomMode {
                width,
                height,
                refresh,
            } => {
                if width <= 0 || height <= 0 || refresh < 0 {
                    head.post_error(Error::InvalidCustomMode, "the mode has to be larger than 0");
                    return;
                }
                is_set = wish.mode.is_some();
                let rate = (refresh > 0).then(|| f64::from(refresh) / 1000.0);
                wish.mode = Some(Mode {
                    width,
                    height,
                    rate,
                });
            }
            Request::SetPosition { x, y } => is_set = wish.place.replace((x, y)).is_some(),
            Request::SetTransform { transform } => {
                let WEnum::Value(turn) = transform else {
                    head.post_error(Error::InvalidTransform, "the transform is not known");
                    return;
                };
                match rotation_of(turn) {
                    Some(rotation) => is_set = wish.rotation.replace(rotation).is_some(),
                    None => wish.is_mirrored = true,
                }
            }
            Request::SetScale { scale } => {
                if scale <= 0.0 {
                    head.post_error(Error::InvalidScale, "the scale has to be larger than 0");
                    return;
                }
                is_set = wish.scale.replace(scale).is_some();
            }
            Request::SetAdaptiveSync { state } => match state {
                WEnum::Value(state) => {
                    let wanted = state == AdaptiveSyncState::Enabled;
                    is_set = wish.has_vrr.replace(wanted).is_some();
                }
                WEnum::Unknown(_) => {
                    head.post_error(Error::InvalidAdaptiveSyncState, "the state is not known");
                }
            },
            _ => {}
        }
        if is_set {
            head.post_error(Error::AlreadySet, "this was set already");
        }
    }
}
