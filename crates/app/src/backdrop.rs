//! Prepares the configured backdrop off the UI thread, so that a large or broken wallpaper can
//! neither delay nor prevent locking.

use std::{fs, path::Path, thread};

use anyhow::{Context, Result, bail};
use mlock_core::config::{BackgroundConfig, BackgroundKind};
use mlock_render::{Backdrop, shaders, wallpaper};
use smithay_client_toolkit::reexports::calloop::channel;

/// The channel closes without a message if there is nothing to show; failures are logged.
pub fn spawn(config: BackgroundConfig) -> Result<channel::Channel<Backdrop>> {
    let (sender, receiver) = channel::channel();
    thread::Builder::new()
        .name("backdrop".into())
        .spawn(move || match load(&config) {
            Ok(Backdrop::None) => {}
            // The UI may be gone already.
            Ok(backdrop) => drop(sender.send(backdrop)),
            Err(error) => log::error!("{error:#}; using the plain background"),
        })?;
    Ok(receiver)
}

fn load(config: &BackgroundConfig) -> Result<Backdrop> {
    Ok(match config.kind {
        BackgroundKind::Color => Backdrop::None,
        BackgroundKind::Image => {
            let wallpaper = wallpaper::load(&config.image, config.blur)
                .with_context(|| config.image.display().to_string())?;
            Backdrop::Image(wallpaper)
        }
        BackgroundKind::Shader => Backdrop::Shader(shader_source(&config.shader)?),
    })
}

fn shader_source(name: &str) -> Result<String> {
    if let Some(source) = shaders::preset(name) {
        return Ok(source.into());
    }
    if !Path::new(name).is_absolute() {
        bail!("`{name}` is neither a built-in shader nor an absolute path");
    }
    fs::read_to_string(name).with_context(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_presets_and_files() {
        assert!(shader_source("aurora").is_ok());
        assert!(shader_source("nope").is_err());
        assert!(shader_source("/nonexistent/x.wgsl").is_err());
        assert!(shader_source(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml")).is_ok());
    }

    #[test]
    fn plain_background_needs_nothing() {
        assert!(matches!(
            load(&BackgroundConfig::default()),
            Ok(Backdrop::None)
        ));
    }
}
