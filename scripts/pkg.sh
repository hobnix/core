#!/usr/bin/env bash
# help: packages (recipes and extensions): list them with their version, see which have an update, check the manifests
# help.de: Pakete (Rezepte und Erweiterungen): mit Version auflisten, Updates sehen, die Manifeste prüfen
# args: secret set|list|remove | index build|validate|sign|verify|tree | --integrations [<name>] | --market | --cards | --market-cards | --show <name> [--repo R] | --history <name> [--repo R] | --asset <name> <file> [--repo R] | --states [--kind K] | --capabilities | --repos | --available | --updates [--waits] | integrations [<name>] | list [--all] [--kind recipe|extension|capability] | updates | validate | new <name> --template recipe|extension|capability [--dir <path>] | fetch | available | install <name> | update <name> | remove <name> [--dry-run] | rollback <name> | repo list|add|remove | --list
# A package is a recipe (packages/<name>/package.toml) or an extension (capabilities/<name>/package.toml) with a semver `version`
# (docs/PLAN-packages.md). This is step 1: the manifests of this repository only; repositories and `install` come later.
#   list        name, kind, version in the tree, version last applied here, who it is for; personal ones only with --all
#   --available what the repositories offer as data (hs sys pkg available): repo, package, kind, version, applied version (- = none)
#   --list      the same as data (hs sys pkg list): name, kind, version, installed (- = never), audience, title; every package
#   updates     the packages whose version in the tree is newer than the one last applied (`hs recipe <name>` applies a recipe)
#   validate    check every manifest (and that a recipe's header lines agree); lists the problems, exit 1 when there are any
#   new <name> --template recipe|extension|capability [--dir <path>] [--title <text>] [--title-de <text>]   write a package that passes the checks into a
#               checkout of a package repository (recipes/<name> or extensions/<name>, plus its index.toml entry); never overwrites (pkg_new.py)
#   repo list|add|remove   the package repositories: the two defaults (config/package-repos.toml) and the ones a person added. Adding one
#                          shows the address and the signer key(s) and asks to TYPE the repository's name (--confirm-name <name> without a terminal);
#                          releases must be signed (--key <allowed_signers file>); --unsigned is marked everywhere and asks twice
#   fetch [<repo>]         update the local clones, find the newest release tag whose signature verifies
#   available              what the repositories offer (from the last fetch)
#   install --core         fetch every package the core refers to by name (core = true in the index) or that was applied here, when it is not there yet
#   install <name> [--repo R] [--tag T]  fetch a package at the verified tag (T: only that one, else refused) into /var/lib/hs/packages/current (read-only, root-owned)
#   update <name> [--yes]  show what changed since the installed tag (it is code that runs as root), then install the new one
#   secret set <package> <name> | list [<package>] | remove <package> <name>
#                            the secrets a package declares (ADR 0057): a person sets the value (hidden prompt or stdin), nothing prints it
#   remove <name> [--dry-run] [--yes|--confirm-name <name>]
#                          uninstall a repository package: refused while it is switched on or another package that is on `requires` it
#                          (ADR 0009 rule 7). Shows what goes (the copy, its event declarations, its on/off marks) and what stays (containers
#                          and data, never deleted); --dry-run changes nothing; asks to type the name, or --yes / --confirm-name without a terminal
#   rollback <name> [--yes]  put the copy from before the last update back (previous/, and for a vendored package the old lock); then hs rebuild
#   install and update refuse a package whose `requires_core` is above this server's API level (also checked against package.toml, not only the index)
#   --states    the lifecycle stage (available|installed|on|running) and flags of every package as data (hs sys pkg states): name, kind, stage, flags
#               (comma list, - = none), repo, available, installed, instances, title; --kind K keeps one kind (ADR 0027, pkg_states.py)
# Test knobs: HS_PACKAGES_ROOT, HS_STATE_DIR, HS_LANG, HS_INCUS.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
. "$here/lib/ui.sh"
. "$here/lib/live.sh"
. "$here/lib/pkg-deps.sh"
export HS_BASH=${BASH:-bash}   # the bash that runs pkg-stage-check.sh for pkg_repo.py
py() { python3 -I "$here/pkg.py" "$@"; }
# >>> program first (ADR 0034). The lines of `py updates [--waits]` from the program when it is there (HOBNIX_BIN, else hobnix on the PATH): the
# program's answer is final, except when it did not run (126, 127), says it did nothing (75) or died (101 panic, or a signal: above 128): then the
# script below it answers. A read: nothing changed, so the way back is always safe.
updates_rows() {
  local bin=${HOBNIX_BIN:-$(command -v hobnix 2>/dev/null || true)} out rc=0
  if [ -n "$bin" ] && [ -x "$bin" ]; then
    out=$(HS_SCRIPTS=${HS_SCRIPTS:-$here} "$bin" pkg --updates "$@") || rc=$?
    case "$rc" in
      0) printf '%s' "$out"; return 0 ;;
      126|127|75|101) ;;
      *) [ "$rc" -gt 128 ] || return "$rc" ;;
    esac
  fi
  py updates "$@"
}
# <<< program first
# A coded refusal of pkg_repo.py (HS_PKG_REFUSAL = a file it writes "code TAB reason" to): shown the ADR 0028 way, through refuse_code
pkg_refusal_file() { HS_PKG_REFUSAL=$(mktemp); export HS_PKG_REFUSAL; }
pkg_refused() {
  local code reason
  [ -s "${HS_PKG_REFUSAL:-}" ] || { rm -f "${HS_PKG_REFUSAL:-}"; return 0; }
  IFS=$'	' read -r code reason < "$HS_PKG_REFUSAL"; rm -f "$HS_PKG_REFUSAL"
  # every code is a literal word, so tests/error-codes.sh can check it; it also fails when Python has a code without an arm here
  case "$code" in
    plan.changed) refuse_code plan.changed "$reason" ;;
    pkg.blueprint) refuse_code pkg.blueprint "$reason" ;;
    pkg.other-repo) refuse_code pkg.other-repo "$reason" ;;
    pkg.rows) refuse_code pkg.rows "$reason" ;;
    pkg.core-range) refuse_code pkg.core-range "$reason" ;;
    pkg.core-too-old) refuse_code pkg.core-too-old "$reason" ;;
    pkg.core-too-new) refuse_code pkg.core-too-new "$reason" ;;
    binary.shape) refuse_code binary.shape "$reason" ;;
    binary.path) refuse_code binary.path "$reason" ;;
    binary.target) refuse_code binary.target "$reason" ;;
    binary.duplicate) refuse_code binary.duplicate "$reason" ;;
    binary.missing) refuse_code binary.missing "$reason" ;;
    binary.unreferenced) refuse_code binary.unreferenced "$reason" ;;
    binary.hash) refuse_code binary.hash "$reason" ;;
    binary.exec) refuse_code binary.exec "$reason" ;;
    binary.arch) refuse_code binary.arch "$reason" ;;
    binary.unbuilt) refuse_code binary.unbuilt "$reason" ;;
    binary.runner) refuse_code binary.runner "$reason" ;;
    binary.drift) refuse_code binary.drift "$reason" ;;
    binary.table) refuse_code binary.table "$reason" ;;
    binary.undeclared) refuse_code binary.undeclared "$reason" ;;
    binary.sdk-pin) refuse_code binary.sdk-pin "$reason" ;;
    *) fail "$reason" ;;
  esac
}
# a change of the packages or the repositories changes what the web interface shows (Marketplace, repositories, recipes, parts): the live
# state reads those topics again after it succeeded (a fetch always: one repository may have failed while the others moved); never fails it
pkg_changed() { trap 'rc=$?; [ "$rc" -ne 0 ] || live_refresh event:pkg.changed; exit "$rc"' EXIT; }
# A package changed (update, rollback, install, remove): a running service of it, and one that uses an integration it offers (--providers),
# restarts to run the new code and load the keys again (ADR 0011: keys are read at start). Only active units, `--no-block` like `hs ext`.
# Never fails the command: the change has happened, a failed restart is a warning. pkg_services runs BEFORE a remove (the manifest is gone after).
pkg_services() { python3 -I "$here/lib/pkg_restart.py" "${HS_STATE_DIR:-/var/lib/hs}/packages/current" "$@" 2>/dev/null || true; }
# pkg_stamp <name>: what says a package changed (its record in installed.toml and its manifest); equal before and after = nothing was installed
pkg_stamp() {
  local st=${HS_STATE_DIR:-/var/lib/hs}
  { sed -n "/^\[package\.$1\]/,/^\[/p" "$st/packages/installed.toml"; cat "$st/packages/current/$1/package.toml"; } 2>/dev/null | cksum || true
}
pkg_restart() {   # pkg_restart <service package>...
  local n ctl=${HS_SYSTEMCTL:-systemctl}
  for n in "$@"; do
    "$ctl" is-active --quiet "hs-ext-svc@$n.service" 2>/dev/null || continue
    if "$ctl" restart --no-block "hs-ext-svc@$n.service" </dev/null >/dev/null 2>&1; then
      note "$(t "The service of '%s' restarts to run the changed package." "$n")"
    else
      warn "$(t "The service of '%s' did not restart: run hs ext restart %s" "$n" "$n")"
    fi
  done
}
pkg_restart_of() {   # pkg_restart_of <package> [--providers]: restart the services pkg_services names, one per line
  local s
  mapfile -t s < <(pkg_services "$@")
  pkg_restart ${s[@]+"${s[@]}"}
}

# the secrets of packages (ADR 0057): lib/pkg-secret.sh keeps them; a running service gets a changed value at its next start,
# so an active one is restarted after set and remove (S10)
pkg_secret() {
  local verb=${1:-}
  case "$verb" in
    set|remove)
      bash "$here/lib/pkg-secret.sh" "$@" || return
      pkg_restart "$2" ;;
    list|names) bash "$here/lib/pkg-secret.sh" "$@" ;;
    *) say "usage: hs pkg secret set <package> <name> | list [<package>] | remove <package> <name>"; return 1 ;;
  esac
}

case "${1:-list}" in
  secret) shift; pkg_secret "$@" ;;
  --list) py list --all ;;
  --market) py market ;;
  --cards) py cards ;;
  --market-cards) py market-cards ;;   # the lines of --market, an empty line, the lines of --cards (hs sys pkg fit reads both at once)
  blueprint) shift; py blueprint "$@" ;;   # list [lang] | show <name> [lang] | record <name> [later]: what hs blueprint reads (lib/pkg_blueprint.py)
  --show) shift; py show "$@" ;;
  --history) shift; py history "$@" ;;
  --asset) shift; py asset "$@" ;;
  --states)
    shift
    # the five inputs of the merge; one that fails is an empty file (the stage then comes from what is left)
    d=$(mktemp -d); trap 'rm -rf "$d"' EXIT
    py market >"$d/market" 2>/dev/null || : >"$d/market"
    bash "$here/parts.sh" --list >"$d/parts" 2>/dev/null || : >"$d/parts"
    bash "$here/parts.sh" --pending >"$d/pending" 2>/dev/null || : >"$d/pending"
    bash "$here/recipes-list.sh" --list >"$d/recipes" 2>/dev/null || : >"$d/recipes"
    ${HS_INCUS:-incus} list -f csv -c ns >"$d/running" 2>/dev/null || : >"$d/running"
    py states --market "$d/market" --parts "$d/parts" --pending "$d/pending" --recipes "$d/recipes" --running "$d/running" "$@" ;;
  --integrations|integrations)
    # what packages offer to each other ([integrations.<name>] in package.toml) from the packages that are there, with the state of the key file;
    # the key itself is never read here
    . "$here/lib/integration.sh"
    # HS_INTEGRATIONS_STRICT (set only by the watcher of a running service, lib/ext_service.py): an Incus query that is needed and fails makes the
    # listing fail, instead of leaving a provider out or its address at "-"
    if [ -n "${HS_INTEGRATIONS_STRICT:-}" ]; then on=$(integration_available_strict "${2:-}") || exit 1
    else on=$(integration_available); fi
    only=(); [ "$#" -lt 2 ] || only=(--only "$2")
    miss=$(mktemp); trap 'rm -f "$miss"' EXIT
    # {port} and {host} in an api_url are filled from the service record of the package ({host}: the address Incus reports for its instance);
    # what cannot be filled makes the field "-" and the human output says so
    found=$(py integrations "${only[@]}" --services "${HS_SERVICES_DIR:-${HS_STATE_DIR:-/var/lib/hs}/services.d}" --unresolved "$miss" $on)
    out=""
    while IFS=$'	' read -r n i s u f x h; do
      [ -n "$n" ] || continue
      ks=-; [ "$f" = "-" ] || ks=$(secret_state "$f")
      out+="$n"$'	'"$i"$'	'"$s"$'	'"$u"$'	'"$ks"$'	'"$x"$'	'"$h"$'
'
    done <<<"$found"
    if [ "$1" = "--integrations" ]; then printf '%s' "$out"
    elif [ -z "$out" ]; then note "No integrations offered."
    else { thead 'Package' 'Integration' 'Source' 'API' 'Key' 'More' 'Header'; printf '%s' "$out"; } | table; fi
    if [ "$1" != "--integrations" ]; then
      while read -r w; do [ -z "$w" ] || warn "$(t 'The API address of %s is not known (no port in its service record, or no single address of its instance: is it running?). It is shown as -.' "$w")"; done <"$miss"
    fi ;;
  --capabilities) py capabilities ;;
  --repos) py repo list ;;
  --updates) shift; py updates "$@" ;;   # the lines `hs pkg updates` shows as a table (the way back of updates_rows): name, applied, available; --waits: name, available, what it waits for
  --available) py available ;;   # the same as data (hs sys pkg available): repo, package, kind, version, applied version (- = none)
  list)
    shift
    rows=$(py list "$@")
    if [ -z "$rows" ]; then note "No packages."; exit 0; fi
    { thead 'Package' 'Kind' 'Version' 'Applied' 'For' 'What it is'; printf '%s\n' "$rows"; } | table
    bash "$here/pkg-refresh.sh" --warn || true   # no fetch for 3 days, or the index expired
    next_step "hs pkg updates" ;;
  updates)
    rows=$(updates_rows)
    waits=$(updates_rows --waits)
    if [ -z "$rows" ] && [ -z "$waits" ]; then ok "$(t 'Every package is up to date.')"; exit 0; fi
    if [ -n "$rows" ]; then { thead 'Package' 'Applied' 'Available'; printf '%s\n' "$rows"; } | table; fi
    while IFS=$'\t' read -r n v w; do
      [ -n "$n" ] || continue
      note "$(t '%s %s waits for core: it needs %s. Run: hs update' "$n" "$v" "$w")"
    done <<<"$waits"
    [ -z "$rows" ] || next_step "hs recipe <name>" ;;
  validate)
    rc=0; out=$(py validate) || rc=1
    while IFS=$'\t' read -r n p; do [ -z "$n" ] || warn "$n: $p"; done <<<"$out"
    # the rows a package may not carry (scripts/lib/registry-load.sh) are findings too: package TAB line TAB words TAB reason
    while IFS=$'\t' read -r n l w r; do [ -z "$n" ] || { warn "$n: row $w (line $l): $r"; rc=1; }; done < <(registry_refused)
    if [ "$rc" = 0 ]; then ok "$(t 'Every manifest is valid.')"; else exit 1; fi ;;
  index)    # the signed package index of a repository: what CI builds (pkg.py index, lib/pkg_index.py); build|validate|sign|verify|tree
    shift
    sub=${1:-}
    case "$sub" in
      build|validate|sign|verify|tree) ;;
      *) say "usage: hs pkg index build <checkout> --repo <id> --out <dir> | validate <index.json> | sign <index.json> --key-file <file> | verify <index.json> --signers <file> | tree <folder>"; exit 1 ;;
    esac
    if out=$(py index "$@" 2>&1); then
      while IFS=$'\t' read -r k v; do [ -z "$k" ] || kv "$k" "${v:-}"; done <<<"$out"
      ok "$(t 'Index %s done.' "$sub")"
    else
      while IFS= read -r l; do [ -z "$l" ] || warn "${l#error	}"; done <<<"$out"
      exit 1
    fi ;;
  new)
    shift
    name=${1:-}
    rc=0; out=$(py new "$@") || rc=$?
    if [ "$rc" -ne 0 ]; then
      line=$(sed -n 's/^error\t//p' <<<"$out"); code=${line%%$'\t'*}; detail=${line#*$'\t'}
      case "$code" in
        usage) say "usage: hs pkg new <name> --template recipe|extension|capability [--protocol shell|python|rust|rust-service] [--dir <path>] [--title <text>] [--title-de <text>] [--description <text>] [--icon ph:<name>] [--category <id>] [--app-version <text>] [--instances one|many]"; exit 1 ;;
        template) fail "$(t 'Unknown template %s: use recipe, extension or capability.' "$detail")" ;;
        name) fail "$(t 'The name %s is not allowed: lower case letters, digits and -, starting with a letter, at most 41 characters, and not list, enable or disable.' "$detail")" ;;
        title) fail "$(t 'A title is one line of at most 100 characters, without spaces at its ends.')" ;;
        field) fail "$(t 'The value of %s is not allowed: an icon like ph:image, a category of config/package-categories.toml, a short app version, one or many, shell, python, rust or rust-service for --protocol (extensions only), one short paragraph; a capability has no store fields.' "$detail")" ;;
        sdkpin) fail "$(t 'This core has no release tag and no git checkout to take the SDK from, so a Rust extension cannot be started here. Use a released core, or a checkout of the core repository.')" ;;
        notrepo) fail "$(t '%s is not a checkout of a package repository: it needs index.toml and the folder recipes/ (recipe), extensions/ (extension) or capabilities/ (capability). Use --dir <path>.' "$detail")" ;;
        exists) fail "$(t 'There is a package %s already (its folder or its index.toml entry); nothing was changed.' "$detail")" ;;
        *) fail "$(t 'The package could not be written (%s); nothing was left behind.' "$detail")" ;;
      esac
    fi
    folder=$(sed -n 's/^folder\t//p' <<<"$out"); name=$(basename "$folder"); index=$(sed -n 's/^index\t//p' <<<"$out")
    step "$(t 'New package %s' "$name")"
    kv "$(t 'Folder')" "$folder"
    while IFS= read -r f; do ok "$(t 'Created %s' "$f")"; done < <(sed -n 's/^file\t//p' <<<"$out")
    ok "$(t 'Added %s to %s' "$name" "$index")"
    while IFS= read -r f; do ok "$(t 'Created %s in the repository' "$f")"; done < <(sed -n 's/^repofile\t//p' <<<"$out")
    note "$(t 'It passes the checks as it is. Replace the example step or command with your own, then check again:')"
    next_step "python3 -I $here/pkg.py repo-check $(dirname "$index")" ;;
  fetch)
    shift
    trap 'live_refresh event:pkg.changed' EXIT
    hs_job_step 1 1 "Fetching the package repositories and checking their signatures"
    out=$(py fetch "$@") || rc=$?
    py repo migrate >/dev/null 2>&1 || true   # heals what a replaced repository left behind; never changes the exit code of the fetch
    { thead 'Repository' 'Release' 'Commit' 'Result'; printf '%s\n' "$out"; } | table
    exit "${rc:-0}" ;;
  available)
    rows=$(py available)
    if [ -z "$rows" ]; then note "Nothing yet: hs pkg fetch"; exit 0; fi
    { thead 'Repository' 'Package' 'Kind' 'Version' 'Applied'; printf '%s\n' "$rows"; } | table
    next_step "hs pkg install <name>" ;;
  remove)
    shift; pkg_changed
    . "$here/lib/capability.sh"
    name=""; dry=0; yes=0; confirmed=""
    while [ $# -gt 0 ]; do
      case "$1" in
        --dry-run) dry=1; shift ;;
        --yes) yes=1; shift ;;
        --confirm-name) confirmed=${2:-}; shift 2 ;;
        -*) fail "$(t 'Unknown option %s' "$1")"; exit 1 ;;
        *) [ -z "$name" ] || { say "usage: hs pkg remove <name> [--dry-run] [--yes | --confirm-name <name>]"; exit 1; }; name=$1; shift ;;
      esac
    done
    [[ "$name" =~ ^[a-z][a-z0-9-]{0,40}$ ]] || { say "usage: hs pkg remove <name> [--dry-run] [--yes | --confirm-name <name>]"; exit 1; }
    st=${HS_STATE_DIR:-/var/lib/hs}
    dir=$st/packages/current/$name
    [ -d "$dir" ] || { fail "$(t '%s was not installed from a repository.' "$name")"; exit 1; }
    mf() { sed -n "s/^$1[[:space:]]*=[[:space:]]*\"\(.*\)\"[[:space:]]*\$/\1/p" "$2/package.toml" 2>/dev/null | head -n1; }
    kind=$(mf kind "$dir")
    # what keeps it: it is switched on itself, or a package that is on requires it (ADR 0009 rule 7)
    deps=""
    if [ "$kind" != recipe ] && capability_on "$name"; then
      fail "$(t "'%s' is switched on: switch it off first." "$name")"; next_step "hs ext disable $name"; exit 1
    fi
    # names it directly or through an interface only it provides (scripts/lib/pkg-deps.sh); a second provider that is on lets it go, and is refused later
    deps=$(pkg_dependents "$name" | paste -sd' ' -)
    if [ -n "$deps" ]; then
      fail "$(t "'%s' cannot be removed: %s needs it." "$name" "$deps")"; next_step "hs ext disable ${deps%% *}"; exit 1
    fi
    if [ -n "$(bash "$here/lib/pkg-secret.sh" locked "$name")" ]; then
      fail "$(t "'%s' has secrets in the closed vault: they cannot be removed now." "$name")"; next_step "hs unlock"; exit 1
    fi
    step "$(t 'Remove package %s' "$name")"
    kv "$(t 'Version')" "$(mf version "$dir")"
    secrets=$(bash "$here/lib/pkg-secret.sh" names "$name" | paste -sd' ' -)
    [ -z "$secrets" ] || note "$(t 'Removed with it, the secrets: %s' "$secrets")"
    note "$(t 'Removed: the installed copy, its event declarations and its switch-on/off marks.')"
    note "$(t 'Stays: containers and data the package made (hs ct remove is for those).')"
    note "$(t 'To remove an app with its route and address and choose to keep or delete its data: the app catalog (Remove), or hs sys apps plan remove <instance>.')"
    if [ "$dry" = 1 ]; then
      note "$(t 'Nothing was changed (dry run).')"
      exit 0
    fi
    if [ -n "$confirmed" ]; then
      [ "$confirmed" = "$name" ] || { fail "$(t 'The name does not match.')"; exit 1; }
    elif [ "$yes" = 0 ]; then
      if [ -t 0 ]; then
        confirm_name "$name" "$(t 'the package')" || { fail "$(t 'Not removed.')"; exit 1; }
      else
        fail "$(t 'Removing needs a person at a terminal, --yes or --confirm-name <name>.')"; exit 1
      fi
    fi
    # the keys of its options become "retired" (hs config check says "unused", not "unknown"): written before the folder is gone
    PYTHONUTF8=1 "${HS_PYTHON:-python3}" "$here/schema-gen.py" overlay retire "$name" --packages "$st/packages/current" --out "$st/generated" >/dev/null \
      || warn "$(t 'The options of this package could not be remembered.')"
    mapfile -t svcs < <(pkg_services "$name" --providers)
    py remove "$name"
    bash "$here/lib/pkg-secret.sh" drop "$name"
    for o in on off; do
      f=$st/capabilities-$o
      [ -f "$f" ] || continue
      grep -vxF -- "$name" "$f" > "$f.tmp" || true
      mv "$f.tmp" "$f"
    done
    # a package that brought options or a capability row leaves none behind (ADR 0017 rule 16): the generated overlay is rewritten
    # without it, but only where an overlay exists already (nothing is created for a server that never had a capability package)
    if [ -f "$st/generated/capabilities.tsv" ]; then
      # exit 1 with only "<pkg>: option <key> is also defined by <x>" lines = the files were written, a package that clashes is left out
      if ! errs=$(PYTHONUTF8=1 "${HS_PYTHON:-python3}" "$here/schema-gen.py" overlay write --packages "$st/packages/current" --out "$st/generated" 2>&1 >/dev/null); then
        errs=$(printf '%s\n' "$errs" | tr -d '\r')
        if [ -n "$errs" ] && ! printf '%s\n' "$errs" | grep -qv ': option .* is also defined by '; then
          while IFS= read -r l; do note "$l"; done <<< "$errs"
        else
          warn "$(t 'The generated capability list could not be refreshed.')"
        fi
      fi
    fi
    ok "$(t 'Package %s removed.' "$name")"
    # the package's own service is off already (it had to be off); the ones that used an integration it offered restart without it
    keep=(); for s in ${svcs[@]+"${svcs[@]}"}; do [ "$s" = "$name" ] || keep+=("$s"); done
    pkg_restart ${keep[@]+"${keep[@]}"} ;;
  install)
    cmd=$1; shift
    pkg_changed; pkg_refusal_file
    stamp=$(pkg_stamp "${1:-}")
    if res=$(py "$cmd" "$@"); then
      rm -f "$HS_PKG_REFUSAL"
      if [ -z "$res" ]; then ok "$(t 'Done.')"; else while IFS= read -r l; do ok "$l"; done <<<"$res"; fi
      [ "$stamp" = "$(pkg_stamp "${1:-}")" ] || pkg_restart_of "${1:-}" --providers
    else pkg_refused; exit 1; fi ;;
  update)
    shift; pkg_changed; pkg_refusal_file
    stamp=$(pkg_stamp "${1:-}")
    if python3 -I "$here/pkg.py" update "$@"; then
      rm -f "$HS_PKG_REFUSAL"
      [ "$stamp" = "$(pkg_stamp "${1:-}")" ] || pkg_restart_of "${1:-}"
    else pkg_refused; exit 1; fi ;;
  rollback)
    # put the copy from before the last update back (plan first, the name to confirm); the rebuild is a separate step
    shift; name="${1:-}"; [ -n "$name" ] || fail "$(t 'Usage: hs pkg rollback <name>')"
    plan=$(py rollback "$name" --plan) || exit 1
    IFS=$'\t' read -r _ from to <<<"$plan"
    note "$(t '%s: %s goes back to %s (its copy in vendor/ and the lock line).' "$name" "$from" "$to")"
    [ "${2:-}" = --yes ] || confirm_name "$name" "$(t 'the package')" || fail "$(t 'Left as it is.')"
    pkg_changed
    py rollback "$name" >/dev/null || exit 1
    ok "$(t '%s is back at %s.' "$name" "$to")"
    pkg_restart_of "$name"
    next_step "hs rebuild" ;;
  repo)
    shift
    case "${1:-list}" in
      list)
        { thead 'Repository' 'Address' 'Signed' 'From'; py repo list; } | table ;;
      add)
        pkg_changed
        name=${2:-}; url=${3:-}; [ -n "$name" ] && [ -n "$url" ] || { say "usage: hs pkg repo add <name> <url> (--key <allowed_signers file> [--index <address>] | --unsigned) [--confirm-name <name>]"; exit 1; }
        shift 3; confirmed=""; extra=()
        while [ $# -gt 0 ]; do
          case "$1" in
            --confirm-name) confirmed=${2:-}; shift 2 ;;
            *) extra+=("$1"); shift ;;
          esac
        done
        step "$(t 'Package repository %s' "$name")"
        kv "$(t 'Address')" "$url"
        key=""; unsigned=false; index=""
        for ((i = 0; i < ${#extra[@]}; i++)); do
          [ "${extra[i]}" != --key ] || key=${extra[i + 1]:-}
          [ "${extra[i]}" != --index ] || index=${extra[i + 1]:-}
          [ "${extra[i]}" != --unsigned ] || unsigned=true
        done
        [ -z "$index" ] || kv "$(t 'Index')" "$index"
        if [ -n "$key" ] && [ -r "$key" ]; then
          while read -r line; do
            kv "$(t 'Signer')" "$(sed -E 's/^.*(ssh-[a-z0-9]+|ecdsa-sha2-[a-z0-9]+|sk-[a-z0-9@.-]+) /\1 /' <<<"$line" | ssh-keygen -lf /dev/stdin 2>/dev/null || echo "$line")"
          done < <(grep -v '^#' "$key" | grep -v '^[[:space:]]*$')
        fi
        if $unsigned; then
          danger "$(t 'UNSIGNED: anyone who controls this address can run code on this server as root.')"
        fi
        danger "$(t 'Packages run as root. Only add a repository you trust.')"
        if [ -n "$confirmed" ]; then
          [ "$confirmed" = "$name" ] || { fail "$(t 'The name does not match.')"; exit 1; }
        elif [ -t 0 ]; then
          confirm_name "$name" "$(t 'the repository')" || { fail "$(t 'Not added.')"; exit 1; }
          if $unsigned; then confirm_name "$name" "$(t 'the repository, again: it is unsigned')" || { fail "$(t 'Not added.')"; exit 1; }; fi
        else
          fail "$(t 'Adding a repository needs a person at a terminal, or --confirm-name <name>.')"; exit 1
        fi
        py repo add "$name" "$url" "${extra[@]}" && ok "$(t 'Repository %s added.' "$name")" && next_step "hs pkg fetch $name" ;;
      remove) shift; pkg_changed; py repo remove "${1:-}" && ok "$(t 'Repository removed.')" ;;
      migrate)
        # installed packages of a repository that a default one replaced move to it (docs: hs pkg repo); --dry-run shows what would change
        shift; dry=""; [ "${1:-}" != --dry-run ] || dry=--dry-run
        lines=$(py repo migrate ${dry:+"$dry"}) || exit 1
        [ -z "$dry" ] || step "$(t 'Packages that would move to the replacing repository')"
        moved=0
        while IFS=$'	' read -r kind pname old new; do
          [ -n "$kind" ] || continue
          case "$kind" in
            migrated) moved=$((moved + 1)); kv "$pname" "$old -> $new" ;;
            unmoved) note "$(t '%s is no longer in a default repository: it stays installed and gets no updates.' "$pname")" ;;
            ambiguous) note "$(t '%s is listed by several repositories (%s): it stays as it is. Name one: hs pkg install %s --repo <name>' "$pname" "$new" "$pname")" ;;
            waits) note "$(t '%s: repository %s has no index yet. It runs again with the next hs pkg fetch.' "$pname" "$new")" ;;
          esac
        done <<<"$lines"
        if [ "$moved" -gt 0 ] && [ -z "$dry" ]; then pkg_changed; ok "$(t '%s package(s) moved to their new repository.' "$moved")"
        elif [ "$moved" -eq 0 ]; then note "$(t 'No package has to move.')"; fi ;;
      *) say "usage: hs pkg repo list | add <name> <url> (--key <file> | --unsigned) | remove <name> | migrate [--dry-run]"; exit 1 ;;
    esac ;;
  *) say "usage: hs pkg list [--all] [--kind recipe|extension|capability] | updates | validate | new | fetch | available | install | update | remove | repo"; exit 1 ;;
esac
