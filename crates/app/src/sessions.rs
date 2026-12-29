//! The sessions the greeter offers, and how greetd has to start them.

use std::{
    ffi::OsStr,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

use mlock_core::{
    config::GreeterConfig,
    sessions::{self, Session, SessionKind},
};

/// What `greetd_ipc::Request::StartSession` needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub label: String,
    pub command: Vec<String>,
    pub env: Vec<String>,
}

/// Returns the installed sessions and the index of the one `greeter.command` names. If none
/// matches, that command becomes an entry of its own. Never empty.
pub fn load(config: &GreeterConfig) -> (Vec<Launch>, usize) {
    let path = std::env::var_os("PATH").unwrap_or_default();
    offer(sessions::load(), config, |program| {
        is_installed(program, &path)
    })
}

fn offer(
    sessions: Vec<Session>,
    config: &GreeterConfig,
    is_installed: impl Fn(&str) -> bool,
) -> (Vec<Launch>, usize) {
    let mut selected = None;
    let mut launches = Vec::new();
    for session in sessions {
        if session.kind == SessionKind::X11 && config.x11_wrapper.is_empty() {
            continue;
        }
        let wrapper: &[String] = match session.kind {
            SessionKind::Wayland => &[],
            SessionKind::X11 => &config.x11_wrapper,
        };
        let program = wrapper.first().unwrap_or(&session.command[0]);
        let needed = [
            Some(program),
            Some(&session.command[0]),
            session.try_exec.as_ref(),
        ];
        if needed.into_iter().flatten().any(|p| !is_installed(p)) {
            continue;
        }
        if selected.is_none() && is_same_command(&session.command, &config.command) {
            selected = Some(launches.len());
        }
        let (kind, suffix) = match session.kind {
            SessionKind::Wayland => ("wayland", ""),
            SessionKind::X11 => ("x11", " (X11)"),
        };
        let mut env = vec![
            format!("XDG_SESSION_TYPE={kind}"),
            format!("XDG_SESSION_DESKTOP={}", session.id),
        ];
        if !session.desktop_names.is_empty() {
            env.push(format!(
                "XDG_CURRENT_DESKTOP={}",
                session.desktop_names.join(":")
            ));
        }
        // Later entries win.
        env.extend_from_slice(&config.env);
        launches.push(Launch {
            label: session.name + suffix,
            command: [wrapper, &session.command].concat(),
            env,
        });
    }
    let selected = selected.unwrap_or_else(|| {
        launches.insert(
            0,
            Launch {
                label: format!("Default ({})", file_name(&config.command[0])),
                command: config.command.clone(),
                env: config.env.clone(),
            },
        );
        0
    });
    (launches, selected)
}

/// Compares the program by name only, because session files often use absolute paths.
fn is_same_command(a: &[String], b: &[String]) -> bool {
    file_name(&a[0]) == file_name(&b[0]) && a[1..] == b[1..]
}

fn file_name(program: &str) -> &str {
    program.rsplit('/').next().unwrap_or(program)
}

fn is_installed(program: &str, path: &OsStr) -> bool {
    let is_executable = |path: PathBuf| {
        path.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    if program.contains('/') {
        return is_executable(Path::new(program).into());
    }
    !program.is_empty() && std::env::split_paths(path).any(|dir| is_executable(dir.join(program)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(id: &str, kind: SessionKind, command: &str) -> Session {
        Session {
            id: id.into(),
            name: id.to_uppercase(),
            kind,
            command: command.split(' ').map(Into::into).collect(),
            desktop_names: vec![id.into(), "wlroots".into()],
            try_exec: None,
        }
    }

    #[test]
    fn preselects_the_configured_command() {
        let sessions = vec![
            session("niri", SessionKind::Wayland, "niri-session"),
            session("hyprland", SessionKind::Wayland, "/usr/bin/start-hyprland"),
        ];
        let config = GreeterConfig {
            env: vec!["A=1".into()],
            ..Default::default()
        };
        let (launches, selected) = offer(sessions, &config, |_| true);
        assert_eq!((launches.len(), selected), (2, 1));
        assert_eq!(launches[1].command, ["/usr/bin/start-hyprland"]);
        assert_eq!(
            launches[1].env,
            [
                "XDG_SESSION_TYPE=wayland",
                "XDG_SESSION_DESKTOP=hyprland",
                "XDG_CURRENT_DESKTOP=hyprland:wlroots",
                "A=1"
            ]
        );
    }

    #[test]
    fn unlisted_command_gets_its_own_entry() {
        let (launches, selected) = offer(Vec::new(), &GreeterConfig::default(), |_| true);
        assert_eq!(selected, 0);
        assert_eq!(launches[0].label, "Default (start-hyprland)");
        assert_eq!(launches[0].command, ["start-hyprland"]);
    }

    #[test]
    fn x11_sessions_are_wrapped_and_need_the_wrapper() {
        let sessions = || vec![session("i3", SessionKind::X11, "i3 -a")];
        let config = GreeterConfig::default();
        let (launches, _) = offer(sessions(), &config, |_| true);
        assert_eq!(launches[1].command, ["startx", "/usr/bin/env", "i3", "-a"]);
        assert_eq!(launches[1].env[0], "XDG_SESSION_TYPE=x11");
        let (launches, _) = offer(sessions(), &config, |program| program != "startx");
        assert_eq!(launches.len(), 1);
        let config = GreeterConfig {
            x11_wrapper: Vec::new(),
            ..config
        };
        assert_eq!(offer(sessions(), &config, |_| true).0.len(), 1);
    }

    #[test]
    fn hides_sessions_whose_try_exec_is_missing() {
        let mut niri = session("niri", SessionKind::Wayland, "env niri");
        niri.try_exec = Some("niri".into());
        let (launches, _) = offer(vec![niri], &GreeterConfig::default(), |p| p != "niri");
        assert_eq!(launches.len(), 1);
    }

    #[test]
    fn looks_programs_up_like_a_shell() {
        let path = OsStr::new("/nonexistent:/usr/bin");
        assert!(is_installed("env", path));
        assert!(is_installed("/usr/bin/env", OsStr::new("")));
        assert!(!is_installed("/usr/bin", path));
        assert!(!is_installed("no-such-program", path));
        assert!(!is_installed("", path));
    }
}
