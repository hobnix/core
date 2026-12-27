//! The open flags std has no name for. The core has no libc, so the numbers of the architectures a server runs on are here.

/// `O_NOFOLLOW | O_NONBLOCK` of Linux: a link in the last name is refused, and a FIFO does not make the open wait.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub(crate) const OPEN_FLAGS: i32 = 0o400_000 | 0o4_000;
#[cfg(all(target_os = "linux", any(target_arch = "aarch64", target_arch = "arm")))]
pub(crate) const OPEN_FLAGS: i32 = 0o100_000 | 0o4_000;
#[cfg(not(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64", target_arch = "arm")
)))]
compile_error!(
    "OPEN_FLAGS (O_NOFOLLOW | O_NONBLOCK) is known only for Linux on x86_64, aarch64 and arm"
);
