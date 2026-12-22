//! `hobnix backup-init check --device <path>`: the safety check of `hs backup init` (#1443). It only reads and prints `ok` or
//! `refused<TAB><paths>`; the sentence, the plan, the typed name and the erasing stay in scripts/backup.sh.
//!
//! Exit codes: 0 after its line; 1 when `lsblk` is missing or fails or its answer cannot be read (the caller then runs its own check);
//! 101 when the line could not be written.

use crate::output::{self, EXIT_OUTPUT_LOST};
use hobnix_core::backup_init;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use std::path::PathBuf;

const USAGE: &str = "usage: hobnix backup-init check --device <path>";

/// `hobnix backup-init check --device <path>`.
pub(crate) fn run(rest: &[String], config: &Config) -> Result<u8> {
    let [word, option, device] = rest else {
        return Err(Error::refused(USAGE));
    };
    if word != "check" || option != "--device" {
        return Err(Error::refused(USAGE));
    }
    let verdict = backup_init::check(&Host::from_config(config), &PathBuf::from(device))?;
    if output::line(backup_init::verdict_line(&verdict)).is_err() {
        return Ok(EXIT_OUTPUT_LOST);
    }
    Ok(EXIT_OK)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bad_line_is_refused() {
        let config = Config::from_env();
        for line in [
            &[][..],
            &["check"],
            &["check", "--device"],
            &["apply", "--device", "/dev/sdb"],
            &["check", "--disk", "/dev/sdb"],
        ] {
            let words: Vec<String> = line.iter().map(ToString::to_string).collect();
            assert!(matches!(run(&words, &config), Err(Error::Refused(_))));
        }
    }
}
