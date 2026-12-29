//! Desktop sessions, from the `.desktop` files that display managers use.

use std::path::Path;

pub const WAYLAND_DIR: &str = "/usr/share/wayland-sessions";
pub const X11_DIR: &str = "/usr/share/xsessions";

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
}

/// Loads the sessions of both system directories, Wayland first, each sorted by name.
pub fn load() -> Vec<Session> {
    let mut sessions = load_dir(Path::new(WAYLAND_DIR), SessionKind::Wayland);
    sessions.extend(load_dir(Path::new(X11_DIR), SessionKind::X11));
    sessions
}

/// Loads the usable sessions in `dir`; a missing directory yields none.
pub fn load_dir(_dir: &Path, _kind: SessionKind) -> Vec<Session> {
    todo!()
}

/// Parses one file. Returns `None` if it is not a usable session.
pub fn parse_session(_id: &str, _text: &str, _kind: SessionKind) -> Option<Session> {
    todo!()
}
