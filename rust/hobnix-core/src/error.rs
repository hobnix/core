//! Typed errors and the exit-code map shared by every command.

use std::fmt;

/// Exit code: success.
pub const EXIT_OK: u8 = 0;
/// Exit code: the request was refused (bad input, not allowed).
pub const EXIT_REFUSED: u8 = 1;
/// Exit code: the thing asked for does not exist.
pub const EXIT_MISSING: u8 = 2;

/// The cause of an error: another error, typed, kept for `source()`.
pub type Cause = Box<dyn std::error::Error + Send + Sync + 'static>;

/// The text of an error and what caused it. Neither holds a secret: an error whose text or fields can show one is not used as a cause.
#[derive(Debug)]
pub struct Reason {
    message: String,
    cause: Option<Cause>,
}

impl Reason {
    fn new(message: impl Into<String>) -> Reason {
        Reason {
            message: message.into(),
            cause: None,
        }
    }

    /// The text the user sees.
    pub fn message(&self) -> &str {
        &self.message
    }
}

/// What went wrong, in terms the caller can act on.
#[derive(Debug)]
pub enum Error {
    /// The request is not carried out as asked: bad input, not allowed, or not in the present state. The text says why.
    Refused(Reason),
    /// Something the request needs is not there, such as a database or an environment variable. It has an exit code of its own.
    Missing(Reason),
    /// The work did not succeed: a file, a program, the database or a record let it down.
    Failed(Reason),
}

/// What a function of this library returns: its value, or the [`Error`] to show.
pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    /// A [`Error::Refused`] with this text and no cause.
    pub fn refused(message: impl Into<String>) -> Error {
        Error::Refused(Reason::new(message))
    }

    /// A [`Error::Missing`] with this text and no cause.
    pub fn missing(message: impl Into<String>) -> Error {
        Error::Missing(Reason::new(message))
    }

    /// A [`Error::Failed`] with this text and no cause.
    pub fn failed(message: impl Into<String>) -> Error {
        Error::Failed(Reason::new(message))
    }

    /// The same error with `cause` as its source. A cause that is already there is replaced.
    #[must_use]
    pub fn because(mut self, cause: impl Into<Cause>) -> Error {
        match &mut self {
            Error::Refused(reason) | Error::Missing(reason) | Error::Failed(reason) => {
                reason.cause = Some(cause.into());
            }
        }
        self
    }

    /// The text the user sees.
    pub fn message(&self) -> &str {
        self.reason().message()
    }

    /// Process exit code for this error.
    pub fn exit_code(&self) -> u8 {
        match self {
            Error::Refused(_) => EXIT_REFUSED,
            Error::Missing(_) => EXIT_MISSING,
            Error::Failed(_) => 1,
        }
    }

    fn reason(&self) -> &Reason {
        match self {
            Error::Refused(reason) | Error::Missing(reason) | Error::Failed(reason) => reason,
        }
    }
}

/// The message only: the cause is not part of the line a caller reads.
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.reason()
            .cause
            .as_deref()
            .map(|cause| -> &(dyn std::error::Error + 'static) { cause })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error as _;
    use std::io;

    fn one_of_each() -> [Error; 3] {
        [Error::refused("x"), Error::missing("x"), Error::failed("x")]
    }

    #[test]
    fn exit_codes() {
        assert_eq!(EXIT_OK, 0);
        assert_eq!(Error::refused("a").exit_code(), 1);
        assert_eq!(Error::missing("a").exit_code(), 2);
        assert_eq!(Error::failed("a").exit_code(), 1);
    }

    #[test]
    fn display_is_message_only() {
        let error = Error::missing("no disk").because(io::Error::other("gone"));
        assert_eq!(error.to_string(), "no disk");
        assert_eq!(error.message(), "no disk");
    }

    #[test]
    fn the_cause_is_the_source() {
        for error in one_of_each() {
            let caused = error.because(io::Error::other("disk"));
            let cause = caused
                .source()
                .and_then(|source| source.downcast_ref::<io::Error>())
                .expect("the io error");
            assert_eq!(cause.to_string(), "disk");
            assert_eq!(caused.to_string(), "x");
        }
    }

    #[test]
    fn an_error_without_cause_has_no_source() {
        for error in one_of_each() {
            assert!(error.source().is_none(), "{error:?}");
        }
    }

    #[test]
    fn the_error_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Error>();
    }
}
