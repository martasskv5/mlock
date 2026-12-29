/// What the current mode allows the user to change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionCapabilities {
    pub can_switch_user: bool,
    pub can_switch_session: bool,
}

impl SessionCapabilities {
    pub const LOCK: Self = Self {
        can_switch_user: false,
        can_switch_session: false,
    };
    pub const GREETER: Self = Self {
        can_switch_user: true,
        can_switch_session: true,
    };
}
