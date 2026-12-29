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
    pub layout: LayoutConfig,
    pub background: BackgroundConfig,
    pub settings: SettingsConfig,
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
    /// Tint of the settings popover; its alpha is the strength of the tint.
    pub panel: Color,
    pub font_family: String,
    /// strftime format of the large clock.
    pub clock_format: String,
    /// strftime format of the line below it; empty hides the line.
    pub date_format: String,
    pub typing_indicator: TypingIndicator,
}

/// How the dots react to a keystroke.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TypingIndicator {
    None,
    /// The new dot grows with a small bounce.
    #[default]
    Pop,
    /// The new dot drops into place.
    Drop,
    /// All dots swell.
    Pulse,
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
            panel: Color {
                a: 0.6,
                ..Color::rgb8(0x1e, 0x1e, 0x2e)
            },
            font_family: "sans-serif".into(),
            clock_format: "%H:%M".into(),
            date_format: "%A, %-d %B".into(),
            typing_indicator: TypingIndicator::default(),
        }
    }
}

/// Lengths are pixels on a 1080 pixel high output and scale with the real one.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LayoutConfig {
    /// Height of the clock's centre as a fraction of the output, `0.0` at the top.
    pub clock_position: f32,
    /// The same for the input field.
    pub input_position: f32,
    pub clock_size: f32,
    pub date_size: f32,
    pub input_width: f32,
    pub input_height: f32,
    /// Corner radius of the input field; half its height makes a pill.
    pub input_radius: f32,
    /// Scales the gaps between the lines of text and the input field.
    pub spacing: f32,
}

impl Default for LayoutConfig {
    fn default() -> Self {
        Self {
            clock_position: 0.34,
            input_position: 0.62,
            clock_size: 128.0,
            date_size: 26.0,
            input_width: 340.0,
            input_height: 56.0,
            input_radius: 28.0,
            spacing: 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    #[default]
    BottomRight,
}

/// The settings gear.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SettingsConfig {
    pub position: Corner,
    /// Distance from both screen edges, in the pixels of [`LayoutConfig`].
    pub margin: f32,
    pub icon_size: f32,
}

impl Default for SettingsConfig {
    fn default() -> Self {
        Self {
            position: Corner::default(),
            margin: 32.0,
            icon_size: 26.0,
        }
    }
}

/// The first that is set and can be loaded is shown: `image`, `shader`, `theme.background`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BackgroundConfig {
    /// Path of a wallpaper; empty for none.
    pub image: PathBuf,
    /// Blur radius of the wallpaper in pixels at 1080p; `0` keeps it sharp.
    pub blur: f32,
    /// Fades the wallpaper or shader towards `theme.background`, `0.0..=1.0`.
    pub dim: f32,
    /// A built-in shader name, or the absolute path of a `.wgsl` file; empty for none.
    pub shader: String,
    /// Freeze the shader after this many seconds without input; `0` never does.
    pub pause_after: u32,
}

impl Default for BackgroundConfig {
    fn default() -> Self {
        Self {
            image: PathBuf::new(),
            blur: 0.0,
            dim: 0.3,
            shader: String::new(),
            pause_after: 60,
        }
    }
}

impl BackgroundConfig {
    pub fn has_image(&self) -> bool {
        !self.image.as_os_str().is_empty()
    }

    pub fn has_shader(&self) -> bool {
        !self.shader.is_empty()
    }

    pub fn pause_after(&self) -> Option<Duration> {
        (self.pause_after > 0).then(|| Duration::from_secs(self.pause_after.into()))
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LockConfig {
    /// File name below `/etc/pam.d`.
    pub pam_service: String,
    /// Offered to anyone in front of the locked screen.
    pub power_actions: Vec<PowerAction>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PowerAction {
    Suspend,
    Reboot,
    Poweroff,
}

impl PowerAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::Suspend => "Suspend",
            Self::Reboot => "Restart",
            Self::Poweroff => "Shut down",
        }
    }

    /// Whether it would lose unsaved work.
    pub fn needs_confirmation(self) -> bool {
        self != Self::Suspend
    }
}

impl Default for LockConfig {
    fn default() -> Self {
        Self {
            pam_service: "mlock".into(),
            power_actions: vec![PowerAction::Suspend],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GreeterConfig {
    /// Preselected until somebody has logged in; without it the first listed user is.
    pub default_user: Option<String>,
    /// Session command started after a successful login, unless another session is picked in the
    /// settings popover.
    pub command: Vec<String>,
    /// Put in front of the command of an X11 session, which cannot start its own X server.
    pub x11_wrapper: Vec<String>,
    /// Extra `KEY=value` pairs for the session.
    pub env: Vec<String>,
}

impl Default for GreeterConfig {
    fn default() -> Self {
        Self {
            default_user: None,
            command: vec!["start-hyprland".into()],
            x11_wrapper: vec!["startx".into(), "/usr/bin/env".into()],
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
    #[error("{}: {error}", path.display())]
    File {
        path: PathBuf,
        error: Box<ConfigError>,
    },
}

impl Config {
    /// Loads `paths` on top of each other: a later file overrides single keys of the earlier ones.
    /// Missing files are skipped. `~/` in the paths they contain means `home`.
    pub fn load(paths: &[&Path], home: Option<&Path>) -> Result<Self, ConfigError> {
        let mut merged = toml::Table::new();
        for path in paths {
            let in_file = |error| ConfigError::File {
                path: path.to_path_buf(),
                error: Box::new(error),
            };
            let text = match std::fs::read_to_string(path) {
                Ok(text) => text,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(in_file(e.into())),
            };
            // On its own first, because only this reports the line of a mistake.
            Self::parse(&text, home).map_err(in_file)?;
            let over: toml::Table = toml::from_str(&text)?;
            // They are one choice: a shader must not lose to the wallpaper of an earlier file.
            let sets = |key| over.get("background").and_then(|b| b.get(key)).is_some();
            if (sets("image") || sets("shader"))
                && let Some(toml::Value::Table(background)) = merged.get_mut("background")
            {
                background.remove("image");
                background.remove("shader");
            }
            merge(&mut merged, over);
        }
        Self::finish(merged.try_into()?, home)
    }

    pub fn parse(text: &str, home: Option<&Path>) -> Result<Self, ConfigError> {
        Self::finish(toml::from_str(text)?, home)
    }

    fn finish(mut self, home: Option<&Path>) -> Result<Self, ConfigError> {
        if let Some(home) = home {
            let background = &mut self.background;
            if let Ok(rest) = background.image.strip_prefix("~") {
                background.image = home.join(rest);
            }
            if let Some(rest) = background.shader.strip_prefix("~/") {
                background.shader = home.join(rest).to_string_lossy().into_owned();
            }
        }
        self.validate()?;
        Ok(self)
    }

    fn validate(&self) -> Result<(), ConfigError> {
        let invalid = |message: String| Err(ConfigError::Invalid(message));
        for format in [&self.theme.clock_format, &self.theme.date_format] {
            if !clock::is_valid_format(format) {
                return invalid(format!("`{format}` is not a valid time format"));
            }
        }
        let layout = &self.layout;
        let settings = &self.settings;
        for (name, value, min, max) in [
            ("layout.clock_position", layout.clock_position, 0.0, 1.0),
            ("layout.input_position", layout.input_position, 0.0, 1.0),
            ("layout.clock_size", layout.clock_size, 1.0, 600.0),
            ("layout.date_size", layout.date_size, 1.0, 200.0),
            ("layout.input_width", layout.input_width, 100.0, 1000.0),
            ("layout.input_height", layout.input_height, 24.0, 200.0),
            ("layout.input_radius", layout.input_radius, 0.0, 100.0),
            ("layout.spacing", layout.spacing, 0.0, 5.0),
            ("settings.margin", settings.margin, 0.0, 400.0),
            ("settings.icon_size", settings.icon_size, 12.0, 100.0),
        ] {
            if !(min..=max).contains(&value) {
                return invalid(format!("{name} must be between {min} and {max}"));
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
        if background.has_image() && !background.image.is_absolute() {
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

fn merge(base: &mut toml::Table, over: toml::Table) {
    for (key, value) in over {
        match (base.get_mut(&key), value) {
            (Some(toml::Value::Table(base)), toml::Value::Table(over)) => merge(base, over),
            (_, value) => {
                base.insert(key, value);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_later_file_overrides_single_keys() {
        let dir = tempfile::tempdir().unwrap();
        let [system, user, missing] = ["system", "user", "missing"].map(|n| dir.path().join(n));
        std::fs::write(
            &system,
            "[theme]\naccent = \"#ffffff\"\nclock_format = \"%H\"\n[lock]\npower_actions = [\"reboot\"]",
        )
        .unwrap();
        std::fs::write(&user, "[theme]\nclock_format = \"%M\"").unwrap();
        let config = Config::load(&[&system, &missing, &user], None).unwrap();
        assert_eq!(config.theme.accent, Color::rgb8(255, 255, 255));
        assert_eq!(config.theme.clock_format, "%M");
        assert_eq!(config.theme.text, Theme::default().text);
        assert_eq!(config.lock.power_actions, [PowerAction::Reboot]);

        std::fs::write(&user, "[theme]\nacent = \"#ffffff\"").unwrap();
        let error = Config::load(&[&system, &user], None).unwrap_err();
        assert!(error.to_string().starts_with(user.to_str().unwrap()));
        assert!(error.to_string().contains("line 2"), "{error}");
    }

    #[test]
    fn a_later_shader_beats_an_earlier_wallpaper() {
        let dir = tempfile::tempdir().unwrap();
        let [system, user] = ["system", "user"].map(|n| dir.path().join(n));
        std::fs::write(&system, "[background]\nimage = \"/a.png\"\nblur = 9.0").unwrap();
        std::fs::write(&user, "[background]\nshader = \"waves\"").unwrap();
        let background = Config::load(&[&system, &user], None).unwrap().background;
        assert!(!background.has_image());
        assert_eq!(background.shader, "waves");
        assert_eq!(background.blur, 9.0);
        std::fs::write(&user, "[background]\ndim = 0.0").unwrap();
        let background = Config::load(&[&system, &user], None).unwrap().background;
        assert_eq!(background.image, Path::new("/a.png"));
    }

    #[test]
    fn expands_the_home_directory() {
        let text = "[background]\nimage = \"~/a.png\"\nshader = \"~/b.wgsl\"";
        let config = Config::parse(text, Some(Path::new("/home/ann"))).unwrap();
        assert_eq!(config.background.image, Path::new("/home/ann/a.png"));
        assert_eq!(config.background.shader, "/home/ann/b.wgsl");
        assert!(Config::parse(text, None).is_err());
    }

    #[test]
    fn missing_file_and_empty_text_use_defaults() {
        let path = Path::new("/nonexistent/mlock.toml");
        assert_eq!(Config::load(&[path], None).unwrap(), Config::default());
        assert_eq!(Config::parse("", None).unwrap(), Config::default());
    }

    #[test]
    fn shipped_example_matches_the_defaults() {
        let example = include_str!("../../../dist/config.toml");
        assert_eq!(Config::parse(example, None).unwrap(), Config::default());
    }

    #[test]
    fn partial_tables_keep_other_defaults() {
        let config = Config::parse("[theme]\naccent = \"#ffffff\"", None).unwrap();
        assert_eq!(config.theme.accent, Color::rgb8(255, 255, 255));
        assert_eq!(config.theme.text, Theme::default().text);
    }

    #[test]
    fn parses_the_gear_placement() {
        let config =
            Config::parse("[settings]\nposition = \"top-left\"\nmargin = 48", None).unwrap();
        assert_eq!(config.settings.position, Corner::TopLeft);
        assert_eq!(config.settings.margin, 48.0);
    }

    #[test]
    fn rejects_bad_values() {
        for bad in [
            "[theme]\naccent = \"blue\"",
            "[theme]\nclock_format = \"%Q\"",
            "[lock]\npam_service = \"../passwd\"",
            "[greeter]\ncommand = []",
            "[background]\nkind = \"video\"",
            "[theme]\ntyping_indicator = \"spin\"",
            "[settings]\nposition = \"center\"",
            "[settings]\nmargin = -1",
            "[layout]\nspacing = nan",
            "[lock]\npower_actions = [\"explode\"]",
            "[background]\nblur = -1.0",
            "[background]\ndim = nan",
            "[background]\nimage = \"wall.png\"",
            "[theme]\nacent = \"#ffffff\"",
        ] {
            assert!(Config::parse(bad, None).is_err(), "{bad}");
        }
    }
}
