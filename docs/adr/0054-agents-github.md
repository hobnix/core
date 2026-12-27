# 0054: Questions and answers over GitHub: an identity of its own, polling, no public route

Status: Accepted (2026-12-25) by the owner, with every recommendation of this record. Amended (2026-12-25) by the owner: G10, the pull
request is marked ready at once. Nothing is built yet.
Issue: hobnix/core#1541 (epic #1370). Related: ADR 0052 (orchestrator), 0053 R14 (how a session asks), 0055 (task VM); #1125 (package
secrets), #1543 (the adapter).

A design record. Nothing is built or run; GitHub behaviour named here was not tried. Not tested on hardware yet.

## Context
The owner works from the GitHub app on a phone: labels an issue, gets a question, answers in a comment, reviews and **merges** the pull
request. The orchestrator talks to GitHub; the session never holds a GitHub credential. The repository is public, so issue and comment text is
untrusted input from anyone.

Two facts shape the identity:
- GitHub does not notify a person about what was done with their own account. A question posted with the owner's token would not reach the
  phone by its @mention.
- GitHub does not let the author of a pull request approve it. A pull request opened with the owner's token is the owner's own.

## Decision

### Identity
1. **G1. The orchestrator acts as a GitHub App** that the owner creates and installs on the configured repositories only, with: contents,
   issues and pull requests read and write; checks, statuses and metadata read. **No workflows, administration, secrets, actions or
   deployments permission.** Its private key is a package secret (#1125); installation tokens last about an hour and stay in memory.
2. **G2. The program has no merge call** (ADR 0052 A13). Contents write can still merge through the API, so `develop` and `main` are protected
   by rulesets the App cannot bypass, and only a person merges (decision G-3).

### Which issue
3. **G3.** An issue is taken only when all hold: open; label `agent:ready`, **set by a user in the configured list** (read from the issue
   events, by numeric user id); assigned to the owner (a filter, never a lock); not an epic or tracker; every dependency closed.
4. **G4. Approved text.** A hash of title and body is recorded at the claim. A body or title edited after the label was set, or changed later,
   stops the task until the label is set again. Only that recorded text reaches the session. Removing `agent:ready` or closing the issue
   cancels.

### Labels
5. **G5.** `agent:ready` (a person), then set by the orchestrator: `agent:working`, `agent:blocked`, `agent:review`, `agent:done`,
   `agent:failed`. `agent:vacation` is a person's mark (ADR 0052 A-3). Names are settings. Labels show the state and never drive it, except
   `agent:ready` and `agent:vacation`.

### Questions and answers
6. **G6. Comment form.**
   ```text
   <!-- hobnix-agent:question id=q-1412-1 -->
   @<owner>

   Should the storage implementation support automatic rollback?
   1. Yes, automatic rollback.
   2. Manual rollback only.
   3. No rollback in this release.

   Reply with the option number. With more than one open question, start with the id.
   <!-- hobnix-agent:waiting -->
   ```
   The orchestrator looks for the id marker in its own comments before it posts, records the comment id, sets `agent:blocked`, and the task
   leaves its slot. Text from the session is posted length-limited, with control characters removed and @mentions defused; only the line
   above mentions anyone.
7. **G7. What counts as an answer.** A comment that is (a) newer than the question, (b) by a user id in the configured list (default: the
   owner), (c) **never edited** (GitHub lets others with write access edit a comment; an edited one is answered with "please post it again"),
   and (d) quoting the id when more than one question is open, else the first such comment. Everything else is ignored and never reaches the
   session. A free text answer is allowed; the option number is a shortcut.
8. **G8. Once.** The store records the answer and its delivery; the question comment is then edited to "answered". A restart neither asks nor
   delivers twice.
9. **G9. The same rule for the pull request:** review comments reach the session only from listed users. A CI failure sends the check name and
   a limited log excerpt, marked as data.

### Pull request
10. **G10.** The orchestrator pushes the checked bundle (ADR 0055 V9) to `agent/<issue>-<slug>` and opens a **draft** pull request into
    `develop` with `Closes #N`, the label `agent-pr` and the "Hardware test" steps; it never force-pushes a branch a person added commits to.
    It marks the pull request **ready for review at once** (GraphQL; REST has no call for it), because `ci.yml` runs nothing on a draft. When
    CI is green on its head it sets `agent:review`; a failed CI goes back to the session (ADR 0052 A7). The description carries no AI attribution. **A person merges.**

### Polling
11. **G11. No webhook in 0.15.1.** Each tick polls the configured repositories with conditional requests (ETag), honours rate-limit headers
    and backs off. No model call, **no inbound port, no public route, no firewall change on the server's inbound side**. The delay is the tick
    interval.
12. **G12. Notification** is the @mention from the App in the GitHub app on the phone, and the package events of ADR 0052 through the core's
    notifications.

## Rejected options
| Option | Why not |
| --- | --- |
| Fine-grained token of the owner (#1543 as written) | no mention notification; comments of the program and the owner look the same; the owner cannot approve the pull request; long-lived secret |
| A machine user account with its own token | works, but a second account to secure and a long-lived token |
| Webhooks to the server | a public route into a home server; admin surfaces are never public |
| Webhooks through a relay | needs no inbound port; more parts for a delay of 2 minutes. Later if polling is too slow (#1546) |
| `gh` or scripts of the repository on the server | runs repository content as root; the calls are Rust |
| Reactions as answers | no text, and harder to tell who answered which question |

## Security points
- The App key is the strongest secret of the feature: it can write to the repository's branches. It never enters a VM. With the vault closed
  the state is `locked` and nothing runs.
- The allowed answerers are a security setting: whoever is listed can steer a session.
- Comments by the program are public on a public repository: a question can leak what the session saw. The program posts only the question
  text, and the VM holds nothing of the server (ADR 0055).
- Protected branches with "a person merges" are a repository setting of the owner; the program can check that they exist and refuse to run
  without them.

## Consequences
- The phone flow works with notifications, and authorship separates people from the program.
- The owner creates and installs an App once; the program signs a JWT (an RSA signature in the static build).
- #1543 changes from a token to the App; #1125 must hold a multi-line key.

## Decided by the owner (2026-12-25)
- **G-1. Identity:** a GitHub App of the owner (G1).
- **G-2. Polling, no webhook**, no inbound port (G11).
- **G-3. Branch rules:** require one approving review from the owner, no bypass for the App. The effect on the owner's other pull requests
  (they cannot approve their own) is checked first; if it does not fit, merging is restricted to the owner by a ruleset. Not checked which
  the current rulesets allow.
- **G-4. Who may answer and set `agent:ready`:** the owner only, by user id.

## Open points
- Whether a 304 answer counts against the rate limit for an App: not checked.
- How "edited after the label" is read reliably (`lastEditedAt` in GraphQL against the label event): not tried.
- The "Hardware test" boxes after the merge: by `hwtest.sh` rules, a step of the adapter in #1543 or a person's.

## Decisions of 2026-12-27 (owner)
The owner accepted the recommendation for each open point below. A decision is not a build: nothing here is built by it.

- Who adds the hardware-test boxes after a merge? **Decided:** A person in 0.15.1.
