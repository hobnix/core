//! The repositories and folders the tests of the adapter work on: a real `git`, a throwaway state folder.

use super::*;
use std::process::Command;

/// A repository with one commit; None when this machine has no `git`.
pub(super) struct Fixture {
    pub(super) root: PathBuf,
    pub(super) folders: GitFolders,
    pub(super) commit: String,
}

pub(super) fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .ok()?;
    if !out.status.success() {
        eprintln!("python3: {}", String::from_utf8_lossy(&out.stderr));
    }
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

pub(super) fn fixture(name: &str, files: &[(&str, &str, bool)], link: bool) -> Option<Fixture> {
    let root = std::env::temp_dir().join(format!("hobnix-folder-{name}-{}", std::process::id()));
    let _gone = fs::remove_dir_all(&root);
    let clone = root.join("state/packages/repos/official");
    fs::create_dir_all(&clone).ok()?;
    git(&clone, &["init", "-q"])?;
    for (path, content, executable) in files {
        let target = clone.join("recipes/x").join(path);
        fs::create_dir_all(target.parent()?).ok()?;
        fs::write(&target, content).ok()?;
        if *executable {
            fs::set_permissions(&target, std::os::unix::fs::PermissionsExt::from_mode(0o755))
                .ok()?;
        }
    }
    if link {
        std::os::unix::fs::symlink("package.toml", clone.join("recipes/x/link")).ok()?;
    }
    git(&clone, &["add", "-A"])?;
    git(
        &clone,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "-m",
            "x",
        ],
    )?;
    let commit = git(&clone, &["rev-parse", "HEAD"])?;
    let config = Config::from_variables([
        ("HS_STATE_DIR", root.join("state").into_os_string()),
        ("PATH", std::env::var_os("PATH")?),
        ("HOME", root.clone().into_os_string()),
    ]);
    Some(Fixture {
        root,
        folders: GitFolders::new(&config),
        commit,
    })
}

impl Fixture {
    pub(super) fn pin(&self, tree: &str) -> PackagePin {
        PackagePin {
            repository: "official".to_string(),
            commit: self.commit.clone(),
            path: "recipes/x".to_string(),
            tree: tree.to_string(),
        }
    }

    pub(super) fn cached(&self, tree: &str) -> PathBuf {
        let pin = self.pin(tree);
        cache::folder(
            &self.root.join("state/packages"),
            &pin.repository,
            &pin.commit,
            &pin.path,
        )
    }
}

pub(super) const GOOD: &[(&str, &str, bool)] = &[
    ("package.toml", "name = \"x\"\n", false),
    ("run.sh", "#!/bin/sh\n", true),
    ("sub/note.txt", "hello", false),
];

pub(super) fn good_tree() -> String {
    let file = |path, is_executable, content: &'static [u8]| hash::HashedFile {
        path,
        is_executable,
        content,
    };
    hash::tree_hash(&[
        file("package.toml", false, b"name = \"x\"\n"),
        file("run.sh", true, b"#!/bin/sh\n"),
        file("sub/note.txt", false, b"hello"),
    ])
}

/// The output of `python3 -I -c <code>`; None when there is no `python3` or it failed.
pub(super) fn python(code: &str) -> Option<String> {
    let out = Command::new("python3")
        .args(["-I", "-c", code])
        .output()
        .ok()?;
    if !out.status.success() {
        eprintln!("python3: {}", String::from_utf8_lossy(&out.stderr));
    }
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Whether `python3` is on this machine: the tests that need it are skipped without it, and fail when it is there and the script does not work.
pub(super) fn has_python() -> bool {
    python("print(1)").is_some()
}
