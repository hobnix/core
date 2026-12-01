#!/usr/bin/env bash
# scripts/storage-incident.sh (hobnix/server#255): the storage incident workflow against mocked command output (no root, no disks, no ZFS).
# ZFS mirror with one disk FAULTED, a SnapRAID array with a missing data disk, a failing disk behind an ONLINE member, the replace guard,
# pause/resume of the writing apps, the plan/start protocol for the web interface and the alert line. Not run on real hardware.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
export HS_PLAIN=1 HS_LANG=en HS_STATE_DIR=$WORK/state HS_BULK_TYPE_FILE=$WORK/bt HS_INCIDENT_PAUSED=$WORK/paused HS_LOCK_ADMIN=$WORK/noadmin HS_MACHINE_FILE=$WORK/machine.toml
unset HS_CALLER HS_GUIDED_TTY
mkdir -p "$WORK/m" "$WORK/state"
S=$SCRIPTS/storage-incident.sh
scen() { printf '%s' "$1" > "$WORK/scen"; }
echo zfs > "$WORK/bt"

# stand-ins; the scenario word is in $WORK/scen: zfs-degraded, zfs-resilver, snap-missing, smart, healthy
cat > "$WORK/m/pool.sh" <<'X'
#!/usr/bin/env bash
sc=$(cat "$(dirname "$0")/../scen")
case "$*" in
  "bulk --members")
    case "$sc" in
      zfs-degraded|zfs-resilver) printf 'ata-A_SERA\t4000000000\tONLINE\tmirror-0\tzfs\t-\nata-B_SERB\t4000000000\tFAULTED\tmirror-0\tzfs\t-\n' ;;
      smart) printf 'ata-A_SERA\t4000000000\tONLINE\tmirror-0\tzfs\t-\nata-B_SERB\t4000000000\tONLINE\tmirror-0\tzfs\t-\n' ;;
      snap-parity) printf 'data-01\t4000000000\tONLINE\tdata\text4\t-\t-\nparity-1\t0\tMISSING\tparity\t-\t-\t-\n' ;;
      snap-missing) printf 'data-01\t4000000000\tONLINE\tdata\text4\t-\t-\ndata-02\t0\tMISSING\tdata\t-\t-\t-\nparity-1\t4000000000\tONLINE\tparity\text4\t-\t-\n' ;;
      *) printf 'ata-A_SERA\t4000000000\tONLINE\tmirror-0\tzfs\t-\nata-B_SERB\t4000000000\tONLINE\tmirror-0\tzfs\t-\n' ;;
    esac ;;
  "fast --members") ;;
  "ssd --members") [ -f "$(dirname "$0")/../multi" ] && printf 'ata-S1_SS1\t1000000000\tONLINE\tmirror-0\tzfs\t-\nata-S2_SS2\t1000000000\tFAULTED\tmirror-0\tzfs\t-\n' ;;
  "ssd2 --members") ;;
  "tank --members") printf 'ata-A_SERA\t4000000000\tONLINE\tmirror-0\tzfs\t-\nata-B_SERB\t4000000000\tFAULTED\tmirror-0\tzfs\t-\n' ;;
  "--list-disks") [ -f "$(dirname "$0")/../newdisk" ] && printf 'ata-NEW_SERN\t4000000000\tfree\n' ;;
esac
X
cat > "$WORK/bin-zpool" <<'X'
#!/usr/bin/env bash
sc=$(cat "$(dirname "$0")/../scen")
[ "$4" = health ] || [ "$1" = status ] || true
case "$1 $2 $3 $4 $5" in
  "list -H -o health bulk") case "$sc" in zfs-*) echo DEGRADED ;; *) echo ONLINE ;; esac ;;
  "list -H -o health fast") exit 1 ;;
  "list -H -o health tank") echo DEGRADED ;;
  "list -H -o health ssd") [ -f "$(dirname "$0")/../multi" ] && echo DEGRADED || exit 1 ;;
  "list -H -o health ssd2") echo ONLINE ;;
  "status bulk   ") [ "$sc" = zfs-resilver ] && printf '  scan: resilver in progress since Sun Nov  8 10:00:00 2026\n\t800G resilvered, 26.67%% done, 02:10:00 to go\n' ;;
esac
exit 0
X
cat > "$WORK/m/dh.sh" <<'X'
#!/usr/bin/env bash
[ "$(cat "$(dirname "$0")/../scen")" = smart ] && printf 'sdb\t4000000000\tHDD\tMODEL SERB\tBAD\t30000\t12 pending sectors\tspinning\n'
exit 0
X
cat > "$WORK/m/mon.sh" <<'X'
#!/usr/bin/env bash
printf 'sda\t4000000000\tHDD\tbulk\t30\tPASS\t100\t0\t0\t0\tMODEL SERA\t1\tspinning\tzfs\n'
printf 'sdc\t4000000000\tHDD\ttank\t31\tPASS\t100\t0\t0\t0\tMODEL SERB\t1\tspinning\tzfs\n'
printf 'sdb\t4000000000\tHDD\tbulk\t31\tPASS\t100\t0\t0\t0\tMODEL SERB\t1\tspinning\tzfs\n'
X
cat > "$WORK/m/sov.sh" <<'X'
#!/usr/bin/env bash
sc=$(cat "$(dirname "$0")/../scen")
if [ "$sc" = snap-missing ] || [ "$sc" = snap-parity ]; then
  printf 'docs\tshares\t/bulk/shares/docs\toff\t1\t-\ton\tdata-01\t-\n'
  printf 'media\tshares\t/bulk/shares/media\toff\t1\t-\ton\tdata-01,data-02\timmich(rw),jelly(ro)\n'
else
  w=ro; [ -f "$(dirname "$0")/../twowriters" ] && w=rw
  printf 'docs\tshares\t/bulk/shares/docs\toff\t1\t-\ton\tbulk\timmich(rw),jelly(%s)\n' "$w"
fi
[ -f "$(dirname "$0")/../multi" ] && printf 'cdocs\tshares\t/bulk/shares/cdocs\ton\t1\t-\ton\tbulk\t-\n'
printf 'tankdocs\tshares\t/tank/shares/docs\toff\t1\t-\ton\ttank\t-\n'
printf 'fastone\tshares\t/fast/shares/x\toff\t1\t-\ton\tfast\t-\n'
X
cat > "$WORK/m/incus.sh" <<'X'
#!/usr/bin/env bash
case "$1" in list)   # the state question of a resume (-c ns) answers from ../states, or not at all with ../nostate
  if [ "$5" = ns ]; then
    [ ! -e "$(dirname "$0")/../nostate" ] || exit 1
    [ ! -e "$(dirname "$0")/../slowstate" ] || sleep 20   # a request that waits; what it says afterwards comes too late
    if [ -e "$(dirname "$0")/../states" ]; then cat "$(dirname "$0")/../states"; exit 0; fi
  fi
  if [ -f "$(dirname "$0")/../multi" ]; then printf 'immich,RUNNING,default\njelly,RUNNING,second\nplain,STOPPED,default\n'; else printf 'immich,RUNNING\njelly,RUNNING\n'; fi ;; *) d=$(dirname "$0")/..; echo "incus $*" >> "$d/calls"
  if [ "$1" = pause ]; then
    ! grep -qx "$2" "$d/paused" 2>/dev/null || echo "$2" >> "$d/noted"   # written down before the pause
    [ ! -e "$d/breaklist" ] || mkdir -p "$d/paused.new"                  # from here on the list cannot be rewritten
  fi
  ! grep -qx "$2" "$d/fail$1" 2>/dev/null ;; esac
X
cat > "$WORK/m/ctp.sh" <<'X'
#!/usr/bin/env bash
[ -f "$(dirname "$0")/../multi" ] || exit 0
printf 'default\tzfs\tfast\t-\t-\tssd/incus\nsecond\tzfs\tfast\t-\t-\tssd2/incus\n'
X
cat > "$WORK/m/jobs.sh" <<'X'
#!/usr/bin/env bash
[ -f "$(dirname "$0")/../job" ] && printf 'u1	%s	-	-	-	-	-	-	-	-	-	3	4
' "$(cat "$(dirname "$0")/../job")"
exit 0
X
cat > "$WORK/m/none.sh" <<'X'
#!/usr/bin/env bash
exit 0
X
cat > "$WORK/m/repl.sh" <<'X'
#!/usr/bin/env bash
echo "replace $*" >> "$(dirname "$0")/../calls"
X
mkdir -p "$WORK/bin"; cp "$WORK/bin-zpool" "$WORK/bin/zpool"; chmod +x "$WORK"/m/*.sh "$WORK/bin/zpool"
export HS_MANAGE_POOL=$WORK/m/pool.sh HS_ZPOOL=$WORK/bin/zpool HS_DISK_HEALTH=$WORK/m/dh.sh HS_MONITOR=$WORK/m/mon.sh HS_SHARE_OVERVIEW=$WORK/m/sov.sh \
  HS_INCUS=$WORK/m/incus.sh HS_CT_POOLS=$WORK/m/ctp.sh HS_JOBS=$WORK/m/jobs.sh HS_DISK_DETACH=$WORK/m/none.sh HS_DISK_REPLACE=$WORK/m/repl.sh
st() { bash "$S" --state "$@" 2>/dev/null; }
lines() { grep -c "^$1	" <<<"$out"; }

echo "-- healthy"
scen healthy; out=$(st)
check_eq "healthy: one ok line" "ok	-	no storage incident: every pool and every disk looks fine" "$out"
check_eq "healthy: no alert line" "" "$(bash "$S" --alert-line)"

echo "-- ZFS mirror, one disk FAULTED"
scen zfs-degraded; out=$(st)
check_eq "pool incident, error" "1" "$(grep -c '^incident	bulk:degraded	bulk	pool-degraded	error	' <<<"$out")"
check_eq "member down incident" "1" "$(grep -c '^incident	bulk:down:ata-B_SERB	bulk	member-down	error' <<<"$out")"
check_eq "the disk to pull is named with model and serial" "target	bulk	ata-B_SERB	sdb	MODEL SERB" "$(grep '^target' <<<"$out")"
check_eq "share is at risk" "share	bulk	docs	/bulk/shares/docs	at-risk" "$(grep '^share	bulk	docs' <<<"$out")"
check_eq "the writing app is found" "app	bulk	immich	RUNNING	docs	yes" "$(grep '^app	bulk	immich' <<<"$out")"
check_eq "the reading app does not write" "app	bulk	jelly	RUNNING	docs	no" "$(grep '^app	bulk	jelly' <<<"$out")"
check_eq "no new disk yet: phase detect" "phase	bulk	detect" "$(grep '^phase' <<<"$out")"
check_eq "pause is optional while a writer runs" "step	2	optional	Pause the apps that write to the pool" "$(grep '^step	2' <<<"$out")"
check_eq "alert line points at the workflow" "Guided steps: hs storage incident" "$(bash "$S" --alert-line)"
touch "$WORK/newdisk"; out=$(st)
check_eq "a free disk that is large enough: phase ready" "phase	bulk	ready" "$(grep '^phase' <<<"$out")"
check_eq "free disk listed" "free	ata-NEW_SERN	4000000000	free" "$(grep '^free' <<<"$out")"
check_eq "next step is the replace command" "1" "$(grep -c '^next	hs storage incident replace	' <<<"$out")"
rm -f "$WORK/newdisk"

echo "-- ZFS resilver running"
scen zfs-resilver; out=$(st)
check_eq "progress with percent" "1" "$(grep -c '^progress	bulk	resilver	26.67	' <<<"$out")"
check_eq "phase running" "phase	bulk	running" "$(grep '^phase' <<<"$out")"
check_eq "next step says wait" "1" "$(grep -c '^next	-	A replacement is running' <<<"$out")"

echo "-- SnapRAID, a data disk is missing"
echo snapraid > "$WORK/bt"; scen snap-missing; out=$(st)
check_eq "member incident" "1" "$(grep -c '^incident	bulk:down:data-02	bulk	member-down	error' <<<"$out")"
check_eq "no pool-degraded line for SnapRAID" "0" "$(grep -c 'pool-degraded' <<<"$out")"
check_eq "a share with files on the missing disk is unavailable" "share	bulk	media	/bulk/shares/media	unavailable" "$(grep '^share	bulk	media' <<<"$out")"
check_eq "a share on the healthy disk is only at risk" "share	bulk	docs	/bulk/shares/docs	at-risk" "$(grep '^share	bulk	docs' <<<"$out")"
check_eq "gone disk: nothing to pull" "target	bulk	data-02	-	-" "$(grep '^target' <<<"$out")"
echo zfs > "$WORK/bt"

echo "-- SMART BAD behind an ONLINE member"
scen smart; out=$(st)
check_eq "failing disk incident (warn)" "1" "$(grep -c '^incident	bulk:failing:ata-B_SERB	bulk	disk-failing	warn' <<<"$out")"
check_eq "pool itself is fine: no pool-degraded" "0" "$(grep -c 'pool-degraded' <<<"$out")"

echo "-- the replace guard"
scen zfs-degraded; : > "$WORK/calls"
rc=0; o=$(bash "$S" replace --member ata-A_SERA --disk x 2>&1) || rc=$?
check_eq "the good half of a degraded mirror is refused" "1" "$rc"
check_out "the refusal says why" "only good copy" echo "$o"
check_eq "nothing was handed to the replace command" "0" "$(grep -c '^replace' "$WORK/calls")"
rc=0; o=$(bash "$S" replace --disk ata-NEW_SERN 2>&1) || rc=$?; echo "$o" >&2
check_eq "the failed disk is replaced after the plan" "0" "$rc"
check_eq "handed to hs disk replace with member and disk" "replace --pool bulk --member ata-B_SERB --disk ata-NEW_SERN" "$(grep '^replace' "$WORK/calls")"
check_out "no free disk and no terminal: it says so" "No free disk" bash "$S" replace </dev/null
scen zfs-resilver
rc=0; bash "$S" replace --disk x >/dev/null 2>&1 || rc=$?
check_eq "a running replacement blocks a second one" "1" "$rc"

echo "-- a nearly full pool (HS_INCIDENT_FULL, level 2 of the automatic reaction) is affected on a healthy pool"
if real_flock; then   # to the end of the pause cases: a change of an instance is made only under its real lock
scen healthy; : > "$WORK/calls"; rm -f "$WORK/paused"
check_eq "full pool: incident line" "1" "$(HS_INCIDENT_FULL=bulk bash "$S" --state 2>/dev/null | grep -c '^incident	bulk:full	bulk	pool-full')"
HS_INCIDENT_FULL=bulk bash "$S" pause --yes >/dev/null 2>&1
check_eq "full pool: only the writer is frozen" "incus pause immich" "$(grep '^incus' "$WORK/calls")"
bash "$S" resume >/dev/null 2>&1; rm -f "$WORK/paused"

echo "-- pause and resume"
scen zfs-degraded; : > "$WORK/calls"; rm -f "$WORK/paused"
bash "$S" pause --yes >/dev/null 2>&1
check_eq "only the writer is frozen" "incus pause immich" "$(grep '^incus' "$WORK/calls")"
check_eq "it is remembered" "immich" "$(cat "$WORK/paused")"
check_eq "state says paused" "paused	yes	immich" "$(st | grep '^paused')"
bash "$S" resume >/dev/null 2>&1
check_eq "resume thaws exactly that one" "incus resume immich" "$(grep '^incus resume' "$WORK/calls")"
check_eq "and forgets it" "0" "$([ -e "$WORK/paused" ] && echo 1 || echo 0)"
rc=0; bash "$S" pause --yes jelly >/dev/null 2>&1 || rc=$?
check_eq "a read-only app is not paused" "0" "$(grep -c 'pause jelly' "$WORK/calls")"

echo "-- web plan/start"
out=$(bash "$S" plan pause 2>/dev/null)
check_eq "plan ok" "status	ok" "$(head -n1 <<<"$out")"
check_eq "plan names the app" "1" "$(grep -c '^step	freeze immich' <<<"$out")"
: > "$WORK/calls"; out=$(bash "$S" start pause 2>/dev/null)
check_eq "start done" "status	done" "$(tail -n1 <<<"$out")"
check_eq "start froze it" "incus pause immich" "$(grep '^incus' "$WORK/calls")"
rc=0; out=$(bash "$S" plan bogus 2>/dev/null) || rc=$?
check_eq "unknown action refused" "1" "$rc"
rm -f "$WORK/paused"
scen healthy; rc=0; out=$(bash "$S" plan pause 2>/dev/null) || rc=$?
check_eq "no incident: refused" "1" "$rc"

echo "-- pause and resume take the instance locks (ADR 0038 JR25)"
  scen zfs-degraded; : > "$WORK/twowriters"; : > "$WORK/calls"; rm -f "$WORK/paused" "$WORK/skipped"
  hold_instance immich
  t0=$SECONDS; rc=0; o=$(HS_INCIDENT_SKIPPED=$WORK/skipped bash "$S" pause --yes 2>&1) || rc=$?; took=$((SECONDS - t0))
  check_eq "one held: the pause still ends well" "0" "$rc"
  check_eq "one held: it waited about 10 s for that lock" "1" "$([ "$took" -ge 9 ] && [ "$took" -lt 30 ] && echo 1 || echo "0 ($took s)")"
  check_eq "one held: the other one is paused" "incus pause jelly" "$(grep '^incus' "$WORK/calls")"
  check_eq "one held: the held one is not listed as paused" "jelly" "$(cat "$WORK/paused" 2>/dev/null)"
  check_out "one held: it is named with the job that holds it" "immich was not paused: 'immich' is being changed by manage-ct\.sh \(job hs-job-ct-web-101010\)" echo "$o"
  check_eq "one held: the final line names only the paused one" "1" "$(grep -c 'Paused: jelly$' <<<"$o")"
  check_eq "one held: the caller is told which one was left out and who holds it" "immich	manage-ct.sh (job hs-job-ct-web-101010)" "$(cat "$WORK/skipped" 2>/dev/null)"
  : > "$WORK/calls"
  rc=0; out=$(bash "$S" start pause 2>/dev/null) || rc=$?   # two writers (the stand-in lists both as running), one of them held
  check_eq "web start, one held: success" "0" "$rc"
  check_eq "web start, one held: a note names it and the job" "1" "$(grep -c "^note	immich was not paused: .*hs-job-ct-web-101010" <<<"$out")"
  check_eq "web start, one held: status done is the first line" "status	done" "$(head -n1 <<<"$out")"
  check_eq "web start, one held: every line is key<TAB>value" "0" "$(grep -vc '	' <<<"$out")"
  check_eq "web start, one held: the other one is frozen" "incus pause jelly" "$(grep '^incus' "$WORK/calls")"
  release_instance

  echo "-- a recipe holds one, also while it waits at a question: the pause skips it after 10 s and names the install; resume refuses"
  rm -f "$WORK/paused"; : > "$WORK/calls"; hold_recipe immich
  t0=$SECONDS; rc=0; o=$(bash "$S" pause --yes 2>&1) || rc=$?; took=$((SECONDS - t0))
  check_eq "recipe holds: the pause ends well" "0" "$rc"
  check_eq "recipe holds: it waited about 10 s" "1" "$([ "$took" -ge 9 ] && [ "$took" -lt 30 ] && echo 1 || echo "0 ($took s)")"
  check_eq "recipe holds: only the other one is paused" "incus pause jelly" "$(grep '^incus' "$WORK/calls")"
  check_out "recipe holds: the install is named" "immich was not paused: 'immich' is being changed by install of demo \(job hs-job-recipe-demo-101010\)" echo "$o"
  printf 'immich\njelly\n' > "$WORK/paused"; : > "$WORK/calls"
  rc=0; o=$(bash "$S" resume 2>&1) || rc=$?
  check_eq "recipe holds: resume is refused with nothing thawed" "1 0" "$rc $(grep -c '^incus' "$WORK/calls")"
  check_out "recipe holds: resume names the install" "'immich' is being changed by install of demo" echo "$o"
  release_instance
  rm -f "$WORK/paused"

  echo "-- every instance to pause is held: nothing is paused, and that is a failure"
  rm -f "$WORK/twowriters" "$WORK/paused"; : > "$WORK/calls"; hold_instance immich
  rc=0; o=$(bash "$S" pause --yes 2>&1) || rc=$?
  check_eq "all held: the terminal pause fails" "1" "$rc"
  check_out "all held: it names the job" "immich.*manage-ct\.sh \(job hs-job-ct-web-101010\)" echo "$o"
  check_out "all held: says that nothing was paused" "Nothing was paused" echo "$o"
  check_eq "all held: no line claims a pause" "0" "$(grep -c 'Paused:' <<<"$o")"
  rc=0; out=$(bash "$S" start pause 2>/dev/null) || rc=$?
  check_eq "web start, all held: refused as a sys command" "1 status	refused code	instance.busy" "$rc $(grep -E '^(status|code)	' <<<"$out" | paste -sd' ')"
  check_eq "web start, all held: the refusal is the whole answer" "status reason code" "$(cut -f1 <<<"$out" | grep -v '^fix$' | paste -sd' ')"
  check_eq "web start, all held: the reason names the job" "1" "$(grep -c "^reason	.*immich.*hs-job-ct-web-101010" <<<"$out")"
  check_eq "all held: nothing was frozen or listed" "0" "$(grep -c '^incus' "$WORK/calls")$([ -e "$WORK/paused" ] && echo " listed")"
  release_instance
  printf 'jelly\n' > "$WORK/paused"
  : > "$WORK/calls"; rm -f "$WORK/skipped"
  HS_INCIDENT_SKIPPED=$WORK/skipped bash "$S" pause --yes immich >/dev/null 2>&1
  check_eq "once free it is paused" "incus pause immich" "$(grep '^incus' "$WORK/calls")"
  check_eq "and added to the paused list" "jelly immich" "$(paste -sd' ' "$WORK/paused")"
  check_eq "nothing left out: the caller's file is empty" "0" "$(wc -c < "$WORK/skipped" | tr -d ' ')"

  echo "-- resume while one of the paused instances is held: refused as a whole"
  : > "$WORK/calls"; hold_instance immich
  rc=0; o=$(bash "$S" resume 2>&1) || rc=$?
  check_eq "resume, held: refused" "1" "$rc"
  check_out "resume, held: names the job" "'immich' is being changed by .*hs-job-ct-web-101010" echo "$o"
  rc=0; out=$(bash "$S" start resume 2>/dev/null) || rc=$?
  check_eq "web start resume, held: refused as a sys command" "1 status	refused code	instance.busy" "$rc $(grep -E '^(status|code)	' <<<"$out" | paste -sd' ')"
  check_eq "web start resume, held: no ok before the refusal" "0" "$(grep -c '^status	ok' <<<"$out")"
  check_eq "resume, held: nothing was thawed" "0" "$(grep -c '^incus' "$WORK/calls")"
  check_eq "resume, held: the list is unchanged" "jelly immich" "$(paste -sd' ' "$WORK/paused")"
  release_instance
  bash "$S" resume >/dev/null 2>&1
  check_eq "once free resume thaws both" "incus resume jelly incus resume immich" "$(grep '^incus' "$WORK/calls" | paste -sd' ')"
  check_eq "and the list is gone" "0" "$([ -e "$WORK/paused" ] && echo 1 || echo 0)"
  check "no lock is left held" instances_free

  echo "-- the paused list is changed under a lock of its own: a pause and a resume hold different instance locks"
  # the test holds that lock; what a command does to the list must wait for it
  printf 'jelly\n' > "$WORK/paused"; : > "$WORK/calls"
  exec 8>>"$WORK/paused.lock"; flock -x 8
  bash "$S" resume >/dev/null 2>&1 8>&- & bg=$!
  sleep 4
  check_eq "resume, list locked: it thawed but has not rewritten the list" "incus resume jelly|jelly" "$(grep '^incus' "$WORK/calls")|$(cat "$WORK/paused" 2>/dev/null)"
  echo other >> "$WORK/paused"   # what another command adds before the rewrite stays
  exec 8>&-; wait "$bg"
  check_eq "resume: the name added meanwhile stays listed" "other" "$(cat "$WORK/paused" 2>/dev/null)"
  : > "$WORK/calls"; exec 8>>"$WORK/paused.lock"; flock -x 8
  bash "$S" pause --yes immich >/dev/null 2>&1 8>&- & bg=$!
  sleep 4
  check_eq "pause, list locked: it waits, nothing is frozen before it is written down" "|other" "$(grep '^incus' "$WORK/calls")|$(paste -sd' ' "$WORK/paused")"
  exec 8>&-; wait "$bg"
  check_eq "pause: written down and frozen once the list is free" "incus pause immich|other immich" "$(grep '^incus' "$WORK/calls")|$(paste -sd' ' "$WORK/paused")"
  check "the lock of the list is left free" flock -n -x "$WORK/paused.lock" true
  rm -f "$WORK/paused"

  echo "-- incus refuses a pause: only what was paused counts"
  : > "$WORK/twowriters"; echo immich > "$WORK/failpause"; : > "$WORK/calls"
  rc=0; o=$(bash "$S" pause --yes 2>&1) || rc=$?
  check_eq "one fails: success" "0" "$rc"
  check_out "one fails: it is named" "Could not pause immich\." echo "$o"
  check_eq "one fails: the final line names only the paused one" "1" "$(grep -c 'Paused: jelly$' <<<"$o")"
  check_eq "one fails: only the paused one is listed" "jelly" "$(paste -sd' ' "$WORK/paused")"
  rc=0; out=$(bash "$S" start pause 2>/dev/null) || rc=$?
  check_eq "web, one fails: success, status first" "0 status	done" "$rc $(head -n1 <<<"$out")"
  check_eq "web, one fails: a note names it" "1" "$(grep -c '^note	Could not pause immich\.' <<<"$out")"
  check_eq "web, one fails: every line is key<TAB>value" "0" "$(grep -vc '	' <<<"$out")"
  rm -f "$WORK/paused"; printf 'immich\njelly\n' > "$WORK/failpause"
  rc=0; o=$(bash "$S" pause --yes 2>&1) || rc=$?
  check_eq "all fail: the terminal pause fails" "1" "$rc"
  check_out "all fail: names what failed" "Could not pause jelly\." echo "$o"
  check_out "all fail: says that nothing was paused" "Nothing was paused" echo "$o"
  check_eq "all fail: no line claims a pause or a busy app" "0" "$(grep -Ec 'Paused:|another command' <<<"$o")"
  rc=0; out=$(bash "$S" start pause 2>/dev/null) || rc=$?
  check_eq "web, all fail: refused with its own code" "1 status	refused code	incident.pause-failed" "$rc $(grep -E '^(status|code)	' <<<"$out" | paste -sd' ')"
  check_eq "web, all fail: the refusal is the whole answer" "status reason code" "$(cut -f1 <<<"$out" | paste -sd' ')"
  check_eq "web, all fail: the reason names both" "reason	Could not pause immich. Could not pause jelly." "$(grep '^reason' <<<"$out")"
  check_eq "all fail: nothing is listed" "0" "$([ -e "$WORK/paused" ] && echo 1 || echo 0)"
  echo jelly > "$WORK/failpause"; hold_instance immich
  rc=0; out=$(bash "$S" start pause 2>/dev/null) || rc=$?
  check_eq "web, one held and one fails: not called busy" "1 status	refused code	incident.pause-failed" "$rc $(grep -E '^(status|code)	' <<<"$out" | paste -sd' ')"
  check_eq "web, one held and one fails: the reason names both" "1" "$(grep '^reason' <<<"$out" | grep 'hs-job-ct-web-101010' | grep -c 'Could not pause jelly\.')"
  release_instance
  rm -f "$WORK/failpause" "$WORK/twowriters" "$WORK/paused"

  echo "-- the name is written down before the pause; a failed pause takes back only what this run wrote"
  rm -f "$WORK/noted"; bash "$S" pause --yes >/dev/null 2>&1
  check_eq "listed before incus pauses it" "immich" "$(cat "$WORK/noted" 2>/dev/null)"
  echo immich > "$WORK/failpause"; printf 'immich\n' > "$WORK/paused"
  bash "$S" pause --yes immich >/dev/null 2>&1
  check_eq "a failed pause keeps a name that was listed before" "immich" "$(cat "$WORK/paused" 2>/dev/null)"
  echo other > "$WORK/paused"; : > "$WORK/breaklist"
  rc=0; o=$(bash "$S" pause --yes immich 2>&1) || rc=$?
  check_eq "the name cannot be taken back: the old list is kept whole" "other immich" "$(paste -sd' ' "$WORK/paused")"
  check_out "and it is said" "immich is still on the list of paused apps" echo "$o"
  rmdir "$WORK/paused.new"; rm -f "$WORK/breaklist" "$WORK/failpause" "$WORK/paused"

  echo "-- the list cannot be written: the apps are paused anyway, and the command says which are not listed"
  : > "$WORK/twowriters"
  for broken in paused.lock paused.new; do   # a folder where the lock file or the new list belongs: not even root can write it
    rm -rf "$WORK/paused" "$WORK/paused.lock" "$WORK/unlisted"; echo other > "$WORK/paused"; mkdir "$WORK/$broken"; : > "$WORK/calls"
    rc=0; o=$(HS_INCIDENT_UNLISTED=$WORK/unlisted bash "$S" pause --yes 2>&1) || rc=$?
    check_eq "$broken: the command fails" "1" "$rc"
    check_eq "$broken: both are paused all the same" "incus pause immich incus pause jelly" "$(grep '^incus' "$WORK/calls" | paste -sd' ')"
    check_out "$broken: says how to resume the first by hand" "immich is paused but not on the list.*incus resume immich" echo "$o"
    check_out "$broken: and the second" "jelly is paused but not on the list.*incus resume jelly" echo "$o"
    check_eq "$broken: no line says that one was not paused" "0" "$(grep -Eic 'not paused|nothing was paused|could not pause' <<<"$o")"
    check_eq "$broken: the old list is kept" "other" "$(cat "$WORK/paused")"
    check_eq "$broken: the caller is told the names" "immich jelly" "$(paste -sd' ' "$WORK/unlisted" 2>/dev/null)"
    rc=0; out=$(bash "$S" start pause 2>/dev/null) || rc=$?
    check_eq "$broken, web: refused with its own code" "1 status	refused code	incident.list-unwritten" "$rc $(grep -E '^(status|code)	' <<<"$out" | paste -sd' ')"
    check_eq "$broken, web: the refusal is the whole answer" "status reason code" "$(cut -f1 <<<"$out" | paste -sd' ')"
    check_eq "$broken, web: the reason names both ways to resume" "1" "$(grep '^reason' <<<"$out" | grep 'incus resume immich' | grep -c 'incus resume jelly')"
    check "$broken: no instance lock is left held" instances_free
    rmdir "$WORK/$broken"
  done
  rm -f "$WORK/twowriters" "$WORK/paused" "$WORK/paused.lock"

  echo "-- resume: a listed app that is not paused (a run stopped between the note and the pause) does not stay"
  echo immich > "$WORK/paused"; echo immich > "$WORK/failresume"
  rc=0; o=$(bash "$S" resume 2>&1) || rc=$?
  check_eq "it ends well and the list is gone" "0 gone" "$rc $([ -e "$WORK/paused" ] && echo there || echo gone)"
  check_out "it says that incus did not resume it" "Could not resume immich\." echo "$o"
  rm -f "$WORK/failresume"

  echo "-- resume: incus fails for one; it stays listed unless Incus says that it is not frozen any more"
  # the events: a stand-in for the python that writes the event log keeps kind and subject
  printf '#!/usr/bin/env bash\n[ "${2:-}" = emit ] || exec python3 "$@"\necho "$3 $4" >> "$(dirname "$0")/../events"\n' > "$WORK/m/py.sh"; chmod +x "$WORK/m/py.sh"
  resume() { HS_PYTHON=$WORK/m/py.sh HS_EVENT_NOROOT=1 bash "$S" "$@" 2>&1; }
  resumed() { grep '^storage\.incident-resume ' "$WORK/events" 2>/dev/null | cut -d' ' -f2 | paste -sd' '; }
  echo immich > "$WORK/failresume"
  for state in FROZEN ERROR unreadable; do
    printf 'immich\njelly\n' > "$WORK/paused"; : > "$WORK/calls"; rm -f "$WORK/events" "$WORK/nostate" "$WORK/states"
    if [ "$state" = unreadable ]; then : > "$WORK/nostate"; else printf 'immich,%s\njelly,RUNNING\n' "$state" > "$WORK/states"; fi
    rc=0; o=$(resume resume) || rc=$?
    check_eq "$state: the command fails" "1" "$rc"
    check_eq "$state: the other one is still resumed" "incus resume immich incus resume jelly" "$(grep '^incus' "$WORK/calls" | paste -sd' ')"
    check_eq "$state: the failed one stays listed, alone" "immich" "$(paste -sd' ' "$WORK/paused" 2>/dev/null)"
    check_out "$state: it is named, with what to do" "Not resumed.*: immich\. .*run resume again" echo "$o"
    check_eq "$state: no line says that all run again" "0" "$(grep -c 'The paused apps run again\.' <<<"$o")"
    check_eq "$state: an event for the resumed one only" "jelly" "$(resumed)"
    printf 'immich\njelly\n' > "$WORK/paused"
    rc=0; out=$(resume start resume) || rc=$?
    check_eq "$state, web: refused with its own code" "1 status	refused code	incident.resume-failed" "$rc $(grep -E '^(status|code)	' <<<"$out" | paste -sd' ')"
    check_eq "$state, web: the refusal is the whole answer" "status reason code" "$(cut -f1 <<<"$out" | paste -sd' ')"
    check_eq "$state, web: the reason names it" "1" "$(grep -c '^reason	Not resumed.*: immich\.' <<<"$out")"
    check "$state: no instance lock is left held" instances_free
  done
  rm -f "$WORK/nostate"
  echo "-- resume: the state question has a time limit, the locks are held meanwhile"
  printf 'immich\n' > "$WORK/paused"; printf 'jelly,RUNNING\n' > "$WORK/states"; : > "$WORK/slowstate"
  t0=$SECONDS; rc=0; o=$(HS_INCUS_STATE_WAIT=2 resume resume) || rc=$?; took=$((SECONDS - t0))
  check_eq "no answer in time: unknown, so it stays listed and the command fails" "1 immich" "$rc $(paste -sd' ' "$WORK/paused" 2>/dev/null)"
  check_eq "it does not wait for the late answer" "1" "$([ "$took" -lt 15 ] && echo 1 || echo "0 ($took s)")"
  check "no instance lock is left held" instances_free
  rm -f "$WORK/slowstate"
  for state in RUNNING STOPPED deleted; do
    printf 'immich\njelly\n' > "$WORK/paused"; rm -f "$WORK/events"
    if [ "$state" = deleted ]; then printf 'jelly,RUNNING\nimmich-2,FROZEN\n' > "$WORK/states"; else printf 'immich,%s\njelly,RUNNING\n' "$state" > "$WORK/states"; fi
    rc=0; o=$(resume resume) || rc=$?
    check_eq "$state: it ends well and the list is gone" "0 gone" "$rc $([ -e "$WORK/paused" ] && echo there || echo gone)"
    check_out "$state: it says that incus did not resume it" "Could not resume immich\." echo "$o"
    check_eq "$state: no event for the one incus did not resume" "jelly" "$(resumed)"
    printf 'immich\njelly\n' > "$WORK/paused"
    rc=0; out=$(resume start resume) || rc=$?
    check_eq "$state, web: done, and a note names it" "0 status	done note	Could not resume immich." "$rc $(grep -E '^status	done|^note	' <<<"$out" | paste -sd' ')"
    check_eq "$state, web: every line is key<TAB>value" "0" "$(grep -vc '	' <<<"$out")"
  done
  echo "-- resume: one stays frozen and the list cannot be written: both are said"
  printf 'immich\njelly\n' > "$WORK/paused"; printf 'immich,FROZEN\njelly,RUNNING\n' > "$WORK/states"
  rm -f "$WORK/paused.lock"; mkdir "$WORK/paused.lock"
  rc=0; out=$(resume start resume) || rc=$?
  check_eq "refused for the app that is still paused" "1 code	incident.resume-failed" "$rc $(grep '^code' <<<"$out")"
  check_eq "the reason names it and what is still listed" "1" "$(grep '^reason	Not resumed.*: immich\.' <<<"$out" | grep -c 'could not be written: jelly\.')"
  check_eq "the list is whole" "immich jelly" "$(paste -sd' ' "$WORK/paused")"
  rmdir "$WORK/paused.lock"; rm -f "$WORK/failresume" "$WORK/states" "$WORK/paused" "$WORK/events"

  echo "-- resume: the list cannot be written"
  echo immich > "$WORK/paused"; rm -f "$WORK/paused.lock"; mkdir "$WORK/paused.lock"; : > "$WORK/calls"
  rc=0; o=$(bash "$S" resume 2>&1) || rc=$?
  check_eq "it thaws, keeps the list and fails" "1|incus resume immich|immich" "$rc|$(grep '^incus' "$WORK/calls")|$(cat "$WORK/paused")"
  check_out "it says that the list still names them" "still on the list of paused apps.*immich" echo "$o"
  check_eq "it does not claim success" "0" "$(grep -c 'The paused apps run again\.$' <<<"$o")"
  rc=0; out=$(bash "$S" start resume 2>/dev/null) || rc=$?
  check_eq "web: the last status is the refusal with the code" "1 status	refused code	incident.list-unwritten" "$rc $(grep '^status' <<<"$out" | tail -n1) $(grep '^code' <<<"$out")"
  rmdir "$WORK/paused.lock"; rm -f "$WORK/paused"
else
  skip "no real flock (Linux only): the pause and resume cases"
fi

echo "-- human report"
scen zfs-degraded
out=$(bash "$S" 2>&1)
check_out "names the disk" "MODEL SERB" echo "$out"
check_out "names the affected share" "docs" echo "$out"
check_out "suggests the pause" "Suggestion: pause" echo "$out"
check_out "shows the next step" "hs storage incident replace" echo "$out"
echo "-- renamed pools (tank data zfs, ssd apps zfs)"
printf 'pools = { tank = { role = "data", kind = "zfs" }, ssd = { role = "apps", kind = "zfs" } }\n' > "$WORK/machine.toml"
scen healthy; out=$(st)
check_eq "renamed: incident on tank" "1" "$(grep -c '^incident	tank:degraded	tank	pool-degraded	error	' <<<"$out")"
check_eq "renamed: the disk to pull" "target	tank	ata-B_SERB	sdc	MODEL SERB" "$(grep '^target' <<<"$out")"
check_eq "renamed: share under /tank is at risk" "share	tank	tankdocs	/tank/shares/docs	at-risk" "$(grep '^share' <<<"$out")"
check_eq "renamed: legacy pool names are not read" "0" "$(grep -c 'bulk' <<<"$out")"

echo "-- instances by the pool of their root disk (two apps pools)"
printf 'pools = { tank = { role = "data", kind = "zfs" }, ssd = { role = "apps", kind = "zfs" }, ssd2 = { role = "apps", kind = "zfs" } }
' > "$WORK/machine.toml"
: > "$WORK/multi"; scen healthy; out=$(st)
check_eq "apps pool ssd degraded: its instances live on it, once each" "app	ssd	immich	RUNNING	pool	no
app	ssd	plain	STOPPED	pool	no" "$(grep '^app' <<<"$out")"
check_eq "an instance of the healthy second pool is not listed" "0" "$(grep -c jelly <<<"$out")"
rm -f "$WORK/multi" "$WORK/machine.toml"

echo "-- two degraded data pools (tank, bulk): free once, one app line, row order"
printf 'pools = { tank = { role = "data", kind = "zfs" }, bulk = { role = "data", kind = "zfs" } }
' > "$WORK/machine.toml"
scen zfs-degraded; touch "$WORK/newdisk"; out=$(st)
check_eq "two pools: both incidents, in row order" "bulk:degraded tank:degraded" "$(awk -F'	' '$1=="incident" && $4=="pool-degraded" { printf "%s%s", sep, $2; sep=" " }' <<<"$out")"
check_eq "two pools: the new disk is listed once" "1" "$(grep -c '^free	ata-NEW_SERN' <<<"$out")"
check_eq "two pools: a phase for each" "phase	bulk	ready
phase	tank	ready" "$(grep '^phase' <<<"$out")"
check_eq "two pools: step follows the first pool" "ready" "$(awk -F'	' '$1=="phase"{print $3; exit}' <<<"$out")"
rm -f "$WORK/newdisk" "$WORK/machine.toml"; scen healthy

echo "-- SnapRAID: replace job matched by member, parity missing, upload cache"
echo snapraid > "$WORK/bt"; scen snap-missing; echo pool-replace-data-02 > "$WORK/job"; out=$(st)
check_eq "job of a member of the pool is its progress" "progress	bulk	rebuild	75" "$(grep '^progress' <<<"$out" | cut -f1-4)"
echo pool-replace-other > "$WORK/job"; out=$(st)
check_eq "job of another disk is not" "0" "$(grep -c '^progress' <<<"$out")"
rm -f "$WORK/job"
scen snap-parity; out=$(st)
check_eq "parity missing: target parity-1" "target	bulk	parity-1	-	-" "$(grep '^target' <<<"$out")"
check_eq "parity missing: every share of the pool at risk" "2" "$(grep -cE "^share	bulk	(docs|media)	.*	at-risk" <<<"$out")"
echo zfs > "$WORK/bt"
printf 'pools = { bulk = { role = "data", kind = "snapraid" }, ssd = { role = "apps", kind = "zfs" } }
' > "$WORK/machine.toml"
: > "$WORK/multi"; scen healthy; out=$(st)
check_eq "apps pool degraded: a share with upload cache is at risk" "share	ssd	cdocs	/bulk/shares/cdocs	at-risk" "$(grep '^share' <<<"$out")"
rm -f "$WORK/multi" "$WORK/machine.toml"

echo "-- no pool at all"
printf 'pools = {}\n' > "$WORK/machine.toml"
out=$(st)
check_eq "no pool: one ok line" "ok	-	no storage incident: every pool and every disk looks fine" "$out"
check_eq "no pool: no alert line" "" "$(bash "$S" --alert-line)"
rc=0; bash "$S" pause --yes >/dev/null 2>&1 || rc=$?
check_eq "no pool: pause refused" "1" "$rc"
rc=0; bash "$S" replace --dry-run >/dev/null 2>&1 || rc=$?
check_eq "no pool: replace refused" "1" "$rc"
rm -f "$WORK/machine.toml"
finish
