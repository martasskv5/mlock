//! Configuration shared by `--lock`, `--greeter` and `--preview`.

use std::{
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use serde::Deserialize;

use crate::{colors::Colors, widgets::Widgets};

pub const CONFIG_PATH: &str = "/etc/mlock/config.toml";

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// More files, relative to the one that names them, which overrides them. Empty after loading.
    pub include: Vec<PathBuf>,
    pub background: BackgroundConfig,
    pub colors: Colors,
    pub widgets: Widgets,
    pub lock: LockConfig,
    pub greeter: GreeterConfig,
}

/// The first that is set and can be loaded is shown: `image`, `shader`, `colors.background`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BackgroundConfig {
    /// Path of a wallpaper; empty for none.
    pub image: PathBuf,
    /// Blur radius of the wallpaper in pixels at 1080p; `0` keeps it sharp.
    pub blur: f32,
    /// Fades the wallpaper or shader towards `colors.background`, `0.0..=1.0`.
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
    #[error("included files cannot include others")]
    NestedInclude,
    #[error("{}: {error}", path.display())]
    File {
        path: PathBuf,
        error: Box<ConfigError>,
    },
}

impl Config {
    /// Loads `paths` on top of each other: a later file overrides single keys of the earlier ones.
    /// Missing files are skipped, unless another file includes them. `~/` in the paths they contain
    /// means `home`.
    ///
    /// A file with a mistake is left out and reported, so that the rest still counts.
    pub fn load(paths: &[&Path], home: Option<&Path>) -> (Self, Vec<ConfigError>) {
        let mut merged = toml::Table::new();
        let mut errors = Vec::new();
        for path in paths {
            let (own, include) = match read_layer(path, home) {
                Ok(layer) => layer,
                Err(ConfigError::Read(e)) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => {
                    errors.push(error.in_file(path));
                    continue;
                }
            };
            let dir = path.parent().unwrap_or(Path::new(""));
            for path in include {
                let path = dir.join(expand_home(&path, home));
                match read_layer(&path, home) {
                    Ok((_, nested)) if !nested.is_empty() => {
                        errors.push(ConfigError::NestedInclude.in_file(&path));
                    }
                    Ok((layer, _)) => merge_layer(&mut merged, layer),
                    Err(error) => errors.push(error.in_file(&path)),
                }
            }
            merge_layer(&mut merged, own);
        }
        let config = merged
            .try_into()
            .map_err(ConfigError::from)
            .and_then(|config| Self::finish(config, home))
            .unwrap_or_else(|error| {
                errors.push(error);
                Self::default()
            });
        (config, errors)
    }

    pub fn parse(text: &str, home: Option<&Path>) -> Result<Self, ConfigError> {
        Self::finish(toml::from_str(text)?, home)
    }

    fn finish(mut self, home: Option<&Path>) -> Result<Self, ConfigError> {
        if let Some(home) = home {
            let background = &mut self.background;
            background.image = expand_home(&background.image, Some(home));
            if let Some(rest) = background.shader.strip_prefix("~/") {
                background.shader = home.join(rest).to_string_lossy().into_owned();
            }
        }
        self.validate()?;
        Ok(self)
    }

    fn validate(&self) -> Result<(), ConfigError> {
        let invalid = |message: String| Err(ConfigError::Invalid(message));
        self.widgets.validate().map_err(ConfigError::Invalid)?;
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

impl ConfigError {
    fn in_file(self, path: &Path) -> Self {
        Self::File {
            path: path.into(),
            error: Box::new(self),
        }
    }
}

/// Returns the content without its `include` and that separately.
fn read_layer(
    path: &Path,
    home: Option<&Path>,
) -> Result<(toml::Table, Vec<PathBuf>), ConfigError> {
    let text = std::fs::read_to_string(path)?;
    // As a whole first, because only this reports the line of a mistake.
    let include = Config::parse(&text, home)?.include;
    let mut table: toml::Table = toml::from_str(&text)?;
    table.remove("include");
    Ok((table, include))
}

fn expand_home(path: &Path, home: Option<&Path>) -> PathBuf {
    match (path.strip_prefix("~"), home) {
        (Ok(rest), Some(home)) => home.join(rest),
        _ => path.into(),
    }
}

fn merge_layer(merged: &mut toml::Table, over: toml::Table) {
    // They are one choice: a shader must not lose to the wallpaper of an earlier file.
    let sets = |key| over.get("background").and_then(|b| b.get(key)).is_some();
    if (sets("image") || sets("shader"))
        && let Some(toml::Value::Table(background)) = merged.get_mut("background")
    {
        background.remove("image");
        background.remove("shader");
    }
    merge(merged, over);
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
    use crate::{
        scene::Color,
        widgets::{Anchor, Corner},
    };

    /// Writes `files` into a directory.
    fn write(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in files {
            std::fs::write(dir.path().join(name), text).unwrap();
        }
        dir
    }

    fn load(files: &[(&str, &str)], paths: &[&str]) -> (Config, Vec<String>) {
        let dir = write(files);
        let paths: Vec<_> = paths.iter().map(|name| dir.path().join(name)).collect();
        let paths: Vec<_> = paths.iter().map(PathBuf::as_path).collect();
        let (config, errors) = Config::load(&paths, None);
        (config, errors.iter().map(ToString::to_string).collect())
    }

    #[test]
    fn missing_files_and_empty_text_use_defaults() {
        assert_eq!(load(&[], &["nothing"]), (Config::default(), vec![]));
        assert_eq!(Config::parse("", None).unwrap(), Config::default());
    }

    #[test]
    fn shipped_files_match_the_defaults() {
        let dir = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../dist"));
        let (config, errors) = Config::load(&[&dir.join("config.toml")], None);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(config, Config::default());
    }

    #[test]
    fn shipped_themes_are_valid() {
        let dir = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../dist/themes"));
        for entry in std::fs::read_dir(dir).unwrap() {
            let (config, errors) = Config::load(&[&entry.unwrap().path()], None);
            assert!(errors.is_empty(), "{errors:?}");
            assert_ne!(config, Config::default());
        }
    }

    #[test]
    fn shipped_files_name_every_option() {
        let count = |text: &str| {
            let table: toml::Table = toml::from_str(text).unwrap();
            table["widgets"].as_table().unwrap().clone()
        };
        let shipped = count(include_str!("../../../dist/widgets.toml"));
        for (name, options) in [
            ("clock", 13),
            ("date", 13),
            ("username", 12),
            ("message", 14),
            ("input", 22),
            ("settings", 10),
        ] {
            assert_eq!(shipped[name].as_table().unwrap().len(), options, "{name}");
        }
    }

    #[test]
    fn a_later_file_overrides_single_keys() {
        let files = [
            (
                "system",
                "[colors]\naccent = \"#ffffff\"\n[widgets.clock]\nformat = \"%H\"\nsize = 90\n\
                 [lock]\npower_actions = [\"reboot\"]",
            ),
            ("user", "[widgets.clock]\nformat = \"%M\""),
        ];
        let (config, errors) = load(&files, &["system", "missing", "user"]);
        assert!(errors.is_empty());
        assert_eq!(config.colors.accent, Color::rgb8(255, 255, 255));
        assert_eq!(config.colors.text, Colors::default().text);
        assert_eq!(config.widgets.clock.format, "%M");
        assert_eq!(config.widgets.clock.size, 90.0);
        assert_eq!(config.lock.power_actions, [PowerAction::Reboot]);
    }

    #[test]
    fn the_master_file_overrides_what_it_includes() {
        let files = [
            (
                "main",
                "include = [\"colors\", \"widgets\"]\n[colors]\ntext = \"#000000\"",
            ),
            (
                "colors",
                "[colors]\ntext = \"#ffffff\"\nmuted = \"#ffffff\"",
            ),
            ("widgets", "[widgets.clock]\nanchor = \"top-left\""),
        ];
        let (config, errors) = load(&files, &["main"]);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(config.colors.text, Color::rgb8(0, 0, 0));
        assert_eq!(config.colors.muted, Color::rgb8(255, 255, 255));
        assert_eq!(config.widgets.clock.anchor, Anchor::TopLeft);
    }

    #[test]
    fn only_the_file_with_a_mistake_is_left_out() {
        let files = [
            (
                "main",
                "include = [\"colors\", \"widgets\", \"gone\", \"nested\"]\n[background]\ndim = 0.5",
            ),
            ("colors", "[colors]\nacent = \"#ffffff\""),
            ("widgets", "[widgets]\nscale = 2"),
            ("nested", "include = [\"colors\"]\n[widgets]\nscale = 3"),
        ];
        let (config, errors) = load(&files, &["main"]);
        assert_eq!(config.background.dim, 0.5);
        assert_eq!(config.widgets.scale, 2.0);
        assert_eq!(config.colors, Colors::default());
        assert_eq!(errors.len(), 3, "{errors:?}");
        assert!(errors[0].contains("/colors: ") && errors[0].contains("line 2"));
        assert!(errors[1].contains("/gone: "));
        assert!(errors[2].contains("/nested: "));
    }

    #[test]
    fn a_later_shader_beats_an_earlier_wallpaper() {
        let system = ("system", "[background]\nimage = \"/a.png\"\nblur = 9.0");
        let shader = ("user", "[background]\nshader = \"waves\"");
        let background = load(&[system, shader], &["system", "user"]).0.background;
        assert!(!background.has_image());
        assert_eq!(background.shader, "waves");
        assert_eq!(background.blur, 9.0);
        let dim = ("user", "[background]\ndim = 0.0");
        let background = load(&[system, dim], &["system", "user"]).0.background;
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
    fn parses_the_gear_placement() {
        let text = "[widgets.settings]\nanchor = \"top-left\"\nmargin = 48";
        let settings = Config::parse(text, None).unwrap().widgets.settings;
        assert_eq!(settings.anchor, Corner::TopLeft);
        assert_eq!(settings.margin, 48.0);
    }

    #[test]
    fn rejects_bad_values() {
        for bad in [
            "[colors]\naccent = \"blue\"",
            "[colors]\nacent = \"#ffffff\"",
            "[theme]\naccent = \"#ffffff\"",
            "[widgets.clock]\nformat = \"%Q\"",
            "[widgets.clock]\nanchor = \"input\"",
            "[widgets.input]\nanchor = \"clock\"",
            "[widgets.date]\nanchor = \"middle\"",
            "[widgets.date]\nshadow_blur = -1",
            "[widgets.labels.a]\nformat = \"%Q\"",
            "[widgets.labels.a]\nsize = 0",
            "[widgets.labels.a]\nformat = \"%H\"\ncommand = [\"date\"]",
            "[widgets.labels]\nformat = \"%H\"",
            "[widgets.date]\noffset = [1]",
            "[widgets.date]\noffset = [nan, 0]",
            "[widgets.date]\ncolor = \"blue\"",
            "[widgets.message]\nopacity = 1.5",
            "[widgets.username]\nweight = 0",
            "[widgets.input]\ntyping_indicator = \"spin\"",
            "[widgets.settings]\nanchor = \"center\"",
            "[widgets.settings]\nmargin = -1",
            "[widgets]\nscale = 0",
            "[lock]\npam_service = \"../passwd\"",
            "[lock]\npower_actions = [\"explode\"]",
            "[greeter]\ncommand = []",
            "[background]\nblur = -1.0",
            "[background]\ndim = nan",
            "[background]\nimage = \"wall.png\"",
        ] {
            assert!(Config::parse(bad, None).is_err(), "{bad}");
        }
    }
}
