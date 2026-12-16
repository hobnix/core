# Hobnix 0.15.0-beta.1 release notes

First beta of "0.15 Core and Jobs", built from the entries of `docs/changelog/` that are new since `v0.14.1` and from the pull requests merged into
`develop` up to 2026-12-16. Beta tag: `v0.15.0-beta.1`. This is not the release 0.15.0; more betas and the release follow.

## Read this first

**Nothing of 0.15 has been run on a real server.** Not the daemon, not the job system, not the history database, not the new web service and not
the Rust command front. The tests ran in CI and on development machines (and a test lab for some parts), not on hardware. The tracker issue
[Hardware test: 0.15](https://github.com/hobnix/core/issues/1397) has 210 open boxes (64 for the test lab, 146 for a real server) and **none is
ticked**. An unticked box is postponed, not a blocker: it moves on with the next release. The list is at the end of these notes.

What is different on a server that takes this beta:

- A new service, `hobnixd`, runs from the start. It does the work of three old units (see below). The old units are the way back.
- The web port is served by a new service, `hobnix-web`, that runs without root. It passes everything on to the old web backend unless you switch
  routes on.
- Starting and stopping an instance, and the lock a change takes on an instance, run in the Rust core.
- Several reads of the pages (`hs sys ...`) and one first write are answered by the Rust core; the shell script of each stays as the way back.
- Everything else, and everything that is off by default, works as in 0.14.1.

A server on the `stable` update channel does not get this beta. Switch with `hs config set updateChannel beta` only on a server you can lose.
**Not tested on hardware yet.**

## What the beta carries

### The daemon `hobnixd`

- **`hobnixd` starts with the server** as a systemd service. Nothing depends on it: commands, the web interface and jobs
  work while it is stopped, and restarting it never stops a running job. systemd's watchdog restarts it when it stops answering.
- **Job monitor.** It follows the units of the running jobs. A job whose unit died without saying how it ended shows as interrupted within about a
  minute, with the exit status systemd knows, and the `job.interrupted` event goes out. The daemon also corrects such jobs when it starts.
- **Unit watcher.** It follows the units on the system bus and tells the web interface when a unit it shows stops, starts or fails. The old service
  `hs-unit-watch` is off while the daemon does it.
- **Event notifier.** It sends the push messages the event log asks for and takes in the events the media helpers leave in the share `media`. The
  timer `hs-event-notify` stays and does the same work while the daemon is stopped, so alerts still arrive.
- **Live collector.** It runs the reads of every page on their intervals, keeps the changed answers in the state database, follows the events of
  Docker and Incus and writes the numbers `hs live load` shows. The unit `hs-live` no longer runs. While the daemon is stopped nothing collects and
  the pages read directly.
- **The way back.** The three flags are on by default. Each is a setting in `machine.toml`; set one to `false` and run `hs rebuild` to go back to
  the old unit for that job: `daemonUnitWatch`, `daemonEventNotify`, `daemonLiveCollect`.

### The job system in the core

- **App start and stop run as core jobs**, with a job record, events (`job.*`, so the event log and the pages update live) and a refresh of the
  instance pages only. A Start in the web runs once even when it is sent twice. Stopping a job shows it as running with the stop request until it has
  stopped. A full or damaged system disk stops normal changes; repair actions still run.
- **Every change of a container or VM by Hobnix takes the lock of that instance** (backup restore and drill, `hs ct`, the web interface, `hs mac`,
  mounting, renaming and deleting shares, Docker and remote share commands, automatic app updates, app install and removal, `hs unlock`, the storage
  incident pause). A command that finds the instance held is refused at once and names the holder. `hs update`, `hs rebuild` and `hs rollback`
  refuse while an instance is being changed, and updates wait for a pool change, parity sync or scrub. A server update no longer restarts a running
  container drill or health check.
- Scheduled jobs say that a timer started them. There are time limits for pairing, vault questions and job starts.
- A new job can no longer replace the record of another job that got the same id.

### `history.db`: job records and the event log

- New command `hs history` (`status`, `move`, `back`, `restore`). `move` copies the events and the finished job records into the new file
  `history.db` and removes nothing. `restore` puts a saved copy back as the live database after you type its name.
- New settings `historyDetailDays` (default 365) and `historyMaxGB` (default 2) and a daily housekeeping. Important events, daily totals, failed jobs
  and jobs that run are never removed.
- The final write of a job also writes its row and its day total to `history.db`. With `historyStore` set to `history`, the file of an ended job is
  renamed to `.json.moved`, and `hs history back` writes the files again after `historyStore` is back to `state`.
- **`historyStore` stays `state` in this beta.** The event log and the job files are written as before, and the housekeeping does nothing. Leave the
  setting alone: moving to `history` is something to try on a server you can lose.
- The backup saves the state and history databases as whole copies.

### The Rust command front, opt-in

- With `HS_FRONT=rust` set, `hs` asks the program `hobnix` which command a typed line is and runs that plan, with the same output and exit code as
  before. Without the variable, or without the `hobnix` program, nothing changes. Commands that are not ported, and the installer, first run,
  unlock, vault, update, rebuild, rollback and recovery commands (`scripts/lib/front-stays-bash.txt`), never go through Rust.

### Ported to the core (the shell script stays as the way back)

- `hs sys ssh-key list` (the SSH keys page).
- `hs sys logs units` and `hs sys logs show` (the logs page). `hs sys logs follow` stays in the script.
- `hs sys rebuild pending` (the "rebuild pending" banner), including nested settings in the order of the file.
- `hs sys parts list` and `hs sys parts pending` (the optional parts).
- `hs sys config list` (every option of `machine.toml.example` with its value).
- `hs sys system updates` (how many commits the checkout is behind; it uses a read-only `git` adapter, ADR 0047) and `hs sys release show` (the
  update channel and what the next update does).
- `hs sys changes list` (the changelog as data).
- API tokens are written by the Rust program.

Each one gives the same output and exit codes as the script; a test runs both side by side. The script runs when the program is missing.

**The first write in the core.** `hs sys setup plan|start wizard-done` (closing the first-run wizard) runs in the core as an *inline change*: a quick
change of a file of settings that runs in the process of its caller, with the same plan, the same locks and the same re-reading of the facts as a
job, but with no job record and no unit. It takes a lock of its own (`first-run`, waits up to 10 seconds for a holder). The shell script stays as the
way back. An inline change writes no history record yet, so `hs history` does not show it. This is the exception to "a change always runs as a job"
that ADR 0046 (accepted 2026-12-15) allows for writes of the configuration. The bash writers of `machine.toml` and `first-run.json` do not take that
lock yet, so a bash writer and the core can still overlap.

### `hobnix-web`: the web port without root

- **The web port is now served by `hobnix-web`** (`hobnixd web`), a service with its own user that cannot read `/var/lib/hs`, `/etc/hs` or
  `/etc/nixos`. By default it serves the frontend files, the theme and the icon and passes every other request to the old web backend `hs-web`,
  which listens only on a local socket. Address, port and firewall stay as they were (IPv4 only); signed-in browsers stay signed in.
  `journalctl -u hobnix-web` shows it.
- **Routes you can switch on, all off by default:** `hs config set webRustRoutes skeleton,signin,reads,changes,events,streams` takes sign-in and
  sessions, the pages' reads (`GET /api/sys/...`), plans and starts of changes (`POST /api/plan`, `/api/start`), the live-update connection
  (`GET /api/events` and its posts) and the live streams away from `hs-web`. The groups go in this order, each needs the ones before it. The answers, texts and error codes are those of `hs-web`. `hs config set webRustRoutes none`
  goes back; the web interface restarts within seconds. Requests with an API token still go to `hs-web`.
- **The `streams` group** holds the lines of a running job, the logs of the system, an instance or an app, the counters of the network map, and
  the browser terminal (a ticket, then a WebSocket). `hobnixd` decides who may open one, how many and what runs. The terminal's pseudo-terminal is made
  by the daemon with the new dependency `rustix` (safe bindings, only in `hobnixd`; the shell itself is started by the core). The graphical console
  of a virtual machine is not in the group and stays with `hs-web`.
- **Routes written but not live:** a group `rest` (the settings layout, the "What's new" revision seen, `POST /api/unlock`, the pairing door of
  remote shares, `GET /api/board` and `GET /api/poster/<file>`) is written route by route, but the group is not built, so `webRustRoutes` does not
  accept it and nothing changes for a server. `hs-web` keeps answering them.
- Without `hobnixd`, the sign-in page still loads with the default colour and `/api/hello` answers 503 with the code `daemon.away`.

### Fixes

- An event with a number too large to store is written instead of lost.
- Remote shares: a name with an umlaut is refused at once, and a pushed share from a server without an SSH host key no longer reports "name taken".
- Adopting a disk with a spare no longer writes to the old disks after a skipped parity sync.
- A failed automatic app update no longer says the app was put back when it was not, and one that hangs or is cut off is handled safely. An
  automatic update of an app with several instances protects all of them.
- Turning Docker off deletes nothing when its backup cannot run. A failed storage incident resume keeps a still paused app on the list.
- Disk detach, recovery, parity folder changes and pool changes on the SnapRAID layout no longer leave the storage lock taken.
- Volumes attached to an instance are in the nightly backup, and a volume of the backup can be restored into a new volume
  (`hs backup`, [#1408](https://github.com/hobnix/core/issues/1408)).
- A failed quick job stays quiet while you have the web page open.
- The test lab's browser check starts again.
- The guide of a capability package is listed under Extensions, not Apps.

### For authors of packages

- `hs pkg new` has a template for an extension written in Rust and one for a service written in Rust (`--protocol rust-service`). The SDK has test
  harnesses for commands (`hobnix-pkg-test`) and for services, and a package repository gets CI for Rust extensions.
- **Breaking:** the old Rust SDK crate `hobnix-ext-sdk` is removed. Use `hobnix-pkg`, `hobnix-pkg-command` and `hobnix-pkg-service`.

## What is not in this beta

- **Nothing moved to `history.db` as the live store.** `historyStore` is `state`; nothing switches it on its own.
- **The web routes are off.** `webRustRoutes` is empty. The groups `skeleton`, `signin`, `reads`, `changes`, `events` and `streams` can be switched on
  one by one; the group `rest` (unlock, pairing, the board, posters, settings layout, "What's new" revision) and the virtual machine console are not
  built and stay with `hs-web`. A request with an API token stays with `hs-web` too. The Python versions of everything stay until the hardware
  boxes of #1432 and #1433 are ticked (ADR 0035 item 10).
- **The Rust front is opt-in** (`HS_FRONT=rust`); `hs` is the shell dispatcher as before. Many commands stay in shell, and the commands named above
  never go through Rust.
- **Not ported yet** (P7): the other reads and writes of configuration, setup and parts (only `setup wizard-done` is a write), release actions,
  system changes, users, groups, the domain controller and every other write. `hs sys logs follow` stays in the script. Most commands still run in
  shell.
- **Storage is design only.** ADR 0048 (storage domain model and the core/addon line) was accepted by the owner on 2026-12-16. The only code near it is a test that records how `bulk-sync.sh` behaves today, before any port. ADR 0049 (addon contracts and the operation journal), 0050 (datasets, placement, what an app
  asks of storage) and 0051 (federation and authorization) are **proposed** and not decided. No storage code of that plan is in the beta.
- ADR 0044 (health and notifications) and 0045 (package operations) are proposals. ADR 0046 (configuration in the core) and 0047 (git reads in the
  core) were accepted on 2026-12-15; the beta carries their reads and one write, not the whole of them.
- Old code and old rows are not removed (ADR 0035 item 10): the shell scripts, `hs-live`, `hs-unit-watch` and `hs-event-notify` stay as the way back
  until the hardware boxes that name them are ticked.
- No speed numbers. The measurement of `hs sys ct list` in Rust against the script is a hardware box.
- The marketplace, packages and web pages of 0.14 did not change.

## Upgrade notes

- Look first with `hs update --preview`. **Not tested on hardware yet.**
- To go back to the old units for a part: `daemonUnitWatch = false`, `daemonEventNotify = false` or `daemonLiveCollect = false` in `machine.toml`,
  then `hs rebuild`. To go back to the old web path for the routes: `hs config set webRustRoutes none`.
- A rollback to 0.14.1 keeps events and live updates working: the state database stores which releases may still write it
  (`oldest_writer`, 0.14.1). A rollback to 0.14.0 or older does not read it.
- Authors of Rust extensions: move the pin from `hobnix-ext-sdk` to the new crates (see the 0.14 notes).

## Hardware boxes, all unticked

Source: `bash scripts/dev/hwtest.sh list` on 2026-12-16, tracker [#1397](https://github.com/hobnix/core/issues/1397). 210 open boxes in 26 issues;
64 are for the test lab (`[lab]`), 146 for a real server. Most boxes of the tracker read "[metal]" or "[lab]" at the start; the steps are in the
issue.

| Issue | Subject | Open boxes |
| --- | --- | --- |
| [#1337](https://github.com/hobnix/core/issues/1337) | rest of the migration map (`hs-nss-warm` over a week on a domain server) | 1 |
| [#1352](https://github.com/hobnix/core/issues/1352) | `state.db` `oldest_writer`; rollback keeps events and live updates | 3 |
| [#1393](https://github.com/hobnix/core/issues/1393) | `hs event emit` with a payload number too large | 1 |
| [#1336](https://github.com/hobnix/core/issues/1336) | events from the Python and the Rust writer side by side; update and rollback | 2 |
| [#1447](https://github.com/hobnix/core/issues/1447) | background job shows in `hs job running`; remote pairing by code | 2 |
| [#1462](https://github.com/hobnix/core/issues/1462) | job records with the same id; no `.new.tmp` files | 2 |
| [#1464](https://github.com/hobnix/core/issues/1464) | remote share name with an umlaut is refused | 1 |
| [#1465](https://github.com/hobnix/core/issues/1465) | remote share push with a `-` host key | 1 |
| [#1338](https://github.com/hobnix/core/issues/1338) | operation model: secrets plan, header backup job, remote claim, jobs after a reboot, `hs sys ct list` against the script | 7 |
| [#1347](https://github.com/hobnix/core/issues/1347) | SQLite 3.51.3 or later after the nixpkgs pin | 1 |
| [#1476](https://github.com/hobnix/core/issues/1476) | automatic update says "put back" only when the app answers | 1 |
| [#1339](https://github.com/hobnix/core/issues/1339) | the job system: locks, unlock, rebuild, auto-update, incident pause, shares, MACs, install, test lab | 66 |
| [#1479](https://github.com/hobnix/core/issues/1479) | adopt a disk with a spare after a skipped sync | 7 |
| [#1342](https://github.com/hobnix/core/issues/1342) | app start and stop end to end | 5 |
| [#1565](https://github.com/hobnix/core/issues/1565) | core jobs send `job.*` events | 4 |
| [#1341](https://github.com/hobnix/core/issues/1341) | `hobnixd` skeleton, job monitor, unit watcher, event notifier, live collector | 22 |
| [#1429](https://github.com/hobnix/core/issues/1429) | `hobnix-web` skeleton and privilege split | 20 |
| [#1430](https://github.com/hobnix/core/issues/1430) | `hobnix-web` sign-in, sessions, roles, API tokens | 11 |
| [#1431](https://github.com/hobnix/core/issues/1431) | `hobnix-web` reads, plan and start, events and live updates | 6 |
| [#1428](https://github.com/hobnix/core/issues/1428) | the Rust CLI front (`HS_FRONT=rust`) | 11 |
| [#1340](https://github.com/hobnix/core/issues/1340) | `history.db` retention, totals, moved files, backup | 7 |
| [#1408](https://github.com/hobnix/core/issues/1408) | volumes attached to an instance in the backup; restore into a new volume | 4 |
| [#1437](https://github.com/hobnix/core/issues/1437) | `hs sys ssh-key list` | 1 |
| [#1441](https://github.com/hobnix/core/issues/1441) | the ports of P7: `logs`, `rebuild pending`, `parts`, `config list`, `system updates`, `release show`, `changes list`, `setup wizard-done` | 13 |
| [#1432](https://github.com/hobnix/core/issues/1432) | `hobnix-web` streams, browser terminal | 6 |
| [#1433](https://github.com/hobnix/core/issues/1433) | `hobnix-web` remaining routes (`rest` group) | 5 |

Older milestones have open boxes too (0.14: [#1366](https://github.com/hobnix/core/issues/1366), 0.13: [#1137](https://github.com/hobnix/core/issues/1137)
and earlier); `bash scripts/dev/hwtest.sh list` shows them all.
