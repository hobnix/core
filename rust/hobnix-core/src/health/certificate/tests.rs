use super::*;
use crate::system::fake::FakeIncus;
use crate::system::{Instance, InstanceType};

const NOW: i64 = 1_800_000_000;
const COMMAND: &str = "dc1 openssl x509 -enddate -noout -in /var/lib/samba/private/tls/cert.pem";

fn instance(name: &str, status: &str) -> Instance {
    Instance {
        name: name.to_string(),
        instance_type: InstanceType::Container,
        status: Some(status.to_string()),
        ipv4: None,
        memory_limit: None,
        cpu_limit: None,
        is_autostart: true,
        has_pinned_mac: false,
        nesting: None,
        root_size: None,
        snapshot_count: 0,
        last_snapshot_created_at: None,
        memory_usage: 0,
        cpu_usage: 0,
        bindings: 0,
        last_used_at: None,
        managed_by: None,
    }
}

fn found(status: &str, printed: Option<&str>) -> Vec<(String, String)> {
    let mut incus = FakeIncus::with(vec![instance("dc1", status)]);
    if let Some(text) = printed {
        incus
            .exec_answers
            .insert(COMMAND.to_string(), text.to_string());
    }
    let host = Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_incus(Box::new(incus));
    certificate(&host, NOW)
        .expect("problems")
        .into_iter()
        .map(|problem| (problem.key, problem.text))
        .collect()
}

#[test]
fn the_end_date_of_openssl_is_read_as_utc() {
    assert_eq!(seconds_of("Jan 15 08:30:05 2027 GMT"), Some(1_800_001_805));
    assert_eq!(seconds_of("Jan  5 00:00:00 1970 GMT"), Some(4 * 86_400));
    for bad in [
        "",
        "Jan 15 08:30 2027 GMT",
        "Foo 15 08:30:05 2027 GMT",
        "Jan 15 08:30:05 2027",
        "Jan 15 08:30:05 2027 GMT x",
        "Jan 32 00:00:00 2027 GMT",
    ] {
        assert_eq!(seconds_of(bad), None, "{bad}");
    }
}

#[test]
fn a_certificate_that_is_near_its_end_or_over_is_a_problem() {
    // NOW is 2027-01-15 08:00:00 UTC
    let expired = found("Running", Some("notAfter=Jan 15 07:59:59 2027 GMT\n"));
    assert_eq!(
        expired,
        [(
            "cert:dc1".to_string(),
            "the domain controller's certificate (dc1) has expired".to_string()
        )]
    );
    let at_now = found("Running", Some("notAfter=Jan 15 08:00:00 2027 GMT\n"));
    assert_eq!(at_now.len(), 1);
    let soon = found("Running", Some("notAfter=Feb 13 09:00:00 2027 GMT\n"));
    assert_eq!(
        soon[0].1,
        "the domain controller's certificate (dc1) expires in 29 day(s)"
    );
    assert!(found("Running", Some("notAfter=Feb 14 08:00:00 2027 GMT\n")).is_empty());
}

#[test]
fn nothing_is_said_without_a_running_controller_or_a_date() {
    assert!(found("Stopped", Some("notAfter=Jan 1 00:00:00 2027 GMT\n")).is_empty());
    assert!(found("Running", None).is_empty());
    assert!(found("Running", Some("garbage\n")).is_empty());
    assert!(found("Running", Some("notAfter=tomorrow\n")).is_empty());
}
