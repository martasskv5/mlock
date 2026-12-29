//! Configuration shared by `--lock`, `--greeter` and `--preview`.

use std::{
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use serde::Deserialize;

use crate::{clock, scene::Color};

pub const CONFIG_PATH: &str = "/etc/mlock/config.toml";

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub theme: Theme,
    pub background: BackgroundConfig,
    pub lock: LockConfig,
    pub greeter: GreeterConfig,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Theme {
    pub background: Color,
    pub text: Color,
    pub muted: Color,
    pub field: Color,
    pub accent: Color,
    pub error: Color,
    pub font_family: String,
    /// strftime format of the large clock.
    pub clock_format: String,
    /// strftime format of the line below it; empty hides the line.
    pub date_format: String,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            background: Color::rgb8(0x11, 0x11, 0x1b),
            text: Color::rgb8(0xcd, 0xd6, 0xf4),
            muted: Color::rgb8(0x93, 0x99, 0xb2),
            field: Color::rgb8(0x1e, 0x1e, 0x2e),
            accent: Color::rgb8(0x89, 0xb4, 0xfa),
            error: Color::rgb8(0xf3, 0x8b, 0xa8),
            font_family: "sans-serif".into(),
            clock_format: "%H:%M".into(),
            date_format: "%A, %-d %B".into(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BackgroundKind {
    /// `theme.background` alone.
    #[default]
    Color,
    Image,
    Shader,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BackgroundConfig {
    pub kind: BackgroundKind,
    /// Wallpaper for `kind = "image"`.
    pub image: PathBuf,
    /// Blur radius of the wallpaper in pixels at 1080p; `0` keeps it sharp.
    pub blur: f32,
    /// Fades the wallpaper or shader towards `theme.background`, `0.0..=1.0`.
    pub dim: f32,
    /// A built-in shader name, or the absolute path of a `.wgsl` file.
    pub shader: String,
    /// Freeze the shader after this many seconds without input; `0` never does.
    pub pause_after: u32,
}

impl Default for BackgroundConfig {
    fn default() -> Self {
        Self {
            kind: BackgroundKind::Color,
            image: "/etc/mlock/wallpaper.png".into(),
            blur: 0.0,
            dim: 0.3,
            shader: "aurora".into(),
            pause_after: 60,
        }
    }
}

impl BackgroundConfig {
    pub fn pause_after(&self) -> Option<Duration> {
        (self.pause_after > 0).then(|| Duration::from_secs(self.pause_after.into()))
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LockConfig {
    /// File name below `/etc/pam.d`.
    pub pam_service: String,
}

impl Default for LockConfig {
    fn default() -> Self {
        Self {
            pam_service: "mlock".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GreeterConfig {
    /// Skips the username prompt when set.
    pub default_user: Option<String>,
    /// Session command started after a successful login.
    pub command: Vec<String>,
    /// Extra `KEY=value` pairs for the session.
    pub env: Vec<String>,
}

impl Default for GreeterConfig {
    fn default() -> Self {
        Self {
            default_user: None,
            command: vec!["start-hyprland".into()],
            env: Vec::new(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("cannot read config: {0}")]
    Read(#[from] io::Error),
    #[error("cannot parse config: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("invalid config: {0}")]
    Invalid(String),
}

impl Config {
    /// Loads `path`; a missing file yields the defaults.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::parse(&text),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        let config: Self = toml::from_str(text)?;
        config.validate()?;
        Ok(config)
    }

    fn validate(&self) -> Result<(), ConfigError> {
        let invalid = |message: String| Err(ConfigError::Invalid(message));
        for format in [&self.theme.clock_format, &self.theme.date_format] {
            if !clock::is_valid_format(format) {
                return invalid(format!("`{format}` is not a valid time format"));
            }
        }
        let background = &self.background;
        if !(0.0..=200.0).contains(&background.blur) {
            return invalid("background.blur must be between 0 and 200".into());
        }
        if !(0.0..=1.0).contains(&background.dim) {
            return invalid("background.dim must be between 0 and 1".into());
        }
        // The greeter and the lockscreen run in different directories.
        if background.kind == BackgroundKind::Image && !background.image.is_absolute() {
            return invalid("background.image must be an absolute path".into());
        }
        let service = &self.lock.pam_service;
        if service.is_empty() || service.contains(['/', '\0']) {
            return invalid(format!("`{service}` is not a PAM service name"));
        }
        if self.greeter.command.first().is_none_or(String::is_empty) {
            return invalid("greeter.command is empty".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_and_empty_text_use_defaults() {
        let path = Path::new("/nonexistent/mlock.toml");
        assert_eq!(Config::load(path).unwrap(), Config::default());
        assert_eq!(Config::parse("").unwrap(), Config::default());
    }

    #[test]
    fn shipped_example_matches_the_defaults() {
        let example = include_str!("../../../dist/config.toml");
        assert_eq!(Config::parse(example).unwrap(), Config::default());
    }

    #[test]
    fn partial_tables_keep_other_defaults() {
        let config = Config::parse("[theme]\naccent = \"#ffffff\"").unwrap();
        assert_eq!(config.theme.accent, Color::rgb8(255, 255, 255));
        assert_eq!(config.theme.text, Theme::default().text);
    }

    #[test]
    fn rejects_bad_values() {
        for bad in [
            "[theme]\naccent = \"blue\"",
            "[theme]\nclock_format = \"%Q\"",
            "[lock]\npam_service = \"../passwd\"",
            "[greeter]\ncommand = []",
            "[background]\nkind = \"video\"",
            "[background]\nblur = -1.0",
            "[background]\ndim = nan",
            "[background]\nkind = \"image\"\nimage = \"wall.png\"",
            "[theme]\nacent = \"#ffffff\"",
        ] {
            assert!(Config::parse(bad).is_err(), "{bad}");
        }
    }
}
