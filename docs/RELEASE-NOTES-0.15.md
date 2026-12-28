# Hobnix 0.15.0-beta.3 release notes

Third beta of "0.15 Core and Jobs", built from the entries of `docs/changelog/` that are new since `v0.14.1` and from the pull requests merged into
`develop` up to 2026-12-28 (the last one is
[#1958](https://github.com/hobnix/core/pull/1958)). Beta tag: `v0.15.0-beta.3`. This is not the release 0.15.0.

## Read this first

**Nothing of 0.15 has been run on a real server**, in this beta or in the two before, as far as the tracker records: the issue
[Hardware test: 0.15](https://github.com/hobnix/core/issues/1397) has 354 open boxes (65 for the test lab, 289 for a real server) and **none is
ticked**. The tests ran in CI and on development machines. An unticked box is postponed, not a blocker: it moves on with the next release.

**Since beta.2** the `hs` commands for health, expiry, UPS and notification channels use the Rust core too, with the script behind them. Several of
these changes run as root and some handle secrets; see "New since beta.2".

**The biggest change since beta.1: much more runs in the Rust core, and it is on by default.** In beta.1 the core answered 19 `hs sys` rows with one
write among them. Now it answers 92: most reads of the pages, changes users, settings and notification channels, sends the push messages and does
file restores, prune and verify of the backup. **No setting switches a single one of these back.** The old shell code runs when the program
`hobnix` is missing (some rows also when it cannot start or crashes, and the `hs` commands named under "New since beta.2" on any failure); the way back for the whole
is the rollback to the release before.

What else is different on a server that takes this beta (as in beta.1 unless named here):

- The service `hobnixd` does the work of three old units. A setting per job brings an old unit back.
- The web port is served by `hobnix-web`, without root. It passes everything on to the old web backend unless you switch routes on.
- Starting and stopping an instance, and the lock a change takes on an instance, run in the core.
- Packages can declare operations that run as background jobs, and secrets that you set (API level 12).
- `hs backup prune` and a restore in place now ask you to type a name.

A server on the `stable` update channel does not get this beta. Switch with `hs config set updateChannel beta` only on a server you can lose.
**Not tested on hardware yet.**

## What to try first

In this order. Each step is a box, or a group of boxes, of [#1397](https://github.com/hobnix/core/issues/1397); the full wording is there. Have a
backup made with the release you run now, a second way into the server (console or a second SSH session) and, on a server with data, do the
destructive steps on test objects only. None of these steps has been run: **Not tested on hardware yet.**

1. **Before and right after the update.** `hs update --preview`, then update. Check that `hobnixd` and `hobnix-web` run, that you can sign in, and that
   `python3 -c 'import sqlite3; print(sqlite3.sqlite_version)'` shows 3.51.3 or later: the core does not write its databases with a version
   that has the WAL-reset bug
   ([#1347](https://github.com/hobnix/core/issues/1347)).
2. **The way back, before you change anything.** Roll back to the release before, check events and live updates, and update again
   ([#1352](https://github.com/hobnix/core/issues/1352), [#1336](https://github.com/hobnix/core/issues/1336)).
3. **Alarms.** `hs health test` and `hs notify channel test <name>` must reach your phone: the core sends the messages now. The scheduled health
   check still runs its checks and automatic pauses in the shell script; the program sends at the end of a run. Watch that one run of
   `hs-health-check` with a new problem sends one message ([#1440](https://github.com/hobnix/core/issues/1440)).
4. **Rust reads against the scripts** (they change little or nothing and find most differences): `hs sys ct list`
   ([#1338](https://github.com/hobnix/core/issues/1338)), the health rows ([#1440](https://github.com/hobnix/core/issues/1440)), the package lists and
   `hs pkg updates` ([#1436](https://github.com/hobnix/core/issues/1436)), Docker and ISO ([#1435](https://github.com/hobnix/core/issues/1435)), apps
   and instances ([#1434](https://github.com/hobnix/core/issues/1434)), users ([#1437](https://github.com/hobnix/core/issues/1437)). Click through the
   same pages of the web interface. Also `hs sys live status`, `inspect` and `check`, and the live page of an extension if you have one
   ([#1267](https://github.com/hobnix/core/issues/1267)).
5. **Backup** ([#1443](https://github.com/hobnix/core/issues/1443), [#1408](https://github.com/hobnix/core/issues/1408)): `hs backup status` and the
   Backup page; `hs backup now`; restore one file into the default target; `hs backup verify` and `hs backup drill 5`;
   `hs backup prune --dry-run`; back up a test volume attached to a test instance and restore it into a new volume (the volume backup was never
   reproduced on a real Incus host). Then `restore ct` on a test container and a restore in place of a test path only.
6. **Package operations** ([#1126](https://github.com/hobnix/core/issues/1126)): `hs pkg install` of a package that declares an operation, then
   `hs sys ops plan` and `start` with the typed name, and watch the job on Tasks. You need such a package; the core repository ships none.
7. **The `hs` commands new in beta.3** ([#1440](https://github.com/hobnix/core/issues/1440)): `hs expiry`, `hs ups`, `hs health` and
   `hs notify channel list` show what the scripts show; then on test entries `hs expiry add` and `remove`, `hs health ack` and `unack`, and
   `hs notify channel add`, `set`, `test` and `remove` on a test channel. Check that the channel file is `0600` in a `0700` folder.
8. **Writes through the core**, on test objects: add, lock and unlock a test user; one harmless setting
   (`hs sys config plan set timeZone <zone>`); add and remove a second SSH key while another stays; an expiry entry; a health acknowledgement
   ([#1437](https://github.com/hobnix/core/issues/1437), [#1441](https://github.com/hobnix/core/issues/1441),
   [#1440](https://github.com/hobnix/core/issues/1440)).
9. **The job system** ([#1339](https://github.com/hobnix/core/issues/1339), [#1342](https://github.com/hobnix/core/issues/1342)): app start and stop,
   then the lock refusals on a throwaway container. This is the largest group (66 boxes); most of its lab boxes need no real server.

The opt-ins (`webRustRoutes`, `HS_FRONT=rust`, `historyStore`) come last, one at a time, or not at all in this round.

## What the beta carries

### New since beta.2

- **`hs` commands through the core** ([#1440](https://github.com/hobnix/core/issues/1440)): `hs expiry` (list, `add`, `remove`), `hs ups`,
  `hs health`, `hs health ack`, `unack`, `resume`, `list-acks`, and `hs notify channel` (list, `show`, `providers`, `add`, `set`, `remove`, `test`,
  `migrate`). The script still checks what you type and prints the answer; the program does the read or the change, and the script does it itself
  when the program is missing or fails. A test message the program could not send is not sent again. `hs doctor` and `hs report` ask the program for
  the health check.
- **A change that fails in the program is tried again by the script.** For a change this means the same step can be done twice; each of these steps
  is meant to give the same result then. This has not been provoked on a server.
- **Notification channels from the web:** add, change and test run in the program; the secret reaches the provider on its input only.
- **The scheduled health check:** the end of a run (heartbeat, held messages, whether to send, the message, the record of it) is done by the
  program. The checks and every automatic reaction stay in the script, as decided for 0.15, and so does `hs motd`.
- **The capacity forecast** (days until a volume is full, SSD wear) runs in the program. The health check runs it as root, and an urgent forecast
  pauses the parity sync and the cache mover, so compare its lines before and after the update
  ([#1267](https://github.com/hobnix/core/issues/1267)).
- **Live pages of extensions** get live updates with the default collector: `hobnixd` now reads them and serves what their services send, as the
  old unit `hs-live` does. A read that is not confined runs as root, as it did there
  ([#1267](https://github.com/hobnix/core/issues/1267)). `daemonLiveCollect = false` goes back to `hs-live`.
- **`hs sys live`** (`refresh`, `status`, `inspect`, `raw`, `check`) is answered by the program and is meant to print the same. The old script
  answers only where the installed `hobnix` does not know these commands; a failure of the program is not retried by the script.
- **Restore of service state** (`hs backup config restore --with-state`) writes the files through the program, as root
  ([#1450](https://github.com/hobnix/core/issues/1450)). The installer restore may still use the Python script.
- **Package secrets in the web interface:** a package's page can have a field that sets one of its secrets
  ([#1125](https://github.com/hobnix/core/issues/1125)). Only an admin can use it. The value crosses the network like a password of the web
  interface: plain HTTP on the home network and Tailscale unless HTTPS is set up. The page was not opened in a browser.
- **Fixes and smaller things:** a TOML date or time in `machine.toml` no longer empties the list of changes that wait for a rebuild; buttons that a
  role may not use are drawn disabled; the pages for storage incidents, release and test lab follow live updates; `hs net setup` and removing the
  heartbeat channel say that the change takes effect at once; `hs smoke` checks 13 more commands.
- **For authors of packages:** the C compiler and the linker of a shipped Rust program are pinned, and the program is run before it is accepted.

### New since beta.1: more of the pages in the core

Each row below is meant to give the same lines as its script (the known differences are in `docs/changelog/`). The script stays in the tree as the way
back.

- **Health and status:** `hs sys status` (the Overview), `health list`, `info`, `acks`, `next`, `dry-run`, `state problems`, `hardware`, `ups status`,
  `expiry list`. The alert line of a storage incident is read by the core too. The checks of the timer (`health-check.sh`) are unchanged.
- **Users:** the list, groups and details, the domain controller's certificate state, and the API token list.
- **Apps and instances:** recipes (list, asks, steps, versions), apps list and declared health, storage pools, network profiles, snapshots.
- **Docker, ISO library, presets:** status, health, lists, app logs and registry logins of Docker; the ISO list and folder; the preset list.
- **Packages:** `hs sys pkg list`, `index`, `available`, `market`, `cards`, `history`, `states`, `repos`, `capabilities` and `hs pkg updates`. The
  signature of each repository's index is verified on every read where the index is used. `hs sys pkg available` now prints lines of data, as its
  help says; before it printed the table.
- **Plans** (they change nothing): notification channels, API tokens, admin chores, ISO images, registry logins, presets, release channel.

### New since beta.1: changes made by the core

Quick changes of files are made at once under a lock, with no job record; the rest of each group stays in the scripts.

- **Settings:** `hs sys config plan|start set`, `apply` and `sync`, and switching a part with a module on or off (`hs sys parts plan|start`). Applying
  still needs `hs rebuild`, which stays in shell. The older writers of `machine.toml` and `first-run.json` now take the same locks, so beta.1's
  warning that the two could overlap no longer applies.
- **Users:** add a user, add a group without share access, edit details, set a password, lock, unlock, flush, membership. Other actions go to the
  script. A password still comes in on standard input, never as an argument.
- **SSH keys** (add and remove), **expiry entries**, **health acknowledgements** and resuming a paused sync, scrub or cache mover.
- **Removing** a notification channel, an ISO image or a Docker registry login (you type the name of the last two), and applying a preset.
- **Push messages:** `hs notify` and everything that uses it send through the core, with the same channels and quiet hours. If the program cannot do
  it, the script sends, so in the worst case one message comes twice. A failed send leaves one short line of the provider's error, secrets hidden.

### New since beta.1: backup

- Rust reads the state, shares, overview, rules, snapshot list, file search, config list, the numbers of `hs backup status` and the safety check of
  `hs backup init`.
- File restore, `restore ct`, `prune`, `verify` and the file drill run restic from the core. **Once restic has started, the old code is not run a
  second time**: a failure is reported as it is.
- **Changed behaviour:** `hs backup prune` shows the plan and asks for the name of the backup disk. `hs backup restore ... --to /` shows a plan and
  asks for the path. Scripts that call `hs sys backup start prune` need `--confirm <disk name>`.
- **Creating** a backup, the off-site copy, the container drill, `browse`, `init` itself and `config restore` stay in shell.

### New since beta.1: package operations

A package can describe its changes in `[[operation]]` tables of `package.toml` (ADR 0045, API level 12). `hs pkg validate` and `hs pkg install` check
them; `hs sys ops list|plan|start` runs them as background jobs with a typed confirmation, and a package page can show a button (`action` in
`[[web.actions]]`). **Operations run as root unless they say `confine = true`**; the install says which. Not built yet
([#1914](https://github.com/hobnix/core/issues/1914)): progress messages, reads, secret inputs, timer starts, web forms for inputs, `volume:` targets,
and a stop that surely reaches a confined program. There is no user command besides the `sys` rows.

### New since beta.1: package secrets

A package can declare a secret, such as a private key or a password (`[[secret]]` in `package.toml`, ADR 0057). You set it with
`hs pkg secret set <package> <name>` (a hidden prompt, or from a file on standard input); `hs pkg secret list` shows ok, missing or locked, and
`remove` deletes one. No command shows a value. The core hands it to the package's code as a file, and removes it with the package.

- **A package command that is not confined runs as root and can read the secrets of every package.** The install plan says which commands are.
- **Without a vault the value is a root-only file on the system disk, not encrypted.** With a vault it is kept there and is `locked` while the
  vault is closed.
- **A service that started while the vault was closed does not get the value after `hs unlock` by itself:** `hs ext stop <package>`, then
  `hs ext start <package>`.
- **The field in the web interface** came in beta.3 (above). beta.2 and beta.3 both have API level 12, and beta.2 ignores the whole `[web]`
  declaration of a package that uses the field.
- No recipe or extension in the core repository declares one, so you need a package that does.

Hardware test, not run on a server. #1125 belongs to milestone 0.15.1, so these boxes are in that tracker,
[Hardware test: 0.15.1](https://github.com/hobnix/core/issues/1918), and not in #1397:

1. `hs pkg secret set` with a multi-line `text` value; a confined command reads `$CREDENTIALS_DIRECTORY/secret-<name>` byte for byte.
2. The same with a vault: the service manager follows the link into the vault.
3. A confined service gets the file and the state when it starts.
4. Vault closed: the state is `locked` and `set` is refused; after `hs unlock` and a stop and start of the service the state is `ok`.
5. A command run from the web interface and as a background job gets the file; `/run/hs-pkg-cred` is empty afterwards.
6. `hs pkg remove` deletes the package's secrets.

### New since beta.1: web pages and other

- Pages with many buttons keep the common ones and move the rare actions into a **More** menu: Backup, Services, Vault, the app editor, and SnapRAID
  pool pages.
- A notification channel that refuses its settings says why again.
- Security: the web build uses vite 6.4.6. CI no longer gives pull request code a secret or a write token.
- The pinned NixOS revision used by CI and the installer moved (channel `nixos-26.05` as before).

### From beta.1, still in

- **`hobnixd`** runs from the start: job monitor, unit watcher, event notifier, live collector. To go back to an old unit set `daemonUnitWatch`,
  `daemonEventNotify` or `daemonLiveCollect` to `false` and run `hs rebuild`.
- **The job system:** app start and stop as core jobs with `job.*` events; every change of a container or VM takes the lock of that instance, and a
  held instance is refused with the name of the holder. Updates, rebuilds and rollbacks refuse while an instance is being changed.
- **`history.db`:** `hs history`, `historyDetailDays` and `historyMaxGB`. `historyStore` stays `state`; leave it.
- **`hobnix-web`** with the privilege split, and the route groups of `webRustRoutes`, all off.
- **The Rust command front**, opt-in with `HS_FRONT=rust`.
- **Fixes:** remote share names with an umlaut and pushes without a host key; adopting a disk with a spare after a skipped sync; honest results of
  automatic app updates; volumes attached to instances are in the backup; storage locks released after disk and pool changes.
- **For authors of packages:** templates for Rust extensions and services. **Breaking:** the crate `hobnix-ext-sdk` is gone; use `hobnix-pkg`,
  `hobnix-pkg-command` and `hobnix-pkg-service`.

## What is not in this beta

- **The opt-ins stay off:** `historyStore` is `state`, `webRustRoutes` is empty, the Rust front needs `HS_FRONT=rust`. The virtual machine console,
  the proxy server status and requests with an API token stay with `hs-web`.
- **Not ported in 0.15:** among others, reads that run a command inside an instance, live log streams, package details, plans, installs and removals,
  blueprints, Docker app changes, adding an ISO image or a registry login, `config check`, `system doctor` and `cleanup`, release and system
  actions, creating a backup. The list and the reasons are in [PLAN-core-daemon-migration](PLAN-core-daemon-migration.md); several are 0.16 work
  ([#1896](https://github.com/hobnix/core/issues/1896), [#1897](https://github.com/hobnix/core/issues/1897)). `hs update`, `hs rebuild` and
  `hs rollback` stay in shell.
- **Health check and `hs motd`:** the checks and automatic pauses of the timer and `hs sys motd status` stay in shell in 0.15.
- **Old code is not removed** (ADR 0035 item 10) until the hardware boxes that name it are ticked. Only an unused GPU passthrough parser
  (`scripts/lib/iommu.py`, never called) was deleted.
- **Design records that are accepted but not (fully) built.** ADR 0044 (health and notifications): the plan it describes is not built; the health
  ports above are step P7. ADR 0045 (package operations): the first three steps are in. ADR 0046 (configuration) and 0047 (git reads): partly built.
  ADR 0048 to 0051 (storage model, addon contracts, datasets, federation): accepted, no storage code of that plan in the beta. ADR 0052 to 0056
  (Hobnix Agents, unprivileged recipe runner): accepted, nothing built. ADR 0057 (package secrets): in, except the web field.
- No speed numbers. The measurement of `hs sys ct list` in Rust against the script is a hardware box.

## Upgrade notes

- Look first with `hs update --preview`. **Not tested on hardware yet.**
- Old units for a part: `daemonUnitWatch = false`, `daemonEventNotify = false` or `daemonLiveCollect = false` in `machine.toml`, then `hs rebuild`.
  Old web path: `hs config set webRustRoutes none`. For the ported rows and commands above the way back is the rollback.
- A rollback to 0.14.1 keeps events and live updates working: the state database stores which releases may still write it (`oldest_writer`). A
  rollback to 0.14.0 or older does not read it. A rollback from here has not been run.
- Authors of Rust extensions: move the pin from `hobnix-ext-sdk` to the new crates (see the 0.14 notes).

## Hardware boxes, all unticked

Source: `bash scripts/dev/hwtest.sh list` on 2026-12-28, tracker [#1397](https://github.com/hobnix/core/issues/1397). 354 open boxes in 38 issues;
65 are for the test lab (`[lab]`), 289 for a real server.

| Issue | Subject | Open boxes |
| --- | --- | --- |
| [#1337](https://github.com/hobnix/core/issues/1337) | rest of the migration map (`hs-nss-warm` over a week on a domain server) | 1 |
| [#1352](https://github.com/hobnix/core/issues/1352) | `state.db` `oldest_writer`; rollback keeps events and live updates | 3 |
| [#1393](https://github.com/hobnix/core/issues/1393) | `hs event emit` with a payload number too large | 1 |
| [#1336](https://github.com/hobnix/core/issues/1336) | events from the Python and the Rust writer side by side; update and rollback | 2 |
| [#1447](https://github.com/hobnix/core/issues/1447) | background job in `hs job running`; remote pairing by code | 2 |
| [#1462](https://github.com/hobnix/core/issues/1462) | job records with the same id; no `.new.tmp` files | 2 |
| [#1464](https://github.com/hobnix/core/issues/1464) | remote share name with an umlaut is refused | 1 |
| [#1338](https://github.com/hobnix/core/issues/1338) | operation model: secrets plan, header backup job, remote claim, `hs sys ct list` against the script | 7 |
| [#1347](https://github.com/hobnix/core/issues/1347) | SQLite 3.51.3 or later after the nixpkgs pin | 1 |
| [#1476](https://github.com/hobnix/core/issues/1476) | automatic update says "put back" only when the app answers | 1 |
| [#1339](https://github.com/hobnix/core/issues/1339) | the job system: locks, unlock, rebuild, auto-update, incident pause, shares, MACs, install, test lab | 66 |
| [#1479](https://github.com/hobnix/core/issues/1479) | adopt a disk with a spare after a skipped sync | 7 |
| [#1342](https://github.com/hobnix/core/issues/1342) | app start and stop end to end | 5 |
| [#1431](https://github.com/hobnix/core/issues/1431) | `hobnix-web` reads, plan and start, events and live updates | 6 |
| [#1565](https://github.com/hobnix/core/issues/1565) | core jobs send `job.*` events | 4 |
| [#1341](https://github.com/hobnix/core/issues/1341) | `hobnixd`, job monitor, unit watcher, event notifier, live collector | 22 |
| [#1429](https://github.com/hobnix/core/issues/1429) | `hobnix-web` skeleton and privilege split | 20 |
| [#1430](https://github.com/hobnix/core/issues/1430) | `hobnix-web` sign-in, sessions, roles, API tokens | 11 |
| [#1428](https://github.com/hobnix/core/issues/1428) | the Rust command front (`HS_FRONT=rust`) | 11 |
| [#1340](https://github.com/hobnix/core/issues/1340) | `history.db` retention, totals, moved files, backup | 7 |
| [#1441](https://github.com/hobnix/core/issues/1441) | configuration, setup, parts, rebuild, release, system and logs in the core | 31 |
| [#1465](https://github.com/hobnix/core/issues/1465) | remote share push with a `-` host key | 1 |
| [#1408](https://github.com/hobnix/core/issues/1408) | volumes attached to an instance in the backup; restore into a new volume | 4 |
| [#1437](https://github.com/hobnix/core/issues/1437) | users, groups, SSH keys, API tokens, admin chores, domain controller in the core | 13 |
| [#1432](https://github.com/hobnix/core/issues/1432) | `hobnix-web` streams, browser terminal | 6 |
| [#1433](https://github.com/hobnix/core/issues/1433) | `hobnix-web` remaining routes (`rest` group) | 10 |
| [#1440](https://github.com/hobnix/core/issues/1440) | health, status, hardware, UPS, expiry and notification channels in the core | 32 |
| [#1443](https://github.com/hobnix/core/issues/1443) | backup in the core | 23 |
| [#1821](https://github.com/hobnix/core/issues/1821) | `hs sys notify plan` | 1 |
| [#1822](https://github.com/hobnix/core/issues/1822) | `hs sys notify start remove` and `migrate` | 1 |
| [#1824](https://github.com/hobnix/core/issues/1824) | the scrubbed error line of a program that was given a secret | 1 |
| [#1828](https://github.com/hobnix/core/issues/1828) | `notify.sh` hands the message to the Rust program | 3 |
| [#1436](https://github.com/hobnix/core/issues/1436) | package manager reads in the core | 10 |
| [#1435](https://github.com/hobnix/core/issues/1435) | Docker, ISO library, registry logins and presets in the core | 14 |
| [#1434](https://github.com/hobnix/core/issues/1434) | apps, containers and recipes reads in the core | 8 |
| [#1126](https://github.com/hobnix/core/issues/1126) | package operations as background jobs | 3 |
| [#1267](https://github.com/hobnix/core/issues/1267) | the capacity forecast, extension live pages and `hs sys live` in the Rust program | 10 |
| [#1450](https://github.com/hobnix/core/issues/1450) | restore of service state through `hobnix state-put` | 3 |

The boxes of package secrets are in [Hardware test: 0.15.1](https://github.com/hobnix/core/issues/1918).

Older milestones have open boxes too (0.14: [#1366](https://github.com/hobnix/core/issues/1366), 0.13: [#1137](https://github.com/hobnix/core/issues/1137)
and earlier); `bash scripts/dev/hwtest.sh list` shows them all.
