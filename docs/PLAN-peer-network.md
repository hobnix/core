# Plan: peer network, trust and resource sharing between servers (2026-12-16)

Status: plan; nothing built, nothing run. Milestone 0.19 "Networking" (Translations, Virtualization and Networking are 0.17, 0.18 and 0.19, see
docs/PLAN-core-daemon.md section 15). Builds on ADR 0051 (storage federation and authorization, Accepted 2026-12-17), ADR 0013 (nodes), ADR 0012 (roles),
ADR 0048 to 0050 (storage model), docs/PLAN-remote-shares.md and docs/PLAN-storage-capability.md. ADR 0035 item 4 still holds: nothing here is built
in 0.15. Not tested on hardware yet.

Source: an architecture handover written outside the repository (peer network, identity, resource sharing, DNS). This plan keeps what fits the code
and the accepted records, says where it does not, and splits it into tracks that can be ordered.

## The one rule

> A node can be connected without being trusted; trusted without being granted a resource; granted a resource without being an administrator; and
> delegated administration without becoming the owner of the whole node.

Five steps, each its own record and its own action: **connect** (verified node identity and a tunnel), **trust** (the owner accepts the relationship),
**grant** (one dataset, one level), **attach** (the consumer mounts it), **delegate** (scoped administration). A guided page may walk several in a row;
the model keeps them apart. This is ADR 0051 FA1 and FA2 in wider words.

## Where the handover and the repository agree

| Handover | Already in the repository |
| --- | --- |
| Connectivity is not authorization; default deny | ADR 0051 FA1: a paired node reads the status document and nothing else; a `NodeGrant` is per (node, dataset) |
| The owner is the authority | ADR 0051 FA2: the owner's access addon checks on every connection |
| Pairing ceremony | `rust/hobnix-core/src/pair.rs`: 16-character code, 10 minutes, one use (PLAN-remote-shares D3) |
| Read-only first | read-only SMB 3 today (`scripts/remote.sh`); ADR 0051 FA3 |
| Remote is not a replica; away is not deleted | ADR 0051 FA7, FA8, F6 |
| Revocation, audit | ADR 0051 FA9, FA10 |
| Private by default, admin pages never public | project rule, `ADMIN_TARGETS` in `scripts/services.py` |
| Providers behind an interface | capabilities `tailscale` (`private-access`), `reverse-proxy`, `gateway`, `network` (UniFi) |

## Where they differ, and the decision proposed here

| # | Handover | Repository | Proposed |
| --- | --- | --- | --- |
| P1 | Grants to `user:` and `service:app@node` across nodes (federated identity) | ADR 0051 FA4: everything a node sends maps to one owner account per grant; no cross-node identity service | **Keep FA4.** Grant a node and a dataset. Per-app limits are made on the consumer through ADR 0050 bindings. Per-user or per-app grants need their own ADR and a second real person to test with |
| P2 | NFS with Kerberos or ID mapping tied to Hobnix identity | needs a shared realm; contradicts "no shared AD" | NFS as ADR 0051 FA3: tunnel interface only, all-squash to one account, the owner's call, firewall change agreed before it is built |
| P3 | A new peer network on WireGuard | `tailscale` provides `private-access`; `edge-ports` requires it; nodes use a forced SSH command (ADR 0013) | Keep Tailscale. A WireGuard variant is a second provider of `private-access`, built last. The peer network is not a second registry |
| P4 | Protection from a remote node's administrator | out of scope anywhere | **Out of scope.** Say so in the guide: an ACL does not protect data on a machine its administrator controls. Owner-held encryption keys would be a separate feature |
| P5 | DNS, DHCP, LANCache, AD DNS in the same architecture | no DNS capability exists; `gateway` is Traefik, `network` is UniFi addresses | Own track and own plan (track D). They do not depend on sharing |
| P6 | Seven phases in one sequence | ADR 0035: nothing new in 0.15 | Design now; build from 0.19 in tracks A to E |

## Tracks

### Track 0: records (now, no code)
1. Decided by the owner on 2026-12-16 (see "Decisions of the owner").
2. A Status note on ADR 0051 (or a short ADR) with the terms table: node, peer, trust, grant, attach, delegation, and the rule "connected is not
   trusted". Terms are used the same way in the web interface, the API and the guides.
3. Decide whether the registry of paired servers (`remote.sh`) and the node registry (`hs node`) become one (open point of ADR 0051, plan D2).
4. Write the disclosure rule: before trust a peer sees the node name, version and reachability, and nothing about datasets, apps, users or topology.
   This is ADR 0013 decision 3 and 0051 F2.

### Track A: peers without authority (0.19)
- One registry of nodes with a state per node: `paired`, `trusted`, `revoked`. Trust is an owner action with the typed node name.
- Test that states the rule: two paired servers, nothing else done, the second reads the status document and no dataset, share, app or user name.
- Peer removal and key replacement (ADR 0013 threat note): one operation, journalled, nothing deleted on the other side.

### Track B: read-only dataset sharing (0.19)
This is ADR 0051 as written, once the storage model (ADR 0048 to 0050) exists:
`NodeRef`, `NodeGrant`, `LocationState { Present, Away, Revoked, Gone }`, `Principal::Node`, events `dataset.grant|revoke|away|back|revoked`.
Acceptance: a consumer reads only the granted dataset, never a neighbour, never administers the owner; revoke is immediate on the owner and shows
`Revoked` on the consumer; the owner turned off shows `Away` and nothing is deleted. Hardware test: two real servers on one tunnel.

### Track C: apps and exposure (0.19, after B)
- A recipe declares what it needs (`media:read`) and the web interface offers a local or a remote dataset for it. The need becomes an ADR 0050
  binding; a remote binding is read-only and refuses to start the app while the location is not `Present` (ADR 0051 FA7 b).
- Exposure levels in the model: `internal`, `peer`, `public`; the page shows a plain private/public switch. Private is the default and still has an
  internal name. Admin pages get no public route.
- Fields of `package.toml` are not designed here; they need a check against `docs/PLAN-packages.md` first (not read for this plan).

### Track D: names and addresses (own plan, 0.19 or later)
Greenfield. Kept from the handover as input: DNS is a capability of its own, not part of the gateway; an existing engine (CoreDNS first candidate,
AdGuard Home optional for filtering), `home.arpa` for the home namespace, split-horizon names, several independent resolvers with equal answers, AD
zones never shadowed, LANCache as a redirect rule that falls back when the cache is unhealthy, DNS and reverse proxy kept apart. UniFi stays router,
firewall and DHCP; DHCP takeover would be a separate capability and a separate decision. Needs its own plan before any issue.

### Track E: writing, delegation, native protocol (after B has run on hardware)
Write grants (ADR 0051 FA5, FA6: one writer, expiry, tunnel only), scoped administrative delegation tied to ADR 0012 roles, per-user or per-app
grants (P1), WireGuard as a provider (P3), a native protocol. Each needs a record first.

## Roadmap issues (2026-12-25)

All in milestone 0.19. ADR 0051 was accepted after this plan was written and settles Track B's model.

| Track | Issue | Needs |
| --- | --- | --- |
| 0 records | #1875 | #1491 |
| A registry merge | #1876 | #1875, #1439 |
| A trust state | #1877 | #1876 |
| B read-only sharing | #1878 | #1877, storage model (#1725) |
| C apps | #1879; exposure levels in #1525 | #1878 |
| D names and addresses | #1880 (under #201) | none |
| E later | #1740 (write); the rest is filed when B has run on hardware | B |

**Open, for the owner:** epic #203 is in "Later — after 1.0" and its records (#1491 to #1494, #1528) have no milestone, while Tracks 0 to C are in
0.19 and Track A needs #1491. Proposed: move #1491 into 0.19; leave #1492 to #1494 and #1528 where they are until a track needs them.

## Order and dependencies

```
Track 0 (records) -> A (peers) -> B (read-only sharing) -> C (apps, exposure) -> E
                                   storage model (0048-0050) ---^
Track D (names, addresses) is independent of A to C.
```

## Rules this plan must not break
- ADR 0035: no allow list, baseline, suppression or override is added to make a track fit.
- Destructive operations (revoke a node, remove a peer) show a plan first and ask for the typed name of the node.
- Terminal output only through `scripts/lib/ui.sh`; machine-readable lines keep their shape.
- A node link or a grant never carries a secret in argv or the environment (`scripts/lib/secret.sh`).
- Every step of a track that was not run on two real servers says "Not tested on hardware yet." The hardware-test boxes go in the milestone tracker.

## Decisions of the owner (2026-12-16)

The owner took the recommendations of this plan as written. Each answer, with what it keeps open:

1. **Identity (P1): one account per grant (ADR 0051 FA4).** `NodeGrant` carries a `subject` field that holds only a node today, so a user or an app
   can be added later without a migration. A federation ADR is written only when a second person on a second server needs per-person control.
2. **Administrator of the other node (P4): out of scope for 0.19.** The sharing page and the guide say that the administrator of the server that
   mounts a dataset can read it. Dataset sharing stays behind a transport abstraction, so a variant with owner-held keys is possible later.
3. **Transport (P3): Tailscale only for 0.19.** Sharing code asks for "a private interface to peer X" (`private-access`) and never names Tailscale.
   A second provider (Headscale or WireGuard) is considered only if the dependency becomes a problem.
4. **Names and addresses (P5): Track D is its own plan,** written after the sharing tracks; if 0.19 is crowded, Track D moves to 0.20 and Tracks A to C stay in 0.19. DNS stays
   independent of the gateway; Hobnix wraps an existing engine; AD zones are never shadowed; UniFi keeps DHCP.
5. **Registries: merge the paired-server registry and the node registry,** as the first work of Track A and before any grant code. The old commands
   stay as thin wrappers and the old data stays readable for one release (ADR 0035).

What this changes in the tracks: Track 0 item 3 is decided (merge); Track A starts with the merge; Track B builds `NodeGrant` with the open
`subject` field; Track E keeps per-user and per-app grants, WireGuard and owner-held keys as later records.

## Not tested on hardware yet
Nothing was run. Every box above that involves two servers needs two real servers on one tunnel.
