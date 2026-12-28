# Hobnix server (repository hobnix/core)

NixOS home server: Incus containers on ZFS or SnapRAID, Samba shares, backups, a web interface, one command `hs`. The repo lives at
/etc/nixos on a server. Apply changes with `hs rebuild` or `hs update`. Commands are `scripts/<name>.sh`, `hs help` lists them,
`scripts/lib/registry.tsv` is the one list. Apps (recipes) and optional parts (extensions) are packages that live in their own repositories, hobnix/recipes and
hobnix/extensions (docs/PLAN-packages.md); the core fetches them with `hs pkg`.

## Rules that always apply
- **No exceptions** (ADR 0035): never add an allow list, a baseline entry, a suppression, a debt row or an override. Where code cannot follow a rule as
  written, change the rule so that it says where it applies; when work collides with a rule, the owner decides on the rule, the order or the scope.
  Existing exceptions may only shrink until they are gone.
- **Admin pages are never public.** Incus, Zoraxy, Arcane, the docs site, Grafana, Tdarr get no public route (guard: `ADMIN_TARGETS`
  in scripts/services.py).
- **Destructive commands** make the user type the NAME of the thing that changes (the disk, not the pool), show a plan first, and offer a
  background job for long work. Never put a reboot or wipe in the same code block as the step it depends on.
- **Terminal output only through scripts/lib/ui.sh** (step, ok, note, warn, fail, spin, table, kv ...): no raw `echo`/`printf`, no own colours.
  Machine-readable lines (`hs sys ...`, `--list`, `--dry-run`, `--state`) are a contract with the web interface: never change their shape; an
  empty tab-separated field is written `-`.
- **Generated files are never edited by hand:** config/defaults.nix, config/items.gen.json, scripts/lib/config-keys.sh, scripts/lib/capabilities.tsv,
  machine.toml.example. Edit config/schema.toml, then `python3 scripts/schema-gen.py write`. Also generated: docs/api/openapi.json (from registry.tsv and
  docs/api/sys.toml: `cargo run --manifest-path rust/Cargo.toml -p hobnix-core --example openapi -- write` in the same commit as a new or changed `sys` row), and web/src/api/sys.gen.d.ts (TypeScript types from openapi.json:
  `python3 scripts/openapi-ts-gen.py write` in the same commit as an openapi.json change), and the kinds table in docs/events.md (from
  scripts/lib/event-kinds.tsv: `python3 scripts/events-doc-gen.py write`).
- **A new script needs a row** in scripts/lib/registry.tsv (tests/commands.sh); a new `reads` command needs a probe in scripts/smoke.sh; a new
  recipe needs packages/<name>/package.toml and ends with `docs_hint`; a user-visible change adds a docs/changelog entry.
- **Secrets** are read only through scripts/lib/secret.sh and never go through argv or the environment.
- **Docs are English** and follow docs/GUIDE-TEMPLATE.md; a step that was not run on real hardware says "Not tested on hardware yet."
- **Branches:** `develop` is the default branch: feature branches start from it and pull requests target it. `main` holds released code
  only and takes nothing but a release pull request (develop into main, merge commit, no squash) followed by a signed `vX.Y.Z` tag on
  main. A hotfix branches from main, goes into main, then back into develop. Details: docs/dev-environment.md "Branches and releases".
- **Git:** never edit, commit or switch branches in the primary checkout (stays on main; work in your own worktree; guard: scripts/dev/guard-primary-checkout.sh, `bash scripts/dev/install-guards.sh` once per clone; the guard has no override, a release or hotfix is made in a worktree too); stage files by name after `git status`; no `Co-Authored-By` or "generated with" lines about any AI tool in commits or PRs (Claude Code: `attribution` in .claude/settings.json; checked by the commit-msg hook and CI, scripts/dev/ai-attribution-check.sh); the DCO applies to commits by people, who sign off their own commits with `git commit -s` (CONTRIBUTING.md "Sign your commits (DCO)"); a PR from an AI session carries the label `agent-pr` (`gh pr create --label agent-pr`), has no sign-off, and the DCO check does not run on it; an AI tool never adds a sign-off, in nobody's name. This scope holds while the owner is the only contributor and is reviewed before outside contributions open (planned around 0.17).
- **Honest reports:** say what failed or was not run. Never claim a result that was not seen.
- **Board:** development and hardware testing are tracked apart. A dev issue: In Review = pull request open; Done = merged and closed (`Closes #N`),
  so milestone progress means "built". The run on a real server is a box in the milestone's tracker issue "Hardware test: <milestone>" (label
  `hardware-test`, no milestone, column Testing while a box is open): `bash scripts/dev/hwtest.sh add <issue> [step ...]` when the PR is merged,
  `hwtest.sh tick <issue> "<what was seen>"` after a run somebody saw, `hwtest.sh list` is the queue for the server. A step starts with
  `[metal]`, `[lab]` or `[lab:<stage>]` (no mark = metal); `tick --box <k>` ticks one box. Never tick a box for a run nobody saw. An unticked box of a hardware test step is postponed, not a blocker: it moves on with the next release. A box of the 0.15 tracker that says which beta must have run before old code is removed (ADR 0035 item 10) stays until it is ticked. Write the "Hardware test" steps into the PR when it is opened.
  `python3 scripts/dev/untested.py` lists the untested steps per guide.

## Where the detail is
Area rules load by themselves when you touch matching files (`.claude/rules/`): storage, web, packages, commands, shell, config, monitoring,
instances. Longer per-feature history: docs/Entwicklungsnotizen.md (read the matching section before changing that area). Design records:
docs/PLAN-*.md. Per-area folders carry their own CLAUDE.md (web/, packages/, capabilities/).

## Testing
Run tests through the quiet runner, never raw: `scripts/dev/t quick [name...]` prints only failures and one summary line per test
(`scripts/dev/t list` names them, `t root` runs the root tests on loop devices, `t vm` the throwaway VM; see docs/dev-environment.md). Before
a commit: `t quick` for the tests of the files you changed, `bash -n` for scripts, `python3 scripts/pkg.py validate` for manifests.
Root tests need Linux (WSL); on Windows Git Bash many tests are slow.

## Working with agents (save context)
The main session orchestrates: it picks an issue from the board (`scripts/dev/board.sh open`), delegates, and reads only short reports. Agents in `.claude/agents/`:
`architect` (design, read-only, Opus), `coder` (implements one spec, Sonnet), `implementer` (mechanical edits from an exact spec, Haiku),
`tester` (runs tests, reports failures only, Haiku), `reviewer` (diff against the spec, read-only, Opus), `docs-writer` (guides, Sonnet).
`/work <issue number>` runs the loop for one board issue: spec, code, test, review. Specs and reports are files in `.work/<id>/` (git-ignored), not chat;
an agent's final message is at most 150 words: status, files changed, checks run, open questions.
- Ask before building when a request is unclear, has several designs, or touches storage, network or the firewall.
- Read less: Grep/Glob, then Read with offset/limit; do not re-read a file you just edited; never dump command output (`| tail`, `--stat`).
  docs/Entwicklungsnotizen.md is about 120 KB: Grep for the section heading, then Read only that range; never read it whole.
- Agent models come from each agent's `model:` line (do not set CLAUDE_CODE_SUBAGENT_MODEL: it overrides all of them).
- One task per session; `/clear` between unrelated tasks. Durable facts go in the area rules, not in chat.
