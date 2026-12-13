#!/usr/bin/env bash
# help: (snapraid layout) update the parity now, or check part of the data with --scrub
# help.de: (Bauart snapraid) aktualisiert die Parität jetzt, oder prüft mit --scrub einen Teil der Daten
# args: [--force] [--force-uuid] [--scrub] [--no-mover]
# HS_SYNC_DONE=<file>: "synced" is written into it only when a sync really ran and finished (manage-pool.sh adopt --spare).
# shellcheck source-path=SCRIPTDIR
set -euo pipefail

here=$(dirname "$0")
. "$here/lib/ui.sh"
. "$here/lib/bulkpath.sh"
. "$here/lib/setting.sh"
. "$here/lib/parity.sh"
conf=${HS_SNAPRAID_CONF:-/var/lib/snapraid/snapraid.conf}
# A sync makes deletions permanent. Stop for a share when unusually many of its files vanished since the last
# sync (mistake, malware); --force runs it anyway. The limit is per share (hs share <share> parity limit):
# default max(syncMaxRemoved, syncMaxRemovedPercent % of the files). Folders left out of the parity do not count.

force=false
force_uuid=false
scrub=false
mover=true
while [ $# -gt 0 ]; do
  case "$1" in
    --force) force=true; shift ;;
    --force-uuid) force_uuid=true; shift ;;
    --scrub) scrub=true; shift ;;
    --no-mover) mover=false; shift ;;
    --plain) shift ;;   # ui.sh has read it already
    *) say "usage: hs pool bulk sync [--force] [--force-uuid] [--scrub] [--no-mover] [--plain]"; exit 1 ;;
  esac
done

if ! pool_snapraid >/dev/null; then
  ok "This server uses ZFS for /bulk: parity is always current, nothing to sync."
  exit 0
fi
grep -q '^parity ' "$conf" 2>/dev/null || fail "No parity disk yet (hs pool bulk add --role parity)."

# One sync, scrub, mover run or pool change at a time (the mover calls this script with the lock
# held). While `hs pool bulk` replaces or removes a disk, a timer run is skipped, not failed.
if [ -z "${HS_BULK_LOCKED:-}" ]; then
  . "$here/lib/bulklock.sh"
  # a parent that holds the lock through bulk_lock_wait (hs pool <pool> add --role adopt --spare) waits for this sync: run under its lock, never during the pause
  if bulk_held; then bulk_paused_exit; else bulk_lock_job 1800; fi
  export HS_BULK_LOCKED=1
fi

# A disk that was detached by hand is out of /bulk on purpose: no sync until it is attached again (the health check says so after 2 hours).
for f in "${HS_DETACHED_DIR:-/var/lib/hs/detached}"/*; do
  [ -f "$f" ] || continue
  warn "$(t '%s is detached. Not syncing until it is attached again (hs sys disk start attach %s).' "${f##*/}" "${f##*/}")"
  exit 0
done

# A disk that is out of the pool for a recovery (hs sys disk start <member> recover) is away on purpose too: skipped, not failed.
for f in "${HS_RECOVER_DIR:-/var/lib/hs/recovering}"/*; do
  [ -f "$f" ] || continue
  warn "$(t '%s is out of the pool for a recovery. Not syncing until it is given back (hs sys disk start %s recover-finish).' "${f##*/}" "${f##*/}")"
  exit 0
done

# A member that isn't mounted would look like "all its files were deleted".
# Syncing then would destroy the parity that can still restore it.
while read -r l; do
  [ -n "$l" ] || continue
  mountpoint -q "$(disk_dir "$l")" || {
    warn "$(t '%s is not mounted (disk failed or missing). Not syncing.' "${l#bulk-}")"
    note "Replace it with: hs pool bulk replace"
    exit 1
  }
done < <(cat "${HS_SNAPRAID_MEMBERS:-/var/lib/snapraid/members}" 2>/dev/null || true)   # the list manage-pool.sh checks before adopt --spare

if $scrub; then
  # 12% of the array, oldest-checked first: everything is re-read about every 2 months
  steps 1
  step "Scrub (a part of the data, the oldest checked first)"
  if SPIN_STREAM=1 SPIN_TAIL=3 spin "Checking the data (the lines below show where it is)" snapraid -c "$conf" scrub -p 12 -o 0; then
    tail -n 14 <<<"$spin_out" | trail
    # health-check.sh complains when no scrub has finished for two weeks
    mkdir -p "$(dirname "${HS_SCRUB_STATE:-/var/lib/hs/scrub.state}")" 2>/dev/null || true
    date +%s > "${HS_SCRUB_STATE:-/var/lib/hs/scrub.state}" 2>/dev/null || true
    ok "The check is done"
    exit 0
  fi
  fail "The check did not finish (see above)."
fi

# Uploads waiting in the SSD cache go to the disks first, so this sync covers them.
# A mover problem must not stop the parity update.
if $mover; then
  HS_FROM_SYNC=1 bash "$here/cache-mover.sh" || warn "The cache mover reported a problem (see above), syncing anyway."
fi

# disks taken out earlier (hs pool bulk remove) are dropped by this sync (-E: empty is intended)
removals=()
while read -r r; do [ -z "$r" ] || removals+=("$r"); done < <(cat "${HS_REMOVALS_FILE:-/var/lib/hs/removals}" 2>/dev/null || true)
sync_args=()
[ ${#removals[@]} -eq 0 ] || { sync_args=(-E); force=true; note "$(t 'Dropping the removed disk(s) from the parity: %s (files that moved count as removed here)' "${removals[*]}")"; }

diff=$(snapraid -c "$conf" diff 2>&1) || true
summary_removed=$(awk '$2 == "removed" { print $1 }' <<<"$diff" | tail -n1)
summary_removed=${summary_removed:-0}
[[ "$summary_removed" =~ ^[0-9]+$ ]] || summary_removed=0
# one "remove <path>" line per file, paths relative to the disk root: shares/<share>/<folder>/...
skiplist=$(parity_skipped | awk -F'\t' '{ print $1 "/" $2 "/" }')
rows=$(awk -v skip="$skiplist" '
  BEGIN { ns = split(skip, sk, "\n") }
  $1 == "remove" {
    all++
    path = $0; sub(/^remove +/, "", path)
    for (i = 1; i <= ns; i++) if (sk[i] != "" && index(path, sk[i]) == 1) next
    n = split(path, a, "/")
    if (a[1] == "shares" || a[1] == "sensitive") { s = a[1] "/" a[2]; f = (n > 3) ? a[3] : "-" }
    else { s = a[1]; f = (n > 2) ? a[2] : "-" }
    c[s "\t" f]++
  }
  END { for (k in c) print k "\t" c[k]; print "#all\t" all + 0 }' <<<"$diff")
parsed_all=$(awk -F'\t' '$1 == "#all" { print $2 }' <<<"$rows")
rows=$(grep -v '^#all' <<<"$rows" || true)
# removals that no line explains (an old SnapRAID prints only the summary) count as one anonymous share
if [ "$summary_removed" -gt "${parsed_all:-0}" ]; then rows+=$'\n'"-"$'\t'"-"$'\t'"$((summary_removed - parsed_all))"; fi
refused_rows=""
refused_shares=0
snaproot=$(snap_root)
while IFS=$'\t' read -r sh total; do
  [ -n "$sh" ] || continue
  mode=$(parity_limit_mode "$sh")
  case "$mode" in
    off) continue ;;
    default)
      limit=$(parity_limit_floor)
      if [ "$total" -gt "$limit" ]; then   # the percentage needs the file count: only counted when the floor is passed
        files=$(find "$snaproot/$sh" -type f 2>/dev/null | wc -l | tr -d ' ' || true)
        limit=$(parity_limit_default $(( ${files:-0} + total )))
      fi ;;
    *) limit=$mode ;;
  esac
  [ "$total" -gt "$limit" ] || continue
  refused_shares=$((refused_shares + 1))
  while IFS=$'\t' read -r cnt fld; do
    refused_rows+=$(printf '%s\t%s\t%s\t%s\t%s' "$sh" "$fld" "$cnt" "$limit" "$total")$'\n'
  done < <(awk -F'\t' -v s="$sh" '$1 == s { print $3 "\t" $2 }' <<<"$rows" | sort -rn | awk 'NR <= 8')
done < <(awk -F'\t' 'NF { c[$1] += $3 } END { for (s in c) print s "\t" c[s] }' <<<"$rows" | sort)
if [ "$refused_shares" -gt 0 ] && ! $force; then
  mkdir -p "$(dirname "$(parity_refused_file)")" 2>/dev/null || true
  printf '%s' "$refused_rows" > "$(parity_refused_file)" 2>/dev/null || true
  warn "$(t '%s files were removed since the last sync, in %s share(s) over their limit.' "$summary_removed" "$refused_shares")"
  { thead 'Share' 'Folder' 'Removed' 'Limit'; cut -f1-4 <<<"$refused_rows" | grep -v '^$' || true; } | table
  note "$(t 'Not syncing, so they can still be restored: snapraid -c %s fix -m' "$conf")"
  note "If the deletions are intended: hs pool bulk sync --force"
  note "Normal app work in a folder (downloads, unpacking)? hs share <share> parity skip <folder>, or hs share <share> parity limit <N>"
  exit 1
fi

# a sync can run for hours: spin shows SnapRAID's newest progress lines (percent, MB, speed, time left) while it
# runs, in a job or a log one line a minute; SnapRAID's own summary is printed afterwards
steps 1
step "Parity sync"
run_sync() { SPIN_STREAM=1 SPIN_TAIL=3 spin "Updating the parity (the lines below show where it is)" snapraid -c "$conf" sync "$@"; }
show_sync() { tail -n "${1:-14}" <<<"$spin_out" | trail; }
ok_sync=false
flags=()
for attempt in 1 2 3; do
  if run_sync ${flags[@]+"${flags[@]}"} "${sync_args[@]+"${sync_args[@]}"}"; then ok_sync=true; break; fi
  if grep -q "Unexpected data modification of a file without parity" <<<"$spin_out" && [[ " ${flags[*]-} " != *" --force-nocopy "* ]]; then
    # SnapRAID guessed that a file is a copy of another one (same name, size, timestamp: files that were
    # moved between disks, small marker files like Immich's .immich) and the content differed. No data is
    # at risk: the guess is switched off and the file gets its own parity.
    note "SnapRAID mistook a file for a copy of another one. Syncing again without that guess (--force-nocopy)."
    flags+=(--force-nocopy)
  elif grep -q "has unexpected zero size" <<<"$spin_out" && [[ " ${flags[*]-} " != *" --force-zero "* ]]; then
    # SnapRAID stops when a file that had content is empty now (it could be a crash victim). Log, lock and pid files
    # are emptied on purpose all the time (seafile.log after a rotation); for any other name the user decides.
    zero=$(sed -n "s/.*The file '\(.*\)' has unexpected zero size!.*/\1/p" <<<"$spin_out" | sort -u)
    if $force || ! grep -qvE '\.(log|lock|pid|tmp)$' <<<"$zero"; then
      note "$(t 'Files that are empty now but had content at the last sync (%s). Syncing again with --force-zero.' "$(tr '\n' ' ' <<<"$zero" | sed 's/ $//')")"
      flags+=(--force-zero)
    else
      note "Empty files that had content at the last sync (a kernel crash can do that):"
      while read -r z; do [ -z "$z" ] || note "  $z"; done <<<"$zero"
      note "$(t 'Restore them: snapraid -c %s fix -f <path>. If they are meant to be empty: hs pool bulk sync --force' "$conf")"
      break
    fi
  elif grep -q "Too many disks have changed UUIDs" <<<"$spin_out" && [[ " ${flags[*]-} " != *" --force-uuid "* ]] && { [ ${#removals[@]} -gt 0 ] || $force_uuid; }; then
    # disks were reformatted (hs pool convert, a new parity disk): their UUIDs changed on purpose. SnapRAID's check is
    # there for wrong mount points; every member was found mounted above and the removals list says why they changed.
    if [ ${#removals[@]} -gt 0 ]; then
      note "$(t 'Disks were reformatted on purpose (%s): their UUIDs changed. Syncing again with --force-uuid.' "${removals[*]}")"
    else
      note "$(t 'Disks were replaced or formatted again and you said so (--force-uuid). Syncing again with --force-uuid.')"
    fi
    flags+=(--force-uuid)
  elif grep -q "Too many disks have changed UUIDs" <<<"$spin_out"; then
    # Case B (hs pool bulk add after the disks were lost): SnapRAID still has the old UUIDs. Never forced by itself:
    # the check also catches a disk mounted in the wrong place, so the user confirms the disks are the right ones.
    warn "$(t 'SnapRAID refuses: too many disks have changed UUIDs since the last sync (the disks were formatted again).')"
    note "$(t "If you replaced or rebuilt the disks on purpose and every disk in 'hs pool bulk' is the right one, run once: hs pool bulk sync --force-uuid")"
    note "$(t 'If you did not change any disk, stop: a disk may be mounted in the wrong place.')"
    break
  else
    break
  fi
done
sync_wait=14; $ok_sync || sync_wait=40
show_sync "$sync_wait"
if ! $ok_sync; then
  # SnapRAID names the files in lines like "Unexpected time change at file ..." / "WARNING! ..."; the job log would otherwise keep none
  unexpected=$(grep -E 'Unexpected|WARNING' <<<"$spin_out" | awk '!seen[$0]++' || true)
  if [ -n "$unexpected" ]; then
    note "$(t 'What SnapRAID complained about (each line once, at most %s):' 30)"
    awk 'NR <= 30' <<<"$unexpected" | trail
    total_unexpected=$(grep -c . <<<"$unexpected" || true)
    [ "${total_unexpected:-0}" -le 30 ] || note "$(t '... and %s more different lines.' $((total_unexpected - 30)))"
  fi
fi
if $ok_sync; then
  rm -f "$(parity_refused_file)"
  ok "Parity is up to date"
  [ -z "${HS_SYNC_DONE:-}" ] || printf 'synced\n' > "$HS_SYNC_DONE"   # the caller's proof that a sync ran and finished; every skip leaves it empty
  if [ ${#removals[@]} -gt 0 ]; then
    rm -f "${HS_REMOVALS_FILE:-/var/lib/hs/removals}"
    for r in "${removals[@]}"; do rmdir "/var/lib/hs/removed/$r" 2>/dev/null || true; done
    bash "$here/bulk-mount.sh" >/dev/null 2>&1 9>&- || true   # config without the removed disks; a mergerfs it starts must not keep the lock (fd 9)
  fi
else
  fail "The sync did not finish (see above)."
fi
