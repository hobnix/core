#!/usr/bin/env bash
# The test-lab (scripts/testlab.sh, scripts/testlab-change.sh) against stand-ins for git, the nested harness (nested.sh, build-iso.sh), incus,
# notify.sh and systemd-run. No Incus, KVM or nix, no root. The real harness was never run here: Not tested on hardware yet.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
export HS_PLAIN=1 HS_LANG=en HS_EVENT_NOROOT=1
B=$WORK/fake; mkdir -p "$B/bin" "$B/tree/scripts/dev"
export HS_TESTLAB_DIR=$B/state HS_STATE_DB=$B/state.db HS_JOBS_DIR=$B/jobs HS_CAPABILITIES_FILE=$B/caps
export HS_TESTLAB_GIT=$B/git HS_NESTED_INCUS=$B/incus HS_NOTIFY=$B/notify.sh HS_SETTINGS_DIR=$B/settings
export HS_STATE_DIR=$B/hsstate
export HS_ILOCK_DIR=$B/lock HS_LOCK=$B/bulk.lock HS_LOCK_ADMIN=$B/bulk.admin
unset HS_ILOCK_HELD HS_BULK_HELD HS_ILOCK_VIA HS_CALLER HS_JOB_UNIT HS_JOB_ID HS_INCUS HS_TESTLAB_LOCK_WAIT
mkdir -p "$B/jobs" "$B/settings" "$B/hsstate"
printf 'testlab\n' > "$B/caps"
T="bash $SCRIPTS/testlab.sh"
C="bash $SCRIPTS/testlab-change.sh"

cat > "$B/git" <<'FAKE'
#!/usr/bin/env bash
# the stand-in: logs every call; checkout copies the fixture tree
dir=$(dirname "$0"); args=("$@"); i=0; wd=
while [ $i -lt ${#args[@]} ]; do
  case "${args[$i]}" in -c) i=$((i + 2)) ;; -C) wd=${args[$((i + 1))]}; i=$((i + 2)) ;; *) break ;; esac
done
sub=${args[$i]}; rest=("${args[@]:$((i + 1))}")
echo "$sub ${rest[*]}" >> "$dir/git.log"
case "$sub" in
  init) mkdir -p "$wd/.git" ;;
  checkout) cp -r "$dir/tree/." "$wd/" ;;
  rev-parse) case "$wd" in *src-old) echo "${FAKE_OLD_SHA:-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa}" ;; *) echo "${FAKE_SHA:-0123456789abcdef0123456789abcdef01234567}" ;; esac ;;
  fetch) [ -z "${FAKE_FETCH_FAIL:-}" ] || exit 128 ;;
  ls-remote) [ -n "${FAKE_NO_TAGS:-}" ] || printf 'aaa\trefs/tags/v0.1.0\nbbb\trefs/tags/v0.1.1\nccc\trefs/tags/v0.1.10\nddd\trefs/tags/v0.2.0-beta.1\n' ;;
esac
exit 0
FAKE
cat > "$B/tree/scripts/dev/nested.sh" <<'FAKE'
#!/usr/bin/env bash
# preflight | run --stage iso|all --name <vm>; FAKE_PREFLIGHT_RC, FAKE_MODE ok|iso-fail|smoke-fail
root=$(cd "$(dirname "$0")/../.." && pwd)
b=${FAKE_DIR:?}
[ "$1" != preflight ] || exit "${FAKE_PREFLIGHT_RC:-0}"
echo "nested $*" >> "$b/nested.log"
# no lock over a run (ADR 0038 JR32): while the harness runs, testlab.sh holds none
[ ! -e "$HS_ILOCK_DIR/instance-all" ] || flock -n -x "$HS_ILOCK_DIR/instance-all" true || echo "$*" >> "$b/nested-locked.log"
case " $* " in *" --keep "*) vmn=; prev=; for a in "$@"; do [ "$prev" != --name ] || vmn=$a; prev=$a; done; mkdir -p "$b/vms"; : > "$b/vms/$vmn" ;; esac
d=$root/.work/nested/run1; mkdir -p "$d"; ln -sfn run1 "$root/.work/nested/latest"
echo secret > "$d/password"; echo key > "$d/key"
case "$3" in iso|smoke|all) ;; *)   # an extra stage (rollback, backup, restore, pool)
  env | grep -E '^HS_NESTED_(DISKS|BACKUP_PASS_FILE|PASSWORD_FILE)=' >> "$b/nested.env.log"
  if [ "$3" = address ]; then   # the address comes from the console of the VM (steps[].value), not from `incus list`
    echo "{\"stage\":\"address\",\"ok\":true,\"steps\":[{\"step\":\"login\",\"ok\":true},{\"step\":\"ip\",\"ok\":true,\"value\":\"${FAKE_ADDRESS-10.0.0.5}\"}]}" > "$d/result-address.json"; exit 0
  fi
  if [ "${FAKE_FAIL_STAGE:-}" = "$3" ]; then echo "{\"stage\":\"$3\",\"ok\":false}" > "$d/result-$3.json"; exit 1; fi
  echo "{\"stage\":\"$3\",\"ok\":true}" > "$d/result-$3.json"; exit 0 ;; esac
case "${FAKE_MODE:-ok}" in
  iso-fail) echo '{"stage":"iso","ok":false}' > "$d/result-iso.json"; exit 1 ;;
  *) echo '{"stage":"iso","ok":true}' > "$d/result-iso.json" ;;
esac
[ "${3:-}" != iso ] && [ "$2" != iso ] || exit 0
case "${FAKE_MODE:-ok}" in
  smoke-fail) echo '{"stage":"smoke","ok":false}' > "$d/result-smoke.json"; exit 1 ;;
  *) echo '{"stage":"smoke","ok":true}' > "$d/result-smoke.json" ;;
esac
exit 0
FAKE
cat > "$B/tree/scripts/dev/testlab-browser.py" <<'FAKE'
import json, os, sys
a = sys.argv
open(os.path.join(os.environ["FAKE_DIR"], "browser.log"), "a").write(" ".join(a[1:]) + "\n")
rc = int(os.environ.get("FAKE_BROWSER_RC", "0"))
if rc in (0, 1):
    json.dump({"stage": "browser", "ok": rc == 0}, open(a[a.index("--out") + 1], "w"))
sys.exit(rc)
FAKE
cat > "$B/tree/scripts/dev/build-iso.sh" <<'FAKE'
#!/usr/bin/env bash
echo build >> "${FAKE_DIR:?}/build.log"; [ -z "${FAKE_BUILD_FAIL:-}" ] || exit 1; mkdir -p result-iso/iso; : > result-iso/iso/homeserver-installer.iso; exit 0
FAKE
fake_incus "$B/incus" <<'FAKE'
echo "$*" >> "$(dirname "$0")/incus.log"
held=
for f in "$HS_ILOCK_DIR"/instance/*; do
  case $f in *.holder*|*'*') continue ;; esac
  flock -n -x "$f" true || held+="${f##*/} "
done
echo "via=${HS_ILOCK_VIA:-} held=[ $held] $*" >> "$(dirname "$0")/locks.log"
d=$(dirname "$0")/vms; mkdir -p "$d"
[ "$*" != "list -f csv -c n" ] || ls -1 "$d"
case "$1" in
  copy) [ -z "${FAKE_COPY_FAIL:-}" ] || exit 1; : > "$d/$3" ;;
  delete) for a in "$@"; do rm -f "$d/$a"; done ;;
  info) [ -e "$d/$2" ] || exit 1 ;;
  stop) [ -z "${FAKE_STOP_FAIL:-}" ] || exit 1 ;;
esac
case "$1 $2" in
  "list hs-testlab-"*) echo "10.0.0.5 (enp5s0)" ;;
  "file pull") echo throwaway-restic-password > "$4" ;;
esac
exit 0
FAKE
cat > "$B/notify.sh" <<'FAKE'
#!/usr/bin/env bash
echo "$*" >> "$(dirname "$0")/notify.log"
FAKE
cat > "$B/bin/systemd-run" <<'FAKE'
#!/usr/bin/env bash
echo "$*" >> "$(dirname "$0")/../systemd-run.log"
FAKE
chmod +x "$B/git" "$B/incus" "$B/notify.sh" "$B/bin/systemd-run" "$B/tree/scripts/dev/"*.sh
export FAKE_DIR=$B PATH="$B/bin:$PATH"

reset() { rm -rf "$B/state" "$B"/*.log "$B/state.db" "$B/jobs"/*; unset FAKE_NO_TAGS FAKE_FAIL_STAGE FAKE_BROWSER_RC FAKE_MODE FAKE_PREFLIGHT_RC FAKE_FETCH_FAIL FAKE_BUILD_FAIL FAKE_ADDRESS FAKE_SHA FAKE_OLD_SHA HS_TESTLAB_ISO_KEEP FAKE_COPY_FAIL FAKE_STOP_FAIL HS_TESTLAB_GOLDEN HS_TESTLAB_GOLDEN_KEEP; rm -rf "$B/vms"; }
lastrun() { ls -1 "$B/state/runs" | tail -n1; }
res() { python3 -I -c 'import json,sys; print(json.load(open(sys.argv[1]))["result"])' "$B/state/runs/$(lastrun)/stage-$1.json"; }
events() { python3 "$SCRIPTS/state-db.py" event-list 2>/dev/null | awk -F'\t' '{print $4}' | tr '\n' ' '; }
nlog() { cat "$B/$1.log" 2>/dev/null || true; }

echo "-- the capability is off by default"
printf '' > "$B/caps"
check_out "refused while off" "test-lab is off" $T run --dry-run
check_out "also the results" "test-lab is off" $T results
printf 'testlab\n' > "$B/caps"

echo "-- only Hobnix repositories and plain refs"
reset
for bad in refs/pull/12/head pull/12/head -x '../x' 'a..b' 'a b' 'refs/heads/main' 'x.lock' 'a//b'; do
  out=$($T run --ref "$bad" --dry-run 2>&1); rc=$?
  check_eq "ref '$bad' is refused (exit $rc)" "1" "$rc"
done
for url in https://github.com/evil/server.git http://github.com/hobnix/core.git https://github.com.evil.example/hobnix/core.git \
           'https://github.com/hobnix/../evil/x' https://user@github.com/hobnix/core.git git@github.com:hobnix/core.git /tmp/repo 'https://github.com/hobnix/'; do
  out=$(HS_TESTLAB_REPO=$url $T run --dry-run 2>&1); rc=$?
  check_eq "repository '$url' is refused" "1" "$rc"
done
for ok in develop v0.1.0 feature/430-testlab 0123456789abcdef0123456789abcdef01234567; do
  check "ref '$ok' is accepted" $T run --ref "$ok" --dry-run
done
check "another Hobnix repository is accepted" env HS_TESTLAB_REPO=https://github.com/hobnix/recipes.git $T run --dry-run
check_eq "none of it fetched anything" "" "$(nlog git)"

echo "-- the plan"
out=$($T run --dry-run 2>&1); rc=$?
check_eq "dry run exits 0" "0" "$rc"
check_out "names the ref" "Ref +develop" echo "$out"
check_out "names the stages" "Stages +1 \(install\) 2 \(smoke\) 3 \(rollback\)" echo "$out"
check_out "says nothing was done" "Dry run: nothing was fetched" echo "$out"
check_out "stage 1 alone" "Stages +1 \(install\) $" $T run --stage 1 --dry-run
check_out "a stage that does not exist" "usage" $T run --stage 9 --dry-run
check_out "a stage by name" "6 \(browser\)" $T run --stage browser --dry-run
check_eq "the dry run changed nothing" "" "$(nlog git)$(ls "$B/state" 2>/dev/null)"
check_out "no terminal and no --yes: nothing starts" "without --yes" $T run

echo "-- a run that passes"
reset
out=$($T run --yes --foreground 2>&1); rc=$?
check_eq "exit 0" "0" "$rc"
check_eq "stage 1 ok" "ok" "$(res 1)"
check_eq "stage 2 ok" "ok" "$(res 2)"
check_out "fetched the ref, shallow, from the Hobnix repository" "fetch -q --depth 1 origin develop" cat "$B/git.log"
check_out "with that address" "remote add origin https://github.com/hobnix/core.git" cat "$B/git.log"
check_out "built the ISO once" "build" cat "$B/build.log"
check_out "ran the whole harness in a named VM" "nested run --stage all --name hs-testlab-" cat "$B/nested.log"
check_out "deleted the VM afterwards" "delete -f hs-testlab-" cat "$B/incus.log"
check_eq "no push message for a pass" "" "$(nlog notify)"
check_out "events: started and ok" "started ok" echo "$(events)"
check_out "the log is kept" "Result" cat "$B/state/runs/$(lastrun)/run.log"
check_eq "the throwaway password and key are not kept" "0" "$(find "$B/state/runs/$(lastrun)/harness" -mindepth 1 -maxdepth 1 ! -name '.*' -printf '%f\n' | grep -cE '^(password|key)$')"
check_out "the stage file has the commit" '"commit": "0123456789abcdef' cat "$B/state/runs/$(lastrun)/stage-1.json"

echo "-- stage 1 only"
reset
$T run --stage 1 --yes --foreground >/dev/null 2>&1; rc=$?
check_eq "exit 0" "0" "$rc"
check_out "the harness only runs the ISO stage" "stage iso" cat "$B/nested.log"
check_eq "no stage 2 file" "no" "$([ -f "$B/state/runs/$(lastrun)/stage-2.json" ] && echo yes || echo no)"

echo "-- stages 3 to 6"
reset
$T run --yes --foreground >/dev/null 2>&1; rc=$?
check_eq "all six stages pass: exit 0" "0" "$rc"
for n in 1 2 3 4 5 6; do check_eq "stage $n ok" "ok" "$(res $n)"; done
check_out "the harness runs the installed VM once for rollback" "nested run --stage rollback --name hs-testlab-" cat "$B/nested.log"
check_out "backup on the first VM" "nested run --stage backup --name hs-testlab-" cat "$B/nested.log"
check_out "a second clean VM is installed" "nested run --stage all --name hs-testlab-[0-9-]*-b --keep" cat "$B/nested.log"
check_out "restore runs on the second VM" "nested run --stage restore --name hs-testlab-[0-9-]*-b" cat "$B/nested.log"
check_out "the pool stage" "nested run --stage pool" cat "$B/nested.log"
check_out "the disks of the stage are named" "HS_NESTED_DISKS=pool1=p1 pool2=p2" cat "$B/nested.env.log"
check_out "the backup password goes by file" "HS_NESTED_BACKUP_PASS_FILE=.*backup-pass" cat "$B/nested.env.log"
check_out "virtual disks are made" "storage volume create default hs-testlab-[0-9-]*-bk --type=block" cat "$B/incus.log"
check_out "the backup disk moves to the second VM" "config device add hs-testlab-[0-9-]*-b bk disk" cat "$B/incus.log"
check_out "the password is pulled with incus file pull" "file pull hs-testlab-[0-9-]*/var/lib/hs/restic-password" cat "$B/incus.log"
check_out "the disks are deleted afterwards" "storage volume delete default hs-testlab-[0-9-]*-p1" cat "$B/incus.log"
check_out "the second VM is deleted" "delete -f hs-testlab-[0-9-]*-b" cat "$B/incus.log"
check_out "the browser gets the VM address" "run --url http://10.0.0.5:8480" cat "$B/browser.log"
check_out "the address is read on the console of the VM" "nested run --stage address --name hs-testlab-" cat "$B/nested.log"
check_eq "the backup password is not kept" "0" "$(find "$B/state/runs" -name '*backup-pass*' | wc -l | tr -d ' ')"

echo "-- one stage by name needs 1 and 2 first"
reset
$T run --stage rollback --yes --foreground >/dev/null 2>&1; rc=$?
check_eq "exit 0" "0" "$rc"
check_eq "stages 1, 2 and 3 ran" "ok ok ok" "$(res 1) $(res 2) $(res 3)"
check_eq "no stage 4 file" "no" "$([ -f "$B/state/runs/$(lastrun)/stage-4.json" ] && echo yes || echo no)"
reset
$T run --stage 5 --yes --foreground >/dev/null 2>&1
check_eq "a number works too" "ok" "$(res 5)"

echo "-- a stage fails"
reset; export FAKE_FAIL_STAGE=rollback
$T run --yes --foreground >/dev/null 2>&1; rc=$?
check_eq "exit 1" "1" "$rc"
check_eq "stage 3 failed" "failed" "$(res 3)"
check_eq "the stages after it still ran" "ok ok" "$(res 4) $(res 5)"
check_out "a push message names stage 3" "Stage 3 of the test-lab" cat "$B/notify.log"
reset; export FAKE_FAIL_STAGE=restore
$T run --yes --foreground >/dev/null 2>&1; rc=$?
check_eq "a failed restore fails stage 4" "failed" "$(res 4)"

echo "-- stage 6 starts the browser run with its options and no other word"
reset
$T run --stage 6 --yes --foreground >/dev/null 2>&1
check_match "the browser run gets exactly its options" \
  '^run --url http://[0-9.]+:8480 --nav [^ ]+/web/src/nav\.js --out [^ ]+/result-browser\.json$' "$(cat "$B/browser.log")"

echo "-- the console gives no address: stage 6 is an error, the browser is not started"
reset; export FAKE_ADDRESS=""
$T run --stage 6 --yes --foreground >/dev/null 2>&1
check_eq "stage 6 error" "error" "$(res 6)"
check_eq "no browser run" "no" "$([ -s "$B/browser.log" ] && echo yes || echo no)"
unset FAKE_ADDRESS

echo "-- no browser on this server: stage 6 is skipped, not failed"
reset; export FAKE_BROWSER_RC=3
$T run --yes --foreground >/dev/null 2>&1; rc=$?
check_eq "exit 3" "3" "$rc"
check_eq "stage 6 skipped" "skipped" "$(res 6)"
check_eq "no push message" "" "$(nlog notify)"
reset; export FAKE_BROWSER_RC=1
$T run --yes --foreground >/dev/null 2>&1; rc=$?
check_eq "a page that fails is exit 1" "1" "$rc"
check_eq "stage 6 failed" "failed" "$(res 6)"

echo "-- stage 1 fails: later stages are skipped"
reset; export FAKE_MODE=iso-fail
$T run --yes --foreground >/dev/null 2>&1
check_eq "stages 2 to 6 skipped" "skipped skipped skipped skipped skipped" "$(res 2) $(res 3) $(res 4) $(res 5) $(res 6)"

echo "-- stage 2 fails"
reset; export FAKE_MODE=smoke-fail
$T run --yes --foreground >/dev/null 2>&1; rc=$?
check_eq "exit 1" "1" "$rc"
check_eq "stage 1 ok" "ok" "$(res 1)"
check_eq "stage 2 failed" "failed" "$(res 2)"
check_out "a push message names the stage" "problem Test-lab failed Stage 2" cat "$B/notify.log"
check_out "event failed" "started failed" echo "$(events)"
check_out "the VM is still deleted" "delete -f hs-testlab-" cat "$B/incus.log"

echo "-- stage 1 fails: stage 2 is skipped"
reset; export FAKE_MODE=iso-fail
$T run --yes --foreground >/dev/null 2>&1; rc=$?
check_eq "exit 1" "1" "$rc"
check_eq "stage 1 failed" "failed" "$(res 1)"
check_eq "stage 2 skipped" "skipped" "$(res 2)"

echo "-- this machine cannot run nested VMs"
reset; export FAKE_PREFLIGHT_RC=3
$T run --yes --foreground >/dev/null 2>&1; rc=$?
check_eq "exit 3" "3" "$rc"
check_eq "both stages skipped" "skipped skipped" "$(res 1) $(res 2)"
check_eq "no ISO was built" "" "$(nlog build)"
check_eq "a skip sends no push message" "" "$(nlog notify)"
check_out "event skipped" "started skipped" echo "$(events)"

echo "-- infrastructure errors"
reset; export FAKE_FETCH_FAIL=1
$T run --yes --foreground >/dev/null 2>&1; rc=$?
check_eq "a failed fetch is exit 4" "4" "$rc"
check_eq "stage 1 error" "error" "$(res 1)"
check_out "and a push message" "Test-lab failed" cat "$B/notify.log"
reset; export FAKE_BUILD_FAIL=1
$T run --yes --foreground >/dev/null 2>&1; rc=$?
check_eq "a failed ISO build is exit 4" "4" "$rc"
check_eq "the harness did not start" "" "$(nlog nested)"

echo "-- a run at the same time"
reset; mkdir -p "$B/state"
if have flock; then
  ( exec 8>"$B/state/lock"; flock -n 8; check_out "refused while the lock is held" "Another test-lab run" $T run --yes --foreground )
fi

echo "-- background and the job"
reset
out=$($T run --yes --background 2>&1); rc=$?
check_eq "starts and exits 0" "0" "$rc"
check_out "the job runs the command in the foreground with --yes" "testlab.sh run --ref develop --stage all --yes --foreground" cat "$B/systemd-run.log"
check_out "named after the command" "description=hs testlab run develop" cat "$B/systemd-run.log"
check_eq "nothing was fetched by the starter" "" "$(nlog git)"

echo "-- only the last runs are kept"
reset
for _ in 1 2 3; do HS_TESTLAB_KEEP=2 $T run --stage 1 --yes --foreground >/dev/null 2>&1; sleep 1; done
check_eq "two run folders" "2" "$(ls "$B/state/runs" | wc -l | tr -d ' ')"

echo "-- results"
reset
check_out "empty" "No test-lab run yet" $T results
check_eq "empty list" "" "$($T results --list)"
$T run --yes --foreground >/dev/null 2>&1
lines=$($T results --list)
check_eq "one line per stage for one run" "6" "$(wc -l <<<"$lines" | tr -d ' ')"
check_out "tab separated: run, stage, result, exit, ref, commit" $'^[0-9-]+\t1\tok\t0\tdevelop\t0123456789abcdef' echo "$lines"
have column && check_out "a table for people" "Result" $T results

echo "-- stage 7: the upgrade test (#435)"
reset
$T run --stage all --dry-run 2>&1 | grep -q "7 (upgrade)"; check_eq "stage 7 is not part of all" "1" "$?"
out=$($T run --stage upgrade --dry-run 2>&1); rc=$?
check_eq "the plan exits 0" "0" "$rc"
check_out "the plan names the release" "newest vX.Y.Z tag" echo "$out"
check_out "and says it was not tested" "Not tested on hardware yet" echo "$out"
check_eq "a dry run starts nothing" "" "$(nlog git)$(nlog nested)"
$T run --stage 7 --from v0.1 --dry-run >/dev/null 2>&1; rc=$?
check_eq "a release that is no tag is refused" "1" "$rc"
$T run --stage 1 --from v0.1.0 --dry-run >/dev/null 2>&1; rc=$?
check_eq "--from is for stage 7 only" "2" "$rc"
reset
$T run --stage upgrade --ref develop --yes --foreground >/dev/null 2>&1; rc=$?
check_eq "a green upgrade exits 0" "0" "$rc"
check_eq "stage-7.json says ok" "ok" "$(res 7)"
check_out "the newest release tag is used (v0.1.10 beats v0.1.1, no beta)" "fetch -q --depth 1 origin refs/tags/v0.1.10" nlog git
check_out "the release ISO is installed first" "run --stage iso --iso .*homeserver-installer.iso --name hs-testlab-.* --keep" nlog nested
check_out "then the upgrade runs on that VM" "run --stage upgrade --name hs-testlab-" nlog nested
check_eq "no stage 1 file for it" "no" "$([ -e "$B/state/runs/$(lastrun)/stage-1.json" ] && echo yes || echo no)"
check_out "results lists stage 7" "	7	ok" $T results --list
reset; FAKE_FAIL_STAGE=upgrade $T run --stage 7 --yes --foreground >/dev/null 2>&1; rc=$?
check_eq "a failed upgrade exits 1" "1" "$rc"
check_eq "and is written as failed" "failed" "$(res 7)"
check_out "and sends a push message" "Test-lab failed" nlog notify
reset; FAKE_MODE=iso-fail $T run --stage 7 --yes --foreground >/dev/null 2>&1; rc=$?
check_eq "the release does not install: exit 1" "1" "$rc"
reset; FAKE_NO_TAGS=1 $T run --stage 7 --yes --foreground >/dev/null 2>&1; rc=$?
check_eq "no release yet: skipped, exit 3" "3" "$rc"
check_eq "written as skipped" "skipped" "$(res 7)"
reset; FAKE_PREFLIGHT_RC=1 $T run --stage 7 --yes --foreground >/dev/null 2>&1; rc=$?
check_eq "no nested VMs here: exit 3" "3" "$rc"

echo "-- the ISO cache (one build per commit)"
reset
S1=1111111111111111111111111111111111111111; S2=2222222222222222222222222222222222222222
S3=3333333333333333333333333333333333333333; S4=4444444444444444444444444444444444444444
runs() { FAKE_SHA=$1 $T run --stage 1 --ref develop --yes --foreground 2>&1; }
out=$(runs $S1); rc=$?
check_eq "a first run builds" "1" "$(nlog build | wc -l | tr -d ' ')"
check_out "and says so in one line" "ISO of $S1 built" echo "$out"
check_eq "the ISO is in the cache under the full sha" "yes" "$([ -f "$B/state/iso-cache/$S1/homeserver-installer.iso" ] && [ -f "$B/state/iso-cache/$S1/.complete" ] && echo yes || echo no)"
check_out "the harness gets the cached ISO" "stage iso --iso $B/state/iso-cache/$S1/homeserver-installer.iso" nlog nested
out=$(runs $S1)
check_eq "the same commit builds nothing again" "1" "$(nlog build | wc -l | tr -d ' ')"
check_out "and says it came from the cache" "ISO of $S1 from the cache" echo "$out"
out=$(runs $S2)
check_eq "another commit is never served the ISO of the first" "2" "$(nlog build | wc -l | tr -d ' ')"
check_out "it is built" "ISO of $S2 built" echo "$out"
check_out "the harness gets the ISO of that commit" "stage iso --iso $B/state/iso-cache/$S2/" nlog nested
echo "-- an interrupted copy is never served"
rm -f "$B/state/iso-cache/$S2/.complete"
runs $S2 >/dev/null
check_eq "a folder without .complete is rebuilt" "3" "$(nlog build | wc -l | tr -d ' ')"
echo wrong > "$B/state/iso-cache/$S2/.complete"
runs $S2 >/dev/null
check_eq "a .complete of another sha is rebuilt" "4" "$(nlog build | wc -l | tr -d ' ')"
echo "-- the last 3 stay"
runs $S3 >/dev/null; runs $S4 >/dev/null
check_eq "three folders are kept" "3" "$(ls -1 "$B/state/iso-cache" | wc -l | tr -d ' ')"
check_eq "the oldest is gone" "no" "$([ -e "$B/state/iso-cache/$S1" ] && echo yes || echo no)"
check_eq "the newest is there" "yes" "$([ -d "$B/state/iso-cache/$S4" ] && echo yes || echo no)"
HS_TESTLAB_ISO_KEEP=1 runs $S4 >/dev/null
check_eq "HS_TESTLAB_ISO_KEEP changes the number" "1" "$(ls -1 "$B/state/iso-cache" | wc -l | tr -d ' ')"
echo "-- a failed build caches nothing"
reset
FAKE_BUILD_FAIL=1 runs $S1 >/dev/null; rc=$?
check_eq "nothing in the cache" "0" "$(ls -A "$B/state/iso-cache" 2>/dev/null | wc -l | tr -d ' ')"
echo "-- stage 7 keys the release ISO by the sha of the tag"
reset
O1=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa; O2=bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb
out=$($T run --stage 7 --ref develop --yes --foreground 2>&1)
check_out "the release ISO is built" "ISO of $O1 built \(release v0.1.10\)" echo "$out"
out=$($T run --stage 7 --ref develop --yes --foreground 2>&1)
check_out "and taken from the cache the next time" "ISO of $O1 from the cache" echo "$out"
check_eq "one build for two runs" "1" "$(nlog build | wc -l | tr -d ' ')"
check_out "the VM installs the cached ISO" "stage iso --iso $B/state/iso-cache/$O1/" nlog nested
FAKE_OLD_SHA=$O2 $T run --stage 7 --ref develop --yes --foreground >/dev/null 2>&1
check_eq "a release tag that moved is built again" "2" "$(nlog build | wc -l | tr -d ' ')"

echo "-- the golden VM (stages 3 and up start from a copy of the installed system)"
reset
G1=5555555555555555555555555555555555555555; G2=6666666666666666666666666666666666666666; G3=7777777777777777777777777777777777777777
gruns() { FAKE_SHA=$1 $T run --stage "$2" --ref develop --yes --foreground 2>&1; }
out=$(gruns $G1 5)
check_out "the first run keeps a golden copy" "Golden copy of $G1 kept" echo "$out"
check_eq "the golden VM exists" "yes" "$([ -e "$B/vms/hs-golden-555555555555-homeserver" ] && echo yes || echo no)"
check_eq "its password is kept" "yes" "$([ -f "$B/state/golden/$G1-homeserver/password" ] && echo yes || echo no)"
check_eq "the first run built the ISO" "1" "$(nlog build | wc -l | tr -d ' ')"
out=$(gruns $G1 5)
check_out "the second run starts from the golden copy" "from the golden copy" echo "$out"
check_eq "no second ISO build" "1" "$(nlog build | wc -l | tr -d ' ')"
check_eq "no second install" "1" "$(nlog nested | grep -c -- '--stage all' | tr -d ' ')"
check_out "the stage ran on the copy with the kept password" "HS_NESTED_PASSWORD_FILE=$B/state/golden/$G1-homeserver/password" cat "$B/nested.env.log"
check_eq "stages 1 and 2 are written as ok" "ok" "$(res 1)"
out=$(gruns $G1 1)
check_eq "stage 1 alone never uses it" "no" "$(grep -c 'golden copy' <<<"$out" | sed 's/^[1-9].*/yes/; s/^0$/no/')"
echo "-- a failed copy installs normally"
reset; gruns $G1 5 >/dev/null; FAKE_COPY_FAIL=1 gruns $G1 5 >/dev/null
check_eq "the ISO came from the cache, the harness ran the install" "yes" "$([ "$(nlog nested | grep -c -- '--stage all')" -ge 2 ] && echo yes || echo no)"
echo "-- HS_TESTLAB_GOLDEN=0 and a VM that does not stop"
reset; HS_TESTLAB_GOLDEN=0 gruns $G1 5 >/dev/null
check_eq "off: no golden VM" "no" "$([ -e "$B/vms/hs-golden-555555555555-homeserver" ] && echo yes || echo no)"
reset; out=$(FAKE_STOP_FAIL=1 gruns $G1 5)
check_out "no stop: said so" "golden copy was not made" echo "$out"
echo "-- the last 2 stay"
reset; gruns $G1 5 >/dev/null; gruns $G2 5 >/dev/null; gruns $G3 5 >/dev/null
check_eq "two golden folders" "2" "$(ls -1 "$B/state/golden" | wc -l | tr -d ' ')"
check_eq "the oldest VM is deleted too" "no" "$([ -e "$B/vms/hs-golden-555555555555-homeserver" ] && echo yes || echo no)"

echo "-- the instance lock (ADR 0038 JR32): each change under the locks of exactly its VMs, nothing locked in between"
reset
GL=8888888888888888888888888888888888888888; gold=hs-golden-888888888888-homeserver
FAKE_SHA=$GL $T run --ref develop --yes --foreground >/dev/null 2>&1; rc=$?
check_eq "a run with free locks passes" "0" "$rc"
vm='hs-testlab-[0-9]+-[0-9]+'
lk() { check_out "$1" "$2" nlog locks; }
lk "the stop before the golden copy" "^via=1 held=\[ ($vm) \] stop \1 --timeout 120$"
lk "the golden copy holds both VMs in one take" "^via=1 held=\[ $gold ($vm) \] copy \1 $gold$"
lk "a disk is attached under the lock of its VM" "^via=1 held=\[ ($vm) \] config device add \1 f1 "
lk "the backup disk leaves the first VM under its lock" "^via=1 held=\[ ($vm) \] config device remove \1 bk$"
lk "and reaches the second under that one's" "^via=1 held=\[ ($vm-b) \] config device add \1 bk "
lk "the cleanup deletes under the lock" "^via=1 held=\[ ($vm) \] delete -f \1$"
lk "a virtual disk is no instance: checked, no lock" "^via=1 held=\[ \] storage volume create "
check_eq "no change ran without the check or without a lock of its VM" "" \
  "$(grep -E ' (stop|start|copy|delete|config device) ' <<<"$(nlog locks)" | grep -vE 'storage volume' | grep -E '^via= |held=\[ \]' || true)"
check_eq "the harness never ran under a lock of testlab.sh" "" "$(nlog nested-locked)"
rm -f "$B/locks.log"
FAKE_SHA=$GL $T run --stage 5 --ref develop --yes --foreground >/dev/null 2>&1
lk "the copy back from the golden VM holds both" "^via=1 held=\[ $gold ($vm) \] copy $gold \1$"

# hold <call...>: another process keeps a lock until unhold (60 s at most)
hold() {
  : > "$B/hold.keep"; rm -f "$B/hold.ready"
  timeout 60 bash -c '. "$1/lib/ilock.sh"; ilock_what="a test update"; "${@:3}" || exit 1; : > "$2/hold.ready"
    for _ in {1..600}; do [ -e "$2/hold.keep" ] || break; sleep 0.1; done' holder.sh "$SCRIPTS" "$B" "$@" &
  holder=$!
  for _ in {1..100}; do [ ! -e "$B/hold.ready" ] || return 0; sleep 0.1; done
  fail "the holder did not start"
}
unhold() { rm -f "$B/hold.keep"; wait "$holder" 2>/dev/null || true; }
changes() { grep -E '^(stop|start|copy|delete|config device)' "$B/incus.log" 2>/dev/null || true; }

echo "-- an update that does not end: each step waits, then fails; the cleanup says what is left"
for caller in "" job; do
  reset; hold ilock_all_hold
  t0=$SECONDS; out=$(HS_CALLER=$caller HS_TESTLAB_LOCK_WAIT=2 $T run --stage 5 --yes --foreground 2>&1); rc=$?; t1=$SECONDS
  unhold
  who=${caller:-a person}
  check_eq "$who: the stage that needs a change fails (exit 4)" "4" "$rc"
  check_eq "$who: stage 5 is an error" "error" "$(res 5)"
  check_eq "$who: it waited" "yes" "$([ $((t1 - t0)) -ge 4 ] && echo yes || echo no)"
  check_out "$who: and names who held the lock" "all instances are being changed by a test update" echo "$out"
  check_out "$who: the golden copy says it was not made" "golden copy was not made" echo "$out"
  check_eq "$who: not one change ran" "" "$(changes)"
  check_out "$who: the cleanup waits too" "Waiting up to 2 s to delete the test VM hs-testlab-" echo "$out"
  check_out "$who: names the VM that is left and how to remove it" "test VM (hs-testlab-[0-9-]+) is left.*incus delete -f \1" echo "$out"
  check_out "$who: the result is still written and sent" "Test-lab failed Stage 5" nlog notify
done

echo "-- a cleanup wait that is killed has already said what is left (a stopped unit: TERM to every process, tee too, later KILL)"
reset; hold ilock_all_hold
HS_TESTLAB_LOCK_WAIT=40 setsid bash "$SCRIPTS/testlab.sh" run --stage 5 --yes --foreground >/dev/null 2>&1 &
run=$!
for _ in {1..200}; do grep -q 'run --stage all' "$B/nested.log" 2>/dev/null && break; sleep 0.1; done
sleep 2; kill -TERM -- "-$run"
log_says() { grep -Eq "$1" "$B"/state/runs/*/run.log 2>/dev/null; }
for _ in {1..150}; do ! log_says 'incus delete -f hs-testlab-[0-9]+-[0-9]+' || break; sleep 0.1; done   # the second of the two lines: killing after the first can lose it
kill -KILL -- "-$run" 2>/dev/null; wait "$run" 2>/dev/null
unhold
check "the log names the VM it waits for" log_says 'Waiting up to 40 s to delete the test VM hs-testlab-'
check "and how to remove it by hand" log_says 'incus delete -f hs-testlab-[0-9]+-[0-9]+'

echo "-- a timer's quiet skip stays (JR14): during a pool change a caller marked as a timer does not wait"
reset; hold ilock_all_hold; : > "$HS_LOCK_ADMIN"
t0=$SECONDS; out=$(HS_CALLER=timer HS_TESTLAB_LOCK_WAIT=40 $T run --stage 5 --yes --foreground 2>&1); rc=$?; t1=$SECONDS
unhold; rm -f "$HS_LOCK_ADMIN"
check_eq "the step fails" "4" "$rc"
check_eq "at once" "yes" "$([ $((t1 - t0)) -lt 30 ] && echo yes || echo no)"

echo "-- a VM that was never made is not waited for"
reset; hold ilock_all_hold
t0=$SECONDS; out=$(HS_TESTLAB_LOCK_WAIT=40 FAKE_PREFLIGHT_RC=3 $T run --yes --foreground 2>&1); rc=$?; t1=$SECONDS
unhold
check_eq "exit 3 as before" "3" "$rc"
check_eq "no wait" "yes" "$([ $((t1 - t0)) -lt 30 ] && echo yes || echo no)"
check_eq "and nothing is called left" "0" "$(grep -c ' is left' <<<"$out")"

echo "-- a lock that is freed in time: the step goes on"
reset; hold ilock_all_hold
( for _ in {1..300}; do ls "$B"/state/runs/*/stage-2.json >/dev/null 2>&1 && break; sleep 0.1; done; sleep 3; rm -f "$B/hold.keep" ) &
releaser=$!
out=$(HS_TESTLAB_LOCK_WAIT=40 $T run --stage 5 --yes --foreground 2>&1); rc=$?
wait "$releaser"; unhold
check_eq "the run passes" "0" "$rc"
check_out "the golden copy was made after the wait" "Golden copy of .* kept" echo "$out"

echo "-- the golden VM held by someone else"
GP1=5555555555555555555555555555555555555555; GP2=6666666666666666666666666666666666666666; GP3=7777777777777777777777777777777777777777
reset; FAKE_SHA=$GP1 $T run --stage 5 --yes --foreground >/dev/null 2>&1
hold ilock_hold hs-golden-555555555555-homeserver
out=$(FAKE_SHA=$GP1 HS_TESTLAB_LOCK_WAIT=1 $T run --stage 5 --yes --foreground 2>&1); rc=$?
unhold
check_eq "busy copy: the run installs from the ISO and passes" "0" "$rc"
check_out "says who" "'hs-golden-555555555555-homeserver' is being changed by a test update" echo "$out"
check_out "and that it installs" "installing from the ISO" echo "$out"
check_out "the busy golden VM is not replaced" "old one could not be deleted" echo "$out"
if real_flock; then
  reset; FAKE_SHA=$GP1 $T run --stage 5 --yes --foreground >/dev/null 2>&1
  hold_recipe hs-golden-555555555555-homeserver
  out=$(FAKE_SHA=$GP1 HS_TESTLAB_LOCK_WAIT=1 $T run --stage 5 --yes --foreground 2>&1); rc=$?
  release_instance
  check_eq "a recipe holds the golden VM: the run passes without it" "0" "$rc"
  check_out "and names the install" "'hs-golden-555555555555-homeserver' is being changed by install of demo" echo "$out"
else skip "no real flock (Linux only): a recipe as the holder"; fi
reset
FAKE_SHA=$GP1 $T run --stage 5 --yes --foreground >/dev/null 2>&1; sleep 1; FAKE_SHA=$GP2 $T run --stage 5 --yes --foreground >/dev/null 2>&1; sleep 1
hold ilock_hold hs-golden-555555555555-homeserver
t0=$SECONDS; out=$(FAKE_SHA=$GP3 HS_TESTLAB_LOCK_WAIT=40 $T run --stage 5 --yes --foreground 2>&1); rc=$?; t1=$SECONDS
unhold
check_eq "pruning a busy copy does not fail the run" "0" "$rc"
check_eq "and does not wait" "yes" "$([ $((t1 - t0)) -lt 30 ] && echo yes || echo no)"
check_out "says the copy stays" "old golden copy hs-golden-555555555555-homeserver stays" echo "$out"
check_eq "its VM and folder are kept for a later run" "yes" "$([ -e "$B/vms/hs-golden-555555555555-homeserver" ] && [ -d "$B/state/golden/$GP1-homeserver" ] && echo yes || echo no)"

echo "-- the lock library of testlab.sh is its own, not that of the fetched ref"
reset; mkdir -p "$B/tree/scripts/lib"; echo 'exit 97' > "$B/tree/scripts/lib/ilock.sh"
$T run --yes --foreground >/dev/null 2>&1; rc=$?
check_eq "a ref with another library (and a harness that takes no lock) runs" "0" "$rc"
rm -rf "$B/tree/scripts/lib"

echo "-- the web route (testlab-change.sh)"
reset
out=$($C plan run 2>&1); rc=$?
check_eq "plan exits 0" "0" "$rc"
check_out "status ok" "^status.ok" echo "$out"
check_out "long" "^long.yes" echo "$out"
check_out "names the command" "^command.hs testlab run --ref develop --stage all" echo "$out"
out=$($C plan run --ref refs/pull/1/head 2>&1); rc=$?
check_eq "a pull request ref is refused" "1" "$rc"
check_out "with a reason" "^status.refused" echo "$out"
out=$($C start run --ref develop --stage 1 2>&1); rc=$?
check_eq "start exits 0" "0" "$rc"
check_out "started with a unit" "^status.started" echo "$out"
check_out "unit" "^unit.hs-job-testlab-" echo "$out"
check_out "the job is the foreground run of stage 1" "ref develop --stage 1 --yes --foreground" cat "$B/systemd-run.log"
check_out "an unknown action is refused" "^status.refused" $C start nope
printf '' > "$B/caps"
check_out "refused while the capability is off" "capability testlab" $C start run
printf 'testlab\n' > "$B/caps"

echo "-- wiring"
check_out "the web accepts only run with ref and stage" '"testlab": \[\{"fixed": \[r"\^run\$"\]' cat "$SCRIPTS/web-serve.py"
check_out "the nightly unit starts a background run on develop" "testlab.sh run --ref develop --stage all --yes --background" cat "$ROOT/capabilities/testlab/module.nix"
check_out "the timer exists only with testlabNightly" "mkIf hs.machine.testlabNightly" cat "$ROOT/capabilities/testlab/module.nix"
check_out "the capability is off by default" "default = 'false'" grep -A8 'key = "testlabNightly"' "$ROOT/config/schema.toml"

finish
