use super::*;

// The expected sentences are what `parse_unlock` of scripts/web-serve.py gives for the same exit code and output.

fn is(code: i32, output: &str, status: Status, reason: &str) {
    assert_eq!(
        parse(code, output, "secret"),
        Unlocked {
            status,
            reason: reason.to_owned()
        },
        "{code} {output:?}"
    );
}

const CASES: [(i32, &str, Status, &str); 16] = [
    (
        0,
        "  ! Incus and the instances were not started: backup of ct1; try again when it is done.\nrest\n",
        Status::Ok,
        "Unlocked. Incus and the instances were not started: backup of ct1. Run `hs unlock` on the server when that job is done.",
    ),
    (
        0,
        "x\n  ! Incus and the instances were not started: job a\r\n",
        Status::Ok,
        "Unlocked. Incus and the instances were not started: job a. Run `hs unlock` on the server when that job is done.",
    ),
    (
        0,
        "  ! The start of Incus failed. Incus is switched off.\n",
        Status::Ok,
        "Unlocked, but the start of Incus failed. Incus is off until `hs unlock` runs again on the server. Apps that had already started keep running and are not stopped cleanly by a shutdown now: run `hs unlock` again before one.",
    ),
    (
        0,
        "  ! The start of Incus failed. Switching Incus off failed too: it may still start.\n",
        Status::Ok,
        "Unlocked, but the start of Incus failed and it could not be switched off: it may still start. Run `hs unlock` on the server again, and before a shutdown.",
    ),
    (
        0,
        "all fine\n",
        Status::Ok,
        "Unlocked. The services are starting.",
    ),
    (0, "", Status::Ok, "Unlocked. The services are starting."),
    (
        127,
        "",
        Status::Failed,
        "The unlock could not be run (or took longer than three minutes). Try `hs unlock` on the server.",
    ),
    (
        124,
        "",
        Status::Failed,
        "Unlocking failed. Check `hs unlock --status` on the server.",
    ),
    (
        1,
        "The vault did not open\n",
        Status::Failed,
        "Wrong passphrase.",
    ),
    (
        1,
        "This opens nothing here",
        Status::Failed,
        "Wrong passphrase.",
    ),
    (
        1,
        "disk X is still locked",
        Status::Failed,
        "Some disks stayed locked. Check them with `hs unlock --status` on the server.",
    ),
    (
        1,
        "mystery",
        Status::Failed,
        "Unlocking failed. Check `hs unlock --status` on the server.",
    ),
    (
        1,
        "the passphrase secret is not the passphrase",
        Status::Failed,
        "Wrong passphrase.",
    ),
    (
        0,
        "  ! Incus and the instances were not started: say secret now\n",
        Status::Ok,
        "Unlocked. Incus and the instances were not started: say *** now. Run `hs unlock` on the server when that job is done.",
    ),
    (
        0,
        "  ! The start of Incus failed. Something else.\n",
        Status::Ok,
        "Unlocked. The services are starting.",
    ),
    (
        1,
        "  ! Incus and the instances were not started: x\n",
        Status::Failed,
        "Unlocking failed. Check `hs unlock --status` on the server.",
    ),
];

#[test]
fn the_sentences_are_those_of_python() {
    for (code, output, status, reason) in CASES {
        is(code, output, status, reason);
    }
}

#[test]
fn an_empty_passphrase_covers_up_nothing_and_the_sentence_never_holds_one() {
    let said = parse(
        0,
        "  ! Incus and the instances were not started: job secret\n",
        "secret",
    );
    assert!(!said.reason.contains("secret"), "{}", said.reason);
    assert_eq!(
        parse(1, "fail", "").reason,
        "Unlocking failed. Check `hs unlock --status` on the server."
    );
}
