//! The operations on the SSH keys that may log in as the administrator (`sshKeys` in `machine.toml`).

mod list;
#[cfg(test)]
mod tests;

pub(crate) use list::SshKeyList;
