use crate::aside::HIDDEN;
use crate::hdr::Glow;
use crate::layouts::Tiles;
use crate::looks::Switch;
use crate::motion::Moving;
use crate::places::Returning;
use crate::state::State;
use crate::tree::{Area, Direction, neighbour};
use crate::windows::Pane;
use smithay::backend::renderer::element::Id;
use smithay::backend::renderer::element::solid::SolidColorBuffer;
use smithay::desktop::{Window, layer_map_for_output};
use smithay::output::{Mode, Output, PhysicalProperties, Scale, Subpixel};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_server::backend::GlobalId;
use smithay::utils::{Logical, Physical, Point, Raw, Size, Transform};
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

const FORGOTTEN_AFTER: Duration = Duration::from_secs(10);
const NEAR: f64 = 128.0;
const EDGE: f64 = 1.0 / 64.0;

pub type Name = Arc<str>;

#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub name: String,
    pub make: String,
    pub model: String,
    pub serial: String,
    pub millimetres: Size<i32, Raw>,
    pub mode: Mode,
    pub scale: f64,
    pub transform: Transform,
    pub area: Area,
    pub is_main: bool,
    pub profile: String,
    pub spaces: Vec<u32>,
}

pub struct Monitor {
    pub name: Name,
    pub output: Output,
    pub area: Area,
    pub is_main: bool,
    pub space: u32,
    pub backdrop: SolidColorBuffer,
    pub ground: SolidColorBuffer,
    pub(crate) cover: Id,
    pub redraw: bool,
    pub(crate) pointer_moved: bool,
    pub(crate) drawn: u64,
    pub(crate) spaces: Vec<u32>,
    fixed: Vec<u32>,
    first: u32,
    pub(crate) switch: Option<Switch>,
    pub(crate) zoom: Moving<f64>,
    pub(crate) pointer_at: Point<f64, Logical>,
    pub(crate) glow: Option<Glow>,
    pub(crate) profile: String,
    global: GlobalId,
}

pub struct Space {
    pub number: u32,
    pub home: Name,
    pub tiles: Tiles<Window>,
}

impl Shown {
    pub fn plain(name: &str, mode: Mode, scale: f64, area: Area) -> Self {
        Self {
            name: name.into(),
            make: "zestwm".into(),
            model: name.into(),
            serial: String::new(),
            millimetres: (0, 0).into(),
            mode,
            scale,
            transform: Transform::Normal,
            area,
            is_main: false,
            profile: String::new(),
            spaces: Vec::new(),
        }
    }
}

impl Monitor {
    pub fn scale(&self) -> f64 {
        self.output.current_scale().fractional_scale()
    }

    pub fn free_area(&self) -> Area {
        let mut free = layer_map_for_output(&self.output).non_exclusive_zone();
        free.loc += self.area.loc;
        free
    }

    pub fn middle(&self) -> Point<f64, Logical> {
        middle(self.area)
    }

    pub(crate) fn shown_size(&self) -> Size<i32, Physical> {
        let mode = self.output.current_mode();
        let size = mode.map_or((1, 1).into(), |mode| mode.size);
        self.output.current_transform().transform_size(size)
    }

    pub(crate) fn is_near(&self, at: Point<f64, Logical>) -> bool {
        distance(self.area, at) < NEAR
    }

    fn show(&mut self, shown: &Shown) {
        if let Some(old) = self.output.current_mode()
            && old != shown.mode
        {
            self.output.delete_mode(old);
        }
        self.output.change_current_state(
            Some(shown.mode),
            Some(shown.transform),
            Some(Scale::Fractional(shown.scale)),
            Some(shown.area.loc),
        );
        self.output.set_preferred(shown.mode);
        self.area = shown.area;
        self.is_main = shown.is_main;
        self.profile.clone_from(&shown.profile);
        self.fixed.clone_from(&shown.spaces);
        self.redraw = true;
        layer_map_for_output(&self.output).arrange();
    }
}

pub fn middle(area: Area) -> Point<f64, Logical> {
    let area = area.to_f64();
    area.loc + area.size.downscale(2.0).to_point()
}

fn distance(area: Area, at: Point<f64, Logical>) -> f64 {
    let area = area.to_f64();
    let outside = |at: f64, start: f64, length: f64| (start - at).max(at - start - length).max(0.0);
    outside(at.x, area.loc.x, area.size.w).hypot(outside(at.y, area.loc.y, area.size.h))
}

pub(crate) fn around(areas: &[Area]) -> Area {
    let areas = areas.iter().copied();
    areas.reduce(Area::merge).unwrap_or_default()
}

pub fn keep_inside(areas: &[Area], to: Point<f64, Logical>) -> Point<f64, Logical> {
    if areas.iter().any(|area| area.to_f64().contains(to)) {
        return to;
    }
    let Some(area) = areas
        .iter()
        .min_by(|one, other| distance(**one, to).total_cmp(&distance(**other, to)))
    else {
        return to;
    };
    let area = area.to_f64();
    let last = |start: f64, length: f64| (start + length - EDGE).max(start);
    (
        to.x.clamp(area.loc.x, last(area.loc.x, area.size.w)),
        to.y.clamp(area.loc.y, last(area.loc.y, area.size.h)),
    )
        .into()
}

impl State {
    pub fn main_monitor(&self) -> &Monitor {
        self.monitors
            .iter()
            .find(|monitor| monitor.is_main)
            .unwrap_or(&self.monitors[0])
    }

    pub fn monitor_named(&self, name: &str) -> Option<&Monitor> {
        self.monitors.iter().find(|monitor| *monitor.name == *name)
    }

    pub(crate) fn monitor_mut(&mut self, name: &str) -> Option<&mut Monitor> {
        self.monitors
            .iter_mut()
            .find(|monitor| *monitor.name == *name)
    }

    pub fn monitor_at(&self, at: Point<f64, Logical>) -> &Monitor {
        self.monitors
            .iter()
            .find(|monitor| monitor.area.to_f64().contains(at))
            .or_else(|| {
                self.monitors.iter().min_by(|one, other| {
                    distance(one.area, at).total_cmp(&distance(other.area, at))
                })
            })
            .unwrap_or_else(|| self.main_monitor())
    }

    pub fn active_monitor(&self) -> &Monitor {
        self.monitor_at(self.pointer_at)
    }

    pub fn monitor_with(&self, output: &Output) -> Option<&Monitor> {
        self.monitors
            .iter()
            .find(|monitor| monitor.output == *output)
    }

    pub(crate) fn space(&self, number: u32) -> Option<&Space> {
        self.spaces.iter().find(|space| space.number == number)
    }

    pub(crate) fn space_mut(&mut self, number: u32) -> Option<&mut Space> {
        self.spaces.iter_mut().find(|space| space.number == number)
    }

    pub fn monitor_of(&self, space: u32) -> &Monitor {
        self.space(space)
            .and_then(|space| self.monitor_named(&space.home))
            .unwrap_or_else(|| self.main_monitor())
    }

    pub fn is_shown(&self, space: u32) -> bool {
        self.monitor_of(space).space == space
    }

    pub fn areas(&self) -> Vec<Area> {
        self.monitors.iter().map(|monitor| monitor.area).collect()
    }

    pub fn set_monitors(&mut self, mut shown: Vec<Shown>) {
        if shown.is_empty() {
            return;
        }
        shown.sort_by_key(|shown| !shown.is_main);
        let is_kept = |monitor: &Monitor| shown.iter().any(|shown| *shown.name == *monitor.name);
        let (kept, gone): (Vec<Monitor>, Vec<Monitor>) = self
            .monitors
            .drain(..)
            .partition(|monitor| is_kept(monitor));
        self.monitors = kept;
        for monitor in gone {
            self.shown_before
                .insert(monitor.name.clone(), monitor.space);
            self.forget_output(&monitor);
        }
        let scales = shown.iter().map(|shown| shown.scale);
        let is_rescaled = self.scale_x11(scales.fold(1.0, f64::max));
        for shown in &shown {
            if let Some(monitor) = self.monitor_mut(&shown.name) {
                monitor.show(shown);
                continue;
            }
            let output = Output::new(
                shown.name.clone(),
                PhysicalProperties {
                    size: shown.millimetres,
                    subpixel: Subpixel::Unknown,
                    make: shown.make.clone(),
                    model: shown.model.clone(),
                    serial_number: shown.serial.clone(),
                },
            );
            let mut monitor = Monitor {
                name: shown.name.as_str().into(),
                global: output.create_global::<Self>(&self.display),
                output,
                area: shown.area,
                is_main: shown.is_main,
                space: 0,
                backdrop: SolidColorBuffer::default(),
                ground: SolidColorBuffer::default(),
                cover: Id::new(),
                redraw: true,
                pointer_moved: false,
                drawn: 0,
                spaces: Vec::new(),
                fixed: Vec::new(),
                first: 0,
                switch: None,
                zoom: Moving::still(1.0),
                pointer_at: middle(shown.area),
                glow: None,
                profile: String::new(),
            };
            monitor.show(shown);
            self.monitors.push(monitor);
        }
        self.monitors
            .sort_by_key(|monitor| (monitor.area.loc.y, monitor.area.loc.x));
        self.choose_spaces();
        self.thaw();
        self.keep_pointer_on_a_monitor();
        for at in 0..self.panes.len() {
            let window = self.panes[at].window.clone();
            self.show_on_output(&window);
        }
        self.jumps = true;
        self.arrange();
        self.jumps = false;
        if is_rescaled {
            self.fit_x11_windows();
        }
        self.size_lock_screens();
        self.drop_captures();
        self.drop_ramps();
        self.tell_x11_main();
    }

    pub(crate) fn warp(&mut self, to: Point<f64, Logical>) {
        if self.nested.is_some() {
            return;
        }
        self.redraw_pointer();
        self.device_at = None;
        self.put_pointer(to);
        self.hovered = self.window_under(to).cloned();
        self.is_pointer_stale = true;
        self.redraw_pointer();
        self.move_pointer_picture();
    }

    pub(crate) fn put_pointer(&mut self, to: Point<f64, Logical>) {
        self.pointer.set_location(to);
        self.pointer_at = to;
    }

    pub(crate) fn warp_to_main(&mut self) {
        let to = self.main_monitor().middle();
        self.warp(to);
    }

    fn forget_output(&self, monitor: &Monitor) {
        for layer in layer_map_for_output(&monitor.output).layers() {
            layer.layer_surface().send_close();
        }
        self.display.disable_global::<Self>(monitor.global.clone());
        let global = monitor.global.clone();
        let _ = self.handle.insert_source(
            Timer::from_duration(FORGOTTEN_AFTER),
            move |_, (), state| {
                state.display.remove_global::<Self>(global.clone());
                TimeoutAction::Drop
            },
        );
    }

    fn keep_pointer_on_a_monitor(&mut self) {
        let at = self.pointer_at;
        let areas = self.areas();
        if !areas.iter().any(|area| area.to_f64().contains(at)) {
            let to = self.main_monitor().middle();
            self.put_pointer(to);
            self.is_pointer_stale = true;
        }
    }

    pub(crate) fn used_spaces(&self) -> BTreeSet<u32> {
        let panes = self.panes.iter().map(|pane| {
            if pane.is_aside() {
                pane.came_from
            } else {
                pane.space
            }
        });
        let awaited = self.returning.iter().flat_map(Returning::awaited_spaces);
        panes
            .chain(awaited)
            .filter(|number| *number != HIDDEN)
            .collect()
    }

    pub(crate) fn is_listed(&self, number: u32) -> bool {
        !self.config.layout.dynamic_workspaces
            || self.monitor_of(number).spaces.contains(&number)
            || self.used_spaces().contains(&number)
    }

    pub(crate) fn reachable(&self, number: u32) -> u32 {
        let spare = self.active_monitor().spaces.last();
        match spare {
            Some(spare) if !self.is_listed(number) => *spare,
            _ => number,
        }
    }

    pub(crate) fn list_spaces(&mut self) {
        if !self.config.layout.dynamic_workspaces {
            for monitor in &mut self.monitors {
                monitor.spaces.clone_from(&monitor.fixed);
                monitor.first = 0;
            }
            return;
        }
        let used = self.used_spaces();
        for at in 0..self.monitors.len() {
            let monitor = &self.monitors[at];
            let (name, shown) = (monitor.name.clone(), monitor.space);
            if shown == 0 {
                self.monitors[at].spaces.clear();
                continue;
            }
            let others = self.monitors.iter().filter(|other| other.name != name);
            let mut taken: BTreeSet<u32> = others
                .flat_map(|other| {
                    other
                        .spaces
                        .iter()
                        .copied()
                        .chain([other.space, other.first])
                })
                .collect();
            let (own, other): (BTreeSet<u32>, BTreeSet<u32>) = used
                .iter()
                .partition(|number| self.monitor_of(**number).name == name);
            taken.extend(other);
            let known = Some(monitor.first).filter(|first| *first > 0 && !taken.contains(first));
            let first = known.into_iter().chain(own.first().copied()).min();
            let first = first.unwrap_or(shown);
            let last = own.last().copied().unwrap_or(first).max(first);
            let mut own: BTreeSet<u32> = (first..=last)
                .filter(|number| !taken.contains(number))
                .collect();
            let spare = (last + 1..).find(|number| !taken.contains(number));
            own.extend(spare);
            let is_lost = !own.contains(&shown);
            let spare = spare.filter(|_| is_lost);
            if let Some(spare) = spare {
                self.make_space(spare, &name);
            }
            let monitor = &mut self.monitors[at];
            monitor.first = first;
            monitor.spaces = own.into_iter().collect();
            if let Some(spare) = spare {
                monitor.space = spare;
                monitor.switch = None;
            }
        }
    }

    pub(crate) fn choose_spaces(&mut self) {
        self.list_spaces();
        let wanted: Vec<(u32, Name)> = self
            .monitors
            .iter()
            .flat_map(|monitor| {
                let name = monitor.name.clone();
                monitor
                    .spaces
                    .iter()
                    .map(move |space| (*space, name.clone()))
            })
            .collect();
        for (number, name) in &wanted {
            if let Some(space) = self.space_mut(*number) {
                space.home.clone_from(name);
            }
        }
        let mut order: Vec<usize> = (0..self.monitors.len()).collect();
        order.sort_by_key(|at| !self.monitors[*at].is_main);
        let is_right = |state: &Self, at: usize| {
            let monitor = &state.monitors[at];
            state
                .space(monitor.space)
                .is_some_and(|space| space.home == monitor.name)
        };
        let mut taken: Vec<u32> = order
            .iter()
            .filter(|at| is_right(self, **at))
            .map(|at| self.monitors[*at].space)
            .collect();
        for at in order {
            if is_right(self, at) {
                continue;
            }
            let monitor = &self.monitors[at];
            let name = monitor.name.clone();
            let before = self
                .shown_before
                .get(&name)
                .copied()
                .filter(|number| self.space(*number).is_some_and(|space| space.home == name));
            let is_free = |number: &u32| {
                !taken.contains(number)
                    && wanted.iter().all(|(known, _)| known != number)
                    && self.space(*number).is_none_or(|space| {
                        space.home == name || self.monitor_named(&space.home).is_none()
                    })
            };
            let number = before
                .or_else(|| {
                    monitor
                        .spaces
                        .iter()
                        .copied()
                        .find(|own| !taken.contains(own))
                })
                .or_else(|| (1..).find(is_free))
                .unwrap_or(1);
            taken.push(number);
            self.make_space(number, &name);
            self.monitors[at].space = number;
        }
        self.list_spaces();
    }

    pub(crate) fn make_space(&mut self, number: u32, home: &Name) {
        if let Some(space) = self.space_mut(number) {
            space.home.clone_from(home);
            return;
        }
        let at = self.spaces.partition_point(|space| space.number < number);
        let space = Space {
            number,
            home: home.clone(),
            tiles: self.tiles_for(number),
        };
        self.spaces.insert(at, space);
    }

    pub(crate) fn home_of(&self, number: u32) -> &Monitor {
        if self.space(number).is_some() {
            return self.monitor_of(number);
        }
        let mut monitors = self.monitors.iter();
        monitors
            .find(|monitor| monitor.spaces.contains(&number))
            .unwrap_or_else(|| self.active_monitor())
    }

    pub(crate) fn open_space(&mut self, number: u32) -> Name {
        let home = self.home_of(number).name.clone();
        if self.space(number).is_none() {
            self.make_space(number, &home);
        }
        home
    }

    pub fn go_to_space(&mut self, number: u32) {
        let number = self.reachable(number);
        let name = self.open_space(number);
        self.make_space(number, &name);
        self.switch_space(&name, number);
        self.arrange();
        let next = self.last_used_in(number);
        self.focus(next);
        self.bring_held(number);
        self.bring_pointer(&name);
    }

    pub(crate) fn newest_in(&self, space: u32) -> Option<&Pane> {
        let mut panes = self.recent.iter().rev().filter_map(|one| self.pane(one));
        panes.find(|pane| pane.space == space)
    }

    pub(crate) fn last_used_in(&self, space: u32) -> Option<Window> {
        self.recent
            .iter()
            .rev()
            .find(|window| {
                self.pane(window)
                    .is_some_and(|pane| pane.space == space && self.is_visible(pane))
            })
            .cloned()
    }

    fn bring_pointer(&mut self, monitor: &Name) {
        if self.active_monitor().name != *monitor
            && let Some(to) = self.monitor_named(monitor).map(Monitor::middle)
        {
            self.warp(to);
        }
    }

    pub(crate) fn bring_pointer_to(&mut self, window: &Window) {
        let Some(pane) = self.pane(window) else {
            return;
        };
        let to = middle(pane.area);
        if self.monitor_of(pane.space).name != self.active_monitor().name {
            self.warp(to);
        }
    }

    pub fn move_to_space(&mut self, window: &Window, number: u32) {
        let number = self.reachable(number);
        self.take_back(window);
        self.open_space(number);
        self.put_in_space(window, number);
        self.go_to_space(number);
        self.focus(Some(window.clone()));
    }

    pub(crate) fn put_in_space(&mut self, window: &Window, number: u32) {
        let Some(pane) = self.pane(window).filter(|pane| pane.space != number) else {
            return;
        };
        let (from, is_fullscreen) = (pane.space, pane.is_fullscreen);
        let is_tiled = pane.is_in_tree();
        let (bounds, gap) = (self.workarea(number), self.gap_in(number));
        let beside = self.last_tiled_in(number).cloned();
        if is_fullscreen {
            self.leave_fullscreen_in(number);
        }
        if let Some(space) = self.space_mut(from) {
            space.tiles.remove(window);
        }
        if is_tiled && let Some(space) = self.space_mut(number) {
            space.tiles.insert(window, beside.as_ref(), bounds, gap);
        }
        if let Some(pane) = self.pane_mut(window) {
            pane.space = number;
            pane.aside = None;
        }
        self.show_on_output(window);
    }

    fn monitor_towards(&self, from: &Name, direction: Direction) -> Option<Name> {
        let areas: Vec<(Name, Area)> = self
            .monitors
            .iter()
            .map(|monitor| (monitor.name.clone(), monitor.area))
            .collect();
        neighbour(&areas, from, direction, &[])
    }

    pub fn focus_towards(&mut self, direction: Direction) {
        let areas: Vec<_> = self
            .front_to_back()
            .map(|pane| (pane.window.clone(), pane.area))
            .collect();
        let is_here = |pane: &Pane| {
            self.monitor_of(pane.space).name == self.active_monitor().name && self.is_visible(pane)
        };
        let from = self
            .focused()
            .filter(|window| self.pane(window).is_some_and(is_here));
        let next = from.and_then(|from| {
            self.tab_towards(from, direction)
                .or_else(|| neighbour(&areas, from, direction, &self.recent))
        });
        if let Some(window) = next {
            self.focus(Some(window.clone()));
            self.bring_pointer_to(&window);
        } else if let Some(name) = self.monitor_towards(&self.active_monitor().name, direction) {
            let space = self.monitor_named(&name).map(|monitor| monitor.space);
            let next = space.and_then(|space| self.last_used_in(space));
            self.focus(next);
            self.bring_pointer(&name);
        }
    }

    pub fn move_towards(&mut self, direction: Direction) {
        let Some(window) = self.focused().cloned() else {
            return;
        };
        let Some(pane) = self.pane(&window) else {
            return;
        };
        let number = pane.space;
        if pane.is_tiled() && !pane.is_fullscreen {
            let areas: Vec<_> = self
                .panes
                .iter()
                .filter(|pane| pane.space == number && pane.is_tiled())
                .map(|pane| (pane.window.clone(), pane.area))
                .collect();
            let beside = self.tab_towards(&window, direction);
            let beside = beside.or_else(|| neighbour(&areas, &window, direction, &self.recent));
            if let Some(other) = beside {
                if let Some(space) = self.space_mut(number) {
                    space.tiles.swap(&window, &other);
                }
                self.arrange();
                return;
            }
        }
        let (area, from) = (pane.area, self.monitor_of(number).name.clone());
        let next = self
            .monitor_towards(&from, direction)
            .and_then(|name| Some(self.monitor_named(&name)?.space));
        if let Some(number) = next {
            self.put_in_space(&window, number);
            self.enter_from(&window, direction, area);
            self.arrange();
            self.focus(Some(window.clone()));
            self.bring_pointer_to(&window);
        }
    }

    pub(crate) fn adopt(&mut self, window: &Window) {
        let Some(pane) = self.pane(window) else {
            return;
        };
        let monitor = self.monitor_at(middle(pane.floating()));
        let (number, loc) = (monitor.space, monitor.area.loc);
        if self.monitor_of(pane.space).name == monitor.name || self.fullscreen_in(number).is_some()
        {
            return;
        }
        self.put_in_space(window, number);
        if let Some(pane) = self.pane_mut(window) {
            pane.stands_on(loc);
        }
    }

    pub(crate) fn tell_x11_main(&mut self) {
        let output = self.main_monitor().output.clone();
        if let Some(xwm) = &mut self.xwm
            && let Err(error) = xwm.set_randr_primary_output(Some(&output))
        {
            eprintln!("zestwm: telling X11 programs the main monitor: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn areas() -> Vec<Area> {
        vec![
            Area::new((0, 0).into(), (1920, 1080).into()),
            Area::new((1920, 0).into(), (2560, 1440).into()),
        ]
    }

    #[test]
    fn the_pointer_stays_on_the_monitors() {
        let keep = |to: (f64, f64)| {
            let at = keep_inside(&areas(), to.into());
            (at.x, at.y)
        };
        assert_eq!(keep((1930.0, 510.0)), (1930.0, 510.0));
        assert_eq!(keep((-5.0, 90.0)), (0.0, 90.0));
        assert_eq!(keep((100.0, 1200.0)), (100.0, 1080.0 - EDGE));
        assert_eq!(keep((1900.0, 1400.0)), (1920.0, 1400.0));
        assert_eq!(keep((9000.0, 9.0)), (4480.0 - EDGE, 9.0));
        assert_eq!(keep((-9000.0, 9.0)), (0.0, 9.0));
    }
}
