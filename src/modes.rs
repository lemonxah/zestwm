use crate::config::Config;
use crate::layouts::{Layout, Tiles, Way};
use crate::monitors::middle;
use crate::state::State;
use crate::tree::{Area, Direction, neighbour};
use crate::windows::{Drag, Pane, cascaded, centred};
use smithay::desktop::Window;
use smithay::utils::{Logical, Point, SERIAL_COUNTER, Size};
use smithay::wayland::shell::xdg::ShellClient;

pub(crate) const PART: (i32, i32) = (2, 3);
const STEP: i32 = 12;
const ANSWERS: u8 = 3;

impl Config {
    fn tiles_for<T>(&self, number: u32) -> Tiles<T> {
        let usual = &self.layout;
        let own = self.workspaces.get(&number.to_string());
        let layout = own.and_then(|name| Layout::named(name));
        let way = own.and_then(|name| Way::named(name));
        let way = way.or(layout.map(|_| Way::Tiled));
        Tiles::new(way.unwrap_or(usual.mode), layout.unwrap_or(usual.tiles))
    }
}

impl State {
    pub(crate) fn tiles_for(&self, number: u32) -> Tiles<Window> {
        self.config.tiles_for(number)
    }

    pub(crate) fn way_of(&self, number: u32) -> Way {
        self.space(number)
            .map_or_else(|| self.tiles_for(number).way, |space| space.tiles.way)
    }

    pub(crate) fn follow_layouts(&mut self, before: &Config) {
        let changed: Vec<(u32, Way, Layout)> = self
            .spaces
            .iter()
            .filter_map(|space| {
                let (old, new) = (
                    before.tiles_for::<u64>(space.number),
                    self.config.tiles_for::<u64>(space.number),
                );
                (old != new).then_some((space.number, new.way, new.layout))
            })
            .collect();
        for (number, way, layout) in changed {
            if let Some(space) = self.space_mut(number) {
                space.tiles.change_layout(layout);
            }
            self.set_way(number, way);
        }
    }

    pub(crate) fn set_way(&mut self, number: u32, way: Way) {
        let before = self.way_of(number);
        if before == way {
            return;
        }
        let screen = self.monitor_of(number).area;
        let shown = self.focused().and_then(|window| self.pane(window));
        let shown = shown.filter(|pane| pane.space == number && pane.is_in_tree());
        let shown = shown
            .map(|pane| pane.window.clone())
            .or_else(|| self.last_tiled_in(number).cloned());
        let has_places = before == Way::Tiled
            && self
                .space(number)
                .is_some_and(|space| space.tiles.layout != Layout::Scroll);
        if way == Way::Stacked && has_places {
            let is_new = |pane: &&mut Pane| {
                pane.space == number && pane.is_in_tree() && pane.floating().is_empty()
            };
            for pane in self.panes.iter_mut().filter(is_new) {
                pane.floats_at(pane.area);
                pane.stands_on(screen.loc);
            }
        }
        if let Some(space) = self.space_mut(number) {
            space.tiles.way = way;
            if let Some(shown) = &shown {
                space.tiles.follow(shown);
            }
        }
        self.arrange();
    }

    pub(crate) fn turn_way(&mut self, way: Way) {
        let number = self.active_monitor().space;
        let next = if self.way_of(number) == way {
            Way::Tiled
        } else {
            way
        };
        self.set_way(number, next);
    }

    pub(crate) fn set_layout(&mut self, number: u32, layout: Layout) {
        if let Some(space) = self.space_mut(number) {
            space.tiles.change_layout(layout);
        }
        self.set_way(number, Way::Tiled);
        let shown = self.last_tiled_in(number).cloned();
        if let Some(space) = self.space_mut(number)
            && let Some(shown) = &shown
        {
            space.tiles.follow(shown);
        }
        self.arrange();
    }

    pub(crate) fn next_layout(&mut self, by: isize) {
        let number = self.active_monitor().space;
        if let Some(space) = self.space(number) {
            let next = space.tiles.layout.beside(by);
            self.set_layout(number, next);
        }
    }

    pub(crate) fn place_in_stack(
        &self,
        size: Size<i32, Logical>,
        number: u32,
        bounds: Area,
    ) -> Area {
        let taken: Vec<Area> = self
            .panes
            .iter()
            .filter(|pane| pane.space == number && !pane.is_tiled() && !pane.is_fullscreen)
            .map(Pane::floating)
            .collect();
        let step = self.look.bars.height + STEP;
        cascaded(centred(size, bounds, bounds), &taken, bounds, step)
    }

    pub(crate) fn place_new_in_stacks(&mut self) {
        for at in 0..self.panes.len() {
            let pane = &self.panes[at];
            let number = pane.space;
            if !pane.is_in_tree()
                || !pane.floating().is_empty()
                || self.way_of(number) != Way::Stacked
            {
                continue;
            }
            let monitor = self.monitor_of(number);
            let (screen, bounds) = (monitor.area, self.workarea(number));
            let (part, whole) = PART;
            let size = (bounds.size.w * part / whole, bounds.size.h * part / whole);
            let area = self.place_in_stack(size.into(), number, bounds);
            let pane = &mut self.panes[at];
            pane.is_stacked = true;
            pane.floats_at(area);
            pane.stands_on(screen.loc);
        }
    }

    pub(crate) fn maximise(&mut self, window: &Window, wanted: Option<bool>) {
        let Some(pane) = self.pane_mut(window) else {
            return;
        };
        let is_large = wanted.unwrap_or(!pane.is_large);
        if pane.is_stacked && !pane.is_fullscreen && pane.is_large != is_large {
            pane.is_large = is_large;
            self.arrange();
        } else if let Some(toplevel) = window.toplevel()
            && toplevel.is_initial_configure_sent()
        {
            toplevel.send_configure();
        }
    }

    pub(crate) fn minimise(&mut self, window: &Window) {
        let Some(pane) = self.pane(window) else {
            return;
        };
        if pane.is_stacked {
            self.put_aside(window);
        } else {
            self.tell_it_is_shown(window);
        }
    }

    pub(crate) fn tell_it_is_shown(&mut self, window: &Window) {
        let toplevel = window.toplevel();
        if let Some(toplevel) = toplevel.filter(|own| own.is_initial_configure_sent()) {
            self.shown_again.retain(|(known, _)| known != window);
            self.shown_again.push((window.clone(), ANSWERS));
            let _ = toplevel.client().send_ping(SERIAL_COUNTER.next_serial());
        }
    }

    pub(crate) fn hear_answer(&mut self, client: &ShellClient) {
        let mut waits = false;
        let mut ready = Vec::new();
        self.shown_again.retain_mut(|(window, answers)| {
            let toplevel = window.toplevel().filter(|own| own.alive());
            let Some(toplevel) = toplevel else {
                return false;
            };
            if toplevel.client() != *client {
                return true;
            }
            *answers -= 1;
            if *answers == 0 {
                ready.push(window.clone());
            } else {
                waits = true;
            }
            *answers > 0
        });
        if waits {
            let _ = client.send_ping(SERIAL_COUNTER.next_serial());
        }
        for window in ready {
            let is_open = self.pane(&window).is_some_and(|pane| !pane.is_hidden());
            let has_focus = self.focused() == Some(&window);
            if let Some(toplevel) = window.toplevel().filter(|_| is_open) {
                window.set_activated(true);
                toplevel.send_configure();
                window.set_activated(has_focus);
                toplevel.send_pending_configure();
            }
        }
    }

    pub(crate) fn pull_down(&mut self, window: &Window, at: Point<f64, Logical>) {
        let Some(pane) = self.pane_mut(window) else {
            return;
        };
        let (large, mut own) = (pane.area.to_f64(), pane.floating().to_f64());
        let part = ((at.x - large.loc.x) / large.size.w.max(1.0)).clamp(0.0, 1.0);
        own.loc = (at.x - part * own.size.w, large.loc.y).into();
        let area = own.to_i32_round();
        pane.is_large = false;
        pane.floats_at(area);
        if let Some(drag) = &mut self.drag {
            drag.area = area;
            drag.start.x = at.x;
        }
    }

    pub(crate) fn drop_on_a_bar(&mut self, drag: &Drag) -> bool {
        if drag.edges.is_some() {
            return false;
        }
        let at = self.pointer_at;
        let monitor = self.monitor_at(at);
        let Some(target) = self.front_to_back().find(|pane| {
            pane.window != drag.window
                && pane.area.to_f64().contains(at)
                && self.reaches(pane, monitor)
        }) else {
            return false;
        };
        let is_on_bar = target
            .bar_area()
            .is_some_and(|bar| bar.to_f64().contains(at));
        let is_tabbed = self.way_of(target.space) == Way::Tabbed && target.is_tiled();
        let has_moved = (at.x - drag.start.x).hypot(at.y - drag.start.y) >= f64::from(STEP);
        if !is_on_bar || is_tabbed || !has_moved || !self.can_join(&drag.window) {
            return false;
        }
        let target = target.window.clone();
        self.join(&target, &drag.window);
        true
    }

    fn can_join(&self, window: &Window) -> bool {
        self.pane(window)
            .is_some_and(|pane| !pane.is_fullscreen && !pane.is_hidden())
    }

    pub(crate) fn join_towards(&mut self, direction: Direction) {
        let Some(window) = self.focused().cloned() else {
            return;
        };
        let Some(own) = self.pane(&window).filter(|_| self.can_join(&window)) else {
            return;
        };
        let space = own.space;
        if self.way_of(space) == Way::Tabbed {
            return;
        }
        let is_here = |pane: &&Pane| pane.space == space && !pane.is_fullscreen;
        let areas: Vec<(Window, Area)> = self
            .panes
            .iter()
            .filter(is_here)
            .map(|pane| (pane.window.clone(), pane.area))
            .collect();
        if let Some(target) = neighbour(&areas, &window, direction, &self.recent) {
            self.join(&target, &window);
        }
    }

    pub(crate) fn tab_towards(&self, window: &Window, direction: Direction) -> Option<Window> {
        let by = match direction {
            Direction::Left => -1,
            Direction::Right => 1,
            Direction::Up | Direction::Down => return None,
        };
        let pane = self.pane(window).filter(|pane| pane.is_tiled())?;
        let space = self.space(pane.space)?;
        let is_tabbed = space.tiles.way == Way::Tabbed && !pane.is_fullscreen;
        is_tabbed.then(|| space.tiles.beside(window, by)).flatten()
    }

    pub(crate) fn enter_from(&mut self, window: &Window, direction: Direction, from: Area) {
        let Some(pane) = self.pane(window).filter(|pane| pane.is_in_tree()) else {
            return;
        };
        let number = pane.space;
        let (bounds, gap) = (self.workarea(number), self.gap_in(number));
        if let Some(space) = self.space_mut(number) {
            let from = middle(from).to_i32_round();
            space.tiles.enter(window, direction, from, bounds, gap);
        }
    }
}
