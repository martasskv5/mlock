//! Prepares the configured backdrop off the UI thread, so that a large or broken wallpaper can
//! neither delay nor prevent locking.

use std::{fs::File, io::Read, path::Path, sync::mpsc, thread};

use anyhow::{Context, Result, anyhow, bail};
use mlock_core::config::BackgroundConfig;
use mlock_render::{Backdrop, shaders, wallpaper};

use smithay_client_toolkit::reexports::calloop::channel;

use crate::capture::Capture;

/// Keeps a wrong path from exhausting memory, which would kill the lockscreen.
const MAX_SHADER_BYTES: u64 = 256 * 1024;

pub struct Loaded {
    pub backdrop: Backdrop,
    /// The output that each of several images belongs to.
    pub outputs: Vec<String>,
    /// What to tell the user if something better was configured but is unusable.
    pub problem: Option<&'static str>,
}

/// Answers each configuration with its backdrop. Skips outdated configurations. `desktop` is what the
/// outputs showed before.
pub fn spawn(
    desktop: Vec<Capture>,
) -> Result<(mpsc::Sender<BackgroundConfig>, channel::Channel<Loaded>)> {
    let (requests, requests_rx) = mpsc::channel::<BackgroundConfig>();
    let (sender, receiver) = channel::channel();
    thread::Builder::new()
        .name("backdrop".into())
        .spawn(move || {
            while let Ok(config) = requests_rx.recv() {
                let config = requests_rx.try_iter().last().unwrap_or(config);
                if sender.send(load(&config, &desktop)).is_err() {
                    break;
                }
            }
        })?;
    Ok((requests, receiver))
}

/// Takes the first that works: the desktop, the wallpaper, the shader, the plain background.
fn load(config: &BackgroundConfig, desktop: &[Capture]) -> Loaded {
    let mut problem = None;
    if config.desktop {
        let (outputs, pictures): (Vec<_>, Vec<_>) = desktop
            .iter()
            .filter_map(|capture| {
                let picture = wallpaper::from_capture(capture.picture.clone(), config.blur)?;
                Some((capture.output.clone(), picture))
            })
            .unzip();
        if !pictures.is_empty() {
            return Loaded {
                backdrop: Backdrop::Images(pictures),
                outputs,
                problem,
            };
        }
        problem = Some("The desktop cannot be shown");
    }
    if config.has_image() {
        match wallpaper::load(&config.image, config.blur) {
            Ok(wallpaper) => {
                return Loaded {
                    backdrop: Backdrop::Images(vec![wallpaper]),
                    outputs: Vec::new(),
                    problem,
                };
            }
            Err(error) => {
                log::error!("{}: {error}", config.image.display());
                problem = problem.or(Some("The wallpaper cannot be shown"));
            }
        }
    }
    if config.has_shader() {
        match load_shader(&config.shader) {
            Ok(source) => {
                return Loaded {
                    backdrop: Backdrop::Shader(source),
                    outputs: Vec::new(),
                    problem,
                };
            }
            Err(error) => {
                log::error!("{error:#}");
                problem = problem.or(Some("The background shader cannot be shown"));
            }
        }
    }
    Loaded {
        backdrop: Backdrop::None,
        outputs: Vec::new(),
        problem,
    }
}

fn load_shader(name: &str) -> Result<String> {
    let source = shader_source(name)?;
    // The renderer checks again, but on the UI thread, where a parser panic is fatal.
    shaders::check(&source).map_err(|message| anyhow!("{name}: invalid shader: {message}"))?;
    Ok(source)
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
    fn falls_back_in_order_and_says_so() {
        let mut config = BackgroundConfig {
            desktop: true,
            ..BackgroundConfig::default()
        };
        let capture = |output: &str| Capture {
            output: output.into(),
            picture: wallpaper::Picture {
                rgba: vec![255; 16],
                width: 2,
                height: 2,
            },
        };
        let loaded = load(&config, &[capture("A"), capture("B")]);
        assert!(matches!(&loaded.backdrop, Backdrop::Images(images) if images.len() == 2));
        assert_eq!(loaded.outputs, ["A", "B"]);
        assert!(load(&config, &[]).problem.is_some());

        config.desktop = false;
        let loaded = load(&config, &[]);
        assert!(matches!(loaded.backdrop, Backdrop::None) && loaded.problem.is_none());

        config.shader = "waves".into();
        let loaded = load(&config, &[]);
        assert!(matches!(loaded.backdrop, Backdrop::Shader(_)) && loaded.problem.is_none());

        config.image = "/nonexistent.png".into();
        let loaded = load(&config, &[]);
        assert!(matches!(loaded.backdrop, Backdrop::Shader(_)) && loaded.problem.is_some());

        config.shader = "nope".into();
        let loaded = load(&config, &[]);
        assert!(matches!(loaded.backdrop, Backdrop::None) && loaded.problem.is_some());
    }
}
