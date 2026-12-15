# 0007: `develop` for work, `main` for releases, signed tags

Status: Accepted (2026-11-10)
Issue: hobnix/server#213 (epic #207). Records the branch model in CLAUDE.md and docs/dev-environment.md ("Branches and releases").

## Context

- Before this model every server followed `main` through `hs update` (`git pull --ff-only`, scripts/update.sh), and `main` also received
  every merged change (docs/PLAN-channels.md, "Problem").
- A server runs the repository as root and installs packages from other repositories, so what a server pulls must be a version somebody
  decided to release.
- The same model applies to hobnix/server, hobnix/recipes and hobnix/extensions.

## Decision

1. **`develop` is the default branch.** Feature and fix branches start from it and pull requests target it. It holds the next release.
2. **`main` holds released code only.** It takes nothing but a release pull request (develop into main, **merge commit, no squash**, so
   `develop` stays an ancestor of `main`) and hotfix pull requests. It is protected: no direct pushes, force pushes or deletion.
3. **A release is a signed tag `vX.Y.Z` on `main`.** Core: `git tag -s`. Package repositories: `scripts/dev/release.sh`, which refuses unless
   the checkout is on `main`, clean and equal to `origin/main`. The tag on the core builds the installer ISO.
4. **A hotfix** branches from `main`, goes into `main` and is tagged; `main` is then merged back into `develop`.
5. **The primary checkout stays on `main`.** Work happens in worktrees (guard: scripts/dev/guard-primary-checkout.sh).
6. **Update channels sit on top** (docs/PLAN-channels.md): `stable` follows the newest signed tag on `main`, `beta` a signed prerelease tag cut
   from the milestone branch `X.Y` (owner decision 2026-11-13; first written as `develop`; changed again 2026-12-15, see the note below), `edge` the head of `develop`. Stable is the default.

## Amendment (issue #233, owner decision 2026-11-10): milestone branch, no release branch

- **There is no `release/*` branch.** `develop` is the release candidate: while a release is tested only fixes go into `develop`; the release
  is a pull request `develop` -> `main` (merge commit) -> signed tag -> `main` merged back into `develop`. Beta tags are cut from `develop`
  (rule 6). *Changed by the owner 2026-11-13: a beta `vX.Y.Z-beta.N` is cut from the milestone branch `X.Y`, because `develop` holds the release
  being tested; the beta ships the ISO and is a GitHub prerelease.*
- **One milestone is released at a time; the next may be built on its own long-lived branch `0.N`.** `develop` is merged into it after every
  change (merge commit); it never lacks anything `develop` or `main` has. Right after the tag of the release before it, `main` is merged back
  into `develop` and the milestone branch is merged into `develop`, then deleted. *Changed by the owner 2026-11-27: the branch is not
  deleted then, because betas are cut only from it; its first beta may be tagged before the merge into `develop`. It is kept until `X.Y.0`
  is released, and `develop` is synced into it before each later beta.*
- **A hotfix is merged back** into `develop` and the open milestone branch.
- `main` takes merge commits only; the rulesets for the milestone branches are proposals for the owner.
- Runbook and script: docs/RELEASE-PROCESS.md, `scripts/dev/release-core.sh`.

## Note, 2026-12-15: betas are cut from `develop` again

Changed by the owner on 2026-12-15: "if 0.15 is old, we can just cut the beta from develop and delete the 0.15 branch. the branches were only needed
because development proceeded too fast, now we are caught up". A beta `vX.Y.Z-beta.N` is cut from the tip of `develop` (`ci-ok` green on it, the
newest stable tag an ancestor, `docs/RELEASE-NOTES-X.Y.md` present). Stable releases are unchanged: a release pull request `develop` -> `main`, then a
signed tag. A milestone branch `X.Y` stays possible for when development must run ahead of a release; while `origin/X.Y` exists the betas of
that version are cut from it, as before. The milestone branches `0.12` to `0.14` are not touched. This note supersedes the 2026-11-13 and
2026-11-27 amendments for the case that no milestone branch exists.

## Consequences

- `develop` can be ahead of what servers run; only a tag moves servers. Releasing is a deliberate step with a signature.
- Hotfixes need the extra merge back into `develop`; forgetting it makes the next release pull request conflict.
- Merge commits on `main` keep the history readable but need the release pull request to be merged without squash.

## Open points

- Channel behaviour that is not built yet (installer ISO, `beta` mode of `release.sh`, the release key file) is tracked in docs/PLAN-channels.md.
