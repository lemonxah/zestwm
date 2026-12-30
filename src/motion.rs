use serde::Deserialize;
use smithay::utils::{Logical, Rectangle};
use std::time::Duration;

const STEPS: u32 = 24;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Curve {
    #[default]
    Smooth,
    Gentle,
    Overshoot,
    Linear,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Easing(pub [f64; 4]);

pub trait Mix: Clone + PartialEq {
    #[must_use]
    fn mix(self, to: Self, part: f64) -> Self;
}

#[derive(Clone, Copy, Debug)]
pub struct Moving<T> {
    from: T,
    to: T,
    start: Duration,
    length: Duration,
    curve: Easing,
}

impl Curve {
    pub const ALL: [Self; 4] = [Self::Smooth, Self::Gentle, Self::Overshoot, Self::Linear];

    pub fn name(self) -> &'static str {
        match self {
            Self::Smooth => "smooth",
            Self::Gentle => "gentle",
            Self::Overshoot => "overshoot",
            Self::Linear => "linear",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Smooth => "Fast, then slow",
            Self::Gentle => "Slow at the end",
            Self::Overshoot => "A little too far and back",
            Self::Linear => "Always the same speed",
        }
    }

    fn points(self) -> [f64; 4] {
        match self {
            Self::Smooth => [0.16, 1.0, 0.3, 1.0],
            Self::Gentle => [0.0, 0.75, 0.15, 1.0],
            Self::Overshoot => [0.05, 0.9, 0.1, 1.1],
            Self::Linear => [0.0, 0.0, 1.0, 1.0],
        }
    }
}

impl From<Curve> for Easing {
    fn from(curve: Curve) -> Self {
        Self(curve.points())
    }
}

impl Easing {
    pub const LINEAR: Self = Self([0.0, 0.0, 1.0, 1.0]);

    pub fn at(self, part: f64) -> f64 {
        if self == Self::LINEAR {
            return part.clamp(0.0, 1.0);
        }
        if part <= 0.0 {
            return 0.0;
        }
        if part >= 1.0 {
            return 1.0;
        }
        let Self([x1, y1, x2, y2]) = self;
        let along = |one: f64, two: f64, at: f64| {
            let rest = 1.0 - at;
            3.0 * rest * rest * at * one + 3.0 * rest * at * at * two + at * at * at
        };
        let (mut low, mut high) = (0.0, 1.0);
        for _ in 0..STEPS {
            let middle = f64::midpoint(low, high);
            if along(x1, x2, middle) < part {
                low = middle;
            } else {
                high = middle;
            }
        }
        along(y1, y2, f64::midpoint(low, high))
    }
}

impl Mix for f64 {
    fn mix(self, to: Self, part: f64) -> Self {
        self + (to - self) * part
    }
}

impl Mix for [f32; 4] {
    #[allow(clippy::cast_possible_truncation)]
    fn mix(self, to: Self, part: f64) -> Self {
        let one = |at: usize| f64::from(self[at]).mix(to[at].into(), part) as f32;
        std::array::from_fn(one)
    }
}

impl Mix for [[f32; 4]; 3] {
    fn mix(self, to: Self, part: f64) -> Self {
        std::array::from_fn(|at| self[at].mix(to[at], part))
    }
}

impl Mix for Rectangle<f64, Logical> {
    fn mix(self, to: Self, part: f64) -> Self {
        let length = |from: f64, to: f64| from.mix(to, part).max(1.0);
        Self::new(
            (
                self.loc.x.mix(to.loc.x, part),
                self.loc.y.mix(to.loc.y, part),
            )
                .into(),
            (
                length(self.size.w, to.size.w),
                length(self.size.h, to.size.h),
            )
                .into(),
        )
    }
}

impl<T: Mix> Moving<T> {
    pub fn still(at: T) -> Self {
        Self {
            from: at.clone(),
            to: at,
            start: Duration::ZERO,
            length: Duration::ZERO,
            curve: Easing::LINEAR,
        }
    }

    pub fn between(from: T, to: T, now: Duration, length: Duration, curve: Easing) -> Self {
        Self {
            from,
            to,
            start: now,
            length,
            curve,
        }
    }

    pub fn go(&mut self, to: T, now: Duration, length: Duration, curve: Easing) {
        if self.to != to {
            *self = Self::between(self.at(now), to, now, length, curve);
        }
    }

    pub fn at(&self, now: Duration) -> T {
        if self.is_moving(now) {
            let part = now.saturating_sub(self.start).as_secs_f64() / self.length.as_secs_f64();
            self.from.clone().mix(self.to.clone(), self.curve.at(part))
        } else {
            self.to.clone()
        }
    }

    pub fn ends(&self, now: Duration) -> (T, T, f64) {
        let part = if self.is_moving(now) {
            let past = now.saturating_sub(self.start).as_secs_f64();
            self.curve.at(past / self.length.as_secs_f64())
        } else {
            1.0
        };
        (self.from.clone(), self.to.clone(), part.clamp(0.0, 1.0))
    }

    pub fn end(&self) -> T {
        self.to.clone()
    }

    pub fn is_moving(&self, now: Duration) -> bool {
        now < self.start + self.length
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn curves_start_at_nothing_and_end_at_all() {
        for curve in Curve::ALL {
            let at = |part: f64| Easing::from(curve).at(part);
            assert_eq!((at(0.0), at(1.0)), (0.0, 1.0));
            assert!(at(0.999) > 0.98, "{curve:?}");
        }
        assert!((Easing::LINEAR.at(0.3) - 0.3).abs() < 1e-4);
        assert!(Easing::from(Curve::Smooth).at(0.25) > 0.7);
        assert!((1..100).any(|at| Easing::from(Curve::Overshoot).at(f64::from(at) / 100.0) > 1.0));
    }

    #[test]
    fn a_movement_can_turn_on_the_way() {
        let mut at = Moving::still(0.0);
        at.go(100.0, 10 * MS, 100 * MS, Easing::LINEAR);
        assert_eq!(at.at(10 * MS), 0.0);
        assert!((at.at(60 * MS) - 50.0).abs() < 0.01);
        at.go(0.0, 60 * MS, 100 * MS, Easing::LINEAR);
        assert!((at.at(60 * MS) - 50.0).abs() < 0.01);
        assert!((at.at(110 * MS) - 25.0).abs() < 0.01);
        assert!(at.is_moving(159 * MS));
        assert!(!at.is_moving(160 * MS));
        assert_eq!(at.at(160 * MS), 0.0);
    }

    #[test]
    fn a_movement_to_the_same_place_changes_nothing() {
        let mut at = Moving::still(5.0);
        at.go(5.0, MS, 100 * MS, Curve::Smooth.into());
        assert!(!at.is_moving(2 * MS));
    }
}
