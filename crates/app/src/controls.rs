//! What the settings popover lists, and the controls that reach outside the process.

use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    thread,
};

use mlock_core::{
    Config, SessionCapabilities, accounts,
    config::{BackgroundConfig, PowerAction},
    menu::{Choice, Item, Section},
};
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use xkbcommon::xkb;

use crate::{saved::background_key, sessions::Launch};

/// Where [`sections`] puts the keyboard layouts, which are only known later.
pub const LAYOUT_SECTION: usize = 1;

/// A titled variant of the configured background.
pub struct Preset {
    label: String,
    pub config: BackgroundConfig,
}

/// Returns the backgrounds to choose from and the index of the configured one.
pub fn presets(config: &BackgroundConfig) -> (Vec<Preset>, usize) {
    let mut presets = vec![Preset {
        label: "Plain colour".into(),
        config: BackgroundConfig {
            desktop: false,
            video: PathBuf::new(),
            image: PathBuf::new(),
            shader: String::new(),
            ..config.clone()
        },
    }];
    if config.desktop {
        presets.push(Preset {
            label: "Desktop".into(),
            // Keeps the others to fall back to.
            config: config.clone(),
        });
    }
    if config.has_video() {
        presets.push(Preset {
            label: "Video".into(),
            config: BackgroundConfig {
                desktop: false,
                ..config.clone()
            },
        });
    }
    if config.has_image() {
        presets.push(Preset {
            label: "Wallpaper".into(),
            config: BackgroundConfig {
                desktop: false,
                video: PathBuf::new(),
                ..config.clone()
            },
        });
    }
    let mut shaders = vec![
        ("Aurora".into(), "aurora"),
        ("Waves".into(), "waves"),
        ("Starfield".into(), "starfield"),
    ];
    if config.has_shader() && !shaders.iter().any(|(_, name)| *name == config.shader) {
        let name = Path::new(&config.shader).file_stem().unwrap_or_default();
        shaders.push((name.to_string_lossy().into_owned(), &config.shader));
    }
    presets.extend(shaders.into_iter().map(|(label, shader)| Preset {
        label,
        config: BackgroundConfig {
            desktop: false,
            video: PathBuf::new(),
            image: PathBuf::new(),
            shader: shader.into(),
            ..config.clone()
        },
    }));
    let key = background_key(config);
    let selected = presets
        .iter()
        .position(|p| background_key(&p.config) == key)
        .unwrap_or(0);
    (presets, selected)
}

fn indexed<'a>(
    title: &str,
    labels: impl Iterator<Item = &'a String>,
    choice: fn(usize) -> Choice,
    selected: usize,
) -> Section {
    Section {
        title: title.into(),
        items: labels
            .enumerate()
            .map(|(i, label)| Item {
                label: label.clone(),
                choice: choice(i),
            })
            .collect(),
        selected: Some(selected),
    }
}

/// The greeter picks who logs in to what; the lockscreen belongs to one session and only offers
/// quick controls.
pub fn sections(
    capabilities: SessionCapabilities,
    config: &Config,
    (sessions, session): (&[Launch], usize),
    (presets, preset): (&[Preset], usize),
) -> Vec<Section> {
    let mut sections = Vec::new();
    if capabilities.can_switch_user {
        sections.push(Section {
            title: "User".into(),
            items: accounts::load()
                .into_iter()
                .map(|user| Item {
                    label: if user.display_name == user.name {
                        user.name.clone()
                    } else {
                        format!("{} ({})", user.display_name, user.name)
                    },
                    choice: Choice::User(user.name),
                })
                .collect(),
            selected: None,
        });
    }
    if capabilities.can_switch_session {
        let labels = sessions.iter().map(|s| &s.label);
        sections.push(indexed("Session", labels, Choice::Session, session));
    }
    if capabilities == SessionCapabilities::LOCK {
        let labels = presets.iter().map(|p| &p.label);
        sections.push(indexed("Background", labels, Choice::Background, preset));
        sections.push(Section::default());
        sections.push(Section {
            title: "Power".into(),
            items: config
                .lock
                .power_actions
                .iter()
                .map(|&action| Item {
                    label: action.label().into(),
                    choice: Choice::Power(action),
                })
                .collect(),
            selected: None,
        });
    }
    sections
}

/// Wayland clients cannot change the layout themselves, so this asks the compositor's own tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutSwitcher {
    Hyprland,
    Niri,
}

impl LayoutSwitcher {
    pub fn detect() -> Option<Self> {
        let is_set = |name| std::env::var_os(name).is_some_and(|v| !v.is_empty());
        if is_set("NIRI_SOCKET") {
            Some(Self::Niri)
        } else if is_set("HYPRLAND_INSTANCE_SIGNATURE") {
            Some(Self::Hyprland)
        } else {
            None
        }
    }

    /// Failures are reported through `notices`.
    pub fn switch(self, group: u32, notices: Sender<String>) {
        let group = group.to_string();
        let args: &[&str] = match self {
            Self::Hyprland => &["hyprctl", "switchxkblayout", "all", &group],
            Self::Niri => &["niri", "msg", "action", "switch-layout", &group],
        };
        run(args, "Cannot switch the keyboard layout", notices);
    }
}

/// The section for [`LAYOUT_SECTION`]; empty unless there is something to choose.
pub fn layout_section(names: &[String], active: u32) -> Section {
    if names.len() < 2 {
        return Section::default();
    }
    indexed(
        "Keyboard layout",
        names.iter(),
        |i| Choice::KeyboardLayout(i as u32),
        active as usize,
    )
}

pub fn layout_names(keymap: String) -> Vec<String> {
    let context = xkb::Context::new(xkb::CONTEXT_NO_DEFAULT_INCLUDES);
    let keymap = xkb::Keymap::new_from_string(
        &context,
        keymap,
        xkb::KEYMAP_FORMAT_TEXT_V1,
        xkb::KEYMAP_COMPILE_NO_FLAGS,
    );
    let Some(keymap) = keymap else {
        return Vec::new();
    };
    // Not `Keymap::layouts`, which crashes on a layout without a name.
    (0..keymap.num_layouts())
        .map(|i| match keymap.layout_get_name(i) {
            "" => format!("Layout {}", i + 1),
            name => name.to_owned(),
        })
        .collect()
}

pub fn power(action: PowerAction, notices: Sender<String>) {
    let verb = match action {
        PowerAction::Suspend => "suspend",
        PowerAction::Reboot => "reboot",
        PowerAction::Poweroff => "poweroff",
    };
    // A polkit prompt could not be answered here.
    let args = ["systemctl", "--no-ask-password", verb];
    run(&args, &format!("Cannot {verb}"), notices);
}

/// Whether a command is still running.
static IS_BUSY: AtomicBool = AtomicBool::new(false);

/// Runs a command without blocking the UI. Ignored while another one runs, so that repeated clicks
/// cannot pile up processes.
pub fn run(args: &[&str], error: &str, notices: Sender<String>) {
    if IS_BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    let mut command = Command::new(args[0]);
    command.args(&args[1..]);
    let error = error.to_owned();
    let result = thread::Builder::new()
        .name("control".into())
        .spawn(move || {
            let output = command.output();
            IS_BUSY.store(false, Ordering::Release);
            let problem = match output {
                Ok(output) if output.status.success() => return,
                Ok(output) => String::from_utf8_lossy(&output.stderr).trim().to_owned(),
                Err(error) => error.to_string(),
            };
            log::error!("{error}: {problem}");
            // The UI may be gone already.
            drop(notices.send(error));
        });
    if let Err(error) = result {
        IS_BUSY.store(false, Ordering::Release);
        log::error!("cannot start a thread: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(section: &Section) -> Vec<&str> {
        section.items.iter().map(|i| i.label.as_str()).collect()
    }

    #[test]
    fn lists_presets_and_finds_the_configured_one() {
        let config = BackgroundConfig {
            shader: "/etc/mlock/rain.wgsl".into(),
            ..Default::default()
        };
        let (presets, selected) = presets(&config);
        let labels: Vec<_> = presets.iter().map(|p| p.label.as_str()).collect();
        assert_eq!(
            labels,
            ["Plain colour", "Aurora", "Waves", "Starfield", "rain"]
        );
        assert_eq!(selected, 4);
        assert_eq!(presets[4].config, config);

        // A wallpaper comes first and keeps the shader for the case that it is unusable.
        let config = BackgroundConfig {
            image: "/a.png".into(),
            ..config
        };
        let (presets, selected) = super::presets(&config);
        assert_eq!((presets.len(), selected), (6, 1));
        assert_eq!(presets[1].config, config);

        let config = BackgroundConfig {
            desktop: true,
            ..config
        };
        let (presets, selected) = super::presets(&config);
        assert_eq!((presets.len(), selected), (7, 1));
        assert!(presets[1].config == config && !presets[2].config.desktop);
    }

    #[test]
    fn modes_offer_only_their_own_controls() {
        let config = Config::default();
        let (presets, preset) = presets(&config.background);
        let launch = Launch {
            label: "Niri".into(),
            command: vec!["niri-session".into()],
            env: Vec::new(),
        };
        let build = |capabilities| {
            sections(
                capabilities,
                &config,
                (std::slice::from_ref(&launch), 0),
                (&presets, preset),
            )
        };
        let lock = build(SessionCapabilities::LOCK);
        assert!(
            !lock
                .iter()
                .flat_map(|s| &s.items)
                .any(|i| matches!(i.choice, Choice::User(_) | Choice::Session(_)))
        );
        assert!(lock[LAYOUT_SECTION].items.is_empty());
        assert_eq!(labels(&lock[2]), ["Suspend"]);
        let greeter = build(SessionCapabilities::GREETER);
        assert_eq!(greeter.len(), 2);
        assert_eq!(labels(&greeter[1]), ["Niri"]);
    }

    #[test]
    fn reads_layout_names_from_the_keymap() {
        let keymap = "xkb_keymap {
            xkb_keycodes { minimum = 8; maximum = 255; <A> = 9; };
            xkb_types { type \"ONE_LEVEL\" { modifiers = none; level_name[1] = \"Any\"; }; };
            xkb_compatibility { };
            xkb_symbols { name[1] = \"English (US)\"; name[2] = \"Slovak\";
                key <A> { [a], [b] }; };
        };";
        let names = layout_names(keymap.into());
        assert_eq!(names, ["English (US)", "Slovak"]);
        let unnamed = keymap.replace("name[2] = \"Slovak\";", "");
        assert_eq!(layout_names(unnamed), ["English (US)", "Layout 2"]);
        assert_eq!(layout_section(&names, 1).selected, Some(1));
        assert!(layout_section(&names[..1], 0).items.is_empty());
        assert!(layout_names("nonsense".into()).is_empty());
    }
}
