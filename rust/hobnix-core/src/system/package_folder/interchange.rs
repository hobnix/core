//! The folders kept in `index-cache/` are shared with `scripts/pkg_repo.py`: what one side wrote the other must accept (layout, marker, modes), also
//! when both write at once. These tests run the script's own functions; they are skipped on a machine without `python3`.

use super::tests_support::{GOOD, fixture, good_tree, has_python, python};
use super::*;
use std::os::unix::fs::PermissionsExt;

/// The Python side: `Repos` with its state folder set, run with `code` (which sees `r`, the commit, the path and the tree).
fn script(fixture_root: &Path, code: &str, commit: &str, tree: &str) -> Option<String> {
    let preface = format!(
        "import sys; sys.path[:0] = ['{scripts}', '{scripts}/lib']\nimport pkg_repo, os\nR = pkg_repo.Repos\nr = R.__new__(R)\n\
         r.state = '{state}'\nclass P: HERE = '{scripts}'\nr.pkg = P\ncommit, tree, path = '{commit}', '{tree}', 'recipes/x'\ne = dict(commit=commit, path=path, tree=tree)\n\
         cached = r.cache_path('official', e)\n",
        scripts = format!("{}/../../scripts", env!("CARGO_MANIFEST_DIR")),
        state = fixture_root.join("state/packages").display(),
    );
    python(&format!("{preface}{code}"))
}

/// The files below `at`: path, mode (permission bits) and size, in path order.
fn walk(base: &Path, at: &Path, rows: &mut Vec<String>) {
    let mut names: Vec<PathBuf> = fs::read_dir(at)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    names.sort();
    for path in names {
        let meta = fs::metadata(&path).expect("meta");
        let rel = path
            .strip_prefix(base)
            .expect("below")
            .display()
            .to_string();
        let size = if meta.is_dir() { 0 } else { meta.len() };
        rows.push(format!(
            "{rel} {:o} {size}",
            meta.permissions().mode() & 0o7777
        ));
        if meta.is_dir() {
            walk(base, &path, rows);
        }
    }
}

/// What the files of a folder are: path, mode (permission bits) and size, in path order.
fn survey(folder: &Path) -> Vec<String> {
    let mut rows = Vec::new();
    walk(folder, folder, &mut rows);
    rows
}

#[test]
fn the_name_of_the_folder_is_the_one_of_the_script() {
    let Some(fixture) = fixture("layout", GOOD, false).filter(|_| has_python()) else {
        return;
    };
    let tree = good_tree();
    let Some(theirs) = script(&fixture.root, "print(cached)", &fixture.commit, &tree) else {
        return;
    };
    assert_eq!(PathBuf::from(theirs), fixture.cached(&tree));
    let _gone = fs::remove_dir_all(&fixture.root);
}

#[test]
fn a_folder_the_program_wrote_is_accepted_by_the_script_and_has_the_same_modes() {
    let Some(fixture) = fixture("rust-writes", GOOD, false).filter(|_| has_python()) else {
        return;
    };
    let tree = good_tree();
    let pin = fixture.pin(&tree);
    assert!(matches!(
        fixture.folders.read(&pin, "package.toml", None),
        Ok(Verdict::Accepted(_))
    ));
    let cached = fixture.cached(&tree);
    let Some(valid) = script(
        &fixture.root,
        "print(R.cache_valid(cached, e))",
        &fixture.commit,
        &tree,
    ) else {
        return;
    };
    assert_eq!(valid, "True");
    // the script writes the same package into a second place with its own code
    let code = "import tempfile; tmp = tempfile.mkdtemp(prefix='.tmp-', dir=os.path.dirname(cached))\n\
                r.extract(dict(name='official'), commit, path, os.path.join(tmp, 'pkg'), tree)\nr.cache_store(cached + '-theirs', tmp, e)\nprint('stored')";
    assert_eq!(
        script(&fixture.root, code, &fixture.commit, &tree).as_deref(),
        Some("stored")
    );
    let theirs = PathBuf::from(format!("{}-theirs", cached.display()));
    assert_eq!(survey(&cached.join("pkg")), survey(&theirs.join("pkg")));
    assert_eq!(
        fs::read_to_string(cached.join("tree")).expect("ours"),
        fs::read_to_string(theirs.join("tree")).expect("theirs")
    );
    assert_eq!(
        fs::metadata(&cached).expect("ours").permissions().mode() & 0o777,
        fs::metadata(&theirs).expect("theirs").permissions().mode() & 0o777
    );
    let _gone = fs::remove_dir_all(&fixture.root);
}

#[test]
fn a_folder_the_script_wrote_is_served_by_the_program_without_the_clone() {
    let Some(fixture) = fixture("python-writes", GOOD, false).filter(|_| has_python()) else {
        return;
    };
    let tree = good_tree();
    let code = "import tempfile; os.makedirs(os.path.dirname(cached), exist_ok=True)\ntmp = tempfile.mkdtemp(prefix='.tmp-', dir=os.path.dirname(cached))\n\
                r.extract(dict(name='official'), commit, path, os.path.join(tmp, 'pkg'), tree)\nr.cache_store(cached, tmp, e)\nprint('stored')";
    assert_eq!(
        script(&fixture.root, code, &fixture.commit, &tree).as_deref(),
        Some("stored")
    );
    fs::remove_dir_all(fixture.root.join("state/packages/repos")).expect("no clone");
    let answer = fixture
        .folders
        .read(&fixture.pin(&tree), "sub/note.txt", None);
    assert!(
        matches!(answer, Ok(Verdict::Accepted(ref bytes)) if bytes == b"hello"),
        "{answer:?}"
    );
    let _gone = fs::remove_dir_all(&fixture.root);
}

#[test]
fn the_script_and_the_program_writing_at_once_leave_one_good_folder() {
    let Some(fixture) = fixture("race", GOOD, false).filter(|_| has_python()) else {
        return;
    };
    let tree = good_tree();
    let code = "import tempfile; os.makedirs(os.path.dirname(cached), exist_ok=True)\nfor _ in range(30):\n    tmp = tempfile.mkdtemp(prefix='.tmp-', dir=os.path.dirname(cached))\n    \
                r.extract(dict(name='official'), commit, path, os.path.join(tmp, 'pkg'), tree)\n    r.cache_store(cached, tmp, e)\n    R.rm_quiet(cached) if _ % 7 == 3 else None\nprint('done')";
    let (root, commit, tree_for_script) =
        (fixture.root.clone(), fixture.commit.clone(), tree.clone());
    let writer = std::thread::spawn(move || script(&root, code, &commit, &tree_for_script));
    let pin = fixture.pin(&tree);
    for _ in 0..30 {
        let answer = fixture.folders.read(&pin, "package.toml", None);
        assert!(
            matches!(answer, Ok(Verdict::Accepted(ref bytes)) if bytes == b"name = \"x\"\n"),
            "{answer:?}"
        );
    }
    assert_eq!(
        writer.join().expect("script thread").as_deref(),
        Some("done")
    );
    let answer = fixture.folders.read(&pin, "package.toml", None);
    assert!(matches!(answer, Ok(Verdict::Accepted(_))), "{answer:?}");
    let leftovers: Vec<String> = fs::read_dir(fixture.cached(&tree).parent().expect("parent"))
        .expect("list")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        // the script leaves its own scratch folders when another writer was first (its verified_dir removes them at exit); the program's are ours
        .filter(|name| name.starts_with(&format!(".tmp-{}-", std::process::id())))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
    let _gone = fs::remove_dir_all(&fixture.root);
}
