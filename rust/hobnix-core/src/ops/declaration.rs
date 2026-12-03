//! What an operation says about itself (ADR 0036 OP3): a constant beside its code.

/// What a person may do. Each role includes the ones before it (ADR 0012 decision 1), which the order of the variants says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    /// Looks, and changes nothing.
    Viewer,
    /// Also looks after the apps.
    AppManager,
    /// May do everything.
    Admin,
}

impl Role {
    /// The word for the role, as `docs/api/sys.toml` writes it.
    pub fn word(self) -> &'static str {
        match self {
            Role::Viewer => "viewer",
            Role::AppManager => "app-manager",
            Role::Admin => "admin",
        }
    }
}

/// A way by which an operation can be asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Caller {
    /// A person at the command line.
    Cli,
    /// A person in the web interface.
    Web,
    /// The system itself, with nobody asking: a timer, a hook or the boot.
    Timer,
}

/// The facts about one operation that hold for every call.
#[derive(Debug, Clone, Copy)]
pub struct Declaration {
    /// Lower-case words, unique among the operations, such as `instance list`.
    pub name: &'static str,
    /// One English line.
    pub summary: &'static str,
    /// The least role a person needs.
    pub role: Role,
    /// The ways by which it can be asked for.
    pub callers: &'static [Caller],
}
