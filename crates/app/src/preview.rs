use std::{thread, time::Duration};

use mlock_auth::{AuthBackend, AuthError};
use mlock_core::{AuthStep, PromptKind, Secret};

/// Stands in for PAM and greetd in `--preview`; never used by the other modes.
pub struct PreviewBackend;

impl AuthBackend for PreviewBackend {
    fn begin(&mut self, _username: &str) -> Result<AuthStep, AuthError> {
        Ok(AuthStep::Prompt {
            kind: PromptKind::Secret,
            message: "Password: ".into(),
        })
    }

    fn respond(&mut self, response: Option<Secret>) -> Result<AuthStep, AuthError> {
        // Long enough to see the "verifying" state.
        thread::sleep(Duration::from_millis(600));
        Ok(match response {
            Some(secret) if *secret == "mlock" => AuthStep::Authenticated,
            _ => AuthStep::Denied {
                message: "Wrong password (try `mlock`)".into(),
            },
        })
    }

    fn cancel(&mut self) -> Result<(), AuthError> {
        Ok(())
    }

    fn start_session(&mut self, command: &[String], _env: &[String]) -> Result<(), AuthError> {
        log::info!("preview: would start {command:?}");
        Ok(())
    }
}
