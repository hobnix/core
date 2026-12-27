# 0051: Storage federation and authorization

Status: Accepted (2026-12-17) by the owner, as written, with the recommended answer to each open decision: F1 (a) with the Status note on ADR 0013 written in the same change, F2 and F4 as written, F3 as in the note, F6 as written. F5 (NFS bound to the tunnel interface, or SMB read-write) is decided at build time and the owner agrees the firewall change before it is built; the write-grant lifetime is decided then too. Nothing is built or tested on hardware yet. Not tested on hardware yet.
Issue: hobnix/core#1731 (epic #1725, milestone "Storage model"; builds on epics #203 and #421). Related: ADR 0048 (`Location.node`, `NodeRef`), 0049 (`Principal`, `Needs`, the journal), 0050 (bindings, placement),
0012 (roles), 0013 (cluster state: one owner per object, partition degrades to stale), 0035 (items 1 and 4), docs/PLAN-remote-shares.md, docs/PLAN-storage-capability.md, plan question S4.

This record changes no behaviour. It decides how a server that is another's gets (or loses) access to a dataset, and keeps the rest of "federated storage" as **named open questions**, not a plan.

## Context
What is true today (read on `develop`, 2026-12-15; nothing was run):

- **Remote shares today are read-only SMB 3.** Server A "gives" a share: `hs remote offer` makes a domain user `remote-<peer>` with READ on that share and prints host, user, domain and a password once. Server B mounts it at
  `/mnt/remote/<peer>/<share>` with `vers=3,ro,nosuid,nodev,noexec,soft,echo_interval=10,actimeo=30` (`scripts/remote.sh`; the timer `hs-remote-mount` runs `mount-all` every 2 minutes and never fails the unit
  because a peer is off) and may attach it to an instance as a device (`recursive`, `rslave`). Revoke and remove are two commands (`revoke` on A, `remove` on B).
- **Pairing by a code** replaces copying four values: a 16-character code (80 bits, 10 minutes, one use) in `rust/hobnix-core/src/pair.rs` (HKDF-SHA256, ChaCha20-Poly1305, rate limit); the claim is an HTTP call from B to A's web service
  (LAN or tailnet only), the node link over SSH is the shortcut; the reverse direction (`hs remote receive` and `send`, a push to `POST /api/remote/push`) is built too (owner answers Q1 to Q5, 2026-11-24).
- **Nodes** (ADR 0013, `scripts/node.sh`): the registry is kept by each node; the only word the main node sends is `status`; one key per node and direction with a forced command; the status document carries no shares or
  file names. **One owner per object; a node writes only its own objects; a partition degrades to stale; each copy has `as_of` from the reader's own clock; silence is an alarm on the reader** (ADR 0013 decisions 1 to 8).
  Epic #421 is the read-only node of another person's server; its boxes (add a read-only peer, its pages in the tree, a run against a second real server) are open as far as the issue text shows.
- **No write path, no NFS.** NFS exists nowhere in the tree. A remote login gets READ only. Whether Samba can give `remote-<peer>` write on a share through the existing code: not checked.
- **When a peer is away, today:** a `soft` mount gives errors after a while instead of hanging readers. `mount-all` mounts what is not mounted; it was **not read** whether anything unmounts a dead mount, and **not run** what an
  attached instance sees while the mount is missing (the mount point is then an empty directory).
- **Not verified:** that NFS (any version) works over the tunnels in use with the kernel in use; the behaviour of hard links, locks and permissions over each protocol; the SnapRAID version and native snapshots; the recipes.

## Decision (proposed)

### Two things, not one
1. **FA1. Node authentication and dataset authorization are different records.** *Node authentication* answers "is this the server I paired with": the pinned host key and the key per node and direction (ADR 0013 decision 10), made
   once by a pairing code. It gives **nothing** by itself; a paired node can read the status document and nothing else. *Dataset authorization* answers "what may that node do with this dataset": a `NodeGrant { id, node: NodeRef, dataset: DatasetId, level: Read | Write, created, expires: Option<_> }`
   kept on the **owner's** server, one per (node, dataset). A grant is made, listed and revoked on the owner, in one place per row (plan D8). A node that is not paired cannot hold a grant; a grant never widens what a pairing allows on the node link
   (no new forced-command word is needed for it: the data goes by the protocol of FA3, not through `node-remote.sh`).
2. **FA2. The owner is the only authority.** The consumer holds no copy of the rights: it holds a mount record, a credential in its vault (`secret.sh`) and a `Location` with `node` not local. The check is made by the owner's access addon
   on every connection (ADR 0049 AC11); the consumer's belief that it may is never enough (ADR 0013 decision 2: the owner checks again).

### Protocols
3. **FA3. SMB stays for read-only; read-write between two Hobnix servers is recommended over NFS, tunnel-only. The owner decides.**

   | | SMB (exists, read-only) | NFS (new, `storage-nfs`) |
   | --- | --- | --- |
   | Identity of the client | a domain user and a password (the grant's account) | the node's tunnel address; with `sec=sys` the numeric ids the client sends are not trusted (FA4) |
   | POSIX semantics for containers on the consumer (hard links, locks, owner, mode) | reduced, **not verified** | the native ones, **not verified** |
   | Windows and other clients | yes | no (not the aim) |
   | New listener on the owner | none | yes: a network and firewall change, see "Conflicts" F5 |
   | Fits today's pairing | yes, as built | the pairing code stays, the grant adds the export |

   Recommendation (not a decision of this record): read-only SMB stays as built; a read-write grant to another Hobnix server uses NFS v4 on the tunnel interface only (never the LAN, never a public route) with the grant
   squashed to one account of the owner (FA4). Reason: the consumers of a write grant are apps in containers that need POSIX semantics, and the reason against (a new listener) is what the owner weighs. If the owner prefers
   no new listener, read-write over SMB with the same grant account is the alternative and changes nothing else in this record. Plan question S4 (NFS as a plain export first, federation after) holds: no federation write path is built before
   `storage-nfs` exists as a local access addon.
4. **FA4. Id mapping: everything the client sends is mapped to one local account of the owner.** A grant has one account on the owner (today `remote-<peer>` for SMB; for NFS an account with a fixed uid and gid, set as the anonymous
   account of the export, "all squash"). The numbers of the client mean nothing to the owner, and the files on the owner's disk stay owned as the owner's storage rule says (adminuser's, `force user` for Samba). On the consumer, the mount is
   shown to an instance with an id mapping the consumer chooses (ADR 0050 DP9: `raw.idmap` or shift by the pool's `id_shift`; for a remote mount there is no pool, so the mount carries the flag as its own capability). No uid/gid is ever
   negotiated between two servers. Kerberos or an identity service across nodes is **not** planned here.

### One writer
5. **FA5. One writer per dataset.** A dataset has an owner node (where the bytes are). It has **at most one write grant**, and while a write grant exists **no other writer exists**: every other export of the dataset is made read-only, every
   local binding of an app (ADR 0050 DP14) must be `ro`, and the grant is refused, with the list that blocks it, if another writer exists when it is made. A new `rw` binding or export on a dataset with a write grant is refused the same way.
   Both directions are checked by the core, not by the person's care. A read grant has no such limit: any number of nodes may read. Reading while someone writes is not made consistent by this record (no snapshot is promised; the question of
   a consistent view is open below).
6. **FA6. Write grants expire.** A write grant has an expiry chosen at the time of the grant (its length is for the owner to decide when it is built); a read grant may have none. An expired grant is revoked as FA9 says. The consumer can renew
   with a new code, as plan D8 "Reconnect".

### Away is not deleted
7. **FA7. Remote data that is away is never deleted, and never looks deleted.** A `Location` with a node that is not local has `LocationState::{Present, Away { since }, Revoked, Gone}`. *Away* means the owner cannot be reached (the mount is stale, the node is
   silent: the stale rule of ADR 0013 decision 5, with `as_of` from the consumer's own clock). *Revoked* means the owner answered and refused (FA9). *Gone* is only ever **set by a person** ("remove this remote share"); nothing sets it from silence.
   Rules, each testable:
   a. No local operation reads an absent file of a remote location as a deletion: no sync, parity, prune, cleanup, retention or backup of the consumer takes a remote location into its scope unless the person names it, and a remote dataset is
      never in the pool, the parity or the backup of the consumer by default (plan D1).
   b. While a remote location is not `Present`, an instance bound to it does not see an empty folder where the data was. It sees an error (the stale mount, as `soft` gives today) or the instance is not started with it; **whether that holds today for an
      attached instance when the mount is missing is not verified** and the requirement is that it holds.
   c. `Away` raises a health problem and an event on the consumer after a configured time (ADR 0013 decision 8), shows the age, and ends by itself on the next successful read (decision 7). Nothing is deleted or moved on either side.
8. **FA8. Present, away and revoked are three states, not one.** A refusal of access (the owner answers, the credential is no longer accepted) is `Revoked`, never retried in a loop and never shown as "offline". An unreachable owner is `Away`. A person on the
   consumer sees which one it is, with the time.

### Revocation
9. **FA9. Revocation is immediate on the owner and visible on the consumer.** On the owner, one operation (a change with a plan and the typed name of the node, ADR 0036 and the project rule) removes the grant, the export entry or ACL entry, the open
   sessions of that node (SMB: close the share for the account; NFS: remove the export and its state) and the grant's account when no grant is left (as `hs remote revoke` does today); it is a journalled operation (ADR 0049 AC12). Revoking a **node** (a compromised
   or retired server) removes all its grants and its key (ADR 0013 threat note). On the consumer, the next contact finds `Revoked` (FA8); the mount record stays until the person removes it, and **no local copy is deleted**.
10. **FA10. Events and audit.** `dataset.grant`, `dataset.revoke`, `dataset.away`, `dataset.back` and `dataset.revoked` are new kinds in `event-kinds.tsv` (added by the build pull request, not here). They carry the node name and the dataset, never a code, key, password or id.

### Types
11. **FA11. Names for the port.** `NodeRef` (a node of the registry, or `Local`), `NodeGrant` (FA1), `LocationState` with `Away` and `Revoked` (ADR 0048 `LocationState`), `Principal::Node(NodeRef)` added to the `Principal` of ADR 0049 AC11 (the access addon turns it into the
    grant's account for SMB or the tunnel address for NFS), and `DatasetId` carries a `node` (ADR 0048 is changed for it: a remote dataset is `DatasetId { node: Remote(n), pool, path }`, with `Local` for every dataset today). A remote dataset has `origin` remote, one
    location, read-only unless a write grant exists, and **no** `DatasetPolicy` for backup, parity or staging (they do not apply).

### Not planned: a shared namespace
12. **FA12. No unified multi-writer namespace is planned.** The open questions, named so that nobody builds toward them by accident: hard links and renames across nodes; locking and cache coherence between two writers; what a conflict between two writers
    means and who decides; quotas; a consistent snapshot of a dataset that another node reads; who backs up a remote dataset and what a restore of it means; moving the owner of a dataset to another node; naming across nodes (`alpha/media` is a label,
    not a namespace); a consumer that is itself an owner of copies (replicas, plan step H). Each needs a record of its own before any code.

### 0.15
13. **FA13. Nothing here is built in 0.15** (ADR 0035 item 4). The port may carry `NodeRef` and `LocationState` in its types and keep `remote.sh`, `pair.rs` and the read-only SMB as they are. No NFS, no write grant, no new listener.

## Conflicts with accepted records and rules
None is decided here; each needs the owner.

| # | Collision | Options | Recommendation |
| --- | --- | --- | --- |
| F1 | ADR 0013 decision 2: "A node writes only its own objects", a change to a remote object is a request through a forced-command word. A write grant lets another node write files in the owner's dataset. | (a) Say in a Status note on 0013 that decisions 1 to 10 govern management objects (settings, status, control) and that file data written under a grant by the protocol of FA3 is the owner's object written by an authorised client, with the one-writer rule (FA5) as its safeguard. (b) Forbid remote writes until 0013 is changed by a record of its own. | (a), with the owner's explicit agreement; (b) if the owner reads decision 2 more broadly. The one-writer rule is what keeps "one owner per object" true in spirit. |
| F2 | ADR 0013 decision 3: shares and their file names are "node-local, never sent". A paired node that gets a grant learns the dataset's name and its files. | The status document stays as it is. Dataset names reach another node only through a pairing and a grant, which the owner makes by hand (FA1). | As written; named so that no field about datasets is added to the status document. |
| F3 | ADR 0013 decision 4: pulls, not pushes, towards the main node; a remote node opens no connection to it. The pairing code is a call from B to A's web service and the reverse direction pushes a box. | Already decided by the owner for pairing (plan Q1 to Q5, 2026-11-24). This record adds no new inbound path, but a **write grant adds a listener** (F5). | Say in the Status note of F1 that decision 4 covers the status pull. |
| F4 | ADR 0035 item 4: no new feature in 0.15. | Design only (FA13). | As written. |
| F5 | The project rule: ask before building what touches network or firewall; admin pages never public. NFS is a new listener; it must exist only on the tunnel interface, and NFS is not an admin page. | (a) NFS bound to the tunnel interface by the firewall module of the owner's, nothing on LAN or public. (b) No NFS, SMB read-write. | (a) or (b) is the owner's call at build time; either way the owner agrees the firewall change before it is built. |
| F6 | Plan D1 says a remote share is never in the pool, parity or backup; ADR 0050 DP5 has a `Replica` tier that **is** a copy somebody keeps on another pool or node. | A remote dataset you consume is not a replica and has no tier of its own (FA11); a replica is your own dataset copied elsewhere, and is plan step H. | As written. |

## Consequences
- The two pieces already built (pairing, read-only SMB) keep working unchanged; the grant record and the states give them a place in the model.
- Writing from another server becomes possible only through one narrow door: one grant, one writer, tunnel only, expiring.
- Harder: the one-writer rule makes the owner's own apps and shares read-only on that dataset; a person who wants both must use two datasets. The checks of FA5 need ADR 0050's bindings to exist.
- Follows: the Status note for ADR 0013 (F1, F3); an issue for the `LocationState` and `NodeGrant` types in the port; a lab run of the pairing and the read-only mount on two servers (the open boxes of #421); a record or a decision on NFS exposure when `storage-nfs` is designed.

## Open points
- NFS or SMB for read-write (FA3): the owner's decision; nothing about NFS was run here.
- Whether the registry of paired servers (`remote.sh` peers) and the node registry (`hs node`) become one. Today they are two lists with a shortcut between them (plan D2).
- How long a write grant lives (FA6).
- What an attached instance sees when a remote mount is missing (FA7 b): to be read in `remote.sh` and run on two servers.
- Whether a consumer may hold a remote read-write location in a pool of its own as a cache (that would be a second write-back cache, which ADR 0050 DP5 forbids); not planned.
- The questions of FA12.

## Not tested on hardware yet
Nothing was run. Every step that follows needs two real servers on one tunnel: a read-only mount, a grant and its revocation seen on both sides, the server turned off to see `Away`, and, if the owner chooses it, an NFS export that is reachable only on the tunnel.

## Decisions of 2026-12-27 (owner)
The owner accepted the recommendation for each open point below. A decision is not a build: nothing here is built by it.

- NFS or SMB for read-write mounts? **Decided:** SMB, since Samba is already there. NFS was never tried.
- One registry for peers and nodes? How long does a write grant live? **Decided:** One registry, later. Grants expire and you renew them.
