# 0053: Claude Code runtime: sign-in in Claude Code itself, managed settings, one resumable session per task

Status: Proposed
Issue: hobnix/core#1540 (epic #1370). Related: ADR 0052 (orchestrator), 0054 (questions), 0055 (task VM); #1125 (package secrets), #1538
(attribution in this repository).

A design record. No check in a VM was run. "Documented" below means read on code.claude.com on 2026-12-25 (`authentication`, `headless`,
`legal-and-compliance`, `settings`, `managed-settings`, `permission-modes`, `cli-reference`, `hooks`, `how-claude-code-works`; some pages
only in part). Anything else is marked **not checked**. Not tested on hardware yet.

## Context

### Sign-in
Documented:
- An interactive login on Linux is stored in `~/.claude/.credentials.json` (mode 0600; `CLAUDE_CONFIG_DIR` moves it). A stored login expires;
  "Using Claude Code doesn't extend the login". An expired one fails requests with `Login expired` or `Login reached its time limit`; text
  output warns when the end date is less than 10 days away, and `claude auth status --text` shows it.
- `claude setup-token` makes a token valid for one year, saved nowhere, used as `CLAUDE_CODE_OAUTH_TOKEN`.
- `--bare` reads neither the subscription login nor that variable, and "will become the default for `-p` in a future release".
- Order of precedence: cloud provider, `ANTHROPIC_AUTH_TOKEN`, `ANTHROPIC_API_KEY`, `apiKeyHelper`, `CLAUDE_CODE_OAUTH_TOKEN`, profiles,
  `/login`.

**Not checked:** whether a copied credentials file works on another machine; how and when it refreshes; whether a refresh in one place
invalidates another copy (two VMs on one login); what a headless run prints for each of these.

### Terms (read this first)
The legal page says, under "Authentication and credential use", about developers of products that use Claude: "Anthropic does not permit
third-party developers to offer Claude.ai login into their own applications, or to route requests through Free, Pro, Max, or Ultra plan
credentials on behalf of their users. Moreover, developers may not collect, store, or intermediate Claude.ai credentials or session tokens —
sign-in to a Claude account must complete through Anthropic's own flow." It also says this does not prevent "an end user from signing in to
the unmodified Claude Code binary with their own Claude subscription, including where a platform hosts Claude Code", and that subscription
limits "assume ordinary, individual usage".

#1370 and #1540 plan a login on the Hobnix page (device flow or pasted file), kept as a package secret and written into each VM. For a
package that other people install, that reads like storing a Claude.ai credential. This is not a legal judgement; it is the reason the
decision below differs from the plan, and open decision R-1.

## Decision (proposed)

### Sign-in
1. **R1. A person signs in in the unmodified Claude Code binary, through Anthropic's own flow.** The page starts a terminal in a small
   sign-in VM where the person runs `claude auth login`. No Hobnix form, device flow of its own, or pasted token or file.
2. **R2. Claude Code writes and owns the credential.** It lives in one Claude config volume, attached to the sign-in VM and the task VMs
   (`CLAUDE_CONFIG_DIR`). The program never reads, copies, logs or backs up its content; it asks `claude auth status` in a VM for "signed in"
   and the end date. Session transcripts stay per task, not on the shared volume (how Claude Code separates the two: **not checked**; if it
   cannot, each task VM is signed in by the person once).
3. **R3. Checks before build** (in a throwaway VM, results added here): (a) `claude -p` works with a credential written by an interactive
   login on the same volume; (b) two VMs use it at once through a refresh; (c) what an expired or revoked login reports in `stream-json`;
   (d) `--resume` after a stop, a kill and a VM restart; (e) R9 and R10. If (a) or (b) fails, the record comes back to the owner. **No proxy
   that holds the login.**
4. **R4. Expiry and renewal** show on the page. Under 10 days: a warning event. Expired or failing: no task starts, running tasks become
   `paused`; after a new sign-in they resume.
5. **R5. An API key is a separate provider setting**, not built in 0.15.1. It would be a package secret read through `apiKeyHelper` from a
   file (never argv or the environment).
6. **R6. One account, the owner's own.** No pooling, rotation or failover (#1370).

### Version and settings
7. **R7. The VM image pins one Claude Code version**, with updates off. Raising it is a change with a test run. `--bare` is never passed; when
   a version makes it the default, the raise is blocked until the sign-in works with it.
8. **R8. A managed settings file** (`/etc/claude-code/managed-settings.json`, written by the orchestrator, the same for every workspace):
   - `attribution`: `{"commit": "", "pr": "", "sessionUrl": false}` (configurable);
   - `permissions.disableBypassPermissionsMode: "disable"`, `allowManagedPermissionRulesOnly: true`, `allowManagedHooksOnly: true`;
   - `permissions.defaultMode: "dontAsk"` with a managed allow list (edit files in the workspace, git without push, the test runner, the build
     tools) and deny list (writes under `.claude/`, `.github/` and to CLAUDE.md, `git push`). Everything else is refused without a prompt.
   Model and effort are passed per task (`--model`, `--effort`), with defaults in the capability settings. No prompt text replaces a setting.
9. **R9. The repository's `.claude/`, CLAUDE.md and rules are `develop`'s.** The branch starts from `develop`; R8 blocks project hooks and
   permission rules and denies writes to these files, and the orchestrator refuses a bundle that changes them (ADR 0055 V9). A change there
   is a question to the owner.
10. **R10. In-VM rules are help, not a boundary.** The session runs builds and tests, and root tests need root in the VM, so assume it can
    change any file there, including the settings and the hooks. The boundary is the VM, its network and the orchestrator's checks (ADR 0055).

### Sessions
11. **R11. The orchestrator makes the session id** (`--session-id <uuid>`), records it first, then starts Claude as a systemd unit in the VM
    with `--output-format stream-json` written to a file. The tick reads the file from its stored offset. Resume is tied to the directory, so
    the clone path never changes. `--fork-session` is not used.
12. **R12. What is read from the stream:** `system/init` (model, tools), messages (tool use), `system/api_retry` (error category; a
    `usage_limit.resets_at` is documented only with `CLAUDE_CODE_RETRY_WATCHDOG`, version 2.1.348 or later) and `result` (`is_error`, cost and
    usage as the client's estimate, shown as such). A limit gives `limit(reset_at)`; without a time the task retries every 30 minutes.
13. **R13. Compaction is Claude Code's** (automatic in a long session). The task prompt asks the session to keep one handoff file (objective,
    done, state, files, remaining, blockers, decisions, tests run, next step) up to date outside the repository. It is used only when a
    session cannot be resumed.
14. **R14. A question is a file.** The session writes `question.json` (text, numbered options) to a fixed path outside the repository and ends
    its turn. The tick finds it; no extra model call, and no hook needed. The content is untrusted and size-limited.

## Rejected options
| Option | Why not |
| --- | --- |
| Credentials file stored as a package secret and copied into each VM (#1540 as written) | the program collects and stores a Claude.ai credential (see Terms). Open for the owner as R-1 (b) |
| `setup-token` in `CLAUDE_CODE_OAUTH_TOKEN` | breaks the rule "secrets never in argv or the environment", which has no exceptions (ADR 0035); it would need a changed rule, and the token is stored by the program |
| A proxy on the server that adds the login | excluded by #1540; it is "intermediating" in the words above |
| `acceptEdits` | commands outside the file list are still refused in `-p`; less predictable than a list |
| `auto` | a classifier decides, with model calls, and the docs say it does not guarantee safety |
| `bypassPermissions` | excluded by #1540 |
| A new run per step | loses the context; replaced by one session per task |

## Security points for the owner's review
- **The Claude login is readable inside every task VM**, by the session and by anything a build or test runs, dependencies included. The
  outbound limit (ADR 0055) narrows where it can go and does not remove the risk. A leak means use of the account until it is signed out.
- The shared volume lets one task VM change what the next one reads (credential, user settings, transcripts). Managed settings stay per VM;
  whether user-level files on the volume can change behaviour in a way R8 does not block: **not checked**.

## Consequences
- The program handles no Claude secret. #1125 is needed for the GitHub credential (ADR 0054), not for the Claude login.
- The person signs in again when the login expires; how often is **not checked**.
- #1376 builds this; the checks of R3 come first.

## Open decisions (each with a recommendation)
- **R-1. Sign-in.** (a) R1 and R2: sign-in in Claude Code, credential never handled by the program; (b) #1540 as written: package secret
  copied into VMs; (c) `setup-token` with a changed secrets rule; (d) API key only, billed per use. **Recommended: (a).** Before the package is
  published for other people, ask Anthropic whether (a) is allowed. If (a) fails its checks, (d) is the clear path.
- **R-2. Permission mode.** Recommended: `dontAsk` with managed lists (R8).
- **R-3. Unattended use.** The terms give no number for "ordinary, individual usage". Recommended: keep 2 tasks as the default, no automatic
  refill beyond labelled issues, and the owner accepts the account risk in writing when accepting this record.

## Open points
- All items marked **not checked** and R3.
- Whether Claude Code in the VM needs further hosts for sign-in and refresh (ADR 0055).
