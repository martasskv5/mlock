//! Authentication backends: PAM for the lockscreen, greetd for the greeter.

pub mod faillock;
mod greetd;
mod pam;

pub use greetd::GreetdBackend;
pub use pam::PamBackend;

use mlock_core::{AuthStep, Secret};

#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("protocol error: {0}")]
    Protocol(String),
    #[error("PAM error: {0}")]
    Pam(String),
    /// The call does not fit the state of the conversation.
    #[error("no authentication conversation is waiting for this")]
    OutOfOrder,
    #[error("this backend cannot start sessions")]
    Unsupported,
}

/// A blocking, step-by-step authentication conversation. Call it from a worker thread.
pub trait AuthBackend: Send {
    /// Starts a conversation, abandoning a running one.
    fn begin(&mut self, username: &str) -> Result<AuthStep, AuthError>;

    /// Answers a prompt with `Some`, or acknowledges a message with `None`.
    fn respond(&mut self, response: Option<Secret>) -> Result<AuthStep, AuthError>;

    /// Abandons the conversation, if there is one.
    fn cancel(&mut self) -> Result<(), AuthError>;

    /// Starts the session after `AuthStep::Authenticated`.
    fn start_session(&mut self, command: &[String], env: &[String]) -> Result<(), AuthError>;
}
