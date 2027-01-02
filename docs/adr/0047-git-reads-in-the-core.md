# 0047: Git reads in the core: one adapter that runs read-only `git` as the owner of the checkout

Status: Accepted (2026-12-15) by the owner, as written. Not tested on hardware yet.
Issue: hobnix/core#1441 (P7: `sys system updates`, `sys release show`, `sys changes list`). Related: ADR 0033, 0035 (item 10), 0036 (SA1 to SA9,
OP1), 0046 (the `Machine` adapter, the same shape), docs/PLAN-core-daemon.md section 4.2 (system access).

This record changes no accepted record. It adds one adapter to the list of ADR 0036 SA1 and says how it may start `git`.

## Context
What is true today (read on `develop`, 2026-12-14):

- Three `sys` rows read the Git checkout of the server (`/etc/nixos`, `HS_REPO` in tests): `sys system updates` (`scripts/system-updates.sh`:
  `rev-parse '@{u}'`, `rev-list --count`, the mtime of `FETCH_HEAD`), `sys release show` (`scripts/release-channel.sh` with `scripts/lib/update-channel.sh`:
  `describe`, `tag --list`, `rev-parse --verify`, `merge-base --is-ancestor`, `tag -v`, `cat-file tag`) and `sys changes list`
  (`scripts/changes.sh`: the changelog files between two revisions).
- The checkout belongs to the person who set it up, while `hs` runs as root. Git refuses a repository that another user owns, so every script
  runs `sudo -H -u <owner> git -C <repo> ...` when the program runs as root and the owner is not root (`_uc_git`, `UC_OWNER`, `system-updates.sh`).
- `hs update` fetches; the three reads never do (a read must not touch the network).
- A release tag is accepted when `git -c gpg.format=ssh -c gpg.ssh.allowedSignersFile=<checkout>/config/trusted-keys/server.allowed_signers tag -v <tag>`
  succeeds and the signed object carries the very name that was asked for (an old signed tag cannot be passed off under a newer name).

## Decision (proposed)
1. **G1. One adapter.** `hobnix_core::system::Git` is the only code of the core that starts `git` (ADR 0036 SA1), with a real adapter and a fake.
   Its methods are typed reads: `upstream`, `commits_behind`, `commits_ahead`, `fetched_at`, `describe`, `tags`, `resolve`, `is_ancestor`, `verify_tag`,
   `files_changed` and `show_file`. No method takes a command line, and none can fetch, pull, checkout, commit, gc or write.
2. **G2. Drop the user without `sudo`.** The adapter finds the owner of the checkout once (`stat`), and when the program runs as root and the owner is not
   root it starts `git` with that user and its groups (`setgroups`, `setgid`, `setuid` before `exec`, through the standard library), with a fresh environment:
   `HOME` of the owner, `PATH` from the config, `GIT_TERMINAL_PROMPT=0`, `GIT_CONFIG_NOSYSTEM=1`, and `LC_ALL=C`. `sudo` is never in an argument list, and the
   program never asks for a password. When the owner is root, or the program does not run as root, it starts `git` as it is.
3. **G3. Fixed argument lists.** Every call is built from typed values (a validated revision or tag name, a path inside the checkout), after `--` where
   Git allows it. A name that starts with `-` or holds a control character is refused before a program is started. Each call carries
   `-c core.fsmonitor=false -c protocol.allow=never` so that a configuration in the checkout cannot start a program or reach a host from a read.
4. **G4. No network.** The adapter has no method that can use a transport. A test starts it with `GIT_ALLOW_PROTOCOL=none` and the fake of the system
   layer and asserts that no read changes a ref, the index or `FETCH_HEAD`.
5. **G5. The signature check stays what it is.** `verify_tag` runs the `tag -v` call above with the signers file of the checkout, then compares the name of
   the signed object with the asked name. A missing or empty signers file refuses with the same sentence as today. Nothing here changes who is
   trusted.
6. **G6. Same output.** The three rows keep their lines and exit codes; each gets a `tests/<name>-rust.sh` twin against the script, with a real
   repository made in the test, and keeps `fallback:<script>` until the hardware box is ticked (ADR 0035 item 10).

## Alternatives
- **A. This record (recommended).** One adapter, typed reads, user drop in the program. Easiest to test with a fake; one place to review the security points.
- **B. Leave the three rows in bash for 0.15.** The migration map allows it for `system`; but `release` and `changes` are listed as moving, and the web
  routes (P6) would keep three process starts for what is a lookup.
- **C. Keep `sudo -H -u <owner> git` inside the adapter.** Smallest change, but `sudo` depends on the sudoers of the server, adds a process and a
  PAM session to every read, and puts an owner name into an argument list.
- **D. A Git library (`gix`, `git2`).** No `git` process and no owner drop for reads, but a large dependency (ADR 0036 SA9 prefers the system's own
  tools), and signature checks with SSH allowed signers would have to be written again.

## Consequences
- Three scripts (`system-updates.sh`, `release-channel.sh`, `changes.sh` with `lib/update-channel.sh`) end after their hardware box is ticked, except
  that `hs update` still uses `lib/update-channel.sh` (it stays bash, ADR 0032 decision 3).
- One review of the user drop covers all three reads, and later reads (`hs update --preview`) can use it.

## Open points
- The signers file comes from the checkout it protects: a changed checkout brings its own trusted keys. Today's behaviour; this record keeps it. The
  owner may decide that the core reads the keys from a root-owned copy.
- Whether the program may drop to a user whose home does not exist (`HOME` is then `/nonexistent`; Git still works for these reads).
- Whether `hobnixd` or the CLI front runs these reads for the web interface (a question of ADR 0033, not of this record).

## Decisions of 2026-12-27 (owner)
The owner accepted the recommendation for each open point below. A decision is not a build: nothing here is built by it.

- Git's trusted keys come from the same checkout they protect. **Decided:** Read them from a root-owned copy. Its own issue; not built.

## The root-owned copy of the keys (hobnix/core#1933)
Built; not tested on hardware yet. It replaces the signers file named in "Context" and G5 above, and closes the first open point.

- **Where.** `/etc/hs/trusted-keys/server.allowed_signers` (`HS_ETC_DIR` in tests), written by `trusted-keys.nix` as `environment.etc`,
  imported by `configuration.nix` and `install.nix`. `verify_tag` and `uc_verify` read only this copy. `scripts/dev/release-gate.sh` runs where
  there is no server and names the file of the commit it releases.
- **Created and renewed (owner's choice).** By every rebuild, from the file of the checkout. Rotation needs no step of its own: the order of
  `config/trusted-keys/README.md` (add, release with the old key, update, sign with the new key) carries the new key into the copy.
- **Not chosen.** A copy under `/var/lib/hs` renewed only from a verified tag: local edits would never change it, but a server that misses the
  overlap of a rotation, or stays on `edge`, would need a manual step.
- **Limits.** A rebuild trusts what the checkout holds then; a rollback brings back the older copy; whoever can write the checkout can change
  what root builds.
- **Signature programs.** The checkout's `.git/config` could name a program that accepts any tag, and Git picks the signature format from the
  tag itself. Both verifiers therefore set `gpg.ssh.program=ssh-keygen` and set the programs of the other formats to `false`.
