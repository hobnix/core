# Plan: inventory of what P8 can remove in 0.15

Design record. Contributor document, not a guide. Step P8 (#1445) of [PLAN-core-daemon.md](PLAN-core-daemon.md), read on `develop` at `4852fd0` (2026-12-25).
It counts what is still there, says why, and orders the removals. It decides nothing: items marked "owner" need the owner. Counted with `grep` and `find`, not a
call graph; a number is a first answer. Nothing here was run on a server. Not tested on hardware yet.

## What is there

| What | Count |
|---|---|
| Python files (whole repository) | 151: 34 in `scripts/`, 34 in `scripts/lib/`, 16 in `scripts/dev/`, 59 in `tests/`, 8 other (recipes, provider, SDK example, fixtures) |
| `scripts/web-serve.py` | 4476 lines; `webRustRoutes` defaults to `""` (the shipped list), `hs-web` still runs it as root on the legacy socket behind `hobnix-web` (`web-units.nix`) |
| Registry rows | 644: 303 `sys` (83 `rust:`, 220 script), 341 `user` (0 `rust:`); 79 rows carry `fallback:<script>` |
| Shell files with inline `python3` | 72 files, 138 mentions |
| Hardware-test boxes of 0.15 (#1397) | 317 open, 0 ticked |

## Python files still in use, with the caller that keeps each

| Item | What still calls it | Status |
|---|---|---|
| `web-serve.py`, `web_terminal.py`, `web_vmconsole.py`, `token_store.py` | `hs-web` (`web-units.nix`); `hobnix-web` forwards every route group not in `webRustRoutes`. `web_terminal.py` also named in `configuration.nix` (tmux) | blocked on: every route group moved and one beta run with them (ADR 0037, ADR 0035 item 10) |
| `state-db.py` (1738) | 15 shell files, `web-serve.py`, `lib/event-emit.sh` (`hs event emit` Python writer), 50 tests | blocked on: the shell writers (`hs_job`, `event.sh`) gaining a Rust path; Python and Rust write the same file side by side (#1336) |
| `job-record.py`, `job-records.py` | `jobs.sh`, `job-reconcile.sh`, `lib/job.sh`, `fm.sh`; 23 tests | stays while `hs_job` is the shell writer (ADR 0043, PLAN-core-daemon-migration "stays") |
| `pkg.py`, `pkg_repo.py`, `pkg_new.py`, `pkg_states.py`, 14 `lib/pkg_*.py`, `lib/ext_*.py`, `hs_ext.py` | `pkg.sh`, `ext.sh`, `registry-load.sh`, `web-serve.py`, `recipes/_lib.sh`, 27 tests | blocked on: #1379 (package `sys` rows end in 0.16 by ADR 0045) and #1383 (Python for extensions, owner) |
| `services.py` | `web-serve.py`, `services-change.sh`, reverse-proxy providers | blocked on: `services` port (not in 0.15 list) and web-serve |
| `live-collect.py`, `live_state.py`, `live_measure.py`, `unit-watch.py`, `event-notify.py` | the way-back options `daemonLiveCollect`, `daemonUnitWatch`, `daemonEventNotify` (default true); `live.sh`, `perf-baseline.sh` | ported; schema text says the key goes "before 0.15.0"; needs a ticked hardware box |
| `app_version.py`, `app_autoupdate.py`, `app_health.py`, `preset.py`, `config-list.py`, `forecast.py`, `lib/changelog.py`, `lib/schema_options.py` | `apps-version.sh`, `apps-autoupdate.sh`, `apps-list.sh`, `preset*.sh`, `install-wizard.sh`, `config-read.sh`, `lib/capacity.sh`, `changes.sh` | Rust twins exist for most (`ops/preset`, `ops/config`, `health/capacity`, `ops/changes`); the Python stays as the registry `fallback:` or installer path until the box is ticked |
| `machine-toml.py` | `lib/machine.sh`, `install-restore.sh`, `config-list.py`; 10 tests | ADR 0046: ends after the hardware box of its group |
| `first_run.py`, `lib/answers.py`, `lib/ask-q.py` | `setup-code.sh`, `setup-change.sh`, `web-serve.py`; `answers.sh`, `ask.sh`, `jobs-answer.sh`, `recipe-orchestrate.sh` | `first_run.py` goes with web-serve; the other two stay with their bash callers |
| `lib/state_put.py`, `lib/ct-image.py`, `lib/docker_import.py`, `lib/docker_app_doc.py`, `lib/unraid_import.py`, `lib/vzdump_import.py`, `lib/docs-index.py` | `backup.sh`, `restore.sh`, `docker*.sh`, `import-*.sh`, `docs-build.sh` | stays: the owning bash command stays (docker app parse has no owner; backup creation and imports stay bash) or belongs to 0.16 (`backup`, #1443). `lib/state_put.py` is ported within 0.15 all the same, as a `hobnix` subcommand the bash restore calls (owner, 2026-12-27, #1450) |
| `lib/edge_facts.py`, `deck-serve.py`, `gateway_render.py`, `providers/reverse-proxy/zoraxy-list.py` | `edge-*.sh`, `deck-status.sh`, `capabilities/*/module.nix`, `gateway.sh`, traefik and zoraxy providers | remote and edge move to 0.16 (#1439); gateway and network belong to 0.16 (#1438) |
| `lib/pkg_probes.py` | `smoke.sh`, `capabilities/storage/capability.toml` | stays with the smoke command |
| `schema-gen.py`, `openapi-gen.py`, `openapi-ts-gen.py`, `events-doc-gen.py`, `errors-doc-gen.py`, `roadmap-gen.py` | CLAUDE.md "Generated files" rules, CI, `web-serve.py` (allowlist) | stays until a Rust generator exists (PLAN-rust step 8; owner) |
| `scripts/dev/*.py` (16), `tests/*.py` (59), fixtures | `t`, `nested.sh`, `testlab.sh`, tests | retire with Python (PLAN-rust step 8), together with what they test |
| `lib/iommu.py` | `tests/iommu.sh` and `tests/iommu-test.py` only; no script, unit or registry row | **removed (P8 step 1)** with its tests (the VM GPU passthrough check of ADR 0019 is read elsewhere; not verified, see below) |

## What the `sys` rows look like

220 `sys` rows have no `rust:` word. By script: `state.sh` 17, `jobs.sh` 9, `fm.sh` 9, `services.sh` 8, `backup.sh` 8, `manage-shares.sh` 7, `pkg.sh` 5, `manage-pool.sh` 5, `manage-ct.sh` 5,
`live.sh` 5, plus about 90 single-row scripts. Of these, network, remote and peers, shares and snapshots, and pools and storage are 0.16 (#1438, #1439, #1442, #1444);
package rows end in 0.16 (ADR 0045); `docker follow`, `docker app`, `docker rev`, `ct users|logs|follow`, `docker-app` plan and start stay bash (PLAN-core-daemon-migration "stays bash").
The web interface calls every `sys` row through `/api/sys/`, so `sys` cannot go before `web-serve.py` and the Rust route groups are the only caller.

## What P8 can honestly remove in 0.15

A part is removable only if no row, `fallback:`, test, unit, web route or `hobnix-*` fallback still needs it, and its hardware box is ticked (ADR 0001, ADR 0035 item 10).
Today no box is ticked, so only code that has no caller at all qualifies.

- **Done (step 1):** `lib/iommu.py` with `tests/iommu-test.py` and the test line in `tests/iommu.sh`.
- **Can go once its box is ticked and one beta has run it:** the three way-back switches and their Python (`unit-watch.py`, `event-notify.py`, `live-collect.py`, keys `daemonUnitWatch`, `daemonEventNotify`, `daemonLiveCollect`, the `hs-unit-watch`, `hs-event-notify`, `hs-live` units); the `fallback:` scripts of ported rows; `config-list.py`, `app_*.py`, `forecast.py`, `preset.py` after the Rust twins' boxes; `machine-toml.py` last of its group.
- **Cannot go in 0.15:** `web-serve.py` and its helpers (route groups not all moved, default list empty, 0 boxes); the rest of `sys` (220 rows, 4 areas moved to 0.16, package rows 0.16); package Python (#1379, #1383); `state-db.py` and `job-record.py` (shell writers); Python in the server image (72 shell files use `python3`; extensions; generators), so "no Python in the server image" in #1445 cannot be ticked in 0.15.
- **Cannot go at all without the owner:** the shell dispatcher (`scripts/lib/hs.sh`, registry loader): `hs` for storage, network and remote stays bash in 0.16.

## Removal pull requests, smallest first

1. **Done.** Remove `lib/iommu.py` and its tests. Proof: `grep -rn iommu.py` finds nothing outside the tests; `scripts/dev/t quick iommu commands`.
2. Remove `daemonUnitWatch` and `unit-watch.py` (`hs-unit-watch`). Proof: box ticked; `t quick unit-watch live`; `nix eval` of `configuration.nix` with the key unset.
3. Same for `daemonEventNotify` and `event-notify.py`; then `daemonLiveCollect` and `live-collect.py`, `live_state.py`, `live_measure.py` (check `hs_ext.py` and `live.sh` first).
4. Remove `fallback:` scripts row by row for ported rows with a ticked box (79 rows). Proof: `t quick commands registry`; `hs sys registry` shape unchanged.
5. Remove `config-list.py`, `app_version.py`, `app_autoupdate.py`, `app_health.py`, `forecast.py`, then `preset.py` (installer path) and `machine-toml.py` (ADR 0046). Proof: the twin tests and `python3 scripts/pkg.py validate`.
6. Move the last `webRustRoutes` groups to the shipped default; then, after one beta, remove `web-serve.py`, `web_terminal.py`, `web_vmconsole.py`, `token_store.py`, `first_run.py` and unit `hs-web`. Proof: `t quick web-*`; `t vm`; the route inventory (`scripts/dev/web-inventory.py`) lists no route for the legacy socket. Blocked on 0 ticked boxes.
7. Remove the rest of `sys` (after the dispatcher question and 0.16 areas). Not 0.15.

## Owner decisions needed

1. Is "no Python in the server image" (#1445) a 0.15 or a 0.16 goal? The honest answer today is 0.16 or later (#1383 open; ADR 0045 sets 0.16 for package rows).
2. #1383: keep Python as an option for extensions, packages bring their own, or end the support.
3. May PR 1 go without a hardware box (no caller, nothing to run)?
4. Are the three `daemon*` way-back keys removed in 0.15 once ticked, or kept one more beta?
5. Generators (`schema-gen.py` and the others) and `scripts/dev` Python: port in 0.15, or stay as dev tools outside "the server image"?
6. Order of the web move: which `webRustRoutes` groups are shipped by default and when.

## Not verified

No code was run and no test was run. Callers were found with `grep` on file names, so a caller built from a variable name, a `registry.tsv` row naming a script by path, or a comment counted as a caller can be wrong. I did not read `web-serve.py` route by route or check which `webRustRoutes` groups the shipped default holds. Hardware-box state (0 of 317) is from `hwtest.sh list` only, and the status of #1379 and #1383 is from their issue pages. Whether `lib/iommu.py` is replaced elsewhere (ADR 0019) is not checked. The per-file "Rust twin exists" claims come from file names in `rust/`, not from reading the twin.
