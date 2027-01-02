#!/usr/bin/env bash
# What the planner of the routes says (services.py plan), recorded per case in tests/fixtures/services-plan: the service files, what the
# proxy reports (info, routes, owned, specs), the addresses, and the lines that have to come out (expected.tsv). docs/PLAN-services-routes.md
# stage 1: the Rust planner is held against the same files. No root, no network.
#   UPDATE=1 bash tests/services-plan.sh   writes expected.tsv again; read the diff before committing it.
root=$(cd "$(dirname "$0")/.." && pwd)
command -v python3 >/dev/null 2>&1 || { echo "  skip  needs python3"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
export LC_ALL=C

plan() {   # plan <case folder>
  local d=$1 slot=public more=()
  [ ! -f "$d/slot" ] || slot=$(cat "$d/slot")
  [ ! -f "$d/specs.tsv" ] || more+=(--specs "$d/specs.tsv")
  [ ! -f "$d/explicit.tsv" ] || more+=(--explicit "$d/explicit.tsv")
  PYTHONUTF8=1 python3 "$SCRIPTS/services.py" plan --dir "$d/services.d" --info "$d/info.tsv" --routes "$d/routes.tsv" \
    --addrs "$d/addrs.tsv" --owned "$d/owned.tsv" --slot "$slot" ${more[@]+"${more[@]}"}
}

: > "$WORK/all"
for d in "$root"/tests/fixtures/services-plan/*/; do
  d=${d%/}
  got=$(plan "$d" 2>&1) || got="$got
failed"
  [ "${UPDATE:-}" != 1 ] || printf '%s\n' "$got" > "$d/expected.tsv"
  check_eq "${d##*/}" "$(cat "$d/expected.tsv" 2>/dev/null)" "$got"
  printf '%s\n' "$got" >> "$WORK/all"
done

echo "-- every kind of line is in some case"
for kind in ok add confirm change remove blocked violation conflict unresolved unmanaged manual invalid; do
  check "a case has a '$kind' line" grep -q "^$kind	" "$WORK/all"
done
finish
