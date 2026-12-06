//! `hobnix event-notify [--spool DIR]...`: one run of the event notifier of the core (`hobnix_core::events::notify`), the work of
//! `event-notify.py run`. The timer `hs-event-notify` runs it through scripts/event-notify.sh while `hobnixd` is stopped (#1341 step 4).
//! Warnings go to stderr as `hs-event-notify: <line>`; the exit code is 0 unless the words are wrong, so the timer is never held up.

use crate::output;
use hobnix_core::EXIT_OK;
use hobnix_core::events::notify::{NotifyPaths, notify_pending};
use hobnix_core::system::{Config, Host};
use std::path::PathBuf;

const EXIT_USAGE: u8 = 2;
const USAGE: &str = "usage: event-notify [--spool DIR]...";

/// The folders of `--spool DIR`; None for any other word.
fn spools(args: &[String]) -> Option<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut rest = args.iter();
    while let Some(word) = rest.next() {
        if word != "--spool" {
            return None;
        }
        found.push(PathBuf::from(rest.next()?));
    }
    Some(found)
}

pub(crate) fn run(args: &[String], config: &Config) -> u8 {
    let Some(spools) = spools(args) else {
        let written = output::error_line(format_args!("hobnix: {USAGE}"));
        return output::exit_with(written, EXIT_USAGE);
    };
    let host = Host::from_config(config);
    let report = notify_pending(&NotifyPaths::from_config(config), &spools, host.scripts());
    for warning in &report.warnings {
        // a lost warning does not change the run
        output::error_line(format_args!("hs-event-notify: {warning}")).unwrap_or_default();
    }
    EXIT_OK
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(args: &[&str]) -> Vec<String> {
        args.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn only_spool_folders_are_words() {
        assert_eq!(spools(&words(&[])), Some(Vec::new()));
        assert_eq!(
            spools(&words(&["--spool", "/a", "--spool", "/b"])),
            Some(vec![PathBuf::from("/a"), PathBuf::from("/b")])
        );
        assert_eq!(spools(&words(&["--spool"])), None);
        assert_eq!(spools(&words(&["run"])), None);
    }
}
