#!/usr/bin/env bash
# scripts/lib/ilock.sh, the lock of one instance and over all instances, and the re-entrance of scripts/lib/bulklock.sh (#1339).
# Real processes and real flock: needs Linux. No root, no Incus (a fake one).
# shellcheck disable=SC2016  # the child scripts are text and must stay unexpanded here
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
if ! command -v flock >/dev/null 2>&1 || [ ! -r /proc/self/fdinfo/0 ]; then skip "no flock or no /proc/self/fdinfo (Linux only): ilock not run"; finish; exit $?; fi

LIB=$SCRIPTS/lib/ilock.sh
BULK=$SCRIPTS/lib/bulklock.sh
export HS_ILOCK_DIR=$WORK/run/lock HS_LOCK=$WORK/bulk.lock HS_LOCK_ADMIN=$WORK/bulk.admin HS_BULK_PAUSE=$WORK/bulk.paused
unset HS_ILOCK_HELD HS_BULK_HELD HS_ILOCK_VIA HS_CALLER HS_JOB_UNIT HS_JOB_ID HS_JOB_PID
L=$HS_ILOCK_DIR
export LIB BULK L WORK

mkdir -p "$WORK/bin"
cat >"$WORK/bin/incus" <<'EOF'
#!/usr/bin/env bash
echo "via=${HS_ILOCK_VIA:-} $*" >>"$WORK/incus.log"
[ "$*" != "config set web raw.idmap -" ] || cat >>"$WORK/incus.stdin"
EOF
chmod +x "$WORK/bin/incus"
export HS_INCUS=$WORK/bin/incus

# sh_ <script> [args...]: a fresh shell like a command (strict mode, library sourced), never longer than 30 s. Sets out and rc.
sh_() {
  local code=$1; shift
  out=$(timeout 30 bash -c 'set -euo pipefail; . "$LIB"; '"$code" cmd.sh "$@" 2>&1); rc=$?
}
refused() {   # refused <what> <code> [<text regex>]: the last sh_ ended with that refusal
  if [ "$rc" = 1 ] && grep -qx "code	$2" <<<"$out" && grep -Eq -- "${3:-.}" <<<"$out"; then pass "$1"
  else fail "$1 (rc $rc: $(tr '\n' ' ' <<<"$out"))"; fi
}
went() {   # went <what> <expected output>: the last sh_ succeeded with exactly this output
  if [ "$rc" = 0 ] && [ "$out" = "$2" ]; then pass "$1"; else fail "$1 (rc $rc: $(tr '\n' ' ' <<<"$out"))"; fi
}

# holder <tag> <script that takes>: another process that holds until `release <tag>` (30 s at most)
declare -A HOLDERS=()
holder() {
  local tag=$1 code=$2
  rm -f "$WORK/$tag.ready"; : >"$WORK/$tag.keep"
  timeout 30 bash -c '. "$LIB"; '"$code"' || exit 1; : >"$WORK/$1.ready"; for _ in {1..250}; do [ -e "$WORK/$1.keep" ] || break; sleep 0.1; done' \
    holder.sh "$tag" >"$WORK/$tag.out" 2>&1 &
  HOLDERS[$tag]=$!
  for _ in {1..100}; do [ ! -e "$WORK/$tag.ready" ] || return 0; sleep 0.1; done
  fail "the holder '$tag' did not start: $(cat "$WORK/$tag.out")"
}
release() { rm -f "$WORK/$1.keep"; wait "${HOLDERS[$1]}" 2>/dev/null || true; }
# asked from outside, without the library: does somebody hold this file?
taken() { [ -e "$1" ] && ! flock -n -x "$1" true; }
free() { flock -n -x "$1" true; }
export -f taken free

echo "-- two processes exclude each other"
holder a 'ilock_hold web'
check "the kernel says the instance is held" taken "$L/instance/web"
check "and the lock over all instances (shared)" taken "$L/instance-all"
check "another process can hold it shared too" flock -n -s "$L/instance-all" true
sh_ 'ilock_hold web; echo RAN'
refused "the second taker is refused" instance.busy "'web' is being changed by holder.sh; try again when it is done\."
check_eq "and ran nothing" "0" "$(grep -c RAN <<<"$out")"
sh_ 'ilock web -- echo RAN'
refused "also the form around a command" instance.busy
sh_ 'ilock_hold db; echo took'
went "another instance is not blocked" "took"
t0=$SECONDS; sh_ 'ilock_hold db web'; refused "one busy name of two refuses the call" instance.busy "'web'"
check "a person is not kept waiting" test $((SECONDS - t0)) -le 2
sh_ 'rc=0; ilock_hold --try db web || rc=$?; echo "$rc: $ilock_why"; free "$L/instance/db" && echo db-free; free "$L/instance-all" || echo all-shared-of-the-holder'
went "a refused take gives back what it had taken (--try: 75 and who)" "75: 'web' is being changed by holder.sh; try again when it is done.
db-free
all-shared-of-the-holder"
sh_ 'rc=0; ilock --try web -- echo RAN || rc=$?; echo $rc'
went "ilock --try returns 75 without a word and does not run the command" "75"
release a
check "released when the process ends" free "$L/instance/web"
sh_ 'ilock_hold web; echo took'
went "and can be taken again" "took"

timeout 30 bash -c '. "$LIB"; ilock_hold web; echo $$ >"$WORK/killed.pid"; exec sleep 20' >/dev/null 2>&1 &
for _ in {1..100}; do [ ! -s "$WORK/killed.pid" ] || break; sleep 0.1; done
sleep 0.2
check "a holder that is about to be killed holds the lock" taken "$L/instance/web"
kill -9 "$(cat "$WORK/killed.pid")"; wait $! 2>/dev/null
check "after kill -9 there is no lock to remove by hand" free "$L/instance/web"
check "nor the one over all instances" free "$L/instance-all"

echo "-- the refusal names the job"
HS_JOB_UNIT=hs-job-recipe-pelican-101010 HS_JOB_ID=x holder j 'ilock_hold web'
sh_ 'ilock_hold web'
refused "the job unit is named" instance.busy "'web' is being changed by holder\.sh \(job hs-job-recipe-pelican-101010\); try"
sh_ 'ilock_all -- true'
refused "all instances wanted: a single holder is named with its job, not 'another command'" instance.busy \
  "'web' is being changed by holder\.sh \(job hs-job-recipe-pelican-101010\)"
sh_ 'ilock_all_hold'
refused "the same for ilock_all_hold" instance.busy "'web' is being changed by holder\.sh \(job"
sh_ 'rc=0; ilock_all --try -- echo RAN || rc=$?; echo "$rc $ilock_why"'
went "and with --try" "75 'web' is being changed by holder.sh (job hs-job-recipe-pelican-101010); try again when it is done."
release j
# a label left by a command that ended must not be believed: another holder without a label
holder stale 'ilock_hold old'
release stale
check "the label of the ended command is still there" test -s "$L/instance/old.holder"
flock -s "$L/instance-all" sleep 3 &
raw=$!; sleep 0.3
sh_ 'ilock_all -- true'
refused "a left-over label is not believed" instance.busy "an instance is being changed by another command"
wait "$raw"
flock -x "$L/instance/old" sleep 3 &
raw=$!; sleep 0.3
sh_ 'ilock_hold old'
refused "nor for the instance itself" instance.busy "'old' is being changed by another command"
wait "$raw"
# a label whose process lives on after releasing is stale too
holder rel 'ilock gone -- true && printf "%s\t-\t-\tliar\n" $$ >"$L/instance/gone.holder"'
flock -x "$L/instance/gone" sleep 3 &
raw=$!; sleep 0.3
sh_ 'ilock_hold gone'
refused "a label of a living process that does not hold the lock is not believed" instance.busy "by another command"
wait "$raw"; release rel

echo "-- shared and exclusive"
holder x 'ilock_all_hold'
sh_ 'ilock_hold web'
refused "while all are held, no single instance can be taken" instance.busy "all instances are being changed by holder\.sh; try"
sh_ 'ilock_all -- true'
refused "and not all of them a second time" instance.busy "all instances are being changed by holder\.sh"
release x
holder s 'ilock_hold web'
holder s2 'ilock_hold db'
check "two holders of two instances run at the same time" taken "$L/instance/db"
sh_ 'ilock_all --wait 1 -- echo RAN'
refused "all instances are not given while one is held, also after a wait" instance.busy
release s; release s2
sh_ 'ilock_all -- bash -c '\''taken "$L/instance-all" && ! flock -n -s "$L/instance-all" true && echo exclusive'\'
went "ilock_all holds it exclusive for its command" "exclusive"
check "and releases it" free "$L/instance-all"

echo "-- waiting (--wait and timers)"
holder w 'ilock_hold web'
( sleep 2; rm -f "$WORK/w.keep" ) &
sh_ 'ilock_all --wait 20 -- echo got'
went "--wait gets the lock when the holder ends" "got"
wait
holder w 'ilock_hold web'
( sleep 2; rm -f "$WORK/w.keep" ) &
export HS_CALLER=timer
sh_ 'ilock_hold web; echo got'
went "a timer waits without being told to" "got"
wait
holder w 'ilock_hold web'
t0=$SECONDS; sh_ 'ilock_hold --wait 2 web; echo RAN'
refused "a timer whose wait ends fails" instance.busy
check "after waiting" test $((SECONDS - t0)) -ge 1
: >"$HS_LOCK_ADMIN"
t0=$SECONDS; sh_ 'ilock_hold web; echo RAN'
went "during a pool change a timer skips quietly (exit 0)" "    A pool change is running: nothing is changed this time."
check "at once" test $((SECONDS - t0)) -le 2
sh_ 'rc=0; ilock_hold --try web || rc=$?; echo $rc'
went "with --try the skip is the caller's" "75"
unset HS_CALLER
sh_ 'ilock_hold web'
refused "a person is refused also during a pool change" instance.busy
rm -f "$HS_LOCK_ADMIN"
# a waiter holds nothing: the free instance stays free while it waits for the busy one
timeout 30 bash -c '. "$LIB"; ilock_hold --wait 20 aaa web' >/dev/null 2>&1 &
waiter=$!; sleep 2.5
sh_ 'ilock_hold aaa; echo took'
went "while it waits, a waiter holds no other instance" "took"
release w
check "and gets both afterwards" wait "$waiter"

echo "-- re-entrance through nested scripts"
sh_ 'ilock_hold web
  bash -c '\''. "$LIB"; ilock_hold web; ilock_require stop web; echo child
    bash -c "set -euo pipefail; . \"$LIB\"; ilock web -- echo grandchild; ict start web; echo via-ict"'\''
  taken "$L/instance/web" && echo still-held'
went "children and grandchildren inherit the lock" "child
grandchild
via-ict
still-held"
sh_ '. "$LIB"; . "${LIB%/*}/ui.sh"; ilock_hold web
  inner() { bash -c '\''. "$LIB"; ilock_hold web; ilock_require restart web; echo in-spin'\''; ( ilock web -- ict restart web ); }
  SPIN_STREAM=1 spin "Working" inner >/dev/null || { echo "$spin_out"; exit 1; }
  echo "$spin_out"; taken "$L/instance/web" && echo still-held'
went "a background spin step inherits it and does not free it" "in-spin
still-held"
sh_ 'ilock_all_hold; bash -c '\''. "$LIB"; ilock_hold web zz9; ilock_require stop web zz9; ilock_require stop --all; ilock_all -- echo nested-all'\''
  ! flock -n -s "$L/instance-all" true && echo still-exclusive; [ ! -e "$L/instance/zz9" ] && echo no-single-lock'
went "the holder of all covers every single one, without further locks" "nested-all
still-exclusive
no-single-lock"

echo "-- a nested level cannot free or weaken the parent's lock"
sh_ 'ilock_hold web
  bash -c '\''. "$LIB"; ilock web -- true; ilock_hold web; ilock db -- true; rc=0; ilock_all --try -- true 2>/dev/null'\'' >/dev/null || true
  taken "$L/instance/web" && taken "$L/instance-all" && echo held'
went "after a child took, released and tried to upgrade" "held"
sh_ 'ilock web -- ilock web -- true; free "$L/instance/web" && echo free
  ilock_hold web; ilock web db -- true; taken "$L/instance/web" && free "$L/instance/db" && echo outer-kept'
went "an inner release keeps the outer lock and frees only its own" "free
outer-kept"
sh_ 'f() { ilock_hold db; }; ilock web -- f; ! flock -n -x "$L/instance-all" true && echo shared-kept
  ilock_require stop db && echo db-held; free "$L/instance/web" && echo web-free'
went "the shared hold stays as long as any instance is held" "shared-kept
db-held
web-free"
# claims of another mode must not convert the inherited lock (flock -n on the descriptor would)
sh_ 'ilock_all_hold; fd=${HS_ILOCK_HELD#all:}; fd=${fd%%:*}
  HS_ILOCK_HELD=all:$fd:s bash -c '\''. "$LIB"; ilock_hold web; ilock_require stop web'\''
  ! flock -n -s "$L/instance-all" true && echo still-exclusive'
went "a child that claims 'shared' does not weaken an exclusive lock" "still-exclusive"
holder other 'ilock_hold db'
sh_ 'ilock_hold web; read -r e _ <<<"$HS_ILOCK_HELD"; fd=${e#all:}; fd=${fd%%:*}
  HS_ILOCK_HELD=all:$fd:x bash -c '\''. "$LIB"; ilock_require stop other'\'' >/dev/null 2>&1 && echo WRONG
  lock_fd_mode "$fd" "$L/instance-all" && echo "parent still holds: $lock_fd_found"'
went "a child that claims 'exclusive' gets nothing and the parent keeps its shared lock" "parent still holds: s"
release other

echo "-- forged and stale HS_ILOCK_HELD are refused"
sh_ 'HS_ILOCK_HELD="all:10:x web:11" ict stop web'
refused "numbers without descriptors" instance.lock-missing
sh_ 'HS_ILOCK_HELD="all:0:x web:1 :: web:abc web:-1 ../x:0" ict stop web'
refused "descriptors that are something else, and nonsense" instance.lock-missing
sh_ 'mkdir -p "$L/instance"; exec {a}>>"$L/instance-all" {w}>>"$L/instance/web"
  HS_ILOCK_HELD="all:$a:x web:$w" ict stop web'
refused "descriptors on the lock files that hold nothing" instance.lock-missing
sh_ 'exec {a}>>"$L/instance-all" {w}>>"$WORK/elsewhere"; flock -n -s $a; flock -n -x $w; HS_ILOCK_HELD="all:$a:s web:$w" ict stop web'
refused "a held lock on another file" instance.lock-missing
sh_ 'mkdir -p "$WORK/other"; exec {a}>>"$L/instance-all" {w}>>"$L/instance/db"; flock -n -s $a; flock -n -x $w
  HS_ILOCK_HELD="all:$a:s web:$w" ict stop web'
refused "the lock of another instance" instance.lock-missing
sh_ 'exec {a}>>"$L/instance-all" {w}>>"$L/instance/web"; flock -n -s $a; flock -n -s $w; HS_ILOCK_HELD="all:$a:s web:$w" ict stop web'
refused "a shared hold of a single instance" instance.lock-missing
sh_ 'exec {w}>>"$L/instance/web"; flock -n -x $w; HS_ILOCK_HELD="web:$w" ict stop web'
refused "a single lock without the shared hold over all instances" instance.lock-missing
holder f 'ilock_hold web'
sh_ 'exec {a}>>"$L/instance-all" {w}>>"$L/instance/web"; HS_ILOCK_HELD="all:$a:s web:$w" ict stop web'
refused "own descriptors while another process holds the lock" instance.lock-missing
sh_ 'exec {a}>>"$L/instance-all" {w}>>"$L/instance/web"; export HS_ILOCK_HELD="all:$a:s web:$w"; ilock_hold web; echo RAN'
refused "and a take is then refused as busy, not satisfied" instance.busy
release f
sh_ 'ilock web -- bash -c '\''printf %s "$HS_ILOCK_HELD" >"$WORK/stale"'\''
  HS_ILOCK_HELD=$(cat "$WORK/stale") ict stop web'
refused "stale: the variable of a lock that was released" instance.lock-missing
sh_ 'ilock_hold web; bash -c '\''. "$LIB"; for e in $HS_ILOCK_HELD; do fd=${e#*:}; fd=${fd%%:*}; exec {fd}>&-; done; ict stop web'\'''
refused "stale: the variable without the descriptors" instance.lock-missing
sh_ 'ilock_hold web; mv "$L/instance/web" "$WORK/replaced"; : >"$L/instance/web"; ict stop web'
refused "a descriptor of a lock file that was replaced" instance.lock-missing
sh_ 'HS_ILOCK_HELD="junk web:99"; export HS_ILOCK_HELD; ilock_hold web; echo "$HS_ILOCK_HELD" | grep -Eq "^all:[0-9]+:s web:[0-9]+$" && echo clean'
went "failed entries are dropped" "clean"

echo "-- no upgrade, no late wait"
t0=$SECONDS
sh_ 'ilock_hold web; ilock_all --wait 20 -- echo RAN'
refused "shared cannot become exclusive" instance.lock-order "needs all instances while it already holds 'web'"
sh_ 'ilock_hold web; ilock_all --try -- echo RAN; echo CONTINUED'
refused "also not with --try" instance.lock-order
sh_ 'ilock_hold web; bash -c '\''. "$LIB"; ilock_all_hold'\'''
refused "also not with an inherited shared hold" instance.lock-order "holds 'web'"
check "refused at once, never a hang" test $((SECONDS - t0)) -le 3
holder l 'ilock_hold db'
t0=$SECONDS
sh_ 'ilock_hold web; ilock_hold --wait 20 db; echo RAN'
refused "a late take never waits" instance.lock-order "may not wait .*'db' is being changed by holder\.sh"
sh_ 'ilock_hold web; HS_CALLER=timer ilock db -- echo RAN'
refused "not for a timer either" instance.lock-order
: >"$HS_LOCK_ADMIN"
sh_ 'ilock_hold web; bash -c '\''. "$LIB"; HS_CALLER=timer ilock_hold db; echo SKIPPED-OR-RAN'\'''
refused "and no quiet skip half way through, in a nested script" instance.lock-order
rm -f "$HS_LOCK_ADMIN"
check "none of these waited" test $((SECONDS - t0)) -le 3
sh_ 'ilock_hold web; rc=0; ilock_hold --try db || rc=$?; ilock_require stop web; echo "$rc kept"'
went "a late take with --try returns and keeps what was held" "75 kept"
release l
sh_ 'ilock_hold web; ilock_hold db; ilock_require stop web db; echo both'
went "a late take of a free instance is taken" "both"

echo "-- subshells"
for how in 'x=$(ilock_hold web; echo y) || { echo "$x"; exit 1; }' 'ilock_hold web | cat' 'ilock_hold web & wait $!' '(ilock_all_hold)'; do
  sh_ "$how"
  refused "refused: $how" instance.lock-subshell
done
sh_ 'x=$(ilock web -- ict stop web; echo done); echo "$x"; ( ilock_all -- true ) && free "$L/instance/web" && echo free'
went "ilock around a command and ict work in a subshell" "done
free"

echo "-- ict"
rm -f "$WORK/incus.log" "$WORK/incus.stdin"
sh_ 'ict stop web; echo RAN'
refused "refused without the lock" instance.lock-missing "'web' is not locked"
check "incus was not called" test ! -e "$WORK/incus.log"
sh_ 'ilock_hold web; ict start web db'
refused "refused when only one of two is locked" instance.lock-missing "'db'"
sh_ 'ilock_hold web; ict stop --all'
refused "a command on all instances needs the lock over all" instance.lock-missing
sh_ 'ict stop web >/dev/null 2>&1 || true; echo WENT-ON'
check_eq "'|| true' does not carry a script past a missing lock" "1:" "$rc:$out"
check "incus still not called" test ! -e "$WORK/incus.log"
sh_ 'ict config set web environment.TOKEN=s3cret'
check_eq "a refusal never prints a value" "0" "$(grep -c s3cret <<<"$out")"
sh_ 'ict frobnicate --token s3cret web'
refused "an unknown command is refused" instance.lock-missing "cannot be told which instance 'incus frobnicate'"
sh_ 'ilock_hold web; ict config set web limits.cpu=2; echo web.idmap | ict config set web raw.idmap -; ict list; echo "via=${HS_ILOCK_VIA:-unset}"'
went "with the lock it runs; reads pass; HS_ILOCK_VIA is not left behind" "via=unset"
check_eq "incus got the arguments, marked as coming through ict" "via=1 config set web limits.cpu=2
via=1 config set web raw.idmap -
via=1 list" "$(cat "$WORK/incus.log" 2>/dev/null)"
check_eq "and its standard input" "web.idmap" "$(cat "$WORK/incus.stdin" 2>/dev/null)"
sh_ 'HS_INCUS=false; ilock_hold web; rc=0; ict stop web || rc=$?; echo $rc'
went "the status of incus is the status of ict" "1"

echo "-- ilock_require: which instances a command changes"
# <expected> <arguments>   expected: names | ALL | - (changes none) | ? (cannot be told: refused)
TABLE='
a|start a
a b c|stop a b c
a b|stop --force a --timeout 30 b
a|stop --timeout=30 -f a
a|restart a --console=vga
a|delete -f a
a|rm a --force
a b|pause a b
a|resume a
a|freeze a
a|unfreeze a
ALL|stop --all
ALL|pause --all
?|stop
?|stop --newflag a
?|start local:a
?|delete a/snap
a|--project p -q start a
a|--project=p stop a
?|--newglobal start a
a|init --empty a -c limits.cpu=2
a|init --empty a --vm -c x=1 -d root,size=20GiB
a|init images:debian/13 a -c boot.autostart=true --profile lan -s pool
a|init img a --no-profiles --storage default -c user.hs-drill=1
a|create img a --vm
a|launch img a
?|launch img
?|init img
?|init --empty
?|init --empty a extra
?|init img a --newoption v
a b|copy a b
a b|cp a/snap0 b
a b|move a b --storage p
a|move a --storage p
?|move a
?|copy a
?|copy a remote:b
?|copy a/s/t b
a b|rename a b
a b|mv a b
?|rename a
a|restore a snap0
a|rebuild images:debian/13 a
a|rebuild a --empty
?|rebuild a
a|publish a --alias img
a|publish a/snap0 local: description=x
a|import file.tar.gz a
?|import file.tar.gz
a|snapshot create a s0
a|snapshot create --stateful a
a|snapshot delete a s0
a|snapshot rm a s0
a|snapshot restore a s0
a|snapshot rename a s0 s1
-|snapshot list a
-|snapshot show a s0
?|snapshot frob a
a|config set a limits.cpu 2
a|config set a user.x=a.b
a|config set a raw.idmap -
a|config set a limits.priority -1
a|config set -p a ephemeral=true
a|config unset a limits.memory
-|config set core.https_address :8443
-|config set core.metrics_address=:8444
-|config unset core.https_address
a|config edit a
?|config edit
?|config set
a|config device add a eth0 nic network=x
a|config device remove a gpu
a|config device rm a gpu
a|config device set a root size=20GiB
a|config device unset a root size
a|config device override a eth0 hwaddr=00:11
-|config device get a eth0 hwaddr
-|config device show a
?|config device frob a
-|config show a --expanded
-|config get a limits.cpu
?|config template create a x
a|profile assign a lan
a|profile apply a lan
a|profile add a lan
a|profile remove a lan
ALL|profile set lan limits.cpu 2
ALL|profile unset lan user.a
ALL|profile edit lan
ALL|profile device add lan d disk
ALL|profile device override lan d
-|profile show lan
-|profile device show lan
-|profile list -f json
a|storage volume attach p v a name /path
a|storage volume detach p v a
?|storage volume attach p v
ALL|storage volume attach-profile p v lan
-|storage volume create p v
-|storage volume delete p v
-|storage show p
?|storage volume frob p v
a|network attach net a
a|network detach net a eth0
ALL|network attach-profile net lan
-|network list
?|network frob net
ALL|admin recover
ALL|admin shutdown
?|admin sql global x
-|query /1.0/instances/a
-|query -X GET /1.0/instances/a
a|query -X PUT /1.0/instances/a/state -d {}
a|query --request=DELETE /1.0/instances/a
a|query -XPATCH /1.0/instances/a?project=default
a|query -X POST /1.0/instances/a
a|query -X POST /1.0/instances/a/snapshots
a|query -X POST /1.0/instances/a/rebuild
a|query -X delete /1.0/virtual-machines/a/snapshots/s
-|query -X POST /1.0/instances/a/exec
-|query -X POST /1.0/instances/a/console
ALL|query -X PUT /1.0/instances
?|query -X POST /1.0/instances
?|query -X PATCH /1.0
?|query -X PUT /1.0/instances/a/../b
?|query -X PUT /1.0/instances//a
?|query -X PUT /1.0/instances/%61
?|query -X $m /1.0/instances/a
?|query -X POST /1.0/instances/a/files
ALL|query -X PUT /1.0/profiles/lan
?|query -X PUT --newflag /1.0/instances/a
-|exec a -- systemctl restart nginx
-|exec a -- true
-|exec a -- bash -c reboot-is-another-word
a|exec a -- sh -c reboot
-|exec a -- sh /root/stop.sh
-|exec a -- bash -c $snippet
-|exec a -- env reboot-helper
a|exec a -- env A=1 reboot
a|exec a -- timeout 5 systemctl poweroff
-|exec a -- timeout 5 systemctl status reboot.target
-|exec a -- sh -c x
-|exec a -t --env X=1 -- cat /etc/hosts
-|exec a -- echo reboot
a|exec a -- reboot
a|exec a -- /sbin/poweroff -f
a|exec --user 0 a -- halt
a|exec a shutdown -h now
a|exec a -- systemctl reboot
a|exec a -- systemctl --no-block poweroff
a|exec a -- systemctl kexec
?|exec
-|list -f json
-|info a
-|export a file
-|file push f a/etc/f
-|file delete a/etc/f
-|image delete i
-|image import f --alias x
-|monitor
?|shell a
?|cluster evacuate m
?|frobnicate a
?|start ../x
?|start a/../../x
?|config set ../../etc limits
?|stop a;b
?|stop -- -x
'
table_out=$(timeout 60 bash -c '. "$LIB"; set -f
  while IFS="|" read -r want args; do
    [ -n "$want" ] || continue
    read -r -a argv <<<"$args"
    if ! ilock_targets "${argv[@]}"; then got="?"
    elif $ilock_target_all; then got=ALL
    else got="${ilock_targets_found[*]-}"; [ -n "$got" ] || got=-; fi
    [ "$got" = "$want" ] || echo "  incus $args: expected $want, got $got"
    echo . >&3
  done 3>"$WORK/rows"' <<<"$TABLE" 2>&1)
check_eq "every form of the table" "" "$table_out"
check_eq "every row was judged" "$(grep -c '|' <<<"$TABLE")" "$(grep -c . "$WORK/rows")"
sh_ 'ilock_targets config set "" limits.cpu=1 && echo WRONG; ilock_targets stop "" && echo WRONG; ilock_targets && echo WRONG; echo refused'
went "empty names and an empty command are refused" "refused"
# the written-out text of -c, as scripts/dev/instance_lock_scan.py reads it
sh_ 'for code in "sleep 1; systemctl poweroff" "apt-get update && systemctl reboot" "set -e; export A=1; reboot" "x=1 halt" "if true; then shutdown -h now; fi"; do
    ilock_targets exec a -- bash -lc "$code" bash x; echo "${ilock_targets_found[*]-none}"
  done
  for code in "echo reboot" "systemctl restart nginx" "grep -q halt /etc/x" "docker compose up -d" "$(printf "# note
uptime")"; do
    ilock_targets exec a -- bash -c "$code"; echo "${ilock_targets_found[*]-none}"
  done'
went "exec with -c text: a written-out stop needs the lock, other text does not" "$(printf 'a
%.0s' {1..5}; printf 'none
%.0s' {1..5})"
# every change word of the scanner, where it is there: none may read as "changes nothing"
if [ -f "$SCRIPTS/dev/instance_lock_scan.py" ] && command -v python3 >/dev/null 2>&1; then
  words=$(python3 - "$SCRIPTS/dev" <<'EOF'
import sys; sys.path.insert(0, sys.argv[1]); sys.dont_write_bytecode = True
import instance_lock_scan as s
def paths(node, pre):
    if node is None: print(pre)
    elif isinstance(node, set):
        for v in sorted(node): print(pre + " " + v)
    else:
        for k, v in node.items(): paths(v, pre + " " + k)
for w in sorted(s.TOP): print(w)
paths(s.GROUPS, "")
EOF
  )
  bad=$(timeout 60 bash -c '. "$LIB"; while read -r -a w; do
    if ilock_targets "${w[@]}" a b c && ! $ilock_target_all && [ ${#ilock_targets_found[@]} -eq 0 ]; then echo "${w[*]}"; fi
  done' <<<"$words")
  check_eq "no change word of the scanner reads as no change" "" "$bad"
fi

echo "-- names are checked before any path is built"
rm -rf "$WORK/run"
for name in '../x' 'a/b' '/etc/passwd' '..' '.' '-x' 'a b' 'a.holder' 'a:1' '' $'a\nb' 'é' "$(printf 'a%.0s' {1..64})"; do
  sh_ 'ilock_hold "$1"; echo RAN' "$name"
  refused "name refused: ${name//$'\n'/\\n}" name.invalid
  sh_ 'ilock ok "$1" -- echo RAN' "$name"
  refused "also as a second name" name.invalid
done
check "nothing was made for any of them" test ! -e "$WORK/run"
sh_ 'ilock_hold "$1" Web0 all; ilock_require stop Web0 all; echo took' "$(printf 'a%.0s' {1..63})"
went "63 characters, upper case and an instance called 'all' are names" "took"
sh_ 'ilock_hold all; ilock_require stop other'
refused "an instance called 'all' is not the lock over all" instance.lock-missing

echo "-- files"
rm -rf "$WORK/run"
sh_ 'umask 022; ilock_hold web; stat -c "%a %n" "$L" "$L/instance" "$L/instance-all" "$L/instance/web" "$L/instance/web.holder" | sed "s|$L|DIR|"; umask; stat -c %a "${L%/*}"
  cut -f2- "$L/instance/web.holder"; [ "$(cut -f1 "$L/instance/web.holder")" = $$ ] && echo own-pid'
went "folders 0700, files 0600, the caller's umask is unchanged, the label" "700 DIR
700 DIR/instance
600 DIR/instance-all
600 DIR/instance/web
600 DIR/instance/web.holder
0022
755
-	-	cmd.sh
own-pid"
sh_ 'ilock web -- true; [ ! -e "$L/instance/web.holder" ] && echo gone; ilock_all -- true; [ ! -e "$L/instance-all.holder" ] && echo gone-all; echo "[$HS_ILOCK_HELD]"'
went "a release removes its labels and its entries" "gone
gone-all
[]"
sh_ 'f() { return 7; }; rc=0; ilock web -- f || rc=$?; echo "$rc"; free "$L/instance/web" && echo free'
went "the status of the command is passed on, and the lock released" "7
free"
sh_ 'f() { false; echo NOT-REACHED; }; ilock web -- f; echo NOT-REACHED'
check_eq "set -e still ends the script inside the command" "1:" "$rc:$out"
sh_ 'ilock_hold --wait x web'
check "a wait that is no number is refused" test "$rc" = 1
sh_ 'ilock web echo'
check "a call without -- is refused" test "$rc" = 1

echo "-- ilock_detach: a long-lived process keeps no lock"
# the stand-in for a daemon: it lists the lock files it has open and its lock variables, then lives on
cat >"$WORK/bin/daemon" <<'EOF'
#!/usr/bin/env bash
{
  for l in /proc/self/fd/*; do
    t=$(readlink "$l") || continue
    case $t in "$L"/*|"$HS_LOCK") echo "open $t" ;; esac
  done
  echo "env ${HS_ILOCK_HELD:-}${HS_BULK_HELD:-}"
} >"$WORK/daemon.new"
mv "$WORK/daemon.new" "$WORK/daemon.saw"
sleep 8 >/dev/null 2>&1 &
echo $! >"$WORK/daemon.pid"
EOF
chmod +x "$WORK/bin/daemon"
stop_daemon() { kill "$(cat "$WORK/daemon.pid")" 2>/dev/null || true; }
sh_ 'bulk_lock_wait 1; ilock_hold web; "$WORK/bin/daemon"'
check "control: without detach a daemon inherits the descriptors" grep -q "^open $L/instance/web" "$WORK/daemon.saw"
check "control: and keeps the lock after its parent ended" taken "$L/instance/web"
stop_daemon; sleep 0.3
sh_ 'bulk_lock_wait 1; exec 8>>"$HS_LOCK"; ilock_hold web db; ilock_detach -- "$WORK/bin/daemon"
  taken "$L/instance/web" && taken "$L/instance/db" && taken "$HS_LOCK" && echo parent-keeps; ilock_require stop web && bulk_held && echo and-knows-it'
went "the parent keeps its locks" "parent-keeps
and-knows-it"
check_eq "the detached daemon has no lock descriptor and no lock variable" "env " "$(cat "$WORK/daemon.saw")"
check "its instance lock is free when the parent ends" free "$L/instance/web"
check "and the lock over all" free "$L/instance-all"
check "and the bulk lock" free "$HS_LOCK"
stop_daemon
sh_ 'ilock_hold web; rc=0; ilock_detach -- bash -c "exit 5" || rc=$?; echo $rc'
went "ilock_detach passes the status on" "5"

echo "-- run as a program (for bash -c texts and other programs)"
rm -f "$WORK/incus.log"
out=$(timeout 20 bash "$LIB" ict stop web 2>&1); rc=$?
refused "ict refuses without the lock" instance.lock-missing
check "incus not called" test ! -e "$WORK/incus.log"
out=$(timeout 20 bash "$LIB" run web -- bash "$LIB" ict stop web 2>&1); rc=$?
went "run takes the lock for a command, which inherits it" ""
check_eq "incus was called" "via=1 stop web" "$(cat "$WORK/incus.log" 2>/dev/null)"
out=$(timeout 20 bash "$LIB" hold web -- bash -c 'taken "$L/instance/web" && . "$LIB" && ilock_require stop web && echo held' 2>&1); rc=$?
went "hold replaces itself with the command and the lock stays" "held"
timeout 20 bash "$LIB" run web -- bash -c 'exit 4' >/dev/null 2>&1; check_eq "run passes the status on" "4" "$?"
printf 'sleep 6
' >"$WORK/long-job.sh"
HS_JOB_UNIT=hs-job-x timeout 30 bash "$LIB" run web -- bash "$WORK/long-job.sh" >/dev/null 2>&1 &
prog=$!; sleep 1
sh_ 'ilock_hold web'
refused "the label of 'run -- bash x.sh' names the script and the job" instance.busy "by long-job\.sh \(job hs-job-x\)"
wait "$prog"
holder c 'ilock_hold web'
out=$(timeout 20 bash "$LIB" run web -- echo RAN 2>&1); rc=$?
refused "run is refused when busy" instance.busy
release c
out=$(timeout 20 bash "$LIB" nonsense 2>&1); rc=$?
check "an unknown verb fails" test "$rc" = 1

echo "-- the bulk lock: nested scripts do not wait for their parent"
bulk() { out=$(timeout 30 bash -c 'set -euo pipefail; . "$BULK"; '"$1" 2>&1); rc=$?; }
for take in 'bulk_lock_job 20' 'bulk_lock_admin 20' 'bulk_lock_wait 20'; do
  t0=$SECONDS
  bulk "$take"'
    bash -c '\''set -euo pipefail; . "$BULK"; bulk_lock_job 20; bulk_lock_wait 20; echo nested
      bash -c ". \"\$BULK\"; bulk_lock_admin 20; echo deeper"'\''
    taken "$HS_LOCK" && echo parent-holds'
  went "under $take" "nested
deeper
parent-holds"
  check "without waiting" test $((SECONDS - t0)) -le 3
  check "the lock is free afterwards" free "$HS_LOCK"
  check "and no marker is left" test ! -e "$HS_LOCK_ADMIN"
done
bulk 'bulk_lock_admin 5; bash -c '\''. "$BULK"; bulk_lock_admin 5'\''; [ -e "$HS_LOCK_ADMIN" ] && echo marker-kept'
went "a nested pool change leaves the marker of the outer one" "marker-kept"
bulk 'bulk_lock_job 5; bash -c '\''. "$BULK"; bulk_lock_admin 5; [ -e "$HS_LOCK_ADMIN" ] && echo marked'\''; [ ! -e "$HS_LOCK_ADMIN" ] && echo its-own-marker-removed; taken "$HS_LOCK" && echo held'
went "a nested pool change under a job has a marker of its own" "marked
its-own-marker-removed
held"
bulk 'exec 9>"$HS_LOCK"; HS_BULK_HELD=9; bulk_held && echo WRONG; echo not-held'
went "forged: a descriptor that holds nothing" "not-held"
bulk 'exec 9>"$HS_LOCK"; flock -s 9; HS_BULK_HELD=9; bulk_held && echo WRONG; lock_fd_mode 9 "$HS_LOCK"; echo "still $lock_fd_found"'
went "a shared hold is not the bulk lock, and stays as it was" "still s"
flock "$HS_LOCK" sleep 4 &
raw=$!; sleep 0.3
bulk 'export HS_BULK_HELD=9; exec 9>"$HS_LOCK"; bulk_lock_job 1; echo RAN'
check_eq "forged or stale HS_BULK_HELD: the job waits and gives up as before" \
  "1:Another job (the cache mover?) still holds the lock after 1 seconds. Not syncing." "$rc:$out"
bulk 'export HS_BULK_HELD=77; bulk_lock_wait 1 || echo busy'
went "bulk_lock_wait returns 1 and leaves the words to its caller" "busy"
bulk 'bulk_lock_admin 1; echo RAN'
check_eq "a pool change is refused with the same text as before" \
  "1:A parity sync or the cache mover is running. Try again in a few minutes." "$rc:$out"
wait "$raw"
check "a refused pool change leaves no marker" test ! -e "$HS_LOCK_ADMIN"

finish
