use super::checksum::parse;
use super::source::{derived_name, is_valid_name};
use super::{IsoPlan, IsoPlanInput, IsoRefusal};
use crate::Error;
use crate::ops::{Read, SysLines};
use crate::system::fake::{FakeIso, FakeKernel, FakeScripts, FakeSystemd};
use crate::system::{Host, IsoImage, SourceFile};
use std::path::PathBuf;

fn host(iso: FakeIso) -> Host {
    Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
    .with_iso(Box::new(iso))
}

fn library() -> FakeIso {
    FakeIso {
        dir: PathBuf::from("/lib/iso"),
        images: vec![
            IsoImage {
                name: "free.iso".to_string(),
                ..IsoImage::default()
            },
            IsoImage {
                name: "used.iso".to_string(),
                used_by: vec!["vm1".to_string(), "vm2".to_string()],
                ..IsoImage::default()
            },
        ],
        free: Some(10_000_000_000),
        ..FakeIso::default()
    }
}

fn input(action: &str, source: &str) -> IsoPlanInput {
    IsoPlanInput {
        action: action.to_string(),
        source: source.to_string(),
        name: None,
        checksum: None,
        no_checksum: true,
        confirm: None,
    }
}

fn code(error: &Error) -> Option<&'static str> {
    std::error::Error::source(error)
        .and_then(|cause| cause.downcast_ref::<IsoRefusal>())
        .map(|refusal| refusal.code())
}

fn refused(iso: FakeIso, plan: &IsoPlanInput) -> Option<&'static str> {
    IsoPlan::read(plan, &host(iso))
        .err()
        .and_then(|error| code(&error))
}

#[test]
fn removing_asks_for_the_name_and_refuses_an_image_that_is_in_use_or_not_there() {
    let lines = IsoPlan::read(&input("remove", "free.iso"), &host(library())).expect("plan");
    assert!(lines.sys_lines().contains("confirm_name\tfree.iso\n"));
    assert_eq!(
        refused(library(), &input("remove", "used.iso")),
        Some("iso.attached")
    );
    assert_eq!(
        refused(library(), &input("remove", "none.iso")),
        Some("iso.not-found")
    );
    assert_eq!(
        refused(library(), &input("remove", "a/b.iso")),
        Some("name.invalid")
    );
    assert_eq!(
        refused(library(), &input("frobnicate", "x")),
        Some("action.unknown")
    );
    let error = IsoPlan::read(&input("remove", "used.iso"), &host(library()))
        .err()
        .expect("refused");
    assert!(error.message().contains("attached to vm1,vm2."));
}

#[test]
fn an_add_without_a_checksum_asks_for_it_and_asks_no_server() {
    let mut plan = input("add", "https://example.org/a.iso");
    plan.no_checksum = false;
    let lines = IsoPlan::read(&plan, &host(library())).expect("plan");
    assert_eq!(lines.sys_lines(), "status\tneeds\nneeds\tchecksum\n");
}

#[test]
fn an_add_shows_the_size_the_server_says_and_refuses_what_does_not_fit() {
    let mut iso = library();
    iso.remote_sizes
        .insert("https://example.org/a.iso".to_string(), 4_700_000_000);
    let plan = input("add", "https://example.org/a.iso");
    let text = IsoPlan::read(&plan, &host(iso.clone()))
        .expect("plan")
        .sys_lines();
    assert!(text.contains("step\tdownload https://example.org/a.iso (4.4G) into /lib/iso\n"));
    assert!(
        text.ends_with("command\ths iso add https://example.org/a.iso --no-checksum\nlong\tyes\n")
    );
    iso.free = Some(1000);
    assert_eq!(refused(iso, &plan), Some("iso.no-room"));
}

#[test]
fn a_file_is_looked_at_before_the_name_and_the_library() {
    let mut iso = library();
    iso.sources.insert(
        "/src/a.iso".to_string(),
        SourceFile {
            is_file: true,
            is_readable: true,
            bytes: 5,
        },
    );
    assert!(IsoPlan::read(&input("add", "/src/a.iso"), &host(iso.clone())).is_ok());
    assert_eq!(
        refused(iso.clone(), &input("add", "/src/none.iso")),
        Some("iso.file-missing")
    );
    assert_eq!(
        refused(iso.clone(), &input("add", "/lib/iso/x.iso")),
        Some("iso.file-missing")
    );
    assert_eq!(
        refused(iso.clone(), &input("add", "/src/../a.iso")),
        Some("iso.path-invalid")
    );
    assert_eq!(
        refused(iso.clone(), &input("add", "a.iso")),
        Some("iso.source-invalid")
    );
    iso.others.push("a.iso".to_string());
    assert_eq!(
        refused(iso, &input("add", "/src/a.iso")),
        Some("iso.exists")
    );
}

#[test]
fn a_url_that_names_this_server_is_refused() {
    for url in [
        "https://localhost/a.iso",
        "https://127.0.0.1/a.iso",
        "https://0.0.0.0/a.iso",
        "https://169.254.1.1/a.iso",
        "https://a.localhost./a.iso",
    ] {
        assert_eq!(
            refused(library(), &input("add", url)),
            Some("iso.url-local"),
            "{url}"
        );
    }
    for url in [
        "https://2130706433/a.iso",
        "https://0x7f.1/a.iso",
        "https://1.2.3/a.iso",
    ] {
        assert_eq!(
            refused(library(), &input("add", url)),
            Some("iso.url-invalid"),
            "{url}"
        );
    }
}

#[test]
fn a_checksum_is_64_or_128_hexadecimal_characters_with_a_prefix_that_fits() {
    let short = "a".repeat(64);
    let long = "B".repeat(128);
    assert_eq!(parse(&short).expect("sha256").algorithm, "sha256");
    assert_eq!(
        parse(&format!("SHA512:{long}")).expect("sha512").want,
        "b".repeat(128)
    );
    for bad in [
        "",
        "sha256:",
        &"g".repeat(64),
        &"a".repeat(63),
        &format!("sha512:{short}"),
    ] {
        assert!(parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn a_name_is_derived_from_a_source_and_has_to_be_a_plain_iso_name() {
    assert_eq!(derived_name("https://x.org/dl/a.iso?x=1#f"), "a.iso");
    assert_eq!(derived_name("/srv/a.iso"), "a.iso");
    assert_eq!(derived_name("https://x.org/dl/"), "");
    assert!(is_valid_name("A.ISO"));
    assert!(is_valid_name(&format!("{}.iso", "a".repeat(81))));
    for bad in [
        "",
        ".iso",
        "a.is",
        "a/b.iso",
        "a b.iso",
        "-a.iso",
        &format!("{}.iso", "a".repeat(82)),
    ] {
        assert!(!is_valid_name(bad), "{bad}");
    }
}
