//! The dependencies of `hobnix-core`, each with its reason (ADR 0036, rule 28 and SA5). The test reads the manifest: a dependency comes
//! into the core only together with its line in the list below, and the list changes by a decision.

#[cfg(test)]
mod tests {
    const MANIFEST: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"));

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

    #[test]
    fn the_core_has_no_async_runtime() {
        assert!(!dependencies(MANIFEST).contains(&"tokio"));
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
