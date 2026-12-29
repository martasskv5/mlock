//! Compositor-, GPU- and auth-agnostic core of mlock.

pub mod accounts;
pub mod animation;
pub mod auth;
pub mod axes;
pub mod capabilities;
pub mod clock;
pub mod colors;
pub mod config;
pub mod figlet;
pub mod layout;
pub mod menu;
pub mod motion;
pub mod music;
pub mod scene;
pub mod secret;
pub mod sessions;
pub mod spring;
pub mod state;
pub mod widgets;

pub use animation::Animation;
pub use auth::{AuthStep, MessageKind, PromptKind};
pub use capabilities::SessionCapabilities;
pub use config::Config;
pub use scene::{
    BackdropInputs, Color, GlassText, Icon, IconKind, ImageShape, Overlay, RectShape, Scene,
    Shadow, TextAlign, TextRun,
};
pub use secret::{Secret, SecretBuffer};
pub use spring::Spring;
pub use state::{Action, Attempts, Key, Phase, UiState};
