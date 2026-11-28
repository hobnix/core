//! The dependencies of `hobnix-core`, each with its reason (ADR 0036, rule 28 and SA5). The tests read the manifest: a dependency comes
//! into the core only together with its line in the list below, and the list changes by a decision. They also walk its dependency tree in
//! Cargo.lock: no async runtime at any depth.

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    const MANIFEST: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"));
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
            "the state and history databases (ADR 0033 D9), with the system SQLite",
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
    ];

    /// The crates a manifest depends on outside tests, sorted: the lines of `[dependencies]` and of the build and target tables, and a
    /// table for one crate such as `[dependencies.name]`. `[dev-dependencies]` are not counted.
    fn dependencies(manifest: &str) -> Vec<&str> {
        let mut names = Vec::new();
        let mut in_table = false;
        for line in manifest.lines() {
            if let Some(header) = line.strip_prefix('[') {
                let header = header.split(']').next().unwrap_or(header);
                let counted = !header.contains("dev-dependencies");
                in_table = counted && header.ends_with("dependencies");
                if let Some((_, name)) = header.split_once("dependencies.") {
                    names.extend(counted.then_some(name));
                }
            } else if in_table && !line.starts_with(['#', ' ', '\t', ']', '}']) {
                names.extend(
                    line.split_once('=')
                        .and_then(|(key, _)| key.split(['.', ' ']).next()),
                );
            }
        }
        names.sort_unstable();
        names
    }

    #[test]
    fn the_core_depends_only_on_the_listed_crates() {
        let mut listed: Vec<&str> = CORE_DEPENDENCIES_AND_REASONS
            .iter()
            .map(|(name, _)| *name)
            .collect();
        listed.sort_unstable();
        assert_eq!(dependencies(MANIFEST), listed);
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

    /// The names of all packages that `root` reaches, at any depth. It is an error when `root` reaches nothing or a line cannot be
    /// resolved, so that a check of the tree never passes because the lock was not understood.
    fn tree<'a>(lock: &'a str, root: &str) -> Result<BTreeSet<&'a str>, String> {
        let packages = packages(lock);
        let mut open = resolve(&packages, root)?.dependencies.clone();
        if open.is_empty() {
            return Err(format!("{root}: no dependencies found"));
        }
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
    fn the_core_has_no_async_runtime() {
        let tree = tree(LOCK, "hobnix-core").unwrap();
        assert!(
            dependencies(MANIFEST)
                .iter()
                .all(|name| tree.contains(name)),
            "{tree:?}"
        );
        assert!(!tree.contains("tokio"), "{tree:?}");
    }

    #[test]
    fn the_walk_reaches_an_indirect_dependency() {
        assert!(!dependencies(MANIFEST).contains(&"libsqlite3-sys"));
        assert!(
            tree(LOCK, "hobnix-core")
                .unwrap()
                .contains("libsqlite3-sys")
        );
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
    fn the_walk_fails_when_it_cannot_follow_the_lock() {
        let package = |name: &str, version: &str, dependency: &str| {
            format!(
                "[[package]]\nname = \"{name}\"\nversion = \"{version}\"\ndependencies = [\n{dependency}]\n"
            )
        };
        assert!(tree("", "core").is_err());
        assert!(tree(&package("core", "1", ""), "core").is_err());
        assert!(tree(&package("core", "1", " \"gone\",\n"), "core").is_err());
        let two = package("core", "1", " \"leaf\",\n")
            + &package("leaf", "1", "")
            + &package("leaf", "2", "");
        assert!(tree(&two, "core").is_err());
    }

    #[test]
    fn every_kind_of_dependency_table_is_read() {
        let manifest = r#"
[package]
name = "x"
[dependencies]
# why = not a crate
a = { workspace = true, features = [
    "f",
] }
b.workspace = true
[dependencies.c]
version = "1"
[target.'cfg(unix)'.dependencies]
d = "1"
[build-dependencies]
e = "1"
[dev-dependencies]
f = "1"
[target.'cfg(unix)'.dev-dependencies.g]
version = "1"
[lints]
workspace = true
"#;
        assert_eq!(dependencies(manifest), ["a", "b", "c", "d", "e"]);
    }
}
