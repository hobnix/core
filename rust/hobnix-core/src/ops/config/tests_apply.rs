//! `config set` against the fake host: the start, the lines of the other options and the card that has to be named.

use super::tests_set::{FILE, Quiet, input, items, lines, plan, refused, setup};
use super::{ConfigRefusal, ConfigSet};
use crate::Result;
use crate::ops::Change;
use crate::system::Host;
use crate::system::fake::{
    FakeKernel, FakeMachine, FakeNetCards, FakeParts, FakeScripts, FakeSystemd,
};

#[test]
fn a_change_of_the_card_needs_the_name_typed_at_the_start() {
    let host = setup(Some(FILE), 0);
    let mut start = input("nic", "enp4s0");
    let error = ConfigSet::apply(&start, &mut Quiet, &host.host).expect_err("no name");
    assert_eq!(
        ConfigRefusal::of(&error),
        Some(ConfigRefusal::ConfirmMissing)
    );
    assert_eq!(
        error.message(),
        "type the name of the network card to confirm: enp4s0"
    );
    start.confirm = Some("enp3s0".to_string());
    assert!(ConfigSet::apply(&start, &mut Quiet, &host.host).is_err());
    start.confirm = Some("enp4s0".to_string());
    ConfigSet::apply(&start, &mut Quiet, &host.host).expect("done");
    let text = host
        .machine
        .written
        .lock()
        .expect("lock")
        .clone()
        .expect("written");
    assert!(text.contains("nic = \"enp4s0\"\n"), "{text}");
}

#[test]
fn the_networks_of_smb_allow_are_read_as_python_reads_them() {
    let host = setup(Some(FILE), 0);
    let (found, text) = refused(plan(&host, "smbAllow", "10.0.0.1/24"));
    assert_eq!(found, ConfigRefusal::ValueInvalid);
    assert_eq!(
        text,
        "'10.0.0.1/24' is not an IPv4 address or network such as 10.10.10.0/24 (no host bits after the slash)."
    );
    assert!(
        refused(plan(&host, "smbAllow", "10.0.0.0/24 10.0.0.01"))
            .1
            .starts_with("'10.0.0.01' is not an IPv4")
    );
    let fine = plan(&host, "smbAllow", "10.10.10.0/24 127.0.0.1").expect("plan");
    assert_eq!(
        lines(&fine),
        [(
            "note".to_string(),
            "Only the Samba shares are affected; SSH and the web interface stay reachable."
                .to_string()
        )]
    );
}

#[test]
fn a_list_that_leaves_the_own_network_out_warns() {
    let mut host = setup(Some(FILE), 0);
    let mut cards = FakeNetCards::with(&["enp3s0"], &["br0"]);
    cards.host_address = Some("192.168.1.5/24".to_string());
    host.host = host.host.with_net_cards(Box::new(cards));
    let out = plan(&host, "smbAllow", "10.10.10.0/24 127.0.0.1").expect("plan");
    assert_eq!(
        lines(&out)[0],
        (
            "warn".to_string(),
            "The server's own network 192.168.1.0/24 is not in the list: PCs there can no longer open the shares.".to_string()
        )
    );
    let inside = plan(&host, "smbAllow", "192.168.0.0/16").expect("plan");
    assert_eq!(lines(&inside).len(), 1);
}

#[test]
fn the_dhcp_range_is_written_as_two_plain_numbers() {
    let host = setup(Some(FILE), 0);
    for value in ["110-120", "[110, 120]", "110 120", "110,120", "[110,120]"] {
        let change = plan(&host, "dhcpRange", value);
        assert!(change.is_ok(), "{value}: {change:?}");
    }
    for bad in [
        "100",
        "1 2 3",
        "0 5",
        "5 5",
        "6 5",
        "1 255",
        "a b",
        "1-",
        "0110 0120",
    ] {
        assert_eq!(
            refused(plan(&host, "dhcpRange", bad)).0,
            ConfigRefusal::ValueInvalid,
            "{bad}"
        );
    }
    assert_eq!(
        refused(plan(&host, "dhcpRange", "6 5")).1,
        "dhcpRange must be two numbers from 1 to 254, the first smaller, e.g. 100 199"
    );
    assert_eq!(
        refused(plan(&host, "dhcpRange", "100 199")).0,
        ConfigRefusal::Unchanged
    );
    let change = plan(&host, "dhcpRange", "101 150").expect("plan");
    assert_eq!(
        change.steps[0],
        "change dhcpRange in machine.toml from 100 199 to 101 150"
    );
}

#[test]
fn the_warnings_of_the_other_options_are_the_scripts() {
    let mut host = setup(Some(FILE), 0);
    host.machine
        .admin_user
        .get_or_insert_with(|| "root-admin".to_string());
    let machine = FakeMachine {
        admin_user: Some("boss".to_string()),
        ..host.machine.clone()
    };
    host.host = host.host.with_machine(Box::new(machine));
    let ui = plan(&host, "incusUi", "false").expect("plan");
    assert_eq!(lines(&ui)[0].0, "warn");
    assert!(lines(&ui)[0].1.starts_with("Port 8443 closes"));
    let shell = plan(&host, "webTerminal", "true").expect("plan");
    assert_eq!(
        lines(&shell)[0].1,
        "Everyone who can sign in to the web interface gets a shell as boss on this server."
    );
    let snaps = plan(&host, "shareSnapshots", "false").expect("plan");
    assert_eq!(lines(&snaps)[0].0, "note");
    let quiet = plan(&host, "incusUi", "true").expect("plan");
    assert!(quiet.facts.lines.is_empty());
    let dhcp = plan(&host, "dhcpRange", "101 150").expect("plan");
    assert_eq!(lines(&dhcp)[0].0, "note");
}

#[test]
fn a_new_site_name_warns_when_the_gateway_is_on_and_names_the_old_one() {
    let host = setup(Some("siteName = \"old\"\n"), 0);
    let off = plan(&host, "siteName", "new").expect("plan");
    assert!(off.facts.lines.is_empty(), "the gateway is off");
    let machine = FakeMachine {
        current: Some("siteName = \"old\"\n".to_string()),
        items: Some(items()),
        ..FakeMachine::default()
    };
    let on = Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
    .with_machine(Box::new(machine))
    .with_parts(Box::new(FakeParts {
        built: Some("gateway\n".to_string()),
        ..FakeParts::default()
    }));
    let change = ConfigSet::plan(&input("siteName", "new"), &on).expect("plan");
    assert_eq!(
        lines(&change)[0].1,
        "The local names change from <svc>.old.<domain> to <svc>.new.<domain>. Create the DNS record *.new in the domain first; until then the new names do not resolve."
    );
}

fn applied(file: &str, key: &str, value: &str, check: i32) -> (Result<()>, Option<String>) {
    let host = setup(Some(file), check);
    let result = ConfigSet::apply(&input(key, value), &mut Quiet, &host.host);
    let written = host.machine.written.lock().expect("lock").clone();
    (result, written)
}

#[test]
fn a_set_changes_one_line_and_keeps_the_rest() {
    let (result, written) = applied(FILE, "timeZone", "Europe/Vienna", 0);
    result.expect("done");
    assert_eq!(
        written.as_deref(),
        Some(
            "# the file\ntimeZone = \"Europe/Vienna\"\nnic = \"enp3s0\"\ndhcpRange = [100, 199]\nsyncEveryHours = 6\nsshKeys = [\"k\"]\n"
        )
    );
    let (range_result, range_written) = applied(FILE, "dhcpRange", "101-150", 0);
    range_result.expect("done");
    assert!(
        range_written
            .expect("written")
            .contains("dhcpRange = [101, 150]\n")
    );
    let (off_result, off_written) = applied(FILE, "syncEveryHours", "", 0);
    off_result.expect("done");
    assert!(
        off_written
            .expect("written")
            .contains("# syncEveryHours = 6\n")
    );
}

#[test]
fn a_change_that_fails_the_check_is_put_back_and_says_so() {
    let (result, written) = applied(FILE, "timeZone", "Europe/Vienna", 1);
    let error = result.expect_err("refused");
    assert_eq!(ConfigRefusal::of(&error), Some(ConfigRefusal::CheckFailed));
    assert_eq!(
        error.message(),
        "machine.toml would have problems after that change (hs config check); it was put back."
    );
    assert_eq!(written.as_deref(), Some(FILE));
}

#[test]
fn a_value_that_is_no_toml_is_a_failed_write_and_a_file_that_does_not_parse_has_no_options() {
    // a number with a leading zero passes the shape of a number but is no TOML value
    let (zero_result, zero_written) = applied(FILE, "metricsDays", "012", 0);
    let error = zero_result.expect_err("refused");
    assert_eq!(ConfigRefusal::of(&error), Some(ConfigRefusal::WriteFailed));
    assert_eq!(error.message(), "machine.toml was not changed.");
    assert_eq!(zero_written, None);
    // the listing of the options fails on such a file, so the script finds no option
    let (broken_result, broken_written) = applied("timeZone = \n", "timeZone", "Europe/Vienna", 0);
    let broken = broken_result.expect_err("refused");
    assert_eq!(ConfigRefusal::of(&broken), Some(ConfigRefusal::KeyUnknown));
    assert_eq!(
        broken.message(),
        "'timeZone' is not an option of machine.toml.example."
    );
    assert_eq!(broken_written, None);
}

#[test]
fn it_is_an_inline_change_of_machine_toml_alone() {
    let operation = crate::ops::find("config set").expect("registered");
    assert!(operation.is_inline());
    let targets = ConfigSet::targets(&input("timeZone", "UTC"));
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].resource.to_string(), "config:machine.toml");
}
