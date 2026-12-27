# shellcheck shell=bash
# Restore one file into the state folder of a service without following a link the service made (#1450). Sourced by backup.sh and lib/restore.sh.
#   state_put_run same|put <args...>   `hobnix state-put` (HOBNIX_BIN, else hobnix on PATH); without it, or with an older hobnix that does not
# know the command (after `hs update`, before the rebuild; the installer), the old lib/state_put.py. It stays until the hardware box is ticked
# (ADR 0035 item 10).
state_put_run() {
  local bin=${HOBNIX_BIN:-}
  [ -n "$bin" ] || bin=$(command -v hobnix 2>/dev/null || true)
  if [ -n "$bin" ] && "$bin" state-put probe >/dev/null 2>&1; then "$bin" state-put "$@"; return; fi
  python3 -I "$(dirname "${BASH_SOURCE[0]}")/state_put.py" "$@"
}
