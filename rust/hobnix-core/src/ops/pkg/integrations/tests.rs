use super::address::instance_address;
use super::*;
use crate::system::Host;
use crate::system::fake::{FakeKernel, FakeScripts, FakeSystemd};
use serde_json::json;

fn instance(devices: &serde_json::Value, addresses: &serde_json::Value) -> serde_json::Value {
    json!({
        "name": "web", "status": "Running", "expanded_devices": devices,
        "expanded_config": {"volatile.eth0.hwaddr": "AA:BB"},
        "state": {"network": {"enp5s0": {"hwaddr": "aa:bb", "addresses": addresses}}}
    })
}

#[test]
fn the_address_is_the_one_global_address_of_the_card() {
    let card = json!({"eth0": {"type": "nic"}});
    let global = |address: &str| json!({"address": address, "scope": "global"});
    let of = |addresses| instance_address(&[instance(&card, &addresses)], "web");

    assert_eq!(
        of(json!([global("10.0.0.2")])),
        Some("10.0.0.2".to_string())
    );
    assert_eq!(
        of(json!([global("fd00::2")])),
        Some("[fd00::2]".to_string())
    );
    assert_eq!(of(json!([global("10.0.0.2"), global("10.0.0.3")])), None);
    for bad in [
        "127.0.0.1",
        "169.254.1.1",
        "0.0.0.0",
        "240.0.0.1",
        "::1",
        "fe80::1",
        "100::1",
        "x",
    ] {
        assert_eq!(of(json!([global(bad)])), None, "{bad}");
    }
}

#[test]
fn a_stopped_or_unknown_instance_has_no_address() {
    let mut stopped = instance(&json!({"eth0": {"type": "nic"}}), &json!([]));
    stopped["status"] = json!("Stopped");

    assert_eq!(instance_address(&[stopped], "web"), None);
    assert_eq!(instance_address(&[], "web"), None);
}

#[test]
fn a_wrong_block_drops_the_whole_package() {
    let host = Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    );
    let manifest: Table =
        "name = \"app\"\nkind = \"recipe\"\n[integrations.good]\napi_url = \"http://x:1\"\n\
                           [integrations.bad]\nkey_file = \"/var/lib/hs/vault/key\"\n"
            .parse()
            .unwrap();

    let found = offers(&host, &mut Addresses::default(), "app", &manifest, None);

    assert!(found.is_empty(), "{found:?}");
}
