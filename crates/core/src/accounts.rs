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

/// Returns the normal accounts (UID `1000..=60000` with a login shell), sorted by UID.
pub fn parse_passwd(_text: &str) -> Vec<User> {
    todo!()
}
