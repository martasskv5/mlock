use std::path::PathBuf;

use mlock_core::SessionCapabilities;

pub const HELP: &str = "\
Usage: mlock <MODE> [--config PATH]

Modes:
  --lock                    Lock the running Wayland session
  --greeter                 Log in through greetd (needs $GREETD_SOCK)
  --preview [lock|greeter]  Show the UI in a window; locks nothing, the password is `mlock`

Options:
  --config PATH             Read only PATH instead of /etc/mlock/config.toml
                            and, except in the greeter, ~/.config/mlock/config.toml
  -h, --help                Show this help
  -V, --version             Show the version";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Lock,
    Greeter,
    /// A plain window imitating another mode.
    Preview(SessionCapabilities),
}

impl Mode {
    pub fn capabilities(self) -> SessionCapabilities {
        match self {
            Self::Lock => SessionCapabilities::LOCK,
            Self::Greeter => SessionCapabilities::GREETER,
            Self::Preview(capabilities) => capabilities,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Help,
    Version,
    Run { mode: Mode, config: Option<PathBuf> },
}

pub fn parse(args: impl Iterator<Item = String>) -> Result<Command, String> {
    let mut args = args.peekable();
    let mut mode = None;
    let mut config = None;
    while let Some(arg) = args.next() {
        let selected = match arg.as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "-V" | "--version" => return Ok(Command::Version),
            "--config" => {
                config = Some(args.next().ok_or("--config needs a path")?.into());
                continue;
            }
            "--lock" => Mode::Lock,
            "--greeter" => Mode::Greeter,
            "--preview" => Mode::Preview(match args.next_if(|a| !a.starts_with('-')).as_deref() {
                None | Some("lock") => SessionCapabilities::LOCK,
                Some("greeter") => SessionCapabilities::GREETER,
                Some(other) => return Err(format!("cannot preview `{other}`")),
            }),
            other => return Err(format!("unknown argument `{other}`")),
        };
        if mode.replace(selected).is_some() {
            return Err("choose exactly one mode".into());
        }
    }
    let mode = mode.ok_or("choose a mode")?;
    Ok(Command::Run { mode, config })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_line(line: &str) -> Result<Command, String> {
        parse(line.split_whitespace().map(str::to_owned))
    }

    fn mode(line: &str) -> Mode {
        match parse_line(line) {
            Ok(Command::Run { mode, .. }) => mode,
            other => panic!("{line}: {other:?}"),
        }
    }

    #[test]
    fn parses_modes() {
        assert_eq!(mode("--lock"), Mode::Lock);
        assert_eq!(mode("--greeter"), Mode::Greeter);
        assert_eq!(mode("--preview"), Mode::Preview(SessionCapabilities::LOCK));
        assert_eq!(
            mode("--preview greeter --config x"),
            Mode::Preview(SessionCapabilities::GREETER)
        );
    }

    #[test]
    fn never_locks_by_accident() {
        for line in [
            "",
            "--preview --lock",
            "--lock --preview",
            "--config --lock",
            "lock",
        ] {
            assert!(parse_line(line).is_err(), "{line}");
        }
    }

    #[test]
    fn capabilities_follow_the_mode() {
        let lock = Mode::Lock.capabilities();
        assert!(!lock.can_switch_user && !lock.can_switch_session);
        let greeter = Mode::Greeter.capabilities();
        assert!(greeter.can_switch_user && greeter.can_switch_session);
    }
}
