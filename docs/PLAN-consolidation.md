# Plan: consolidation after 0.15.0 (2026-12-29)

Status: **accepted in outline by the owner (2026-12-29)**: the order of the tracks and the capability moves below. The detail of each step is a
proposal. Nothing here is built. No issue, milestone or repository was changed. Not tested on hardware yet.

Related: ADR 0035 (amendment of 2026-12-29), [PLAN-registry](PLAN-registry.md) (the core is only the framework),
[PLAN-storage-capability](PLAN-storage-capability.md), [PLAN-intelligence](PLAN-intelligence.md), [PLAN-issue-audit](PLAN-issue-audit.md),
epics #217, #1725, #1189.

## Where it starts

| Fact (read on 2026-12-29) | Consequence |
| --- | --- |
| The newest release is `v0.15.0-beta.3`; shell and Python are still a large part of the core | the Rust move is not finished; 0.16 finishes it |
| `recipes`, `extensions` and `capabilities` were merged into `official` (#1074); their READMEs say "Retired" | no repository has to be merged |
| Of the capabilities, only `agents` is in `official` | the move of #217 is still to do |
| Packages can bring their commands, options, probes and web declarations (#1072); a Nix module is vendored (ADR 0017) | the move builds on this; the pilot proves it |
| Most of the logic behind the capabilities is in `scripts/` and `rust/hobnix-core` | moving the `capabilities/` folders alone does not make the core light |
| The hardware trackers hold several hundred unticked boxes | the owner's time on hardware limits every track |

## Order

0. **Now, under ADR 0035:** release 0.15.0, build 0.15.1 (Hobnix Agents), design records, the issue audit, repository housekeeping.
1. **After 0.15.0:** three tracks side by side, consolidation first.

| Track | Starts with | Waits for |
| --- | --- | --- |
| Consolidation (leads) | what is left of P7, P8, the removals; then the capability moves | nothing |
| Intelligence | the ADR (#1882); detection without a model (#1883) | its packages: stable extension points |
| Game servers | the prototype and the records (#1410 to #1412) | the build: the `incus` and storage moves |

Where two tracks need the same hardware run or decision, consolidation goes first.

## Capabilities

**Rule:** every capability lives in hobnix/official. Nothing is on by default because the core carries it; a blueprint or the installer chooses.

**Framework, stays in the core:** the small `storage` base of ADR 0048, `live-state`, `notifications`, `dashboard` and `docs`. They are parts of
the core and are to be called that, not capabilities. How their manifests are renamed is part of step 1.

| Step | Capabilities | Note |
| --- | --- | --- |
| 1. Pilot | `tailscale`, `metrics` | replaces the pilot of #225. `metrics` is preselected for a home server, not for `minimal` or a VPS |
| 2 | `edge-mail`, `edge-ports`, `edge-status`, `edge-watcher`, `gateway`, `reverse-proxy`, `network`, `ad`, `docker`, `testlab` | the `edge-*` ones need `tailscale`, `testlab` needs `incus` (move it with `incus` if the pair cannot be split) |
| 3 | `samba`, `backup`, `incus` | `samba` and `incus` need their own record first (note of ADR 0048 on ADR 0008) |
| 4 | `storage-zfs`, `storage-snapraid` and the other addons | #1732 (extension points), then #1733; after the pool and share ports |
| Not moved | `vps` | deprecated: retired after the VPS cutover |

`metrics` and the web interface: the Summary page computes CPU load from counters of the server's status document, not from Prometheus. Without
`metrics` there is no long-term history and no Grafana dashboard (`hs recipe monitoring` needs it), and `hs monitor` has no SMART values from the
exporter.

### Before a capability moves

- Tests that describe today's behaviour (commands, `--list` lines, the Nix result).
- An existing server gets the package installed by `hs update` itself, so nothing disappears. A failed fetch leaves the old system running.
- Removing a capability never removes data (PLAN-registry).

### A capability has moved when

- it is gone from `capabilities/` and its commands, options, probes, guide and web declaration are in its package folder;
- `hs` and the web interface work with and without it;
- core CI passes without it and the pair test with official passes;
- the upgrade of an existing server has a box in the hardware-test tracker.

## Repositories

| Repository | Proposal |
| --- | --- |
| `core`, `official`, `community`, `.github`, `hobnix.github.io` | keep |
| `recipes`, `extensions`, `capabilities` | archive (read-only; a server on 0.12 can still read them). Needs the owner's yes |
| `ui` | leave until #1523 is answered; it holds a README and a licence |
| a private Cloud repository | create when there is private material; its Project and roadmap when there is work |

Core does not depend on a private repository. Private Cloud planning is not written in public records.

## Open points

- **Licence of the SDK and protocol crates.** The repository is AGPL-3.0-or-later with the DCO and no contributor agreement. Code that others
  contribute cannot be reused under another licence. Decide before outside contributions open (#1902); this is a legal question.
- `community` allows the kinds `recipe`, `extension` and `blueprint` only. Community capabilities stay impossible unless that is decided.
- Hardware tests: whether lab automation comes forward. A lab run ticks no box (ADR 0035 item 9).
- Stale text found: CLAUDE.md names `hobnix/recipes` and `hobnix/extensions` as the package repositories; ADR 0052 says nothing of the
  orchestrator is built.
