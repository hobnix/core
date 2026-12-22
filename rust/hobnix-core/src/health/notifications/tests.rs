use super::*;
use crate::system::ProviderAnswer;
use crate::system::fake::{FakeDiskReads, FakeNotifyChannels};

fn found(on: bool, channels: FakeNotifyChannels) -> Vec<String> {
    let reads = FakeDiskReads {
        capabilities: std::collections::BTreeSet::from_iter(
            on.then(|| "notifications".to_string()),
        ),
        ..FakeDiskReads::default()
    };
    let host = Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_disk_reads(Box::new(reads))
    .with_notify_channels(Box::new(channels));
    notifications(&host, 0)
        .expect("problems")
        .into_iter()
        .map(|problem| problem.key)
        .collect()
}

fn channels(files: &[(&str, &str)], answer: Option<(&str, bool)>) -> FakeNotifyChannels {
    FakeNotifyChannels {
        channels: files
            .iter()
            .map(|(name, text)| ((*name).to_string(), false, (*text).to_string()))
            .collect(),
        answers: answer
            .map(|(text, is_good)| {
                [(
                    ("ntfy".to_string(), "where".to_string()),
                    ProviderAnswer {
                        text: text.to_string(),
                        is_good,
                    },
                )]
                .into()
            })
            .unwrap_or_default(),
        ..FakeNotifyChannels::default()
    }
}

#[test]
fn an_enabled_outside_channel_with_alarms_is_enough() {
    assert!(
        found(
            true,
            channels(&[("phone", "provider=ntfy\n")], Some(("outside\n", true)))
        )
        .is_empty()
    );
    // the exit code of the provider does not count
    assert!(
        found(
            true,
            channels(&[("phone", "provider=ntfy\n")], Some(("outside", false)))
        )
        .is_empty()
    );
}

#[test]
fn anything_less_is_a_problem() {
    let missing = ["notify:no-outside-channel"];
    assert_eq!(found(true, channels(&[], None)), missing);
    assert_eq!(
        found(
            true,
            channels(&[("a", "provider=ntfy\n")], Some(("inside\n", true)))
        ),
        missing
    );
    assert_eq!(
        found(true, channels(&[("a", "provider=ntfy\n")], None)),
        missing
    );
    assert_eq!(
        found(
            true,
            channels(
                &[("a", "provider=ntfy\nenabled=no\n")],
                Some(("outside", true))
            )
        ),
        missing
    );
    assert_eq!(
        found(
            true,
            channels(
                &[("a", "provider=ntfy\ncategories=status,digest\n")],
                Some(("outside", true))
            )
        ),
        missing
    );
}

#[test]
fn the_check_is_off_without_the_capability_or_for_a_caller_that_cannot_read() {
    assert!(found(false, channels(&[], None)).is_empty());
    let unreadable = FakeNotifyChannels {
        unreadable: true,
        ..channels(&[], None)
    };
    assert!(found(true, unreadable).is_empty());
}
