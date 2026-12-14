# shellcheck shell=bash
# The file manager's locations and path rules (docs/PLAN-storage-nas.md). Sourced by scripts/fm.sh, not run.
#
#   fm_resolve <id>        fills L*: LID LKIND LLABEL LROOT (real path) LFS LSIZE LFREE LADD (may receive files) LMOD (files may be removed/renamed in it)
#                          LREASON (why not writable, or -) LPOOL LDISK LUSABLE (yes|no; LERR says why not) LAK (array key: what busy marks are keyed by)
#                          LREL (path of the root below the array root) LTOP (the root is the top of an array: shares/ and sensitive/ are protected)
#                          LSNAP (SnapRAID layout: a parity exists) LLOCK (touching it needs the bulk lock)
#                          returns 1 for an unknown id or locked storage (LERR says which); LCODE is the error code of the refusal (fm.location-unknown, fm.storage-locked, fm.no-array, fm.no-cache, fm.share-unknown, fm.location-unusable)
#   fm_same_files <a> <b>  prints the reason and returns 0 when the two locations show the same files (a pool disk and the pool view of its array)
#   fm_clean_path <p>      the path relative to the root, no leading/trailing slash; returns 1 for .., control characters, empty parts
#   fm_badname <name>      true when a name has control characters or is not valid UTF-8
#   fm_trash_*, fm_today  the trash folder name (ONE constant FM_TRASH_NAME), its days, its date folders; see the end of this file
#   fm_esc <name>          the name with every unsafe byte as \xNN (prints it)
#
# Test knobs: HS_FM_TEST=1 (every folder counts as mounted), HS_FM_POOL_ROOT, HS_FM_ZFS_ROOT, HS_FM_CACHE_ROOT, HS_FM_FAST_ROOT, HS_FM_TEMP_ROOT,
# HS_BULK_TYPE_FILE, HS_MACHINE_FILE, HS_POOLS_ROOT, HS_STATE_DIR, HS_BULK_CLOSED, HS_DISKS_ROOT, HS_DETACHED_ROOT, HS_LOCKED_MARKER.
. "${BASH_SOURCE[0]%/*}/bulkpath.sh"
. "${BASH_SOURCE[0]%/*}/pools.sh"
. "${BASH_SOURCE[0]%/*}/locked.sh"

fm_state_dir=${HS_STATE_DIR:-/var/lib/hs}
fm_dir=${HS_FM_DIR:-$fm_state_dir/fm}
# Sets (for the script that sources this file, scripts/fm.sh): the location fields of fm_resolve and PROT of the protocol check.
export fm_dir LID LLABEL LSIZE LFREE LAK LLOCK LUSABLE LERR LMOD LREASON PROT
fm_test=${HS_FM_TEST:-0}

fm_ismnt() { if [ "$fm_test" = 1 ]; then [ -d "$1" ]; else mountpoint -q "$1" 2>/dev/null; fi; }
fm_human() { numfmt --to=iec --suffix=B "$1" 2>/dev/null || echo "$1 B"; }
fm_readonly() {
  if [ "$fm_test" = 1 ]; then [ -e "$1/.fm-readonly" ]; return; fi
  findmnt -no OPTIONS -T "$1" 2>/dev/null | tr ',' '\n' | grep -qx ro
}

fm_pool_root() { echo "${HS_FM_POOL_ROOT:-/mnt/bulk/pool}"; }
fm_zfs_root() { echo "${HS_FM_ZFS_ROOT:-/bulk}"; }
fm_cache_root() { echo "${HS_FM_CACHE_ROOT:-/mnt/bulk/cache}"; }
fm_fast_root() { echo "${HS_FM_FAST_ROOT:-/fast}"; }
fm_temp_root() { echo "${HS_FM_TEMP_ROOT:-/mnt/temp}"; }
fm_snapraid_pool() { local p; while IFS= read -r p; do [ -n "$p" ] && [ "$(pool_kind "$p")" = snapraid ] && { printf '%s\n' "$p"; return 0; }; done < <(pool_names data); return 1; }
fm_pool_dir() {   # fm_pool_dir <pool>: the folder of the pool view (SnapRAID: the disks without the cache)
  if [ "$1" = "$(fm_snapraid_pool 2>/dev/null || true)" ]; then fm_pool_root; return 0; fi
  case $1 in bulk) fm_zfs_root ;; fast) fm_fast_root ;; *) pool_root "$1" ;; esac     # legacy names keep their test knobs
}
fm_is_closed() { grep -qx "$1" "${HS_BULK_CLOSED:-$fm_state_dir/bulk-closed}" 2>/dev/null; }

fm_clean_path() {
  local p=$1
  while [ "${p:0:1}" = / ]; do p=${p:1}; done
  p=${p%/}
  while [ "${p: -1}" = / ]; do p=${p%/}; done
  if [ -n "$p" ]; then
    ( LC_ALL=C; [[ $p == *[[:cntrl:]]* ]] ) && return 1
    case "/$p/" in */../*|*//*|*/./*) return 1 ;; esac
  fi
  printf '%s\n' "$p"
}

fm_badname() {
  local LC_ALL=C n=$1
  [[ $n == *[!\ -~]* ]] || return 1
  [[ $n == *[[:cntrl:]]* ]] && return 0
  printf '%s' "$n" | iconv -f UTF-8 -t UTF-8 >/dev/null 2>&1 && return 1
  return 0
}

fm_esc() {
  local LC_ALL=C n=$1 out="" c i hx
  for ((i = 0; i < ${#n}; i++)); do
    c=${n:i:1}
    printf -v hx '%d' "'$c"
    if [ "$hx" -lt 32 ] || [ "$hx" -gt 126 ] || [ "$c" = '\' ]; then printf -v c '\\x%02x' "$hx"; fi
    out+=$c
  done
  printf '%s\n' "$out"
}

fm_fill_size() {   # size/free/fs of LROOT
  local s a
  read -r s a < <(df -B1 --output=size,avail -- "$LROOT" 2>/dev/null | tail -n +2) || true
  LSIZE=${s:-0}; LFREE=${a:-0}
  LFS=$(findmnt -no FSTYPE -T "$LROOT" 2>/dev/null | head -n1) || true
  [ -n "$LFS" ] || LFS=$(stat -f -c %T -- "$LROOT" 2>/dev/null || echo "-")
}

# 0 when the rotating disk behind the mount <dir> is in standby (hdparm -C reads the power state without waking it); 1 when awake, not rotating or unknown
fm_disk_asleep() {
  local dir=$1 src dev st
  [ "$fm_test" != 1 ] || { [ -e "${dir%/}.asleep" ]; return; }
  command -v hdparm >/dev/null 2>&1 || return 1
  src=$(findmnt -no SOURCE -T "$dir" 2>/dev/null | head -n1) || return 1
  [ -b "$src" ] || return 1
  dev=$(lsblk -no PKNAME "$src" 2>/dev/null | head -n1); dev=${dev:-${src##*/}}
  [ "$(cat "/sys/block/$dev/queue/rotational" 2>/dev/null)" = 1 ] || return 1
  st=$(hdparm -C "/dev/$dev" 2>/dev/null | awk '/drive state is:/ { print $NF }')
  case $st in standby|sleeping) return 0 ;; esac
  return 1
}
fm_refusal_code() { echo "${LCODE:-fm.location-unknown}"; }   # the error code of the last refused fm_resolve
fm_resolve() {
  local id=$1 n dir
  LID=$id; LKIND=""; LLABEL=""; LROOT=""; LFS="-"; LSIZE=0; LFREE=0; LADD=no; LMOD=no; LREASON="-"; LPOOL="-"; LDISK="-"
  LUSABLE=yes; LERR=""; LCODE=""; LAK=$id; LREL=""; LTOP=no; LSNAP=no; LLOCK=no
  [[ $id =~ ^(disk:data-[0-9]{1,3}|pool:[a-z][a-z0-9]{0,11}|cache:bulk|share:[a-z0-9][a-z0-9-]{0,79}|temp:[a-z0-9][a-z0-9-]{0,31})$ ]] || { LERR="unknown location $id"; LCODE=fm.location-unknown; return 1; }
  LKIND=${id%%:*}; n=${id#*:}; LLABEL=$n
  if storage_locked; then LUSABLE=no; LERR="The encrypted storage is locked: unlock it first (hs unlock)."; LCODE=fm.storage-locked; LREASON="storage locked"; return 1; fi
  local sr; sr=$(fm_snapraid_pool || true)
  local unusable=""
  case $LKIND in
    disk)
      [ -n "$sr" ] || { LERR="This server has no data disks of an array (ZFS layout)."; LCODE=fm.no-array; return 1; }
      LDISK=$n; LPOOL=$sr; LAK=$sr; LTOP=yes; LSNAP=yes; LLOCK=yes
      dir=$(disk_dir "$n"); local mode=pool
      if fm_ismnt "$dir"; then LROOT=$dir
      elif fm_ismnt "$(detached_dir "$n")"; then LROOT=$(detached_dir "$n"); mode=detached
      else unusable="$n is not mounted (is it out for a recovery, or missing?)."; LREASON="not mounted"; fi
      if [ -z "$unusable" ]; then
        LADD=yes; LMOD=yes
        if [ -e "$fm_state_dir/recovering/$n" ]; then LADD=no; LMOD=no; LREASON="out for recovery: read only, a source"
        elif [ "$mode" = detached ]; then LADD=no; LMOD=no; LREASON="detached: out of the pool, a source only"
        elif fm_is_closed "$n"; then LADD=no; LREASON="closed: it takes no new files (hs pool $sr open $n)"; fi
      fi ;;
    pool)
      pool_exists "$n" || { LERR="unknown location $id"; LCODE=fm.location-unknown; return 1; }
      LPOOL=$n; LAK=$n; LLABEL=$n
      [ "$(pool_role "$n")" != data ] || LTOP=yes
      [ "$n" != "$sr" ] || { LSNAP=yes; LLOCK=yes; }
      dir=$(fm_pool_dir "$n")
      if fm_ismnt "$dir"; then LROOT=$dir; LADD=yes; LMOD=yes; else unusable="The pool $n is not mounted."; LREASON="not mounted"; fi ;;
    cache)
      [ -n "$sr" ] || { LERR="There is no upload cache on this server (ZFS layout)."; LCODE=fm.no-cache; return 1; }
      LLOCK=yes; LLABEL="$sr cache"; dir=$(fm_cache_root)
      if fm_ismnt "$dir"; then LROOT=$dir; LADD=yes; LMOD=yes; else unusable="There is no upload cache mounted."; LREASON="not mounted"; fi ;;
    share)
      local pr sp found="" unmounted=""
      LPOOL=$(pool_default data 2>/dev/null || echo -); LAK=$LPOOL
      [ "$LPOOL" != "$sr" ] || { LSNAP=yes; LLOCK=yes; }
      while IFS= read -r sp; do
        [ -n "$sp" ] || continue
        pr=$(fm_pool_dir "$sp")
        if ! fm_ismnt "$pr"; then unmounted=1; continue; fi
        if [ -d "$pr/shares/$n" ] && [ ! -L "$pr/shares/$n" ]; then LROOT=$pr/shares/$n; LREL=shares/$n
        elif [ -d "$pr/sensitive/$n" ] && [ ! -L "$pr/sensitive/$n" ]; then LROOT=$pr/sensitive/$n; LREL=sensitive/$n
        else continue; fi
        LPOOL=$sp; LAK=$sp; LSNAP=no; LLOCK=no
        [ "$sp" != "$sr" ] || { LSNAP=yes; LLOCK=yes; }
        LADD=yes; LMOD=yes; found=1
        break
      done < <(pool_names data)
      if [ -z "$found" ]; then
        if [ -n "$unmounted" ]; then unusable="The pool is not mounted."; LREASON="not mounted"
        else LERR="There is no share $n."; LCODE=fm.share-unknown; LUSABLE=no; LREASON="no such share"; return 1; fi
      fi ;;
    temp)
      dir=$(fm_temp_root)/$n
      if fm_ismnt "$dir"; then LROOT=$dir; LREASON="temporary disk: a source only"; else unusable="There is no temporary disk $n."; LREASON="not mounted"; fi ;;
  esac
  if [ -n "$unusable" ]; then LUSABLE=no; LERR=$unusable; LCODE=fm.location-unusable; return 0; fi
  LROOT=$(readlink -f -- "$LROOT")
  if [ "$LADD" = yes ] && fm_readonly "$LROOT"; then LADD=no; LMOD=no; LREASON="read-only mount"; fi
  fm_fill_size
  return 0
}

# the reason, return 0, when a and b show the same files; return 1 when they do not
fm_same_files() {
  local a=$1 b=$2 da db ka kb pa pb sa sb
  [ "$a" != "$b" ] || return 1
  fm_resolve "$a" || return 1; ka=$LKIND; da=$LDISK; pa=$LPOOL; sa=$LSNAP
  fm_resolve "$b" || return 1; kb=$LKIND; db=$LDISK; pb=$LPOOL; sb=$LSNAP
  [ "$sa" = yes ] && [ "$sb" = yes ] && [ "$pa" = "$pb" ] && [ "$pa" != - ] || return 1
  if [ "$ka" = disk ] && [ "$kb" != disk ]; then
    echo "Same files as $da: a pool disk and the pool view of its array show the same files, and copying onto the same file truncates it. Use the pool view on both sides, or two different disks."; return 0
  fi
  if [ "$kb" = disk ] && [ "$ka" != disk ]; then
    echo "Same files as $db: a pool disk and the pool view of its array show the same files, and copying onto the same file truncates it. Use the pool view on both sides, or two different disks."; return 0
  fi
  return 1
}

# protection of an entry: array | system | "" . relative = path of the folder below the location root ("" = the root)
fm_protected() {   # sets PROT
  local rel=$1 name=$2
  PROT=""
  case $name in .hs-fm-partial.*) PROT=system; return 0 ;; esac
  if fm_is_trash_name "$name"; then PROT=system; return 0; fi
  [ -z "$rel" ] || return 0
  [ "$LTOP" = yes ] || return 0
  if [ "$LKIND" = disk ]; then
    case $name in
      shares|sensitive) PROT=array ;;
      lost+found|*.content|*.content.lock|snapraid.*|.snapraid*|*.parity|.hs-*|.fm-*) PROT=system ;;
    esac
  else
    PROT=array
  fi
  return 0
}

# the path of an entry as the array sees it (what busy marks and the "same files" idea use): LREL/rel   (sets AREL)
fm_arel() {
  local rel=$1
  if [ -n "$LREL" ] && [ -n "$rel" ]; then AREL=$LREL/$rel
  elif [ -n "$LREL" ]; then AREL=$LREL
  else AREL=$rel; fi
}

# a share folder itself: shares/<x> or sensitive/<x> in the array view (not a folder to delete or rename by hand)
fm_is_share_root() {
  fm_arel "$1"
  [ "$LTOP" = yes ] || return 1
  [ "$LKIND" != cache ] || return 1
  [[ $AREL =~ ^(shares|sensitive)/[^/]+$ ]]
}

# a free name next to $1: "name (1).ext"
fm_free_name() {
  local p=$1 d b ext stem i=1 cand
  d=${p%/*}; b=${p##*/}
  if [[ $b == *.* ]] && [ "${b:0:1}" != . ] || [[ $b == .*.* ]]; then ext=.${b##*.}; stem=${b%.*}; else ext=""; stem=$b; fi
  while :; do
    cand="$d/$stem ($i)$ext"
    [ -e "$cand" ] || [ -L "$cand" ] || break
    i=$((i + 1))
  done
  printf '%s\n' "$cand"
}

# ---- the trash (docs/PLAN-storage-nas.md, D2) ----
# Delete in the file manager is a RENAME into <root of the file system>/<FM_TRASH_NAME>/<YYYY-MM-DD>/<path below that root>, never a copy; the
# list <date>/.origin holds one line per trashed item: <path below the date folder> TAB <path it came from, below the file system root>.
# The folder name lives HERE and nowhere else in the scripts (one line to change when hs becomes hn); capabilities/storage/module.nix lists the
# same names in the Samba setting "veto files" (tests/fm.sh keeps the two in step). Old names are only read, so a trash made before a rename
# is still found, restored and emptied.
FM_TRASH_NAME=.hn-trash
FM_TRASH_OLD_NAMES=(.hs-trash)
FM_TRASH_DAYS=14
fm_trash_names() { printf '%s\n' "$FM_TRASH_NAME" "${FM_TRASH_OLD_NAMES[@]}"; }
fm_is_trash_name() { local n; while IFS= read -r n; do [ "$1" != "$n" ] || return 0; done < <(fm_trash_names); return 1; }
fm_trash_excludes() { local n; while IFS= read -r n; do printf '%s\n' --exclude "$n"; done < <(fm_trash_names); }   # for restic (scripts/backup.sh)
fm_now() { echo "${HS_NOW:-$(date +%s)}"; }                      # the fake clock of the tests (epoch seconds)
fm_date_of() { date -u -d "@$1" +%F; }                            # <epoch> -> YYYY-MM-DD
fm_today() { fm_date_of "$(fm_now)"; }
# the file system root of the resolved location (needs LROOT, LREL): sets TBASE (where the trash folder lives) and TREL (the location's path below it)
fm_trash_base() {
  TBASE=""
  if [ "$fm_test" = 1 ]; then TBASE=$LROOT; [ -z "$LREL" ] || TBASE=${LROOT%/"$LREL"}
  else TBASE=$(findmnt -no TARGET -T "$LROOT" 2>/dev/null | head -n1) || true; fi
  [ -n "$TBASE" ] || TBASE=$LROOT
  TREL=${LROOT#"$TBASE"}; TREL=${TREL#/}
}
# the date folders of one trash folder older than FM_TRASH_DAYS days (names only), by the fake clock
fm_trash_expired() {   # fm_trash_expired <trash folder>
  local d cut; cut=$(fm_date_of $(( $(fm_now) - FM_TRASH_DAYS * 86400 )))
  for d in "$1"/[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]; do
    [ -d "$d" ] && [ ! -L "$d" ] || continue
    [[ ${d##*/} < $cut ]] && printf '%s\n' "${d##*/}"
  done
  return 0
}
