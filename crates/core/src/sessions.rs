//! Desktop sessions, from the `.desktop` files that display managers use.

use std::io::Read;
use std::path::Path;

pub const WAYLAND_DIR: &str = "/usr/share/wayland-sessions";
pub const X11_DIR: &str = "/usr/share/xsessions";

const MAX_DESKTOP_BYTES: u64 = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionKind {
    Wayland,
    X11,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    /// File name without `.desktop`.
    pub id: String,
    pub name: String,
    pub kind: SessionKind,
    /// `Exec`, split into arguments, without field codes. Never empty.
    pub command: Vec<String>,
    /// `DesktopNames`, for `XDG_CURRENT_DESKTOP`.
    pub desktop_names: Vec<String>,
    /// `TryExec`: a program without which the session should not be offered.
    pub try_exec: Option<String>,
}

/// Loads the sessions of both system directories, Wayland first, each sorted by name.
pub fn load() -> Vec<Session> {
    let mut sessions = load_dir(Path::new(WAYLAND_DIR), SessionKind::Wayland);
    sessions.extend(load_dir(Path::new(X11_DIR), SessionKind::X11));
    sessions
}

/// Loads the usable sessions in `dir`; a missing directory yields none.
pub fn load_dir(dir: &Path, kind: SessionKind) -> Vec<Session> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut sessions = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
            continue;
        }
        let Some(stem) = path.file_stem() else {
            continue;
        };
        let Ok(metadata) = std::fs::metadata(&path) else {
            continue;
        };
        if !metadata.is_file() || metadata.len() > MAX_DESKTOP_BYTES {
            continue;
        }
        let Ok(file) = std::fs::File::open(&path) else {
            continue;
        };
        let mut bytes = Vec::new();
        if file
            .take(MAX_DESKTOP_BYTES + 1)
            .read_to_end(&mut bytes)
            .is_err()
        {
            continue;
        }
        if bytes.len() as u64 > MAX_DESKTOP_BYTES {
            continue;
        }
        let text = String::from_utf8_lossy(&bytes);
        if let Some(session) = parse_session(&stem.to_string_lossy(), &text, kind) {
            sessions.push(session);
        }
    }
    sessions.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    sessions
}

/// Parses one file. Returns `None` if it is not a usable session.
pub fn parse_session(id: &str, text: &str, kind: SessionKind) -> Option<Session> {
    let mut in_entry = false;
    let mut hidden = None;
    let mut no_display = None;
    let mut name = None;
    let mut exec = None;
    let mut try_exec = None;
    let mut desktop_names = None;

    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(group) = line
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            in_entry = group == "Desktop Entry";
            continue;
        }
        if !in_entry {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        match key {
            "Hidden" if hidden.is_none() => hidden = Some(value),
            "NoDisplay" if no_display.is_none() => no_display = Some(value),
            "Name" if name.is_none() => name = Some(value),
            "Exec" if exec.is_none() => exec = Some(value),
            "TryExec" if try_exec.is_none() => try_exec = Some(value),
            "DesktopNames" if desktop_names.is_none() => desktop_names = Some(value),
            _ => {}
        }
    }

    if hidden.is_some_and(|v| v.eq_ignore_ascii_case("true"))
        || no_display.is_some_and(|v| v.eq_ignore_ascii_case("true"))
    {
        return None;
    }

    let name: String = unescape(name?)
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let name = name.trim().to_string();
    if name.is_empty() {
        return None;
    }

    let command = parse_exec(exec?)?;
    if command.first().is_none_or(String::is_empty) {
        return None;
    }

    let desktop_names = desktop_names
        .map(|value| {
            value
                .split(';')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();

    Some(Session {
        id: id.to_string(),
        name,
        kind,
        command,
        desktop_names,
        try_exec: try_exec.map(unescape).filter(|program| !program.is_empty()),
    })
}

fn parse_exec(value: &str) -> Option<Vec<String>> {
    let value = unescape(value);
    let mut args = Vec::new();
    let mut current = String::new();
    let mut has_token = false;
    let mut quoted = false;
    let mut in_quotes = false;
    let mut chars = value.chars();

    while let Some(c) = chars.next() {
        if in_quotes {
            match c {
                '"' => in_quotes = false,
                '\\' => match chars.next() {
                    Some(next @ ('"' | '`' | '$' | '\\')) => current.push(next),
                    Some(other) => {
                        current.push('\\');
                        current.push(other);
                    }
                    None => current.push('\\'),
                },
                _ => current.push(c),
            }
        } else if c.is_whitespace() {
            if has_token {
                push_argument(&mut args, &current, quoted);
                current.clear();
                quoted = false;
                has_token = false;
            }
        } else if c == '"' {
            in_quotes = true;
            quoted = true;
            has_token = true;
        } else {
            current.push(c);
            has_token = true;
        }
    }

    if in_quotes {
        return None;
    }
    if has_token {
        push_argument(&mut args, &current, quoted);
    }
    Some(args)
}

fn push_argument(args: &mut Vec<String>, token: &str, quoted: bool) {
    let cleaned = remove_field_codes(token);
    if !cleaned.is_empty() || quoted {
        args.push(cleaned);
    }
}

fn remove_field_codes(token: &str) -> String {
    let mut out = String::with_capacity(token.len());
    let mut chars = token.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '%'
            && let Some(&next) = chars.peek()
        {
            if next == '%' {
                chars.next();
                out.push('%');
                continue;
            }
            if matches!(
                next,
                'f' | 'F' | 'u' | 'U' | 'i' | 'c' | 'k' | 'd' | 'D' | 'n' | 'N' | 'v' | 'm'
            ) {
                chars.next();
                continue;
            }
        }
        out.push(c);
    }
    out
}

fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('s') => out.push(' '),
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn parse(text: &str) -> Option<Session> {
        parse_session("test", text, SessionKind::Wayland)
    }

    fn write(path: impl AsRef<Path>, text: &str) {
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn parses_exec_quoting_and_escapes() {
        let session =
            parse("[Desktop Entry]\nName=Test\nExec=sh -c \"echo \\\"hi\\\"\" \"two words\"\n")
                .unwrap();
        assert_eq!(session.command, ["sh", "-c", "echo \"hi\"", "two words"]);

        let session = parse("[Desktop Entry]\nName=Test\nExec=app\\sarg\n").unwrap();
        assert_eq!(session.command, ["app", "arg"]);
    }

    #[test]
    fn parses_name_escapes_and_control_characters() {
        let session = parse("[Desktop Entry]\nName=My\\sDesk\\nTwo\nExec=app\n").unwrap();
        assert_eq!(session.name, "My Desk Two");

        let session = parse("[Desktop Entry]\nName=Back\\\\slash\nExec=app\n").unwrap();
        assert_eq!(session.name, "Back\\slash");
    }

    #[test]
    fn removes_field_codes_and_expands_percent() {
        let session =
            parse("[Desktop Entry]\nName=App\nExec=app %f %F %u %U %i %c %k %d %D %n %N %v %m\n")
                .unwrap();
        assert_eq!(session.command, ["app"]);

        let session = parse("[Desktop Entry]\nName=App\nExec=app --file=%f 100%%\n").unwrap();
        assert_eq!(session.command, ["app", "--file=", "100%"]);

        let session = parse("[Desktop Entry]\nName=App\nExec=app %%f\n").unwrap();
        assert_eq!(session.command, ["app", "%f"]);
    }

    #[test]
    fn rejects_empty_command_and_unterminated_quote() {
        assert!(parse("[Desktop Entry]\nName=App\nExec=%f\n").is_none());
        assert!(parse("[Desktop Entry]\nName=App\nExec=\n").is_none());
        assert!(parse("[Desktop Entry]\nName=App\nExec=app \"unterminated\n").is_none());
    }

    #[test]
    fn rejects_hidden_and_no_display() {
        assert!(parse("[Desktop Entry]\nName=App\nExec=app\nHidden=true\n").is_none());
        assert!(parse("[Desktop Entry]\nName=App\nExec=app\nNoDisplay=true\n").is_none());
        assert!(parse("[Desktop Entry]\nName=App\nExec=app\nHidden=false\n").is_some());
        assert!(
            parse("[Desktop Entry]\nName=App\nExec=app\nHidden=false\nHidden=true\n").is_some()
        );
    }

    #[test]
    fn ignores_other_groups_and_localised_keys() {
        let text = "\
[Desktop Action Other]
Name=Wrong
Exec=wrong
Hidden=true

[Desktop Entry]
Name=Right
Name[de]=Deutsch
Exec=right

[Other]
Name=AlsoWrong
";
        let session = parse(text).unwrap();
        assert_eq!(session.name, "Right");
        assert_eq!(session.command, ["right"]);

        assert!(parse("[Desktop Entry]\nName[de]=Deutsch\nExec=app\n").is_none());
        assert!(parse("Name=Before\nExec=before\n[Desktop Entry]\n").is_none());
    }

    #[test]
    fn parses_comments_whitespace_and_first_key() {
        let text = "# comment\n\n[Desktop Entry]\n  Name = First  \nName=Second\nExec = app --x\n";
        let session = parse(text).unwrap();
        assert_eq!(session.name, "First");
        assert_eq!(session.command, ["app", "--x"]);
    }

    #[test]
    fn parses_desktop_names() {
        let session =
            parse("[Desktop Entry]\nName=App\nExec=app\nDesktopNames=GNOME; KDE;;\n").unwrap();
        assert_eq!(session.desktop_names, ["GNOME", "KDE"]);

        let session = parse("[Desktop Entry]\nName=App\nExec=app\n").unwrap();
        assert!(session.desktop_names.is_empty());
    }

    #[test]
    fn loads_dir_sorted_and_filtered() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path().join("z.desktop"),
            "[Desktop Entry]\nName=alpha\nExec=z\n",
        );
        write(
            dir.path().join("a.desktop"),
            "[Desktop Entry]\nName=alpha\nExec=a\n",
        );
        write(
            dir.path().join("m.desktop"),
            "[Desktop Entry]\nName=Beta\nExec=m\n",
        );
        write(
            dir.path().join("ignored.txt"),
            "[Desktop Entry]\nName=Ignored\nExec=x\n",
        );
        std::fs::create_dir(dir.path().join("x.desktop")).unwrap();
        let mut oversized = String::from("[Desktop Entry]\nName=Big\nExec=big\n");
        oversized.push_str(&"#".repeat(64 * 1024));
        write(dir.path().join("big.desktop"), &oversized);

        let sessions = load_dir(dir.path(), SessionKind::Wayland);
        let ids: Vec<&str> = sessions.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["a", "z", "m"]);
        assert!(sessions.iter().all(|s| s.kind == SessionKind::Wayland));
    }

    #[test]
    fn missing_dir_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load_dir(&dir.path().join("missing"), SessionKind::X11).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn follows_symlinks_to_files() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("a.desktop");
        write(&target, "[Desktop Entry]\nName=Alpha\nExec=a\n");
        std::os::unix::fs::symlink(&target, dir.path().join("b.desktop")).unwrap();

        let sessions = load_dir(dir.path(), SessionKind::Wayland);
        let ids: Vec<&str> = sessions.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["a", "b"]);
    }
}
