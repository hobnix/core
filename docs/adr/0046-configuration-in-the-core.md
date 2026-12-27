# 0046: Configuration in the core: one adapter for machine.toml, reads first, writes as core changes, rebuild stays bash

Status: Accepted (2026-12-15) by the owner, as written. The reads of this record are built and merged; the writes follow. Not tested on hardware yet.
Issue: hobnix/core#1441 (step P7; the row "sys `config`, `setup`, `parts`, `rebuild`, `release`, `changes`" of docs/PLAN-core-daemon-migration.md, which asks
for this design first; docs/PLAN-core-daemon.md section 11, "Configuration"). Related: ADR 0001, 0002 (declarative and runtime state), 0033, 0035
(item 10), 0036 (OP1 to OP15, SA1 to SA9), 0038 (job runner).

This record changes no accepted record. It names where the core reads and writes `machine.toml` and says in which order the commands move.

## Context
What is true today (read on `develop`, 2026-12-14):

- `machine.toml` is read by `scripts/lib/machine.sh` (`machine_get`, `machine_has`, `machine_set`, `machine_unset`), which calls `scripts/machine-toml.py`
  (370 lines, stdlib `tomllib`); a write edits ONE line, keeps the comments, and is not written when the result does not parse. Four other scripts read it
  with their own inline Python: `pending-rebuild.sh`, `config-read.sh`, `machine-sync.sh`, `parts.sh`.
- Reads: `config-read.sh` (`list`, `check`), `parts.sh` (`--list`, `--pending`), `pending-rebuild.sh`, `setup-list.sh`, `release-channel.sh`, `changes.sh`.
- Writes: `config-change.sh` (`set`, `apply`, `sync`, `migrate`), `part-change.sh` (`enable`, `disable`), `setup-change.sh` (`wizard-done`), `config.sh`
  (the user commands). All of them print the plan lines of ADR 0010 and keep a copy (`machine.toml.before-config`, `before-sync`) before they write.
- `rebuild.sh` writes `$HS_STATE_DIR/machine.toml.built` after a good switch; that copy is what `sys rebuild pending` compares with.
- The runtime settings (`store = "settings"`, ADR 0002) are one file each in `/var/lib/hs/settings`, read by `scripts/lib/setting.sh`.
- The core has a `toml` dependency (`hobnix-daemon` reads `adDomain.realm`). Another worker (#1437) is adding a `Machine` adapter to `hobnix_core::system`
  for `sshKeys`.

## Decision (proposed)

### One adapter
1. **C1.** `hobnix_core::system::Machine` is the only code of the core that reads or writes `machine.toml` (ADR 0036 SA1). It reads the raw text of the file
   (`current`) and of the copy kept by `hs rebuild` (`built`); a missing file is `Ok(None)`. Parsing is done by the callers' module with the `toml` crate
   with the feature `preserve_order`, so a nested table (`vlans`, `adDomain`) keeps the order of the file as `tomllib` does today. A fake with
   `Host::with_machine` serves the tests.
2. **C2.** A write is an edit of one line, as `machine-toml.py` does it: the comments stay, a result that does not parse is not written, a copy of the
   old file is kept first. The core and the bash scripts write the same file in turn; both take the lock `/run/hs/lock/machine.toml` (ADR 0036
   locks; `scripts/lib/ilock.sh` for bash) for the whole of read, edit and check.
3. **C3.** Which keys exist, their type and whether a key is settable come from `config/schema.toml` in the checkout, read at run time (not a generated Rust
   table: no fifth generated file). `scripts/schema-gen.py` stays the only generator of the files named in CLAUDE.md.

### Order
4. **C4. Reads move first**, one group per pull request, each with a characterization test that already exists for the bash side and a `tests/<name>-rust.sh`
   twin that compares both outputs byte for byte (as `tests/ct-list-rust.sh`): `sys rebuild pending`, `sys parts list|pending`, `sys setup list`,
   `sys release ...`, `sys changes`, `sys config list|check`, then the reads of `sys system` (`doctor`, `cleanup`, `updates`, `report`) and `sys logs`
   (`units`, `show`, `follow`). Each row gets `rust:<word>` with `fallback:<script>`; the old script and the row stay until the hardware box is ticked
   (ADR 0035 item 10). A bug of today's output is recorded in the test, not fixed in the same pull request.
5. **C5. Writes become core `Change` operations** after the reads of their group and only after this record is accepted: `config set|apply|sync|migrate`
   (`migrate` keeps calling `nix-instantiate`), `parts enable|disable`, `setup wizard-done`. Each keeps its plan lines and refusals, the typed name
   (a part with a NixOS module: its name; today's `confirm_name` lines), and exit codes 0 and 1. They are quick, safe to run again, and run no job.
6. **C6. `hs rebuild`, `hs update` and rollback stay bash** (ADR 0032 decision 3). The core only reads what they leave: `machine.toml.built`,
   `last-rebuild-rev`. Nothing in the core can start a rebuild by itself; the web interface calls `hs sys system start rebuild` as today.
7. **C7. The runtime settings** are read and written by the same adapter, one file each, as `setting.sh` does; the value of a secret is never printed
   (`(set)` or `(not set)`), and a secret is read only through `scripts/lib/secret.sh` or `Secret` (CLAUDE.md).

### Not part of this record
`machine-sync.sh` (the layout rewrite from the example) is the last to move: it is the largest script and its test pins the byte layout.
It moves in its own pull request with its own twin test, or stays bash if the twin shows a difference that is not worth removing.

## Consequences
- Five inline Python programs and `machine-toml.py` end after the hardware box of their group is ticked; `python3` is still needed by other commands.
- One parser for `machine.toml` in the core means one place for the typo checks of `hs config check`.
- The web routes (P6) for these groups come after the reads exist in the core.
- A lock shared with bash adds a wait to every write of `machine.toml`; a write that cannot get the lock in 10 seconds is refused with exit 1.

## Open points
- Today `sys rebuild pending` ends with a Python error and no output when a value is a TOML date or time (`json.dumps` cannot write it). The core
  should print it as text; the owner decides whether the twin test then lists it as a known difference or the bash side is fixed first.
- Whether `config check` keeps its text for people unchanged (the rows are plain text, not tab separated).
- Whether `sys config` rows move together with `hs config` (user rows) or the user rows follow after the web interface.
- The name of the lock and whether `ilock.sh` can take it without a change to its callers.

## Decisions of 2026-12-27 (owner)
The owner accepted the recommendation for each open point below. A decision is not a build: nothing here is built by it.

- A TOML date makes 'sys rebuild pending' crash in Python. **Decided:** Print it as text on both sides and fix the bash side first, so no known difference has to be listed.
