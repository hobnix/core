# 0056: A recipe program runs without root and asks the job runner for typed operations

Status: Accepted (2026-12-25) by the owner, with the recommended answer to each open decision (1 to 5).
Issue: hobnix/core#1411. Related: ADR 0010 (command protocol), 0012 (roles), 0014 (permissions), 0018 (questions), 0031 (binary extensions), 0036
(operations), 0038 (job runner), 0045 (package operations); docs/PLAN-game-servers.md (5.3; R1 to R8 and C1 are its IDs).

Nothing of this record is built. Not tested on hardware yet.

## Context

What is true today, read on `develop` (2026-12-25); nothing was run:

- A recipe is a `package.toml` and a `run.sh` that sources `scripts/recipes/_lib.sh` (`scripts/recipe.sh`). It runs as root and can do anything root
  can.
- A package binary (`[[binary]]`, ADR 0031) exists for extensions only. An extension service runs as a dynamic user and has no way to ask for a host
  action (ADR 0031 decisions 7 and 8). ADR 0014 left the command broker (its step 3) undecided.
- The core starts its own changes as jobs, `hobnix job run <id>` in the unit `hs-job-<id>`, with locks in the job process (ADR 0038 JR3, JR11).
- ADR 0036 keeps room for a "package job" requester and a caller `runner` (OP3, OP6, "How the game server work finds room").
- PLAN-game-servers puts the design records in 0.15 and the feature work, the runner (#1421) included, in 0.16.

## Decision

### Scope

1. **RR1. Recipe programs only.** These rules apply to a recipe that ships a program. A recipe with `run.sh` keeps running as today (R8). A recipe has
   exactly one of the two; `hs pkg validate` refuses both or neither. Extensions and package commands are not changed.

### Identity and process

2. **RR2. The connection is the identity** (R1). The job runner (the job process, root) starts the program with a connection it made itself: the
   program's stdin and stdout, JSON Lines, versioned as in ADR 0010 rule 3. There is no socket path, port or token, so no other process can connect.
   stderr is diagnostics, bounded, kept in the job's output.
3. **RR3. No root, no user's session.** The program runs in its own transient unit with `DynamicUser=yes`, bound to the job's unit, with the hardening
   of ADR 0031 decision 5, no host socket, no `/var/lib/hs` and no capability. It gets no environment, key or file of the person who started the job.
4. **RR4. No network in the program** (open decision 1). The unit has a private network. A download is a typed operation of the runner (address and
   checksum) or a command inside the job's own instance.
5. **RR5. The requester** (C1). A request of the program reaches an operation as a new `Requester` variant, "package job": package and version, job id,
   the approved rights, and the person who started the job (for the record, never as a source of rights). The operation lists the caller `runner`; an
   operation without it is refused.

### Rights and operations

6. **RR6. Declared and approved** (R2). The manifest declares what the program may ask for: operations, devices, limits of an instance (memory, cores,
   nesting), volumes by purpose, ports, secrets. The plan shows it. The job's rights are what is both declared and approved. An update that asks for
   more needs a new approval that names the new rights; one that asks for less does not.
7. **RR7. Only the job's instances and volumes.** The job's targets are fixed in the plan (ADR 0036 OP5): instances this install creates, or existing
   instances recorded as installed by this package and chosen in the plan. A package name is never a target. The core checks every request against this
   list, whatever the program says.
8. **RR8. Typed operations only** (R3). Each request names one core operation and its typed input; an unknown operation or field is refused. A command
   line is accepted only for exec inside one of the job's own unprivileged instances, as a list of arguments, never run on the host. Putting a file is
   limited to the same instances.
9. **RR9. Limits no approval lifts.** No privileged instance, no host path mounted or read, no device other than the declared and approved ones, no
   admin page made public (`ADMIN_TARGETS`), no operation on the host's own configuration, users or storage pools.
10. **RR10. Locks.** The job process takes the locks of the targets (ADR 0038 JR24, JR25, JR28); the program takes none and cannot release one.

### The job

11. **RR11. Without the daemon** (R4). The runner is the job process. It does not need `hobnixd` to carry out a request; a daemon restart does not stop
    a job. The daemon is only told to look (ADR 0034).
12. **RR12. Progress and questions** (R5). Progress and log messages go to the job record. A question is a message of the program; the runner asks it as
    ADR 0018 describes (state `waiting`, answer on stdin, the initiator or an admin) and sends the answer back on the connection. A question while a
    storage lock is held is an error (ADR 0038 JR22). A secret answer is never written to the record, a log, argv or the environment.
13. **RR13. Cancel.** A cancel is a request (ADR 0038 JR18). The runner tells the program, which may stop at a safe point. No new request is started
    after it, except those of the operation's declared clean-up. A request that may not be cut off is finished. After a grace time the program's unit is
    killed. The record says `cancelled` only when both units have stopped.
14. **RR14. Failure and reboot.** A program that exits without a result, sends a line that is not valid, or asks for something outside its rights (the request is refused first)
    ends the job as `failed`, with the step and the reason. After a reboot the job is `interrupted`. Nothing is run again by itself. Every "ensure"
    operation is safe to repeat (PLAN-game-servers C5), so running the install again is the way forward.
15. **RR15. A failed first install deletes nothing that existed** (R6). Before each create the runner writes to the job's details file what it is about
    to create; an existing instance or volume is marked "found". A failed or cancelled install removes nothing by itself. It lists what it created;
    removing that is a separate destructive action of a person with the typed name, and it can never name an item marked "found". When the runner cannot
    tell (it died between the note and the create), the item counts as "found".

### Shipping

16. **RR16. A `[[binary]]`** (R7). The program is shipped as ADR 0031 decisions 1, 2, 9 and 11 say for extensions: hash and architecture checked at
    install and update, built by the release preparation, never committed on `develop`, its own Cargo workspace, shared code as a path dependency
    outside the package tree. The manifest names it as the recipe's program, and the API level goes up. The wire messages are in `hobnix-pkg` beside
    the command and service ones.
17. **RR17. Protocol versions.** As ADR 0010 rule 3: a change that only adds optional fields keeps the version; anything else is a new one, and the
    core speaks the old one for at least one API level.

### Older records

18. **RR18. What changes on acceptance.** The older texts are not edited; each gets a Status note.
    - **ADR 0014:** its step 3 (a command broker) is decided for recipe programs only, as this runner. Commands, services and shell recipes are as
      before; its open point 3 is answered for recipe programs only.
    - **ADR 0031 decisions 7 and 8:** they stay. They are about services: no `hs`, no HTTP API, no broker. A service cannot reach the runner.
    - **ADR 0036:** the `Requester` variant and the caller `runner` it names are added.
    - **ADR 0045 O5** says a package never calls the core. That stays for the `run` program of an `[[operation]]`. A recipe program is another thing: it
      sends requests, to its own job's runner only.

## Alternatives

| Choice | Rejected | Why |
|---|---|---|
| Who runs the recipe | the program runs as root | a fault or a taken-over download in a recipe then owns the server |
| | a sandbox (systemd) around root, no broker | the Incus socket is as good as root; a recipe needs Incus |
| Identity | a unix socket with peer credentials | a path others can try to reach, and the user check must be right; an inherited connection has neither |
| | a token in the environment or argv | a secret to leak (CLAUDE.md: never argv or environment) |
| | the person's session or API token | the recipe gets everything that person may do |
| Requests | shell commands on the host from an allow list | an allow list is an exception list (ADR 0035), and arguments cannot be checked reliably |
| | a WebAssembly module (ADR 0015) | a second runtime and toolchain; the unit and the pipe give the same boundary for what is asked here |
| Where it runs | inside `hobnixd` | a daemon restart would stop installs (R4) |
| Recipe inside its instance | the program runs in the container and calls out | the instance would need a channel to the host, and it does not exist before the recipe creates it |
| Failed install | remove everything the job created | a wrong "created" note destroys data; a kept container can be looked at |

## Consequences

- Easier: a recipe can be read as a list of what it may do, and the install plan can show it; a fake core can test a recipe without a server.
- Harder: every step a recipe needs must exist as a core operation before the recipe can use it (#1413 to #1417); two kinds of recipe to support; a
  failed install leaves things a person has to remove.
- Exec inside an instance is root inside that instance. A recipe still decides what runs there, and what that instance can reach over the network.
- Follows: the runner (#1421), the SDK `hobnix-pkg-recipe` (#1422), which changes the rule in docs/PLAN-package-sdk.md that it comes only after two or
  three Rust recipes; a test per refusal of RR6 to RR9; a test that the program's unit cannot reach the Incus socket or `/var/lib/hs`; a test of RR15
  with a volume that existed before; hardware test boxes for the unit.

## Open decisions (decided 2026-12-25: the recommendation of each)

1. **Network of the program** (RR4; a network decision). Recommended: none. The other way is outgoing access, which is easier to write and cannot be
   limited without a firewall decision (ADR 0031 decision 6).
2. **A failed first install** (RR15): keep and list, or remove what it created. Recommended: keep and list.
3. **Who may approve.** `recipes start` is `app-manager` today. Recommended: keep it, but a device, nesting or a new right on update needs `admin`.
4. **Nesting** (Docker inside an instance) as a right a recipe may declare. Recommended: yes, in an unprivileged instance, shown in the plan.
5. **Third-party recipes with a program.** Recommended: no difference in the rules; what is trusted is the signed index, as today (ADR 0008).

## Open points

- The list of operations in the first version, their inputs and the wire schema.
- The grace time of RR13 and the limits on message size and rate (start from ADR 0010 rules 5 to 7).
- How a program's own version of a running install is kept when the package is updated or removed.
- Whether a later daily action of a game (a helper of the recipe) uses this runner.
