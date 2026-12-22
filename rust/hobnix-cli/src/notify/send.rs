//! `hobnix notify send [--dry-run] [--flush] [--category C] [--payload-file F] TITLE MESSAGE [PRIORITY]`: the words of `scripts/notify.sh`.
//! Only `--dry-run` is answered here (what would be sent, no write); anything else ends with 75 ("nothing was done, the script takes it"):
//! the sending is a later step, and `notify.sh` stays the script that works without this program (ADR 0034).

use crate::output;
use hobnix_core::Result;
use hobnix_core::ops::{SendWords, notify_dry_run};
use hobnix_core::system::{Config, Host};

/// The exit code of "nothing was done": the caller runs the script (sysexits `EX_TEMPFAIL`).
const EXIT_NOTHING_DONE: u8 = 75;
const EXIT_USAGE: u8 = 1;

const USAGE: &str = "usage: hs notify [--dry-run] [--category <name>] [--payload-file <file>] <title> <message> [priority]
  priority   min, low, default, high or urgent (default: the category's)
  category   alarm, lock, problem, ok, start, stop, info or heartbeat: sets the icon (default: from the priority)
  --payload-file  the JSON of an event: a channel that can draw it (Matrix card) uses it, the others ignore it
  --dry-run  only print what would be sent
  --flush    send what the quiet hours held back (no title or message)
";

/// The words of the script's loop; None for its `usage`.
fn parse(args: &[String]) -> Option<(bool, SendWords)> {
    let mut is_dry = false;
    let mut words = SendWords::default();
    let mut rest = args.iter();
    while let Some(word) = rest.next() {
        match word.as_str() {
            "--dry-run" => is_dry = true,
            "--flush" => words.flush = true,
            // the value of --payload-file is read by the sender, not by a dry run
            "--payload-file" => {
                rest.next()?;
            }
            "--category" => rest.next()?.clone_into(&mut words.category),
            _ => words.args.push(word.clone()),
        }
    }
    Some((is_dry, words))
}

pub(super) fn run(args: &[String], config: &Config) -> Result<u8> {
    let Some((is_dry, words)) = parse(args) else {
        output::answer(USAGE)?;
        return Ok(EXIT_USAGE);
    };
    if !is_dry {
        return Ok(EXIT_NOTHING_DONE);
    }
    if let Some(lines) = notify_dry_run(&Host::from_config(config), &words)? {
        output::answer(&lines)?;
        return Ok(0);
    }
    output::answer(USAGE)?;
    Ok(EXIT_USAGE)
}
