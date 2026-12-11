#!/usr/bin/env bash
# scripts/unit-watch.py (service hs-unit-watch): a fake feed of `busctl monitor --json=short` lines marks exactly the topics of scripts/lib/unit-topics.tsv
# (HS_LIVE_LOG records the live_refresh call), a unit nobody shows marks nothing, a repeated state marks nothing, the monitor ending is exit 1 (systemd restarts it).
# The feed cases are tests/fixtures/unit-watch.tsv, shared with the unit watcher of hobnixd (#1341 step 3).
# Not run against a real systemd/busctl: the line format is the one busctl prints for a signal (see the header of unit-watch.py).
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
PY=${HS_PYTHON:-python3}
wp() { if command -v cygpath >/dev/null 2>&1; then cygpath -m "$1"; else echo "$1"; fi; }
HS_BASH=$(wp "$(command -v bash)"); HS_LIVE_LOG=$(wp "$WORK/live.log"); export HS_LIVE_LOG HS_UNIT_COALESCE=30 HS_BASH
W="$PY -I $(wp "$SCRIPTS/unit-watch.py")"

# sig <unit> <ActiveState|-|raw> : one line as busctl prints a PropertiesChanged signal of a unit
cat > "$WORK/sig.py" <<'PYEOF'
import json, re, sys
unit, state = sys.argv[1], sys.argv[2]
esc = "".join(c if c.isalnum() else "_%02x" % ord(c) for c in unit)
msg = {"type": "signal", "endian": "l", "flags": 1, "version": 1, "cookie": 7, "sender": ":1.1",
       "path": "/org/freedesktop/systemd1/unit/" + esc, "interface": "org.freedesktop.DBus.Properties", "member": "PropertiesChanged"}
if state == "raw":
    pass
elif state == "other":   # the Service interface of the same object
    msg["payload"] = {"type": "sa{sv}as", "data": ["org.freedesktop.systemd1.Service", {"MainPID": {"type": "u", "data": 5}}, []]}
else:
    props = {"SubState": {"type": "s", "data": "running"}}
    if state != "-":
        props["ActiveState"] = {"type": "s", "data": state}
    msg["payload"] = {"type": "sa{sv}as", "data": ["org.freedesktop.systemd1.Unit", props, []]}
print(json.dumps(msg, separators=(",", ":")))
PYEOF
sig() { "$PY" -I "$(wp "$WORK/sig.py")" "$@"; }
run() {   # run <feed lines...>: the topics of the one refresh call (sorted), "-" when none
  : > "$WORK/live.log"
  printf '%s\n' "$@" > "$WORK/feed"
  HS_UNIT_FEED=$(wp "$WORK/feed") $W; rc=$?
  [ "$rc" = 0 ] || echo "exit $rc"
  if [ -s "$WORK/live.log" ]; then cat "$WORK/live.log" | tr ' ' '\n' | sort -u | paste -sd, -; else echo "-"; fi
}

# the cases of tests/fixtures/unit-watch.tsv, which the unit watcher of hobnixd passes too (rust/hobnix-daemon/src/unit_watch/tests.rs)
while IFS= read -r row; do
  case "$row" in "#"*|"") continue ;; esac
  # a tab is IFS whitespace, so runs of it collapse: split on the unit separator instead, so an empty feed line survives
  IFS=$'\x1f' read -r -a fields <<< "${row//$'\t'/$'\x1f'}"
  check_eq "${fields[0]}" "${fields[1]}" "$(run "${fields[@]:2}")"
done < "$ROOT/tests/fixtures/unit-watch.tsv"
check_eq "several units in the window are ONE refresh call" "1" "$(run "$(sig docker.service active)" "$(sig traefik.service active)" "$(sig samba-smbd.service active)" >/dev/null; grep -c . "$WORK/live.log")"

# every topic a rule names exists in live-topics.tsv (or is an @group of it / @ext-%i); a timed topic exists and is not also watched
cat > "$WORK/rules.py" <<'PYEOF'
import sys
topics, groups, kinds = set(), set(), set()
for line in open(sys.argv[3], encoding="utf-8"):
    if not line.startswith("#") and line.strip():
        kinds.add(line.split("	")[0])
for line in open(sys.argv[1], encoding="utf-8"):
    if line.startswith("#") or not line.strip():
        continue
    f = line.rstrip("\n").split("\t")
    topics.add(f[0]); groups.update(g for g in f[5].split(",") if g != "-")
bad, watched, timed = [], set(), set()
for line in open(sys.argv[2], encoding="utf-8"):
    if line.startswith("#") or not line.strip():
        continue
    f = line.rstrip("\n").split("\t")
    if len(f) < 5 or f[0] not in ("watch", "timed"):
        bad.append("row: " + line.strip()); continue
    if f[0] == "timed":
        timed.add(f[1]);
        if f[1] not in topics: bad.append("timed topic " + f[1])
        continue
    if f[2] not in ("all", "failed"): bad.append("when " + f[2])
    for t in f[3].split(","):
        watched.add(t)
        if t.startswith("@ext-"): continue
        if t.startswith("event:"):
            if t[6:] not in kinds: bad.append("event " + t)
            continue
        if t.startswith("@"):
            if t[1:] not in groups: bad.append("group " + t)
        elif t not in topics: bad.append("topic " + t)
bad += ["both watched and timed: " + t for t in sorted(watched & timed)]
print(" ".join(bad) or "ok")
PYEOF
check_eq "unit-topics.tsv names real topics and groups" "ok" "$("$PY" -I "$(wp "$WORK/rules.py")" "$(wp "$SCRIPTS/lib/live-topics.tsv")" "$(wp "$SCRIPTS/lib/unit-topics.tsv")" "$(wp "$SCRIPTS/lib/event-topics.tsv")")"

# the monitor ends (a kill of busctl): exit 1, so that systemd restarts the service; a monitor that prints then ends still marks
cat > "$WORK/busctl.py" <<'PYEOF'
import sys
sys.stdout.write(open(sys.argv[1], encoding="utf-8").read())
PYEOF
printf '%s\n' "$(sig docker.service failed)" > "$WORK/feed"
: > "$WORK/live.log"
env -u HS_UNIT_FEED HS_BUSCTL="$PY $(wp "$WORK/busctl.py") $(wp "$WORK/feed")" $W; rc=$?
check_eq "the monitor ending is exit 1 (Restart=always brings it back)" "1" "$rc"
check_eq "...after it marked what it had seen" "event:docker-service.changed" "$(tr ' ' '\n' < "$WORK/live.log" | grep -x event:docker-service.changed)"
check "the service restarts on its own" grep -q 'hs-unit-watch' "$ROOT/configuration.nix"
check "...with Restart = always" grep -q 'Restart = "always"' <(grep -A6 'systemd.services.hs-unit-watch' "$ROOT/configuration.nix")
finish
