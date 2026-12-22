//! `hobnix notify send [--dry-run] [--flush] [--category C] [--payload-file F] TITLE MESSAGE [PRIORITY]`: the words of `scripts/notify.sh`.
//! `--dry-run` says what would be sent; without it the message is sent, held for the quiet hours or kept for the digest, as `notify.sh` does.
//! `notify.sh` stays the script that works without this program (ADR 0034): nothing calls this yet.

use crate::output;
use hobnix_core::Result;
use hobnix_core::ops::{SendWords, notify_dry_run, notify_send};
use hobnix_core::system::{Config, Host};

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
            "--payload-file" => rest.next()?.clone_into(&mut words.payload_file),
            "--category" => rest.next()?.clone_into(&mut words.category),
            _ => words.args.push(word.clone()),
        }
    }
    Some((is_dry, words))
}

pub(super) fn run(args: &[String], config: &Config) -> Result<u8> {
    let Some((is_dry, mut words)) = parse(args) else {
        output::answer(USAGE)?;
        return Ok(EXIT_USAGE);
    };
    let host = Host::from_config(config);
    if is_dry {
        if let Some(lines) = notify_dry_run(&host, &words)? {
            output::answer(&lines)?;
            return Ok(0);
        }
    } else {
        // `HS_NOTIFY_KEYS`: the problems this message is about; `HS_NOTIFY_STRICT`: the caller wants to know when nobody took it
        words.keys = std::env::var("HS_NOTIFY_KEYS").unwrap_or_default();
        words.is_strict = std::env::var("HS_NOTIFY_STRICT").is_ok_and(|value| !value.is_empty());
        if let Some(code) = notify_send(&host, &words)? {
            return Ok(code);
        }
    }
    output::answer(USAGE)?;
    Ok(EXIT_USAGE)
}
