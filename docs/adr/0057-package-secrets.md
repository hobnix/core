# 0057: Package secrets: declared in the manifest, stored by the core, handed over as a file

Status: Accepted (2026-12-25) by the owner, with the recommended answer to P-1 to P-4. Built in 0.15.1 (#1125); the form field of S3 works in the Python web server (the Rust one serves no package pages yet). Not tested on hardware yet.
Issue: hobnix/core#1125. Needed by ADR 0054 G1 (the GitHub App key of Hobnix Agents, #1370). Related: ADR 0010 (command protocol), 0011
(services), 0014 (permissions), 0031 (Rust packages), 0045 (operations); `scripts/lib/secret.sh`, `scripts/lib/vault.sh`.

A design record. Not run on a server. Not tested on hardware yet.

## Context
What is true today (read on `develop`, 2026-12-25):

- Core secrets are files below `/var/lib/hs`. With a vault, the path is a link into `/var/lib/hs-vault/secrets`; a closed vault reads as
  `locked`, never `missing` (`secret.sh`). `secret_prepare` takes flat names.
- A package has no store of its own. The permission `secrets:<name>` exists in the manifest check (`scripts/lib/pkg_perms.py`), declared
  and shown, enforced only where code is confined (ADR 0014).
- A confined service gets integration keys as systemd credentials in `$CREDENTIALS_DIRECTORY` (`LoadCredential=`), and the SDK reads them
  (`rust/hobnix-pkg/src/credentials.rs`).
- A request to a package carries no secret (ADR 0010 rule 9). An operation input of type `secret` comes on stdin (ADR 0045 O1).
- The host files of a backup include `/var/lib/hs`, and the vault's secrets when it is open (`scripts/backup.sh`).

The first users: the GitHub App private key (several lines) and a game server's RCON password.

## Decision
1. **S1. Declared.** The manifest lists each secret: `[[secret]]` with `name`, `label` and `kind` (`line` or `text`, at most 64 KiB), and the
   permission `secrets:<name>`. Names are the package's own; a package cannot name a core secret or another package's.
2. **S2. Stored by the core** at `/var/lib/hs/pkg-secrets/<package>/<name>`, mode 0600, directory 0700, root only. With a vault the file is in
   the vault and the path is a link (`secret_prepare` learns this one two-part form).
3. **S3. Set by a person**, never by the package in this version: `hs pkg secret set <package> <name>` (hidden prompt or stdin), or a `secret`
   field of a package form, which goes to the same command on stdin. `list` says `ok`, `missing` or `locked`. No command prints a value.
   `remove` takes one away. Never argv or the environment.
4. **S4. Handed over as a file.** Whenever the core starts code of the package, each declared secret that is `ok` is a file
   `secret-<name>` in the directory named by `$CREDENTIALS_DIRECTORY`: `LoadCredential=` for units, a private directory below `/run` (0700,
   removed when the call ends) for a command the core runs without a unit. The variable holds a path, not a value. A package never reads the
   store by path. The SDK call is `ctx.secret(name)`.
5. **S5. States are data.** The request says `ok`, `missing` or `locked` for each declared name. A package that needs a locked secret waits and
   says so; a timer or job run ends without an error (the rule of `secret_locked_exit`).
6. **S6. Logged.** A set, a removal and a hand-over are logged with package and name, never the value or its length.
7. **S7. Lifetime.** Kept on update. An update that adds a secret or changes its kind shows it in the permission diff. Removing the package
   removes its secrets, with the names listed in the plan.
8. **S8. Backup.** As core secrets: in the host files snapshot; from the vault only while it is open. The restore of a package secret is the
   restore of `/var/lib/hs`.
9. **S9. The limit is said.** "Only this package" holds only for confined code. An unconfined command runs as root and can read any file. The
   install dialog and the guide say so.
10. **S10. A service** gets a changed secret at its next start; the core restarts an active service after `set` or `remove`.

## Rejected options
| Option | Why not |
| --- | --- |
| A request channel: `ctx.secret(name)` asks the core over the open protocol | stdin must stay open and the protocol changes (ADR 0010 version 1 closes it); more code for the same trust, since an unconfined command can read the file anyway |
| The value in the request on stdin | ADR 0010 rule 9; request lines are easy to log |
| Environment variables | the project rule, which has no exceptions |
| The package reads its own file by path | ties every package to the layout and the vault links |
| Packages keep secrets in their state directory | no vault, no `locked` state, no removal plan, nothing the page can set |

## Consequences
- One way for services, confined and unconfined commands, matching how integration keys arrive today.
- Every place where the core starts package code must add the directory; a missed one shows as `missing` and needs a test per way.
- The agents tick (ADR 0052 A1) reaches its App key only when it is started through the core, not by calling the program from its unit.

## Decided by the owner (2026-12-25)
- **P-1. Milestone:** #1125 is built in 0.15.1, as the first step of Hobnix Agents.
- **P-2. Hand-over:** a credential file (S4), no request channel.
- **P-3. A package does not write a secret it made itself** in this version (S3).
- **P-4. Without a vault** a secret is a root-only file on the system disk, in the clear. This is allowed, the page says it, and the agents
  package warns that a vault is advised.

## Open points
- Whether `LoadCredential=` keeps a multi-line value unchanged with the pinned systemd: not checked (ADR 0038 has the same open check).
- The form field (#473) on the Rust web server.
