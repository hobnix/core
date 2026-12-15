//! Test helpers: a temp folder for the lists and a fake machine that records its calls.

use super::host::{MountSource, Repository, ResticCall, RestoreCall, VolumeHost, WritableSource};
use super::{ResticTarget, Settings};
use crate::{Error, Result};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

pub(super) struct Tmp(pub PathBuf);

impl Tmp {
    pub(super) fn new() -> Tmp {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("hobnix-bv-test-{}-{n}", std::process::id()));
        let _removed = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("state")).unwrap();
        Tmp(dir)
    }

    pub(super) fn settings(&self) -> Settings {
        Settings {
            state_dir: self.0.join("state"),
            mount_base: self.0.join("mnt"),
            pools_dir: PathBuf::from("/pools"),
        }
    }

    pub(super) fn write(&self, file: &str, text: &str) {
        fs::write(self.0.join("state").join(file), text).unwrap();
    }

    pub(super) fn read(&self, file: &str) -> String {
        fs::read_to_string(self.0.join("state").join(file)).unwrap_or_default()
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _removed = fs::remove_dir_all(&self.0);
    }
}

pub(super) fn target() -> ResticTarget {
    ResticTarget {
        repo: PathBuf::from("/repo"),
        password_file: PathBuf::from("/pw"),
        host: "box".to_string(),
    }
}

/// Answers per Incus path; a call fails when its text contains one of `fails`.
#[derive(Default)]
pub(super) struct Fake {
    pub answers: RefCell<BTreeMap<String, Value>>,
    pub fails: RefCell<Vec<String>>,
    pub calls: RefCell<Vec<String>>,
    pub mounted: RefCell<BTreeSet<PathBuf>>,
    /// run this when restic is called (a `set` made during the run)
    pub on_restic: RefCell<Option<Box<dyn Fn()>>>,
    /// what `restic snapshots --json` answers
    pub snapshots_json: RefCell<String>,
}

impl Fake {
    pub(super) fn pool(
        &self,
        name: &str,
        driver: &str,
        config: &[(&str, &str)],
        volumes: &[(&str, &str, &[&str])],
    ) {
        let mut answers = self.answers.borrow_mut();
        let urls = answers
            .entry("/1.0/storage-pools".to_string())
            .or_insert_with(|| json!([]));
        if let Some(list) = urls.as_array_mut() {
            list.push(json!(format!("/1.0/storage-pools/{name}")));
        }
        answers.insert(
            format!("/1.0/storage-pools/{name}"),
            json!({"driver": driver, "config": config.iter().map(|(key, value)| ((*key).to_string(), json!(value))).collect::<serde_json::Map<String, Value>>()}),
        );
        let objects: Vec<Value> = volumes
            .iter()
            .map(|(volume_name, content, used)| json!({"name": volume_name, "content_type": content, "used_by": used}))
            .collect();
        answers.insert(
            format!("/1.0/storage-pools/{name}/volumes/custom?recursion=1"),
            json!(objects),
        );
    }

    /// A zfs pool `fast` (dataset `fast/incus`) with a file volume `data` and a block volume `blk`, both on ct1.
    pub(super) fn standard() -> Fake {
        let fake = Fake::default();
        fake.pool(
            "fast",
            "zfs",
            &[("zfs.pool_name", "fast/incus")],
            &[
                ("data", "filesystem", &["/1.0/instances/ct1"]),
                ("blk", "block", &["/1.0/instances/ct1"]),
            ],
        );
        fake
    }

    pub(super) fn fail_on(&self, text: &str) {
        self.fails.borrow_mut().push(text.to_string());
    }

    pub(super) fn log(&self) -> Vec<String> {
        self.calls.borrow().clone()
    }

    fn check(&self, call: &str) -> Result<()> {
        self.calls.borrow_mut().push(call.to_string());
        if self
            .fails
            .borrow()
            .iter()
            .any(|pattern| call.contains(pattern.as_str()))
        {
            return Err(Error::failed(format!("fake: {call} failed")));
        }
        Ok(())
    }
}

impl VolumeHost for Fake {
    fn incus_query(&self, path: &str) -> Result<Value> {
        self.check(&format!("query {path}"))?;
        if let Some(answer) = self.answers.borrow().get(path) {
            return Ok(answer.clone());
        }
        if path.ends_with("/snapshots") {
            return Ok(json!([]));
        }
        Err(Error::failed(format!("fake: no answer for {path}")))
    }

    fn incus(&self, args: &[&str]) -> Result<()> {
        self.check(&format!("incus {}", args.join(" ")))
    }

    fn is_mounted(&self, dir: &Path) -> bool {
        self.mounted.borrow().contains(dir)
    }

    fn mount_read_only(&self, source: &MountSource, dir: &Path) -> Result<()> {
        let src = match source {
            MountSource::ZfsSnapshot(dataset) => format!("zfs {dataset}"),
            MountSource::BindDir(path) => format!("bind {}", path.display()),
        };
        self.check(&format!("mount {src} -> {}", dir.display()))?;
        self.mounted.borrow_mut().insert(dir.to_path_buf());
        Ok(())
    }

    fn unmount(&self, dir: &Path) -> Result<()> {
        self.check(&format!("umount {}", dir.display()))?;
        self.mounted.borrow_mut().remove(dir);
        Ok(())
    }

    fn restic_backup(&self, call: &ResticCall<'_>) -> Result<()> {
        if let Some(hook) = self.on_restic.borrow().as_ref() {
            hook();
        }
        self.check(&format!(
            "restic {} {}",
            call.tags.join(","),
            call.path.display()
        ))
    }

    fn mount_writable(&self, source: &WritableSource, dir: &Path) -> Result<()> {
        let WritableSource::ZfsDataset(dataset) = source;
        self.check(&format!("mount-rw zfs {dataset} -> {}", dir.display()))?;
        self.mounted.borrow_mut().insert(dir.to_path_buf());
        Ok(())
    }

    fn restic_snapshots(
        &self,
        repository: &Repository,
        password_file: &Path,
        tag: &str,
    ) -> Result<String> {
        self.check(&format!(
            "restic-snapshots {repository:?} {} {tag}",
            password_file.display()
        ))?;
        Ok(self.snapshots_json.borrow().clone())
    }

    fn restic_restore(&self, call: &RestoreCall<'_>) -> Result<()> {
        self.check(&format!(
            "restic-restore {:?} {} {} -> {}",
            call.repository,
            call.password_file.display(),
            call.source,
            call.target.display()
        ))
    }
}

/// Two snapshots of `fast/data` and one `ct:` snapshot that is newer than both.
pub(super) const SNAPSHOTS: &str = r#"[
  {"id":"aaaa1111bbbb2222","time":"2026-12-10T04:00:00Z","paths":["/run/hs/backup-volumes/fast/data"],"tags":["volume","volume:fast:data"]},
  {"id":"cccc3333dddd4444","time":"2026-12-12T04:00:00Z","paths":["/run/hs/backup-volumes/fast/data"],"tags":["volume","volume:fast:data"]},
  {"id":"eeee5555ffff6666","time":"2026-12-13T04:00:00Z","paths":["/var/lib/incus/containers/ct1"],"tags":["ct:ct1"]}
]"#;
