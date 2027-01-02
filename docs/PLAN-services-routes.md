# Plan: services and route changes in Rust (#1438)

Status: proposed, waiting for the owner. Nothing below is built. Network changes are agreed before building (#1438).

## Where it stands

In Rust on `0.16`: `services list`, `show`, `app`, the `gateway` reads, `netmap`. None of it has run on a real server yet.

Still scripts:

| Part | Where | What it does |
| --- | --- | --- |
| Planner | `services.py` (`make_plan`, `problems`, `ADMIN_TARGETS`) | compares the service files with the routes of the proxy |
| Five reads | `sys services plan`, `routes`, `local-routes`, `tiles`, `stats` | all but `stats` call the planner; `stats` fetches dashboard values with stored keys |
| Service file changes | `add`, `edit`, `set`, `remove`, `import`, `declare` | write `services.d`; nothing reaches the proxy |
| Route changes | `apply`, `adopt` | make, change and remove routes; can put a service on the internet |
| `sys routes plan`, `start` | `services-change.sh` | the web interface's way to all of the above |
| Providers | `providers/reverse-proxy/{zoraxy,traefik,traefik-public}.sh` | read and write one proxy each |
| Gateway setup | `gateway-setup.sh` | writes `machine.toml`, opens ports, rebuilds |

Other callers that must keep working: the recipes (`declare`, `apply --proxy local --adds-only`), `netmap.sh` (`list --plain`),
`created-remove.sh` (`remove`), `rebuild.sh` (`traefik-public.sh refresh`), and `pkg_app.py`, which reads `ADMIN_TARGETS` from the
source of `services.py`.

## Rules the port keeps

- An admin page never gets a public route. A `never-public` or `private-ok` service on a public proxy is a `violation` or `blocked` row.
- A service that wants a login is never routed without the thing that asks for it.
- A route hs did not make or adopt is never changed or removed.
- A route that goes on the internet, changes or disappears needs the host name typed (`--confirm`), in the web interface the word `apply`.
- A public host file is written whole, never one route at a time.
- Machine lines and exit codes keep their shape. Keys and logins go to programs on stdin, never in arguments.

## Stages

Each is its own pull request into `0.16`.

1. **Record today's behaviour.** Fixtures (proxy info, routes, addresses, owned routes, specs, service files) with the plan lines
   `services.py` makes from them: at least one per row kind (`ok`, `add`, `confirm`, `change`, `remove`, `blocked`, `violation`,
   `conflict`, `unresolved`, `unmanaged`, `manual`, `invalid`) and one per rule above. No change for users.
2. **The planner in Rust**, a function without side effects in `ops/net/services/`. It must give the same lines for every fixture.
   No change for users.
3. **The five reads** switch to Rust, each with its script as the way back. The Rust side calls the provider scripts for `info`,
   `list`, `owned-list`, `specs` and `check`.
4. **Service file changes** (`add`, `edit`, `set`, `remove`, `import`, `declare`) and their `sys routes plan|start` actions.
5. **`apply` and `adopt`**, as operations with a plan and a job. The Rust side calls the provider scripts for `ensure`, `ensure-host`,
   `remove`, `adopt` and `refresh`. Last, because a mistake here reaches the internet.

The old code is removed only after the hardware-test box of a release that shipped both is ticked.

## Two copies of the admin rule

Old and new ship together for one release (ADR 0001, ADR 0035), so the planner and `ADMIN_TARGETS` exist twice until the old part
goes. Today `tests/services-rust.sh` checks one direction only: every target of `services.py` is an admin page in the program too.
Stage 1 adds the other direction, and its fixtures run against both planners. A change to a guard then has to change both in one
pull request. Before `services.py` is removed, `pkg_app.py` needs another source for the list.

## Not in this plan

- **The providers stay shell scripts.** A variant is a script by the contract of the `reverse-proxy` capability. Porting them, with
  `gateway_render.py`, changes that contract and gets its own plan.
- **Gateway setup** (`gateway plan`, `start`) opens firewall ports and rebuilds: its own plan.
- `proxy login` and `key` handle secrets and stay as they are until the providers move.
- `declare-known` was meant to live for one release only; removing it is a separate small change.

## Testing on a real server

#1438 asks to check today's behaviour on a real server before porting, because fixtures record today's bugs too. That was not done
for the reads already ported. Not tested on hardware yet. Proposed:

- Before stage 2: run `hs sys services plan`, `hs sys services routes` and `hs sys services local-routes` on the server and compare
  them with what the proxy's own page shows. Differences become issues or fixtures.
- After stage 3: the same three commands and their scripts give the same lines.
- Before stage 5 is merged: a dry run of `apply` on the server lists the same routes from both.
- After stage 5: one test service is published, changed and removed.

## Decisions for the owner

| # | Question | Recommendation |
| --- | --- | --- |
| 1 | Providers: keep as scripts, or port in the same work? | Keep: less code moves next to public access |
| 2 | Keep the Python planner as the way back for one release? | Yes, as ADR 0035 asks, with the shared fixtures |
| 3 | Gateway setup in this work? | No, its own plan |
| 4 | How far in 0.16? | Stages 1 to 4; stage 5 after the server run of stage 3 |
