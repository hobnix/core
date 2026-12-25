# 0045: Package operations: a declaration in the manifest, one list with the core's operations, and the end of package `sys` rows

Status: Accepted (2026-12-17) by the owner, as written, with the recommended answer to each open decision (open decisions 1 to 6: 0.16 as the removing release, yes, yes, yes, yes, yes). Nothing is built, measured or run on a server yet. Not tested on hardware yet.
Later (2026-12-25): ADR 0056 (accepted): rule O5 ("the package never calls the core") stays for the `run` program of an `[[operation]]`. A recipe program is
another thing: it sends requests, to its own job's runner only.
Issue: hobnix/core#1379 (gap 8 of docs/PLAN-core-daemon-migration.md; needed before P8, #1445). Related: ADR 0008 (rule 4, deprecation), 0010 (command
protocol), 0012 (roles), 0014 (permissions), 0033, 0034, 0036 (OP1 to OP15, rejected options), 0038 (job runner), docs/PLAN-core-daemon.md (10, 13.1),
docs/PLAN-package-sdk.md, docs/extensions.md. Federation (#203) is only kept in mind (rule O12): no transport and no remote caller is part of this record.

This record changes no accepted record. It adds a way beside `ops::all()` (ADR 0036 OP2) and says where it does not conflict with OP2, and it names the
record that the "data file plus a generator" rejection of ADR 0036 does not reach (rule O3). It needs the owner's acceptance first.

## Context
What is true today (read on `develop`, 2026-12-14):

- A package brings operations in four forms: **`commands.tsv` rows** (user rows `ext <name> ...` and owned `words`, and `sys` rows `sys ext <name> ...`
  or `sys <word> ...`; same columns as `scripts/lib/registry.tsv`; extension commands may speak the JSON-lines protocol of ADR 0010, with `timeout`
  and `confine`); **declared web entries** `[[web.reads]]`, `[[web.changes]]` with `role` (ADR 0012 decision 9); **`[[web.actions]]`** (a button with
  `plan = ["ext/<package>", "<command>", ...]`, `role`, `main`; the plan may only change the package's own area); and **`sys` rows**, whose plan and
  start pairs are the contract with the web interface (`hs sys ... plan` and `... start`). The SDK macro `#[command]` generates `commands.tsv`
  (`docs/PLAN-package-sdk.md`).
- A package change that is long runs through `hs_job` and the job record (plan 10: extension actions as jobs, #1126, use "the same job model, not a
  second one").
- The core's operations (ADR 0036) are Rust types in `hobnix-core`, in one list `ops::all()`, with `name`, `summary`, `role`, `callers`, `danger`,
  `cancel`, `push_on_success`, `time_rule`, `after_interrupt` (OP3), typed input with `FIELDS` (OP4), `targets` (OP5), a `Requester` (OP6), a plan
  with `confirm` and `facts` (OP7), typed confirmation in the core (OP8), start through the job runner (OP9, ADR 0038), re-checked facts (OP10).
  OP6 says the requester enum is internal so a "package job" variant can be added. ADR 0036 rejected "a data file plus a generator" for the
  core's own operations ("one operation in two places; a Python generator is not allowed"). ADR 0036 notes the game-server work (C1, C6) as a user of
  later extension points.
- The core is the owner of packages (plan 11, "Package manager"). The migration map (row "Package hooks") says: the `sys` rows of a package are replaced
  "by a new way to declare operations", the old rows go "when the replacement has survived its deprecation release". ADR 0008 rule 4: a function of the
  package contract is removed only after one API level (a release) in which it warns.
- `scripts/pkg.py validate` already checks manifests; `hs pkg` installs a package's `commands.tsv` under rules (words owned, no core name taken).

## Decision

### The declaration
1. **O1. One table, `[[operation]]`, in `package.toml`.** A package declares an operation as data, with the fields of OP3 that a package may set:
   `name` (a stable name, see O2), `summary` (English, one line; `summary.de` optional), `kind` (`read` or `change`), `role` (`viewer`, `app-manager`
   or `admin`; none means `admin`, as ADR 0012), `danger` (`normal` or `destructive`), `cancel`, `push_on_success`, `time_rule`, `after_interrupt` (as
   OP3), `callers` (any of `cli`, `web`; `timer` only for a change with `safe-to-repeat`), and `run` (what to start, O5). Fields: `[[operation.input]]`
   with `name`, `type`, `help`, `required`, `positional` (the `FIELDS` of OP4: types `string`, `int`, `bool`, `enum` with `values`, `name`
   (a checked identifier), `secret` (stdin only)). A `change` has `[operation.plan]`: a `run` that prints the plan (one step per line, `confirm=` line
   and `fact` lines) and a `confirm` that names the typed text (`input.<field>` or `none`). Unknown keys refuse the manifest (`deny_unknown_fields`).
2. **O2. A stable name inside the list.** The name is `<package> <words>` (`jellyfin library scan`, `arr sync run`): the package name first, so a name
   never collides with a core name or another package; the package may not use a core area word as its first word. The name is unique across the list
   (checked at validate and at install; a clash refuses the install). It is the id a front end, a role table and a job record use; renaming is a
   deprecation (O10).
3. **O3. Why a data file is right for a package.** ADR 0036 rejected a data file plus a generator because the core's operation would live in two
   places (the Rust code and the data). A package operation has one place: its declaration is the manifest, and there is no Rust type in the core
   for it. The core needs no generator either: it **reads the manifest at install and load** and builds the list entry (O4). The check of
   `hs pkg validate` (needs no Python after P8: the Rust validator) is the equivalent of the compiler checks of OP1 to OP4. The SDK may still generate the
   manifest table from `#[command]` (as it generates `commands.tsv` today); the manifest is what the core reads. Nothing in `hobnix-core` is written
   twice, and OP2 stays true for core operations: package entries are added to the list by the package manager, never by a type in the core.
4. **O4. One list for a front end.** The core builds `ops::list()` = `ops::all()` + the entries of the installed packages that are on (loaded by the
   package manager at start and on each package change, a read-only snapshot). A front end reads only this list: the CLI help, the web routes, the role
   table and the API description (OP13) come from it. A package entry carries `origin = <package>@<version>`, so a front end can mark and filter it. A
   package that is off, or removed, has no entries. OpenAPI and TypeScript types show package operations under one generic route
   `ops/<name>` with the input fields as data, not as a typed route per package (so the generated files do not change on a package install).
5. **O5. What an operation runs.** `run` names a program in the package's own folder, started by the core through the system layer (ADR 0036 SA1,
   SA12): the extension command protocol of ADR 0010 (JSON lines, timeout, SIGTERM cancel) or a Rust package binary (ADR 0031); the shell and TSV form
   stays as the default of ADR 0010 for `commands.tsv` user rows. The package never calls the core or opens a socket; the core hands it the validated
   input. A package gets no new privilege from this record (ADR 0014 confinement applies to `run`).

### Who decides
6. **O6. The core checks, never the package.** For a package operation the core does exactly what OP6 does for a core operation: the requester's role
   reaches the declared role, the front end is in `callers`, a system requester is accepted only with `timer`, the input is checked against the
   declared fields (unknown field, wrong type, a `secret` outside stdin: refused before anything starts). A package can only **raise** the least
   role (the higher of the declared and the one of the area it changes, ADR 0012 decision 9, which stays); it can never lower a core role. An admin
   can raise the role of a package operation (setting), never lower it below the declaration.
7. **O7. Plan, confirmation and facts in the core.** A `change` runs its plan program first (a read); the core stores the plan, the `confirm` text and
   the facts as the job record does for a core change (OP7). A `destructive` change starts only with the typed `confirm` from a person (OP8); the
   package cannot mark its own change non-destructive for something the core knows is: a target of kind disk, pool, volume or instance data
   (O8) raises `danger` to `destructive` whatever the manifest says. Before `run` the core reads the facts again and refuses if they changed (OP10).
8. **O8. Targets.** A package change declares its targets as typed resources (`instance:<name>`, `volume:<pool>/<name>`; ADR 0036 OP5), with a fixed
   template over its inputs (`targets = ["instance:{instance}"]`). **A package name is never a resource** (OP5). A target the package may not touch
   (a kind outside the list in its permissions, ADR 0014) refuses the install. Locks and refreshes come from the targets, as for a core change.

### Jobs
9. **O9. One job runner.** A `change` of a package starts through the same job runner as a core change (ADR 0038): the same record, locks from the
   targets, `cancel`, `after_interrupt`, questions (ADR 0018) and push rule. The requester is a new kind `package` (a job started by a package's own
   timer or service, with its package name; OP6 and ADR 0036 C1 name the room), accepted only where the declaration has `timer`. There is **no second
   job system**: `hs_job` stays the shell writer of the same record (ADR 0043), and `[[web.actions]]` becomes a button for one operation
   (`action = "<name>"`, not `plan = [...]`), so #1126 (extension actions as jobs) is this rule applied.

### The end of package `sys` rows
10. **O10. Deprecation plan** (ADR 0008 rule 4: one release of warning). Releases are named by the owner's plan (0.15 beta, 0.15.0, 0.16):
    - **0.15 beta (before P8):** the manifest table `[[operation]]` and the list of O4 exist; `hs pkg validate` accepts both forms. The bridge: a
      package `sys` row keeps working and the core derives a list entry from it (`origin = legacy`) so P8 can delete the core's own `sys` rows and the
      dispatcher without breaking packages. `HS_API_LEVEL` goes up by one: **level N** = `[[operation]]` is the way.
    - **0.15.0 (the announcing release):** `pkg validate`, install and update **warn** on every `sys` row of a package with the replacement named; the
      guide says so; `docs/changelog` has the entry; the packages in `hobnix/recipes` and `hobnix/extensions` are converted by pull requests there
      (the list of rows is `grep -rn '^sys' */commands.tsv`; today one is in this repository: `capabilities/edge-status`).
    - **0.16 (the removing release):** `pkg validate` and install **refuse** a package `sys` row; the legacy bridge and the `sys` loader of the package
      manager are deleted. A package that still has one stays installed and runs on its last loaded form until its next update, which then needs the
      new form (as for the `audit` retention value, plan 6.2).
    The same plan applies to a renamed operation name.
11. **O11. What stays.** `commands.tsv` user rows (`ext <name> ...`, owned words) stay: they are CLI commands, not operations a front end calls
    (the Rust CLI loads them, P5); a user row that a web page calls is an operation and needs `[[operation]]`. `[[web.reads]]` and `[[web.changes]]`
    become `kind = read` and `change` entries of the same table in a later level (the migration map keeps them to P6); until then they are read into the
    list with `origin = legacy`, as `sys` rows are.
12. **O12. Federation, only not blocked (#203).** The list of O4 is the only place an operation is found; a later caller on another node takes the same
    entries and the same checks (a `Requester` kind that is a peer, built then). Nothing here defines a transport, a peer identity or a remote
    caller, and `hobnix-core` gets no network dependency (plan 13.1).

## Amendment (2026-12-25, by the owner; #1126)

Accepted by the owner while step (a) was built. The rules above keep their text; this widens or narrows them.

- **A1 (O1).** The German summary is the key `summary_de`, not `summary.de`: TOML cannot hold a text and a table under one key.
- **A2 (O2).** A package whose name is a word of the core (a first word of `scripts/lib/registry.tsv`, such as `backup`) declares no operations. It
  installs as before without them.
- **A3 (O8, ADR 0014).** Two new permissions, `target:instance` and `target:volume`. A package with a target of a kind declares the permission of that
  kind in `permissions`, else the manifest is refused.
- **A4 (O1, O5, O7; approved 2026-12-25 by the coordinating session).** A program of an `[[operation]]` speaks the protocol of ADR 0010. Its
  request has one new optional field, `input`: the input fields by name, without the `secret` ones (ADR 0010 rule 9); the version stays 1. The plan
  program answers with a result whose `data` is `{ "steps": [text, ...], "confirm": text or null, "facts": object }`; this replaces "one step per
  line, `confirm=` line and `fact` lines" of O1. `confirm` is the text a person types, null when the manifest says `none`; for `input.<field>` it
  equals that input's value. `facts` is compared as a whole before `run` (O7). The field is in
  docs/api/ext-protocol-v1.schema.json.
- **A5 (O5; accepted by the owner 2026-12-25, relayed by the coordinating session).** A program of an operation runs as a command of a package does
  today: as root, unless the operation says `confine = true` (optional, false without it), which runs it with the permissions of the package
  (ADR 0014). The install discloses which operations run as root and which confined. This replaces the last sentence of O5 where it says that
  confinement applies to `run` without being asked for.

## Rejected options

| Choice | Rejected | Why |
|---|---|---|
| Declaration | package operations as Rust types in `hobnix-core` | a core release for every package; ADR 0036 OP2 says no other crate adds one |
| | keep `sys` rows beside the new way for ever | two lists, two role tables; the point of P8 |
| | a package registers operations at run time (a call into the core) | a package that is off or crashed could change the list; the manifest is signed and read by the core |
| Checks | the package checks role and input itself | the front end or package would decide; OP6 says the core decides |
| Jobs | an own job runner for packages | a second one (plan 10, ADR 0034 Decided 1) |
| Names | free names | collisions with core names and between packages |

## Consequences
- Easier: one list, one role table, one set of input checks and one job record for core and package; a front end shows package operations with no
  code per package; P8 can delete `sys` and the dispatcher; federation later has one place to look.
- Harder: the package contract grows (`[[operation]]`, a new `HS_API_LEVEL`) and `docs/Package-API.md` and `docs/extensions.md` change; the packages of
  the other repositories must be converted within one release; `pkg validate` becomes the main safety net (it needs a test per refusal of O1 to O8).
- Follows, each a pull request with its own tests: (a) the manifest schema and validator for `[[operation]]` (including the `HS_API_LEVEL` bump);
  (b) `ops::list()` and the package entries behind the legacy bridge; (c) the `package` requester and the job path (with #1126); (d) the warnings and
  guide of 0.15.0; (e) conversion of the packages of `hobnix/recipes` and `hobnix/extensions`; (f) removal in 0.16.

## Open decisions (each with a recommendation)
1. **The removing release: 0.16, not 0.15.0** (O10). Recommended: 0.16. P8 removes the core's `sys` rows inside 0.15, but a package that has not moved
   needs a bridge for exactly one release; ADR 0035 already makes a beta that ran on the owner's server the side-by-side release for the core's own
   moves, but package authors outside the owner need a release, not a beta.
2. **The name form `<package> <words>`** (O2). Recommended: yes.
3. **One generic route in the API for package operations** (O4) instead of a typed route per package. Recommended: yes.
4. **A package may raise a role, an admin may raise a package role, nobody lowers** (O6). Recommended: yes.
5. **`[[web.reads]]`/`[[web.changes]]` into the same table** (O11) in a later level, with `origin = legacy` until then. Recommended: yes, decided at P6.
6. **The `package` requester** accepted only with `timer` in the declaration (O9). Recommended: yes.

## Open points
- The exact schema of `[[operation]]` and of the plan output is written in step (a) and in `docs/Package-API.md`.
- Whether Python extensions stay supported after P8 (plan 10, open) decides how `run` may name a Python program; this record does not.
- The count of package `sys` rows in the other repositories is not checked here (they are not in this checkout); step (e) starts with that list.
