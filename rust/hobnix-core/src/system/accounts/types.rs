//! What the accounts of a server are made of.

/// Where the users of the server live.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsersBackend {
    /// On the domain controller (`ad`).
    Domain,
    /// Unix accounts with a Samba password.
    Local,
}

/// One account of the Samba password database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PassdbAccount {
    /// The Unix name.
    pub name: String,
    /// False when the account is locked (a `D` in its flags).
    pub is_enabled: bool,
}

/// One group of the ids 2000 to 2999.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedGroup {
    /// The name.
    pub name: String,
    /// The members as the group file writes them, comma separated, maybe empty.
    pub members: String,
}
