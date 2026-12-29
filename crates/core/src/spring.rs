/// A damped spring animating a value towards `target`.
#[derive(Debug, Clone, Copy)]
pub struct Spring {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
    stiffness: f32,
    damping: f32,
}

/// Integration step; small enough to stay stable for every spring used here.
const STEP: f32 = 1.0 / 480.0;
/// Longest simulated gap, so a paused redraw loop does not replay minutes of motion.
const MAX_DT: f32 = 0.1;
const REST: f32 = 0.001;

impl Spring {
    /// `damping_ratio` 1.0 settles without overshoot; lower values bounce.
    pub fn new(value: f32, stiffness: f32, damping_ratio: f32) -> Self {
        Self {
            value,
            velocity: 0.0,
            target: value,
            stiffness,
            damping: 2.0 * damping_ratio * stiffness.sqrt(),
        }
    }

    pub fn step(&mut self, dt: f32) {
        let mut remaining = dt.clamp(0.0, MAX_DT);
        while remaining > 0.0 && !self.is_settled() {
            let h = remaining.min(STEP);
            let force = (self.target - self.value) * self.stiffness - self.velocity * self.damping;
            self.velocity += force * h;
            self.value += self.velocity * h;
            remaining -= h;
        }
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
        }
    }

    pub fn is_settled(&self) -> bool {
        (self.target - self.value).abs() < REST && self.velocity.abs() < REST * 10.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settles_exactly_on_target() {
        let mut spring = Spring::new(0.0, 300.0, 0.6);
        spring.target = 1.0;
        assert!(!spring.is_settled());
        for _ in 0..600 {
            spring.step(1.0 / 144.0);
        }
        assert!(spring.is_settled());
        assert_eq!(spring.value, 1.0);
    }

    #[test]
    fn survives_bad_time_steps() {
        let mut spring = Spring::new(0.0, 900.0, 0.3);
        spring.velocity = 5000.0;
        for dt in [1e9, -1.0, 0.0] {
            spring.step(dt);
            assert!(spring.value.is_finite());
        }
    }
}
