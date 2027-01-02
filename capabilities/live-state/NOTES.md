# live-state

The collector `hs-live` (scripts/live-collect.py). It runs `hs sys <topic>` on an interval and keeps the raw text in the state database
(`/var/lib/hs/state.db`, table `live`); the web interface serves topic reads from there and pushes changes to the browser (`/api/events`).
No Redis, no socket, no group, no setting, no mode (ADR 0026, docs/adr/0026-live-state-one-mode-one-store.md; since #563 in 0.10). The capability is
on whenever `webUi` is on for a homeserver (configuration.nix); it has no option. An old `liveState` key in machine.toml is ignored: `hs config check`
says `note: liveState: no longer used ...` for one release. Not tested on hardware yet.
Design: docs/PLAN-web-cache.md (its Redis parts are superseded by the ADR).

Rules:
- **One writer:** only `hs-live` writes the tables `live` and `heartbeat`. The web only reads; a refresh is a counter (below).
- **A document only on change:** a run whose output differs from the stored one writes the row (`gen` + 1, `updated` = now) and counts `live:<topic>` up in the
  table `topics`, in one transaction; an identical run writes nothing. Freshness is one `heartbeat` row (name `hs-live`) written every `HS_LIVE_BEAT` seconds (5):
  the web says `down` when it is older than max(15, 3 x every) and `up` when it is fresh again, and a document counts as checked at the last beat.
- **Refresh:** `live_refresh <topic>|@<group>|--all` (scripts/lib/live.sh, `hs sys live refresh`, a web start) counts the topics up in `topics`
  (`state-db.py topic-bump`). The collector looks at the counters every `HS_LIVE_WATCH` seconds (1) and reads a topic of its own again when its counter moved;
  `live:` and `reads:` counters are never a request. The first look is the baseline.
- **No 503 "state service down":** a read without a topic, a topic whose capability is off, `?fresh=1` (runs the command), a state database that cannot be read
  and a topic with no row while no collector runs are the direct read (stale-while-revalidate cache); a collector that runs and has no row yet: 503
  "refreshing" (retry after 2 s).
- **Names:** topics in scripts/lib/live-topics.tsv; the row of a topic is `live(topic, payload, updated, ms, rc, gen, err, ts_err, ttl, src)`, in the
  code a document is `{out, rc, gen, ts, err, ts_err, ttl, src}` (scripts/live_state.py `db_read`).
- **The `live` topic:** `hs sys live status` is collected every 5 seconds as topic `live`, so its own row describes the previous collection by design.
- **The 27 slow reads** of scripts/lib/collected-reads.tsv are topics (`reads_intervals`: a topic is read at least as often as that file says). The old table
  `reads` and `hs sys state reads` stay for now; nothing writes the table (`reads-collect.sh` and its timer are gone).
- **SQLite:** the connection of the collector has `busy_timeout`; all topic threads share one connection under one lock. The write load of 73 topics is
  measured with `hs live measure` (docs/operations.md); the first real measurement is on the 0.10 beta (#566).

Topics (65, including `status` and `live`): see `scripts/lib/live-topics.tsv`. Storage fixed reads now have their own topics, including
six fixed-pool topics (`pool-info-bulk`, `pool-info-fast`, `pool-members-bulk`, `pool-members-fast`, `pool-state-bulk`,
`pool-state-fast`) whose words contain the literal pool name. The web resolves those per request from the validated
`pool=bulk|fast` query; any other pool argument stays a direct read. Lock mode is `skip` for mounted-pool/Samba reads
(`pool-info-*`, `pool-members-*`, `shares-overview`, `shares-deleted`, `shares-principals`) and `run` for the rest, so
lock-aware pages keep their defined locked state. 

Refresh base (built, not run on hardware):
- **Columns 5 and 6 of live-topics.tsv:** `cap` (the capability that must be on, `-` = always; a topic whose cap is off is not run, has no document and
  is skipped by `hs sys live check`; `live_state.cap_on`, cached 60 s) and `groups` (comma list of change areas, `-` = none).
  `ls.topics()` still returns 4-tuples; `ls.topic_info()` returns `{topic: {cap, groups}}`.
- **Groups:** a refresh `@<group>` wakes every topic that lists the group or `any`. Group names are the registry `topic:` words
  (`backup disks docs instances jobs network security shares system users`) plus `ext-<name>`. `*` / `--all` stay for unlock and job end.
  A web start refreshes `@<group>` of its area (`AREA_GROUP` in web-serve.py, unknown area: `*`).
- **Parallel limit:** the collector runs at most `HS_LIVE_PARALLEL` (default 4) `hs sys` reads at once.
- **CLI hook:** scripts/lib/hs.sh runs a registry row with flag `changes` as a child and, after exit 0, calls `live_refresh @<topic flag>`
  (default `@system`); other rows still `exec`. `hs_job` refreshes `@jobs` at start and everything at the end. Test knob `HS_LIVE_LOG`
  (lib/live.sh): append the arguments to that file instead of counting.
- **Topic map:** the session answer carries `features.topics` (read URL -> topic); `poll(path, ms)` uses it when it has no
  topic argument.

System slice (built, not run on hardware): 17 more topics for the Summary, top bar, Health, Settings and Jobs: `deck`, `jobs-running`, `jobs-list`,
`health-next`, `health-list`, `health-info`, `hardware`, `ups`, `system-updates` (skip while locked), `system-config`, `setup-list`, `config-list`, `parts-list`,
`node-list`, `ssh-keys`, `expiry`, `notify-channels`, `notify-providers` (the last two need the `notifications` capability). Explicit refreshes
outside the dispatcher: `health-check.sh` (real run: `health-next health-list health-info status deck`), `ups.sh event`
(`ups deck status`), `jobs.sh stop` (`@jobs`), `update.sh` and `update-preview.sh` after the fetch (`system-updates`).

Instances slice (built, not run on hardware): 10 more topics, all `skip` while locked: `ct-list` (10 s), `iso-list` (10 s), `ct-pools` (15 s),
`ct-profiles` (120 s) (all need the `incus` capability; `tests/live-state-test.py` fails when web-serve.py maps a topic without a row), `services-list`, `services-app`, `services-routes` (30 s), `services-local-routes` (needs `gateway`), `services-tiles` (60 s)
and `services-stats` (30 s; both need `dashboard`; stats calls the service APIs, keys go on curl's stdin). A topic whose capability is off is read
directly by the web (no document). Groups: `@instances` (any `ct`/recipes/mac change) and `@network` (services, routes, net, gateway) wake the lists, `services-app` and the routes; `ct-profiles` and `services-local-routes` also listen to `@system` (`hs rebuild`/`update` change the Incus preseed and the proxy); `services-stats` only to `@network`. No new explicit hooks: every
change of these areas goes through the dispatcher or a web `start`. `ct <ct> ...` and `services show` stay direct.

Apps slice (built, not run on hardware): 3 more topics, all local reads (from the last `hs pkg fetch`, no network): `pkg-market` (120 s, `skip`;
groups `system,instances`), `pkg-repos` (300 s, `run`; `system`) and `recipes-list` (60 s, `skip`, needs `incus`; `instances,system`) and `recipes-versions` (60 s, `skip`; `instances,system`; the available and applied version that the Apps page shows as "update").
`pkg fetch|install|update|remove|repo add|remove` change the package tree: the dispatcher asks for `@system`, and `pkg.sh` itself refreshes
`pkg-market pkg-repos recipes-list recipes-versions parts-list` after success (a fetch always, one repository may have failed while the others moved), so the
web `pkg` area and a job both reach them. A recipe run (`@instances`) changes the applied version and the installed state, hence `instances` on
the market and the recipe list; `hs update`/`rebuild` pull a new tree (`@system`). `parts list` and `system updates` are slice 2 topics. No
timer runs `hs pkg fetch` (checked in `config/*.nix` and `capabilities/*/module.nix`).
`parts-list` also listens to `@network`: a gateway or vps web start runs a rebuild that can switch a part on.

Network slice (built, not run on hardware): 8 topics, all `skip` while locked (they need Incus, the proxy or Samba): `gateway-status` (60 s),
`gateway-routes` (60 s), `gateway-health` (300 s), all cap `gateway`; `dns-list` (300 s, cap `ad`: `dns list` fails without `adDomain`);
`unifi-networks` (300 s) and `unifi-clients` (60 s), cap `network` (`unifi.sh` exits 2 without setup); `ports-list` (120 s); `remote-list` (60 s).
Groups: the gateway, DNS, UniFi and port reads wake on `network` (net, routes, services, gateway rows), `instances` (a container start, stop
or removal changes routes, addresses and listeners; `unifi-networks` does not list containers, so it skips this) and `system` (config set,
rebuild, update, preset and extension rows can change the domain, ports or a capability). `remote-list` wakes on `shares` (all `remote *` rows;
the `hs-remote-mount` timer already ends with `live.sh refresh @shares`), `network` and `system`. No new explicit hooks: every change reaches
them through the dispatcher. No secret reaches a topic: `dns.sh` and `unifi.sh` read their credentials themselves and print none. The UniFi
and gateway-health reads call the router or the proxy on their interval even with nobody watching; the long intervals are the limit.

Identity and backup slice (built, not run on hardware): 6 topics. `users-list` and `users-groups` (60 s, `skip`) are cap `ad`: `manage-users.sh --list|--groups`
fails with no output (and rc 1) when there is no domain controller instance, so without Active Directory they must not run. `dc-state` (600 s, `skip`, cap
`ad`) calls `incus exec` on the controller. `backup-state` (30 s, `run`, cap `backup`) never mounts the disk and never fails (it reports `vault closed` while
locked), groups `backup,any`; `backup-overview` and `backup-shares` (60 s, `skip`, cap `backup`) list the pool shares and sizes. Groups: users/groups/dc wake on
`users`, `shares` (the users reads), `instances` (the controller starts or stops with `ct`), `system` (config set, rebuild and update can switch `ad` or `backup`
on or change `dcName`); `dc-state` also on `security` (the CA key sits in the vault); the backup overview/shares on `backup`, `shares`, `instances` (the mounted
instances), `disks` (pools hold the shares) and `system`. Nothing prints a secret: `ldbsearch` asks for login, name, flag and groups only (no hashes), the dc state
prints subject, names and dates, `backup --state` the dates and sizes of the last run and the off-site address with the `user:password` part of a URL masked as `user:***@` (the page only shows it; the restic password file is never printed; `backup-overview` and `backup-shares` print names, switches and sizes only). Restic reads stay direct: `backup snapshots`
and `backup find` mount the backup disk and take the repository lock. The backup timers already end with `live.sh refresh @backup`; the disk-event hook now also asks
for `backup-state` because a plugged or removed backup disk flips its `disk` key. `cache state` stays direct (see below).

`cache state` is left direct: the registry row `sys cache state` runs `share-cache.sh --state` without a share, but the script needs `--state <share>`
and exits 1 with its usage text, so the READS entry (no argument) can never answer. No page in web/src calls it (only the WARM list does); it needs a
design (one row per share) before it can become a topic. Reported, not changed.

## Dependencies (2026-11-06, #153)

Dependencies (#153): `live-topics.tsv` column 7 `needs` = topics whose new gen re-reads this one in a wave (one thread, dependency order, once per topic).
Only a new gen spreads; a failed read keeps the data and spreads nothing. A wave never reads a topic sooner than `HS_LIVE_MIN_GAP` s (5) after its last read.
An extension read may `needs` core topics only; an unknown name switches its live topic off and logs one line. `hs sys live status` field 8 = needs.
Not tested on hardware yet.

## Extension reads (2026-11-01)

A package manifest can opt a `[[web.reads]]` entry without `args` in with `live = 10..3600` (docs/PLAN-extensions.md): topic `ext-<name>-<words joined
by '-'>`, capability = the package (none for a recipe package, which is on once applied), group `ext-<name>`, lock mode `locked` (default `skip`).
scripts/hs_ext.py (`ext_declarations` checks the WHOLE declaration of a package, reads, changes and page, for both the web interface and the collector; `ext_read`, `ext_live_rows`; also the home of `capabilities()`, `applied_recipes()`, `ext_roots()`, `ext_sys_rows()`) validates:
words `a-z0-9-` only, topic at most 100 characters, no duplicate topic across packages (the second package is ignored, as for any wrong
declaration), no `live` with `args`. `live_state.topics()` and `topic_info()` append these rows (only for the default file, so tests with their own path
are unaffected). The collector rescans every 60 s, and at once when a refresh names an unknown `ext-` topic; a removed topic stops and its key is
deleted. The web interface takes the capability from the read itself (the topic is not in `live-topics.tsv`), and a package that is switched off has no read at all in the web interface (it is gone within 3 s, the collector stops the topic within 60 s). A web change in the area `ext/<n>` wakes `@ext-<n>`. Output is stored in the state database as printed: a read must print no secret.

## Docker watcher (2026-11-06, #155)

`DockerWatch` in `scripts/live-collect.py` is one thread of hs-live. It runs
`incus exec docker -- docker events --format '{{json .}}' --filter type=container --filter type=network --filter type=volume`
(`HS_INCUS` is honoured) and asks for the group `@docker` (the topics `docker-list` and `docker-apps`) with a direct `refresh`.

- Coalescing: a refresh when 1 s passed without a new event, at the latest 5 s after the first event of a burst. Pending events are flushed when the stream ends.
- The poll of the two topics is 300 s now; it is the safety net when the watcher is down.
- Reconnect with back-off 1, 2, 5, 10, 30, 60 s (the last repeats; reset after a connection that was up). A connection is up after one event line or 3 s alive. Every up connection after the first asks for one refresh.
- Logging: one journal line when an outage starts (`docker events down (<reason>), retrying with back-off`), one when it is over (`docker events back`). No state.db event kind, journal only: `journalctl -u hs-live | grep 'docker events'`.
- Capability gate: with `docker` off there is no process; the thread checks again every 60 s.
- Tests replace the whole command with `HS_LIVE_DOCKER_EVENTS` (a command line).
- Open: whether a real `incus exec` without a terminal needs `--force-noninteractive` (or `-T`) to avoid a pty is not verified; check `incus exec --help` on hardware.
- `@docker` also wakes the `any` topics; accepted.

Not tested on hardware yet.

## Incus watcher (2026-11-09, #392)

`IncusWatch` (subclass of `DockerWatch`, same file, same thread model: decision "inside hs-live", no own unit, so it restarts with the collector
and shares its `Restart=always`) runs `incus monitor --type=lifecycle --format=json` (`HS_INCUS` honoured; tests: `HS_LIVE_INCUS_EVENTS`) and asks for
`@instances` (`ct-list`, `ct-profiles`, `services-*`, ...). Coalescing, back-off, one journal line per outage (`incus events down/back`) and the
capability gate (`incus` off = no process) are the Docker ones; the 10 s poll stays the safety net. After a reconnect one refresh covers what was missed
(`incus monitor` does not replay).

- Refresh for: created, started, stopped, shutdown, deleted, restarted, renamed, paused, resumed, ready, updated, rebuilt of an instance. Not for snapshots (nightly, every instance), exec, console, log, images, networks.
- Events: `ct.created`, `ct.started`, `ct.stopped` (also for `instance-shutdown`), `ct.deleted`; subject = instance; payload `instance`, `project`, `action` only (the lifecycle `context` is never read). Same kind and instance within 10 s = one event; at most 30 per minute, the rest is counted in one journal line (a host shutdown stops every instance).
- Not done: a separate "crashed" kind. Incus does not say whether a stop was requested; `ct.stopped` after no `hs` job is the hint. Decide with the catalogue (#145).

Not tested on hardware yet.

**Demand (D14, #1320).** Every topic whose document only a page reads has `idle:<s>` in column 9 (300 s, 600 s for slow settings):
it runs at its interval only while a page holds a lease, else once per idle period, and at once when a page opens or a named event wakes it. A
wave and a `@group` call inside the collector skip an idle topic without a lease (hooks and units are not skipped: `state-db.py expand_topics`
turns `@group` into names). The load stretch does not lengthen the idle wait of a topic without a lease. Always on: the reads whose script holds emit or notify calls (`ALWAYS_TOPICS` in
`tests/live-demand-test.py`). `health-next` and `health-list` must stay there: both run `health-check.sh` dry, and that writes `health-since` and
emits `health.new` / `health.resolved`; `health-info` is named in `health-check.sh`. A failing topic keeps its own ttl in `live check` and is
retried at its interval. The other eight hold such calls only outside the mode the topic runs (read in the code in #1320). Before a topic
becomes idle, follow its script and the helpers it sources for events, notifications and files a timer reads. Bearer-token API clients of the web
interface read the stored documents and write no lease. Not tested on hardware yet.

## History

`liveState = "redis"` (Redis on a unix socket, the unit `hs-live`, the group `redis-hobnix`) and `liveState = "db"` (the unit `hs-live-db`, the measurement
build) were two modes of the same collector until #563 removed the option, the Redis service, the RESP client, the `StateStore` modes, `HS_WEB_LIVE`,
`reads-collect.sh` and the timer `hs-reads-collect`. The unit `hs-live` now is the former `hs-live-db`. Upgrade: nothing to do; the next rebuild drops Redis and the
old timer, and a `liveState` line in machine.toml is ignored with a note. Not tested on hardware yet.

**Delay per topic (#486, plan step 5, D8/D9).** Table `live_delay` in state.db (created with the other live tables, `CREATE TABLE IF NOT EXISTS`, so an old database only gains it): per topic `ms_last/ms_worst/ms_n/ms_recent` written by the collector (`Collector.collect`: `refresh()` sets a trigger time, a read that makes a new gen records now minus the trigger; a hook's trigger is the second its counter moved, so up to one second too large; unchanged reads, timed reads and dependent waves have no trigger) and `web_*` written by `state-db.py live-sample <topic> <ms>`, which `POST /api/live/sample` calls (any signed-in role, CSRF, `SampleGate`: 20 a minute per session, 120 in total). `ms_recent`/`web_recent` keep the last 20 samples; `live_state.slow_notes` (Rust: `live/view/check.rs`) adds ONE line `live:slow` to `hs sys live check` for all topics whose worst of them is over the `note` row of scripts/lib/live-limits.tsv (10 s). It is no health problem (#1976: a rebuild, a boot or locked storage filled the health check with 73 of them): health-check.sh and `health/disks.rs` leave the key out, doctor.sh shows it as a note. `hs sys live status` columns 11 to 14, `inspect` keys `delay_*`. The page sample is `web/src/delaysample.js`: from the `changed` event to the Live state page showing a row of that gen. The first numbers must come from real hardware (plan H3). Not tested on hardware yet.

## Topics of #886

`docker-status`, `docker-health`, `docker-containers` and `docker-registries` follow the group `@docker` (and instances/system); `parts-pending` and `rebuild-pending` wake on system and network changes (`rebuild-pending` also security and backup, the keys machine.toml holds); `preset-list` is static (3600 s). The pages no longer poll them. Not tested on hardware yet.
