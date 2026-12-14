//! The dependencies of `hobnix-core`, each with its reason (ADR 0036, rule 28 and SA5): a dependency comes into the core only together
//! with its line in the list below, and the list changes by a decision. The tests read rust/Cargo.lock. The list holds every crate the
//! lock gives `hobnix-core`, by its real name, dev-dependencies included (stricter than the manifest tables), and the same walk follows
//! the tree to check that tokio and the HTTP crates of the web role are not in it at any depth. The lock is current because the checks that run these tests
//! (tests/rust-cargo.sh, which `scripts/dev/t quick rust-cargo` runs, and the CI job `rust`) run `cargo test` with `--locked`.

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    const LOCK: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../Cargo.lock"));

    /// (crate, why the core depends on it)
    const CORE_DEPENDENCIES_AND_REASONS: &[(&str, &str)] = &[
        ("serde", "typed input, records and wire lines (ADR 0001)"),
        (
            "serde_json",
            "typed input, records and wire lines (ADR 0001)",
        ),
        (
            "rusqlite",
            "the state and history databases (ADR 0033 D9), linked with the system SQLite",
        ),
        (
            "chacha20poly1305",
            "the sealed box of the pairing (PLAN-remote-shares D4)",
        ),
        (
            "hkdf",
            "derives the pairing key from the code (PLAN-remote-shares D4)",
        ),
        (
            "sha2",
            "the hash under hkdf and the fingerprint of a host key (PLAN-remote-shares D4)",
        ),
        (
            "regex",
            "the patterns of the web allowlists READS and CHANGES (ADR 0037 rule 17, #1431)",
        ),
        (
            "subtle",
            "constant-time compares of CSRF tokens and token hashes in the sign-in (#1430)",
        ),
        (
            "toml",
            "reads machine.toml, the file scripts/machine-toml.py reads with tomllib (#1437)",
        ),
    ];

    fn listed() -> Vec<&'static str> {
        let mut names: Vec<_> = CORE_DEPENDENCIES_AND_REASONS
            .iter()
            .map(|(name, _)| *name)
            .collect();
        names.sort_unstable();
        names
    }

    /// One `[[package]]` of a Cargo.lock. A dependency is written `name`, `name version` or `name version (source)`: cargo adds what
    /// is needed to tell two packages of one name apart.
    struct Package<'a> {
        name: &'a str,
        version: &'a str,
        source: &'a str,
        dependencies: Vec<&'a str>,
    }

    fn packages(lock: &str) -> Vec<Package<'_>> {
        lock.split("[[package]]").skip(1).map(package).collect()
    }

    fn package(block: &str) -> Package<'_> {
        let value = |key: &str| {
            let found = block
                .lines()
                .find_map(|line| line.strip_prefix(key)?.strip_prefix(" = "));
            found.unwrap_or_default().trim_matches('"')
        };
        let dependencies = block
            .lines()
            .skip_while(|line| *line != "dependencies = [")
            .skip(1)
            .take_while(|line| *line != "]")
            .map(|line| line.trim().trim_end_matches(',').trim_matches('"'))
            .collect();
        Package {
            name: value("name"),
            version: value("version"),
            source: value("source"),
            dependencies,
        }
    }

    /// The one package a dependency line means.
    fn resolve<'p, 'a>(
        packages: &'p [Package<'a>],
        wanted: &str,
    ) -> Result<&'p Package<'a>, String> {
        let mut parts = wanted.splitn(3, ' ');
        let name = parts.next().unwrap_or_default();
        let version = parts.next();
        let source = parts.next().map(|part| part.trim_matches(['(', ')']));
        let mut found = packages.iter().filter(|package| {
            package.name == name
                && version.is_none_or(|version| package.version == version)
                && source.is_none_or(|source| package.source == source)
        });
        match (found.next(), found.next()) {
            (Some(package), None) => Ok(package),
            (None, _) => Err(format!("{wanted}: not in the lock")),
            (Some(_), Some(_)) => Err(format!("{wanted}: more than one package matches")),
        }
    }

    /// The dependency lines of `root`. None at all is an error: a check never passes because the lock was not understood.
    fn lines_of<'a>(packages: &[Package<'a>], root: &str) -> Result<Vec<&'a str>, String> {
        let lines = resolve(packages, root)?.dependencies.clone();
        if lines.is_empty() {
            return Err(format!("{root}: no dependencies found"));
        }
        Ok(lines)
    }

    /// The names of the direct dependencies of `root`, sorted; a name is there twice when two versions of it are.
    fn direct<'a>(lock: &'a str, root: &str) -> Result<Vec<&'a str>, String> {
        let packages = packages(lock);
        let lines = lines_of(&packages, root)?;
        let names = lines
            .into_iter()
            .map(|line| Ok(resolve(&packages, line)?.name));
        let mut names = names.collect::<Result<Vec<_>, String>>()?;
        names.sort_unstable();
        Ok(names)
    }

    /// The names of all packages that `root` reaches, at any depth. A line that cannot be resolved is an error.
    fn tree<'a>(lock: &'a str, root: &str) -> Result<BTreeSet<&'a str>, String> {
        let packages = packages(lock);
        let mut open = lines_of(&packages, root)?;
        let mut seen = BTreeSet::new();
        let mut names = BTreeSet::new();
        while let Some(wanted) = open.pop() {
            let package = resolve(&packages, wanted)?;
            if seen.insert((package.name, package.version, package.source)) {
                names.insert(package.name);
                open.extend(&package.dependencies);
            }
        }
        Ok(names)
    }

    #[test]
    fn the_core_depends_only_on_the_listed_crates() {
        assert_eq!(direct(LOCK, "hobnix-core").unwrap(), listed());
    }

    /// The runtime and the HTTP crates of `hobnixd` (its web role, #1429): never in the core, at any depth.
    const NEVER_IN_THE_CORE: [&str; 4] = ["tokio", "hyper", "hyper-util", "http-body-util"];

    #[test]
    fn the_core_dependency_tree_has_no_tokio_and_no_http() {
        let tree = tree(LOCK, "hobnix-core").unwrap();
        assert!(listed().iter().all(|name| tree.contains(name)), "{tree:?}");
        for name in NEVER_IN_THE_CORE {
            assert!(!tree.contains(name), "{name}: {tree:?}");
        }
    }

    #[test]
    fn the_crates_kept_out_of_the_core_are_in_the_lock() {
        let packages = packages(LOCK);
        for name in NEVER_IN_THE_CORE {
            assert!(
                packages.iter().any(|package| package.name == name),
                "{name}: the check would pass because the name is wrong"
            );
        }
    }

    #[test]
    fn the_walk_reaches_an_indirect_dependency() {
        assert!(
            !direct(LOCK, "hobnix-core")
                .unwrap()
                .contains(&"libsqlite3-sys")
        );
        assert!(
            tree(LOCK, "hobnix-core")
                .unwrap()
                .contains("libsqlite3-sys")
        );
    }

    #[test]
    fn an_extra_direct_dependency_differs_from_the_list() {
        let mut names = listed();
        names.push("extra");
        let lines = names.join("\",\n \"");
        let mut lock = format!(
            "[[package]]\nname = \"hobnix-core\"\nversion = \"1\"\ndependencies = [\n \"{lines}\",\n]\n"
        );
        lock.extend(
            names
                .iter()
                .map(|name| format!("\n[[package]]\nname = \"{name}\"\nversion = \"1\"\n")),
        );
        let found = direct(&lock, "hobnix-core").unwrap();
        assert!(found.contains(&"extra"));
        assert_ne!(found, listed());
    }

    #[test]
    fn the_walk_finds_a_crate_two_levels_down_in_the_version_the_lock_names() {
        let lock = r#"
[[package]]
name = "core"
version = "0.1.0"
dependencies = [
 "middle",
]

[[package]]
name = "middle"
version = "1.0.0"
dependencies = [
 "leaf 2.0.0",
]

[[package]]
name = "leaf"
version = "1.0.0"

[[package]]
name = "leaf"
version = "2.0.0"
dependencies = [
 "tokio",
]

[[package]]
name = "tokio"
version = "1.0.0"
"#;
        assert_eq!(
            tree(lock, "core").unwrap(),
            BTreeSet::from(["middle", "leaf", "tokio"])
        );
    }

    #[test]
    fn a_lock_that_cannot_be_followed_is_an_error() {
        let package = |name: &str, version: &str, dependency: &str| {
            format!(
                "[[package]]\nname = \"{name}\"\nversion = \"{version}\"\ndependencies = [\n{dependency}]\n"
            )
        };
        let two = package("core", "1", " \"leaf\",\n")
            + &package("leaf", "1", "")
            + &package("leaf", "2", "");
        let broken = [
            String::new(),
            package("core", "1", ""),
            package("core", "1", " \"gone\",\n"),
            two,
        ];
        for lock in &broken {
            assert!(direct(lock, "core").is_err(), "{lock}");
            assert!(tree(lock, "core").is_err(), "{lock}");
        }
    }
}
