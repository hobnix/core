//! ADR 0036 SA1: in the code built into the core and the CLI, only `hobnix_core::system` starts a program, opens a socket of another
//! service or reads kernel files. The test reads the sources and names the file and line of anything else that does.
//!
//! Test code is left out: an inline module under `#[cfg(test)]` or `#[cfg(all(test, ...))]`, the files of a module that is declared
//! under such an attribute (found from the declaration), and the `tests/` folders, which are not read. Comment lines do not count.

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    /// A program start, a socket of another service, a kernel path.
    const PATTERNS: [&str; 8] = [
        // also matches `std::process::Command`
        "process::Command",
        "Command::new",
        "UnixStream::connect",
        "UnixDatagram",
        "TcpStream",
        "\"/proc/",
        "\"/sys/",
        "\"/dev/",
    ];

    /// The crates in scope. The daemon and the web server join when they exist.
    const SCANNED: [&str; 2] = ["src", "../hobnix-cli/src"];

    /// The system layer, inside the first of [`SCANNED`].
    const SYSTEM_LAYER: [&str; 2] = ["src/system.rs", "src/system"];

    /// A source file without its test code.
    #[derive(Debug, Default)]
    struct Production<'a> {
        /// The lines that count, with their numbers.
        lines: Vec<(usize, &'a str)>,
        /// The modules declared as test code whose text is in files of their own.
        test_modules: Vec<&'a str>,
    }

    fn is_test_attribute(line: &str) -> bool {
        line.starts_with("#[cfg(test)]") || line.starts_with("#[cfg(all(test,")
    }

    /// A line that declares a module.
    enum Module<'a> {
        /// `mod name;`: its text is in files of their own.
        InFiles(&'a str),
        /// `mod name {`: its text follows.
        Inline,
    }

    fn module_declared(line: &str) -> Option<Module<'_>> {
        let item = ["pub(crate) ", "pub(super) ", "pub "]
            .iter()
            .find_map(|visibility| line.strip_prefix(visibility))
            .unwrap_or(line);
        let module = item.strip_prefix("mod ")?;
        match module.strip_suffix(';') {
            Some(name) => Some(Module::InFiles(name)),
            None => module.ends_with('{').then_some(Module::Inline),
        }
    }

    /// The line that ends the block that `opening` begins: rustfmt puts the brace where the block begins.
    fn closing_line(opening: &str) -> String {
        let indent = opening
            .strip_suffix(opening.trim_start())
            .unwrap_or_default();
        format!("{indent}}}")
    }

    fn production(text: &str) -> Production<'_> {
        let mut found = Production::default();
        let mut is_under_test_attribute = false;
        let mut lines = text.lines().enumerate();
        while let Some((index, line)) = lines.next() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("//") {
                continue;
            }
            // more attributes may stand between the test attribute and its item
            if is_test_attribute(trimmed) || (is_under_test_attribute && trimmed.starts_with("#["))
            {
                is_under_test_attribute = true;
                continue;
            }
            let module = module_declared(trimmed).filter(|_| is_under_test_attribute);
            is_under_test_attribute = false;
            match module {
                Some(Module::InFiles(name)) => found.test_modules.push(name),
                Some(Module::Inline) => {
                    let end = closing_line(line);
                    // takes the lines of the module, its closing brace included
                    lines.find(|(_, inside)| *inside == end);
                }
                None => found.lines.push((index + 1, line)),
            }
        }
        found
    }

    /// Where the modules declared in `file` have their files.
    fn module_folder(file: &Path) -> PathBuf {
        let parent = file.parent().expect("a file has a folder");
        let stem = file.file_stem().expect("a file has a name");
        if ["lib", "main", "mod"].iter().any(|root| stem == *root) {
            parent.to_path_buf()
        } else {
            parent.join(stem)
        }
    }

    fn rust_files(folder: &Path, into: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(folder).expect("a source folder") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                rust_files(&path, into);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                into.push(path);
            }
        }
    }

    /// `file:line: pattern` for everything under `folder` that only the system layer may do, `left_out` aside.
    fn scan(folder: &Path, left_out: &[PathBuf]) -> Vec<String> {
        let mut files = Vec::new();
        rust_files(folder, &mut files);
        files.sort();
        let sources: Vec<(PathBuf, String)> = files
            .into_iter()
            .map(|file| {
                let text = fs::read_to_string(&file).expect("a source file");
                (file, text)
            })
            .collect();
        let mut outside: Vec<PathBuf> = left_out.to_vec();
        for (file, text) in &sources {
            for module in production(text).test_modules {
                let base = module_folder(file).join(module);
                outside.push(base.with_extension("rs"));
                outside.push(base);
            }
        }
        sources
            .iter()
            .filter(|(file, _)| !outside.iter().any(|path| file.starts_with(path)))
            .flat_map(|(file, text)| findings(&file.display().to_string(), text))
            .collect()
    }

    fn findings(file: &str, text: &str) -> Vec<String> {
        let mut found = Vec::new();
        for (number, line) in production(text).lines {
            for pattern in PATTERNS.iter().filter(|pattern| line.contains(**pattern)) {
                found.push(format!("{file}:{number}: {pattern}"));
            }
        }
        found
    }

    fn in_crate(path: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join(path)
    }

    #[test]
    fn only_the_system_layer_reaches_the_system() {
        let layer: Vec<PathBuf> = SYSTEM_LAYER.iter().map(|path| in_crate(path)).collect();
        let found: Vec<String> = SCANNED
            .iter()
            .flat_map(|folder| scan(&in_crate(folder), &layer))
            .collect();
        assert!(
            found.is_empty(),
            "only hobnix_core::system may do this (ADR 0036 SA1):\n{}",
            found.join("\n")
        );
    }

    #[test]
    fn the_scan_reads_the_sources() {
        // without leaving the layer out, the walk has to find what the layer does
        let found = scan(&in_crate("src"), &[]);
        for expected in ["process.rs", "kernel.rs", "socket.rs"] {
            assert!(
                found.iter().any(|finding| finding.contains(expected)),
                "{expected}: {found:?}"
            );
        }
        let mut cli = Vec::new();
        rust_files(&in_crate("../hobnix-cli/src"), &mut cli);
        assert!(cli.iter().any(|file| file.ends_with("main.rs")));
    }

    #[test]
    fn each_pattern_is_found() {
        for pattern in PATTERNS {
            let text = format!("fn f() {{\n    let x = {pattern}x;\n}}\n");
            let found = findings("a.rs", &text);
            assert!(found.contains(&format!("a.rs:2: {pattern}")), "{pattern}");
        }
        assert_eq!(
            findings("a.rs", "std::process::exit(0);\nstd::process::id();\n"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn comment_lines_and_inline_test_modules_are_left_out() {
        for attribute in [
            "#[cfg(test)]",
            "#[cfg(all(test, unix))]",
            "#[cfg(test)]\n#[rustfmt::skip]",
        ] {
            for declaration in ["mod tests {", "pub(crate) mod tests {"] {
                let text = format!(
                    "// Command::new\n    /// \"/proc/x\"\n{attribute}\n{declaration}\n    fn f() {{\n        Command::new(\"sh\");\n    }}\n}}\n"
                );
                assert_eq!(findings("a.rs", &text), Vec::<String>::new(), "{text}");
            }
        }
    }

    #[test]
    fn what_follows_a_test_module_is_still_read() {
        let text = "mod outer {\n    #[cfg(test)]\n    mod tests {\n        fn f() {}\n    }\n\n    const A: &str = \"/sys/x\";\n}\n";
        assert_eq!(findings("a.rs", text), ["a.rs:7: \"/sys/"]);
    }

    #[test]
    fn another_item_under_a_test_attribute_is_read() {
        let text = "#[cfg(test)]\nfn helper() {\n    Command::new(\"sh\");\n}\n";
        assert_eq!(findings("a.rs", text), ["a.rs:3: Command::new"]);
    }

    #[test]
    fn a_module_declared_as_test_code_is_found_from_its_declaration() {
        let declarations =
            "#[cfg(test)]\nmod tests;\n#[cfg(test)]\npub(crate) mod fake;\nmod real;\n";
        assert_eq!(production(declarations).test_modules, ["tests", "fake"]);
        assert_eq!(module_folder(Path::new("s/lib.rs")), Path::new("s"));
        assert_eq!(
            module_folder(Path::new("s/events.rs")),
            Path::new("s/events")
        );
    }

    #[test]
    fn the_files_of_a_test_module_are_left_out() {
        let folder = std::env::temp_dir().join(format!("hobnix-scan-{}", std::process::id()));
        fs::create_dir_all(folder.join("a/helpers")).expect("folders");
        let starts = "fn f() { Command::new(\"sh\"); }\n";
        fs::write(
            folder.join("a.rs"),
            "#[cfg(test)]\nmod helpers;\nmod real;\n",
        )
        .expect("a");
        fs::write(folder.join("a/helpers.rs"), starts).expect("helpers");
        fs::write(folder.join("a/helpers/more.rs"), starts).expect("more");
        fs::write(folder.join("a/real.rs"), starts).expect("real");
        let found = scan(&folder, &[]);
        fs::remove_dir_all(&folder).expect("removed");
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found.iter().all(|finding| finding.contains("real.rs:1")));
    }
}
