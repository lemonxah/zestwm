use crate::layouts::Way;
use crate::modes::PART;
use crate::state::State;
use crate::tree::Area;
use crate::windows::{Drag, Pane};
use smithay::desktop::Window;
use smithay::utils::{Logical, Point, Size};

fn kept(offset: f64, whole: i32, own: i32) -> f64 {
    let (whole, own) = (f64::from(whole.max(1)), f64::from(own));
    if offset <= own {
        offset
    } else {
        offset / whole * own
    }
}

fn held_at(at: Point<f64, Logical>, drag: &Drag, size: Size<i32, Logical>) -> Area {
    let (by, before) = (drag.start - drag.area.loc.to_f64(), drag.area.size);
    let own = (kept(by.x, before.w, size.w), kept(by.y, before.h, size.h));
    Area::new((at - Point::from(own)).to_i32_round(), size)
}

fn size_in_stack(known: Size<i32, Logical>, held: Area, bounds: Area) -> Size<i32, Logical> {
    if !known.is_empty() {
        return known;
    }
    let (part, whole) = PART;
    let most = |length: i32, room: i32| length.min(room * part / whole);
    let size = (
        most(held.size.w, bounds.size.w),
        most(held.size.h, bounds.size.h),
    );
    size.into()
}

impl State {
    pub(crate) fn can_go_along(&self, window: &Window) -> bool {
        self.pane(window).is_some_and(|pane| {
            let middle = pane.floating().to_f64();
            let middle = middle.loc + middle.size.downscale(2.0).to_point();
            let to = self.monitor_at(middle).space;
            !pane.is_in_tree() || self.way_of(to) == Way::Stacked
        })
    }

    fn free_in(&mut self, drag: &Drag, to: u32, at: Point<f64, Logical>) {
        let (screen, bounds) = (self.monitor_of(to).area, self.workarea(to));
        self.put_in_space(&drag.window, to);
        if let Some(pane) = self.pane_mut(&drag.window) {
            let size = size_in_stack(pane.floating().size, drag.area, bounds);
            let mut area = held_at(at, drag, size);
            area.loc.y = area.loc.y.max(bounds.loc.y);
            pane.floats_at(area);
            pane.stands_on(screen.loc);
            pane.is_large = false;
        }
    }

    fn tile_under(&self, at: Point<f64, Logical>, space: u32, held: &Window) -> Option<Window> {
        if self.panel_above(self.monitor_at(at), at).is_some() {
            return None;
        }
        let is_target = |pane: &&Pane| {
            pane.window != *held
                && pane.space == space
                && pane.is_tiled()
                && !pane.is_fullscreen
                && pane.area.to_f64().contains(at)
        };
        let target = self.front_to_back().find(is_target);
        target.map(|pane| pane.window.clone())
    }

    fn keep_bar_in_reach(&mut self, window: &Window) {
        let Some(pane) = self.pane(window).filter(|pane| pane.is_stacked) else {
            return;
        };
        let Some(bar) = pane.bar_area() else {
            return;
        };
        let top = self.workarea(pane.space).loc.y;
        let mut monitors = self.monitors.iter();
        let is_seen = monitors.any(|monitor| self.workarea(monitor.space).overlaps(bar));
        if is_seen || pane.fills_the_screen() || bar.loc.y >= top {
            return;
        }
        if let Some(pane) = self.pane_mut(window) {
            let mut area = pane.floating();
            area.loc.y = top;
            pane.floats_at(area);
        }
        self.arrange();
    }

    pub(crate) fn drop_window(&mut self, drag: &Drag) {
        if drag.edges.is_some() {
            self.arrange();
            return;
        }
        if self.drop_on_a_bar(drag) {
            return;
        }
        self.keep_bar_in_reach(&drag.window);
        let own = self.pane(&drag.window);
        let Some(pane) = own.filter(|pane| pane.is_in_tree() && !pane.is_fullscreen) else {
            return;
        };
        let (from, was_free) = (pane.space, pane.is_stacked);
        let by = drag.carries(pane).unwrap_or_default();
        let at = self.pointer_at;
        let to = self.monitor_at(at).space;
        let to = if self.fullscreen_in(to).is_some() {
            from
        } else {
            to
        };
        let goes_free = self.way_of(to) == Way::Stacked;
        if was_free && goes_free {
            return;
        }
        let now = self.now();
        if let Some(pane) = self.pane_mut(&drag.window) {
            pane.look.land(by, now);
        }
        if goes_free {
            self.free_in(drag, to, at);
        } else {
            self.tile_in(drag, (from, to), at, was_free);
        }
        self.arrange();
        self.focus(Some(drag.window.clone()));
    }

    fn tile_in(
        &mut self,
        drag: &Drag,
        (from, to): (u32, u32),
        at: Point<f64, Logical>,
        was_free: bool,
    ) {
        let target = self.tile_under(at, to, &drag.window);
        let screen = self.monitor_of(to).area;
        let (bounds, gap) = (self.workarea(to), self.gap_in(to));
        if to != from {
            self.put_in_space(&drag.window, to);
        }
        if let Some(pane) = self.pane_mut(&drag.window).filter(|_| was_free) {
            pane.stands_on(screen.loc);
            pane.is_large = false;
        }
        if let Some(target) = target
            && let Some(space) = self.space_mut(to)
        {
            if to != from {
                space.tiles.remove(&drag.window);
            }
            let at = at.to_i32_round();
            space.tiles.drop_on(&drag.window, &target, at, bounds, gap);
        }
    }

    pub(crate) fn bring_held(&mut self, number: u32) {
        let at = self.pointer_at;
        let is_here = self.monitor_at(at).space == number && self.fullscreen_in(number).is_none();
        let drag = self.drag.clone();
        let Some(drag) = drag.filter(|drag| is_here && drag.edges.is_none()) else {
            return;
        };
        let is_elsewhere = |pane: &&Pane| pane.space != number && !pane.is_hidden();
        let Some(pane) = self.pane(&drag.window).filter(is_elsewhere) else {
            return;
        };
        if pane.is_tiled() && self.way_of(number) == Way::Stacked {
            self.free_in(&drag, number, at);
        } else {
            self.put_in_space(&drag.window, number);
        }
        self.arrange();
        let held = self.pane(&drag.window).map(|pane| {
            if pane.is_tiled() || pane.fills_the_screen() {
                held_at(at, &drag, pane.area.size)
            } else {
                pane.floating()
            }
        });
        if let (Some(area), Some(own)) = (held, &mut self.drag) {
            own.area = area;
            own.start = at;
            own.moved = Point::default();
        }
        self.focus(Some(drag.window));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pointer_stays_on_the_window_it_holds() {
        assert_eq!(kept(300.0, 900, 400), 300.0);
        assert_eq!(kept(675.0, 900, 400), 300.0);
        assert_eq!(kept(900.0, 900, 400), 400.0);
    }

    #[test]
    fn a_tile_gets_smaller_than_the_screen_in_a_stack() {
        let bounds = Area::new((1000, 0).into(), (1000, 700).into());
        let held = Area::new((0, 0).into(), (1000, 700).into());
        let (part, whole) = PART;
        let size = size_in_stack(Size::default(), held, bounds);
        assert_eq!((size.w, size.h), (1000 * part / whole, 700 * part / whole));
        let known = size_in_stack((420, 300).into(), held, bounds);
        assert_eq!((known.w, known.h), (420, 300));
    }
}
