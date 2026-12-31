#!/usr/bin/env bash
# help: apply the config in /etc/nixos without pulling (nixos-rebuild switch)
# help.de: wendet die Konfiguration in /etc/nixos an, ohne vorher zu holen (nixos-rebuild switch)
# args: [--verbose]
# Started by `hs update`, a failed switch or a failed check afterwards (sshd running, Incus answering) goes back to the previous
# generation: on a terminal after asking, with --yes or without a terminal (timer, job) at once, with a push message.
# After a good switch the Git revision is written to /var/lib/hs/last-rebuild-rev (the health check compares it with the checkout).
# After that the health check (health-check.sh --keys) is watched for up to 5 minutes: a problem that was not there before the switch
# (config:* ignored) rolls back the same way; it ends early as soon as nothing new is left. --no-rollback skips both checks.
# Test knobs: HS_REPO, HS_STATE_DIR, HS_CURRENT_SYSTEM, HS_POST_WAIT, HS_POST_TRIES, HS_UPDATE_YES, HS_NO_ROLLBACK,
# HS_SQLITE_CHECK=0, HS_HEALTH_CHECK (script), HS_HEALTH_WINDOW (seconds, default 300), HS_HEALTH_INTERVAL (default 30).
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
. "$(dirname "$0")/lib/ui.sh"
. "$(dirname "$0")/lib/locked.sh"
. "$(dirname "$0")/lib/stamp.sh"
. "$(dirname "$0")/lib/machine.sh"
. "$(dirname "$0")/lib/capability.sh"
. "$(dirname "$0")/lib/internal-link.sh"
. "$(dirname "$0")/lib/setting.sh"
. "$(dirname "$0")/lib/event.sh"
. "$(dirname "$0")/lib/ilock.sh"
. "$(dirname "$0")/lib/job-guard.sh"

refuse_if_locked   # before any build (also with --verbose / nixos-rebuild options)
ilock_hold_for_switch   # also before --verbose; already held when `hs update` started this run
job_guard_switch rebuild   # JR19: never beside a job that must not be cut off

# A background job (systemd-run, started from the web interface) has no login environment: without NIX_PATH nix-build cannot find
# <nixpkgs/nixos> and the build ends with "file 'nixpkgs/nixos' was not found in the Nix search path". NixOS writes the value it
# gives every login shell into /etc/set-environment; take it from there.
if [ -z "${NIX_PATH:-}" ] && [ -r /etc/set-environment ]; then
  NIX_PATH=$(sed -n '/^export NIX_PATH=/{s/^export NIX_PATH="\(.*\)"$/\1/p;q}' /etc/set-environment)
  [ -n "$NIX_PATH" ] && export NIX_PATH
fi

# started by hs update (it sent "update started"): say how it ended, also when it stopped early
if [ -n "${HS_UPDATE_NOTIFY:-}" ]; then
  update_done() {
    local rc=$?
    if [ "$rc" -eq 0 ]; then
      local n=0 msg="\`hs update\` is done."
      if [ -n "${HS_UPDATE_FROM:-}" ]; then n=$(bash "$(dirname "$0")/changes.sh" --count --from "$HS_UPDATE_FROM" 2>/dev/null) || n=0; fi
      [[ $n =~ ^[0-9]+$ ]] || n=0
      [ "$n" -eq 0 ] || msg="$msg $n new change(s) in the changelog: \`hs changes\` or What's new in the web interface."
      event_emit update.finished "$(hostname)" "hs update is done"
      bash "$(dirname "$0")/notify.sh" --category ok "$(hostname): update finished" "$msg" low || true
    else
      # HOBNIX_BIN=/dev/null (also in push): after a failed update the installed program is older than these scripts and may not know
      # their subcommands, so notify.sh sends by itself
      event_emit update.failed "$(hostname)" "hs update stopped with an error" --payload "{\"exit\":$rc}"
      HOBNIX_BIN=/dev/null bash "$(dirname "$0")/notify.sh" --category problem "$(hostname): update failed" "\`hs update\` stopped with an error (exit $rc). Look at the console." high || true
    fi
  }
  trap update_done EXIT
fi

# The disks of the bulk array moved from /mnt/bulk/data-NN to /var/lib/hs/disks. bulk-mount.service is never restarted by a
# switch, so a running server moves them here: bulk-mount.sh mounts every disk at its new place, swaps the branches of /bulk under the running mount and lets
# go of the old mount points. Idempotent; at boot nothing is mounted yet, so nothing is moved. `back` does the reverse (after a rollback to the old scripts).
move_bulk_disks() {
  [ "$(cat "${HS_BULK_TYPE_FILE:-/etc/hs/bulk-type}" 2>/dev/null || echo zfs)" = snapraid ] || return 0
  local d
  if [ "${1:-}" = back ]; then
    for d in /var/lib/hs/disks/data-* /var/lib/hs/disks/parity-*; do
      mountpoint -q "$d" 2>/dev/null || continue
      # ilock_detach: the mergerfs daemons stay running and must not keep the instance lock
      HS_DISKS_ROOT=/mnt/bulk ilock_detach -- bash "$(dirname "$0")/bulk-mount.sh" >/dev/null 2>&1 || warn "The disks of the array could not be moved back to /mnt/bulk (hs pool bulk)"
      return 0
    done
    return 0
  fi
  for d in /mnt/bulk/data-* /mnt/bulk/parity-*; do
    mountpoint -q "$d" 2>/dev/null || continue
    [ ! -e "${HS_STATE_DIR:-/var/lib/hs}/detached/${d##*/}" ] || continue   # a detached disk lives there on purpose
    ilock_detach -- bash "$(dirname "$0")/bulk-mount.sh" >/dev/null 2>&1 || warn "The disks of the array could not be moved to /var/lib/hs/disks (hs pool bulk)"
    return 0
  done
}

# A typo or a wrong type in machine.toml: one readable line instead of a Nix trace
config_check() {
  [ -f "$(machine_file)" ] || return 0
  HS_QUIET_OK=1 bash "$(dirname "$0")/machine-sync.sh" check || exit 1
}

# bulkType is chosen at install time: a rebuild would switch /etc/hs/bulk-type and the whole /bulk layout (ZFS pool vs. disks with
# parity) under a running server. Refuse the change; the way is a reinstall (docs/storage-and-disks.md).
bulk_type_check() {
  local now want
  [ -f "$(machine_file)" ] || return 0
  machine_has pools && return 0   # with a pools line the kind of each pool is its own row; bulkType is not used any more
  now=$(cat "${HS_BULK_TYPE_FILE:-/etc/hs/bulk-type}" 2>/dev/null || true)
  [ -n "$now" ] || return 0
  want=$(machine_get bulkType 2>/dev/null || true)
  want=${want:-zfs}
  [ "$want" != "$now" ] || return 0
  warn "$(t 'machine.toml says bulkType = "%s", but this server was installed with "%s".' "$want" "$now")"
  note "$(t 'The layout of /bulk cannot be switched by a rebuild. Set bulkType back to "%s", or reinstall the server.' "$now")"
  exit 1
}

# The configuration imports the pool fast. After a lost system disk it is on the disks but not imported yet (the rebuild imports it),
# so a missing pool only warns: the rebuild goes on and may fail on zfs-import-fast when no such pool exists.
fast_check() {
  local role
  [ "${HS_FAST_CHECK:-1}" = 1 ] || return 0
  command -v zpool >/dev/null 2>&1 || return 0
  # the intended state: /etc/hs/capabilities is only written by the first rebuild, so the role in machine.toml counts too
  role=$(machine_get role 2>/dev/null || true)
  capability_on storage || [ "${role:-homeserver}" = homeserver ] || return 0
  zpool list -H -o name fast >/dev/null 2>&1 && return 0
  { zpool import 2>/dev/null || true; } | grep -Eq '^[[:space:]]*pool:[[:space:]]*fast[[:space:]]*$' && return 0
  warn "$(t 'The configuration imports the pool fast, but no such pool is imported or found on the disks. The rebuild may fail on zfs-import-fast.')"
  note "$(t 'If this server never had it, create it: hs pool fast add (SSD pool; see docs/storage-and-disks.md)')"
  return 0
}

# Since the `gpu` setting exists, a graphics driver is only installed when machine.toml says so.
# A server that had the NVIDIA driver before would lose it silently: say so before the rebuild.
gpu_check() {
  local v found="" f=/etc/nixos/machine.nix
  if [ -f "$(machine_file)" ]; then
    machine_has gpu && return 0
  else
    [ -r "$f" ] || return 0
    # an old machine.nix: a gpu line that is not a comment
    grep -v '^[[:space:]]*#' "$f" | grep -Eq '(^|[^A-Za-z0-9_])gpu[[:space:]]*=' && return 0
  fi
  for v in /sys/class/drm/card*/device/vendor; do
    [ -r "$v" ] || continue
    case "$(cat "$v")" in 0x10de) found="nvidia" ;; esac
  done
  [ -n "$found" ] || return 0
  warn "An NVIDIA card is built in, but machine.toml has no gpu line. The driver would be removed."
  note "Add to /etc/nixos/machine.toml:   gpu = \"nvidia\"    (several: gpu = [\"nvidia\", \"intel\"])"
  if [ -t 0 ] && [ -t 1 ]; then confirm "Rebuild anyway?" || exit 1; fi
}

# What the rebuild switched to: the Git revision of the checkout, for the health check ("running system = checkout?").
write_stamp() {
  local repo=${HS_REPO:-/etc/nixos} dir=${HS_STATE_DIR:-/var/lib/hs} rev dirty=0 old_rev prev
  # the machine.toml this build used: `hs sys rebuild pending` lists what differs from it (the staged changes)
  { mkdir -p "$dir" && cp -p "${HS_MACHINE_FILE:-$repo/machine.toml}" "$dir/machine.toml.built"; } 2>/dev/null || true
  [ -e "$repo/.git" ] || return 0
  rev=$(git -c safe.directory="$repo" -C "$repo" rev-parse HEAD 2>/dev/null) || return 0
  [ -z "$(git -c safe.directory="$repo" -C "$repo" status --porcelain --untracked-files=no 2>/dev/null)" ] || dirty=1
  mkdir -p "$dir" 2>/dev/null || return 0
  # prev = the revision before the last change of rev (what `hs changes` measures "new" from)
  old_rev=$(stamp_get rev); prev=$(stamp_get prev)
  { [ -z "$old_rev" ] || [ "$old_rev" = "$rev" ]; } || prev=$old_rev
  { printf 'rev=%s\nprev=%s\ndirty=%s\nmachine=%s\ntime=%s\n' "$rev" "$prev" "$dirty" "$(config_fingerprint "$repo")" "$(date +%s)" > "$dir/last-rebuild-rev.tmp" \
    && mv "$dir/last-rebuild-rev.tmp" "$dir/last-rebuild-rev"; } 2>/dev/null || true
}

# The core (pkgs/hobnix.nix) is built with the SQLite of this server's channel and does not write with the WAL-reset bug: its tests then fail
# the build after many minutes, and `hs update` does not move the channel. Same rule as has_wal_reset_fix in rust/hobnix-core/src/db.rs.
# A version that cannot be read is not judged: the build decides.
sqlite_check() {
  local version number
  [ "${HS_SQLITE_CHECK:-1}" = 1 ] || return 0
  version=$(nix-instantiate --eval -E '(import <nixpkgs> {}).sqlite.version' 2>/dev/null) || return 0
  version=${version//\"/}
  [[ $version =~ ^([0-9]+)\.([0-9]+)\.([0-9]+) ]] || return 0
  number=$(( 10#${BASH_REMATCH[1]} * 1000000 + 10#${BASH_REMATCH[2]} * 1000 + 10#${BASH_REMATCH[3]} ))
  if (( number >= 3051003 || (number >= 3050007 && number <= 3050999) || (number >= 3044006 && number <= 3044999) )); then return 0; fi
  warn "$(t 'The NixOS channel of this server is too old: it has SQLite %s, and Hobnix needs 3.51.3 or later.' "$version")"
  note "$(t 'Update the channel (this updates all system packages):  sudo nix-channel --update')"
  note "$(t 'Then build:  sudo hs rebuild')"
  fail "$(t 'Nothing was built: the system runs as before.')"
}

# --verbose (or any other option of nixos-rebuild): show everything it prints
if [ $# -gt 0 ]; then
  [ "$1" != --verbose ] || shift
  case " $* " in *" --dry-run "*|*" --help "*|*" -h "*) ;; *) sqlite_check; incus_unblock_for_switch ;; esac   # those switch nothing
  nixos-rebuild switch "$@"   # no exec: the EXIT trap above must still run
  move_bulk_disks
  write_stamp
  exit
fi

# ── Safety net of `hs update` ──
cur_system=${HS_CURRENT_SYSTEM:-/run/current-system}
rollback_enabled() { [ -n "${HS_UPDATE_NOTIFY:-}" ] && [ -z "${HS_NO_ROLLBACK:-}" ]; }
asks_first() { [ -z "${HS_UPDATE_YES:-}" ] && { { [ -t 0 ] && [ -t 1 ] && [ -z "${HS_CALLER:-}" ]; } || [ -n "${HS_GUIDED_TTY:-}" ]; }; }
push() { HOBNIX_BIN=/dev/null bash "$(dirname "$0")/notify.sh" --category problem "$(hostname): $1" "$2" high || true; }
failed_units() { { systemctl --failed --plain --no-legend 2>/dev/null || true; } | awk '{print $1}' | sort; }

# post_check: the system still does what it must to be reachable (sshd running, Incus answering). Prints what is wrong
# and returns 1; tries a few times, services may still be coming up. Units that failed since the switch only get a warning.
post_check_once() {
  local bad=""
  if systemctl cat sshd.service >/dev/null 2>&1 && ! systemctl is-active --quiet sshd.service; then bad="${bad}sshd is not running; "; fi
  if systemctl cat incus.service >/dev/null 2>&1 && ! timeout 30 incus list -c n -f csv >/dev/null 2>&1 </dev/null; then bad="${bad}Incus does not answer; "; fi
  [ -z "$bad" ] || { echo "${bad%; }"; return 1; }
}
post_check() {
  local i out="" tries=${HS_POST_TRIES:-4}
  for ((i = 1; i <= tries; i++)); do
    out=$(post_check_once) && return 0
    [ "$i" -eq "$tries" ] || sleep "${HS_POST_WAIT:-5}"
  done
  echo "$out"; return 1
}

# health_keys: the keys of the problems the health check finds now (sorted; config:* left out, it follows the stamp that is written later)
health_keys() { { bash "${HS_HEALTH_CHECK:-$(dirname "$0")/health-check.sh}" --keys 2>/dev/null || true; } | { grep -v '^config:' || true; } | sort -u; }
# health_new <keys before>: watches for up to HS_HEALTH_WINDOW seconds and ends as soon as nothing new is left. Prints the new keys that
# are still there at the end and returns 1; returns 0 when clean. Never while the storage is locked (everything is down then).
health_new() {
  local before=$1 end new="" interval=${HS_HEALTH_INTERVAL:-30}
  end=$(( $(date +%s) + ${HS_HEALTH_WINDOW:-300} ))
  while :; do
    storage_locked && return 0
    new=$(comm -13 <(printf '%s\n' "$before") <(health_keys) | sed '/^$/d' | tr '\n' ' ')
    [ -n "$new" ] || return 0
    [ "$(date +%s)" -lt "$end" ] || break
    sleep "$interval"
  done
  echo "${new% }"; return 1
}

rollback_now() {   # rollback_now <what went wrong>
  warn "$1"
  if asks_first && ! confirm "Go back to the previous generation now?"; then
    note "Later: sudo nixos-rebuild switch --rollback"
    event_emit update.rollback-skipped "$(hostname)" "The system was left as it is"
    push "update not rolled back" "$1. The system was left as it is."
    return 1
  fi
  if SPIN_TAIL=30 spin "Going back to the previous generation" nixos-rebuild switch --rollback; then
    move_bulk_disks back
    ok "Rolled back to the previous generation"
    event_emit update.rolled-back "$(hostname)" "The previous generation is running again"
    push "update rolled back" "$1. The previous generation is running again."
  else
    warn "The rollback failed too. By hand: sudo nixos-rebuild switch --rollback"
    event_emit update.rollback-failed "$(hostname)" "Going back to the previous generation failed"
    push "ROLLBACK FAILED" "$1, and going back failed as well. Log in and run: sudo nixos-rebuild switch --rollback"
  fi
  return 0
}

# The internal link of Incus must not take addresses this server already reaches (capabilities/incus/NOTES.md); nothing is built then.
link_check() {
  local role subnet hits line
  [ "${HS_LINK_CHECK:-1}" = 1 ] || return 0
  role=$(machine_get role 2>/dev/null || true)
  capability_on incus || [ "${role:-homeserver}" = homeserver ] || return 0
  subnet=$(link_subnet_wanted); [ -n "$subnet" ] || return 0
  if hits=$(link_overlaps "$subnet"); then
    warn "$(t 'The internal link of Incus (%s) overlaps a network this server uses:' "$subnet")"
    while IFS= read -r line; do note "$line"; done <<< "$hits"
    fail "$(t 'Set incusInternalSubnet in /etc/nixos/machine.toml to a free private /29 (for example 10.250.0.0/29), then rebuild.')"
  fi
}

# Every capability that is on is a part of the core or an installed package, and a package with a Nix module is vendored and matches its lock
# (docs/PLAN-capabilities-repo.md, Q3). For a vendored package the evaluation would stop with an error anyway; this says the same in plain words, before
# anything is built. A name that is nowhere (for example games or posters, which live in hobnix/extensions) is only named: the build ignores it.
vendor_check() {
  local out line name problem cmd rc=0 caps
  mapfile -t caps < <(capability_list)
  out=$(python3 "$(dirname "$0")/pkg.py" vendor-verify ${caps[@]+"${caps[@]}"} 2>/dev/null) || rc=$?
  [ -n "$out" ] || return 0   # nothing found, or the check itself could not run (no pkg.py beside this script): the evaluation still checks the hashes
  while IFS=$'	' read -r name problem cmd; do
    [ -n "$name" ] || continue
    warn "$(t '%s %s.' "$name" "$problem")"
    note "$(t 'Fix it with: %s' "$cmd")"
  done <<< "$out"
  [ "$rc" -eq 0 ] && return 0
  fail "$(t 'Nothing was built: a part that is switched on is not in place.')"
}

# The rebuild failed after `hs pkg update` replaced a vendored package: offer (plan first, then the name) to put the previous copy and lock back
# (docs/PLAN-capabilities-repo.md, Q6). Only when the lock.previous is newer than the last good rebuild, so an old one never comes up again.
rollback_offer() {
  local pk lp stamp cands name now before
  pk="$(dirname "$0")/pkg.py"; [ -f "$pk" ] || return 0
  lp="${HS_NIXOS_DIR:-/etc/nixos}/vendor/capabilities.lock.previous"
  [ -f "$lp" ] || return 0
  stamp="${HS_STATE_DIR:-/var/lib/hs}/last-rebuild-seconds"
  [ ! -f "$stamp" ] || [ "$lp" -nt "$stamp" ] || return 0
  cands=$(python3 -I "$pk" rollback-candidates 2>/dev/null) || return 0
  [ -n "$cands" ] || return 0
  warn "$(t 'The build failed after a package update. Put the previous release back?')"
  while IFS=$'	' read -r name now before; do
    [ -n "$name" ] || continue
    note "$(t '%s: %s goes back to %s (its copy in vendor/ and the lock line)' "$name" "$now" "$before")"
  done <<< "$cands"
  [ -t 0 ] || { note "$(t 'No terminal: nothing was changed. Run: hs pkg rollback <name>')"; return 0; }
  while IFS=$'	' read -r name now before; do
    [ -n "$name" ] || continue
    confirm_name "$name" "$(t 'the package')" || { note "$(t 'Left as it is.')"; continue; }
    python3 -I "$pk" rollback "$name" >/dev/null && ok "$(t '%s is back at %s: run hs rebuild' "$name" "$before")" || warn "$(t '%s could not be put back.' "$name")"
  done <<< "$cands"
}

generation() { { readlink /nix/var/nix/profiles/system 2>/dev/null || true; } | sed -n 's/^system-\([0-9]*\)-link$/\1/p'; }

config_check
bulk_type_check
fast_check
gpu_check
link_check
vendor_check
sqlite_check

[ -z "${HS_JOB_ID:-}" ] || [ -n "${HS_STEP_TOTAL:-}" ] || steps 1   # a rebuild job without the update in front: step 1 of 1
step "Rebuild"
before=$(readlink -f "$cur_system")
gen_before=$(generation)
failed_before=""
health_before=""
if rollback_enabled; then failed_before=$(failed_units); health_before=$(health_keys); fi
# the build prints hundreds of lines; they matter only when it fails
t_build=$(date +%s)
incus_unblock_for_switch   # after every check that can refuse; the switch starts Incus under this run's lock
SPIN_TAIL=60 spin "Building the system and switching to it (after big changes: many minutes)" nixos-rebuild switch || {
  if rollback_enabled; then
    # a failed build changes nothing; a switch that broke half way has already moved the running system
    if [ "$(readlink -f "$cur_system")" != "$before" ]; then
      rollback_now "The switch failed after it had started" || true
    else
      note "Nothing was switched: the system runs as before."
    fi
  fi
  rollback_offer || true
  next_step "hs rebuild --verbose"
  exit 1
}
after=$(readlink -f "$cur_system")
# how long the build took, so `hs sys config ... plan` can say "the last rebuild took about N min"
{ printf '%s
' "$(( $(date +%s) - t_build ))" > "${HS_STATE_DIR:-/var/lib/hs}/last-rebuild-seconds"; } 2>/dev/null || true
move_bulk_disks

if rollback_enabled; then
  if ! why=$(post_check); then
    rollback_now "After the switch: $why" || true
    exit 1
  fi
  if ! storage_locked; then
    note "Watching the health check for new problems (up to 5 minutes)"
    if ! new_problems=$(health_new "$health_before"); then
      rollback_now "$(t 'After the switch the health check reports new problems: %s' "$new_problems")" || true
      exit 1
    fi
  fi
  new_failed=$(comm -13 <(printf '%s\n' "$failed_before") <(failed_units) | sed '/^$/d' | tr '\n' ' ')
  [ -z "$new_failed" ] || warn "$(t 'Units that failed since the switch: %s' "$new_failed")"
fi
write_stamp

# public route files follow the entrypoints (tunnel/direct) the new configuration has (best effort, only moves existing routes)
if capability_on gateway && [ "$(setting_get reverseProxy 2>/dev/null || true)" = traefik-public ]; then
  while IFS=$'	' read -r h m; do
    [ -n "$h" ] && [ "$m" != - ] || continue
    note "$(t '%s: public entrypoints now %s' "$h" "$m")"
  done < <(bash "$(dirname "$0")/providers/reverse-proxy/traefik-public.sh" refresh 2>/dev/null || true)
fi

if [ "$before" = "$after" ]; then
  ok "Nothing to change: the system already matches the configuration"
else
  if [ -z "$gen_before" ]; then ok "$(t 'Now running generation %s' "$(generation)")"
  else ok "$(t 'Now running generation %s (before: %s)' "$(generation)" "$gen_before")"; fi
  note "Back to the previous one, if something broke: sudo nixos-rebuild switch --rollback"
fi

# services that did not come up are reported by nixos-rebuild as warnings
problems=$(grep -E '^warning: the following units failed|^(Failed|failed) to (start|restart|reload)' <<<"$spin_out" || true)
if [ -n "$problems" ]; then
  warn "Some services had trouble:"
  sed 's/^/      /' <<<"$problems"
  note "Details: systemctl --failed"
fi

# a new kernel (or NVIDIA driver built for it) is only used after a restart
if [ "$(readlink -f /run/booted-system/kernel 2>/dev/null)" != "$(readlink -f /run/current-system/kernel 2>/dev/null)" ]; then
  warn "A new kernel is installed. It is used after a restart: sudo reboot"
fi

# the documentation pages follow the repo (the Docs page of the web interface, capability docs: webUi = true and webDocs not false)
if capability_on docs; then
  bash "$(dirname "$0")/docs-build.sh" --quiet >/dev/null 2>&1 || note "The documentation pages could not be rebuilt: hs docs build"
fi

elapsed_line
