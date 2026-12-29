//! Configuration shared by `--lock`, `--greeter` and `--preview`.

use std::{
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use serde::Deserialize;

use crate::{colors::Colors, motion::AnimationConfig, widgets::Widgets};

/// Enough for config.toml, theme.toml, a theme and its parts.
const MAX_INCLUDE_DEPTH: usize = 5;

pub const CONFIG_PATH: &str = "/etc/mlock/config.toml";

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// More files, relative to the one that names them, which overrides them. Empty after loading.
    pub include: Vec<PathBuf>,
    pub background: BackgroundConfig,
    pub colors: Colors,
    pub animation: AnimationConfig,
    pub widgets: Widgets,
    pub lock: LockConfig,
    pub greeter: GreeterConfig,
}

/// The first that is set and can be loaded is shown: `desktop`, `video`, `image`, `shader`,
/// `colors.background`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BackgroundConfig {
    /// What was on the screen before locking.
    pub desktop: bool,
    /// Path of a video, played by `ffmpeg`; empty for none.
    pub video: PathBuf,
    /// Decode the video on the GPU if that can; it saves work but takes more memory.
    pub gpu_video: bool,
    /// Path of a wallpaper; empty for none.
    pub image: PathBuf,
    /// Blur radius of the desktop, video or wallpaper in pixels at 1080p; `0` keeps it sharp.
    pub blur: f32,
    /// Fades the backdrop towards `colors.background`, `0.0..=1.0`.
    pub dim: f32,
    /// A built-in shader name, or the absolute path of a `.wgsl` file; empty for none.
    pub shader: String,
    /// Freeze the shader or video after this many seconds without input; `0` never does.
    pub pause_after: u32,
}

impl Default for BackgroundConfig {
    fn default() -> Self {
        Self {
            desktop: false,
            video: PathBuf::new(),
            gpu_video: true,
            image: PathBuf::new(),
            blur: 0.0,
            dim: 0.3,
            shader: String::new(),
            pause_after: 60,
        }
    }
}

impl BackgroundConfig {
    /// Whether there is nothing but `colors.background`.
    pub fn is_plain(&self) -> bool {
        !(self.desktop || self.has_video() || self.has_image() || self.has_shader())
    }

    pub fn has_video(&self) -> bool {
        !self.video.as_os_str().is_empty()
    }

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
    #[error("too many files including each other; does one include itself?")]
    IncludeDepth,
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
            let Some(layer) = read_tree(path, home, 0, &mut errors) else {
                continue;
            };
            if layer.has_theme {
                // A theme replaces the look of the earlier files instead of mixing with it.
                for section in ["animation", "background", "colors", "widgets"] {
                    merged.remove(section);
                }
            }
            merge_layer(&mut merged, layer.table);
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
            background.video = expand_home(&background.video, Some(home));
            if let Some(rest) = background.shader.strip_prefix("~/") {
                background.shader = home.join(rest).to_string_lossy().into_owned();
            }
            for figlet in self.widgets.figlets_mut() {
                if let Some(rest) = figlet.strip_prefix("~/") {
                    *figlet = home.join(rest).to_string_lossy().into_owned();
                }
            }
            for image in self.widgets.images.values_mut() {
                image.path = expand_home(&image.path, Some(home));
            }
        }
        self.validate()?;
        Ok(self)
    }

    fn validate(&self) -> Result<(), ConfigError> {
        let invalid = |message: String| Err(ConfigError::Invalid(message));
        let animation = &self.animation;
        for (name, value, max) in [
            ("speed", animation.speed, 100.0),
            ("background", animation.background as f32, 10_000.0),
            // Nobody should have to wait long for their session.
            ("leave", animation.leave as f32, 2000.0),
        ] {
            if !(0.0..=max).contains(&value) || (name == "speed" && value > 0.0 && value < 0.1) {
                return Err(ConfigError::Invalid(format!(
                    "animation.{name} must be between {} and {max}",
                    if name == "speed" { "0.1 (or 0)" } else { "0" },
                )));
            }
        }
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
        if background.has_video() && !background.video.is_absolute() {
            return invalid("background.video must be an absolute path".into());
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

/// A file together with what it includes.
struct Layer {
    table: toml::Table,
    /// Whether any included file could be read.
    has_theme: bool,
}

/// Returns `None` if the file itself is unusable. Reports all mistakes, but not that a file nobody
/// includes is missing.
fn read_tree(
    path: &Path,
    home: Option<&Path>,
    depth: usize,
    errors: &mut Vec<ConfigError>,
) -> Option<Layer> {
    if depth > MAX_INCLUDE_DEPTH {
        errors.push(ConfigError::IncludeDepth.in_file(path));
        return None;
    }
    let (own, include) = match read_layer(path, home) {
        Ok(layer) => layer,
        Err(ConfigError::Read(e)) if depth == 0 && e.kind() == io::ErrorKind::NotFound => {
            return None;
        }
        Err(error) => {
            errors.push(error.in_file(path));
            return None;
        }
    };
    let dir = path.parent().unwrap_or(Path::new(""));
    let mut layer = Layer {
        table: toml::Table::new(),
        has_theme: false,
    };
    for path in include {
        let path = dir.join(expand_home(&path, home));
        if let Some(included) = read_tree(&path, home, depth + 1, errors) {
            merge_layer(&mut layer.table, included.table);
            // A file of nothing but broken includes is no theme.
            layer.has_theme |= included.has_theme || !layer.table.is_empty();
        }
    }
    merge_layer(&mut layer.table, own);
    Some(layer)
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
    const KINDS: [&str; 4] = ["desktop", "video", "image", "shader"];
    let sets = |key: &&str| over.get("background").and_then(|b| b.get(*key)).is_some();
    if KINDS.iter().any(sets)
        && let Some(toml::Value::Table(background)) = merged.get_mut("background")
    {
        for key in KINDS {
            background.remove(key);
        }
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
            let (_, errors) = Config::load(&[&entry.unwrap().path()], None);
            assert!(errors.is_empty(), "{errors:?}");
        }
    }

    const REFERENCE: &str = include_str!("../../../docs/configuration.md");

    #[test]
    fn examples_in_the_docs_are_valid() {
        let guide = include_str!("../../../docs/themes.md");
        let mut count = 0;
        for text in [guide, REFERENCE] {
            for block in text.split("```toml\n").skip(1) {
                let example = block.split("```").next().unwrap();
                let parsed = Config::parse(example, Some(Path::new("/home/ann")));
                assert!(parsed.is_ok(), "{parsed:?} in:\n{example}");
                count += 1;
            }
        }
        assert!(count > 10);
    }

    #[test]
    fn the_reference_has_every_option_with_its_default() {
        // From a heading up to the next one of any level.
        let section = |heading: &str| {
            let start = REFERENCE.find(&format!("# {heading}\n")).expect(heading);
            let text = &REFERENCE[start + 2..];
            &text[..text.find("\n#").unwrap_or(text.len())]
        };
        let documents = |text: &str, key: &str| text.contains(&format!("| `{key}` |"));
        let common = section("Common options");
        let shipped: toml::Table = [
            include_str!("../../../dist/config.toml"),
            include_str!("../../../dist/themes/default.toml"),
        ]
        .into_iter()
        .flat_map(|text| toml::from_str::<toml::Table>(text).unwrap())
        .collect();
        let sections = ["lock", "greeter", "background", "colors", "animation"];
        for name in sections {
            let text = section(&format!("`[{name}]`"));
            for (key, value) in shipped[name].as_table().unwrap() {
                let row = format!("| `{key}` | `{value}` |");
                assert!(text.contains(&row), "{name}: {row}");
            }
        }
        for (name, value) in shipped["widgets"].as_table().unwrap() {
            let Some(options) = value.as_table().filter(|_| name != "axes") else {
                let row = format!("| `{name}` | `{value}` |").replace("{  }", "{}");
                assert!(section("`[widgets]`").contains(&row), "{row}");
                continue;
            };
            let heading = match name.as_str() {
                "clock" | "date" => "`[widgets.clock]` and `[widgets.date]`".to_owned(),
                _ => format!("`[widgets.{name}]`"),
            };
            let text = section(&heading);
            let is_text = !matches!(name.as_str(), "input" | "settings" | "music");
            for (key, value) in options {
                let known = documents(text, key) || is_text && documents(common, key);
                assert!(known, "{name}.{key}");
                if !is_text && !matches!(key.as_str(), "enter" | "axes") {
                    let row = format!("| `{key}` | `{value}` |");
                    assert!(text.contains(&row), "{name}: {row}");
                }
            }
        }
    }

    #[test]
    fn shipped_files_name_every_option() {
        let count = |text: &str| {
            let table: toml::Table = toml::from_str(text).unwrap();
            table["widgets"].as_table().unwrap().clone()
        };
        let shipped = count(include_str!("../../../dist/themes/default.toml"));
        for (name, options) in [
            ("clock", 21),
            ("date", 21),
            ("username", 20),
            ("message", 22),
            ("input", 27),
            ("settings", 13),
            ("music", 22),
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
    fn a_theme_replaces_the_look_of_earlier_files() {
        let files = [
            ("system", "include = [\"a\"]\n[lock]\npam_service = \"x\""),
            (
                "a",
                "[widgets.labels.extra]\nformat = \"%H\"\n[widgets]\nscale = 2",
            ),
            ("user", "include = [\"theme\"]"),
            ("theme", "include = [\"b\"]"),
            ("b", "[widgets]\nopacity = 0.5"),
            ("broken", "include = [\"gone\"]"),
            ("tweak", "[widgets]\nopacity = 0.5"),
        ];
        let (config, errors) = load(&files, &["system", "user"]);
        assert!(errors.is_empty(), "{errors:?}");
        assert!(config.widgets.labels.is_empty());
        assert_eq!((config.widgets.scale, config.widgets.opacity), (1.0, 0.5));
        assert_eq!(config.lock.pam_service, "x");
        let (config, errors) = load(&files, &["system", "broken"]);
        assert_eq!((config.widgets.scale, errors.len()), (2.0, 1));
        let config = load(&files, &["system", "tweak"]).0;
        assert_eq!((config.widgets.scale, config.widgets.opacity), (2.0, 0.5));
    }

    #[test]
    fn only_the_file_with_a_mistake_is_left_out() {
        let files = [
            (
                "main",
                "include = [\"colors\", \"widgets\", \"gone\", \"loop\"]\n[background]\ndim = 0.5",
            ),
            ("colors", "[colors]\nacent = \"#ffffff\""),
            ("widgets", "[widgets]\nscale = 2"),
            ("loop", "include = [\"loop\"]\n[widgets]\nopacity = 0.5"),
        ];
        let (config, errors) = load(&files, &["main"]);
        assert_eq!(config.background.dim, 0.5);
        assert_eq!(config.widgets.scale, 2.0);
        assert_eq!(config.colors, Colors::default());
        assert_eq!(errors.len(), 3, "{errors:?}");
        assert!(errors[0].contains("/colors: ") && errors[0].contains("line 2"));
        assert!(errors[1].contains("/gone: "));
        assert!(errors[2].contains("/loop: ") && errors[2].contains("include itself"));
        assert_eq!(config.widgets.opacity, 0.5);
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
        let desktop = ("system", "[background]\ndesktop = true");
        let background = load(&[desktop, shader], &["system", "user"]).0.background;
        assert!(!background.desktop);
        let video = ("user", "[background]\nvideo = \"/a.mp4\"");
        let background = load(&[system, video], &["system", "user"]).0.background;
        assert!(background.has_video() && !background.has_image());
        assert!(!background.is_plain());
    }

    #[test]
    fn expands_the_home_directory() {
        let text = "[background]\nimage = \"~/a.png\"\nvideo = \"~/a.mp4\"\nshader = \"~/b.wgsl\"\n\
                    [widgets.images.a]\npath = \"~/c.png\"";
        let config = Config::parse(text, Some(Path::new("/home/ann"))).unwrap();
        assert_eq!(config.background.image, Path::new("/home/ann/a.png"));
        assert_eq!(config.background.video, Path::new("/home/ann/a.mp4"));
        assert_eq!(config.background.shader, "/home/ann/b.wgsl");
        assert_eq!(
            config.widgets.images["a"].path,
            Path::new("/home/ann/c.png")
        );
        assert!(Config::parse(text, None).is_err());
    }

    #[test]
    fn font_axes_of_a_widget_add_to_the_common_ones() {
        let text = "[widgets]\naxes = { ROND = 100, GRAD = 1 }\n\
                    [widgets.clock]\naxes = { GRAD = 50, opsz = 14.5 }";
        let widgets = Config::parse(text, None).unwrap().widgets;
        let axes: Vec<_> = widgets.axes(&widgets.clock.axes).iter().collect();
        assert_eq!(
            axes,
            [(*b"GRAD", 50.0), (*b"ROND", 100.0), (*b"opsz", 14.5)]
        );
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
            "[widgets.date]\nmonitors = \"DP-1\"",
            "[widgets.music]\nanchor = \"clock\"",
            "[widgets.music]\nwidth = 100",
            "[widgets.images.a]\nwidth = 50",
            "[widgets.images.a]\npath = \"a.png\"",
            "[widgets.images.a]\npath = \"/a.png\"\ncommand = [\"x\"]",
            "[widgets.images.a]\npath = \"/a.png\"\nheight = 0",
            "[background]\ndesktop = 1",
            "[widgets.shapes.a]\nwidth = 0",
            "[widgets.shapes]\nwidth = 10",
            "[widgets.clock]\nfiglet = \"fonts/a.flf\"",
            "[widgets.clock]\nline_height = 0",
            "[widgets.clock]\nletter_spacing = -1",
            "[widgets.clock]\ntext_align = \"top\"",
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
            "[widgets]\naxes = { round = 1 }",
            "[widgets]\naxes = { wght = 400 }",
            "[widgets.clock]\naxes = { ROND = inf }",
            "[widgets.clock]\naxes = { ROND = \"1\" }",
            "[widgets.clock.enter]\neffect = \"spin\"",
            "[widgets.clock.enter]\ndistance = -1",
            "[widgets.clock.enter]\nscale = -1",
            "[widgets.input]\nglass = true",
            "[animation]\nspeed = -1",
            "[animation]\nspeed = 0.01",
            "[animation]\nleave = 5000",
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
