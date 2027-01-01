# Trusted release keys

One file per default repository: `<repository name>.allowed_signers`, in the format of `ssh-keygen -Y verify` (`principal namespaces="git"
ssh-ed25519 AAAA...`). `hs pkg` installs only from release tags (`v1.2.3`) whose SSH signature verifies against these keys. A repository
without its file here is not used. Rotating a key = a commit here (the core is reviewed like everything else). Keys of repositories a
person adds with `hs pkg repo add` live on that server only (`/var/lib/hs/packages/keys/`).

Make a release: `git tag -s v1.2.0 -m "recipes 1.2.0"` with `gpg.format = ssh` and `user.signingkey` set.

## Who may sign, and how a key is replaced

- **Who signs.** Releases of `hobnix/recipes` and `hobnix/extensions` are signed by the maintainer with the release key (an ed25519 key kept
  apart from the keys used to log in anywhere). Its public part is in `recipes.allowed_signers` and `extensions.allowed_signers` here. Each file
  holds one line per key that may sign: `principal namespaces="git" ssh-ed25519 AAAA...`.
- **How a release is made.** In the checkout of the package repository, on `main`: `bash <core>/scripts/dev/release.sh [patch|minor|major]`.
  It signs the next `vX.Y.Z`, checks the signature against the file here and pushes the tag. A server installs only a tag that verifies
  against the file in its own `/etc/nixos`, so a stolen GitHub account alone cannot get code onto a server.
- **Replacing a key** (planned, or after a loss). The order matters, because a server learns about a key only through `hs update` of the core:
  1. Add the new public key as an extra line in the `.allowed_signers` file(s) here, keep the old one, merge, and let the servers run `hs update`.
  2. Only then sign new package tags with the new key.
  3. Later, remove the old line in another commit (servers that never updated in between can no longer fetch until they do).
  A key that may have leaked is removed in the same commit that adds its successor; packages are re-released with the new key afterwards.
- **Keys you add yourself.** `hs pkg repo add <name> <url> --key <file>` keeps the key of that repository on that server only
  (`/var/lib/hs/packages/keys/`); it never changes this folder.

## The core: `server.allowed_signers`

`hs update` on the `stable` and `beta` channels checks the signature of the release tag of the core itself (`git tag -v`) against
`server.allowed_signers` in this folder, in the same format as the other files. The file holds the release key (and the `release-ci` key, below).
A server does not check a tag against the file in its checkout but against a root-owned copy of it, `/etc/hs/trusted-keys/server.allowed_signers`
(ADR 0047). A server whose copy is missing or holds no key refuses to move onto any tag. Servers without a release tag, and the `edge` channel, do not use it.

### The copy on the server

- **Created and renewed** by every rebuild (`hs rebuild`, and the rebuild at the end of `hs update`), from the file in `/etc/nixos`
  (`trusted-keys.nix`, part of `configuration.nix` and `install.nix`). A new install has it from its first boot. Nothing else writes it.
- **The first time.** The update that brings this change is still checked the old way, and its rebuild creates the copy.
- **At a key rotation** follow "Replacing a key" above: add the new line, release with the old key, let the servers update, only then sign with
  the new key. If an update stops before its rebuild (`--stop-on-new`, a package that does not suit, a failed build), the old copy stays: run
  `hs rebuild`.
- **What it does not cover.** A rebuild trusts the keys that are in the checkout then, also after a local edit or on the `edge` channel. A
  NixOS rollback brings back the copy of that generation, also a key that was removed since (`hs rebuild` from the current checkout renews it).
  Whoever can write `/etc/nixos` can change what root builds at the next rebuild: the copy protects the tag check, not the server against
  the owner of the checkout.
- **Only SSH signatures count.** The check does not let the configuration of the checkout choose the program that judges a signature.

Not tested on hardware yet.

The release workflow (`.github/workflows/release.yml`, docs/RELEASE-PROCESS.md "Release from GitHub") signs with a second key, principal `release-ci`, kept as a secret in the GitHub environment `release`. Its line is here, next to `release`; it is checked by the same `uc_verify`.

## The keys of the release workflows: `release-ci`

A release can also be cut from GitHub (Actions, the workflow `release` of each repository), so that it does not need the maintainer's
machine. The workflow signs with a key of its own, never with the maintainer's key:

- **One key per repository**, principal `release-ci`, as one more line of that repository's file here (`server`, `recipes`, `extensions`,
  `capabilities`). The maintainer's line stays: a release from the maintainer's machine keeps working, and both are checked the same way.
- **Where the private key is.** Only in the secret `RELEASE_SIGNING_KEY` of the GitHub environment `release` of that repository. The
  environment has a required reviewer and allows the branch `main` only, so the job that signs waits for the maintainer's approval.
- **Making one** (the maintainer, once per repository; the key has no passphrase because the workflow cannot type one):
  ```bash
  ssh-keygen -t ed25519 -N '' -C hobnix-release-ci -f release-ci
  ```
  The line for the file here is `release-ci namespaces="git" ` followed by the first two fields of `release-ci.pub`. Put the content of
  `release-ci` into the secret, then delete both files.
- **What this changes.** With the maintainer's key alone, a stolen GitHub account cannot get code onto a server. With a `release-ci` line,
  somebody who can run the workflow **and** pass the approval of the environment can sign for that repository. The guards are the approval,
  the checks the workflow runs before it signs, and that the key is one line that can be removed without touching the maintainer's key.
- **Replacing it** follows the order above: add the new line, merge, let servers run `hs update`, change the secret, release, remove the old
  line later.
- **A leaked or lost key.** Remove its line by a pull request at once and delete the secret. A server that updated afterwards refuses every
  tag signed with it, also the ones already published: release again (the next number) with the maintainer's key or a new one. A pushed tag
  is never moved or deleted.

The lines are added before the first release, because a server learns a key only through `hs update` of the core. The four `release-ci` lines
are in the files (2026-11-11), but no workflow has signed with such a key and no server has checked such a tag: **Not tested on hardware yet.**

## The index key of `hobnix/official`: `official.allowed_signers`

`hobnix/official` has no release tags. Its packages are listed in a signed `index.json` (docs/PLAN-registry.md), and the signature of that index is
what a server checks. The file `official.allowed_signers` holds one line, principal `index-ci`, with `namespaces="hobnix-index"` (not `git`):

- **Two uses, two namespaces.** A release-tag key (`namespaces="git"`) cannot sign an index and the index key cannot sign a release tag, even if a
  file lists both kinds of line. The verifier asks `ssh-keygen -Y find-principals` and `-Y verify -n hobnix-index`.
- **Where the private key is.** Only in the secret `INDEX_SIGNING_KEY` of the GitHub environment `index-signing` of `hobnix/official` (the
  environment allows the branch `main` only). It was made once, without a passphrase because the workflow cannot type one, apart from the release
  key. The public part is the line in the file here. The job that reads the secret is `sign` in the CALLER workflow of `hobnix/official` (it calls the action `.github/actions/index-sign` of the core), not a job of the reusable workflow.
- **Order.** The line is merged here and servers run `hs update` before the first signed index is published, because a server learns a key only
  through the core. Nothing uses the file until the repository row for `official` exists (the switch of #1074).
- **Replacing it** follows the order above: add the new line, merge, let servers run `hs update`, change the secret, then remove the old line in
  a later commit. A key that may have leaked is removed in the same commit that adds its successor.

No workflow has signed with this key yet and no server has verified an index with it: **Not tested on hardware yet.**

## The index key of `hobnix/community`: `community.allowed_signers`

Same rules as for official (namespace `hobnix-index`, private key only in the secret `INDEX_SIGNING_KEY` of the environment `index-signing` of
`hobnix/community`, main only), but a key of its own: a leak of one does not sign the other. One line, principal `index-ci-community`. The file
is here before the first community index is published, because a server learns a key only through the core.

No workflow has signed with this key yet and no server has verified an index with it: **Not tested on hardware yet.**
