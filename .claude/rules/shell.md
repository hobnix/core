---
paths:
  - "scripts/**/*.sh"
  - "packages/**/*.sh"
  - "capabilities/**/*.sh"
  - "tests/**/*.sh"
  - "vps/**/*.sh"
---

# Shell scripts: output and pipes

Loaded when you touch the files above (path-scoped rule). The root CLAUDE.md has the rules that always apply.

- `IFS=$'\t' read` skips an EMPTY tab-separated field (tab is whitespace) and shifts every later one left (a service tile without a description showed its icon name as the description). A machine-readable line that bash reads must have no empty field: use `-` as the placeholder and map it back in the reader (`hs services tiles`, the dashboard).

- Under `set -euo pipefail` never pipe a command that may print more than the limit into `head -n N`: `head` closes the pipe, the producer gets SIGPIPE (141), pipefail makes the pipeline fail and `set -e` ends the script right there (`hs update` stopped after the Update step with more than 12 new changes). Use the command's own limit (`git log -n 12`). tests/update-preview.sh checks this.

- scripts/lib/ui.sh is the one place for terminal output (step, ok, note, warn, fail, spin,
  ask, ask_secret, confirm, table, box); it falls back to plain text without gum or a
  terminal. `spin` draws its own gum-style spinner with the last SPIN_LINES (3) lines of the
  step's output trailing underneath (dimmed, colour codes and progress-bar redraws removed) and
  the elapsed time after 3 s; a long step (`SPIN_STREAM=1`: without gum, in a job, one progress line a minute) must therefore print progress lines (a count, the
  current path; throttle them with awk) so the user can see it is moving. Scripts the interface reads (manage-*.sh list and --dry-run modes, share-cache
  --state, unifi used/reserved) must keep their machine-readable lines unchanged.

- Variables that cross a `source` (ADR 0035, issue #1448): shellcheck checks one file at a time and cannot see what a sourced library reads or what the sourcing script sets,
  so SC2154 (referenced but not assigned) and SC2034 (appears unused) fire on the contract between the two. The rule applies to every file that is sourced (scripts/lib/*.sh, scripts/recipes/_*.sh,
  tests/lib*.sh) and to the script that sources it; it is followed in code, never with a `# shellcheck disable`, a baseline row or a debt entry.
  - A variable the library **reads** from its caller is named in the library's header comment (`# Reads: state scripts ct`) and declared once at the top, outside any function, with `: "${state:=}" "${scripts:=}" "${ct:=}"`.
    The caller's value wins; the empty default only keeps `set -u` quiet and shellcheck satisfied. A variable that must be set is checked where it is used (`${ct:?}`), not by leaving it undeclared.
  - A variable a file **sets for** the code that sources it (a library output such as the `L*` fields of lib/fm.sh, a constant such as `HS_LINK_DEVICE`, `CHAN_CATEGORY`, `UC_OWNER`) is `export`ed where it is set and named in the header comment (`# Sets: ...`).
    These are part of the file's interface, as the channel variables already are (scripts/lib/channels.sh reads them from the environment).
  - A generated file gets the `export` from its generator (scripts/schema-gen.py for scripts/lib/config-keys.sh), never by hand.
  - A variable nothing reads in either file is not part of a contract: delete it.
