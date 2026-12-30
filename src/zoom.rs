use crate::binds::is_main_held;
use crate::looks::Pace;
use crate::monitors::Monitor;
use crate::state::State;
use smithay::utils::{Logical, Physical, Point, Rectangle, Size};

const STEP: f64 = 1.25;
const MOST: f64 = 16.0;
const NEARLY_ONE: f64 = 1.01;
const PACE: u32 = 160;

pub(crate) type View = Rectangle<f64, Physical>;

fn view(size: Size<i32, Physical>, at: Point<f64, Logical>, scale: f64, zoom: f64) -> Option<View> {
    if zoom <= 1.0 {
        return None;
    }
    let size = size.to_f64();
    let shown = size.downscale(zoom);
    let along = |at: f64, whole: f64, shown: f64| {
        (at * scale * (1.0 - 1.0 / zoom)).clamp(0.0, whole - shown)
    };
    let start = (along(at.x, size.w, shown.w), along(at.y, size.h, shown.h));
    Some(View::new(start.into(), shown))
}

fn stepped(zoom: f64, steps: f64) -> f64 {
    let zoom = (zoom * STEP.powf(steps)).clamp(1.0, MOST);
    if zoom < NEARLY_ONE { 1.0 } else { zoom }
}

impl State {
    pub(crate) fn view_on(&self, monitor: &Monitor) -> Option<View> {
        let at = monitor.pointer_at - monitor.area.loc.to_f64();
        let zoom = monitor.zoom.at(self.moment);
        view(monitor.shown_size(), at, monitor.scale(), zoom)
    }

    pub(crate) fn zoom_by(&mut self, steps: f64) {
        let zoom = self.monitor_at(self.pointer_at).zoom.end();
        self.zoom_to(stepped(zoom, steps));
    }

    pub(crate) fn zoom_to(&mut self, zoom: f64) {
        let name = self.monitor_at(self.pointer_at).name.clone();
        let (pace, now) = (Pace::of(&self.config.animations), self.now());
        if let Some(monitor) = self.monitor_mut(&name) {
            let from = monitor.zoom.at(now);
            monitor.zoom = pace.start(from, zoom.clamp(1.0, MOST), now, PACE);
            monitor.redraw = true;
        }
    }

    pub(crate) fn leave_zoom(&mut self) {
        let (pace, now) = (Pace::of(&self.config.animations), self.now());
        for monitor in &mut self.monitors {
            let from = monitor.zoom.at(now);
            if from > 1.0 {
                monitor.zoom = pace.start(from, 1.0, now, PACE);
                monitor.redraw = true;
            }
        }
    }

    pub(crate) fn zooms_with_wheel(&mut self, steps: f64) -> bool {
        let held = self.keyboard.modifier_state();
        let is_nested = self.nested.is_some();
        let holds_only_main = is_main_held(&held, is_nested) && !held.ctrl && !held.shift;
        if steps.abs() < f64::EPSILON || !self.config.pointer.zoom_wheel || !holds_only_main {
            return false;
        }
        self.zoom_by(-steps);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_point_below_the_pointer_stays_there() {
        let size: Size<i32, Physical> = (2560, 1440).into();
        for scale in [1.0, 1.25, 2.0] {
            for zoom in [1.1, 2.0, 7.5] {
                for (x, y) in [(0.0, 0.0), (300.0, 200.5), (2560.0 / scale, 1440.0 / scale)] {
                    let view = view(size, (x, y).into(), scale, zoom).unwrap();
                    let shown = |at: f64, start: f64| (at * scale - start) * zoom / scale;
                    assert!((shown(x, view.loc.x) - x).abs() < 1e-6);
                    assert!((shown(y, view.loc.y) - y).abs() < 1e-6);
                    assert!(view.loc.x >= 0.0 && view.loc.x + view.size.w <= 2560.0 + 1e-6);
                    assert!(view.loc.y >= 0.0 && view.loc.y + view.size.h <= 1440.0 + 1e-6);
                }
            }
        }
    }

    #[test]
    fn a_pointer_on_another_screen_leaves_the_view_at_the_edge() {
        let view = view((1000, 500).into(), (-400.0, 9000.0).into(), 1.0, 2.0).unwrap();
        assert_eq!(view, View::new((0.0, 250.0).into(), (500.0, 250.0).into()));
        assert!(super::view((1000, 500).into(), (0.0, 0.0).into(), 1.0, 1.0).is_none());
    }

    #[test]
    fn steps_in_and_out_end_at_the_usual_size() {
        let mut zoom = 1.0;
        for _ in 0..5 {
            zoom = stepped(zoom, 1.0);
        }
        assert!(zoom > 3.0);
        for _ in 0..5 {
            zoom = stepped(zoom, -1.0);
        }
        assert_eq!(zoom.to_bits(), 1.0_f64.to_bits());
        assert_eq!(stepped(15.0, 9.0).to_bits(), MOST.to_bits());
    }
}
