//! What the page says of an unlock (#1433, `parse_unlock` of scripts/web-serve.py): the status and the sentence made from the exit code and
//! the plain output of `hs sys unlock stdin`. The sentence never holds the passphrase.

/// The exit code of a run that could not be started.
pub const NOT_RUN_CODE: i32 = 127;

/// The sentence when the unlock could not be run, or took longer than three minutes.
pub const NOT_RUN: &str = "The unlock could not be run (or took longer than three minutes). Try `hs unlock` on the server.";

/// The line of `unlock.sh` that says another job held an instance and Incus was left off; what follows is who held it.
const SKIPPED: &str = "  ! Incus and the instances were not started: ";
/// The end of that line that is not part of who held it.
const TRY_AGAIN: &str = "; try again when it is done.";
/// The start of the line that says the start of Incus failed; the sentence after it says whether Incus is off now.
const FAILED: &str = "  ! The start of Incus failed. ";
const SWITCHED_OFF: &str = "Incus is switched off";
const NOT_SWITCHED_OFF: &str = "Switching Incus off failed too: it may still start";

/// How an unlock ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// The storage is unlocked (the sentence may tell what did not start).
    Ok,
    /// It did not unlock.
    Failed,
}

/// The status and the sentence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unlocked {
    /// How it ended.
    pub status: Status,
    /// What the page shows.
    pub reason: String,
}

fn ended(status: Status, reason: &str) -> Unlocked {
    Unlocked {
        status,
        reason: reason.to_owned(),
    }
}

/// The text of a line without its line end.
fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
}

/// Who held the instance when Incus was not started.
fn skipped_by(text: &str) -> Option<&str> {
    lines(text).find_map(|line| {
        let holder = line.strip_prefix(SKIPPED)?;
        let holder = holder.strip_suffix(TRY_AGAIN).unwrap_or(holder);
        (!holder.is_empty()).then_some(holder)
    })
}

/// How the start of Incus failed: the sentence that follows the line's start, without its full stop.
fn failed_start(text: &str) -> Option<&str> {
    lines(text).find_map(|line| {
        let rest = line.strip_prefix(FAILED)?.strip_suffix('.')?;
        (rest == SWITCHED_OFF || rest == NOT_SWITCHED_OFF).then_some(rest)
    })
}

/// The status and the sentence for the exit code and output of `hs sys unlock stdin`; the passphrase is covered up in the output first.
pub fn parse(code: i32, output: &str, passphrase: &str) -> Unlocked {
    let text = if passphrase.is_empty() {
        output.to_owned()
    } else {
        output.replace(passphrase, "***")
    };
    if code == 0 {
        if let Some(holder) = skipped_by(&text) {
            return ended(
                Status::Ok,
                &format!(
                    "Unlocked. Incus and the instances were not started: {holder}. Run `hs unlock` on the server when that job is done."
                ),
            );
        }
        return match failed_start(&text) {
            Some(SWITCHED_OFF) => ended(
                Status::Ok,
                "Unlocked, but the start of Incus failed. Incus is off until `hs unlock` runs again on the server. Apps that had already started keep running and are not stopped cleanly by a shutdown now: run `hs unlock` again before one.",
            ),
            Some(_) => ended(
                Status::Ok,
                "Unlocked, but the start of Incus failed and it could not be switched off: it may still start. Run `hs unlock` on the server again, and before a shutdown.",
            ),
            None => ended(Status::Ok, "Unlocked. The services are starting."),
        };
    }
    let low = text.to_lowercase();
    if code == NOT_RUN_CODE {
        return ended(Status::Failed, NOT_RUN);
    }
    if [
        "opens nothing",
        "not the passphrase",
        "did not accept",
        "vault did not open",
    ]
    .iter()
    .any(|sign| low.contains(sign))
    {
        return ended(Status::Failed, "Wrong passphrase.");
    }
    if low.contains("still locked") {
        return ended(
            Status::Failed,
            "Some disks stayed locked. Check them with `hs unlock --status` on the server.",
        );
    }
    ended(
        Status::Failed,
        "Unlocking failed. Check `hs unlock --status` on the server.",
    )
}

#[cfg(test)]
mod tests;
