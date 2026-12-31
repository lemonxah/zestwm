use crate::looks::{Pace, Spot};
use crate::motion::Moving;
use crate::state::State;
use crate::windows::Pane;
use smithay::desktop::Window;
use smithay::utils::{Logical, Point};
use std::time::Duration;

const LENGTH: Duration = Duration::from_millis(480);
const SPARE: f64 = 12.0;

type Way = Point<f64, Logical>;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Dodge {
    over: u64,
    by: Way,
    from: Way,
    part: Moving<f64>,
}

fn eased(part: f64) -> f64 {
    let part = part.clamp(0.0, 1.0);
    part * part * (3.0 - 2.0 * part)
}

fn way_out(own: Spot, raised: Spot) -> Option<Way> {
    if !own.overlaps(raised) {
        return None;
    }
    let (own_end, end) = (
        own.loc + own.size.to_point(),
        raised.loc + raised.size.to_point(),
    );
    let all = [
        Point::from((raised.loc.x - own_end.x - SPARE, 0.0)),
        Point::from((end.x - own.loc.x + SPARE, 0.0)),
        Point::from((0.0, raised.loc.y - own_end.y - SPARE)),
        Point::from((0.0, end.y - own.loc.y + SPARE)),
    ];
    let long = |way: &Way| way.x.abs() + way.y.abs();
    all.into_iter()
        .min_by(|one, other| long(one).total_cmp(&long(other)))
}

impl Dodge {
    fn new(over: u64, by: Way, from: Way, now: Duration, pace: Pace) -> Self {
        Self {
            over,
            by,
            from,
            part: pace.steady(now, LENGTH),
        }
    }

    pub fn is_moving(&self, now: Duration) -> bool {
        self.part.is_moving(now)
    }

    pub fn at(&self, now: Duration) -> Way {
        let part = if self.is_moving(now) {
            2.0 * self.part.at(now)
        } else {
            2.0
        };
        let out = if part < 1.0 {
            eased(part)
        } else {
            eased(2.0 - part)
        };
        self.by.upscale(out) + self.from.upscale(1.0 - eased(part))
    }

    fn is_above(&self, now: Duration) -> bool {
        self.is_moving(now) && self.part.at(now) < 0.5
    }
}

fn in_order(all: &[(u64, Option<u64>)]) -> Vec<usize> {
    let mut order: Vec<usize> = Vec::with_capacity(all.len());
    for (at, (_, over)) in all.iter().enumerate() {
        if over.is_none() {
            order.push(at);
        }
    }
    for (at, (_, over)) in all.iter().enumerate() {
        let Some(over) = over else {
            continue;
        };
        let place = order.iter().position(|known| all[*known].0 == *over);
        let place = place.map_or(at.min(order.len()), |place| {
            let mut next = place + 1;
            while order
                .get(next)
                .is_some_and(|known| all[*known].1 == Some(*over))
            {
                next += 1;
            }
            next
        });
        order.insert(place, at);
    }
    order
}

impl State {
    pub(crate) fn dodge(&mut self, window: &Window) {
        let now = self.now();
        let pace = Pace::of(&self.config.animations);
        if !self.config.animations.dodge || !self.config.animations.enabled {
            return;
        }
        let Some(at) = self.panes.iter().position(|pane| pane.window == *window) else {
            return;
        };
        let pane = &self.panes[at];
        let (id, space) = (pane.id, pane.space);
        let is_switching = self.monitor_of(space).switch.is_some();
        if !pane.is_stacked || pane.is_new() || !self.is_visible(pane) || is_switching {
            return;
        }
        let place = |pane: &Pane| {
            let mut place = pane.look.place.end();
            place.loc += self.carried(pane).unwrap_or_default().to_f64();
            place
        };
        let raised = place(pane);
        let covering: Vec<(usize, Way)> = self
            .panes
            .iter()
            .enumerate()
            .skip(at + 1)
            .filter(|(_, other)| {
                other.space == space
                    && !other.is_tiled()
                    && !other.is_fullscreen
                    && !other.is_new()
                    && self.is_visible(other)
            })
            .filter_map(|(at, other)| Some((at, way_out(place(other), raised)?)))
            .collect();
        if let Some(known) = &mut self.panes[at].look.dodge {
            let from = known.at(now);
            *known = Dodge::new(id, Point::default(), from, now, pace);
        }
        for (at, by) in covering {
            let look = &mut self.panes[at].look;
            let from = look.dodged(now);
            look.dodge = Some(Dodge::new(id, by, from, now, pace));
        }
    }

    pub(crate) fn drawn_order(&self) -> Vec<&Pane> {
        let now = self.moment;
        let all: Vec<(u64, Option<u64>)> = self
            .panes
            .iter()
            .map(|pane| {
                let dodge = pane.look.dodge.as_ref();
                let over = dodge.filter(|own| own.over != pane.id && own.is_above(now));
                (pane.id, over.map(|own| own.over))
            })
            .collect();
        let order = in_order(&all).into_iter();
        order.map(|at| &self.panes[at]).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Animations;

    fn spot(x: f64, y: f64, width: f64, height: f64) -> Spot {
        Spot::new((x, y).into(), (width, height).into())
    }

    fn dodge(by: Way, from: Way, speed: i32) -> Dodge {
        let animations = Animations {
            speed,
            ..Animations::default()
        };
        Dodge::new(1, by, from, Duration::ZERO, Pace::of(&animations))
    }

    #[test]
    fn the_shortest_way_out_leaves_the_window_free() {
        let raised = spot(100.0, 100.0, 400.0, 300.0);
        for (own, is_across) in [
            (spot(420.0, 120.0, 400.0, 300.0), true),
            (spot(-250.0, 90.0, 400.0, 300.0), true),
            (spot(120.0, 380.0, 400.0, 300.0), false),
            (spot(90.0, -150.0, 400.0, 300.0), false),
        ] {
            let by = way_out(own, raised).unwrap();
            let moved = Spot::new(own.loc + by, own.size);
            assert!(!moved.overlaps(raised), "{own:?}");
            assert_eq!(by.x.abs() > 0.0, is_across, "{own:?}");
            assert!(by.x.abs() + by.y.abs() < 130.0, "{by:?}");
        }
        assert_eq!(way_out(spot(600.0, 100.0, 50.0, 50.0), raised), None);
    }

    #[test]
    fn a_window_goes_out_and_back_and_is_behind_from_the_middle_on() {
        let by = Point::from((-200.0, 0.0));
        let own = dodge(by, Point::default(), 100);
        let at = |part: f64| own.at(LENGTH.mul_f64(part));
        assert_eq!(at(0.0), Point::default());
        assert!((at(0.5).x + 200.0).abs() < 0.1);
        assert!(at(0.25).x > -101.0 && at(0.25).x < -99.0);
        assert!((at(0.75).x - at(0.25).x).abs() < 0.1);
        assert_eq!(at(1.0), Point::default());
        assert!(own.is_above(LENGTH.mul_f64(0.49)));
        assert!(!own.is_above(LENGTH.mul_f64(0.51)));
        assert!(!own.is_moving(LENGTH));
        assert!(!dodge(by, Point::default(), 200).is_moving(LENGTH / 2));
    }

    #[test]
    fn a_new_dodge_starts_where_the_window_is() {
        let from = Point::from((-80.0, 0.0));
        let own = dodge((0.0, 150.0).into(), from, 100);
        assert_eq!(own.at(Duration::ZERO), from);
        assert!((own.at(LENGTH / 2) - Point::from((0.0, 150.0))).x.abs() < 0.1);
        assert_eq!(own.at(LENGTH), Point::default());
    }

    #[test]
    fn dodging_windows_are_above_the_raised_one_in_their_old_order() {
        let still = [(1, None), (2, None), (3, None)];
        assert_eq!(in_order(&still), [0, 1, 2]);
        let raised = [(2, Some(1)), (3, Some(1)), (4, None), (1, None)];
        assert_eq!(in_order(&raised), [2, 3, 0, 1]);
        let twice = [(2, Some(1)), (1, Some(3)), (3, None)];
        assert_eq!(in_order(&twice).len(), 3);
        let gone = [(2, Some(9)), (3, None)];
        assert_eq!(in_order(&gone), [0, 1]);
    }
}
