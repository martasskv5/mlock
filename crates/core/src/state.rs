//! The login conversation as a pure state machine.
//!
//! Input goes in through [`UiState::on_key`] and [`UiState::apply`]; both may return an
//! [`Action`] the caller must pass to the authentication backend.

use crate::{
    auth::{AuthStep, MessageKind, PromptKind},
    capabilities::SessionCapabilities,
    secret::{Secret, SecretBuffer},
    spring::Spring,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Text(char),
    Backspace,
    /// Wipe the whole line (`Ctrl+U`).
    ClearLine,
    Enter,
    Escape,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    /// Start a conversation for this user.
    Begin(String),
    /// Answer the current prompt, or acknowledge a message with `None`.
    Respond(Option<Secret>),
    /// Abandon the current conversation.
    Cancel,
    /// Unlock, or start the session. Only ever produced by [`AuthStep::Authenticated`].
    Finish,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    /// Editing the username.
    Username,
    /// Waiting for the first prompt; typing ahead is allowed.
    Connecting,
    Prompt {
        kind: PromptKind,
        label: String,
    },
    /// Waiting for the backend's verdict.
    Verifying,
    /// The conversation ended without asking anything. Restarting it unprompted could spin, so
    /// wait for a key.
    Retry,
    /// Authenticated.
    Finished,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub kind: MessageKind,
    pub text: String,
}

/// How many wrong passwords the system still accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attempts {
    /// Nothing counts them.
    Unlimited,
    Left(u32),
    /// Even the right password is refused, for this many seconds if that ends by itself.
    LockedOut(Option<u64>),
}

#[derive(Debug)]
pub struct UiState {
    capabilities: SessionCapabilities,
    username: Option<String>,
    phase: Phase,
    input: SecretBuffer,
    message: Option<Message>,
    /// Shown instead of `message` while no password is accepted.
    lockout: Option<Message>,
    /// Whether `message` came from the running conversation rather than an earlier one.
    message_is_current: bool,
    /// Whether the running conversation got an answer from the user.
    answered: bool,
    caps_lock: bool,
    shake: Spring,
    typing_energy: Spring,
    /// Entrance of the newest character, from `0.0` to a settled `1.0`.
    entrance: Spring,
    /// Follows `needs_field`.
    field_presence: Spring,
    /// Follows `shown_length`.
    shown_length: Spring,
    /// Follows `shows_text`.
    text_presence: Spring,
    /// Whether the last attempt failed and nothing was typed since.
    failed: bool,
    /// Seconds of drawing so far.
    age: f32,
    /// Seconds since the widgets began to leave.
    leaving: Option<f32>,
    /// Picked while the backend was busy with another user.
    next_user: Option<String>,
}

impl UiState {
    /// Returns the state and the first action, if the user is already known.
    pub fn new(
        capabilities: SessionCapabilities,
        username: Option<String>,
    ) -> (Self, Option<Action>) {
        let mut state = Self {
            capabilities,
            username,
            phase: Phase::Username,
            input: SecretBuffer::new(),
            message: None,
            lockout: None,
            message_is_current: false,
            answered: false,
            caps_lock: false,
            shake: Spring::new(0.0, 900.0, 0.25),
            typing_energy: Spring::new(0.0, 120.0, 1.0),
            entrance: Spring::new(1.0, 600.0, 0.5),
            field_presence: Spring::new(0.0, 400.0, 1.0),
            shown_length: Spring::new(0.0, 900.0, 1.0),
            text_presence: Spring::new(0.0, 900.0, 1.0),
            failed: false,
            age: 0.0,
            leaving: None,
            next_user: None,
        };
        let action = state.begin();
        state.retarget_field();
        for spring in state.field_springs() {
            spring.value = spring.target;
        }
        (state, action)
    }

    pub fn capabilities(&self) -> SessionCapabilities {
        self.capabilities
    }

    pub fn username(&self) -> Option<&str> {
        self.username.as_deref()
    }

    /// The user to log in next, even while the backend is still busy with another one.
    pub fn chosen_user(&self) -> Option<&str> {
        self.next_user.as_deref().or(self.username())
    }

    pub fn phase(&self) -> &Phase {
        &self.phase
    }

    pub fn message(&self) -> Option<&Message> {
        self.lockout.as_ref().or(self.message.as_ref())
    }

    pub fn caps_lock(&self) -> bool {
        self.caps_lock
    }

    /// Number of typed characters.
    pub fn input_len(&self) -> usize {
        self.input.char_count()
    }

    /// The typed text, unless it is or might become a secret.
    pub fn visible_input(&self) -> Option<&str> {
        match self.phase {
            Phase::Username
            | Phase::Prompt {
                kind: PromptKind::Visible,
                ..
            } => Some(self.input.as_str()),
            _ => None,
        }
    }

    /// Horizontal offset of the input field, roughly `-1.0..=1.0`.
    pub fn shake(&self) -> f32 {
        self.shake.value
    }

    /// Decaying keystroke energy, `0.0..=1.0`.
    pub fn typing_energy(&self) -> f32 {
        self.typing_energy.value.clamp(0.0, 1.0)
    }

    /// How far the newest character has arrived: `0.0` to `1.0`, with some overshoot.
    pub fn entrance(&self) -> f32 {
        self.entrance.value
    }

    /// `1.0` while the input field has something to show, fading to `0.0` while it only waits for a
    /// password.
    pub fn field_presence(&self) -> f32 {
        self.field_presence.value.clamp(0.0, 1.0)
    }

    /// What the empty field says.
    pub(crate) fn placeholder(&self) -> String {
        match self.phase() {
            Phase::Username => "Username".into(),
            Phase::Prompt { kind, label } => match label.trim_end_matches([':', ' ']) {
                "" if *kind == PromptKind::Secret => "Password".into(),
                label => label.to_owned(),
            },
            Phase::Connecting => "Password".into(),
            Phase::Verifying => "Verifying…".into(),
            Phase::Retry => "Press Enter to try again".into(),
            Phase::Finished => "Welcome".into(),
        }
    }

    /// How many characters or dots the field shows, gliding from one to the next.
    pub fn shown_length(&self) -> f32 {
        self.shown_length.value.max(0.0)
    }

    /// `1.0` while the field shows text, `0.0` while it shows dots or only waits for a password.
    pub fn text_presence(&self) -> f32 {
        self.text_presence.value.clamp(0.0, 1.0)
    }

    /// The targets of `field_presence`, `shown_length` and `text_presence`.
    fn field_targets(&self) -> [f32; 3] {
        let needs_field = self.needs_field();
        let typed = self.input_len();
        let is_text = needs_field && (typed == 0 || self.visible_input().is_some());
        let length = if is_text {
            // Does not shrink when typing replaces the placeholder.
            typed.max(self.placeholder().chars().count())
        } else {
            typed
        };
        [f32::from(needs_field), length as f32, f32::from(is_text)]
    }

    fn field_springs(&mut self) -> [&mut Spring; 3] {
        [
            &mut self.field_presence,
            &mut self.shown_length,
            &mut self.text_presence,
        ]
    }

    fn retarget_field(&mut self) {
        let targets = self.field_targets();
        for (spring, target) in self.field_springs().into_iter().zip(targets) {
            spring.target = target;
        }
    }

    fn needs_field(&self) -> bool {
        let waits_for_password = matches!(
            self.phase,
            Phase::Connecting
                | Phase::Prompt {
                    kind: PromptKind::Secret,
                    ..
                }
        );
        !waits_for_password || self.failed || !self.input.is_empty()
    }

    /// Seconds since the first frame, for the entrance of the widgets.
    pub fn age(&self) -> f32 {
        self.age
    }

    /// Seconds since [`Self::leave`].
    pub fn leaving(&self) -> Option<f32> {
        self.leaving
    }

    /// Lets the widgets leave, until a failure brings them back.
    pub fn leave(&mut self) {
        self.leaving = Some(0.0);
    }

    /// Logs in as somebody else. Does nothing if this mode is tied to one user.
    pub fn select_user(&mut self, name: &str) -> Option<Action> {
        if !self.capabilities.can_switch_user
            || self.phase == Phase::Finished
            || self.username() == Some(name) && self.next_user.is_none()
        {
            return None;
        }
        // The password of one user is of no use to another.
        self.input.clear();
        self.message = None;
        self.failed = false;
        if matches!(self.phase, Phase::Connecting | Phase::Verifying) {
            // The backend still owes an answer, which must not be taken for the new user's.
            self.next_user = Some(name.to_owned());
            return None;
        }
        self.username = Some(name.to_owned());
        self.begin()
    }

    pub fn is_locked_out(&self) -> bool {
        self.lockout.is_some()
    }

    /// Tells how many attempts are left. Only ever changes what is shown: whether a password counts
    /// is up to the backend. Call it after every denial, and again while locked out.
    pub fn set_attempts(&mut self, attempts: Attempts) -> Option<Action> {
        if let Attempts::LockedOut(seconds) = attempts {
            let text = match seconds {
                Some(s) => format!("Too many attempts. Wait {}:{:02}", s / 60, s % 60),
                None => "Too many attempts. An administrator has to unlock you".into(),
            };
            self.lockout = Some(Message {
                kind: MessageKind::Error,
                text,
            });
            return None;
        }
        if self.lockout.take().is_some() {
            // What the backend said about it is outdated.
            self.message = None;
            self.failed = false;
            // A conversation that began during the lockout refuses the right password even now.
            let is_idle = matches!(self.phase, Phase::Prompt { .. } | Phase::Retry);
            return is_idle.then(|| self.begin())?;
        }
        if let (Attempts::Left(left), true, Some(message)) =
            (attempts, self.failed, &mut self.message)
        {
            let attempts = if left == 1 { "attempt" } else { "attempts" };
            message.text = format!("{}. {left} {attempts} left", message.text);
        }
        None
    }

    /// Shows an error that does not concern the login.
    pub fn notify(&mut self, text: &str) {
        if self.phase != Phase::Finished {
            self.message_is_current = false;
            self.add_message(MessageKind::Error, text);
            self.message_is_current = false;
        }
    }

    /// Returns whether the value changed.
    pub fn set_caps_lock(&mut self, on: bool) -> bool {
        std::mem::replace(&mut self.caps_lock, on) != on
    }

    pub fn step(&mut self, dt: f32) {
        // Loading and pauses between frames must not swallow the entrance.
        let visible = dt.clamp(0.0, 0.1);
        self.age += visible;
        if let Some(leaving) = &mut self.leaving {
            *leaving += visible;
        }
        self.shake.step(dt);
        self.typing_energy.step(dt);
        self.entrance.step(dt);
        self.retarget_field();
        for spring in self.field_springs() {
            spring.step(dt);
        }
    }

    pub fn is_animating(&self) -> bool {
        !self.shake.is_settled()
            || !self.typing_energy.is_settled()
            || !self.entrance.is_settled()
            || self.leaving.is_some()
            || [
                &self.field_presence,
                &self.shown_length,
                &self.text_presence,
            ]
            .into_iter()
            .zip(self.field_targets())
            .any(|(spring, target)| !spring.is_settled() || spring.target != target)
    }

    pub fn on_key(&mut self, key: Key) -> Option<Action> {
        if matches!(self.phase, Phase::Verifying | Phase::Finished) {
            return None;
        }
        self.failed = false;
        match key {
            Key::Text(c) if c.is_control() => None,
            Key::Text(c) => {
                if self.input.push(c) {
                    self.typing_energy.value = 1.0;
                    self.typing_energy.velocity = 0.0;
                    self.entrance.value = 0.0;
                    self.entrance.velocity = 0.0;
                }
                self.dismiss_error();
                (self.phase == Phase::Retry).then(|| self.begin())?
            }
            Key::Backspace => {
                self.input.pop();
                self.dismiss_error();
                None
            }
            Key::ClearLine => {
                self.input.clear();
                None
            }
            Key::Enter => self.submit(),
            Key::Escape => self.escape(),
        }
    }

    pub fn apply(&mut self, step: AuthStep) -> Option<Action> {
        // Whatever the answer is, it was for the previous user.
        if let Some(name) = self.next_user.take() {
            self.input.clear();
            self.message = None;
            self.username = Some(name);
            return self.begin();
        }
        match step {
            AuthStep::Prompt { kind, message } => {
                if kind == PromptKind::Visible {
                    // Whatever was typed ahead was meant to be a password; do not reveal it.
                    self.input.clear();
                }
                self.phase = Phase::Prompt {
                    kind,
                    label: single_line(&message),
                };
                None
            }
            AuthStep::Message { kind, message } => {
                self.add_message(kind, &message);
                Some(Action::Respond(None))
            }
            AuthStep::Authenticated => {
                self.phase = Phase::Finished;
                self.input.clear();
                self.message = None;
                Some(Action::Finish)
            }
            AuthStep::Denied { message } => {
                // PAM's own explanation ("account locked, 10 minutes left") beats a generic one.
                match &mut self.message {
                    Some(shown) if self.message_is_current => shown.kind = MessageKind::Error,
                    _ => self.add_message(MessageKind::Error, &message),
                }
                self.shake.velocity = 60.0;
                self.failed = true;
                if self.answered {
                    self.begin()
                } else {
                    self.phase = Phase::Retry;
                    None
                }
            }
        }
    }

    /// Reports a backend that could not carry out a request.
    pub fn fail(&mut self, message: &str) {
        self.input.clear();
        if let Some(name) = self.next_user.take() {
            self.username = Some(name);
        }
        self.leaving = None;
        self.message_is_current = false;
        self.add_message(MessageKind::Error, message);
        self.shake.velocity = 60.0;
        self.phase = Phase::Retry;
    }

    fn begin(&mut self) -> Option<Action> {
        let username = self.username.clone()?;
        self.phase = Phase::Connecting;
        self.answered = false;
        self.message_is_current = false;
        Some(Action::Begin(username))
    }

    fn submit(&mut self) -> Option<Action> {
        match &self.phase {
            Phase::Username => {
                let name = self.input.as_str().trim();
                if name.is_empty() {
                    return None;
                }
                self.username = Some(name.to_owned());
                self.input.clear();
                self.message = None;
                self.begin()
            }
            Phase::Prompt { kind, .. } => {
                // An empty password only burns a faillock attempt.
                if *kind == PromptKind::Secret && self.input.is_empty() {
                    return None;
                }
                self.phase = Phase::Verifying;
                self.answered = true;
                self.message = None;
                Some(Action::Respond(Some(self.input.take())))
            }
            Phase::Retry => self.begin(),
            Phase::Connecting | Phase::Verifying | Phase::Finished => None,
        }
    }

    fn escape(&mut self) -> Option<Action> {
        if !self.input.is_empty() {
            self.input.clear();
            return None;
        }
        // Only while the backend is idle, so no late step can arrive for the old user.
        let idle = matches!(self.phase, Phase::Prompt { .. } | Phase::Retry);
        if !(idle && self.capabilities.can_switch_user) {
            return None;
        }
        self.phase = Phase::Username;
        self.username = None;
        self.message = None;
        Some(Action::Cancel)
    }

    fn dismiss_error(&mut self) {
        if matches!(&self.message, Some(m) if m.kind == MessageKind::Error) {
            self.message = None;
        }
    }

    fn add_message(&mut self, kind: MessageKind, text: &str) {
        let text = single_line(text);
        match &mut self.message {
            // PAM modules split one notice over several messages.
            Some(shown) if self.message_is_current => {
                shown.text = format!("{} {text}", shown.text);
                shown.kind = kind;
            }
            _ => self.message = Some(Message { kind, text }),
        }
        self.message_is_current = true;
    }
}

fn single_line(text: &str) -> String {
    text.split(|c: char| c.is_control() || c.is_whitespace())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use zeroize::Zeroizing;

    use super::*;

    fn password_prompt() -> AuthStep {
        AuthStep::Prompt {
            kind: PromptKind::Secret,
            message: "Password: ".into(),
        }
    }

    fn denied() -> AuthStep {
        AuthStep::Denied {
            message: "Authentication failure".into(),
        }
    }

    fn type_text(state: &mut UiState, text: &str) {
        for c in text.chars() {
            assert_eq!(state.on_key(Key::Text(c)), None);
        }
    }

    fn respond(text: &str) -> Option<Action> {
        Some(Action::Respond(Some(Zeroizing::new(text.into()))))
    }

    fn locked() -> UiState {
        let (state, action) = UiState::new(SessionCapabilities::LOCK, Some("ann".into()));
        assert_eq!(action, Some(Action::Begin("ann".into())));
        state
    }

    #[test]
    fn unlocks_with_the_typed_password() {
        let mut state = locked();
        type_text(&mut state, "hun"); // typed ahead of the prompt
        assert_eq!(state.apply(password_prompt()), None);
        type_text(&mut state, "ter3");
        state.on_key(Key::Backspace);
        type_text(&mut state, "2");
        assert_eq!(state.on_key(Key::Enter), respond("hunter2"));
        assert_eq!(state.input_len(), 0);
        assert_eq!(state.on_key(Key::Text('x')), None);
        assert_eq!(state.on_key(Key::Enter), None);
        assert_eq!(state.apply(AuthStep::Authenticated), Some(Action::Finish));
    }

    #[test]
    fn wrong_password_reports_and_starts_over() {
        let mut state = locked();
        state.apply(password_prompt());
        type_text(&mut state, "no");
        state.on_key(Key::Enter);
        assert_eq!(state.apply(denied()), Some(Action::Begin("ann".into())));
        assert_eq!(state.message().unwrap().kind, MessageKind::Error);
        assert!(state.is_animating());
        state.apply(password_prompt());
        assert!(state.message().is_some());
        state.on_key(Key::Text('y'));
        assert!(state.message().is_none());
    }

    #[test]
    fn counts_down_the_attempts_and_the_lockout() {
        let mut state = locked();
        state.apply(password_prompt());
        type_text(&mut state, "no");
        state.on_key(Key::Enter);
        state.apply(denied());
        assert_eq!(state.set_attempts(Attempts::Left(1)), None);
        assert!(state.message().unwrap().text.ends_with(". 1 attempt left"));
        state.apply(password_prompt());

        type_text(&mut state, "no");
        state.on_key(Key::Enter);
        state.apply(denied());
        assert_eq!(state.set_attempts(Attempts::LockedOut(Some(599))), None);
        state.apply(password_prompt());
        type_text(&mut state, "yes");
        assert!(state.message().unwrap().text.ends_with("9:59"));
        // The password is sent all the same, in case the count is wrong.
        assert!(matches!(state.on_key(Key::Enter), Some(Action::Respond(_))));
        state.apply(denied());
        state.set_attempts(Attempts::LockedOut(Some(1)));
        state.apply(password_prompt());
        type_text(&mut state, "yes");

        let begin = Some(Action::Begin("ann".into()));
        assert_eq!(state.set_attempts(Attempts::Left(3)), begin);
        assert!(state.message().is_none() && !state.is_locked_out());
        assert_eq!(state.input_len(), 3, "what was typed stays");
        assert_eq!(state.set_attempts(Attempts::Left(3)), None);
    }

    #[test]
    fn the_field_is_needed_from_the_first_key_to_the_verdict() {
        let settle = |state: &mut UiState| {
            (0..200).for_each(|_| state.step(0.01));
            assert!(!state.is_animating());
            state.field_presence()
        };
        let mut state = locked();
        assert_eq!(state.field_presence(), 0.0);
        state.apply(password_prompt());
        state.notify("The background cannot be shown");
        assert_eq!(settle(&mut state), 0.0);
        type_text(&mut state, "a");
        assert_eq!(settle(&mut state), 1.0);
        state.on_key(Key::Backspace);
        assert!(state.is_animating());
        assert_eq!(settle(&mut state), 0.0);
        type_text(&mut state, "a");
        state.on_key(Key::Enter);
        assert_eq!(settle(&mut state), 1.0);
        state.apply(denied());
        state.apply(password_prompt());
        assert_eq!(settle(&mut state), 1.0);
        state.on_key(Key::Escape);
        assert_eq!(settle(&mut state), 0.0);
        state.apply(AuthStep::Prompt {
            kind: PromptKind::Visible,
            message: "Code: ".into(),
        });
        assert_eq!(settle(&mut state), 1.0);
        let (greeter, _) = UiState::new(SessionCapabilities::GREETER, None);
        assert_eq!(greeter.field_presence(), 1.0);
    }

    #[test]
    fn denial_without_a_prompt_does_not_spin() {
        let mut state = locked();
        let notice = |text: &str| AuthStep::Message {
            kind: MessageKind::Info,
            message: text.into(),
        };
        assert_eq!(
            state.apply(notice("Account locked.\n")),
            Some(Action::Respond(None))
        );
        state.apply(notice("(10 minutes left)"));
        assert_eq!(state.apply(denied()), None);
        let message = state.message().unwrap();
        assert_eq!(message.text, "Account locked. (10 minutes left)");
        assert_eq!(message.kind, MessageKind::Error);
        assert_eq!(state.on_key(Key::Enter), Some(Action::Begin("ann".into())));
    }

    #[test]
    fn empty_password_is_not_submitted() {
        let mut state = locked();
        state.apply(password_prompt());
        assert_eq!(state.on_key(Key::Enter), None);
    }

    #[test]
    fn lock_mode_cannot_switch_user() {
        let mut state = locked();
        state.apply(password_prompt());
        type_text(&mut state, "abc");
        assert_eq!(state.on_key(Key::Escape), None);
        assert_eq!(state.input_len(), 0);
        assert_eq!(state.on_key(Key::Escape), None);
        assert_eq!(state.username(), Some("ann"));
    }

    #[test]
    fn greeter_asks_for_a_username_and_can_go_back() {
        let (mut state, action) = UiState::new(SessionCapabilities::GREETER, None);
        assert_eq!(action, None);
        assert_eq!(state.on_key(Key::Enter), None);
        type_text(&mut state, "bob");
        assert_eq!(state.visible_input(), Some("bob"));
        assert_eq!(state.on_key(Key::Enter), Some(Action::Begin("bob".into())));
        state.apply(password_prompt());
        assert_eq!(state.visible_input(), None);
        assert_eq!(state.on_key(Key::Escape), Some(Action::Cancel));
        assert_eq!(*state.phase(), Phase::Username);
    }

    #[test]
    fn picking_a_user_restarts_the_conversation() {
        let begin = |name: &str| Some(Action::Begin(name.into()));
        let (mut state, _) = UiState::new(SessionCapabilities::GREETER, None);
        assert_eq!(state.select_user("ann"), begin("ann"));
        // The answer for ann is still on its way.
        assert_eq!(state.select_user("bob"), None);
        assert_eq!(state.chosen_user(), Some("bob"));
        type_text(&mut state, "early");
        assert_eq!(state.apply(password_prompt()), begin("bob"));
        assert_eq!(state.username(), Some("bob"));
        assert_eq!(state.input_len(), 0);
        state.apply(password_prompt());
        assert_eq!(state.select_user("bob"), None);
        type_text(&mut state, "secret");
        assert_eq!(state.select_user("ann"), begin("ann"));
        assert_eq!(state.input_len(), 0);
    }

    #[test]
    fn success_for_the_previous_user_starts_no_session() {
        let (mut state, _) = UiState::new(SessionCapabilities::GREETER, Some("ann".into()));
        state.apply(password_prompt());
        type_text(&mut state, "pw");
        state.on_key(Key::Enter);
        assert_eq!(state.select_user("bob"), None);
        assert_eq!(
            state.apply(AuthStep::Authenticated),
            Some(Action::Begin("bob".into()))
        );
    }

    #[test]
    fn lock_mode_ignores_a_picked_user() {
        let mut state = locked();
        assert_eq!(state.select_user("bob"), None);
        state.apply(password_prompt());
        assert_eq!(state.select_user("bob"), None);
        assert_eq!(state.username(), Some("ann"));
    }

    #[test]
    fn multi_step_conversation() {
        let mut state = locked();
        state.apply(password_prompt());
        type_text(&mut state, "pw");
        state.on_key(Key::Enter);
        state.apply(AuthStep::Prompt {
            kind: PromptKind::Visible,
            message: "OTP".into(),
        });
        type_text(&mut state, "123");
        assert_eq!(state.visible_input(), Some("123"));
        assert_eq!(state.on_key(Key::Enter), respond("123"));
    }

    #[test]
    fn typed_ahead_password_is_not_revealed_by_a_visible_prompt() {
        let mut state = locked();
        type_text(&mut state, "secret");
        assert_eq!(state.visible_input(), None);
        state.apply(AuthStep::Prompt {
            kind: PromptKind::Visible,
            message: "OTP".into(),
        });
        assert_eq!(state.visible_input(), Some(""));
    }

    #[test]
    fn backend_failure_waits_for_a_key() {
        let mut state = locked();
        state.fail("greetd is gone");
        assert_eq!(*state.phase(), Phase::Retry);
        assert_eq!(
            state.on_key(Key::Text('a')),
            Some(Action::Begin("ann".into()))
        );
        assert_eq!(state.input_len(), 1);
    }
}
