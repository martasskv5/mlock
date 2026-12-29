//! Vocabulary shared by every authentication backend and the UI.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptKind {
    /// The answer must be masked.
    Secret,
    /// The answer may be shown while typing.
    Visible,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageKind {
    Info,
    Error,
}

/// Where the conversation stands after a backend call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthStep {
    /// Answer with `respond(Some(secret))`.
    Prompt { kind: PromptKind, message: String },
    /// Show it, then acknowledge with `respond(None)`.
    Message { kind: MessageKind, message: String },
    /// The user is authenticated. The conversation is over.
    Authenticated,
    /// Authentication was refused. The conversation is over; `begin` starts a new one.
    Denied { message: String },
}
