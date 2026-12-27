# 0036: Operations are plain Rust with one list, and one layer reaches the system

Status: Accepted (2026-11-28) by the owner. All rules (OP1 to OP15, SA1 to SA12, the allowed dependencies) are decided. They confirm P-a and P-b of Later (2026-11-29): ADR 0038 (job runner, #1339, accepted) changes parts of this record, see "What changes in older records on acceptance" there. Until a step is built, this record applies as written. Note of 2026-12-16 (#1441): OP1 says a change always runs as a job. ADR 0046 C5 (accepted 2026-12-15) allows an exception: a change declared `run = Inline` in its `ChangeDeclaration` runs in the process of its caller, with the same plan, the same locks and the same facts read again (OP7, OP10), no job record and no unit, and answers `status done`; it may change files of settings only (`Resource::Config`, checked by the runner), has no cancel (`never`) and sends no push. Every other change is a job, as OP1 says.
ADR 0033 in the form written here.
Later (2026-12-25): ADR 0056 (accepted) adds the `Requester` variant "package job" and the caller `runner` that this record keeps room for.
Issue: hobnix/core#1338. Related: ADR 0001, 0028, 0032, 0033 (D1, D3, D11, P-a, P-b), 0034, 0035, 0037 (web server), docs/PLAN-core-daemon.md
(sections 4 and 14), docs/PLAN-game-servers.md (C1 to C12), docs/CODE-PRACTICES.md.

Nothing here is built. Not tested on hardware yet.

## Context

What is true today, checked on `develop` on 2026-11-28 (paths relative to the repository):

- **`hobnix-core` is blocking and small.** It depends on `serde`, `serde_json`, `chacha20poly1305`, `hkdf`, `sha2` and `rusqlite`
  (`rust/hobnix-core/Cargo.toml`). `rust/Cargo.lock` has no `tokio`, `zbus`, `hyper`, `tungstenite`, `ureq` or `reqwest`.
- **No operation model exists.** A change is a `sys` row backed by a script, or by one of the Rust subcommands. Roles are a field per row in
  `docs/api/sys.toml`; `scripts/openapi-gen.py` refuses a plan or start row marked `viewer` and writes `scripts/lib/sys-roles.tsv`.
- **Three core modules start programs themselves.** `jobs/system.rs` (`systemctl is-active`, killed after 20 s), `secrets.rs` (`SystemHost`: the
  vault script, and `hs_job` through `bash -c`; neither has a time limit) and `pair_host.rs` (`SystemHost`: `remote.sh`, and `event_emit` through
  `bash -c`; neither has a time limit). docs/CODE-PRACTICES.md "Rust: async and daemon" says that only the system layer starts programs, so the
  present code does not follow it.
- **Kernel files are read in three places:** `/proc/uptime` in `jobs/system.rs`, `/dev/urandom` in `pair.rs` and in `jobs/job_id.rs`.
- **One socket of another service is used:** `poke` in `events.rs` sends a datagram to the socket of `web-serve.py` (`UnixDatagram`).
- **The CLI crate** (`rust/hobnix-cli/src`) starts no program, uses no socket and reads no kernel path itself; its tests in
  `rust/hobnix-cli/tests/` start the built binary.
- **Small traits exist:** `jobs::System`, `secrets::Host`, `pair::Host`, `pair::Clock`, `pair::Random`.
- **The error type carries no cause.** `hobnix_core::Error` is `Refused(String)`, `Missing(String)` or `Failed(String)`, derives `Clone`,
  `PartialEq` and `Eq`, and has no `source()` (`error.rs`). docs/CODE-PRACTICES.md "Errors" asks for a typed error with its cause.
- **What the scripts use today:** `incus query` (the REST API; five files), `incus monitor --type=lifecycle --format=json` and
  `incus exec docker -- docker events` (`scripts/live-collect.py`), `incus exec`, `incus file push`, `busctl --system monitor --json=short`
  (`scripts/unit-watch.py`), `smartctl -j` (`scripts/monitor.sh`), `systemd-run` (`scripts/lib/job.sh`), `restic ... --json`
  (`scripts/backup.sh`). A search of `scripts/`, `capabilities/` and `rust/` found no call of `smbstatus`, `udevadm monitor`, `journalctl` with
  JSON output, or `zfs`/`zpool` with `-j`: adapters that use these start something new.
- **Fixed commands run inside instances today:** `hs ct <ct> update` runs the instance's own `update` command or the package update through
  `incus exec` (`--update` in `scripts/manage-ct.sh`, two of its calls with `sh -c` and a constant text), `hs ct update-all` runs that for each
  running container (`scripts/ct-update-all.sh`), the read of the users inside an instance runs `ps` (`sys ct users`, also in the web's `READS`),
  and `scripts/live-collect.py` runs `docker events`.
- **`sys ct list`** is one `incus list -f json` call mapped by `jq` to 17 columns (`list()` in `scripts/manage-ct.sh`; the columns are in
  `docs/api/sys.toml`).
- **Speed, measured** on the owner's server on 2026-11-27 with `v0.13.0-beta.2` (docs/PLAN-core-daemon.md 14.2): in 21 page reads the CPU time was
  19 % command dispatcher, 12 % external tools and 69 % the rest (scripts, shells, Python, `jq`, tools called by full path). The collector took
  about 0.7 (no page open) to 0.9 (one page) seconds of read time per second, largest stretch under 3 seconds.
- **The choices "blocking core" and "system tools first" were not compared by measurement.** The owner asked about performance before deciding. What
  this record says about their speed is an expectation.

Not checked, to be checked when the adapter is written:

- How the pinned Incus runs a command without websockets (the adapter uses `incus exec`, so nothing here depends on it), and whether `incus query`
  returns the same JSON as the REST API.
- Which of the pinned ZFS and Samba versions give JSON output. That SnapRAID has none is also not checked.
- That `async fn` in a trait cannot be used as `dyn Trait` without boxing (a language rule, not tried here).
- That an operation type missing from the list fails the build through `dead_code` (OP2; expected, not tried).
- What clippy `disallowed-methods` can express. As far as known it cannot be limited to one module without a suppression, so SA1 is checked by a
  source scan.

## Decision

Each rule names how it is checked. A test named here is written by the change that builds the rule.

### Operations (P-a)

1. **OP1. Two kinds.** A read takes a typed input and returns a typed output; it is never a job. A change has a plan and an apply and always runs
   as a job (ADR 0034 item 1). A read implements the trait `Read`, a change the trait `Change`, in `hobnix_core::ops::<area>`. (Compiler.)
2. **OP2. One list.** One hand-written list, `hobnix_core::ops::all()`, returns every operation. Operation types are `pub(crate)` and reached only
   through this list, so an operation missing from it is dead code and fails the build (`dead_code` under `-D warnings`). Front ends never call an
   operation type directly. (Compiler.)
3. **OP3. The declaration** is a constant on the trait: `name` (lower-case words, unique, for example `instance start`), `summary` (one English
   line), `role` (`viewer`, `app-manager`, `admin`), `callers` (any of `cli`, `web`, `timer`; later `runner`), and for a change also `danger`
   (`normal` or `destructive`), `cancel` (`now`, `at-safe-point`, `never`, the default for all steps), `push_on_success`, `time_rule` (a limit in
   seconds, or a longest quiet time for work that reports progress) and `after_interrupt` (`safe-to-repeat`, or `inspect-first` with the text of
   how). Tests over `all()`: names are unique; a change is never `viewer`; a destructive change is `inspect-first`; a name that starts with
   `ensure` is `safe-to-repeat`; each operation without `cli` or without `web` in `callers` is named in one test list with its reason (ADR 0033 D1).
4. **OP4. Input.** A flat struct with `Serialize`, `Deserialize` and `deny_unknown_fields`, whose fields are value types (checked newtypes such as
   `InstanceName`, integers, booleans, enums, lists of these). A newtype refuses a wrong value when it is built. Beside the type stands a
   hand-written constant `FIELDS` (name, kind, help, required, positional). Test over `all()`: an example built from `FIELDS` deserializes, and the
   keys it serializes to are exactly the names in `FIELDS`.
5. **OP5. Targets.** `targets(&input)` returns one list of (resource, `reads` or `changes`). A resource is a typed id `<kind>:<name>`
   (`instance:jellyfin`, `pool:tank`, `disk:<serial>`, `volume:<pool>/<name>`); the list of kinds can grow; a package name is never a resource.
   Locks come from the `changes` targets, taken in sorted order; the refresh signals after success, failure and cancel come from the same list.
   Which lock files exist is decided in #1339 (ADR 0034 open point 7). Test: with a fake job runner, locks and refresh signals equal the targets.

   *Note (2026-11-29, #1338, decided while building; the owner is asked at the merge): the collection of all instances is the resource
   `instance:*`. It is a typed value of its own, not a free text; no instance can be called `*`.*
6. **OP6. Requester.** Every call carries a `Requester`: a person (login, role, front end) or the system (timer, hook or boot, with its unit). The
   core checks, not the front end: a person's role reaches the declared role, the front end is in `callers`, and a system requester is accepted only
   for operations with `timer`. The enum is internal to the core, so a "package job" requester can be added without changing other declarations.
   Requester and `callers` are built in 0.15. (A test per refusal.)
7. **OP7. Plan.** `plan(&input, &host)` returns the steps in plain English, `confirm` (the name of the thing that changes, the disk and not the pool,
   or none) and `facts` (the safety facts read from the system: `Serialize`, `Deserialize`, `PartialEq`). A plan only reads. Test: the fake host
   records no change call during any plan.
8. **OP8. Confirmation in the core.** A destructive change starts only with a typed name equal to `confirm`, given by a person. A destructive change
   without `confirm`, or with a system requester, is refused. Front ends pass the typed text and decide nothing. **A scheduled cleanup of old
   snapshots or backups is declared `normal`:** setting the rule is the person's approval (see open point 1). (A test per case.)
9. **OP9. Start.** Starting a change writes the job record with the stored plan and asks systemd for the unit; the caller gets the job id at once.
   A repeated request id gets the same job. An operation never starts a second job of its own. (Tests in #1339.)
10. **OP10. Apply checks the facts again.** Before `apply`, the job runner reads the facts again with the same function and refuses, changing
    nothing, when they differ from the plan (#1219 part 3). The runner does this, never the operation. Test: a fake whose facts change between plan
    and apply.
11. **OP11. Cancel.** `apply` gets a job context with `step(text, cancel)` and `safe_point()`. A cancel request ends the job at once (`now`) or at
    the next `safe_point()` (`at-safe-point`), or is refused with the reason (`never`). The record says `cancelled` only after the job stopped. There
    is no automatic rollback unless it is built and tested. (A test with a fake cancel per class.)
12. **OP12. Interruption.** The record keeps `after_interrupt`. Reconcile never runs anything again. `safe-to-repeat` lets a person start the same
    input again; `inspect-first` shows its text. A destructive step is never repeated automatically. (Tests in #1339.)
13. **OP13. Generated front ends.** The CLI commands (P5), the web routes (P6), the role table and the API description are produced by Rust code
    from `all()`. A generated file is written by a `hobnix` subcommand, and a test fails when the file in the repository differs. While a `sys` row is
    backed by an operation, its `role` in `docs/api/sys.toml` equals the declared role. (Test.)
14. **OP14. A change as a step of another.** A change may run another change inside its own job through the job context, only when the targets of
    the inner one are covered by those of the outer one. There is no second record. It is built when the first operation needs it. (Test.)
15. **OP15. Readable operations.** One operation per file, in the order declaration, targets, plan, apply. No macro writes operation code. The size,
    naming and error rules of docs/CODE-PRACTICES.md apply. (Review.)

OP9 to OP12 and the locks of OP5 agree with parts of Planned items 9, 10, 12, 13 and 14 of ADR 0034. This record decides what its own rules say and
confirms none of those items as a whole.

### System access (P-b)

16. **SA1. One layer.** The rule's scope is Hobnix's own program crates: core, CLI, daemon and web. The SDK crates are libraries for packages.
    In its scope, the module `hobnix_core::system` is the only code that starts a program, opens a socket of another service or reads kernel files
    (`/proc`, `/sys`, `/dev`). The rule applies to the code that is built into the programs, not to test code: `#[cfg(test)]` modules, also those
    in files of their own (such as `src/events/tests.rs`), and `tests/` folders. `std::process::exit`, `ExitCode` and `id` start nothing. Hobnix's
    own sockets are not "another service"; the core's own files (records and databases under `/var/lib/hs`) are not system access. A source scan
    test reads the code in scope outside `system` and fails on a program start (`process::Command`, `Command::new`), on a socket
    (`UnixStream::connect`, `UnixDatagram`, `TcpStream`) and on a path that begins with `/proc/`, `/sys/` or `/dev/` (see open point 2). The daemon
    and web crates join the scan when they exist. **#1338 makes this true:** it moves behind the layer the program calls of `jobs/system.rs`,
    `secrets.rs` and `pair_host.rs`, the kernel reads of `jobs/system.rs`, `pair.rs` and `jobs/job_id.rs`, and the datagram of `poke` in
    `events.rs`, which is a socket of another service. From #1338 on, no other code in scope does any of these. (Test.)
17. **SA2. One trait per system,** with methods in the words of the domain that return typed values (`InstanceState`, `PoolHealth`, `UnitState`),
    never raw text: `Systemd`, `Journal`, `Incus`, `Zfs`, `Smart`, `Snapraid`, `Samba`, `Udev`, `Restic`, `Kernel`, and `Scripts` (the bash
    scripts the core still calls while they exist). Docker is reached through `Incus` exec in the instance `docker` until #1341 decides. Parsing is in
    the adapter, with unit tests on recorded tool output. (Review; tests.)
18. **SA3. One bundle.** A `Host` struct holds one boxed trait object per system and is built once at start from the configuration. Program paths
    and test settings such as `HS_SYSTEMCTL` are read there and nowhere else. Operations take `&Host`. The bundle has no generic parameters.
    (Review.)
19. **SA4. Read or change.** Each method is documented as a read or a change; the fakes record change calls (used by OP7). (Test.)
20. **SA5. Blocking.** Trait methods block; `hobnix-core` does not depend on Tokio. The daemon calls the core through `spawn_blocking`; a follower
    runs on its own thread. Test: the dependency tree of `hobnix-core` has no `tokio`.
21. **SA6. One process runner** inside `system`, used by every adapter: an absolute program path from the configuration, arguments as a list (never a
    shell string, never `bash -c`), a cleared environment with `PATH`, `LC_ALL=C` and named variables only, a time limit per call, the program killed
    on time-out or cancel and always waited for, stdout and stderr cut at a limit with a mark. A secret goes only on stdin or in a credential file,
    never in arguments or the environment. A read always has a time limit; a long storage change may instead be stopped only by cancel, and its
    method says so. The two `bash -c` calls of today (`secrets.rs`, `pair_host.rs`) go in #1338. Tests with a fake program: a time-out kills and
    reaps, the output limit holds, the environment is cleared, a secret is not in the arguments.

    *Note (2026-11-28, #1338, decided by the owner): a program stopped at its time limit is stopped together with everything it started.* The
    runner starts a program with a limit in a process group of its own and kills the group with the system's `kill`, also when the program has
    ended and something it started still holds its output or input open. A call that ends in time kills nothing. The limit of the pairing calls
    (`remote.sh grant` and `accept-mount`) is 10 minutes. What this does not reach: a process that leaves the group (coreutils `timeout` makes a
    group of its own, and the scripts use it with limits of its own; `setsid`) and units that systemd runs. When something else has already
    collected the program (the kernel does when SIGCHLD is ignored), its id may belong to another process: then nothing is killed, and the
    error says that processes may still run. Signals of the terminal (Ctrl-C)
    no longer reach such a program. A caller that kills only the `hobnix` program, or only its group, leaves the program running, and then no
    limit applies to it. **Known gap:** the web server (`scripts/web-serve.py`, `_pair_door`, `timeout=40`) stops waiting after 40 s and kills
    only the `hobnix` program (`hs` hands over to it with `exec`), so for a pairing request through the web the 10 minutes are never reached
    and `remote.sh` runs on without a limit. It is left for the move to hobnix-web (ADR 0037).

    *Note (2026-12-13, #1428, approved by the owner): the runner has a sibling, the hand-off (`hobnix_core::system::hand_off`).* The CLI front
    ends by becoming the script the person asked for, so its terminal, streams, environment and exit code are the script's. The hand-off replaces
    this program (`exec`) and starts nothing beside it. It differs from the runner on purpose: it does not clear the environment and has no time
    or output limit. It is only for the front of `hs`; an operation of the core and the web never uses it. SA1 stays as written.

    *Note (2026-12-25, #1440, PR #1824, approved by the owner): the runner has a stream mode `Streams::SecretScrubbed { stdin, masks }`.*
    Until now a program that was given a secret on stdin never had its error output kept, because that text could repeat the secret. In this
    mode the program reads the secret on stdin and the runner keeps its error output, but only as one line: `Finished.stderr` holds what
    `system/process/scrub.rs` leaves of it, and the raw bytes never leave the runner. The scrub first masks every secret in `masks` (values
    under 4 characters excepted) with its percent-encoded and base64 forms and, for an address, its parts. A value that shows only when line
    breaks and blanks are removed leaves `-`. Then the first line is kept, addresses become `<address>`, tokens of 24 characters or more become
    `...`, and 100 characters at most remain. Only the provider check of notification settings that hold a secret uses it today.
22. **SA7. Followers.** A watched stream (`incus monitor`, `journalctl -f`, `busctl monitor`, `udevadm monitor`) is a handle that yields lines up to
    a maximum length; dropping it kills the program and waits for it. Reconnecting is the daemon's job, and after a reconnect it reads again
    (ADR 0033 P-d, still Planned). (Test.)
23. **SA8. Typed errors.** A `SystemError` names the system, the action, the object and the kind (`not-found`, `time-out`, `exited` with the code,
    `refused`, `unparsable`), implements `Error + Send + Sync`, carries its cause and never shows a secret. It maps to `hobnix_core::Error`, and
    **#1338 gives that type a typed cause** that `source()` returns, so the cause is not lost on the way up. (A test per kind.)
24. **SA9. Tools first.** In 0.15 every adapter uses the system's own tool, with JSON where the pinned version has it: `systemctl`, `systemd-run`
    and `busctl --json` (they speak systemd's D-Bus, which is how P-b's "systemd (D-Bus)" reads), `journalctl -o json`, `incus query`,
    `incus monitor --format=json`, `incus exec`, `incus file push`, `zfs` and `zpool`, `smartctl -j`, `snapraid`, `smbstatus`, `udevadm monitor`,
    `restic --json`. Which tool gives JSON is checked when the adapter is written and noted in its module comment. A native client (a D-Bus
    library, HTTP over the Incus socket) replaces an adapter only by decision, where the measurements of ADR 0033 D11 (again after P3, P4 and P6)
    show that it matters, with the dependency sentence of docs/CODE-PRACTICES.md. (Review.)
25. **SA10. Fakes.** Each trait has a fake in `system::fake` (built for tests, and behind a feature for the tests of other crates): state in memory,
    scripted failures and time-outs, recorded changes. No test needs root. (Review; `scripts/dev/t quick rust-cargo`.)
26. **SA11. Room for later.** The layer's `Incus` covers the full list 0.16 needs: instances, storage volumes, volume snapshots, devices, exec and
    files. `Journal` covers the host and the inside of an instance, `Restic` the backup repository. Reading a snapshot as an untrusted tree (no link
    out of it, no special files) gets its own trait once prototype question 5 (#1410) shows how. **Only the methods that 0.15 uses are written;**
    there are no stub methods. (Lints `todo`, `unimplemented`; review.)
27. **SA12. Exec.** An operation that the web can call never passes into an instance a command that the caller supplied. Fixed commands built into
    the core or its adapters are allowed (today's `ct <name> update` and `update-all`, `docker events`, the read of the instance users). No front
    end ever passes a command line (ADR 0033 P-e, confirmed with ADR 0037). A caller chooses an operation and checked values only; no input value
    may become part of a command's program or be interpreted by a shell. How it is checked: the `Incus` exec method that takes a free argument list
    is reachable only from operations without `web` in `callers`. Each fixed command is a method of its own, whose program is a constant and whose
    inputs are checked values passed as separate arguments. Tests: over `all()`, with the fake recording exec calls, no operation with `web` in
    `callers` calls the method with the free list; for each fixed command, a test shows that its values reach neither the program nor a shell text.
    (Tests; review.)

### Allowed dependencies of the core

28. `hobnix-core` depends on these crates; #1338 adds none:

    | Crate | Reason |
    |---|---|
    | `serde`, `serde_json` | typed input, records and wire lines (ADR 0001 "Job store") |
    | `rusqlite` | the state and history databases (ADR 0033 D9), linked with the system SQLite |
    | `chacha20poly1305` | the sealed box of the pairing (docs/PLAN-remote-shares.md D4) |
    | `hkdf` | derives the pairing key from the code (the same decision) |
    | `sha2` | the hash under `hkdf` and the fingerprint of a host key (the same decision) |

    Tokio is a dependency of the daemon and of `hobnix-web`, not of the core. A new dependency of the core needs the sentence of
    docs/CODE-PRACTICES.md "Dependencies" and a change of this list by a decision. (Review; `cargo deny check`.)

### First step

29. **The first read through the core is `sys ct list`:** one `incus list -f json` call mapped to 17 columns. The output lines stay as they are
    (ADR 0001, characterization test first).

## Rejected options

| Choice | Rejected | Why |
|---|---|---|
| Form of a declaration | an attribute macro `#[operation]` | a macro crate with compile-fail tests to keep; errors come out of generated code |
| | a data file plus a generator | one operation in two places; a Python generator is not allowed |
| Input fields | a schema derived from the type (`schemars`; licence, size and upkeep not looked up) | a new derive dependency, and CLI details still need attributes. The price of the chosen way: each field name is written twice |
| Who asks | only a role now | every declaration would be edited in 0.16, and ADR 0033 D1 would have no field to test |
| Core and runtime | an async core with Tokio and async traits | Tokio in every binary, the CLI and jobs included; fakes and code get harder to read |
| Reaching the system | native protocols from the start (`zbus`, HTTP and websockets to Incus) | 3 to 5 new crates and a larger build (not measured). Expected to be faster per call; not compared by measurement |
| Reach of the layer | name only the list of ADR 0033 now | a later record, and Incus types that 0.16 may have to change |
| Exec | no `Incus` exec at all for an operation the web can call | Docker (SA2), container updates and the instance users need fixed commands |
| Error cause | keep the system error typed up to the operation and map it at the edge | docs/CODE-PRACTICES.md already asks for the cause in the core's error |
| Place of the layer | a crate of its own | no stronger check: the source scan is needed either way |

## How the game server work finds room (nothing of it is built in 0.15)

| Item (docs/PLAN-game-servers.md) | Where it fits |
|---|---|
| C1 a package job as requester | a new `Requester` variant and the caller `runner` (OP6, OP3) |
| C2 the resource is the instance | typed resource ids, never a package name (OP5) |
| C3 the job record carries package and instance | the list of targets (OP5); the record fields are #1339 |
| C4 an Incus trait shaped for volumes, snapshots, devices, exec | SA11 names them; ids `instance:` and `volume:<pool>/<name>` (OP5) |
| C5 plan, apply, locks, cancel; "ensure" is safe to repeat | OP3, OP7 to OP12 |
| C6 exec and putting a file only for the runner | `callers` without `web` (OP3); for exec with a free command, SA12 |
| C7 a forced stop is reported | a typed result of the systemd methods (SA2) |
| C8 bounded logs | bounded output and followers (SA6, SA7) |
| C9 to C11 volumes, snapshots, backup | named in SA11; the restic trait; the untrusted tree after #1410 |
| C12 the backup and restore sequence | an operation runs another as a step of one job (OP14) |

## What changes in older records on acceptance

The text of these records is not edited. ADR 0033 carries a note at each item.

| Record | Change |
|---|---|
| 0033 One Rust core, one daemon | P-a (item 14) is decided as OP1 to OP15. Locks are not a field of their own: they come from the targets (OP5), and the job runner, not the operation, reads the facts again (OP10). P-b (item 15) is decided as SA1 to SA12: "systemd (D-Bus)" is reached through the systemd tools (SA9), and "no other module starts a command" reads with SA1. |

## Consequences

- Easier: role, caller, confirmation, locks and refresh are written once per operation and checked by the core; a test uses fakes and needs no root; a
  reader sees every step of an operation in normal code.
- Harder: about 15 repeated lines per operation, and each input field name twice. One process per system call stays (expected to be far fewer
  processes per read than bash, Python and `jq` start today; not measured, and how much of the time outside the external tools a port removes is not
  measured either). SnapRAID and tools without JSON are parsed from text, and a tool update can break that; a test on recorded output finds a new
  format only once a new sample is recorded. A blocking call cannot be aborted, so the layer ends it by killing the program.
- `hobnix_core::Error` with a cause touches its callers, and the cause has to fit its present derives (`Clone`, `PartialEq`, `Eq`) or they change.
- The line of docs/CODE-PRACTICES.md that only the system layer starts programs now points to SA1.
- Follow-up: #1338 builds the module layout, moves the call sites of SA1, adds the scan test and the first read.

## Open points

1. **What setting a cleanup rule for old snapshots or backups asks for today was not checked.** It is checked before a retention operation moves to
   the core: OP8 rests on the person approving the cleanup when setting the rule.
2. **How the scan tells Hobnix's own sockets from those of another service** is not decided. It must be before `hobnixd` and `hobnix-web` join the
   scan, and is put to the owner before #1429. The answer belongs to the rule's scope, for a whole kind of code, not to a list of files (ADR 0035
   item 5). It also has to say how a socket that leads to `web-serve.py` counts: the datagram of `poke` counts as another service's (SA1), and
   ADR 0037 adds the legacy socket.
3. How the daemon reaches Docker (#1341).
4. Which lock files the core owns (#1339, ADR 0034 open point 7).
5. The trait for reading a snapshot as an untrusted tree (prototype question 5, #1410).
6. When an adapter moves to a native protocol: decided per adapter from the measurements (SA9).
7. **Whether SA6 covers a constant shell text that runs inside an instance** is not decided. SA6 refuses a shell string as arguments of a program;
   two of the update calls of today run `sh -c` with a constant text inside the instance, which SA12 allows as a fixed command. It is put to the
   owner before `ct update` moves to the core.
8. The unchecked points listed under Context.
9. Not tested on hardware yet.

## Decisions of 2026-12-27 (owner)
The owner accepted the recommendation for each open point below. A decision is not a build: nothing here is built by it.

- How does the boundary scan tell Hobnix's own sockets from another service's? **Decided:** A socket is Hobnix's own when its path is under /run/hobnixd/. The legacy web-serve socket counts as another service's.
- Does the ban on shell strings cover a fixed shell text run inside an instance? **Decided:** No: scope that rule to the host. Inside an instance only a constant text, with nothing inserted into it.
