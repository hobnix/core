//! A fake of the domain controller's files and the clock: what a test puts in is what it gets.

use crate::system::SystemError;
use crate::system::dc::Dc;

/// The fake [`Dc`].
#[derive(Debug, Clone, Default)]
pub struct FakeDc {
    /// `HS_DC_REALM`.
    pub realm: Option<String>,
    /// `HS_DC_TLS`; empty is Samba's folder.
    pub tls: String,
    /// The end date of the CA; None is no CA.
    pub ca_end: Option<String>,
    /// Seconds since 1970.
    pub now: i64,
}

impl Dc for FakeDc {
    fn realm_override(&self) -> Option<String> {
        self.realm.clone()
    }

    fn tls_folder(&self) -> String {
        if self.tls.is_empty() {
            "/var/lib/samba/private/tls".to_string()
        } else {
            self.tls.clone()
        }
    }

    fn ca_end_date(&self) -> Result<Option<String>, SystemError> {
        Ok(self.ca_end.clone())
    }

    fn now_seconds(&self) -> i64 {
        self.now
    }
}
