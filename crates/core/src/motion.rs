//! How widgets appear when the screen is locked, and leave when it is unlocked.

use std::time::Duration;

use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AnimationConfig {
    /// Of everything in this file; 2 is twice as fast and 0 shows everything at once.
    pub speed: f32,
    /// Milliseconds that a wallpaper or shader takes to appear.
    pub background: u32,
    /// Milliseconds that the widgets take to leave after the right password, before the unlock.
    pub leave: u32,
}

impl Default for AnimationConfig {
    fn default() -> Self {
        Self {
            speed: 1.0,
            background: 900,
            leave: 0,
        }
    }
}

impl AnimationConfig {
    fn scaled(&self, milliseconds: u32) -> Duration {
        if self.speed > 0.0 {
            Duration::from_secs_f32(milliseconds as f32 / 1000.0 / self.speed)
        } else {
            Duration::ZERO
        }
    }

    pub fn background(&self) -> Duration {
        self.scaled(self.background)
    }

    pub fn leave(&self) -> Duration {
        self.scaled(self.leave)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Effect {
    None,
    #[default]
    Fade,
    /// Comes from above.
    SlideDown,
    /// Comes from below.
    SlideUp,
    /// Comes from the right.
    SlideLeft,
    /// Comes from the left.
    SlideRight,
    /// Grows.
    Zoom,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Curve {
    Linear,
    /// Slows down towards the end.
    #[default]
    Smooth,
    /// Goes a little too far and comes back.
    Overshoot,
    /// Bounces like a ball.
    Bounce,
}

impl Curve {
    fn at(self, t: f32) -> f32 {
        match self {
            Self::Linear => t,
            Self::Smooth => 1.0 - (1.0 - t).powi(3),
            Self::Overshoot => {
                const PULL: f32 = 1.2;
                let rest = t - 1.0;
                1.0 + (PULL + 1.0) * rest.powi(3) + PULL * rest.powi(2)
            }
            Self::Bounce => {
                // A fall and three ever smaller hops: where each is centred, and how low it stays.
                let (centre, floor) = match t * 2.75 {
                    x if x < 1.0 => (0.0, 0.0),
                    x if x < 2.0 => (1.5, 0.75),
                    x if x < 2.5 => (2.25, 0.9375),
                    _ => (2.625, 0.984_375),
                };
                7.5625 * (t - centre / 2.75).powi(2) + floor
            }
        }
    }
}

/// The entrance of one widget; it leaves the same way.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Enter {
    pub effect: Effect,
    /// Milliseconds before it starts.
    pub delay: u32,
    /// Milliseconds.
    pub duration: u32,
    /// How far it slides.
    pub distance: f32,
    /// Size at the start; by default only `zoom` changes it.
    pub scale: Option<f32>,
    pub curve: Curve,
}

impl Default for Enter {
    fn default() -> Self {
        Self {
            effect: Effect::default(),
            delay: 0,
            duration: 500,
            distance: 60.0,
            scale: None,
            curve: Curve::default(),
        }
    }
}

/// How a widget differs from its resting state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Motion {
    pub opacity: f32,
    /// Right and down, in authored pixels.
    pub offset: [f32; 2],
    pub scale: f32,
}

impl Motion {
    pub const REST: Self = Self {
        opacity: 1.0,
        offset: [0.0; 2],
        scale: 1.0,
    };
}

impl Enter {
    /// Milliseconds until it is at rest.
    pub fn end(&self) -> u32 {
        match self.effect {
            Effect::None => 0,
            _ => self.delay.saturating_add(self.duration),
        }
    }

    /// `age` is in milliseconds since the start and `leaving` goes from `0.0` to `1.0`.
    pub fn motion(&self, age: f32, leaving: f32) -> Motion {
        let since = age - self.delay as f32;
        let t = if self.effect == Effect::None || since >= self.duration as f32 {
            1.0
        } else {
            (since / self.duration as f32).max(0.0)
        };
        let away = 1.0 - self.curve.at(t) + leaving * leaving;
        let slide = self.distance * away;
        let start = match self.effect {
            Effect::None => 1.0,
            Effect::Zoom => self.scale.unwrap_or(0.6),
            _ => self.scale.unwrap_or(1.0),
        };
        Motion {
            opacity: Curve::Smooth.at(t) * (1.0 - leaving.powi(3)),
            offset: match self.effect {
                Effect::SlideDown => [0.0, -slide],
                Effect::SlideUp => [0.0, slide],
                Effect::SlideLeft => [slide, 0.0],
                Effect::SlideRight => [-slide, 0.0],
                Effect::None | Effect::Fade | Effect::Zoom => [0.0; 2],
            },
            scale: (1.0 - (1.0 - start) * away).max(0.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CURVES: [Curve; 4] = [
        Curve::Linear,
        Curve::Smooth,
        Curve::Overshoot,
        Curve::Bounce,
    ];

    #[test]
    fn curves_lead_from_start_to_end_without_jumps() {
        for curve in CURVES {
            assert!(curve.at(0.0).abs() < 1e-5, "{curve:?}");
            assert!((curve.at(1.0) - 1.0).abs() < 1e-5, "{curve:?}");
            for i in 0..1000 {
                let step = curve.at((i + 1) as f32 / 1000.0) - curve.at(i as f32 / 1000.0);
                assert!(step.abs() < 0.01, "{curve:?} at {i}");
            }
        }
    }

    #[test]
    fn enters_after_the_delay_and_comes_to_rest() {
        for curve in CURVES {
            let enter = Enter {
                effect: Effect::SlideDown,
                delay: 200,
                duration: 400,
                distance: 100.0,
                scale: Some(0.2),
                curve,
            };
            for age in [0.0, 200.0] {
                let motion = enter.motion(age, 0.0);
                assert!(motion.opacity.abs() < 1e-5);
                assert!((motion.offset[1] + 100.0).abs() < 1e-3);
                assert!((motion.scale - 0.2).abs() < 1e-3);
            }
            let half = enter.motion(400.0, 0.0);
            assert!(half.opacity > 0.0 && half.opacity < 1.0);
            assert_eq!(enter.end(), 600);
            assert_eq!(enter.motion(600.0, 0.0).opacity, 1.0);
            assert!(enter.motion(600.0, 0.0).offset[1].abs() < 1e-3);
            assert!((enter.motion(600.0, 0.0).scale - 1.0).abs() < 1e-5);
            let gone = enter.motion(600.0, 1.0);
            assert_eq!(gone.opacity, 0.0);
            assert!((gone.scale - 0.2).abs() < 1e-3);
        }
    }

    #[test]
    fn no_effect_and_no_duration_show_at_once() {
        let none = Enter {
            effect: Effect::None,
            ..Enter::default()
        };
        assert_eq!(none.motion(0.0, 0.0), Motion::REST);
        let instant = Enter {
            duration: 0,
            ..Enter::default()
        };
        assert_eq!(instant.motion(0.0, 0.0), Motion::REST);
    }
}
