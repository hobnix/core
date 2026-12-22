//! `hs sys <words>` that never ends on its own and prints a line at a time (#1432): the log streams of the web interface
//! (`ct follow`, `docker follow`, `logs follow`, `state events-follow`). Started as `run_sys_read` starts a read, in a process group of its
//! own: `hs` is a script that starts the real follower, and dropping the handle must end that one too.

use super::super::error::{SystemError, SystemErrorKind, SystemName};
use super::super::follow::{Follower, LineFollower, Watch};
use super::super::process::Stderr;
use super::BashScripts;

impl BashScripts {
    /// The lines of `hs sys <argv>` as they come; the program and what it started are killed when the handle is dropped.
    pub(super) fn run_sys_follow(
        &self,
        argv: &[String],
        actor: &str,
    ) -> Result<Box<dyn LineFollower>, SystemError> {
        let Some(program) = self.sys.program.as_ref() else {
            return Err(SystemError::new(
                SystemName::Scripts,
                "follow",
                "hs sys",
                SystemErrorKind::NotFound,
            ));
        };
        let mut words: Vec<&str> = vec!["sys"];
        words.extend(argv.iter().map(String::as_str));
        let env = self.sys_environment(actor);
        let follower = Follower::start(&Watch {
            program,
            args: &words,
            search_path: &self.search_path,
            env: &env,
            system: SystemName::Scripts,
            action: "follow",
            object: "hs sys",
            in_group: true,
            errors: Stderr::Dropped,
        })?;
        Ok(Box::new(follower))
    }
}
