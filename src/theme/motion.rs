//! Analytical springs adapted from Smooth; see docs/SMOOTH-LICENSE-MIT.

use std::time::{Duration, Instant};

pub const MEDIA_SWITCH: Duration = Duration::from_millis(280);

pub fn ease_out_cubic(progress: f32) -> f32 {
    1.0 - (1.0 - progress.clamp(0.0, 1.0)).powi(3)
}

/// A mass-1 spring. `omega` is the undamped angular frequency in rad/s, `zeta` the damping ratio.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    pub omega: f32,
    pub zeta: f32,
}

impl Spring {
    pub const fn new(omega: f32, zeta: f32) -> Self {
        Self { omega, zeta }
    }

    pub fn sample(&self, x0: f32, v0: f32, target: f32, t: f32) -> (f32, f32) {
        let (w, z, d) = (self.omega, self.zeta, x0 - target);
        if t <= 0.0 {
            return (x0, v0);
        }
        if (z - 1.0).abs() < 1e-3 {
            let c = v0 + w * d;
            let e = (-w * t).exp();
            return (target + (d + c * t) * e, (c - w * (d + c * t)) * e);
        }
        if z < 1.0 {
            let wd = w * (1.0 - z * z).sqrt();
            let e = (-z * w * t).exp();
            let b = (v0 + z * w * d) / wd;
            let (s, c) = (wd * t).sin_cos();
            let x = e * (d * c + b * s);
            let v = -z * w * x + e * wd * (b * c - d * s);
            return (target + x, v);
        }
        let q = w * (z * z - 1.0).sqrt();
        let (r1, r2) = (-z * w + q, -z * w - q);
        let c2 = (v0 - r1 * d) / (r2 - r1);
        let c1 = d - c2;
        let (e1, e2) = ((r1 * t).exp(), (r2 * t).exp());
        (target + c1 * e1 + c2 * e2, c1 * r1 * e1 + c2 * r2 * e2)
    }

    /// Time until the envelope is within `eps` of the travelled distance.
    pub fn settle(&self, eps: f32) -> f32 {
        let decay = if self.zeta <= 1.0 {
            self.zeta * self.omega
        } else {
            self.omega * (self.zeta - (self.zeta * self.zeta - 1.0).sqrt())
        };
        -eps.ln() / decay
    }
}

/// A value on a spring. Mirrors what the compositor runs, so a new target can start
/// from the exact position and velocity on screen.
#[derive(Clone, Copy, Debug)]
pub struct Animated {
    pub spring: Spring,
    from: f32,
    velocity: f32,
    target: f32,
    start: Instant,
    instant: bool,
}

impl Animated {
    pub fn new(value: f32) -> Self {
        Self {
            spring: Spring::new(15.0, 1.0),
            from: value,
            velocity: 0.0,
            target: value,
            start: Instant::now(),
            instant: true,
        }
    }
    pub fn target(&self) -> f32 {
        self.target
    }
    pub fn at(&self, now: Instant) -> (f32, f32) {
        if self.instant {
            return (self.target, 0.0);
        }
        let t = now.saturating_duration_since(self.start).as_secs_f32();
        if t > self.spring.settle(0.0005) {
            return (self.target, 0.0);
        }
        self.spring.sample(self.from, self.velocity, self.target, t)
    }
    pub fn value(&self, now: Instant) -> f32 {
        self.at(now).0
    }
    pub fn settled(&self, now: Instant) -> bool {
        self.instant
            || now.saturating_duration_since(self.start).as_secs_f32() > self.spring.settle(0.0005)
    }
    pub fn set(&mut self, value: f32) {
        *self = Self {
            target: value,
            from: value,
            velocity: 0.0,
            instant: true,
            ..*self
        };
    }
    /// Head for `target`, keeping position and velocity. Returns the starting velocity.
    pub fn go(&mut self, now: Instant, target: f32, spring: Option<Spring>) -> f32 {
        let Some(spring) = spring else {
            self.set(target);
            return 0.0;
        };
        let (x, v) = self.at(now);
        *self = Self {
            spring,
            from: x,
            velocity: v,
            target,
            start: now,
            instant: (x - target).abs() < 1e-4 && v.abs() < 1e-3,
        };
        v
    }
}

pub const PANEL: Spring = Spring::new(15.0, 0.78);
pub const RETREAT: Spring = Spring::new(19.0, 1.0);
pub const FEEDBACK: Spring = Spring::new(32.0, 1.0);

/// All five geometry channels are sampled at the same frame time.
pub struct Morph {
    values: [Animated; 5],
}

impl Morph {
    pub fn new(values: [f32; 5]) -> Self {
        Self {
            values: values.map(Animated::new),
        }
    }

    pub fn go(&mut self, now: Instant, target: [f32; 5], spring: Option<Spring>) {
        for (value, target) in self.values.iter_mut().zip(target) {
            if value.target() != target || (spring.is_none() && !value.settled(now)) {
                value.go(now, target, spring);
            }
        }
    }

    pub fn sample(&self, now: Instant) -> [f32; 5] {
        self.values.map(|value| value.value(now))
    }

    pub fn settled(&self, now: Instant) -> bool {
        self.values.iter().all(|value| value.settled(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn reversal_preserves_every_position_and_velocity() {
        let start = Instant::now();
        let mut morph = Morph::new([900.0, 800.0, 150.0, 56.0, 24.0]);
        morph.go(start, [650.0, 400.0, 400.0, 456.0, 24.0], Some(PANEL));
        let mid = start + Duration::from_millis(90);
        let before = morph.values.map(|v| v.at(mid));
        morph.go(mid, [900.0, 800.0, 150.0, 56.0, 24.0], Some(RETREAT));
        let after = morph.values.map(|v| v.at(mid));
        assert_eq!(before, after);
        assert!(before[2].1 > 0.0);
        assert_eq!(
            morph.sample(mid + Duration::from_secs(1)),
            [900.0, 800.0, 150.0, 56.0, 24.0]
        );
    }

    #[test]
    fn velocity_matches_derivative_for_all_damping_regimes() {
        for zeta in [0.5, 0.78, 1.0, 1.6] {
            let spring = Spring::new(15.0, zeta);
            for t in [0.05, 0.2, 0.5] {
                let h = 0.0001;
                let derivative = (spring.sample(3.0, -4.0, 8.0, t + h).0
                    - spring.sample(3.0, -4.0, 8.0, t - h).0)
                    / (2.0 * h);
                assert!((derivative - spring.sample(3.0, -4.0, 8.0, t).1).abs() < 0.05);
            }
        }
    }

    #[test]
    fn panel_overshoots_and_retreat_from_rest_does_not() {
        let values: Vec<_> = (0..1000)
            .map(|ms| PANEL.sample(0.0, 0.0, 1.0, ms as f32 / 1000.0).0)
            .collect();
        assert!(values.iter().copied().fold(0.0, f32::max) > 1.019);
        for ms in 0..1000 {
            assert!((0.0..=1.0).contains(&RETREAT.sample(1.0, 0.0, 0.0, ms as f32 / 1000.0).0));
        }
    }

    #[test]
    fn media_ease_is_bounded_and_monotonic() {
        let values: Vec<_> = (0..=20).map(|i| ease_out_cubic(i as f32 / 20.0)).collect();
        assert_eq!(values.first(), Some(&0.0));
        assert_eq!(values.last(), Some(&1.0));
        assert!(values.windows(2).all(|pair| pair[0] <= pair[1]));
    }
}
