//! Timekeeping of the background shader and the fade-in of any backdrop.

use std::time::{Duration, Instant};

use crate::{scene::BackdropInputs, spring::Spring};

/// Longest step, so a gap without frames (output off, suspend) does not make the shader jump.
const MAX_STEP: Duration = Duration::from_millis(100);

#[derive(Debug)]
pub struct Animation {
    /// Whether the backdrop has to be drawn anew for every frame of the output.
    is_shader: bool,
    pause_after: Option<Duration>,
    /// `f64`, because adding frame times to a large `f32` stops having any effect within days.
    time: f64,
    last_step: Instant,
    last_input: Instant,
    /// Fades from the plain background to the configured dimming once the backdrop is ready.
    dim: Spring,
    is_instant: bool,
}

impl Animation {
    /// `fade` is how long a backdrop takes to appear.
    pub fn new(pause_after: Option<Duration>, fade: Duration, now: Instant) -> Self {
        // The spring is almost there after 5.8 of its time constants. Shorter would be unstable.
        let speed = 5.8 / fade.as_secs_f32().max(0.05);
        Self {
            is_instant: fade.is_zero(),
            is_shader: false,
            pause_after,
            time: 0.0,
            last_step: now,
            last_input: now,
            dim: Spring::new(1.0, speed * speed, 1.0),
        }
    }

    /// The backdrop is ready to be drawn.
    pub fn reveal(&mut self, is_shader: bool, dim: f32, now: Instant) {
        self.is_shader = is_shader;
        // From the plain background, also when replacing another backdrop.
        self.dim.value = if self.is_instant { dim } else { 1.0 };
        self.dim.velocity = 0.0;
        self.dim.target = dim;
        self.last_step = now;
        self.last_input = now;
    }

    /// Notes user input; returns whether this resumes a paused animation.
    pub fn on_input(&mut self, now: Instant) -> bool {
        let was_running = self.is_running(now);
        self.last_input = now;
        if !was_running {
            self.last_step = now;
        }
        !was_running && self.is_running(now)
    }

    /// Whether a moving backdrop stands still, because nobody seems to be there.
    pub fn is_paused(&self, now: Instant) -> bool {
        let idle = now.saturating_duration_since(self.last_input);
        self.pause_after.is_some_and(|limit| idle >= limit)
    }

    /// Whether another frame is needed right after this one.
    pub fn is_running(&self, now: Instant) -> bool {
        (self.is_shader && !self.is_paused(now)) || !self.dim.is_settled()
    }

    pub fn step(&mut self, now: Instant) {
        let step = now.saturating_duration_since(self.last_step).min(MAX_STEP);
        if self.is_running(now) {
            self.time += step.as_secs_f64();
            self.dim.step(step.as_secs_f32());
        }
        self.last_step = now;
    }

    pub fn inputs(&self, typing_energy: f32) -> BackdropInputs {
        BackdropInputs {
            time: self.time as f32,
            typing_energy,
            dim: self.dim.value.clamp(0.0, 1.0),
            image: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FADE: Duration = Duration::from_millis(900);
    const FRAME: Duration = Duration::from_millis(7);

    /// Steps until `is_running` ends or `limit` passed; returns the elapsed time.
    fn run(animation: &mut Animation, start: Instant, limit: Duration) -> Duration {
        let mut now = start;
        while animation.is_running(now) && now - start < limit {
            now += FRAME;
            animation.step(now);
        }
        now - start
    }

    #[test]
    fn static_backdrop_stops_after_the_fade() {
        let now = Instant::now();
        let mut animation = Animation::new(None, FADE, now);
        assert!(!animation.is_running(now));
        animation.reveal(false, 0.3, now);
        assert!(run(&mut animation, now, Duration::from_secs(10)) < Duration::from_secs(4));
        assert_eq!(animation.inputs(0.0).dim, 0.3);
    }

    #[test]
    fn shader_pauses_without_input_and_resumes() {
        let now = Instant::now();
        let limit = Duration::from_secs(5);
        let mut animation = Animation::new(Some(limit), FADE, now);
        animation.reveal(true, 0.0, now);
        let elapsed = run(&mut animation, now, limit * 2);
        assert!(elapsed >= limit && elapsed < limit + FRAME * 2);

        let frozen = animation.inputs(0.0).time;
        let later = now + Duration::from_secs(3600);
        assert!(!animation.is_running(later));
        assert!(animation.on_input(later));
        assert!(!animation.on_input(later));
        animation.step(later + FRAME);
        let time = animation.inputs(0.0).time;
        assert!(
            time > frozen && time < frozen + 0.02,
            "no jump after a pause"
        );
    }

    #[test]
    fn time_still_advances_after_a_week() {
        let mut now = Instant::now();
        let mut animation = Animation::new(None, FADE, now);
        animation.reveal(true, 0.0, now);
        animation.time = 604_800.0;
        for _ in 0..1000 {
            now += FRAME;
            animation.step(now);
        }
        assert!((animation.time - 604_807.0).abs() < 0.01);
    }

    #[test]
    fn shader_without_a_limit_never_pauses() {
        let now = Instant::now();
        let mut animation = Animation::new(None, FADE, now);
        animation.reveal(true, 0.0, now);
        assert!(animation.is_running(now + Duration::from_secs(86_400)));
    }
}
