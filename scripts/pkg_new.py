"""hs pkg new: start a package in a checkout of a package repository (docs/PLAN-packages.md). Standard library only.

  pkg.py new <name> --template recipe|extension|capability [--protocol shell|python|rust|rust-service] [--dir <path>] [--title <text>] [--title-de <text>]
         [--description <text>] [--description-de <text>] [--icon ph:<name>] [--category <id>] [--app-version <text>] [--instances one|many]

Writes <dir>/recipes/<name>/ (recipe), <dir>/extensions/<name>/ (extension) or <dir>/capabilities/<name>/ (capability) and appends
[package.<name>] to <dir>/index.toml, so that `pkg.py validate` (the folder linked as packages/ or capabilities/, as the repositories' CI
does) and `pkg.py repo-check <dir>` pass without edits. Never overwrites anything.
A recipe and an extension carry the store fields (docs/PLAN-app-lifecycle.md Q5: description, icon, category from
config/package-categories.toml, app_version; requires_core ">=12"), a recipe also the [app] contract tables (Q4) and `instances`.
A capability package carries neither (the checks refuse them there) and stays at level 1.
Output, read by scripts/pkg.sh only (not a contract with the web interface):
  done:    folder TAB <absolute package folder>, then one `file TAB <path inside it>` per file, then `index TAB <absolute index.toml>`, then `repofile TAB <path>` for the CI caller
           of a Rust extension (.github/workflows/rust.yml of the repository, only when there is none); exit 0
  refused: error TAB <code> TAB <detail, - when none>; exit 2. Codes: usage, template, name, title, field (detail: the option), notrepo, exists, sdkpin, write
`--protocol rust` writes a Cargo crate (ADR 0031) that takes the SDK from the core that runs this command: its release tag, or the commit of a develop checkout.
"""
import os
import re
import shutil
import subprocess
import tomllib

SUB = {"recipe": "recipes", "extension": "extensions", "capability": "capabilities"}
RESERVED = ("list", "enable", "disable")   # words of `hs ext`
VERSION = "0.1.0"
REQUIRES = {"recipe": ">=12", "extension": ">=12", "capability": ">=1"}   # the store fields and [app] tables came with API level 9

R_PACKAGE = '''# Manifest of a package (docs/PLAN-packages.md of the core). Raise version here AND in index.toml with every change.
name = "{name}"
version = "0.1.0"
kind = "recipe"
title = {q_title}
title_de = {q_title_de}
requires_core = ">=12"
audience = "generic"
permissions = []
needs = []
uses = []
runs = ["lxc"]
input = "none"
script = "run.sh"
{store}
# The app contract (docs/Package-API.md): what Apps shows and the Remove dialog offers. Delete a table to leave it out.
[app]
instances = {q_instances}
[app.health]
check = "container"
[app.backup]
mode = "instance"
[app.update]
kind = "manual"
default = "notify"
[app.remove]
keeps = ["the container and its data"]
data = []
[app.uses]
ram_mb = 1024
disk_gb = 5
ports = []
gpu = false
'''

R_RUN = '''#!/usr/bin/env bash
# recipe: {title}
# recipe.de: {title_de}
# kind: generic
# needs: -
# uses: -
set -euo pipefail

# What it does: creates the container "{name}" and runs one step inside it. Replace that step with the installation of your app, built
# from the helpers of the core (scripts/recipes/_lib.sh: ensure_container, step, in_ct, fetch_pinned, wait_page, declare_service, docs_hint).
# Rules: pin every download (version and sha256), print no raw command output, never read a secret from argv or the environment, never
# open a public route for an admin page. The header lines above and package.toml must agree (python3 <core>/scripts/pkg.py validate).
scripts=${HS_SCRIPTS:-$(dirname "$0")/../../scripts}
ct=${RECIPE_NAME:-{name}}
. "${HS_RECIPE_LIB:-$scripts/recipes/_lib.sh}"

if [ "${1:-}" = --dry-run ]; then
  say "Would:"
  say "$(t "  create the container '%s' (1024 MB RAM limit) unless it exists" "$ct")"
  exit 0
fi

ensure_container "$ct" 1024
step "$(t 'Set up %s' "$ct")"
in_ct "Checking the container" 'true'
box <<DONE
$(t 'Done: the container %s is ready.' "$ct")
$(docs_hint {name})
DONE
'''

R_GUIDE = '''# {title}

{title}. This guide installs it with two commands. Not tested on hardware yet.

## Before you start

- An installed server: see [Install](install.md).

## Install it

```bash
hs pkg install {name}
```

```bash
hs recipe {name}
```

The recipe creates the container `{name}` and sets it up. Running it again changes only what is not current.

## Check that it worked

- `hs ct list` shows the container `{name}` as running.

## If something goes wrong

| Symptom | Cause | Fix |
| --- | --- | --- |
| The recipe stops with an error | a step inside the container failed | run `hs recipe {name}` again; `hs doctor` checks the server |

## Next

- [Containers and apps](containers-and-apps.md)
'''

X_PACKAGE = '''# Manifest of a package (docs/PLAN-packages.md of the core). Raise version here AND in index.toml with every change.
name = "{name}"
version = "0.1.0"
kind = "extension"
title = {q_title}
title_de = {q_title_de}
requires_core = ">=12"
audience = "generic"
permissions = ["web.read"]
{proto}{store}{binary}'''

X_CAP = '''# Manifest of the extension (docs/PLAN-extensions.md of the core): the commands are in commands.tsv, the scripts in this folder (@/file).
name = "{name}"
title = {q_title}
title_de = {q_title_de}
kind = "feature"
requires = []
provides = []
needs = []
# No NixOS module: scripts only. Off until `hs ext enable {name}` (no rebuild).
notes = "NOTES.md"
extension = true

# What the web interface may read while the extension is on: each read is a `sys ext {name} ...` row of commands.tsv.
[[web.reads]]
words = "list"
kind = "tsv"
ttl = 30
'''

X_COMMANDS = '''# Commands of the extension package "{name}" (docs/PLAN-extensions.md of the core). Same columns as scripts/lib/registry.tsv of the core:
# kind\tpath\tscript\targs\thelp\thelp.de\tflags
# Only rows under this package's own name (user: ext {name} ..., sys: sys ext {name} ...) are loaded, and only while the package is on.
user\text {name} list\t@/list.sh\tlist\tthe saved entries of {name}: name and value\tdie gespeicherten Einträge von {name}: Name und Wert\ttopic:system,reads
sys\tsys ext {name} list\t@/list.sh\t--list\tthe saved entries of {name} as data: name, value (- when empty)\t-
'''

X_LIST = '''#!/usr/bin/env bash
# help: the saved entries of {name}
# help.de: die gespeicherten Einträge von {name}
# args: list | --list
# The example command of the extension {name}: replace it with your own. It reads <state>/{name}/entries (name TAB value per line).
# --list (hs sys ext {name} list) = name TAB value, one row per entry, no header, nothing when there is none; an empty value is written -
# (machine readable: the web interface reads it; never change its shape once it is released). HS_STATE_DIR points tests at another folder.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
scripts=${HS_SCRIPTS:-$here/../../scripts}   # the core helpers; hs and hs-web set HS_SCRIPTS
. "$scripts/lib/ui.sh"
file=${HS_STATE_DIR:-/var/lib/hs}/{name}/entries

rows() { [ ! -s "$file" ] || awk -F'\\t' 'NF { printf "%s\\t%s\\n", $1, ($2 == "" ? "-" : $2) }' "$file"; }

case "${1:-list}" in
  --list) rows ;;
  list)
    if [ ! -s "$file" ]; then note "Nothing saved yet."; exit 0; fi
    { thead 'Name' 'Value'; rows; } | table ;;
  *) say "usage: hs ext {name} list"; exit 1 ;;
esac
'''

X_NOTES = '''# {name}

{title}. An extension package (docs/PLAN-extensions.md of the core): switch it on with `hs ext enable {name}` (no rebuild).
Commands: commands.tsv (`hs ext {name} list`, `hs sys ext {name} list`); the web read `list` is declared in capability.toml.
Scripts: list.sh in this folder; it finds the core helpers through HS_SCRIPTS, which hs sets.
'''

X_GUIDE = '''# {title}

{title}. Not tested on hardware yet.

## Before you start

- An installed server: see [Install](install.md).

## Switch it on

```bash
hs pkg install {name}
```

```bash
hs ext enable {name}
```

## Show the entries

```bash
hs ext {name} list
```

## Check that it worked

- `hs ext list` shows `{name}` as on.

## If something goes wrong

| Symptom | Cause | Fix |
| --- | --- | --- |
| `hs ext {name} list` is unknown | the extension is off | `hs ext enable {name}` |

## Next

- [Containers and apps](containers-and-apps.md)
'''

C_PACKAGE = '''# Manifest of a capability package (docs/PLAN-capabilities-repo.md). Raise version here AND in index.toml with every change.
name = "{name}"
version = "0.1.0"
kind = "capability"
type = "feature"
title = {q_title}
title_de = {q_title_de}
requires_core = ">=1"
audience = "generic"
permissions = []
requires = []
provides = []
# Add module = "module.nix" and requires_nix_api = 1 for a NixOS module, options = "options.toml" for its settings.
'''

C_GUIDE = '''# {title}

{title}. A capability package: a part of the server that is switched on in the settings. Not tested on hardware yet.

## Before you start

- An installed server: see [Install](install.md).

## Install it

```bash
hs pkg install {name}
```

## Check that it worked

- `hs pkg list` shows `{name}`.

## If something goes wrong

| Symptom | Cause | Fix |
| --- | --- | --- |
| `hs pkg install {name}` stops | the repository is not fetched yet | `hs pkg fetch` |

## Next

- [Containers and apps](containers-and-apps.md)
'''

XP_COMMANDS = '''# Commands of the extension package "{name}" (docs/extensions-sdk.md of the core). Same columns as scripts/lib/registry.tsv of the core:
# kind	path	script	args	help	help.de	flags
# The package says `protocol = [1]`, so every row runs the script with the command protocol (ADR 0010): the words after the name are the command.
user	ext {name} list	@/{script}	-	the saved entries of {name}: name and value	die gespeicherten Einträge von {name}: Name und Wert	topic:system,reads
sys	sys ext {name} list	@/{script}	-	the saved entries of {name} as data: name, value (- when empty)	-
'''

XP_SH = '''#!/usr/bin/env bash
# The command `list` of {name}, in the command protocol (ADR 0010; helper scripts/lib/ext_sdk.sh, needs jq; guide docs/extensions-sdk.md).
# It reads <state>/{name}/entries (name TAB value per line). HS_STATE_DIR points tests at another folder.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
. "${HS_SCRIPTS:-$here/../../scripts}/lib/ext_sdk.sh"   # hs sets HS_SCRIPTS
ext_init
file=${HS_STATE_DIR:-/var/lib/hs}/{name}/entries

case "${EXT_WORDS[0]:-}" in
  list)
    rows='[]'
    [ ! -s "$file" ] || rows=$(jq -Rsc 'split("\\n") | map(select(length > 0) | split("\\t") | [.[0], (.[1] // "")])' "$file")
    ext_ok "" "$rows" ;;
  *) ext_fail not_found "no such command" ;;
esac
'''

XP_PY = '''#!/usr/bin/env python3
"""The command `list` of {name}, in the command protocol (ADR 0010; helper scripts/lib/ext_sdk.py; guide docs/extensions-sdk.md).
It reads <state>/{name}/entries (name TAB value per line). HS_STATE_DIR points tests at another folder."""
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(os.environ.get("HS_SCRIPTS", os.path.join(HERE, "..", "..", "scripts")), "lib"))   # python3 -I: name the folder yourself
import ext_sdk

FILE = os.path.join(os.environ.get("HS_STATE_DIR", "/var/lib/hs"), "{name}", "entries")


def handle(req, ctx):
    if req.words == ["list"]:
        rows = []
        if os.path.isfile(FILE):
            with open(FILE, encoding="utf-8") as f:
                for line in f:
                    parts = line.rstrip("\\n").split("\\t")
                    if parts[0]:
                        rows.append([parts[0], parts[1] if len(parts) > 1 else ""])
        return ext_sdk.ok(rows)
    raise ext_sdk.Failure("not_found", "no such command")


ext_sdk.run(handle)
'''

# (path inside the folder, text, mode)
TEMPLATES = {
    "recipe": [("package.toml", R_PACKAGE, 0o644), ("run.sh", R_RUN, 0o755), ("guide.md", R_GUIDE, 0o644)],
    "extension": [("package.toml", X_PACKAGE, 0o644), ("capability.toml", X_CAP, 0o644), ("commands.tsv", X_COMMANDS, 0o644),
                  ("list.sh", X_LIST, 0o755), ("NOTES.md", X_NOTES, 0o644), ("guide.md", X_GUIDE, 0o644)],
    "capability": [("package.toml", C_PACKAGE, 0o644), ("guide.md", C_GUIDE, 0o644)],
}
# `--protocol shell|python` swaps list.sh and commands.tsv of the extension template for a script that speaks the command protocol
PROTO_FILES = {"shell": ("list.sh", XP_SH), "python": ("list.py", XP_PY)}
PROTOCOLS = ("shell", "python", "rust", "rust-service")
RUST_PROTOCOLS = ("rust", "rust-service")

XR_PACKAGE_BINARY = '''
# The program (ADR 0031, docs/extensions-sdk.md "Ship the program"): build it, then write its hash here; the release preparation does both.
# On develop the hash stays empty and no file is committed.
[[binary]]
path   = "bin/{name}"
sha256 = ""
bin    = "{name}"
target = "x86_64-unknown-linux-musl"
'''

XR_COMMANDS = '''# Commands of the extension package "{name}" (docs/extensions-sdk.md of the core). These rows are made by the code in src/lib.rs: do not edit them,
# print them with `cargo run -- --commands-tsv` and paste them. tests/commands.rs fails when they differ, and so does `hs pkg validate` on the built program.
# kind\tpath\tscript\targs\thelp\thelp.de\tflags
user\text {name} list\t@/{script}\t-\tthe saved entries of {name}: name and value\tdie gespeicherten Einträge von {name}: Name und Wert\ttopic:system,reads,proto
sys\tsys ext {name} list\t@/{script}\t-\tthe saved entries of {name} as data: name, value (- when empty)\t-\treads,proto
'''

XR_CARGO = '''# A Rust extension (ADR 0031): its own Cargo workspace, the SDK from the core by {sdk_pin_kind} (a release needs a core tag: `hs pkg validate` says so).
[package]
name = "{name}"
version = "0.1.0"
edition = "2024"
rust-version = "1.94"
license = "AGPL-3.0-or-later"
publish = false

[lib]
name = "extension"
path = "src/lib.rs"

[[bin]]
name = "{name}"
path = "src/main.rs"

[dependencies]
hobnix-pkg = {sdk_pin}
hobnix-pkg-command = {sdk_pin_macros}
serde_json = "1"

[dev-dependencies]
hobnix-pkg-test = {sdk_pin}

[profile.release]
opt-level = "s"
lto = true
codegen-units = 1
strip = true

[workspace]
'''

XR_TOOLCHAIN = '''[toolchain]
channel = "1.94.1"
components = ["clippy", "rustfmt"]
targets = ["x86_64-unknown-linux-musl"]
'''

XR_IGNORE = '''# Build output is never part of the package folder: the index hashes every file of it.
/target/
'''

XR_LIB = r'''//! The commands of the extension {name} (guide: docs/extensions-sdk.md of the core). Replace `list` with your own commands.
use std::path::PathBuf;

use hobnix_pkg_command::{Commands, Ctx, Failure, Success, command, commands};
use serde_json::json;

/// The folder of the state: `HS_STATE_DIR` points tests at another one.
fn entries_file() -> PathBuf {
    let state = std::env::var_os("HS_STATE_DIR")
        .map_or_else(|| PathBuf::from("/var/lib/hs"), PathBuf::from);
    state.join("{name}").join("entries")
}

/// `name TAB value` per line; a line without a name is skipped, a missing value is empty.
pub fn parse_entries(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.splitn(2, '\t');
            let name = parts.next().filter(|n| !n.is_empty())?;
            Some((name.to_owned(), parts.next().unwrap_or("").to_owned()))
        })
        .collect()
}

#[command(
    name = "list",
    reads,
    help = "the saved entries of {name}: name and value",
    help_de = "die gespeicherten Einträge von {name}: Name und Wert",
    topic = "system",
    sys = "the saved entries of {name} as data: name, value (- when empty)"
)]
fn list(_ctx: &dyn Ctx) -> Result<Success, Failure> {
    // a missing file is no entries; any other read error is a failure
    let text = match std::fs::read_to_string(entries_file()) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(Failure::failed(format!("cannot read the entries: {e}"))),
    };
    let rows: Vec<_> = parse_entries(&text)
        .into_iter()
        .map(|(n, v)| json!([n, v]))
        .collect();
    Ok(Success::data(json!(rows)))
}

/// The commands of this program: the dispatch and the rows of `commands.tsv`.
pub fn table() -> Commands {
    commands!(package = "{name}", script = "@/bin/{name}", list)
}
'''

XR_MAIN = r'''//! The program of the extension {name}: one process per call (ADR 0010).
use std::process::ExitCode;

fn main() -> ExitCode {
    // `--commands-tsv` prints the rows for commands.tsv (not a protocol request)
    if std::env::args().nth(1).as_deref() == Some("--commands-tsv") {
        print!("{}", extension::table().tsv());
        return ExitCode::SUCCESS;
    }
    extension::table().run()
}
'''

XR_TEST = r'''//! Tests of the commands against a fake core (hobnix-pkg-test): no server, no process.
use extension::{parse_entries, table};
use hobnix_pkg_test::CommandRun;

#[test]
fn commands_tsv_matches_the_code() {
    // the drift check: `hs pkg validate` makes the same comparison on the built program
    if let Err(drift) = table().check(include_str!("../commands.tsv")) {
        panic!("{drift:?}");
    }
}

#[test]
fn entries_are_name_and_value() {
    let rows = parse_entries("a\tone\n\nb\n\tno name\n");
    assert_eq!(
        rows,
        [
            ("a".to_owned(), "one".to_owned()),
            ("b".to_owned(), String::new())
        ]
    );
}

#[test]
fn list_answers_with_data_and_exit_zero() {
    let report = CommandRun::new(&["list"]).run_commands(&table());
    assert!(report.ok(), "{:?}", report.lines());
    assert_eq!(report.code(), 0);
    assert!(report.data().is_some_and(|d| d.is_array()));
}

#[test]
fn an_unknown_command_is_not_found() {
    let report = CommandRun::new(&["nope"]).run_commands(&table());
    assert_eq!(report.error_code(), Some("not_found"));
}
'''

XR_FILES = [("Cargo.toml", XR_CARGO, 0o644), ("rust-toolchain.toml", XR_TOOLCHAIN, 0o644), (".gitignore", XR_IGNORE, 0o644),
            ("src/lib.rs", XR_LIB, 0o644), ("src/main.rs", XR_MAIN, 0o644), ("tests/commands.rs", XR_TEST, 0o644)]

XS_PACKAGE_SERVICE = '''
# The service (ADR 0011): the core starts the program, sends it the events of `subscribe` and expects a heartbeat every `health_interval` seconds.
[service]
exec = "@/bin/{name}"
subscribe = ["job.*"]
health_interval = 30
'''

XS_CAP = X_CAP.split("\n# What the web interface may read")[0] + "\n"

XS_CARGO = XR_CARGO.replace('hobnix-pkg-command = {sdk_pin_macros}\nserde_json = "1"', 'hobnix-pkg-service = {sdk_pin}\nserde_json = "1"')

XS_LIB = r'''//! The service {name} (guide: docs/extensions-sdk.md of the core). It counts the events it is subscribed to and publishes the count as a
//! snapshot on every tick. Replace this with your own service.
use hobnix_pkg::{Ctx, Error};
use hobnix_pkg_service::{EventRow, Health, Service};
use serde_json::json;

/// What the service remembers: the ids it has handled, so that an event delivered twice counts once.
#[derive(Default)]
pub struct Counter {
    handled: Vec<u64>,
}

impl Counter {
    /// How many different events were handled.
    pub fn seen(&self) -> usize {
        self.handled.len()
    }
}

impl Service for Counter {
    fn on_event(&mut self, event: &EventRow, _ctx: &dyn Ctx) -> Result<(), Error> {
        // events come at least once: the id is the key that makes this idempotent
        if !self.handled.contains(&event.id) {
            self.handled.push(event.id);
        }
        Ok(())
    }

    fn tick(&mut self, ctx: &dyn Ctx) -> Health {
        match ctx.snapshot("events", json!({ "seen": self.seen() })) {
            Ok(()) => Health::ok(),
            Err(error) => Health::degraded(format!("cannot publish: {error}")),
        }
    }
}
'''

XS_MAIN = r'''//! The program of the service {name}: one supervised process (ADR 0011).
use std::process::ExitCode;

fn main() -> ExitCode {
    hobnix_pkg_service::run(extension::Counter::default())
}
'''

XS_TEST = r'''//! Tests of the service against a fake core (hobnix-pkg-test): no server, no process.
use extension::Counter;
use hobnix_pkg_test::ServiceRun;

#[test]
fn every_event_is_acknowledged() {
    let report = ServiceRun::new("{name}")
        .subscribe(&["job.*"])
        .event(1, "job.done", "backup")
        .event(2, "job.done", "scrub")
        .run(Counter::default());
    assert_eq!(report.code(), 0);
    assert!(report.ready());
    assert_eq!(report.acks(), [1, 2]);
}

#[test]
fn an_event_that_comes_twice_is_acknowledged_twice_and_counted_once() {
    let report = ServiceRun::new("{name}")
        .event(7, "job.done", "backup")
        .event(7, "job.done", "backup")
        .run(Counter::default());
    assert_eq!(report.acks(), [7, 7]);
}

#[test]
fn the_heartbeat_is_sent() {
    let report = ServiceRun::new("{name}").run(Counter::default());
    assert!(!report.health().is_empty());
}
'''

XS_NOTES = '''# {name}

{title}. An extension package with a service (ADR 0011): switch it on with `hs ext enable {name}` (no rebuild).
The service is the Rust program in src/ (`[service]` in package.toml); it counts the events of `subscribe` and publishes the count as a snapshot.
'''

XS_GUIDE = '''# {title}

{title}. A service that counts the events it is subscribed to. Not tested on hardware yet.

## Before you start

- An installed server: see [Install](install.md).

## Switch it on

```bash
hs pkg install {name}
```

```bash
hs ext enable {name}
```

## Check that it worked

- `hs ext list` shows `{name}` as on.

## If something goes wrong

| Symptom | Cause | Fix |
| --- | --- | --- |
| the service does not start | the extension is off | `hs ext enable {name}` |

## Next

- [Containers and apps](containers-and-apps.md)
'''

XS_FILES = [("Cargo.toml", XS_CARGO, 0o644), ("rust-toolchain.toml", XR_TOOLCHAIN, 0o644), (".gitignore", XR_IGNORE, 0o644),
            ("src/lib.rs", XS_LIB, 0o644), ("src/main.rs", XS_MAIN, 0o644), ("tests/service.rs", XS_TEST, 0o644)]

XR_CI_CALLER = '''# CI of the Rust extensions of this repository (hobnix/core .github/workflows/package-rust-ci.yml): fmt, clippy -D warnings, cargo test (with the
# drift check of commands.tsv) and `pkg.py repo-check`. The core ref is the one the crates pin; change both together when you move the SDK.
name: rust
on:
  push:
    branches: [main, develop]
  pull_request:

permissions:
  contents: read

jobs:
  rust:
    uses: hobnix/core/.github/workflows/package-rust-ci.yml@{pin_ref}
    with:
      core_ref: {pin_ref}
'''

CORE_URL = "https://github.com/hobnix/core"
SDK_TAG = re.compile(r"v[0-9]+\.[0-9]+\.[0-9]+(-(beta|rc)\.[0-9]+)?")


def sdk_pin(core):
    """('tag', 'vX.Y.Z') or ('rev', <40 hex>) of the core that runs this command, or None. A released or beta core pins its own tag (the only
    kind a release accepts, ADR 0031); a checkout between tags pins its commit, which is for develop only. Reads git, fetches nothing."""
    def git(*args):
        try:
            out = subprocess.run(["git", "-C", core, *args], capture_output=True, text=True, timeout=20, check=False)
        except (OSError, subprocess.SubprocessError):
            return ""
        return out.stdout.strip() if out.returncode == 0 else ""
    tag = git("describe", "--tags", "--exact-match", "HEAD")
    if SDK_TAG.fullmatch(tag):
        return "tag", tag
    rev = git("rev-parse", "HEAD")
    if re.fullmatch(r"[0-9a-f]{40}", rev):
        return "rev", rev
    try:                                  # an install without git keeps the version it was installed from
        with open(os.path.join(core, ".hobnix-version"), encoding="utf-8") as f:
            version = f.readline().strip()
    except OSError:
        return None
    return ("tag", version) if SDK_TAG.fullmatch(version) else None

STORE_OPTIONS = ("--description", "--description-de", "--icon", "--category", "--app-version")
OPTIONS = ("--template", "--dir", "--title", "--title-de", "--instances", "--protocol") + STORE_OPTIONS


def refuse(code, detail="-"):
    print("error\t%s\t%s" % (code, detail or "-"))
    return 2


def bad_title(s):
    return len(s) > 100 or any(ord(c) < 0x20 or ord(c) == 0x7f for c in s) or s != s.strip()


def render(text, name, title, title_de, q, extra=None):
    vals = {"q_title_de": q(title_de), "q_title": q(title), "title_de": title_de, "title": title, "name": name}
    vals.update(extra or {})
    return re.sub(r"\{(q_title_de|q_title|title_de|title|name|store|q_instances|proto|script|sdk_pin_macros|sdk_pin_kind|sdk_pin|binary)\}", lambda m: vals[m.group(1)], text)


def store_fields(main, opts, title, title_de):
    """(store fields as package.toml lines, the three the index carries, the refused option or None). Descriptions default to the titles."""
    pa = main.pkg_app
    desc = opts.get("--description", title)
    desc_de = opts.get("--description-de", title_de)
    icon = opts.get("--icon", "ph:package")
    cat = opts.get("--category", "tools")
    ver = opts.get("--app-version", VERSION)
    for opt, v in (("--description", desc), ("--description-de", desc_de)):
        if not v.strip() or len(v) > pa.MAX_TEXT or bad_title(v):
            return "", {}, opt
    if not pa.ICON_NAME.match(icon):
        return "", {}, "--icon"        # an SVG file is added by hand: a template cannot write one
    cats = pa.categories()
    if cats and cat not in cats:
        return "", {}, "--category"
    if not pa.APP_VERSION.match(ver):
        return "", {}, "--app-version"
    q = main.q
    text = "description = %s\ndescription_de = %s\nicon = %s\ncategory = %s\napp_version = %s\n" % (q(desc), q(desc_de), q(icon), q(cat), q(ver))
    return text, {"icon": icon, "category": cat, "app_version": ver}, None


def write_ci_caller(repo, ref):
    """The path (relative to the repository) of the CI caller written for a Rust extension, or "" when the repository has one already or it cannot be
    written: the package is complete without it, and a file of the author is never replaced."""
    rel = ".github/workflows/rust.yml"
    path = os.path.join(repo, rel)
    if os.path.lexists(path):
        return ""
    try:
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "x", encoding="utf-8", newline="\n") as f:
            f.write(XR_CI_CALLER.replace("{pin_ref}", ref))
    except OSError:
        return ""
    return rel


def run(main, argv):
    opts, name, i = {}, None, 0
    while i < len(argv):
        a = argv[i]
        if a.startswith("--"):
            if a not in OPTIONS or i + 1 >= len(argv):
                return refuse("usage")
            opts[a] = argv[i + 1]
            i += 2
        else:
            if name is not None:
                return refuse("usage")
            name = a
            i += 1
    if name is None or "--template" not in opts:
        return refuse("usage")
    template = opts["--template"]
    if template not in SUB:
        return refuse("template", template)
    if not main.NAME.fullmatch(name) or name in RESERVED:
        return refuse("name", name)
    title = opts.get("--title", name)
    title_de = opts.get("--title-de", title)
    if bad_title(title) or bad_title(title_de):
        return refuse("title")
    instances = opts.get("--instances", "one")
    if instances not in ("one", "many") or (template != "recipe" and "--instances" in opts):
        return refuse("field", "--instances")
    proto = opts.get("--protocol")
    if proto is not None and (template != "extension" or proto not in PROTOCOLS):
        return refuse("field", "--protocol")
    pin = None
    if proto in RUST_PROTOCOLS:
        pin = sdk_pin(os.environ.get("HS_REPO") or os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
        if pin is None:
            return refuse("sdkpin")
    store, idx = "", {}
    if template == "capability":
        used = [o for o in STORE_OPTIONS if o in opts]
        if used:
            return refuse("field", used[0])
    else:
        store, idx, why = store_fields(main, opts, title, title_de)
        if why:
            return refuse("field", why)
    d = os.path.abspath(opts.get("--dir") or os.getcwd())
    sub = SUB[template]
    index = os.path.join(d, "index.toml")
    if not os.path.isfile(index) or not os.path.isdir(os.path.join(d, sub)):
        return refuse("notrepo", d)
    try:
        with open(index, "rb") as f:
            parsed = tomllib.load(f)
    except (OSError, tomllib.TOMLDecodeError):
        return refuse("notrepo", d)
    folder = os.path.join(d, sub, name)
    pk = parsed.get("package")
    if (isinstance(pk, dict) and name in pk) or os.path.lexists(folder):
        return refuse("exists", name)
    entry = ('\n[package.%s]\nversion = "%s"\nkind = "%s"\npath = "%s/%s"\ntitle = %s\nrequires_core = "%s"\naudience = "generic"\n'
             % (name, VERSION, template, sub, name, main.q(title), REQUIRES[template]))
    entry += "".join("%s = %s\n" % (k, main.q(idx[k])) for k in ("icon", "category", "app_version") if k in idx)
    script = ("bin/" + name) if proto in RUST_PROTOCOLS else PROTO_FILES[proto][0] if proto else ""
    extra = {"store": store, "q_instances": main.q(instances), "proto": "protocol = [1]\n" if proto else "", "script": script, "binary": ""}
    files_to_write = TEMPLATES[template]
    if proto in RUST_PROTOCOLS:   # a Cargo crate takes the place of the script (ADR 0031)
        kind, value = pin
        dep = '{ git = "%s", %s = "%s" }' % (CORE_URL, kind, value)
        extra.update({"binary": XR_PACKAGE_BINARY.replace("{name}", name), "sdk_pin": dep, "sdk_pin_kind": kind,
                      "sdk_pin_macros": dep[:-2] + ', features = ["macros"] }'})
        files_to_write = [f for f in files_to_write if f[0] not in ("list.sh", "commands.tsv")]
        if proto == "rust":   # the rows its code makes
            files_to_write += [("commands.tsv", XR_COMMANDS, 0o644)] + XR_FILES
        else:                 # a service: [service] in the manifest, no commands, a guide and notes of its own
            extra["binary"] = XS_PACKAGE_SERVICE.replace("{name}", name) + extra["binary"]
            drop = ("capability.toml", "NOTES.md", "guide.md")
            files_to_write = [f for f in files_to_write if f[0] not in drop]
            files_to_write += [("capability.toml", XS_CAP, 0o644), ("NOTES.md", XS_NOTES, 0o644), ("guide.md", XS_GUIDE, 0o644)] + XS_FILES
    elif proto:   # the script and the rows that speak the protocol take the place of the shell contract's
        script, text = PROTO_FILES[proto]
        files_to_write = [f for f in files_to_write if f[0] not in ("list.sh", "commands.tsv")]
        files_to_write += [("commands.tsv", XP_COMMANDS, 0o644), (script, text, 0o755)]
    new = index + ".new"
    files = []
    try:
        os.mkdir(folder)
        for rel, text, mode in files_to_write:
            p = os.path.join(folder, rel)
            os.makedirs(os.path.dirname(p), exist_ok=True)
            with open(p, "w", encoding="utf-8", newline="\n") as f:
                f.write(render(text, name, title, title_de, main.q, extra))
            os.chmod(p, mode)
            files.append(rel)
        with open(index, "rb") as f:
            data = f.read()
        if data and not data.endswith(b"\n"):
            data += b"\n"
        with open(new, "wb") as f:
            f.write(data + entry.encode("utf-8"))
        shutil.copymode(index, new)
        os.replace(new, index)
    except OSError as e:
        shutil.rmtree(folder, ignore_errors=True)
        try:
            os.remove(new)
        except OSError:
            pass
        return refuse("write", str(e).replace("\t", " ").replace("\n", " "))
    print("folder\t" + folder)
    for rel in files:
        print("file\t" + rel)
    print("index\t" + index)
    if proto in RUST_PROTOCOLS:
        ci = write_ci_caller(d, pin[1])
        if ci:
            print("repofile\t" + ci)
    return 0
