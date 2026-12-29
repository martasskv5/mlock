//! Renders UI states offscreen to PPM files in the given directory, without any window.

use std::{fs, path::PathBuf};

use anyhow::{Context, Result};
use mlock_core::{
    AuthStep, Config, Key, PromptKind, SessionCapabilities, UiState,
    clock::format_now,
    layout::{ClockText, build_scene},
};
use mlock_render::Renderer;

fn main() -> Result<()> {
    let dir = PathBuf::from(std::env::args().nth(1).context("usage: render_scene DIR")?);
    let config = Config::default();
    let clock = ClockText {
        time: format_now(&config.theme.clock_format).context("bad clock format")?,
        date: format_now(&config.theme.date_format).context("bad date format")?,
    };
    let mut renderer = Renderer::new()?;

    let prompt = || AuthStep::Prompt {
        kind: PromptKind::Secret,
        message: "Password: ".into(),
    };
    let (mut lock, _) = UiState::new(SessionCapabilities::LOCK, Some("alice".into()));
    lock.apply(prompt());
    let mut save = |name: &str, state: &UiState, width, height| -> Result<()> {
        let scene = build_scene(
            state,
            &config.theme,
            &clock,
            Default::default(),
            width,
            height,
        );
        let rgba = renderer.render_to_image(&scene, width, height)?;
        let mut ppm = format!("P6 {width} {height} 255\n").into_bytes();
        ppm.extend(
            rgba.as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[1], p[2]]),
        );
        fs::write(dir.join(format!("{name}.ppm")), ppm)?;
        Ok(())
    };
    save("empty", &lock, 1920, 1080)?;
    "hunter2"
        .chars()
        .for_each(|c| drop(lock.on_key(Key::Text(c))));
    save("typing", &lock, 1920, 1080)?;
    save("portrait", &lock, 1080, 1920)?;
    lock.on_key(Key::Enter);
    lock.apply(AuthStep::Denied {
        message: "Authentication failed".into(),
    });
    lock.set_caps_lock(true);
    save("denied", &lock, 1920, 1080)?;
    let (greeter, _) = UiState::new(SessionCapabilities::GREETER, None);
    save("greeter", &greeter, 1920, 1080)?;
    Ok(())
}
