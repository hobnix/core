use super::*;
use crate::system::fake::{FakeKernel, FakeResticRead, FakeScripts, FakeSystemd};
use std::collections::BTreeMap;

const SNAPSHOTS: &str = r#"[{"id":"aaaaaaaa11111111","time":"2026-10-20T04:00:01.5Z"},{"id":"bbbbbbbb22222222","time":"2026-10-21T04:00:02Z"},{"id":"cccccccc33333333","time":"2026-10-22T04:00:03Z"},{"id":"dddddddd44444444","time":"2026-10-23T04:00:04Z"}]"#;

/// What `restic ls <id> /etc/nixos` printed for recorded snapshots (the first line is the one restic puts in front).
const BOTH_AND_VENDOR: &str = "snapshot aaaaaaaa of [/etc/nixos /home] filtered by [/etc/nixos] at 2026-10-20 04:00:01 +0000 UTC):\n\n/etc/nixos\n/etc/nixos/hardware-configuration.nix\n/etc/nixos/machine.nix\n/etc/nixos/machine.toml\n/etc/nixos/vendor\n/etc/nixos/vendor/capabilities.lock\n/etc/nixos/vendor/nested\n/etc/nixos/vendor/nested/deep.nix\n";
/// Files with similar names only: no exact line matches.
const LOOKALIKES: &str = "/etc/nixos\n/etc/nixos/machine.toml.bak\n/etc/nixos/machine.nix~\n/etc/nixos/old/machine.toml\n/etc/nixos/vendor-old/capabilities.lock\n/etc/nixos/vendor/capabilities.lock.bak\n";
/// A restic that lists the first level only: `vendor` is there, the lock is in the second listing.
const FIRST_LEVEL: &str = "/etc/nixos\n/etc/nixos/machine.toml\n/etc/nixos/vendor\n";
const VENDOR_LEVEL: &str = "/etc/nixos/vendor\n/etc/nixos/vendor/capabilities.lock\n";

fn host(restic: FakeResticRead) -> Host {
    Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
    .with_restic(Box::new(restic))
}

fn files() -> Vec<String> {
    vec!["machine.toml".to_string(), "machine.nix".to_string()]
}

fn lines_of(ls: &[(&str, &str, &str)], failing: bool) -> Result<Vec<String>> {
    let ls: BTreeMap<(String, String), Vec<u8>> = ls
        .iter()
        .map(|(id, path, text)| {
            (
                ((*id).to_string(), (*path).to_string()),
                text.as_bytes().to_vec(),
            )
        })
        .collect();
    let host = host(FakeResticRead {
        snapshots: SNAPSHOTS.into(),
        ls,
        failing,
        ..FakeResticRead::default()
    });
    list_lines(
        &host,
        Path::new("/r"),
        Path::new("/p"),
        "/etc/nixos",
        &files(),
    )
}

/// The old test: the exact line of the file is in the listing of the snapshot.
fn old_way(listing: &str, path: &str) -> bool {
    listing.lines().any(|line| line == path)
}

#[test]
fn one_line_per_snapshot_in_the_order_restic_gives_them() {
    let lines = lines_of(
        &[
            ("aaaaaaaa", "/etc/nixos", BOTH_AND_VENDOR),
            (
                "bbbbbbbb",
                "/etc/nixos",
                "/etc/nixos\n/etc/nixos/machine.toml\n",
            ),
            ("cccccccc", "/etc/nixos", LOOKALIKES),
        ],
        false,
    )
    .unwrap();
    assert_eq!(
        lines,
        [
            "aaaaaaaa\t2026-10-20 04:00\tmachine.toml, machine.nix, vendor/",
            "bbbbbbbb\t2026-10-21 04:00\tmachine.toml",
            "cccccccc\t2026-10-22 04:00\t-",
            "dddddddd\t2026-10-23 04:00\t-",
        ]
    );
}

#[test]
fn the_new_way_agrees_with_the_exact_line_match_of_the_old_one() {
    for (listing, toml, nix, lock) in [
        (BOTH_AND_VENDOR, true, true, true),
        (LOOKALIKES, false, false, false),
        ("", false, false, false),
        ("/etc/nixos/machine.nix\n", false, true, false),
        (
            "/etc/nixos/machine.toml \n/etc/nixos/Machine.toml\n",
            false,
            false,
            false,
        ),
        ("/etc/nixos/vendor/capabilities.lock\n", false, false, true),
    ] {
        let held = held_by(
            &host(FakeResticRead {
                ls: BTreeMap::from([(
                    ("aaaaaaaa".to_string(), "/etc/nixos".to_string()),
                    listing.as_bytes().to_vec(),
                )]),
                ..FakeResticRead::default()
            }),
            Path::new("/r"),
            Path::new("/p"),
            "aaaaaaaa",
            "/etc/nixos",
            &files(),
        )
        .unwrap();
        let mut old = Vec::new();
        if old_way(listing, "/etc/nixos/machine.toml") {
            old.push("machine.toml");
        }
        if old_way(listing, "/etc/nixos/machine.nix") {
            old.push("machine.nix");
        }
        if old_way(listing, "/etc/nixos/vendor/capabilities.lock") {
            old.push("vendor/");
        }
        let old = if old.is_empty() {
            "-".to_string()
        } else {
            old.join(", ")
        };
        assert_eq!(held, old, "{listing}");
        assert_eq!(
            (toml, nix, lock),
            (
                old_way(listing, "/etc/nixos/machine.toml"),
                old_way(listing, "/etc/nixos/machine.nix"),
                old_way(listing, "/etc/nixos/vendor/capabilities.lock")
            )
        );
    }
}

#[test]
fn a_restic_that_lists_one_level_gets_a_second_listing_of_the_vendor_folder() {
    let lines = lines_of(
        &[
            ("aaaaaaaa", "/etc/nixos", FIRST_LEVEL),
            ("aaaaaaaa", "/etc/nixos/vendor", VENDOR_LEVEL),
        ],
        false,
    )
    .unwrap();
    assert_eq!(
        lines[0],
        "aaaaaaaa\t2026-10-20 04:00\tmachine.toml, vendor/"
    );
}

#[test]
fn a_failing_restic_or_an_odd_list_is_an_error() {
    // restic ends with an error for every path: the old code held nothing for it
    let lines = lines_of(&[], true);
    assert!(lines.is_err(), "the list of snapshots failed too");
    for odd in [
        r#"{"id":"x"}"#,
        r#"[{"id":"aaaaaaaa"}]"#,
        "not json",
        r#"[{"time":"2026-10-20T04:00:01Z"}]"#,
    ] {
        let host = host(FakeResticRead {
            snapshots: odd.into(),
            ..FakeResticRead::default()
        });
        let result = list_lines(
            &host,
            Path::new("/r"),
            Path::new("/p"),
            "/etc/nixos",
            &files(),
        );
        assert!(result.is_err(), "{odd}");
    }
}

#[test]
fn a_list_without_snapshots_has_no_lines() {
    let host = host(FakeResticRead {
        snapshots: "[]".into(),
        ..FakeResticRead::default()
    });
    let lines = list_lines(
        &host,
        Path::new("/r"),
        Path::new("/p"),
        "/etc/nixos",
        &files(),
    );
    assert_eq!(lines.unwrap(), Vec::<String>::new());
}
