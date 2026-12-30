use crate::layouts::Way;
use crate::state::State;
use crate::tree::Area;
use crate::windows::{Mode, Pane, centred};
use smithay::desktop::Window;

pub(crate) const HIDDEN: u32 = 0;

impl Pane {
    pub(crate) fn is_hidden(&self) -> bool {
        self.space == HIDDEN
    }

    pub(crate) fn is_aside(&self) -> bool {
        self.aside.is_some() && self.is_hidden()
    }
}

impl State {
    pub fn put_aside(&mut self, window: &Window) {
        self.leave_tabs(window);
        let Some(pane) = self.pane(window).filter(|pane| !pane.is_hidden()) else {
            return;
        };
        let number = pane.space;
        let had_focus = self.focused() == Some(window);
        let monitor = self.monitor_of(number);
        let (screen, bounds) = (monitor.area, self.workarea(number));
        self.leave_window(window);
        if let Some(space) = self.space_mut(number) {
            space.tiles.remove(window);
        }
        self.asides += 1;
        let order = self.asides;
        if let Some(pane) = self.pane_mut(window) {
            pane.is_fullscreen = false;
            pane.tiles_again = pane.is_stacked && pane.is_in_tree();
            pane.float_in(bounds, screen);
            pane.aside = Some(order);
            pane.came_from = number;
            pane.space = HIDDEN;
        }
        self.arrange();
        if had_focus {
            let next = self.last_used_in(number);
            self.focus(next);
        }
    }

    pub(crate) fn take_back(&mut self, window: &Window) {
        let Some(pane) = self.pane(window).filter(|pane| pane.is_hidden()) else {
            return;
        };
        if !pane.is_aside() {
            self.turn_to_tab(window);
            return;
        }
        let before = pane.came_from;
        let goes_back =
            before != HIDDEN && (pane.tiles_again || self.way_of(before) == Way::Stacked);
        if goes_back {
            self.bring_to(window, before, true);
        } else {
            self.bring_to(window, self.active_monitor().space, false);
        }
    }

    fn bring_to(&mut self, window: &Window, number: u32, goes_back: bool) {
        self.open_space(number);
        let screen = self.monitor_of(number).area;
        let (bounds, gap) = (self.workarea(number), self.gap_in(number));
        let beside = self.last_tiled_in(number).cloned();
        let mut tiles_again = false;
        if let Some(pane) = self.pane_mut(window) {
            pane.space = number;
            pane.look.opens_again();
            tiles_again = std::mem::take(&mut pane.tiles_again);
            if tiles_again {
                pane.mode = Mode::Tiled;
                pane.aside = None;
            } else if goes_back {
                pane.aside = None;
            } else {
                pane.put_in_the_middle_of(screen);
            }
        }
        if let Some(space) = self.space_mut(number).filter(|_| tiles_again) {
            space.tiles.insert(window, beside.as_ref(), bounds, gap);
        }
        self.show_on_output(window);
        self.arrange();
    }

    pub fn turn_aside(&mut self) {
        let is_kept = |pane: &&Pane| pane.aside.is_some();
        let space = self.active_monitor().space;
        let focused = self.focused().and_then(|window| self.pane(window));
        if let Some(pane) = focused.filter(is_kept).filter(|pane| pane.space == space) {
            let window = pane.window.clone();
            self.put_aside(&window);
            return;
        }
        let kept = self.panes.iter().filter(is_kept);
        let here = kept.clone().find(|pane| pane.space == space);
        let hidden = kept.filter(|pane| pane.is_hidden());
        let next = here.or_else(|| hidden.min_by_key(|pane| pane.aside));
        if let Some((window, is_hidden)) = next.map(|pane| (pane.window.clone(), pane.is_hidden()))
        {
            if is_hidden {
                self.bring_to(&window, space, false);
            }
            self.show(&window);
        }
    }
}

impl Pane {
    pub(crate) fn put_in_the_middle_of(&mut self, screen: Area) {
        let size = self.floating().size;
        self.floats_at(centred(size, screen, screen));
        self.stands_on(screen.loc);
        self.mode = Mode::Floating;
    }
}
