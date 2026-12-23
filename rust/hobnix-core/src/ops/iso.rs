//! `iso list` and `iso dir`: the ISO library as `hs sys iso list` and `hs sys iso dir` print it (`--list` and `--dir` of scripts/iso.sh): per
//! image name, bytes, algo, checksum, checked (`yes|no`), source, added and the instances that use it, tab separated, `-` for an empty
//! field. The lines are those of the script, byte for byte (tests/iso-rust.sh compares them). Read only.

use crate::Result;
use crate::ops::{Caller, Declaration, Field, NoInput, Operation, Read, Role, SysLines, Target};
use crate::system::{Host, IsoImage};

/// The operation `iso list`.
pub(crate) struct IsoList;

/// The operation `iso dir`.
pub(crate) struct IsoDir;

/// The lines, each ended by a newline.
pub(crate) struct IsoLines(String);

impl SysLines for IsoLines {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

impl Read for IsoList {
    type Input = NoInput;
    type Output = IsoLines;

    const DECLARATION: Declaration = Declaration {
        name: "iso list",
        summary: "The images of the ISO library with checksum and where they are used",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<IsoLines> {
        let mut lines = String::new();
        for image in host.iso().images()? {
            lines.push_str(&row(&image));
        }
        Ok(IsoLines(lines))
    }
}

impl Read for IsoDir {
    type Input = NoInput;
    type Output = IsoLines;

    const DECLARATION: Declaration = Declaration {
        name: "iso dir",
        summary: "The folder of the ISO library",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<IsoLines> {
        Ok(IsoLines(format!("{}\n", host.iso().dir()?.display())))
    }
}

/// A value the meta file has but leaves empty is written `-`; one it does not have stays empty, as scripts/iso.sh prints it.
fn shown<'a>(value: Option<&'a str>, empty: &'a str) -> &'a str {
    match value {
        None => "",
        Some("") => empty,
        Some(text) => text,
    }
}

/// The line of one image.
fn row(image: &IsoImage) -> String {
    let used = image.used_by.join(",");
    format!(
        "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
        image.name,
        image.bytes,
        shown(image.algo.as_deref(), "-"),
        shown(image.hash.as_deref(), "-"),
        shown(image.verified.as_deref(), "no"),
        shown(image.source.as_deref(), "-"),
        shown(image.added.as_deref(), "-"),
        if used.is_empty() { "-" } else { &used },
    )
}

/// The ISO reads, kept apart so that the list in `ops::all` stays short.
pub(crate) fn operations() -> Vec<Operation> {
    vec![Operation::read::<IsoList>(), Operation::read::<IsoDir>()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::fake::FakeIso;
    use std::path::PathBuf;

    fn image(name: &str) -> IsoImage {
        IsoImage {
            name: name.to_string(),
            bytes: 12,
            ..IsoImage::default()
        }
    }

    #[test]
    fn an_image_without_a_meta_file_has_empty_fields_and_a_dash_for_its_users() {
        assert_eq!(row(&image("a.iso")), "a.iso\t12\t\t\t\t\t\t-\n");
    }

    #[test]
    fn a_value_that_is_there_and_empty_is_a_dash_and_verified_is_no() {
        let empty = IsoImage {
            algo: Some(String::new()),
            hash: Some(String::new()),
            verified: Some(String::new()),
            source: Some(String::new()),
            added: Some(String::new()),
            ..image("c.iso")
        };
        assert_eq!(row(&empty), "c.iso\t12\t-\t-\tno\t-\t-\t-\n");
    }

    #[test]
    fn a_full_image_lists_its_instances_with_commas() {
        let full = IsoImage {
            algo: Some("sha256".into()),
            hash: Some("ab".into()),
            verified: Some("yes".into()),
            source: Some("https://x/y.iso".into()),
            added: Some("2026-01-01".into()),
            used_by: vec!["vm1".into(), "vm2".into()],
            ..image("b.iso")
        };
        assert_eq!(
            row(&full),
            "b.iso\t12\tsha256\tab\tyes\thttps://x/y.iso\t2026-01-01\tvm1,vm2\n"
        );
    }

    #[test]
    fn the_operations_print_what_the_library_tells() {
        let host = Host::with(
            Box::new(crate::system::fake::FakeSystemd::default()),
            Box::new(crate::system::fake::FakeKernel::default()),
            Box::new(crate::system::fake::FakeScripts::default()),
        )
        .with_iso(Box::new(FakeIso {
            dir: PathBuf::from("/lib/iso"),
            images: vec![image("a.iso")],
        }));
        assert_eq!(
            IsoDir::read(&NoInput, &host).unwrap().sys_lines(),
            "/lib/iso\n"
        );
        assert_eq!(
            IsoList::read(&NoInput, &host).unwrap().sys_lines(),
            "a.iso\t12\t\t\t\t\t\t-\n"
        );
    }
}
