//! The stream socket of `hobnixd` that one group may reach (`/run/hobnixd/web.sock`, ADR 0037 rule 2, #1429): root owns the folder and
//! the socket, the group of the web role enters the folder and connects; nobody else does either.

use super::bind_error;
use crate::system::SystemError;
use std::fs::{self, DirBuilder, Permissions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, PermissionsExt};
use std::os::unix::net::UnixListener;
use std::path::Path;

/// The folder: root writes, the group enters.
const FOLDER_MODE: u32 = 0o750;
/// The socket: root and the group connect.
const SOCKET_MODE: u32 = 0o660;

/// Binds a stream socket at `path` for the group `group`: its folder is made when it is missing and is set to 0750 with that group
/// (systemd makes it 0700 for root, the poke socket in it stays 0600), a socket left there by an earlier run is replaced, and the socket
/// is 0660 with that group. The owner stays the caller (root on a server). The caller removes the file when it stops listening.
///
/// # Errors
/// When the folder cannot be made or changed, another kind of file is in the way, or the socket cannot be bound or changed.
pub fn bind_group_listener(path: &Path, group: u32) -> Result<UnixListener, SystemError> {
    let failed = |error: io::Error| bind_error(path, &error).because(error);
    if let Some(folder) = path
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
    {
        if !folder.exists() {
            DirBuilder::new()
                .recursive(true)
                .mode(FOLDER_MODE)
                .create(folder)
                .map_err(failed)?;
        }
        std::os::unix::fs::chown(folder, None, Some(group)).map_err(failed)?;
        fs::set_permissions(folder, Permissions::from_mode(FOLDER_MODE)).map_err(failed)?;
    }
    match fs::symlink_metadata(path) {
        Ok(found) if found.file_type().is_socket() => fs::remove_file(path).map_err(failed)?,
        Ok(_) => {
            return Err(
                bind_error(path, &io::Error::from(io::ErrorKind::AlreadyExists))
                    .with_detail("another kind of file is in the way"),
            );
        }
        Err(_) => {}
    }
    let listener = UnixListener::bind(path).map_err(failed)?;
    std::os::unix::fs::chown(path, None, Some(group)).map_err(failed)?;
    fs::set_permissions(path, Permissions::from_mode(SOCKET_MODE)).map_err(failed)?;
    Ok(listener)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;
    use std::path::PathBuf;

    struct Folder(PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap_or_default();
        }
    }

    fn folder(name: &str) -> Folder {
        let path =
            std::env::temp_dir().join(format!("hobnix-listener-{name}-{}", std::process::id()));
        fs::remove_dir_all(&path).unwrap_or_default();
        fs::create_dir_all(&path).expect("temp folder");
        Folder(path)
    }

    #[test]
    fn the_folder_and_the_socket_belong_to_the_group_and_nobody_else() {
        let base = folder("modes");
        let group = fs::metadata(&base.0).expect("meta").gid();
        let path = base.0.join("run").join("web.sock");
        let _listener = bind_group_listener(&path, group).expect("bind");
        let socket = fs::metadata(&path).expect("socket");
        assert_eq!(socket.mode() & 0o777, SOCKET_MODE);
        assert_eq!(socket.gid(), group);
        let run = fs::metadata(base.0.join("run")).expect("folder");
        assert_eq!(run.mode() & 0o777, FOLDER_MODE);
        assert_eq!(run.gid(), group);
    }

    #[test]
    fn an_old_socket_is_replaced_and_another_file_is_not() {
        let base = folder("again");
        let group = fs::metadata(&base.0).expect("meta").gid();
        let path = base.0.join("web.sock");
        drop(bind_group_listener(&path, group).expect("first"));
        bind_group_listener(&path, group).expect("second");
        let plain = base.0.join("plain");
        fs::write(&plain, "x").expect("file");
        assert!(bind_group_listener(&plain, group).is_err());
        assert_eq!(fs::read_to_string(&plain).expect("kept"), "x");
    }
}
