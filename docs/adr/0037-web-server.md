# 0037: hobnix-web replaces web-serve.py route group by route group

Status: Accepted (2026-11-28) by the owner. All rules are decided. This record confirms P-e of ADR 0033.
Issue: hobnix/core#1266. Related: ADR 0001 (decision 4), 0006, 0012, 0021, 0022, 0026, 0028, 0032 (decision 5), 0033 (D5, P-e, P-g), 0035, 0036
(operations and system access), docs/PLAN-core-daemon.md (sections 9, 14, 15), docs/PLAN-core-daemon-migration.md ("Web routes"),
docs/PLAN-web-backend.md, docs/THREAT-MODEL-web.md. Issues of step P6: #1429 to #1433.

Nothing here is built. Not tested on hardware yet.

## Context

What is true today, checked on `develop` on 2026-11-28 (paths relative to the repository):

- **One Python process as root.** `hs-web.service` runs `scripts/web-serve.py` (4265 lines) with no `User=`, with `NoNewPrivileges`, `PrivateTmp`
  and `RuntimeDirectory=hs-web` (mode 0700, kept over restarts). The unit is in `configuration.nix` and a second time in `install.nix`. It serves the
  frontend, signs people in, runs the allowlisted `hs sys` words (`READS`, `CHANGES`), and serves server-sent events, the browser terminal and the
  VM console.
- **Routes.** `do_GET` has 20 route branches, the one for unknown `/api/` paths included; `do_POST` accepts 14 paths behind its gate, and the two
  paths of the pairing door before it. The table "Web routes" of the migration map misses `GET /api/pkg/asset/<repo>/<name>/<file>`, and its
  `/api/logs/stream/<unit>` takes a kind, not a unit (`LOG_KINDS`: system, ct, docker, events).
- **Sessions** are in memory and in `/run/hs-web/sessions.json` (mode 0600): the sha256 of the cookie, user, realm, role, times, address, browser
  name and, for the local account, a fingerprint of its password. The CSRF token is derived from the cookie (`csrf_for`). The file is read at start
  only. A restart keeps sessions, a reboot ends them. Python also writes the file while it only checks a session (last seen, an ended session).
- **API tokens** are in `/var/lib/hs/api-tokens.json`. `scripts/token_store.py` writes it, under a file lock (`api-tokens.json.lock`). It is run
  by `scripts/token.sh` (`hs token`) and `scripts/token-change.sh` (the web's token changes); the web server's token check only reads.
- **Files under `/etc`.** Nix writes `/etc/hs` (`environment.etc."hs/..."` in `configuration.nix`, `install.nix` and capability modules;
  `hs/admin-user` in both system files without a condition). `/etc/nixos` holds the repository on a server. No `d` rule for `/var/lib/hs` itself
  was found in those Nix files, so it may be missing when a unit starts.
- **The gate of `do_POST`:** Host check (`webAllowedHosts`, against DNS rebinding), bearer rules, Origin equal to Host, session and CSRF token,
  and a JSON body. The pairing door has a source check instead of a session.
- **`READS` and `CHANGES`** are Python data with regular expressions and some functions (for example `pool_change_ok`) and with rows of packages
  (`[[web.reads]]`, `[[web.changes]]`). Several patterns use a lookahead such as `(?!.*\.\.)` (`CT_PATH`, `SHARE_PATH`, `CT_BIND`, `DISKID`,
  `DISKIDS`, `DISKPATH`, `DISKDIR`). `scripts/openapi-gen.py` loads `web-serve.py` to read `READS`.
- **HTTPS and forwarded headers.** HTTPS exists only through `tailscale serve` (`webTailscale`). A request counts as HTTPS when that setting is on,
  the peer is loopback and `X-Forwarded-Proto` is not `http`. The last part matters because the gateway's proxy (Traefik) also connects from
  loopback and serves `<site>.<realm>` over plain HTTP (`capabilities/gateway/module.nix`). With `webTailscale` or the gateway
  (`HS_WEB_TRUST_PROXY`), the client address of a loopback peer is the **last** entry of `X-Forwarded-For`. It is what the login throttle and the
  source check of the pairing door count. The entry is used only when it matches `[0-9a-fA-F:.]{3,45}`, else the peer address stands. For such a
  peer, a request without `X-Forwarded-Proto` counts as HTTPS today. **Not verified:** that the gateway's Traefik replaces an
  `X-Forwarded-Proto` that a client sends itself.
- **Host check settings.** `web-serve.py` reads `hostName` and `webAllowedHosts` as runtime settings (`runtime_setting`: files under
  `/var/lib/hs/settings`), not from `machine.toml`, at each check, so a change applies without a restart. In `config/schema.toml` only
  `webAllowedHosts` has `store = "settings"`. The gateway's local domain comes from `machine.toml` and `/etc/hs/site-name`.
- **The sign-in lockout** is in the memory of `hs-web`. `hs web unlock-login` (`scripts/web-unlock-login.sh`) clears it by restarting `hs-web`;
  sessions survive through the session file.
- **Reach.** The firewall opens `webPort` (default 8480) to home networks and the private interfaces (`configuration.nix`); with `webTailscale` and
  without `webLan` the server listens on loopback only. The gateway has one router for the web interface, for its local name and for clients of the
  home networks. There is no public route. `ADMIN_TARGETS` (`scripts/services.py`) guards container services; the host's web port is not one.
- **API description.** `scripts/lib/api-level` is 11 and `info.version` of `docs/api/openapi.json` is "11". The document describes the `hs sys`
  words only, no HTTP route such as `/api/login`. Its generator says that it is not decided whether a changed shape raises `api-level`.
- **Rust.** `unsafe_code = "forbid"` for the workspace. `rust/Cargo.lock` has no `tokio`, `axum`, `hyper`, `regex`, `base64` or `getrandom`. Random
  bytes for pairing codes come from `/dev/urandom` (`rust/hobnix-core/src/pair.rs`).
- **Already decided:** ADR 0033 D5 (a separate service without root, `axum`, one binary with the daemon, two units, a local socket). ADR 0001
  decision 4 and ADR 0032 decision 5 asked for this record before the first route is replaced, and ADR 0035 open point 2 repeats it.
- **Build, measured on a development PC only** (2026-11-26, docs/PLAN-core-daemon.md 14.1), the whole `hobnix` derivation with Tokio, axum and the
  system SQLite as throwaway skeletons: 21.3 s with 32 jobs (middle of three runs) against 13.6 s without them, 36.0 and 36.4 s with 4 jobs; binary
  3.92 MiB against 1.40, closure 55.64 MiB against 47.40, 63 more crates compiled; `cargo deny check` passed. Not measured: a server, the peak
  memory of the build, `regex`, the HTTP client of the forwarder, `base64`, a random source crate, logging crates, aarch64.
- **Speed of reads, measured** on the owner's server on 2026-11-27 with `v0.13.0-beta.2` (14.2): in 21 page reads the CPU time was 19 % command
  dispatcher, 12 % external tools and 69 % the rest (scripts, shells, Python, `jq`, tools called by full path). The collector took about 0.7 (no
  page open) to 0.9 (one page) seconds of read time per second, largest stretch under 3 seconds.
- **The form of the daemon socket was not compared by measurement.** The owner asked about performance before deciding. What this record says about
  its speed is an expectation.

Not checked: `scripts/web_terminal.py`, `scripts/web_vmconsole.py` and `scripts/first_run.py` beyond their use here; `capabilities/tailscale/module.nix`
beyond its `tailscale serve` unit; whether the handler of Python's `http.server` works unchanged on a Unix socket (the peer address is then
empty, and today's address checks read it).

## Decision

Each rule names its test. None of these tests exists yet.

### The way over, and the way back

1. **`hobnix-web` owns the web port from the first 0.15 beta.** It binds the same port and address as `hs-web` today. The firewall rules do not
   change, and there is no new TCP listener. Test: on a server with the beta, `ss -ltnp` shows the web port owned by `hobnix-web` and no TCP
   listener of `web-serve.py`.
2. **Unported routes are forwarded to `web-serve.py` over a Unix socket,** `/run/hs-web-legacy/legacy.sock` (root:`hobnix-web`, mode 0660),
   with HTTP bodies, server-sent events and WebSocket upgrades passed through and `Host` and `Origin` unchanged. `web-serve.py` listens there and
   no longer on TCP. The socket has a directory of its own, `/run/hs-web-legacy`, 0750 root:`hobnix-web`, made by systemd-tmpfiles. No session
   file, cache or other file goes into it. `/run/hs-web` stays 0700 root. Tests: every route of today's `tests/web-login-test.py` answers the same
   through the forwarder; `stat` shows 0700 root:root for `/run/hs-web`, 0750 root:`hobnix-web` for `/run/hs-web-legacy` and 0660
   root:`hobnix-web` for the socket; the user `hobnix-web` can connect to the socket and cannot list `/run/hs-web`; the new directory holds only
   the socket. Not tested on hardware yet.
3. **Client address and HTTPS keep today's rules.** `hobnix-web` reads forwarded headers only from a loopback peer. The client address is the last
   `X-Forwarded-For` entry when proxy trust is on (`webTailscale` or the gateway), and the peer otherwise. A request counts as HTTPS only when
   `webTailscale` is on, the peer is loopback and the proxy does not say `X-Forwarded-Proto: http`. Then `hobnix-web` removes the incoming
   `X-Forwarded-For` and `X-Forwarded-Proto` and sets its own from these results, on every forwarded request. `web-serve.py` trusts them only on its
   socket and decides address and HTTPS from them, not from its peer. On that socket it counts only `X-Forwarded-Proto: https` as HTTPS (a
   missing header does not count, unlike today), and it keeps today's address check (the last entry, in the form named under Context). Without this, plain HTTP from the home network would get a `Secure` cookie and
   the sign-in would break. Tests: a request over plain HTTP from the home network gets a cookie without `Secure`; through `tailscale serve` it gets
   `Secure`; through the gateway's plain HTTP name it does not, with `webTailscale` on too; the throttle counts the client behind each proxy; a forged
   `X-Forwarded-For` from a client that is not loopback is not used; on the socket, a request without `X-Forwarded-Proto: https` is not HTTPS.
4. **A route group moves by a runtime setting** (store `settings`, a list of group names, for example `webRustRoutes`; the default is the groups the
   beta ships as Rust). A group that is not listed is forwarded. The setting is read once at start, a change restarts `hobnix-web`, and the setting
   is removed with step P8. **Sign-in leads the way back:** when sign-in goes back to Python, all later groups of rule 6 go back with it. The setting
   refuses a mix of sign-in in Python and a later group in Rust. Tests: a group removed from the setting goes to Python after the restart; a
   setting that leaves out sign-in and names a later group is refused.
5. **The way back for the whole server** is the previous NixOS generation or the rollback of `hs update` (bash, ADR 0033 D12). There is no further
   switch. Test: after a rollback from the beta the web interface works and a signed-in browser stays signed in.
6. **The groups move in the order of #1429 to #1433:** the skeleton (static files, theme, `/api/hello`); sign-in, sessions, roles and API tokens;
   reads, plan and start, events and live updates; streams and the browser terminal; the remaining routes (`rest`: the layout of the Settings pages, the
   revision of What's new, the unlock, the dashboard, the code pairing, the posters, the guides and the pictures of packages). Three things stay with
   `web-serve.py` after the last group: the VM console (`POST /api/vmconsole`, `GET /api/vmconsole/ws`) until the viewer of ADR 0021 exists, the status
   of the proxy server (`GET /api/proxy/status`: it needs an HTTP client, and `curl` stays confined to the notification providers, ADR 0044, which would
   need a TLS crate in `hobnix-web` or another rule), and every request with an API token (`Authorization: Bearer`). The background threads of
   `web-serve.py` (the warm-up of the reads and the like) run as long as it does.

### The socket between hobnix-web and the daemon

7. **JSON lines:** one JSON object per line, at most 1 MiB (the request line on the web socket at most 4 MiB + 64 KiB: a file manager selection of 4 MiB, the limit of `web-serve.py`, and the other fields; the daemon refuses a longer one with the code `daemon.line-too-long` instead of closing the connection, and replies, the hello and every other socket stay at 1 MiB), with typed message types in `hobnix-core` that refuse unknown fields. One request per
   connection. A reply is one line; a stream (events, job and log streams) is many lines; a live connection (terminal, VM console, later file
   transfers) answers one `ok` line and then carries raw bytes in both directions until either side closes. The first line in both directions is
   `hello` with a protocol number; a different number is refused with an error code of the catalogue (ADR 0028, for example `daemon.protocol`), and
   the web answers 503 with that code. Both sides come from one binary and one update, so a difference means an update that is half done. Test: an
   unknown message type, a line over the limit and another protocol number are refused with a code.
8. **Socket permissions:** `hobnixd` binds `/run/hobnixd/web.sock` itself, without systemd socket activation (taking the passed file descriptor
   needs `unsafe` or a further crate). The directory is 0750 root:`hobnix-web`, the socket 0660 root:`hobnix-web`. On every accept the daemon reads
   the user id of the peer and refuses every user but `hobnix-web`. The CLI and the jobs get a socket of their own (#1341), never this one. Tests:
   `stat` shows the modes; a connection of another user is refused.
9. **The daemon trusts no claim of the web** (ADR 0033 P-e, confirmed). The web sends the cookie token or bearer token, the client address and the
   request. The daemon checks the session or token, the role, the plan and the typed name itself, accepts defined operations only, never a command
   line, and filters live updates by what the user may see. A statement such as "this user is an admin" is never accepted. Test: a request with a
   valid session of a viewer that names an admin operation is refused by the daemon, also when it is sent straight to the socket.
10. **Live connections are relayed by the daemon:** it starts the shell unit and talks to Incus; no file descriptor is handed to `hobnix-web`; the
    daemon issues and spends the tickets. Rules 2 to 4 of ADR 0021 hold, with the daemon as the only place that uses the secrets of Incus. The cost
    of one more copy per byte is not measured. Test: the cases of `tests/web-terminal.sh` and `tests/web-vmconsole.sh` pass against Rust.
11. **The daemon away:** routes that need it answer 503 with the code `daemon.away`; the static files, a fallback of `/theme.css` and the sign-in
    page still load. `POST /api/unlock` must work while the storage is locked, so the daemon needs nothing on the locked storage. Test: with
    `hobnixd` stopped the page loads and a read answers 503 with that code; with locked storage the daemon runs and the unlock works.

### The user of hobnix-web

12. **`hobnix-web` runs as the static system user and group `hobnix-web`** with `NoNewPrivileges`, `ProtectSystem=strict`, `ProtectHome`,
    `PrivateTmp`, `PrivateDevices`, `RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6`, an empty `CapabilityBoundingSet`,
    `SystemCallFilter=@system-service` and `MemoryDenyWriteExecute`. Only when `webPort` is below 1024 it gets `CAP_NET_BIND_SERVICE`, as an ambient
    capability and in the bounding set. **The unit makes Hobnix's data and settings inaccessible:**
    `InaccessiblePaths=-/var/lib/hs -/etc/hs -/etc/nixos`. The `-` lets the unit start when a path is missing; a path that is missing then is not
    covered by this setting, so the test runs on a system where all three exist. Other system files under `/etc` stay readable. This setting hides
    these paths only; it is not a claim that what Nix puts into `/etc/hs` cannot be read elsewhere (not checked on a server). Posters, docs pages,
    the accent, tokens, sessions and the settings that pages show come over the socket. The frontend comes from the Nix store. Tests:
    `systemctl show` lists these settings; a process with the unit's user and file system view can read none of the three paths and can read the
    other system files it needs; the output of `systemd-analyze security hobnix-web` is recorded.

    **Values at start.** The daemon may be away (rule 11), so the values `hobnix-web` needs before it can answer do not come over the socket: the
    names for the Host check (`hostName`, `webAllowedHosts`, the gateway's local domain), the route group setting (rule 4) and the proxy values of
    rule 3. It gets them at start, from outside the paths above. It never gets secrets. How these values reach it (`LoadCredential` or the
    environment) is decided in #1429. Test: with `hobnixd` stopped, a newly started `hobnix-web` accepts the allowed names, refuses a foreign one
    and forwards by the route group setting.

### Sessions and tokens

13. **Sessions: the daemon alone writes `/run/hs-web/sessions.json`; Python only reads it,** while the sign-in group is served by Rust. On its
    first start the daemon loads the existing file (the same hashes, the same `csrf_for`), so the update keeps sessions. `web-serve.py` reads the
    file again when it changed and writes it never, also not while it checks a session. When sign-in goes back to Python (rule 4), Python writes
    it again and reads the same file. `hobnix-web` sends the cookie to the daemon on every request, which also updates the time last seen, and then
    forwards a route of Python with the cookie unchanged, so Python checks it itself. The counters of the throttle and of the token limit start
    empty after the switch, as after a restart today. The formats of this file and of the token file stay as today until step P8. Test: a browser
    signed in before the update stays signed in after it and after the way back.

    **API tokens: one writing code,** the Rust token store in the core. It writes `/var/lib/hs/api-tokens.json` under a file lock and is used by
    both the daemon and `hs token`, so `hs token` works with the daemon down. The daemon notices a change of the file and reads it again. During
    the move Python only reads the file. Until the Rust writer replaces what `scripts/token_store.py` writes, there is no second writer: `hs token`
    and the web's token changes move to it in the same pull request, part of #1430. Rule 4 does not bring a Python writer back. Tests: with the
    daemon stopped, `hs token` creates and revokes a token; with it running, a token created by `hs token` is accepted and a revoked one refused
    without a restart; writers at the same time lose no change; no Python code writes the file.

    **The sign-in lockout.** The daemon checks the sign-ins, so it holds the lockout. `hs web unlock-login` must keep working: a locked-out sign-in
    can try again at once, and signed-in sessions stay. How the command clears the lockout is part of #1430. Test: after five wrong tries and the
    command, the right password signs in at once and an earlier session is still valid.

### Network, files and content

14. **No TLS in `hobnix-web` in 0.15.** HTTPS stays `tailscale serve`; plain HTTP on the home network and Tailscale stays the accepted limit of
    ADR 0022. Test: the unit has no certificate and listens on one port.
15. **Static files and theme** keep their headers (CSP, `nosniff`, `no-referrer`, cache rules), the `index.html` fallback for unknown paths outside
    `/api/`, and the Host check (`webAllowedHosts`); the check of private client addresses is ported with its tests. `/theme.css` and
    `/favicon.svg` use the colour code ported to Rust; the accent comes from the daemon. Test: a characterization test compares status, headers and
    bodies of Python and Rust for the static routes, and `/theme.css` and `/favicon.svg` for a list of accents.
16. **Admin pages stay private:** no public route for the web interface is added, the gateway's router for the local name stays as it is, and
    `ADMIN_TARGETS` is not touched by this record (it moves with the services area in step P7). Test: the gateway tests stay green.

### Allowlists, cache, events

17. **The allowlists `READS` and `CHANGES` move into `hobnix-core` as data,** and the daemon checks them; the web only forwards. Each entry is a
    defined operation "run this `sys` row", so "never a command line" holds; when its area moves in step P7 the entry becomes an operation of
    ADR 0036. Patterns use the `regex` crate (linear time); a pattern with a lookahead becomes a pattern plus a plain check (for example, refuse
    `..`); `fancy-regex` is not used. The daemon loads the rows of packages. Test: every accepted and refused value of today's Python tests gets the
    same answer in Rust.
18. **The read cache, serving an old answer while a new one is read, and the warm-up live in the daemon.** `X-HS-Age`, `X-HS-Updated` and
    `X-HS-Status` keep their meaning. The cache file of Python is not shared. Test: the cases of `tests/web-cache.sh` pass against Rust.
19. **Events:** `hobnix-web` holds the server-sent event connections, one daemon subscription per stream; the daemon filters by role. The event
    names and shapes (`changed`, `down`, `up`, `domain`, `resync`) do not change, and the limits stay (32 event streams, 6 job streams, 4 network
    map streams, 8 log streams, 4 of them per user). Until P-g of ADR 0033 the daemon reads the change counters as `Events._watch` does today. Test:
    the cases of `tests/web-events.sh` and `tests/web-live.sh` pass against Rust.

### API version and the OpenAPI document

20. **One API version, unchanged paths.** Routes keep their paths and JSON shapes in 0.15. A change of the shape of a route raises
    `scripts/lib/api-level`, which stays equal to `info.version` (ADR 0001 decision 4). The HTTP routes are added to `docs/api/openapi.json`, so
    "the output is in the OpenAPI document" (ADR 0035 item 1) can hold for them. **The generator moves to Rust:** from the route table it writes the
    same `sys` part byte for byte plus the routes. Tests: the `sys` part is the same; a route of the Rust router that is missing from the document
    fails.

### Each group

21. **Each route group follows ADR 0035 items 3 and 10:** a characterization test recorded on the owner's server, then the Rust route in the beta
    behind rule 4, a box in the hardware-test tracker of 0.15 that names the beta, and the Python code is removed after that box is ticked.
    `deck-serve.py` stays a server of its own (ADR 0033 item 22). Upload and download (#1416) are not built in 0.15 (ADR 0035 item 15); the
    protocol leaves room (raw bytes, a size limit per route).
22. **Measure after the skeleton:** the build time and closure size of `hobnix` on the owner's server after #1429, written into
    docs/PLAN-core-daemon.md 14.1 (ADR 0033 D11).

## Rejected options

| Choice | Rejected | Why |
|---|---|---|
| How routes move | Python stays in front and forwards ported routes | root stays in front until the end, and the proxy would be new Python |
| | one switch for the whole server per beta | every route first, then one large switch with no way back per group |
| Daemon socket | HTTP over the Unix socket | no new code for streams, but a full HTTP parser as root |
| | binary RPC (gRPC, Cap'n Proto) | many new crates (not measured), like nothing else in the repository |
| | systemd socket activation | needs `unsafe` or a further crate |
| User | `DynamicUser` | the group of the socket must be stable |
| Sessions | Python believes identity headers from `hobnix-web` | a taken-over `hobnix-web` would be admin on every Python route |
| | each side keeps its own sessions | the update and the way back would sign everybody out |
| Legacy socket | in `/run/hs-web`, with a wider mode on that directory | the directory of the sessions and the cache stays closed to `hobnix-web` |
| Token file | the daemon as its only writer | `hs token` must work with the daemon down (ADR 0033 D4) |
| Sign-in back in Python | let later groups stay in Rust, with a reader mode for sessions in the daemon | a mix to build and test only for the way back |
| TLS | TLS in `hobnix-web` | a new product feature (ADR 0035 item 11) that needs a record of its own |
| Patterns | `fancy-regex` for the lookaheads | it backtracks |
| API version | `/api/v1/` for the Rust routes | every call of the frontend changes, and there would be a second number |

JSON lines is the form of the extension protocol too (ADR 0010, 0011). The root side parses only known message types, and `socat` is enough to look
at it.

## What changes in older records on acceptance

The text of these records is not edited. Each has a Status note that points here.

| Record | Change |
|---|---|
| 0001 Rust behind the `hs sys` contract | Decision 4 is answered: this record replaces `web-serve.py`; the API version follows `api-level`. |
| 0006 The `hs sys` contract is the API | Rules 1 and 2 end per route group as ADR 0033 says; the allowlists move into the core (rule 17). |
| 0012 Roles and API tokens | Decision 3 (the check in `web-serve.py`) moves into `hobnixd` (rule 9). |
| 0021 Graphical VM console | The relay moves into the daemon (rule 10); rules 2 to 4 stay. |
| 0032 Rust is the main language | Decision 5 is answered. |
| 0033 One Rust core, one daemon | P-e (item 18) is confirmed. Open point 1: the web protocol is answered here. |

## Consequences

- Easier: from the first beta the web server no longer runs as root for every ported route, and a group can go back without the whole update. A
  group after sign-in can go back alone; sign-in takes all later groups with it (rule 4).
- Harder: during the beta there are a forwarding proxy and a changed `web-serve.py` (socket, forwarded headers, read-only sessions and tokens), the
  routes of Python still run as root, and the allowlists may be needed on both sides for a group that can go back. The build grows (not measured on
  a server); `regex` and the proxy add crates that were not measured.
- **Known remaining risk:** during the beta a taken-over `hobnix-web` still reaches the root routes of Python through the socket. They check the
  cookie themselves (rule 13), which limits it to the sessions it has seen; it can use those. Even after the split it can capture the passwords and
  sessions that pass through it (docs/PLAN-core-daemon.md section 9).
- The forwarded headers (rule 3) are the place where a mistake breaks the sign-in on the home network or lets a client fake its address.
- A lookahead pattern ported without its plain check would accept more than today.
- `scripts/openapi-gen.py` reads `READS` out of `web-serve.py`; moving the allowlists and moving the generator have to fit together. The sentence of
  the document that leaves open whether a changed shape raises `api-level` is outdated for routes once the new generator writes it.
- Follow-up: the route group setting in `config/schema.toml` and the legacy socket directory (#1429); the Rust OpenAPI generator; the Rust token
  store, used by the daemon and `hs token`, and the reader mode for sessions and tokens in Python (#1430).

## Open points

1. HTTPS on the home network (a later record).
2. **How the values at start reach `hobnix-web`** (rule 12: `LoadCredential` or the environment) is decided in #1429, with what a change of
   `webAllowedHosts` then needs: today it applies without a restart.
3. What an open browser tab does after an update (docs/PLAN-core-daemon.md section 12).
4. Upload and download (#1416), milestone 0.16.
5. The sockets of the CLI and the jobs (#1341).
6. The unchecked points listed under Context.
7. Not tested on hardware yet.

## Decisions of 2026-12-27 (owner)
The owner accepted the recommendation for each open point below. A decision is not a build: nothing here is built by it.

- HTTPS on the home network. **Decided:** Yes, after 0.15, with its own record. It also covers the plain-HTTP setup page (0022).
