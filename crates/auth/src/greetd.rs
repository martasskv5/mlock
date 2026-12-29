use std::path::Path;

use mlock_core::{AuthStep, Secret};

use crate::{AuthBackend, AuthError};

/// Talks to greetd over its Unix socket.
pub struct GreetdBackend {}

impl GreetdBackend {
    /// Connects to the socket at `path` (normally `$GREETD_SOCK`).
    pub fn connect(_path: &Path) -> Result<Self, AuthError> {
        todo!()
    }
}

impl AuthBackend for GreetdBackend {
    fn begin(&mut self, _username: &str) -> Result<AuthStep, AuthError> {
        todo!()
    }

    fn respond(&mut self, _response: Option<Secret>) -> Result<AuthStep, AuthError> {
        todo!()
    }

    fn cancel(&mut self) -> Result<(), AuthError> {
        todo!()
    }

    fn start_session(&mut self, _command: &[String], _env: &[String]) -> Result<(), AuthError> {
        todo!()
    }
}
