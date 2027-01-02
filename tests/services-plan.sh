#!/usr/bin/env bash
# What the planner of the routes says (services.py plan), recorded per case in tests/fixtures/services-plan: the service files, what the
# proxy reports (info, routes, owned, specs), the addresses, and the lines that have to come out (expected.tsv). docs/PLAN-services-routes.md
# stage 1. The planner of the program (ops/net/services/plan.rs) is held against the same files when there is a binary: HOBNIX_BIN, else
# rust/target/debug|release/hobnix; CI runs it in the job rust. No root, no network.
#   UPDATE=1 bash tests/services-plan.sh   writes expected.tsv again; read the diff before committing it.
root=$(cd "$(dirname "$0")/.." && pwd)
command -v python3 >/dev/null 2>&1 || { echo "  skip  needs python3"; exit 77; }
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ] && [ "$(uname -s)" = Linux ]; then
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_UNIT
export HS_CALLER=test LC_ALL=C

plan() {   # plan <script|program> <case folder>
  local who=$1 d=$2 slot=public more=()
  [ ! -f "$d/slot" ] || slot=$(cat "$d/slot")
  [ ! -f "$d/specs.tsv" ] || more+=(--specs "$d/specs.tsv")
  [ ! -f "$d/explicit.tsv" ] || more+=(--explicit "$d/explicit.tsv")
  local args=(plan --info "$d/info.tsv" --routes "$d/routes.tsv" --addrs "$d/addrs.tsv" --owned "$d/owned.tsv" --slot "$slot" ${more[@]+"${more[@]}"})
  if [ "$who" = script ]; then HS_SERVICES_DIR="$d/services.d" PYTHONUTF8=1 python3 "$SCRIPTS/services.py" "${args[@]}"
  else HS_SERVICES_DIR="$d/services.d" "$bin" services "${args[@]}"; fi
}

: > "$WORK/all"
for d in "$root"/tests/fixtures/services-plan/*/; do
  d=${d%/}
  got=$(plan script "$d" 2>&1) || got="$got
failed"
  [ "${UPDATE:-}" != 1 ] || printf '%s\n' "$got" > "$d/expected.tsv"
  check_eq "${d##*/}" "$(cat "$d/expected.tsv" 2>/dev/null)" "$got"
  [ -z "$bin" ] || check_eq "${d##*/}, the program" "$(cat "$d/expected.tsv" 2>/dev/null)" "$(plan program "$d" 2>&1)"
  printf '%s\n' "$got" >> "$WORK/all"
done

echo "-- every kind of line is in some case"
for kind in ok add confirm change remove blocked violation conflict unresolved unmanaged manual invalid; do
  check "a case has a '$kind' line" grep -q "^$kind	" "$WORK/all"
done
finish
