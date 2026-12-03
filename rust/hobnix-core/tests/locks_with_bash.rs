//! ADR 0038 JR6, JR11, JR13: the locks of a core job and those of `scripts/lib/ilock.sh` and `scripts/lib/bulklock.sh` exclude each
//! other both ways, and each side names the other in a refusal. Real bash, real `flock`, real `/proc`: Linux only.

#[cfg(test)]
#[cfg(target_os = "linux")]
mod tests {
    use hobnix_core::locks::{
        Held, InstanceName, Label, LockKey, LockPaths, LockSet, Mode, Wait, take,
    };
    use hobnix_core::system::{Config, Host};
    use hobnix_core::{Error, Result};
    use std::io::{BufRead, BufReader, Read};
    use std::path::{Path, PathBuf};
    use std::process::{Child, ChildStdin, Command, Stdio};

    /// A folder of its own for each test, which goes away with it.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let path =
                std::env::temp_dir().join(format!("hobnix-locks-{name}-{}", std::process::id()));
            if path.exists() {
                std::fs::remove_dir_all(&path).expect("old folder");
            }
            std::fs::create_dir_all(&path).expect("folder");
            Folder(path)
        }

        fn paths(&self) -> LockPaths {
            LockPaths {
                storage: self.0.join("bulk.lock"),
                storage_admin: self.0.join("bulk.admin"),
                dir: self.0.join("run/lock"),
            }
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            if std::fs::remove_dir_all(&self.0).is_err() {
                // a temporary folder that stays is left to the system
            }
        }
    }

    fn library() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/lib")
    }

    /// bash with the lock knobs of `folder` and nothing else of this environment but `PATH`.
    fn bash(folder: &Folder, script: &str) -> Command {
        let paths = folder.paths();
        let mut command = Command::new("bash");
        command
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("LIB", library())
            .env("HS_ILOCK_DIR", &paths.dir)
            .env("HS_LOCK", &paths.storage)
            .env("HS_LOCK_ADMIN", &paths.storage_admin)
            .env("HS_BULK_PAUSE", folder.0.join("bulk.paused"))
            .arg("-c")
            .arg(script)
            .arg("holder.sh")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    /// What a bash script prints, its stderr appended.
    fn run(folder: &Folder, script: &str) -> String {
        let output = bash(folder, script).output().expect("bash runs");
        let mut text = String::from_utf8_lossy(&output.stdout)
            .trim_end()
            .to_string();
        text.push_str(&String::from_utf8_lossy(&output.stderr));
        text
    }

    /// A bash process that holds what `script` takes until it is dropped or killed.
    struct Shell {
        child: Child,
        stdin: Option<ChildStdin>,
    }

    impl Shell {
        fn hold(folder: &Folder, script: &str) -> Shell {
            let script = format!("{script}\necho ready\nread -r _");
            let mut child = bash(folder, &script)
                .stdin(Stdio::piped())
                .spawn()
                .expect("bash starts");
            let stdin = child.stdin.take();
            let mut line = String::new();
            BufReader::new(child.stdout.take().expect("stdout"))
                .read_line(&mut line)
                .expect("a line");
            if line.trim() != "ready" {
                let mut error = String::new();
                child
                    .stderr
                    .take()
                    .expect("stderr")
                    .read_to_string(&mut error)
                    .expect("stderr");
                panic!("the bash holder did not start: {line} {error}");
            }
            Shell { child, stdin }
        }

        fn kill(mut self) {
            self.child.kill().expect("killed");
            self.child.wait().expect("ended");
        }
    }

    impl Drop for Shell {
        fn drop(&mut self) {
            drop(self.stdin.take());
            if self.child.wait().is_err() {
                // the process was waited for already
            }
        }
    }

    fn instance(name: &str) -> LockKey {
        LockKey::Instance(InstanceName::try_from(name.to_string()).expect("a name"))
    }

    fn rust_take(folder: &Folder, keys: impl IntoIterator<Item = LockKey>) -> Result<Held> {
        let label = Label {
            unit: Some("hs-job-x".to_string()),
            job: None,
            what: "instance start".to_string(),
        };
        let host = Host::from_config(&Config::from_env());
        take(
            &folder.paths(),
            &LockSet::new(keys),
            &label,
            Wait::No,
            host.kernel(),
        )
    }

    fn refusal(result: Result<Held>) -> String {
        match result {
            Err(Error::Refused(reason)) => reason.message().to_string(),
            other => panic!("not refused: {other:?}"),
        }
    }

    #[test]
    fn a_bash_holder_refuses_rust_and_is_named() {
        let folder = Folder::new("bash-holds");
        let shell = Shell::hold(
            &folder,
            ". \"$LIB/ilock.sh\"; export HS_JOB_UNIT=hs-job-shell-1; ilock_what=install; ilock_hold web",
        );
        assert_eq!(
            refusal(rust_take(&folder, [instance("web")])),
            "'web' is being changed by install (job hs-job-shell-1); try again when it is done."
        );
        drop(shell);
        assert!(rust_take(&folder, [instance("web")]).is_ok());
    }

    #[test]
    fn a_rust_holder_refuses_bash_and_is_named() {
        let folder = Folder::new("rust-holds");
        let held = rust_take(&folder, [instance("web")]).expect("web");
        assert_eq!(
            run(
                &folder,
                ". \"$LIB/ilock.sh\"; ilock_hold --try web; echo \"$? $ilock_why\""
            ),
            "75 'web' is being changed by instance start (job hs-job-x); try again when it is done."
        );
        assert_eq!(
            run(
                &folder,
                ". \"$LIB/ilock.sh\"; ilock_all_hold --try; echo $?"
            ),
            "75"
        );
        drop(held);
        assert_eq!(
            run(
                &folder,
                ". \"$LIB/ilock.sh\"; ilock_hold --try web; echo $?"
            ),
            "0"
        );
    }

    #[test]
    fn all_instances_exclude_each_other_both_ways() {
        let folder = Folder::new("all");
        let held = rust_take(&folder, [LockKey::AllInstances(Mode::Exclusive)]).expect("all");
        assert_eq!(
            run(
                &folder,
                ". \"$LIB/ilock.sh\"; ilock_hold --try other; echo $?"
            ),
            "75"
        );
        drop(held);
        let shell = Shell::hold(
            &folder,
            ". \"$LIB/ilock.sh\"; ilock_what=update; ilock_all_hold",
        );
        assert_eq!(
            refusal(rust_take(&folder, [instance("web")])),
            "all instances are being changed by update; try again when it is done."
        );
        drop(shell);
        // all wanted while one instance is held: the holder of that instance is named, as ilock_why_anyone does
        let web = Shell::hold(
            &folder,
            ". \"$LIB/ilock.sh\"; export HS_JOB_UNIT=hs-job-shell-1; ilock_what=install; ilock_hold web",
        );
        assert_eq!(
            refusal(rust_take(&folder, [LockKey::AllInstances(Mode::Exclusive)])),
            "'web' is being changed by install (job hs-job-shell-1); try again when it is done."
        );
        drop(web);
        let script = format!(
            "exec 8>>'{}'; flock -s 8",
            folder.paths().dir.join("instance-all").display()
        );
        let unlabelled = Shell::hold(&folder, &script);
        assert_eq!(
            refusal(rust_take(&folder, [LockKey::AllInstances(Mode::Exclusive)])),
            "an instance is being changed by another command; try again when it is done."
        );
        drop(unlabelled);
    }

    #[test]
    fn the_storage_lock_excludes_both_ways() {
        let folder = Folder::new("storage");
        let shell = Shell::hold(&folder, ". \"$LIB/bulklock.sh\"; bulk_lock_wait 600");
        assert_eq!(
            refusal(rust_take(&folder, [LockKey::Storage])),
            "the storage is being changed by another command; try again when it is done."
        );
        drop(shell);
        let held = rust_take(&folder, [LockKey::Storage, instance("web")]).expect("storage first");
        assert_eq!(
            run(&folder, ". \"$LIB/bulklock.sh\"; bulk_lock_wait 0; echo $?"),
            "1"
        );
        let job = run(
            &folder,
            ". \"$LIB/bulklock.sh\"; bulk_lock_job 0; echo still here",
        );
        assert!(job.starts_with("Another job"), "{job}");
        drop(held);
        assert_eq!(
            run(&folder, ". \"$LIB/bulklock.sh\"; bulk_lock_wait 0; echo $?"),
            "0"
        );
    }

    #[test]
    fn two_instances_go_side_by_side() {
        let folder = Folder::new("side");
        let _a = rust_take(&folder, [instance("a")]).expect("a");
        assert_eq!(
            run(&folder, ". \"$LIB/ilock.sh\"; ilock_hold --try b; echo $?"),
            "0"
        );
    }

    #[test]
    fn a_killed_holder_frees_the_lock_and_its_label_is_not_believed() {
        let folder = Folder::new("killed");
        Shell::hold(
            &folder,
            ". \"$LIB/ilock.sh\"; export HS_JOB_UNIT=hs-job-shell-1; ilock_what=install; ilock_hold web",
        )
        .kill();
        let file = folder.paths().dir.join("instance/web");
        let free = format!("flock -n -x '{}' true; echo $?", file.display());
        assert_eq!(run(&folder, &free), "0", "free at once");
        assert!(
            file.with_extension("holder").exists(),
            "the stale label stays"
        );
        // a holder without a label of its own takes the lock
        let script = format!("exec 8>>'{}'; flock -x 8", file.display());
        let unlabelled = Shell::hold(&folder, &script);
        assert_eq!(
            refusal(rust_take(&folder, [instance("web")])),
            "'web' is being changed by another command; try again when it is done."
        );
        drop(unlabelled);
        assert!(rust_take(&folder, [instance("web")]).is_ok());
    }

    #[test]
    fn bash_accepts_the_same_names_as_rust() {
        let folder = Folder::new("names");
        let (longest, one_too_many) = ("a".repeat(63), "a".repeat(64));
        for name in [
            "",
            ".",
            "..",
            "a/b",
            "-a",
            "a_b",
            "wéb",
            "web-1",
            "A9",
            "a\nb",
            longest.as_str(),
            one_too_many.as_str(),
        ] {
            let script = ". \"$LIB/ilock.sh\"; ilock_valid_name \"$1\"; echo $?";
            let output = bash(&folder, script).arg(name).output().expect("bash runs");
            let bash_says = String::from_utf8_lossy(&output.stdout).trim() == "0";
            let rust_says = InstanceName::try_from(name.to_string()).is_ok();
            assert_eq!(bash_says, rust_says, "{name:?}");
        }
    }
}
