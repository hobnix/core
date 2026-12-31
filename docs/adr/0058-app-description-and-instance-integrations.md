# 0058: An app describes itself in `[app]`, the core keeps one description per instance, and integrations are listed per instance

Status: Accepted (2026-12-31) by the owner, with the recommended answer to each open decision (1 to 6). The values that need the prototype (#1410) are
filled in after it has run.
Issue: hobnix/core#1412. Related: ADR 0008 (packages), 0031 (binary extensions), 0033 (live state, P-d), 0036 (operations), 0056 (recipe
runner), 0057 (package secrets); docs/PLAN-game-servers.md (5.5, 5.10; M1 to M4 and C16 are its IDs); docs/PLAN-app-lifecycle.md (Q4, Q7).
Follows: #1417 (build), #918 (ports), #1517 (integration model), #1518 (data contract).

Nothing of this record is built. Not tested on hardware yet.

## Context

What is true today, read on the `0.16` branch (commit ce3cac98, 2026-12-31); nothing was run:

- `[app]` in `package.toml` is validated by `scripts/lib/pkg_app.py`. An unknown key is an error. No key describes a service unit, data on a volume or
  a log. `[app.uses] ports` is a list of numbers without protocol or purpose.
- What the planned `[app]` keys do today:

| Key | Acted on | By |
| --- | --- | --- |
| `instances` | yes, in the Apps install flow only | `apps-change.sh` refuses a second instance of a `one` package; `hs recipe <name> --name` does not check |
| `autostart` | no | validated only |
| `health.check`, `port`, `path`, `timeout` | yes | `app_health.py`, `ops/apps/health.rs` |
| `backup.mode = "paths"`, `paths` | yes | the recipe run seeds the backup rules (`_lib.sh`) |
| `backup.mode = "instance"` or `"none"` | no | validated only |
| `backup.dump` | no | the dump that runs is the one `run.sh` declares with `backup_with_dump` |
| `routes` | partly | a public admin route is refused at install, `pkg show` lists them, the version check takes a port from them; no route is made from them |
| `update.default` | yes | `app_version.py` |
| `update.kind` | no | validated only |
| `version.*` | yes | `app_version.py` |
| `remove.keeps`, `data` | yes | `apps-remove.sh` |
| `uses.ram_mb`, `disk_gb`, `gpu` | yes | `hs sys pkg fit`, `pkg show` |
| `uses.ports` | shown only | `pkg show` |

- `[integrations.<name>]` gives one row per package and integration (`pkg_integrations.py`, `ops/pkg/integrations.rs`). `{host}` and `{port}` come
  from `services.d/<package>.toml`, and `key_file` is one path per package. A second instance of a recipe is not listed.
- A package secret belongs to a package, not to an instance (ADR 0057 S2).
- The record `/var/lib/hs/apps/<instance>.toml` lists what a run created, and nothing about what the app is (`scripts/lib/created.sh`).

The first game server needs several instances of one recipe, and operations (stop, logs, backup, restore) that work while the recipe is not running
and the manager extension is off.

## Decision

### The description

1. **AD1. `[app]` holds what the core acts on.** Three tables are added: `[[app.service]]`, `[[app.data]]` and `[app.log]`. An unknown key is an error,
   as today.
2. **AD2. Services and stop.** `[[app.service]]`: `unit` (a systemd unit inside the instance) and `stop_timeout` in seconds (1 to 600, required). The
   core stops the units and waits this long. A unit that does not stop in time is reported as a forced stop, never as a clean one. How the program is
   told to save (the signal) is part of the unit the recipe writes, not of the description.
3. **AD3. Data sets.** `[[app.data]]`: `name`; `volume` (a purpose name; the core names the volume of an instance); `path` (absolute, inside the
   instance); `world`, `settings` and `secrets` (lists of relative file patterns, without `..`, not overlapping); `consistent` = `stopped` (default),
   `snapshot` or `dump`. `stopped` means: a clean copy exists only while the services are stopped. A recipe says `snapshot` only when a restore of a
   snapshot taken while running was tested. `dump` names a command that runs inside the instance before the copy.
4. **AD4. Data sets and `[app.backup]`.** `[app.backup]` stays about the instance's own disk, data sets are about volumes. A path that is in both is
   refused by `hs pkg validate`.
5. **AD5. Log source.** `[app.log]`: exactly one of `unit` (a unit of AD2, read from the journal inside the instance) or `file` (`data` name and a
   relative path). Reading is bounded and needs the app manager role (PLAN-game-servers C8).
6. **AD6. Ports.** `[[ports]]` (#918) is the one place for ports: name, protocol, default number, purpose, required, whether the number may differ per
   instance. Everything else refers to a port by its name. `[app.uses] ports` is derived from it, and a manifest with `[[ports]]` may not also write it.
7. **AD7. Each fact once.** Units, paths, ports and the log source are written in `[app]` or `[[ports]]` only. `hs pkg validate` refuses a reference to
   a name that is not there.

### One description per instance

8. **AD8. The core writes a record per instance** at install and at update, from the manifest of the installed version:
   `/var/lib/hs/apps-instances/<instance>.toml` (root, mode 0644, no secrets). It holds package, version, the tables of AD2, AD3, AD5 and AD6, and the
   port numbers given out. Only the core writes it. Operations read the record, never the manifest, so they work when the recipe is not running, the
   package index is unreachable or the manager is off.
9. **AD9. Removal.** Removing an instance removes its record after its volumes are handled. A kept volume (PLAN-game-servers decision 14) keeps a copy of
   the data sets, so a new instance can take it over.
10. **AD10. Apps installed before this** have no record. For them nothing changes: one instance, named like the package.

### Integrations

11. **AD11. Listed per instance.** An integration of a recipe has one row per instance that has a record, or one row under the package name as today.
    `{host}` is the address of that instance, `{port}` the port the block names, or the service record's port as today. No service record is needed for
    `{host}`: a game server has no web page.
12. **AD12. The `sys` row only grows.** `sys pkg integrations` gets an 8th column, `instance` (`-` for an extension or a capability). The first seven
    keep their shape. The JSON listing that a service extension gets only gains a field.
13. **AD13. Keys and credentials.** A `key_file` of a package with `instances = "many"` contains `{instance}` below the package's own folder, and is
    checked by the same rule as today after filling. The credential name of a service stays `integration-<integration>-<instance>`, which for the
    default instance is the name used today.
14. **AD14. `[integrations.gameserver]`** holds only what the manager needs to find a server and its game-specific features: `console` (`none` for
    now), `players` (`none`, `a2s` or `log`) and `query_port` (a port name). No unit, path, port number or secret.

### Secrets per instance

15. **AD15. A `[[secret]]` may say `per = "instance"`** (amends ADR 0057 S1 and S2): stored at
    `/var/lib/hs/pkg-secrets/<package>/@<instance>/<name>`, set with `hs pkg secret set <package> <name> --instance <instance>`, handed over only to code
    that runs for that instance, removed with the instance. The other rules of ADR 0057 hold.

### Live state

16. **AD16. Direction only.** The core collects what an integration publishes and keeps the current value per `instance:<name>`; consumers read it
    there and do not poll the app themselves. In line with ADR 0033 P-d the value enters through a reader that the core calls when it is told to "read
    again"; a signal never carries the value. #1518 decides the data contract and may change the way in only with a new, written rule. Nothing of this
    is built with #1417.

### `instances = "many"`

17. **AD17.** For a `many` package every rule above is per instance: record, port numbers, secrets, integration rows. The naming rule of
    PLAN-app-lifecycle Q7 stays. The check for `one` applies to every way of making an instance, `hs recipe --name` included.

### Versions

18. **AD18.** The new keys raise the package API level. A package without them behaves as today. A package that uses them sets `requires_core`.

## Consequences

- One description serves stop, logs, backup, restore, ingress and the manager; no code per game in the core or the extension.
- Easier: a second server of a game is a second record, not a special case.
- Harder: the manifest and the record can differ between an update of the package and the next update of the instance. The record counts.
- Harder: a consumer of integration rows must expect several rows for one package and select by instance.
- The record is new state that a backup and a restore must carry; `/var/lib/hs` is in the host files of the backup already.
- #1417 builds AD1 to AD13, AD15, AD17 and AD18. #918 builds AD6. AD16 goes to #1518.

## Open points

Decided by the owner on 2026-12-31:

| # | Question | Decided | Not chosen |
| --- | --- | --- | --- |
| 1 | Where the per-instance record lives (AD8) | a file per instance, written only by the core | a table in the state database |
| 2 | Data sets and `[app.backup]` (AD4) | two things: instance disk and volumes | fold `[app.backup]` into data sets now |
| 3 | Secrets per instance (AD15) | extend package secrets (ADR 0057) | each recipe keeps its own secret files on the volume |
| 4 | How integration values enter live state (AD16) | a reader the core calls, P-d unchanged | pushed values, as a new rule in #1518 |
| 5 | The planned keys that nothing reads (`autostart`, `update.kind`, `backup.dump`, `instance`/`none` mode) | keep them, build or drop each in its own issue | remove them from the manifest format now |
| 6 | Accept before the prototype | accept the shape now, fix the values after #1410 | wait for #1410 |

Waiting for the prototype (#1410), not decided here: the stop timeout of Enshrouded and how a save is seen (point 3), whether its world may be
copied while it runs (point 4), its ports (point 6), how players are counted (point 7), whether it has a console (point 8) and which file holds the
server password (point 9). `#1412` says the record needs these answers; the tables above are written so that they are values, not new keys.

Not in this record: the integration package model (#1517), the data contract (#1518), ingress reach and providers (#918, #1419).
