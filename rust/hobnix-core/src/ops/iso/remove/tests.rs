use super::{IsoRemove, IsoRemoveInput};
use crate::Error;
use crate::ops::iso::IsoRefusal;
use crate::ops::{CancelClass, Change, CredentialName, JobContext};
use crate::system::fake::{FakeIso, FakeKernel, FakeScripts, FakeSystemd};
use crate::system::{Host, IsoImage};
use crate::{Result, Secret};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

struct Quiet;

impl JobContext for Quiet {
    fn step(&mut self, _text: &str, _cancel: Option<CancelClass>) -> Result<()> {
        Ok(())
    }

    fn safe_point(&mut self) -> Result<()> {
        Ok(())
    }

    fn credential(&mut self, _name: CredentialName) -> Result<Secret> {
        Err(Error::failed("no password"))
    }
}

fn setup(is_removal_refused: bool) -> (Host, Arc<Mutex<Vec<String>>>) {
    let removed = Arc::new(Mutex::new(Vec::new()));
    let iso = FakeIso {
        dir: PathBuf::from("/lib/iso"),
        images: vec![
            IsoImage {
                name: "free.iso".to_string(),
                bytes: 7,
                ..IsoImage::default()
            },
            IsoImage {
                name: "used.iso".to_string(),
                used_by: vec!["vm1".to_string()],
                ..IsoImage::default()
            },
        ],
        removed: Arc::clone(&removed),
        is_removal_refused,
        ..FakeIso::default()
    };
    let host = Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
    .with_iso(Box::new(iso));
    (host, removed)
}

fn input(name: &str, confirm: Option<&str>) -> IsoRemoveInput {
    IsoRemoveInput {
        name: name.to_string(),
        confirm: confirm.map(str::to_string),
    }
}

fn code(error: &Error) -> Option<&'static str> {
    std::error::Error::source(error)
        .and_then(|cause| cause.downcast_ref::<IsoRefusal>())
        .map(|refusal| refusal.code())
}

#[test]
fn the_plan_asks_for_the_name_to_be_typed_and_remembers_the_size() {
    let (host, removed) = setup(false);
    let plan = IsoRemove::plan(&input("free.iso", Some("free.iso")), &host).expect("plan");
    assert_eq!(plan.confirm.as_deref(), Some("free.iso"));
    assert_eq!(plan.facts.bytes, 7);
    assert!(removed.lock().expect("lock").is_empty());
}

#[test]
fn nothing_is_deleted_unless_every_check_held_and_the_name_was_typed() {
    let (host, removed) = setup(false);
    for (name, confirm, expected) in [
        ("free.iso", None, "confirm.missing"),
        ("free.iso", Some(""), "confirm.missing"),
        ("free.iso", Some("used.iso"), "confirm.missing"),
        ("free.iso", Some("FREE.iso"), "confirm.missing"),
        ("used.iso", Some("used.iso"), "iso.attached"),
        ("none.iso", Some("none.iso"), "iso.not-found"),
        ("../x.iso", Some("../x.iso"), "name.invalid"),
        ("a/b.iso", Some("a/b.iso"), "name.invalid"),
    ] {
        let error = IsoRemove::plan(&input(name, confirm), &host).expect_err("refused");
        assert_eq!(code(&error), Some(expected), "{name} {confirm:?}");
    }
    assert!(removed.lock().expect("lock").is_empty());
}

#[test]
fn the_apply_deletes_the_image_once() {
    let (host, removed) = setup(false);
    IsoRemove::apply(&input("free.iso", Some("free.iso")), &mut Quiet, &host).expect("applied");
    assert_eq!(*removed.lock().expect("lock"), ["free.iso"]);
}

#[test]
fn a_deletion_that_fails_is_a_refusal_with_its_code() {
    let (host, _) = setup(true);
    let error = IsoRemove::apply(&input("free.iso", Some("free.iso")), &mut Quiet, &host)
        .expect_err("refused");
    assert_eq!(code(&error), Some("iso.delete-failed"));
}
