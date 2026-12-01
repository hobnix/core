#!/usr/bin/env bash
# Recipes hold the lock of every instance they change (#1339, ADR 0038 JR25 and JR31; scripts/recipes/_lib.sh and _media.sh): every change
# helper takes it at its entry, a busy instance is refused, --dry-run and --check take nothing, an inherited lock is not taken again.
# That each command with the lock and a recipe exclude each other is tested in the test of that command (hold_recipe of tests/lib.sh).
# Real flock (Linux only); a fake incus writes down what it is asked. No root, no server.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
if ! real_flock; then skip "no flock or no /proc/self/fdinfo (Linux only): recipe-lock not run"; finish; exit $?; fi
have jq || { skip "the recipe lock tests need jq"; finish; exit $?; }

export HS_LANG=en HS_PLAIN=1 HS_CALLER=test HS_STATE_DIR=$WORK/state HS_SETTINGS_DIR=$WORK/settings HS_ETC_DIR=$WORK/etc HS_MACHINE_FILE=$WORK/machine.toml
unset HS_ILOCK_HELD HS_JOB_ID HS_JOB_UNIT HS_JOB_PID
BIN=$WORK/bin
export LOG=$WORK/calls.log LOCKS=$WORK/locks.log SCRIPTS WORK
mkdir -p "$BIN" "$HS_STATE_DIR" "$HS_SETTINGS_DIR" "$HS_ETC_DIR" "$WORK/demo" "$WORK/rs"

# every call is written down; for a change also whether the instance it names is locked at that moment
cat > "$BIN/incus" <<'FAKE'
#!/usr/bin/env bash
echo "$*" >> "$LOG"
case "$*" in
  "start "*|"restart "*|"config set "*|"config unset "*|"config device add "*|"config device remove "*)
    for word in web panel wings docker; do
      case " $* " in *" $word "*)
        if [ -e "$HS_ILOCK_DIR/instance/$word" ] && ! flock -n -x "$HS_ILOCK_DIR/instance/$word" true; then s=locked; else s=free; fi
        echo "$word $s :: $*" >> "$LOCKS" ;;
      esac
    done ;;
esac
case "$*" in
  info*) [ -z "${NO_INSTANCE:-}" ] ;;
  "query /1.0/resources") echo '{"gpu":{"cards":[{"driver":"nvidia","pci_address":"0000:01:00.0"}]}}' ;;
  query*) echo "{\"status\":\"${STATUS:-Running}\",\"type\":\"container\",\"expanded_devices\":{},\"state\":{\"network\":{\"eth0\":{\"addresses\":[{\"family\":\"inet\",\"address\":\"10.0.0.5\"}]}}}}" ;;
  "config device get "*) : ;;
  *"test -c /dev/net/tun"*) [ -z "${NO_TUN:-}" ] ;;
  *"tailscale ip -4"*) echo 100.64.0.7 ;;
  *"test -e /dev/nvidia0"*) [ -z "${NO_GPU_INSIDE:-}" ] ;;
  *"ip -4 -o addr show dev eth1"*) echo "5: eth1    inet 10.99.0.2/29 scope global eth1" ;;
  *'echo "'*) echo 1001:1001 ;;
  *"-- tee "*) cat >/dev/null ;;
  *"-- cat "*) exit 1 ;;
esac
FAKE
printf 'name=hs-internal\nsubnet=10.99.0.0/29\nhost=10.99.0.1\npeer=10.99.0.2\n' > "$HS_ETC_DIR/internal-link"
printf '#!/usr/bin/env bash\nexit 0\n' > "$BIN/fakeip"
printf '#!/usr/bin/env bash\nprintf "state\\ton\\nrunning\\tyes\\naddress\\t10.1.2.3\\n"\n' > "$WORK/dstatus"
# is the instance locked now (asked from inside a recipe)
cat > "$BIN/state-of" <<'FAKE'
#!/usr/bin/env bash
if [ -e "$HS_ILOCK_DIR/instance/$1" ] && ! flock -n -x "$HS_ILOCK_DIR/instance/$1" true; then echo "$1=locked"; else echo "$1=free"; fi
FAKE
chmod +x "$BIN"/* "$WORK/dstatus"
export PATH="$BIN:$PATH" HS_INCUS=$BIN/incus HS_IP=$BIN/fakeip HS_DOCKER_STATUS=$WORK/dstatus RECIPE_SKIP_STORAGE=1

# the recipe "demo": its body is $BODY, in a file run.sh so that the label of its locks names it
cat > "$WORK/demo/run.sh" <<'STUB'
set -euo pipefail
scripts=${DEMO_SCRIPTS:-$SCRIPTS}; state=$HS_STATE_DIR; ct=web; share=media
. "$SCRIPTS/recipes/_lib.sh"
. "$SCRIPTS/recipes/_media.sh"
wait_address=true
network_provider() { :; }
eval "$BODY"
echo recipe-ended
STUB
# a parent that holds a lock and runs the recipe, as the app update, a backup restore and a package bundle do
cat > "$WORK/parent.sh" <<'PARENT'
. "$SCRIPTS/lib/ilock.sh"
eval "$HOLD"
bash "$WORK/demo/run.sh"
PARENT
# a stand-in for rebuild.sh that takes the lock as the real one does
cat > "$WORK/rs/rebuild.sh" <<'FAKE'
set -euo pipefail
. "$SCRIPTS/lib/ilock.sh"
ilock_hold_for_switch
echo "rebuild ran with [$*]"
exit "${REBUILD_RC:-0}"
FAKE

fresh() { : > "$LOG"; : > "$LOCKS"; rm -f "$HS_STATE_DIR"/*.conf; rc=0; }
demo() {   # demo [recipe arguments], the body on stdin: sets out and rc
  local body
  body=$(cat)
  fresh
  out=$(BODY=$body timeout 60 bash "$WORK/demo/run.sh" "$@" </dev/null 2>&1) || rc=$?
}
inherit() {   # inherit <the parent's take>, the body on stdin
  local body
  body=$(cat)
  fresh
  out=$(HOLD=$1 BODY=$body timeout 60 bash "$WORK/parent.sh" </dev/null 2>&1) || rc=$?
}
changes() { grep -cE '^(start|stop|restart|delete|config set|config unset|config device (add|remove)) ' "$LOG" || true; }
all_under_lock() { [ -s "$LOCKS" ] && ! grep -q ' free :: ' "$LOCKS"; }
silent_on_stays() { ! grep -q 'stays' <<<"$out"; }
states() { grep -E '^[a-z]+=(locked|free)$' <<<"$out" | paste -sd'|' -; }

# helper | the instance it takes | the recipe line
HELPERS=(
  "ensure_container|web|ensure_container web 512"
  "fixed_address|web|ip=10.0.0.5; fixed_address web"
  "wait_internet|web|wait_internet web"
  "nvidia_gpu|web|nvidia_gpu web || true"
  "ct_tailscale|web|ct_tailscale"
  "internal_link|web|internal_link || true"
  "media_storage|web|media_storage demo"
  "media_storage_docker|docker|media_storage_docker"
  "recipe_runtime|docker|export RECIPE_RUNS=docker NO_INSTANCE=1; recipe_runtime lxc docker"
  "recipe_instances|web|recipe_instances web"
)

echo "-- every change helper takes the lock at its entry: held by another job it refuses before anything"
for row in "${HELPERS[@]}"; do
  IFS='|' read -r helper inst body <<<"$row"
  hold_instance "$inst"
  t0=$SECONDS; demo <<<"$body"
  check_eq "$helper: refused" 1 "$rc"
  check "$helper: with the code" grep -qx "code	instance.busy" <<<"$out"
  check_match "$helper: names the job in the way" "'$inst' is being changed by manage-ct\.sh \(job hs-job-ct-web-101010\)" "$out"
  check "$helper: at once" test $((SECONDS - t0)) -le 10
  check_eq "$helper: nothing was changed" 0 "$(changes)"
  check "$helper: it does not claim that something was done" silent_on_stays
  release_instance
  # free: taken, and still held after the helper (also when it changed nothing)
  demo <<<"$body
state-of $inst"
  check_eq "$helper: held from its entry on" "$inst=locked" "$(states)"
  check "$helper: free after the recipe" instances_free
done

echo "-- the changes themselves run under the lock"
STATUS=Stopped demo <<'BODY'
ensure_container web 512
BODY
check_eq "a stopped instance is started under its lock" "web locked :: start web" "$(cat "$LOCKS")"
demo <<'BODY'
nvidia_gpu web
BODY
check_eq "the card: three changes" 3 "$(grep -c . "$LOCKS")"
check "all under the lock" all_under_lock
NO_GPU_INSIDE=1 demo <<'BODY'
nvidia_gpu web || echo no-card
BODY
check_match "a card that does not work is taken out again" "no-card" "$out"
check_eq "and the way back changes under the lock too" 7 "$(grep -c ' locked :: ' "$LOCKS")"
check "none without it" all_under_lock
NO_TUN=1 demo <<'BODY'
ct_tailscale
BODY
check_eq "the tun device and the restart, from a bash -c text" \
  "web locked :: config device add web tun unix-char path=/dev/net/tun|web locked :: restart web" "$(head -n2 "$LOCKS" | paste -sd'|' -)"
demo <<'BODY'
internal_link
BODY
check "the network card of the internal link" grep -q '^web locked :: config device add web hs-link nic ' "$LOCKS"
demo <<'BODY'
ASK=true
interactive() { return 0; }
ask_q() { printf 1024; }
ensure_container web 512
BODY
check "a new memory limit" grep -qx 'web locked :: config set web limits.memory=1024MiB' "$LOCKS"

echo "-- while a recipe waits at a question the lock stays, and a refusal names the install"
hold_recipe web
rc=0; out=$(bash "$SCRIPTS/lib/ilock.sh" run web -- echo ran 2>&1) || rc=$?
check_busy "another change of the instance is refused"
check "the other instances are free" bash "$SCRIPTS/lib/ilock.sh" run docker -- true
release_instance
check "free when the recipe has ended" instances_free

echo "-- a recipe with a second instance (the shape of pelican)"
demo <<'BODY'
ensure_container panel 512
ensure_container wings 512
state-of panel
state-of wings
BODY
check_eq "a free second instance is taken, and both are held to the end" "panel=locked|wings=locked" "$(states)"
hold_instance wings
STATUS=Stopped demo <<'BODY'
ensure_container panel 512
ensure_container wings 512
BODY
check_eq "a busy second one: refused" 1 "$rc"
check_match "the code of a busy instance, not of the lock order" "code	instance\.busy" "$out"
check_match "with the sentence that what was done stays" "'wings' is being changed by manage-ct\.sh .* The recipe stops here; what was done so far stays\." "$out"
check_eq "the first one was changed before, the busy one not at all" "panel locked :: start panel" "$(cat "$LOCKS")"
demo <<'BODY'
recipe_instances panel wings
BODY
check_eq "a named set with one busy: refused" 1 "$rc"
check "nothing was done, so it does not say so" silent_on_stays
demo <<'BODY'
recipe_instances panel wings || true
BODY
check_eq "also behind ||" 1 "$rc"
release_instance
demo <<'BODY'
recipe_instances panel wings
state-of panel
state-of wings
BODY
check_eq "a free named set is taken at once" "panel=locked|wings=locked" "$(states)"

echo "-- --dry-run and --check take nothing"
hold_instance web
for mode in --dry-run --check; do
  demo "$mode" <<'BODY'
recipe_instances web
echo "held=[${HS_ILOCK_HELD:-}]"
BODY
  check_eq "$mode: not refused beside a holder" 0 "$rc"
  check_match "$mode: holds nothing" "held=\[\]" "$out"
  hold_pid=$HOLDER
  NO_INSTANCE=1 RECIPE_RUNS=docker demo "$mode" <<'BODY'
recipe_runtime lxc docker
echo "held=[${HS_ILOCK_HELD:-}] $RUNS"
BODY
  HOLDER=$hold_pid
  check_match "$mode: a docker child takes nothing either" "held=\[\] docker" "$out"
done
demo --check <<'BODY'
piece app 1 App || true
echo x | ensure_file /etc/x "a file"
check_done
BODY
check_match "the helpers of --check run beside a holder" "would update" "$out"
check_eq "and change nothing" 0 "$(changes)"
release_instance

echo "-- inherited locks: nothing is taken again, nothing is refused"
STATUS=Stopped inherit 'ilock_hold web' <<'BODY'
before=$HS_ILOCK_HELD
ensure_container web 512
[ "$before" != "$HS_ILOCK_HELD" ] || echo same-entries
BODY
check_eq "from the parent (app update, backup restore): the recipe runs" 0 "$rc"
check_match "with the same entries" "same-entries" "$out"
check "and changes under the inherited lock" all_under_lock
STATUS=Stopped inherit 'ilock_all_hold' <<'BODY'
ensure_container web 512
ensure_container wings 512
echo "entries=[$HS_ILOCK_HELD]"
BODY
check_eq "all instances held by the parent (a package bundle)" 0 "$rc"
check_match "nothing more is taken" "entries=\[all:[0-9]+:x\]" "$out"
hold_instance wings
inherit 'ilock_hold web' <<'BODY'
ensure_container web 512
ensure_container wings 512
BODY
check_match "a name outside the inherited set that is busy: refused" "code	instance\.busy" "$out"
check_match "and it says that what was done stays" "what was done so far stays" "$out"
release_instance

echo "-- recipe_rebuild: no instance is held while it rebuilds"
export DEMO_SCRIPTS=$WORK/rs
demo <<'BODY'
recipe_instances web wings
recipe_rebuild --verbose
state-of web
ensure_container web 512
state-of web
BODY
check_match "the shape of the domain recipe: rebuild.sh gets all instances, with the arguments" "rebuild ran with \[--verbose\]" "$out"
check_eq "free after it, and the next change helper takes its lock again" "web=free|web=locked" "$(states)"
REBUILD_RC=7 demo <<'BODY'
recipe_instances web
recipe_rebuild || echo "status=$?"
BODY
check_match "it returns the status of rebuild.sh" "status=7" "$out"
inherit 'ilock_hold web' <<'BODY'
recipe_instances wings
recipe_rebuild || echo rebuild-refused
state-of web
state-of wings
BODY
check_match "an inherited lock is never freed: the rebuild is refused" "rebuild\.sh needs all instances while it already holds 'web'\." "$out"
check_eq "the inherited one is still held, the own one is not" "web=locked|wings=free" "$(states)"
hold_instance web
demo <<'BODY'
recipe_instances wings
recipe_rebuild || true
recipe_instances web
BODY
check_match "busy after a rebuild: what was done stays" "what was done so far stays" "$out"
release_instance
unset DEMO_SCRIPTS

echo "-- never in a subshell: the lock would be gone with it"
demo <<'BODY'
x=$(recipe_instances web) || { echo "$x"; exit 1; }
BODY
check_match "a take in a substitution is refused" "instance\.lock-subshell" "$out"
demo <<'BODY'
( recipe_rebuild )
BODY
check_match "and so is recipe_rebuild" "instance\.lock-subshell" "$out"

finish
