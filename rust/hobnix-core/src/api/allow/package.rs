//! The reads and changes a package declares in its manifest (`[[web.reads]]`, `[[web.changes]]`), checked as `ext_read` and
//! `ext_declarations` of `scripts/hs_ext.py` check them. A pure function over the parsed manifest: no file is read here.

use super::changes::{Area, Entry, Opt, Options};
use super::pattern::{PATTERN_MAX, Pattern};
use super::reads::{Cache, Kind, Read};
use crate::api::Tier;
use crate::ops::Role;
use crate::{Error, Result};
use serde::Deserialize;

/// The longest ttl of a package read, in seconds.
const TTL_MAX: i64 = 3600;
/// Words a read never has: they change something.
const CHANGING: [&str; 5] = ["plan", "start", "stop", "delete", "purge"];

/// The `[web]` table of a manifest; keys other than `reads` and `changes` (the page) are not looked at here.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct PackageWeb {
    /// `[[web.reads]]`
    #[serde(default)]
    pub reads: Vec<ReadDeclaration>,
    /// `[[web.changes]]`
    #[serde(default)]
    pub changes: Vec<ChangeDeclaration>,
}

/// One `[[web.reads]]`; the keys of the live topic (`live`, `locked`, `needs`) are the collector's and not looked at here.
#[derive(Debug, Clone, Deserialize)]
pub struct ReadDeclaration {
    /// The words after `hs sys ext <package>`, separated by spaces.
    pub words: String,
    /// What it answers.
    pub kind: Kind,
    /// Seconds an answer is kept, 0 to 3600.
    pub ttl: i64,
    /// One pattern per argument.
    #[serde(default)]
    pub args: Vec<String>,
    /// The least role that may read it; none: admin.
    pub role: Option<String>,
}

/// One `[[web.changes]]`: an exact shape (`patterns`) or fixed arguments and options.
#[derive(Debug, Clone, Deserialize)]
pub struct ChangeDeclaration {
    /// An exact shape.
    pub patterns: Option<Vec<String>>,
    /// The first arguments of a shape with options.
    pub fixed: Option<Vec<String>>,
    /// The options.
    #[serde(default)]
    pub opts: Vec<OptionDeclaration>,
    /// Takes one line on stdin.
    #[serde(default)]
    pub stdin: bool,
    /// The least role that may start it; none: admin.
    pub role: Option<String>,
}

/// One option of a `[[web.changes]]`.
#[derive(Debug, Clone, Deserialize)]
pub struct OptionDeclaration {
    /// `--name`.
    pub flag: String,
    /// What the value must match; none: a switch.
    pub pattern: Option<String>,
    /// Whether it may be given more than once.
    #[serde(default)]
    pub repeats: bool,
}

/// A read of a package with the role its entry asks for (the role of the `hs sys` row applies too: the higher one counts).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageRead {
    /// The read; its words start with `ext <package>`.
    pub read: Read,
    /// The least role of the entry.
    pub role: Role,
}

/// What a package declares: its reads, and its area `ext/<package>` with the role of each entry (None when it declares no change).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageAllow {
    /// The reads.
    pub reads: Vec<PackageRead>,
    /// The area and the role of each of its entries, in the same order.
    pub changes: Option<(Area, Vec<Role>)>,
}

/// The reads and changes of the package `name`, checked against `rows`, the `hs sys` rows of its commands.tsv (words, `<x>` for an
/// argument). Package entries are `internal` (ADR 0039 rule 2).
///
/// # Errors
/// `Refused` for the whole package when one entry is wrong, as `scripts/hs_ext.py` drops it: a bad name, kind, ttl, pattern, role or
/// flag; a read that is no sys row of the package or has a changing word; changes without the plan and start rows.
pub fn load(name: &str, web: &PackageWeb, rows: &[Vec<String>]) -> Result<PackageAllow> {
    if !is_package_name(name) {
        return Err(Error::refused(format!("bad package name {name}")));
    }
    let reads = web
        .reads
        .iter()
        .map(|declaration| read(name, declaration, rows))
        .collect::<Result<Vec<_>>>()?;
    if web.changes.is_empty() {
        return Ok(PackageAllow {
            reads,
            changes: None,
        });
    }
    let has_row = |verb: &str| {
        rows.iter().any(|row| {
            row.len() >= 3 && row.get(..3).is_some_and(|head| head == ["ext", name, verb])
        })
    };
    if !(has_row("plan") && has_row("start")) {
        return Err(Error::refused(
            "changes need the plan and start rows of the package",
        ));
    }
    let mut entries = Vec::new();
    let mut roles = Vec::new();
    for declaration in &web.changes {
        entries.push(change(declaration)?);
        roles.push(role(declaration.role.as_deref())?);
    }
    let area = Area {
        name: format!("ext/{name}"),
        tier: Tier::Internal,
        entries,
    };
    Ok(PackageAllow {
        reads,
        changes: Some((area, roles)),
    })
}

fn read(name: &str, declaration: &ReadDeclaration, rows: &[Vec<String>]) -> Result<PackageRead> {
    let mut words = vec!["ext".to_string(), name.to_string()];
    words.extend(declaration.words.split_whitespace().map(str::to_string));
    let args = declaration
        .args
        .iter()
        .map(|text| pattern(text))
        .collect::<Result<Vec<_>>>()?;
    if !(0..=TTL_MAX).contains(&declaration.ttl) || words.len() < 3 {
        return Err(Error::refused("bad read"));
    }
    let mut row = words.clone();
    row.extend(args.iter().map(|_| "<x>".to_string()));
    if !rows.contains(&row) || words.iter().any(|word| CHANGING.contains(&word.as_str())) {
        return Err(Error::refused(
            "a read is not a sys row of the package, or changes something",
        ));
    }
    Ok(PackageRead {
        read: Read::new(words, declaration.kind, Tier::Internal, args, Vec::new()).with_cache(
            Cache {
                // checked above: 0 to TTL_MAX
                ttl: u64::try_from(declaration.ttl).unwrap_or_default(),
                ..Cache::default()
            },
        ),
        role: role(declaration.role.as_deref())?,
    })
}

fn change(declaration: &ChangeDeclaration) -> Result<Entry> {
    let compile = |texts: &[String]| {
        texts
            .iter()
            .map(|text| pattern(text))
            .collect::<Result<Vec<_>>>()
    };
    // an exact shape is a shape with no options: the same match
    let (fixed, declared) = match (&declaration.patterns, &declaration.fixed) {
        (Some(patterns), _) => (compile(patterns)?, &[][..]),
        (None, Some(fixed)) => (compile(fixed)?, declaration.opts.as_slice()),
        (None, None) => return Err(Error::refused("a change needs patterns or fixed")),
    };
    let mut opts = Vec::new();
    for opt in declared {
        if !is_flag(&opt.flag) {
            return Err(Error::refused("bad flag"));
        }
        opts.push(Opt {
            flag: opt.flag.clone(),
            pattern: opt.pattern.as_deref().map(pattern).transpose()?,
            repeats: opt.repeats,
        });
    }
    Ok(Entry::Options(Options {
        fixed,
        opts,
        need: Vec::new(),
        stdin: declaration.patterns.is_none() && declaration.stdin,
        selection: false,
        document: false,
    }))
}

fn pattern(text: &str) -> Result<Pattern> {
    if !(1..=PATTERN_MAX).contains(&text.chars().count()) {
        return Err(Error::refused("bad pattern"));
    }
    Pattern::new(text)
}

/// The role word of an entry: none is admin (docs/PLAN-extensions-access.md D13).
fn role(word: Option<&str>) -> Result<Role> {
    match word {
        None | Some("admin") => Ok(Role::Admin),
        Some("viewer") => Ok(Role::Viewer),
        Some("app-manager") => Ok(Role::AppManager),
        Some(_) => Err(Error::refused("role must be viewer, app-manager or admin")),
    }
}

/// `[a-z][a-z0-9-]{0,30}` (`EXT_NAME` of `scripts/hs_ext.py`).
fn is_package_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes.next().is_some_and(|first| first.is_ascii_lowercase())
        && name.len() <= 31
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// `--[a-z][a-z0-9-]{0,30}`.
fn is_flag(flag: &str) -> bool {
    flag.strip_prefix("--").is_some_and(is_package_name)
}
