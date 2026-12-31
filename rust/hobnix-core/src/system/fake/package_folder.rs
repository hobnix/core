//! A fake of the files of the packages: what a test puts in is what it gets.

use crate::system::error::SystemError;
use crate::system::package_catalog::Verdict;
use crate::system::package_folder::{PackageFolders, PackagePin};
use std::collections::BTreeMap;
use std::path::Path;

/// The fake [`PackageFolders`].
#[derive(Debug, Clone, Default)]
pub struct FakePackageFolders {
    /// What a read of each file gives, by repository, package path and file name; a file that is not here is not in the package.
    pub files: BTreeMap<(String, String, String), Verdict<Vec<u8>>>,
    /// The reason a staging is refused; None: the folder is made.
    pub stage_refusal: Option<String>,
}

impl PackageFolders for FakePackageFolders {
    fn stage(&self, _pin: &PackagePin, _into: &Path) -> Result<Verdict<()>, SystemError> {
        Ok(match &self.stage_refusal {
            Some(reason) => Verdict::Refused(reason.clone()),
            None => Verdict::Accepted(()),
        })
    }

    fn read(
        &self,
        pin: &PackagePin,
        file: &str,
        _limit: Option<usize>,
    ) -> Result<Verdict<Vec<u8>>, SystemError> {
        let key = (pin.repository.clone(), pin.path.clone(), file.to_string());
        Ok(self.files.get(&key).cloned().unwrap_or_else(|| {
            Verdict::Refused(format!("{}: {file} is not in the package", pin.repository))
        }))
    }

    fn commit_of(&self, _repository: &str, _tag: &str) -> Result<Option<String>, SystemError> {
        Ok(None)
    }

    fn read_tagged(
        &self,
        repository: &str,
        _tag: &str,
        path: &str,
        file: &str,
        _limit: Option<usize>,
    ) -> Result<Verdict<Vec<u8>>, SystemError> {
        let key = (repository.to_string(), path.to_string(), file.to_string());
        Ok(self.files.get(&key).cloned().unwrap_or_else(|| {
            Verdict::Refused(format!("{repository}: {file} is not in the package"))
        }))
    }
}
