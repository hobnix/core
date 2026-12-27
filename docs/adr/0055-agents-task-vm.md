# 0055: The task VM: one Incus VM per task, outbound only through an allow-listing proxy, no GitHub credential

Status: Accepted (2026-12-25) by the owner, with every recommendation of this record. Nothing is built yet.
Issue: hobnix/core#1542 (epic #1370). Related: ADR 0052 (orchestrator), 0053 (Claude Code), 0054 (GitHub).

A design record. The owner decided the network and firewall design (V-1, V-2) on 2026-12-25; nothing is built, run or measured. Not tested
on hardware yet.

## Context
A task runs Claude Code, which runs commands, builds and tests of the repository, including code of dependencies. Treat all of it as able to do
whatever the VM allows. Nix builds and the root tests need a kernel and loop devices.

The CI of hobnix/core, read on `develop` (not tried): the job `nixos` of `ci.yml` sets up `cachix-action` with `CACHIX_AUTH_TOKEN` (when the
variable `CACHIX_CACHE` is set) and runs repository scripts afterwards. It runs for pull requests; only forks and Dependabot get no secret
(ADR 0003). So code on a same-repository branch, which is what an agent pull request is, can likely read the token and push to the binary
cache that servers use. `BUMP_TOKEN`, `RELEASE_SIGNING_KEY` and `INDEX_SIGNING_KEY` are used by other workflows; the protection of their
environments was **not checked**.

## Decision

### VM
1. **V1. One Incus VM per task** from an image with the toolchain and a pinned Claude Code (ADR 0053 R7). Never a container. No disk, share,
   socket or device of the server is attached, apart from the Claude config volume (ADR 0053 R2). No nested virtualisation.
2. **V2. Life:** created in `preparing`, stopped while the task waits, deleted when the pull request is merged or closed or the task is
   cancelled. A failed task keeps its VM for a set number of days, then it is deleted.
3. **V3. Size** (settings, defaults not measured): 4 vCPU, 8 GiB memory, 80 GiB disk per VM, at most 2 running. A task does not start when the
   server cannot give that and keep a reserve.
4. **V4. Workspace:** one clone on the VM's own disk, at a fixed path, one branch. No worktrees, no extra volume.
5. **V5. No backup and no snapshot** of task VMs or the Claude config volume by the server's backup or snapshot jobs: they hold a login.

### Network
6. **V6. A dedicated Incus bridge for task VMs.** From a task VM, by default, **nothing** is reachable: not the server (web interface, SSH,
   Samba, Incus API), not the LAN, not the tailnet, not other instances or task VMs, no DNS, no IPv6 route. The one exception is a proxy.
7. **V7. A forward proxy in a small instance of its own** allows HTTPS `CONNECT` to a list of exact host names on port 443, resolves names
   itself, refuses private and link-local addresses, and does not open TLS. It logs host, task and bytes, never content. The list is a setting
   of an admin; a task or an issue cannot change it.
8. **V8. First list** (to be confirmed in a watched run): `api.anthropic.com` and what sign-in and refresh need (**not checked**),
   `github.com` and `codeload.github.com` (flake inputs and public sources), `cache.nixos.org`, the project's Cachix cache (read),
   `index.crates.io`, `static.crates.io`, `registry.npmjs.org`. **An allowed host can carry data out** (a `CONNECT` proxy cannot tell a read
   from a write): the list narrows where data can go and does not remove the risk.

### In and out
9. **V9. The server gives the VM the source and takes back a bundle.** The orchestrator sends a git bundle of `develop` in. Commits come back
   as a git bundle, fetched into a bare repository by a dedicated unprivileged user with hooks off and `transfer.fsckObjects` on. **The server
   never checks out, builds or runs repository content.** A bundle is pushed only if: it is within a size limit; it has exactly the task's
   branch; it descends from the recorded base; no commit message has an AI attribution line; and no changed path is in the **held list**:
   `.github/`, `.claude/`, any `CLAUDE.md`, and the storage, network and firewall paths named in the settings. A held path puts the task in
   `waiting-input` with the list; only a listed person's answer releases that one bundle.
10. **V10. Secrets in the VM: only the Claude login** (ADR 0053). No GitHub credential, no package secret, no key of the server, no Cachix
    token.
11. **V11. Everything from the VM is untrusted:** size limits on the event file, question and bundle; no value goes into a shell line; control
    characters are removed before the page, the journal or GitHub.
12. **V12. What needs a person:** merging, releases, deployments, destructive commands, secret access, and changes to the held list. No issue
    text or comment changes these rules. Inside the VM they are instructions only (ADR 0053 R10); they hold because the VM has no credential
    and no route, and because of V9 and ADR 0054 G2.

### CI
13. **V13. Before the first unattended run**, no workflow that runs branch code of a same-repository pull request has a secret: the Cachix push
    happens only on a push to `develop` or a tag; release and signing secrets are in protected environments; the default `GITHUB_TOKEN` is
    read-only. This is a change of the CI, in its own issue.

## Alternatives
| Question | Options | Recommendation |
| --- | --- | --- |
| Where a task runs | container; **VM**; a separate machine | VM: kernel and loop devices, a real boundary. A separate machine is safer and needs hardware |
| VM life | per step; **per task**; one long-lived VM | per task: the session resumes, tasks do not see each other |
| Outbound limit | Incus network ACL only (addresses, not names: the large hosts are behind changing CDN addresses); a proxy process on the server (a new listener on the host); **a proxy instance**; no limit | proxy instance plus an ACL that allows only it |
| TLS inspection in the proxy | would limit paths and see content; needs a CA in the VM and reads the login in passing | no |
| Source in | the VM clones from GitHub; **a bundle from the server** | bundle: works for a private repository with no token in the VM |
| CI secrets | agent pull requests from a fork (no secrets by GitHub's rule); **secrets removed from pull request runs** | remove: also protects against every other branch |

## Security points
- **Network and firewall:** the new bridge, its ACL, the proxy instance and the host list (V6 to V8). No inbound port and no public route.
- **The login in the VM** is readable by everything that runs there (ADR 0053).
- **The CI finding in Context** exists for any same-repository pull request today, agents or not.
- A VM escape or an Incus fault is outside this design; the server's data is one hypervisor away from untrusted code.
- The bare repository parses hostile git data: the separate user and `fsck` limit the harm and do not remove it.

## Consequences
- A wrong or hostile session can waste its VM, spend the account's usage and send data to an allowed host. It cannot push, merge or reach the
  server over the network.
- Some builds or tests will need a host that is not listed; they fail until a person adds it.
- #1376 builds V1 to V11; a CI issue covers V13 before #1545.

## Decided by the owner (2026-12-25)
- **V-1. Outbound limit** (network and firewall): V6 to V8, the proxy instance.
- **V-2. Host list:** V8, changed only by an admin after the watched runs.
- **V-3. Size:** V3 as a start, measured in the watched runs (#1376).
- **V-4. CI secrets** (V13): fixed now, not only before unattended runs.
- **V-5. The held list** (V9), with the path globs for storage, network and firewall agreed when the capability is built.

## Open points
- Whether Claude Code, Nix, cargo and npm all work through a `CONNECT` proxy: not checked.
- Whether an Incus ACL on the bridge also closes the paths to the host's own services with this server's firewall: not checked; a lab run must
  try each of V6 from inside a VM.
- Where the image is built and how often it is renewed.

## Decisions of 2026-12-27 (owner)
The owner accepted the recommendation for each open point below. A decision is not a build: nothing here is built by it.

- Where is the task VM image built, and how often? **Decided:** On the server from a pinned definition, renewed monthly and on a pin change.
