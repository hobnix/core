//! A fake of the scripts of a removal: what was asked for is in [`Changes`].

use super::Changes;
use crate::Secret;
use crate::system::error::SystemError;
use crate::system::package_tools::{KeptSecret, PackageTools, SecretFacts};

/// The fake [`PackageTools`].
#[derive(Debug, Clone, Default)]
pub struct FakePackageTools {
    /// The secrets kept for any package.
    pub secrets: Vec<KeptSecret>,
    /// The calls that change something.
    pub changes: Changes,
    /// What there is of any declared secret; None: the package declares none.
    pub facts: Option<SecretFacts>,
    /// Why a value is not stored; None: it is.
    pub set_refusal: Option<&'static str>,
}

impl PackageTools for FakePackageTools {
    fn secret_facts(
        &self,
        _package: &str,
        _secret: &str,
    ) -> Result<Option<SecretFacts>, SystemError> {
        Ok(self.facts.clone())
    }

    fn set_secret(
        &self,
        package: &str,
        secret: &str,
        _value: &Secret,
    ) -> Result<Option<String>, SystemError> {
        self.changes
            .record(format!("set_secret {package} {secret}"));
        Ok(self.set_refusal.map(str::to_string))
    }

    fn secrets(&self, _package: &str) -> Result<Vec<KeptSecret>, SystemError> {
        Ok(self.secrets.clone())
    }

    fn drop_secrets(&self, package: &str) -> Result<(), SystemError> {
        self.changes.record(format!("drop_secrets {package}"));
        Ok(())
    }

    fn retire_options(&self, package: &str) -> Result<(), SystemError> {
        self.changes.record(format!("retire_options {package}"));
        Ok(())
    }

    fn unvendor(&self, package: &str) -> Result<(), SystemError> {
        self.changes.record(format!("unvendor {package}"));
        Ok(())
    }

    fn refresh_options(&self) -> Result<Vec<String>, SystemError> {
        self.changes.record("refresh_options".to_string());
        Ok(Vec::new())
    }
}
