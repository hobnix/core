use super::*;
use crate::system::fake::{FakeMachine, FakeStorageProbe};
use crate::system::{ProbeAnswer, Tool};

fn probe(installed: &[Tool], calls: &[(Tool, &[&str], &str, bool)]) -> FakeStorageProbe {
    FakeStorageProbe {
        installed: installed.iter().copied().collect(),
        answers: calls
            .iter()
            .map(|(tool, args, text, is_good)| {
                (
                    FakeStorageProbe::key(*tool, args),
                    ProbeAnswer {
                        text: (*text).to_string(),
                        is_good: *is_good,
                    },
                )
            })
            .collect(),
        ..FakeStorageProbe::default()
    }
}

fn run(probe: FakeStorageProbe, machine: Option<&str>) -> Vec<(String, String)> {
    let host = Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_storage_probe(Box::new(probe))
    .with_machine(Box::new(FakeMachine {
        current: machine.map(str::to_string),
        ..FakeMachine::default()
    }));
    space(&host, 0)
        .expect("problems")
        .into_iter()
        .map(|problem| (problem.key, problem.text))
        .collect()
}

const ALL: [Tool; 4] = [Tool::Df, Tool::Mountpoint, Tool::Find, Tool::Zpool];

#[test]
fn the_system_disk_and_the_pools_are_reported_from_90_percent() {
    let found = run(
        probe(
            &ALL,
            &[
                (Tool::Df, &["--output=pcent", "/"], "Use%\n 90%\n", true),
                (
                    Tool::Zpool,
                    &["list", "-H", "-o", "name,cap"],
                    "tank\t89%\nfast\t95%\nodd\t-\n",
                    true,
                ),
            ],
        ),
        None,
    );
    assert_eq!(
        found,
        [
            ("space:/".to_string(), "/ is 90 % full".to_string()),
            (
                "space:pool:fast".to_string(),
                "ZFS pool fast is 95 % full".to_string()
            ),
        ]
    );
}

#[test]
fn the_snapraid_view_counts_only_when_it_is_mounted_and_the_cache_only_with_old_files() {
    let mut calls = vec![
        (Tool::Df, &["--output=pcent", "/"][..], "Use%\n 10%\n", true),
        (
            Tool::Df,
            &["--output=pcent", "/bulk"][..],
            "Use%\n 91%\n",
            true,
        ),
        (
            Tool::Df,
            &["--output=pcent", "/mnt/bulk/cache"][..],
            "Use%\n 97%\n",
            true,
        ),
        (Tool::Mountpoint, &["-q", "/bulk"][..], "", true),
        (Tool::Mountpoint, &["-q", "/mnt/bulk/cache"][..], "", true),
    ];
    let machine = Some("bulkType = \"snapraid\"\n");
    let found = run(probe(&ALL, &calls), machine);
    assert_eq!(
        found,
        [("space:/bulk".to_string(), "/bulk is 91 % full".to_string())]
    );
    calls.push((
        Tool::Find,
        &[
            "/mnt/bulk/cache",
            "-type",
            "f",
            "-mmin",
            "+60",
            "-print",
            "-quit",
        ][..],
        "/mnt/bulk/cache/old.bin\n",
        true,
    ));
    let second = run(probe(&ALL, &calls), machine);
    assert_eq!(second[1].0, "space:cache");
    assert_eq!(
        second[1].1,
        "the upload cache is 97 % full and is not being emptied. Details: hs cache-mover"
    );
    // not mounted: not asked
    calls.retain(|(tool, args, _, _)| !(*tool == Tool::Mountpoint && args.contains(&"/bulk")));
    assert!(
        run(probe(&ALL, &calls), machine)
            .iter()
            .all(|(key, _)| key != "space:/bulk")
    );
}
