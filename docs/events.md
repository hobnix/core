# Event catalogue

The names, levels and payloads of the events that scripts write to the event log. For developers; the design is in ADR 0005 (docs/adr/0005-events.md).

## The list

The one list of core kinds is `scripts/lib/event-kinds.tsv`: one line per kind with the columns `kind`, `level`, `payload keys` and `meaning`. A script may emit
only a kind that is listed there (`tests/event-log.sh` fails otherwise). Add the line in the same change that adds the `event_emit`.

## Names

- A kind is `<area>.<what>`, lower case, digits and `-` only: `storage.missing`, `job.failed`, `notify.held`. The area is the part before the first dot
  and is stored as `source`.
- The name says what happened, in the past tense or as a state (`missing`, `failed`, `held`), not what to do.
- A package (a recipe or an extension) uses the prefix `pkg.<package>.`, for example `pkg.photos.indexed`. A package declares its kinds in `package.toml` `[[events]]` (see "Package events" below); the core file lists core kinds only.
- A kind is never renamed after a release, because stored rows and the web interface refer to it. Add a new kind and stop emitting the old one.

## Level

`info` for a fact, `warn` when someone should look soon, `error` when something failed. The level in the list is the default; a caller may pass
`--level` for one exceptional row. Choose by what the owner has to do, not by how interesting the event is.

## Subject and text

- `subject` is what the event is about, one token: a disk serial, a job id, a channel, a share name. The list says what it is when it is not obvious.
- `text` is one English line with key words only. The interface translates by `kind`, so never build a sentence the interface has to parse.

## Payload

The payload is optional extra data for programs. Rules:

- A flat JSON object. Keys are lower case words with `_`; values are strings, numbers or booleans (no nested objects, no `NaN`).
- The keys of a kind are listed in the third column, separated by commas. `-` means the kind has no payload. A key that is not always present is
  written with a `?` at the end, for example `reason?`.
- Facts only, no secrets (passwords, tokens, keys) and nothing that is already in `subject`.
- Keys are only added, never removed or given a new meaning. If that is not possible, add a new kind. The row field `v` is the version of the row layout, not of a payload.
- Keep it short: a payload over 1 KB is a sign that the data belongs in a file or a job record.

## Writers

The writer in use is `scripts/state-db.py emit` (`hs event emit`, and `event_emit` in `scripts/lib/event.sh`). The Rust part of the core has a second one, `hobnix event-emit`, with the same arguments, exit codes, rows and retention (hobnix/core#1336). It exists for tests and nothing calls it. Python owns the database while both exist: the Rust writer creates and migrates nothing, so it refuses a missing file, a schema older than its own, a newer one that does not allow it (`meta.oldest_writer`), a file that is not in WAL mode, and a SQLite with the WAL-reset bug. `tests/event-writer-rust.sh` holds both writers to the same cases, `tests/event-writer-concurrent.sh` runs them at the same time. They differ in two corners: a payload nested more than 1000 levels deep is stored as NULL by the Rust writer (Python stores it, or fails and writes no row at several thousand levels), and the Rust writer refuses an argument that is not UTF-8. Not tested on hardware yet.

## Today

<!-- BEGIN generated from scripts/lib/event-kinds.tsv (python3 scripts/events-doc-gen.py write) -->

| Kind | Level | Payload keys | Meaning |
| --- | --- | --- | --- |
| `storage.new` | info | none | a disk was seen for the first time (plugged in) |
| `storage.back` | info | none | a missing disk is back |
| `storage.missing` | warn | none | a known disk is not there any more |
| `storage.worse` | warn | none | SMART values of a disk grew within the watch window |
| `storage.forgotten` | info | none | a missing disk was removed from the inventory on purpose |
| `storage.baseline` | info | none | first reading of the daily SMART check for a disk |
| `storage.smart-reset` | info | none | the SMART baseline of a disk was taken again |
| `storage.smart-watch` | info | none | the daily SMART check rates a disk as watch |
| `storage.smart-failing` | info | none | the daily SMART check rates a disk as failing |
| `storage.smart-healthy` | info | none | the daily SMART check rates a disk as healthy again |
| `job.queued` | info | none | a job was accepted and waits |
| `job.running` | info | `key` | a job started |
| `job.ok` | info | `key` | a job finished successfully |
| `job.failed` | error | `exit`, `key`, `code` | a job failed |
| `job.skipped` | info | none | a job found the same work already running and ended without doing it |
| `job.cancelled` | info | none | a job was stopped on purpose |
| `job.interrupted` | warn | none | a job was running when the server restarted |
| `job.waiting` | info | `key`, `kind` | a job waits for an answer to a question (subject: the job id; the payload names the question key and kind, never a label or a value) |
| `job.resumed` | info | none | a waiting job got its answer and runs again |
| `notify.sent` | info | none | a push message was delivered to a channel (subject: the channel) |
| `notify.held` | info | none | a push message was held back (quiet hours) |
| `notify.failed` | warn | none | a push message could not be delivered |
| `disk.plugged` | info | none | a disk was plugged in (udev; subject: the kernel name) |
| `disk.removed` | warn | none | a disk was taken out (udev; subject: the kernel name) |
| `disk.other` | info | none | an old disk-events line with a label that is not known (import only) |
| `storage.pool-fault` | warn | none | a ZFS pool or one of its devices has a fault (ZED zedlet; subject: the pool; level error when a device is faulted or unavailable) |
| `storage.incident-replace` | info | none | a guided replace of a failed disk was started from the incident workflow (subject: the pool) |
| `storage.incident-pause` | info | none | an app was paused because of a storage incident (subject: the instance) |
| `storage.incident-resume` | info | none | an app paused for a storage incident was resumed (subject: the instance) |
| `live.collector-failed` | warn | none | a live-state read failed; the last good data stays served as stale (subject: the topic; once per change into error) |
| `live.collector-recovered` | info | none | a live-state read works again after a failure (subject: the topic) |
| `audit.ok` | info | `actor`, `exit` | a command that changes the system finished with exit 0 (hs dispatcher; subject: the words typed, never the arguments after them) |
| `audit.failed` | warn | `actor`, `exit` | a command that changes the system failed (hs dispatcher; subject: the words typed, never the arguments after them) |
| `ct.created` | info | `instance`, `project`, `action` | an Incus container or VM was created (Incus lifecycle watcher in hs-live; subject: the instance) |
| `ct.started` | info | `instance`, `project`, `action` | an Incus container or VM started (subject: the instance) |
| `ct.stopped` | info | `instance`, `project`, `action` | an Incus container or VM stopped, also when nobody asked for it (subject: the instance) |
| `ct.deleted` | info | `instance`, `project`, `action` | an Incus container or VM was deleted (subject: the instance) |
| `backup.ok` | info | none | a backup run, or one part of it, finished without errors (subject: backup for the whole run; shares, host or ct:<name> for a part) |
| `backup.failed` | error | none | a backup run, or one part of it, finished with errors (subject: backup for the whole run; shares, host or ct:<name> for a part) |
| `backup.report` | info | `problems` | the monthly restore-drill report was sent (subject: the push category; level warn when something is overdue or failed; payload: the number of problems) |
| `update.started` | info | none | hs update began to apply a new version (subject: the host) |
| `update.stopped` | info | none | hs update fetched the new configuration and stopped before the rebuild, new options wait in machine.toml |
| `update.finished` | info | none | hs update finished (a hs rebuild on its own is a job: see job.*) |
| `update.failed` | error | `exit` | hs update stopped with an error (payload: the exit code) |
| `update.rolled-back` | warn | none | a failed update was undone, the previous generation runs again |
| `update.rollback-skipped` | warn | none | a failed update was not rolled back, the system was left as it is |
| `update.rollback-failed` | error | none | a failed update could not be rolled back |
| `index.changed` | info | none | the package index was fetched and is not the one kept before (subject: the repository) |
| `index.failed` | warn | none | the package index could not be fetched (subject: the repository, text: why); installed packages keep running |
| `health.new` | warn | none | the health check found a problem it did not know before (subject: the problem key; once per change, not per run) |
| `health.resolved` | info | none | a health problem is gone (subject: the problem key) |
| `health.acked` | info | `who`, `until` | somebody acknowledged a health problem: it is no longer sent or counted (subject: the problem key; payload: who, and until: epoch second it ends by itself or -) |
| `health.unacked` | info | `reason` | an acknowledgement ended: taken back, the problem cleared or its time ran out (subject: the problem key; payload: reason taken back, resolved or expired) |
| `ups.onbatt` | warn | none | the mains power is out, the server runs on the UPS battery (subject: ups) |
| `ups.online` | info | none | the mains power is back |
| `ups.lowbatt` | error | none | the UPS battery is almost empty |
| `ups.shutdown` | warn | none | the server shuts down because of the power failure (NUT FSD/SHUTDOWN or the battery deadline) |
| `ups.commbad` | warn | none | lost contact with the UPS |
| `ups.commok` | info | none | contact with the UPS is back |
| `ups.replbatt` | warn | none | the UPS reports that its battery should be replaced |
| `power.started` | info | none | the server started with the vault open (subject: the host) |
| `power.stopping` | info | none | the server is going down (subject: reboot or poweroff) |
| `unlock.needed` | warn | none | encrypted storage is locked and waits for hs unlock (subject: storage; once per boot) |
| `unlock.done` | info | none | encrypted storage was unlocked (subject: storage) |
| `lock.done` | info | none | the vault was closed on purpose with hs vault close, what needs its secrets waits for hs unlock (subject: storage) |
| `testlab.started` | info | `ref`, `stage` | a test-lab run started (subject: the run id) |
| `testlab.ok` | info | `ref`, `stage` | a test-lab run passed (subject: the run id) |
| `testlab.failed` | error | `ref`, `stage` | a test-lab run failed or hit an error (subject: the run id; payload: the stage that failed) |
| `testlab.skipped` | warn | `ref`, `stage` | a test-lab run could not run on this machine (no KVM, no nested virtualization or no incus; subject: the run id) |
| `ext.service-failed` | error | `package`, `code` | a service extension failed 5 times in 10 minutes and the unit gave up (subject: the package; payload: its name and the last failure code) |
| `remote.code.made` | info | `share`, `server` | a pairing code for a remote share was made (subject: the share; never the code) |
| `remote.claimed` | info | `server`, `share`, `fingerprint`, `host` | a server used a code and got (or gave) a remote share (subject: the server; never the code or the password; fingerprint on the giving side, host (the address the share is mounted from) when a share was pushed to this server) |
| `remote.claim.refused` | warn | `why` | a pairing request was refused: unknown, used or expired code, rate limit, bad request (subject: the source address or the server) |
| `remote.codes.burned` | warn | none | 20 wrong pairing requests in 10 minutes ended every open code |

<!-- END generated -->

## Package events (when installed)

A package (recipe or extension) may declare the events it provides in `package.toml`. The kind is written without the prefix: `kind = "failed"`
of the package `sabnzbd` is the event `pkg.sabnzbd.failed`.

`hs event kinds` lists the core kinds and the kinds of the installed packages (`--package NAME` for one package). Not tested on hardware yet.

```toml
[[events]]
kind    = "failed"                 # required; ^[a-z0-9][a-z0-9-]{0,39}$ (no dots); full kind pkg.<name>.failed
level   = "warn"                   # required; info | warn | error
label   = "Download failed"        # required; 1..60 chars, one line, no tab, not "-"
icon    = "warning-octagon"        # optional; ^[a-z0-9-]{1,40}$ (Phosphor icon name)
meaning = "a download failed (subject: the service)"   # required; 1..200 chars, one line, no tab, not "-"
retention = "audit"               # optional (default audit); ephemeral | audit | metric (see "Retention" below)
payload = ["service", "name", "sub?"]   # optional; keys ^[a-z][a-z0-9_]{0,31}\??$, no duplicates
notify  = { category = "problem", priority = "high", title = "{name}: {label}", message = "{body}" }   # optional default rule
```

`notify`: `category` is required (alarm, lock, problem, ok, start, stop or info), `priority` is optional (min, low, default, high, urgent), `title`
and `message` are required (1..300 chars, one line; write a line break as the two characters `\n`). Unknown keys, a kind twice and a bad value
are problems: `hs pkg` refuses to install such a package, and `python3 scripts/pkg.py validate` and `repo-check` report them.

`hs pkg` writes the declaration to `/var/lib/hs/pkg-events/<package>.tsv` (11 tab-separated columns, `-` = empty; see
`scripts/lib/pkg_events.py`) and deletes it when the package is removed or a version declares no events. Four readers use it:

- the level of an event (`scripts/state-db.py`),
- the notification rules (`scripts/event-notify.py`; order: your drop-ins, the packages by name, the core file; see docs/notify-rules.md),
- the spool allowlist (a container may leave only events of packages that have a declaration),
- the catalogue below (core copy only).

If an event has no `label` or `icon` in its payload, the notification fills them in from the declaration.

### Retention

Every declared event has a `retention` class (optional in `package.toml`, default `audit`; a value that is not one of the three is refused by `python3 scripts/pkg.py validate` and `hs pkg`). Housekeeping
(`scripts/state-db.py`, after each write to the log) prunes by class, on top of the general limit (the newest 5000 rows, nothing older than
90 days; `HS_EVENT_KEEP`, `HS_EVENT_DAYS`):

| Class | Meant for | Raw rows are kept | Knob |
| --- | --- | --- | --- |
| `ephemeral` | a status flash that is only interesting now | 7 days | `HS_EVENT_EPHEMERAL_DAYS` |
| `audit` | something a person may need to look up (who did what) | the general limit | `HS_EVENT_KEEP`, `HS_EVENT_DAYS` |
| `metric` | a tick that is counted, not read | 35 days: keep a monthly rollup instead | `HS_EVENT_METRIC_DAYS` |

**Core kinds in `history.db`** (ADR 0042, only once the log is moved there with `hs history move`): the class of a core kind is stored on the row when it is
written. `scripts/lib/event-classes.tsv` lists the kinds that are not `normal`: `important` (kept without an age limit: failures, every kind of level error,
destructive actions, disk health, updates, the audit events, vault and pairing events) and `ephemeral` (7 days: a status that is only interesting now).
Every other core kind is `normal` (1 year). A package kind keeps the class its package declared. The table above is what `state.db` does today; the age
limits of `history.db` are applied by a later step. Not tested on hardware yet.

Migration rule: a declaration without the column (the transition copies in `scripts/lib/pkg-events/`, a file that an older core installed) is
still read, and its rows count as `audit`: they follow the general limit exactly as before, so nothing is pruned earlier than it was. An
unknown class in an installed file drops that row, like any other bad column. Recipes should name the class; an event without one in `package.toml` is written as `audit`.
Not tested on hardware yet.

Transition: the events of the media helper (`pkg.sabnzbd.*`, `pkg.maintainerr.*`) are kept as a copy in the same format in
`scripts/lib/pkg-events/` until hobnix/recipes declares them. An installed file of the same package replaces the copy completely.

**Deprecated:** the recipes `sabnzbd` (1.1.0) and `maintainerr` (1.2.0) now declare these events in their own `package.toml`. The core copy stays for
one release so that an older install keeps its notifications, then `scripts/lib/pkg-events/` is deleted and the table below comes from the installed
packages only. Add no new `pkg.` kind for a media event here; declare it in the recipe.

The table is generated from that folder:

<!-- BEGIN package events generated from scripts/lib/pkg-events (python3 scripts/events-doc-gen.py write) -->

| Kind | Level | Payload keys | Meaning | Push message | Retention |
| --- | --- | --- | --- | --- | --- |
| `pkg.maintainerr.planned` | info | `service`, `name`, `label`, `icon`, `title`, `sub?`, `body`, `fields?`, `footer?`, `poster_url?` | a lower version of a film was found and is announced (media helper; subject: the service) | info, default | audit |
| `pkg.maintainerr.deleted` | info | `service`, `name`, `label`, `icon`, `title`, `sub?`, `body`, `fields?`, `footer?`, `poster_url?` | a lower version of a film was deleted (media helper; subject: the service) | info, default | audit |
| `pkg.maintainerr.test` | info | `service`, `name`, `label`, `icon`, `title`, `sub?`, `body`, `fields?`, `footer?`, `poster_url?` | the test message of Maintainerr (Script) (media helper; subject: the service) | info, low | audit |
| `pkg.sabnzbd.added` | info | `service`, `name`, `label`, `icon`, `title`, `sub?`, `body`, `fields?`, `footer?`, `poster_url?` | a download was queued (media helper; subject: the service) | info, low | audit |
| `pkg.sabnzbd.unpacking` | info | `service`, `name`, `label`, `icon`, `title`, `sub?`, `body`, `fields?`, `footer?`, `poster_url?` | a download is being unpacked (media helper; subject: the service) | info, min | audit |
| `pkg.sabnzbd.finished` | info | `service`, `name`, `label`, `icon`, `title`, `sub?`, `body`, `fields?`, `footer?`, `poster_url?` | a download finished (media helper; subject: the service) | ok, default | audit |
| `pkg.sabnzbd.failed` | warn | `service`, `name`, `label`, `icon`, `title`, `sub?`, `body`, `fields?`, `footer?`, `poster_url?` | a download failed (media helper; subject: the service) | problem, high | audit |
| `pkg.sabnzbd.queue-done` | info | `service`, `name`, `label`, `icon`, `title`, `sub?`, `body`, `fields?`, `footer?`, `poster_url?` | the download queue is empty (media helper; subject: the service) | info, low | audit |
| `pkg.sabnzbd.disk-full` | error | `service`, `name`, `label`, `icon`, `title`, `sub?`, `body`, `fields?`, `footer?`, `poster_url?` | SABnzbd reports a full disk (media helper; subject: the service) | alarm, urgent | audit |
| `pkg.sabnzbd.error` | warn | `service`, `name`, `label`, `icon`, `title`, `sub?`, `body`, `fields?`, `footer?`, `poster_url?` | SABnzbd reports an error (media helper; subject: the service) | problem, high | audit |
| `pkg.sabnzbd.warning` | info | `service`, `name`, `label`, `icon`, `title`, `sub?`, `body`, `fields?`, `footer?`, `poster_url?` | SABnzbd reports a warning (media helper; subject: the service) | problem, default | audit |
| `pkg.sabnzbd.test` | info | `service`, `name`, `label`, `icon`, `title`, `sub?`, `body`, `fields?`, `footer?`, `poster_url?` | the test message of SABnzbd (media helper; subject: the service) | info, low | audit |

<!-- END generated -->

Not tested on hardware yet.
