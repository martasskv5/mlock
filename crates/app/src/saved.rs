//! Choices that outlive the process: who logged in last, and what was picked in the popover.

use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

use mlock_core::{
    SessionCapabilities,
    config::{BackgroundConfig, BackgroundKind},
};
use serde::{Deserialize, Serialize};

use crate::cli::Mode;

/// The greeter's user has no home directory.
const GREETER_DIR: &str = "/var/lib/mlock";

/// A choice that replaces a configured value, until that value is changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Override<T> {
    choice: T,
    configured: T,
}

impl<T: PartialEq + Clone> Override<T> {
    /// `None` if the choice is what the configuration says anyway.
    pub fn new(choice: &T, configured: &T) -> Option<Self> {
        (choice != configured).then(|| Self {
            choice: choice.clone(),
            configured: configured.clone(),
        })
    }

    /// The choice, unless the configuration has been changed since.
    pub fn get(&self, configured: &T) -> Option<&T> {
        (self.configured == *configured).then_some(&self.choice)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    /// Who logged in last.
    pub user: Option<String>,
    /// Command of the session.
    pub session: Option<Override<Vec<String>>>,
    /// See [`background_key`].
    pub background: Option<Override<String>>,
}

impl Saved {
    /// Never fails: without a readable file nothing is remembered.
    pub fn load(mode: Mode) -> Self {
        path(mode).map_or_else(Self::default, |path| Self::load_from(&path))
    }

    fn load_from(path: &Path) -> Self {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    log::warn!("{}: {error}", path.display());
                }
                return Self::default();
            }
        };
        toml::from_str(&text).unwrap_or_else(|error| {
            log::warn!("{}: {error}", path.display());
            Self::default()
        })
    }

    /// Does nothing in the preview.
    pub fn store(&self, mode: Mode) -> io::Result<()> {
        if matches!(mode, Mode::Preview(_)) {
            return Ok(());
        }
        let path = path(mode).ok_or_else(|| io::Error::other("no home directory"))?;
        self.store_to(&path)
    }

    fn store_to(&self, path: &Path) -> io::Result<()> {
        let text = toml::to_string(self).map_err(io::Error::other)?;
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        // Renamed into place, so that a crash cannot leave half a file.
        let temporary = path.with_extension("tmp");
        fs::write(&temporary, text)?;
        fs::rename(&temporary, path)
    }
}

/// Identifies a background, however it is blurred or dimmed.
pub fn background_key(config: &BackgroundConfig) -> String {
    match config.kind {
        BackgroundKind::Color => "color".into(),
        BackgroundKind::Image => "image".into(),
        BackgroundKind::Shader => format!("shader:{}", config.shader),
    }
}

fn path(mode: Mode) -> Option<PathBuf> {
    let absolute = |name| {
        env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let dir = if let Some(dir) = absolute("XDG_STATE_HOME") {
        dir.join("mlock")
    } else if mode.capabilities() == SessionCapabilities::GREETER {
        GREETER_DIR.into()
    } else {
        absolute("HOME")?.join(".local/state/mlock")
    };
    Some(dir.join("state.toml"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survives_a_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new/state.toml");
        assert_eq!(Saved::load_from(&path), Saved::default());
        let saved = Saved {
            user: Some("ann".into()),
            session: Override::new(&vec!["niri".into()], &vec!["sway".into(), "-d".into()]),
            background: Override::new(&"shader:waves".into(), &"color".into()),
        };
        saved.store_to(&path).unwrap();
        assert_eq!(Saved::load_from(&path), saved);
        Saved::default().store_to(&path).unwrap();
        assert_eq!(Saved::load_from(&path), Saved::default());
    }

    #[test]
    fn a_broken_file_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.toml");
        fs::write(&path, "user = [").unwrap();
        assert_eq!(Saved::load_from(&path), Saved::default());
        assert_eq!(Saved::load_from(dir.path()), Saved::default());
    }

    #[test]
    fn changing_the_configuration_beats_an_older_choice() {
        let choice = Override::new(&"image", &"color").unwrap();
        assert_eq!(choice.get(&"color"), Some(&"image"));
        assert_eq!(choice.get(&"shader:waves"), None);
        assert_eq!(Override::new(&"color", &"color"), None);
    }
}
