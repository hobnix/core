//! ADR 0036 SA1: in the code built into the core, the CLI and the daemon, only `hobnix_core::system` starts a program, opens a socket of another
//! service or reads kernel files. The test reads the sources and names the file and line of anything else that does.
//!
//! Test code is left out: an inline module under `#[cfg(test)]` or `#[cfg(all(test, ...))]`, the files of a module that is declared
//! under such an attribute (found from the declaration), and the `tests/` folders, which are not read. Comments do not count. `use`
//! trees are taken apart, so that a grouped or renamed import is seen. A file the scan cannot read to its end is a finding.

#[cfg(test)]
#[path = "system_boundary/source.rs"]
mod source;

#[cfg(test)]
mod tests {
    use super::source::{Line, imports, production};
    use std::fs;
    use std::path::{Path, PathBuf};

    /// A program start, a socket of another service, a kernel path.
    const PATTERNS: [&str; 11] = [
        // also matches `std::process::Command`
        "process::Command",
        "Command::new",
        "UnixStream::connect",
        "UnixDatagram",
        "TcpStream",
        "UdpSocket",
        "\"/proc/",
        "\"/sys/",
        "\"/dev/",
        // the folder alone, which is joined with the rest of the path
        "\"/proc\"",
        "\"/sys\"",
    ];

    /// The crates in scope: the core, the CLI and the daemon. The web server joins when it exists.
    const SCANNED: [&str; 3] = ["src", "../hobnix-cli/src", "../hobnix-daemon/src"];

    /// The system layer, inside the first of [`SCANNED`].
    const SYSTEM_LAYER: [&str; 2] = ["src/system.rs", "src/system"];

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
            // a file that cannot be read declares nothing here; [`findings`] names it
            for module in production(text).map_or_else(|_| Vec::new(), |read| read.test_modules) {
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

    /// True for an import that brings in, or gives another name to, what only the system layer may use. `UnixStream` itself is allowed
    /// (Hobnix's own sockets), another name for it is not: then `UnixStream::connect` would not be seen. The same holds for the
    /// modules `process` and `net`.
    fn is_forbidden(path: &[String], is_renamed: bool) -> bool {
        let mut from_the_end = path.iter().rev().map(String::as_str);
        let last = from_the_end.next().unwrap_or_default();
        let parent = from_the_end.next().unwrap_or_default();
        match last {
            "Command" => parent == "process",
            "TcpStream" | "UdpSocket" | "UnixDatagram" => true,
            "*" => matches!(parent, "process" | "net"),
            "UnixStream" | "process" | "net" => is_renamed,
            _ => false,
        }
    }

    fn findings(file: &str, text: &str) -> Vec<String> {
        let lines: Vec<Line> = match production(text) {
            Ok(read) => read.lines,
            Err(unread) => return vec![format!("{file}:{}: {}", unread.line, unread.why)],
        };
        let mut found = Vec::new();
        for line in &lines {
            for pattern in PATTERNS
                .iter()
                .filter(|pattern| line.code.contains(**pattern))
            {
                found.push(format!("{file}:{}: {pattern}", line.number));
            }
        }
        for import in imports(&lines) {
            if is_forbidden(&import.path, import.alias.is_some()) {
                let alias = import
                    .alias
                    .map_or_else(String::new, |alias| format!(" as {alias}"));
                let path = import.path.join("::");
                found.push(format!("{file}:{}: import of {path}{alias}", import.line));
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
        let mut daemon = Vec::new();
        rust_files(&in_crate("../hobnix-daemon/src"), &mut daemon);
        assert!(daemon.iter().any(|file| file.ends_with("supervisor.rs")));
    }

    #[test]
    fn each_pattern_is_found() {
        for pattern in PATTERNS {
            // a pattern that begins a literal and does not end it needs its end
            let is_open = pattern.starts_with('"') && !pattern.ends_with('"');
            let end = if is_open { "\"" } else { "" };
            let text = format!("fn f() {{\n    let x = {pattern}x{end};\n}}\n");
            let found = findings("a.rs", &text);
            assert!(found.contains(&format!("a.rs:2: {pattern}")), "{pattern}");
        }
        assert_eq!(
            findings("a.rs", "std::process::exit(0);\nstd::process::id();\n"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_kernel_folder_named_without_a_file_is_found() {
        for folder in ["proc", "sys"] {
            let text = format!("fn f() {{\n    Path::new(\"/{folder}\").join(\"x\");\n}}\n");
            assert_eq!(findings("a.rs", &text), [format!("a.rs:2: \"/{folder}\"")]);
        }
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
    fn a_udp_socket_is_found() {
        let text = "fn f() {\n    let s = std::net::UdpSocket::bind(\"0.0.0.0:0\");\n}\n";
        assert_eq!(findings("a.rs", text), ["a.rs:2: UdpSocket"]);
    }

    #[test]
    fn a_renamed_or_grouped_import_is_found() {
        for (text, import) in [
            (
                "use std::process::{Command as C};\n",
                "std::process::Command as C",
            ),
            (
                "use std::{\n    fs,\n    process::{Command, Stdio},\n};\n",
                "std::process::Command",
            ),
            (
                "pub(crate) use std::process::{self as p, Stdio};\n",
                "std::process as p",
            ),
            ("use std::process as p;\n", "std::process as p"),
            ("use std::process::*;\n", "std::process::*"),
            (
                "use std::os::unix::{\n    fs::PermissionsExt,\n    net::{UnixStream as Socket},\n};\n",
                "std::os::unix::net::UnixStream as Socket",
            ),
            ("use std::os::unix::net as n;\n", "std::os::unix::net as n"),
            (
                "use std::{net::{TcpStream as T}};\n",
                "std::net::TcpStream as T",
            ),
        ] {
            let found = findings("a.rs", text);
            assert!(
                found.contains(&format!("a.rs:1: import of {import}")),
                "{text}: {found:?}"
            );
        }
    }

    #[test]
    fn an_import_that_reaches_nothing_is_not_a_finding() {
        let text = "use std::process::{self, ExitCode};\nuse std::os::unix::net::{UnixListener, UnixStream};\nuse crate::{Error as E, Result};\nfn f() -> impl Sized + use<> {}\n";
        assert_eq!(findings("a.rs", text), Vec::<String>::new());
    }

    #[test]
    fn what_stands_in_a_block_comment_does_not_count() {
        for text in [
            "/* Command::new */\n",
            "/*\n Command::new\n /* nested */ \"/proc/x\"\n*/\n",
            "fn f() { /* \"/sys/x\" */ } // TcpStream\n",
        ] {
            assert_eq!(findings("a.rs", text), Vec::<String>::new(), "{text}");
        }
    }

    #[test]
    fn a_block_comment_hides_nothing_that_follows_it() {
        // a test module that is only written in a comment must not take the code after it along
        let text = "/*\n#[cfg(test)]\nmod old {\n*/\nfn f() {\n    Command::new(\"sh\");\n}\n";
        assert_eq!(findings("a.rs", text), ["a.rs:6: Command::new"]);
        let after = "/* a */ const A: &str = \"/dev/x\"; /* b */\n";
        assert_eq!(findings("a.rs", after), ["a.rs:1: \"/dev/"]);
    }

    #[test]
    fn what_looks_like_a_comment_inside_a_literal_is_not_one() {
        for first in [
            "const A: &str = \"/*\";",
            "const A: &str = \"\\\"/*\";",
            "const A: &str = r#\"\"/*\"#;",
            "const A: &[u8] = br\"//*\";",
            "const A: (char, char) = ('\"', '\\''); const B: &str = \"/*\";",
            "fn f<'a>(x: &'a str) -> &'a str { x } // /*",
        ] {
            let text = format!("{first}\nfn g() {{ Command::new(\"sh\"); }}\n");
            assert_eq!(findings("a.rs", &text), ["a.rs:2: Command::new"], "{text}");
        }
    }

    #[test]
    fn braces_in_literals_and_comments_do_not_end_a_test_module() {
        let text = "#[cfg(test)]\nmod tests {\n    const A: &str = \"\n}\n\";\n    /*\n}\n    */\n    const B: char = '{';\n    fn f() {}\n}\nfn g() { Command::new(\"sh\"); }\n";
        assert_eq!(findings("a.rs", text), ["a.rs:12: Command::new"]);
    }

    #[test]
    fn a_file_that_cannot_be_read_to_its_end_is_a_finding() {
        for (text, line, why) in [
            (
                "#[cfg(test)]\nmod tests {\n    fn f() {}\n\nfn g() { Command::new(\"sh\"); }\n",
                2,
                "the closing brace of this test module is not found",
            ),
            (
                "#[cfg(test)]\nmod tests {\n} fn g() { Command::new(\"sh\"); }\n",
                3,
                "code follows the closing brace of a test module on its line",
            ),
            (
                "fn f() {}\n/* open\nCommand::new\n",
                2,
                "this comment does not end",
            ),
            ("const A: &str = \"open;\n", 1, "this literal does not end"),
            (
                "const A: &str = r#\"open\";\n",
                1,
                "this literal does not end",
            ),
        ] {
            assert_eq!(
                findings("a.rs", text),
                [format!("a.rs:{line}: {why}")],
                "{text}"
            );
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
        let read = production(declarations).expect("read");
        assert_eq!(read.test_modules, ["tests", "fake"]);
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
