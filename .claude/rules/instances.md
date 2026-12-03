---
paths:
  - "scripts/manage-ct.sh"
  - "scripts/ct*.sh"
  - "scripts/mac.sh"
  - "scripts/net*.sh"
  - "scripts/unifi.sh"
  - "scripts/dns*.sh"
  - "scripts/recipes/_lib.sh"
  - "scripts/lib/ilock.sh"
  - "scripts/lib/incus-targets.sh"
  - "scripts/dev/instance_lock_scan.py"
  - "capabilities/incus/**"
  - "capabilities/ad/**"
  - "tests/ct*.sh"
  - "tests/net.sh"
  - "tests/dns.sh"
  - "tests/instance-lock-scan*.sh"
---

# Containers, VMs, network, directory

Loaded when you touch the files above (path-scoped rule). The root CLAUDE.md has the rules that always apply.

- **Instance lock (ADR 0038 JR27-JR29, #1339):** every change to an instance from outside goes through `ict` (scripts/lib/ilock.sh)
  under that instance's lock (`ilock_hold`, or held by the caller); reads (`list`, `info`, `query` GET, `exec` without a stop) need none.
  What counts as a change is the definition in scripts/dev/instance_lock_scan.py, the one list; scripts/lib/incus-targets.sh follows it.
  tests/instance-lock-scan.sh fails on any finding of the scanner in the code that runs on a server. A finding is fixed in the code
  (`ict` under the lock, or a form the scanner can read), never by an exception (ADR 0035).

- "fast" storage for an instance = an Incus custom volume on an apps pool (`pool_incus`: `default` for the first apps pool, the pool name for further ones; `-s <apps pool>` chooses).
  Shares are mounted with a 1:1 user mapping when an app user is chosen (`--as uid:gid`,
  raw.idmap "uid 1000 <uid>"): that user's files are adminuser's on disk. One such user per
  container; root can't be mapped (it would make container root the host's adminuser).
  Profiles set a nightly snapshot kept 7 days; ZFS can only restore the newest snapshot, so
  manage-ct.sh deletes newer ones first. Share ACLs are edited via `sharesec` (needs root;
  SIDs via wbinfo).

- PC uses the domain controller (example.lan) for DNS; Windows appends that suffix to lookups.

- A Samba AD DC can't run in an unprivileged container (setting the `security.NTACL` xattr is
  denied); it needs a VM. In VMs the NIC is `enp5s0`, not `eth0`.

- Once a MAC is pinned, `volatile.eth0.hwaddr` is empty; read the device's `hwaddr` instead.

- Incus 7: `incus launch -d root,size=...` is refused ("Device from profile(s) cannot be
  modified"); create with `incus init`, `incus config device override <name> root size=...`,
  then start. The NIC of a running VM can't be overridden either: pin the MAC before the
  first start (manage-ct.sh --create does both).

- New container: `hs ct add <name> [--docker]`, then UniFi reservation, then restart.
- Locked instances: the Incus key `user.hs.managed_by=<capability>` refuses delete, device changes, docker=no and a smaller disk on every hs route (scripts/lib/instance.sh, `refuse_if_locked`) unless the caller sets `HS_OWNER=<capability>`; the web never sets it.
