//! Prepares the configured backdrop off the UI thread, so that a large or broken wallpaper can
//! neither delay nor prevent locking.

use std::{fs::File, io::Read, path::Path, sync::mpsc, thread};

use anyhow::{Context, Result, anyhow, bail};
use mlock_core::config::{BackgroundConfig, BackgroundKind};
use mlock_render::{Backdrop, shaders, wallpaper};
use smithay_client_toolkit::reexports::calloop::channel;

/// Keeps a wrong path from exhausting memory, which would kill the lockscreen.
const MAX_SHADER_BYTES: u64 = 256 * 1024;

/// Answers each configuration with its backdrop, or an error. Skips outdated configurations.
pub fn spawn() -> Result<(
    mpsc::Sender<BackgroundConfig>,
    channel::Channel<Result<Backdrop>>,
)> {
    let (requests, requests_rx) = mpsc::channel::<BackgroundConfig>();
    let (sender, receiver) = channel::channel();
    thread::Builder::new()
        .name("backdrop".into())
        .spawn(move || {
            while let Ok(config) = requests_rx.recv() {
                let config = requests_rx.try_iter().last().unwrap_or(config);
                if sender.send(load(&config)).is_err() {
                    break;
                }
            }
        })?;
    Ok((requests, receiver))
}

fn load(config: &BackgroundConfig) -> Result<Backdrop> {
    Ok(match config.kind {
        BackgroundKind::Color => Backdrop::None,
        BackgroundKind::Image => {
            let wallpaper = wallpaper::load(&config.image, config.blur)
                .with_context(|| config.image.display().to_string())?;
            Backdrop::Image(wallpaper)
        }
        BackgroundKind::Shader => {
            let source = shader_source(&config.shader)?;
            // The renderer checks again, but on the UI thread, where a parser panic is fatal.
            shaders::check(&source)
                .map_err(|message| anyhow!("{}: invalid shader: {message}", config.shader))?;
            Backdrop::Shader(source)
        }
    })
}

fn shader_source(name: &str) -> Result<String> {
    if let Some(source) = shaders::preset(name) {
        return Ok(source.into());
    }
    if !Path::new(name).is_absolute() {
        bail!("`{name}` is neither a built-in shader nor an absolute path");
    }
    let mut source = String::new();
    File::open(name)
        .and_then(|file| file.take(MAX_SHADER_BYTES + 1).read_to_string(&mut source))
        .with_context(|| name.to_owned())?;
    if source.len() as u64 > MAX_SHADER_BYTES {
        bail!("{name} is too large for a shader");
    }
    Ok(source)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_presets_and_files() {
        assert!(shader_source("aurora").is_ok());
        assert!(shader_source("nope").is_err());
        assert!(shader_source("/nonexistent/x.wgsl").is_err());
        assert!(shader_source("/dev/zero").is_err());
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
