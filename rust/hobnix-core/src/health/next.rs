//! `scripts/health.sh next`: every problem that is not acknowledged, with the command that helps. The script takes the first block of
//! `health-check.sh --dry-run` (the texts, or `No problems found.`) and gives each text the first fix command whose words it contains.

const SHARE_WORDS: &str = "hs share ";

/// The fix command `hs health` shows for a problem text (`hint` of scripts/health.sh; the first match wins).
pub(super) fn hint(text: &str) -> String {
    let has = |words: &[&str]| words.iter().any(|word| text.contains(word));
    if let Some(command) = share_permission_command(text) {
        return command;
    }
    let command = if text.contains("hs pool bulk replace") {
        "hs pool bulk replace"
    } else if has(&["Locked", "locked", "unlock"]) {
        "hs unlock"
    } else if has(&["Backup", "backup"]) {
        "hs backup status"
    } else if has(&["temp disk", "temp-disk"]) {
        "hs disk temp eject"
    } else if has(&["SMART", "Disk", "disk", "BAD", "WATCH"]) {
        "hs disk list"
    } else if has(&["Parity", "parity", "sync", "SnapRAID"]) {
        "hs job list"
    } else if has(&["Pool", "pool", "DEGRADED", "FAULTED", "ONLINE"]) {
        "hs pool bulk"
    } else if has(&["full", "free space", "space"]) {
        "hs share list"
    } else if has(&["Job", "job", "failed", "unit"]) {
        "hs job list"
    } else {
        "hs doctor"
    };
    command.to_string()
}

/// The first case of the script: `*"hs share "*" perm"*` matches, and `sed` then keeps the last `hs share <word> perm` of the text; when
/// the words stand apart, `sed` changes nothing and the whole text is the answer.
fn share_permission_command(text: &str) -> Option<String> {
    let start = text.find(SHARE_WORDS)?;
    if !text.get(start + SHARE_WORDS.len()..)?.contains(" perm") {
        return None;
    }
    let mut last = None;
    for (at, _) in text.match_indices(SHARE_WORDS) {
        let after = text.get(at + SHARE_WORDS.len()..).unwrap_or_default();
        let word = after.split(' ').next().unwrap_or_default();
        let is_command = after
            .get(word.len()..)
            .is_some_and(|rest| rest.starts_with(" perm"));
        if !word.is_empty() && is_command {
            last = Some(format!("hs share {word} perm"));
        }
    }
    Some(last.unwrap_or_else(|| text.to_string()))
}

/// The lines of `hs sys health next`: the text, a tab, the command; nothing when there is no problem.
pub(super) fn lines(texts: &[&str]) -> String {
    let mut out = String::new();
    for text in texts.iter().filter(|text| !text.is_empty()) {
        for word in [text, "\t", hint(text).as_str(), "\n"] {
            out.push_str(word);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_match_wins() {
        assert_eq!(hint("storage is Locked"), "hs unlock");
        assert_eq!(hint("the backup disk is full"), "hs backup status");
        assert_eq!(hint("a disk is full"), "hs disk list");
        assert_eq!(hint("nothing known"), "hs doctor");
        assert_eq!(hint("run hs pool bulk replace now"), "hs pool bulk replace");
    }

    #[test]
    fn a_share_permission_hint_keeps_the_last_command() {
        assert_eq!(
            hint("see hs share media perm and hs share kids perm."),
            "hs share kids perm"
        );
        assert_eq!(hint("hs share a b perm"), "hs share a b perm");
    }

    #[test]
    fn no_problem_gives_no_line() {
        assert_eq!(lines(&["x"]), "x\ths doctor\n");
        assert_eq!(lines(&[]), "");
    }
}
