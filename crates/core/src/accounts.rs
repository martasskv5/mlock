//! Users who can log in, from `/etc/passwd`.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    /// Login name.
    pub name: String,
    /// Full name from the GECOS field, or the login name if there is none.
    pub display_name: String,
}

/// Reads `/etc/passwd`; an unreadable file yields no users.
pub fn load() -> Vec<User> {
    std::fs::read("/etc/passwd")
        .map(|bytes| parse_passwd(&String::from_utf8_lossy(&bytes)))
        .unwrap_or_default()
}

const MIN_UID: u32 = 1000;
const MAX_UID: u32 = 60000;

/// Returns the normal accounts (UID `1000..=60000` with a login shell), sorted by UID.
pub fn parse_passwd(text: &str) -> Vec<User> {
    let mut entries = Vec::new();
    for line in text.lines() {
        let fields: Vec<&str> = line.split(':').collect();
        if fields.len() != 7 {
            continue;
        }
        let name = fields[0];
        if name.is_empty() {
            continue;
        }
        let Ok(uid) = fields[2].parse::<u32>() else {
            continue;
        };
        if !(MIN_UID..=MAX_UID).contains(&uid) {
            continue;
        }
        let shell = fields[6];
        if !shell.is_empty() && matches!(shell.rsplit('/').next(), Some("nologin" | "false")) {
            continue;
        }
        entries.push((
            uid,
            User {
                name: name.to_string(),
                display_name: display_name(fields[4], name),
            },
        ));
    }

    entries.sort_by_key(|(uid, _)| *uid);
    let mut seen = std::collections::HashSet::new();
    entries
        .into_iter()
        .filter_map(|(_, user)| seen.insert(user.name.clone()).then_some(user))
        .collect()
}

fn display_name(gecos: &str, login: &str) -> String {
    let part = gecos.split(',').next().unwrap_or("");
    let cleaned: String = part.chars().filter(|c| !c.is_control()).collect();
    let trimmed = cleaned.trim();
    let expanded = if trimmed.contains('&') {
        trimmed.replace('&', &capitalise(login))
    } else {
        trimmed.to_string()
    };
    let result: String = expanded.chars().filter(|c| !c.is_control()).collect();
    if result.is_empty() {
        login.to_string()
    } else {
        result
    }
}

fn capitalise(name: &str) -> String {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(name: &str, uid: u32, gecos: &str, shell: &str) -> String {
        format!("{name}:x:{uid}:1000:{gecos}:/home/{name}:{shell}")
    }

    #[test]
    fn keeps_uid_bounds() {
        let text = [
            line("low", 999, "", "/bin/bash"),
            line("first", 1000, "", "/bin/bash"),
            line("last", 60000, "", "/bin/bash"),
            line("high", 60001, "", "/bin/bash"),
        ]
        .join("\n");
        let names: Vec<String> = parse_passwd(&text).into_iter().map(|u| u.name).collect();
        assert_eq!(names, ["first", "last"]);
    }

    #[test]
    fn skips_disabled_shells() {
        let text = [
            line("no", 1001, "", "/usr/sbin/nologin"),
            line("false", 1002, "", "/bin/false"),
            line("empty", 1003, "", ""),
            line("sh", 1004, "", "/bin/sh"),
        ]
        .join("\n");
        let names: Vec<String> = parse_passwd(&text).into_iter().map(|u| u.name).collect();
        assert_eq!(names, ["empty", "sh"]);
    }

    #[test]
    fn builds_display_names() {
        let text = [
            line("alice", 1001, "  Alice Smith , Room 5", "/bin/bash"),
            line("bob", 1002, "& Jones", "/bin/bash"),
            line("carol", 1003, "", "/bin/bash"),
            line("erin", 1004, "Bad\u{1}Name", "/bin/bash"),
        ]
        .join("\n");
        let names: Vec<String> = parse_passwd(&text)
            .into_iter()
            .map(|u| u.display_name)
            .collect();
        assert_eq!(names, ["Alice Smith", "Bob Jones", "carol", "BadName"]);
    }

    #[test]
    fn skips_malformed_lines() {
        let text = [
            "",
            "short:x:1001",
            ":x:1002:1002::/home/e:/bin/sh",
            "bad:x:abc:1002::/home/b:/bin/sh",
            "negative:x:-1:1002::/home/n:/bin/sh",
            "many:x:1003:1003::/home/m:/bin/sh:extra",
        ]
        .join("\n");
        assert!(parse_passwd(&text).is_empty());
    }

    #[test]
    fn sorts_by_uid_and_dedupes_names() {
        let text = [
            line("late", 2000, "", "/bin/bash"),
            line("dup", 1500, "High", "/bin/bash"),
            line("early", 1000, "", "/bin/bash"),
            line("dup", 1200, "Low", "/bin/bash"),
        ]
        .join("\n");
        let users = parse_passwd(&text);
        let pairs: Vec<(&str, &str)> = users
            .iter()
            .map(|u| (u.name.as_str(), u.display_name.as_str()))
            .collect();
        assert_eq!(
            pairs,
            [("early", "early"), ("dup", "Low"), ("late", "late")]
        );
    }
}
