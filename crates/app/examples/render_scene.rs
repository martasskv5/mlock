//! Renders UI states offscreen to PPM files in the given directory, without any window. A second
//! argument names a configuration file to use.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use mlock::labels;
use mlock_core::{
    AuthStep, BackdropInputs, Config, Key, PromptKind, SessionCapabilities, UiState,
    layout::{LiveTexts, build_scene},
    menu::{Choice, Item, Menu, Section},
    widgets::Corner,
};
use mlock_render::{Backdrop, Renderer, shaders, wallpaper};

fn main() -> Result<()> {
    let dir = PathBuf::from(
        std::env::args()
            .nth(1)
            .context("usage: render_scene DIR [CONFIG]")?,
    );
    let config = match std::env::args().nth(2) {
        Some(path) => {
            let (config, errors) = Config::load(&[path.as_ref()], std::env::home_dir().as_deref());
            ensure!(errors.is_empty(), "{errors:?}");
            config
        }
        None => Config::default(),
    };
    let mut outputs = BTreeMap::new();
    for (name, label) in &config.widgets.labels {
        if !label.command.is_empty() {
            let run = if label.multiline {
                labels::run_multiline
            } else {
                labels::run
            };
            let text = run(&label.command, Duration::from_secs(15))?;
            outputs.insert(name.clone(), text);
        }
    }
    let mut live = LiveTexts::now(&config.widgets, &outputs);
    let problems = live.load_figlets(&config.widgets, std::env::home_dir().as_deref());
    ensure!(problems.is_empty(), "{problems:?}");
    let mut renderer = Renderer::new()?;
    let no_menu = Menu::new(Vec::new());

    let prompt = || AuthStep::Prompt {
        kind: PromptKind::Secret,
        message: "Password: ".into(),
    };
    let (mut lock, _) = UiState::new(SessionCapabilities::LOCK, Some("alice".into()));
    lock.apply(prompt());
    (0..200).for_each(|_| lock.step(0.1));
    let mut save = |name: &str, state: &UiState, inputs, width, height| -> Result<()> {
        let scene = build_scene(
            state,
            (&no_menu, false),
            &config,
            &live,
            inputs,
            width,
            height,
        );
        let rgba = renderer.render_to_image(&scene, width, height)?;
        write_ppm(&dir.join(format!("{name}.ppm")), &rgba, width, height)
    };
    let plain = BackdropInputs::default();
    save("empty", &lock, plain, 1920, 1080)?;
    "hunter2"
        .chars()
        .for_each(|c| drop(lock.on_key(Key::Text(c))));
    // Lets a hidden field appear.
    (0..3).for_each(|_| lock.step(0.1));
    save("typing", &lock, plain, 1920, 1080)?;
    save("portrait", &lock, plain, 1080, 1920)?;
    lock.on_key(Key::Enter);
    lock.apply(AuthStep::Denied {
        message: "Authentication failed".into(),
    });
    lock.set_caps_lock(true);
    save("denied", &lock, plain, 1920, 1080)?;
    let (mut greeter, _) = UiState::new(SessionCapabilities::GREETER, None);
    (0..200).for_each(|_| greeter.step(0.1));
    save("greeter", &greeter, plain, 1920, 1080)?;

    let animated = BackdropInputs {
        time: 12.0,
        typing_energy: 0.0,
        dim: config.background.dim,
        image: 0,
    };
    for name in ["aurora", "waves", "starfield"] {
        let source = shaders::preset(name).context("missing preset")?;
        renderer.set_backdrop(Backdrop::Shader(source.into()))?;
        for (suffix, width, height) in [("", 1920, 1080), ("-portrait", 1080, 1920)] {
            let scene = build_scene(
                &greeter,
                (&no_menu, false),
                &config,
                &live,
                animated,
                width,
                height,
            );
            write_ppm(
                &dir.join(format!("{name}{suffix}.ppm")),
                &renderer.render_to_image(&scene, width, height)?,
                width,
                height,
            )?;
        }
    }
    // The settings popover, over the starfield and half open over it, in two corners.
    let mut settled = popover();
    let mut opening = popover();
    settled.move_focus(true);
    for _ in 0..200 {
        settled.step(0.01);
    }
    opening.step(0.08);
    let mut top_left = config.clone();
    top_left.widgets.settings.anchor = Corner::TopLeft;
    for (name, menu, config) in [
        ("popover", &settled, &config),
        ("popover-opening", &opening, &config),
        ("popover-top-left", &settled, &top_left),
    ] {
        let scene = build_scene(&greeter, (menu, true), config, &live, animated, 1920, 1080);
        write_ppm(
            &dir.join(format!("{name}.ppm")),
            &renderer.render_to_image(&scene, 1920, 1080)?,
            1920,
            1080,
        )?;
    }
    if config.background.has_image() {
        let start = std::time::Instant::now();
        let image = wallpaper::load(&config.background.image, config.background.blur)?;
        println!("wallpaper loaded in {:?}", start.elapsed());
        renderer.set_backdrop(Backdrop::Images(vec![image]))?;
        let mut save = |name: &str, state: &UiState| -> Result<()> {
            let menu = (&settled, false);
            let scene = build_scene(state, menu, &config, &live, animated, 1920, 1080);
            let rgba = renderer.render_to_image(&scene, 1920, 1080)?;
            write_ppm(&dir.join(format!("{name}.ppm")), &rgba, 1920, 1080)
        };
        (0..100).for_each(|_| lock.step(0.01));
        save("image", &lock)?;
        // The widgets enter, wait for a password, and leave.
        let (mut state, _) = UiState::new(SessionCapabilities::LOCK, Some("alice".into()));
        state.apply(prompt());
        for index in 0..5 {
            save(&format!("enter-{index}"), &state)?;
            (0..15).for_each(|_| state.step(0.01));
        }
        (0..200).for_each(|_| state.step(0.1));
        save("idle", &state)?;
        "hunter2"
            .chars()
            .for_each(|c| drop(state.on_key(Key::Text(c))));
        for name in ["opening", "open"] {
            (0..6).for_each(|_| state.step(0.01));
            save(name, &state)?;
            (0..30).for_each(|_| state.step(0.01));
        }
        state.on_key(Key::Enter);
        state.apply(AuthStep::Authenticated);
        state.leave();
        let part = config.animation.leave().as_secs_f32() / 4.0;
        for index in 0..4 {
            (0..10).for_each(|_| state.step(part / 10.0));
            save(&format!("leave-{index}"), &state)?;
        }
    }
    Ok(())
}

/// An opened popover with one long and one short section.
fn popover() -> Menu {
    let section = |title: &str, labels: &[&str]| Section {
        title: title.into(),
        items: labels
            .iter()
            .enumerate()
            .map(|(i, label)| Item {
                label: (*label).into(),
                choice: Choice::Session(i),
            })
            .collect(),
        selected: Some(1),
    };
    let users = [
        "alice", "bob", "carol", "dave", "erin", "frank", "grace", "heidi",
    ];
    let mut menu = Menu::new(vec![
        section("User", &users),
        section("Session", &["Hyprland", "Niri", "Weston"]),
    ]);
    menu.toggle();
    menu
}

fn write_ppm(path: &Path, rgba: &[u8], width: u32, height: u32) -> Result<()> {
    let mut ppm = format!("P6 {width} {height} 255\n").into_bytes();
    ppm.extend(
        rgba.as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2]]),
    );
    Ok(fs::write(path, ppm)?)
}
