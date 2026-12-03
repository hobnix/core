# shellcheck shell=bash
# Remove what the created ledger lists (docs/PLAN-app-lifecycle.md Q3). Sourced by scripts/apps-recover.sh (a failed install, step 9) and, later, by
# Remove (step 11). Needs lib/created.sh and lib/ui.sh already sourced. The ledger lists ONLY what a run itself created; this never touches
# anything else, and an app without a ledger is refused, never guessed at.
#
#   created_plan <instance> [yes]            tab lines, one per ledger line, in the order they are removed (the ledger in reverse):
#                                            kind id detail state action text      state = there|gone|unknown (re-checked now),
#                                            action = remove|forget|keep|skip      (data kinds are `keep` unless the caller says yes = delete)
#   created_remove_all <instance> [yes]      do it (yes = also delete the data, default no); each line is checked again first.
#                                            Returns 0 when nothing the ledger lists is left (kept data does not count), 1 otherwise.
# Kinds: service (descriptor), reservation (UniFi fixed address, detail = mac), container (instance; its own disk goes with it), share and volume
# (DATA: kept unless asked; a share is then taken away with its folder kept, never erased). Test knobs: HS_INCUS, HS_SERVICES (services.sh), HS_UNIFI (unifi.sh), HS_SHARE_DELETE (share-delete.sh), HS_STATE_DIR.
#   created_lock <instance> [yes] [lines]    the locks of the run (ADR 0038 JR40), before its first line: the storage lock when a share on a data
#                                            pool is to go, then the instances that change (the containers to remove and the instances that
#                                            mount a share to remove), all or nothing, in the shell of the caller. [lines] = created_plan, read before.
#   created_lock_check <instance> [yes] [lines]   the same refusal for a request (N3), nothing kept
# Under those locks _cr_one changes instances through ict, and share-delete.sh runs under the inherited locks.
# shellcheck source=scripts/lib/ilock.sh
. "${BASH_SOURCE[0]%/*}/ilock.sh"
# shellcheck source=scripts/lib/sharepath.sh
. "${BASH_SOURCE[0]%/*}/sharepath.sh"
_cr_here=$(cd "${BASH_SOURCE[0]%/*}/.." && pwd)

_cr_data() { case "$1" in share|volume) return 0 ;; *) return 1 ;; esac; }
_cr_text() {   # what a line is, in words
  case "$1" in
    service)     echo "the service $2 (its description; the route follows with hs services apply)" ;;
    reservation) echo "the fixed address $2 in UniFi" ;;
    container)   echo "the instance $2 with its snapshots" ;;
    share)       echo "the share $2 (data; deleting it takes it away and keeps its folder as $2.deleted-<date>)" ;;
    volume)      echo "the volume $2 (data)" ;;
    *)           echo "$1 $2" ;;
  esac
}

created_plan() {   # created_plan <instance> [yes]
  local inst=$1 del=${2:-no} kind id detail st action rc
  [ -f "$(created_file "$inst")" ] || return 1
  while IFS=$'\t' read -r kind id detail; do
    rc=0; created_check "$kind" "$id" "$detail" || rc=$?
    case "$rc" in 0) st=there ;; 1) st=gone ;; *) st=unknown ;; esac
    case "$st" in
      gone) action=forget ;;
      unknown) action=skip ;;
      *) if _cr_data "$kind" && [ "$del" != yes ]; then action=keep; else action=remove; fi ;;   # data is kept unless asked; a share is taken away, never erased (share-delete.sh)
    esac
    printf '%s\t%s\t%s\t%s\t%s\t%s\n' "$kind" "$id" "$detail" "$st" "$action" "$(_cr_text "$kind" "$id")"
  done < <(created_list "$inst" | awk -F'	' '{ l[NR] = $0; v[NR] = ($1 == "volume") } END { for (i = NR; i >= 1; i--) if (!v[i]) print l[i]; for (i = NR; i >= 1; i--) if (v[i]) print l[i] }')
}

_cr_one() {   # _cr_one <kind> <id> <detail>: remove one thing, 0 = gone now
  local kind=$1 id=$2 detail=$3
  case "$kind" in
    service)     bash "${HS_SERVICES:-$_cr_here/services.sh}" remove "$id" >/dev/null 2>&1 ;;
    reservation) [ "$detail" != - ] && bash "${HS_UNIFI:-$_cr_here/unifi.sh}" clear-ip "$detail" >/dev/null 2>&1 ;;
    container)   # an instance that came back after the locked look is not locked: left alone, ict would end the whole run
                 ilock_load_held
                 ilock_holds "$id" || { warn "The instance $id came back after the run was locked: run it again."; return 1; }
                 ict delete -f "$id" >/dev/null 2>&1 ;;
    volume)      [ "$detail" != - ] && ict storage volume delete "$detail" "$id" >/dev/null 2>&1 ;;   # a custom volume is no instance: it needs no lock
    share)       bash "${HS_SHARE_DELETE:-$_cr_here/share-delete.sh}" "$id" >/dev/null 2>&1 ;;
    *)           return 1 ;;
  esac
}

# What a run changes, from plan lines (created_plan, or the discovered list of apps-remove.sh): cr_names (the instances; ilock sorts them)
# and cr_storage (yes when a share on a data pool goes: its rename takes the storage lock). Only lines whose action is remove count.
_cr_lock_scan() {   # _cr_lock_scan <plan lines>
  local kind id detail st action text path m
  cr_names=(); cr_storage=no
  while IFS=$'\t' read -r kind id detail st action text; do
    [ "$action" = remove ] || continue
    case "$kind" in
      container) cr_names+=("$id") ;;
      share)
        path=$("${HS_NET:-net}" conf getparm "$id" path 2>/dev/null || true)
        [ -n "$path" ] || continue   # Samba does not know it: share-delete.sh refuses it and changes nothing
        while IFS=$'\t' read -r m _; do [ -z "$m" ] || cr_names+=("$m"); done < <(share_mounts "$path")
        if share_path_on_data "$path"; then cr_storage=yes; fi ;;
    esac
  done <<<"$1"
}

created_lock_check() {   # created_lock_check <instance> [yes] [lines]: refused now when an instance of the run is held; nothing is kept
  local lines=${3:-}
  [ -n "$lines" ] || lines=$(created_plan "$1" "${2:-no}") || return 0
  _cr_lock_scan "$lines"
  [ ${#cr_names[@]} -eq 0 ] || ilock --wait 0 "${cr_names[@]}" -- true
}

# Storage lock first (JR10), then the instances, before the first line. The list is read, locked and read again: a name that appeared
# meanwhile is taken late (never waited for), and a refusal then still has changed nothing. Taken for the rest of the process.
created_lock() {   # created_lock <instance> [yes] [lines]
  local first=${3:-} again was
  [ -n "$first" ] || first=$(created_plan "$1" "${2:-no}") || return 0
  _cr_lock_scan "$first"
  was=$cr_storage
  if [ "$cr_storage" = yes ]; then
    bulk_lock_wait 600 || fail "Parity sync, cache mover or a rename is running, try again later."
  fi
  [ ${#cr_names[@]} -eq 0 ] || ilock_hold "${cr_names[@]}"
  again=$(created_plan "$1" "${2:-no}" 2>/dev/null) || again=$first   # no ledger (an older app): the list read before stands
  _cr_lock_scan "$again"
  [ "$cr_storage" = no ] || [ "$was" = yes ] ||
    fail "What the run removes changed while it was locked: run it again. Nothing was changed."
  # --try: a busy instance found now is the plain refusal (instance.busy), as in share-delete.sh, not the order refusal
  if [ ${#cr_names[@]} -gt 0 ]; then ilock_hold --try "${cr_names[@]}" || refuse_code instance.busy "$ilock_why"; fi
}

created_remove_all() {   # created_remove_all <instance> [yes]
  local inst=$1 del=${2:-no} kind id detail st action left=0 text
  [ -f "$(created_file "$inst")" ] || { warn "There is no record of what was created for $inst: nothing is removed by guesswork."; return 1; }
  while IFS=$'\t' read -r kind id detail st action text; do
    case "$action" in
      forget) note "Already gone: $text"; created_drop "$kind" "$id" "$inst" ;;
      skip)   warn "Cannot tell whether $text is still there: left alone."; left=$((left + 1)) ;;
      keep)   note "Kept (data): $text"; created_drop "$kind" "$id" "$inst" ;;
      remove)
        if _cr_one "$kind" "$id" "$detail"; then ok "Removed $text"; created_drop "$kind" "$id" "$inst"
        else warn "Could not remove $text."; left=$((left + 1)); fi ;;
    esac
  done < <(created_plan "$inst" "$del")
  [ "$left" -eq 0 ]
}
