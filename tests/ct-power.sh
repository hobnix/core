#!/usr/bin/env bash
# Characterization of instance start, stop and restart (issues #1339, #1342): what the shell scripts do today, so a Rust version can be
# compared side by side. Both ways in go through scripts/lib/hs.sh: the web path `hs sys ct plan|start <ct> start|stop|restart`
# (ct-change.sh, then the real manage-ct.sh) and the terminal path `hs ct <ct> start|stop|restart` (manage-ct.sh).
# Pinned: stdout byte for byte, exit codes, every incus, systemctl and systemd-run call in order, the job record and the events.
# A pin is not a wish: where it says "today", the behaviour looks wrong and is kept as it is on purpose; change the pin with the fix.
# The scripts run from a copy whose lib/event.sh, lib/live.sh, live.sh and notify.sh only log what they were asked; the rest is the real code.
# Fake incus, systemctl and systemd-run. Needs jq and python3, no root, no Incus.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"

if ! command -v jq >/dev/null 2>&1; then skip "jq is not installed: instance power tests not run"; finish; exit $?; fi

unset HS_JOB_ID HS_JOB_UNIT HS_JOB_PID HS_JOB_KEY HS_JOB_ENV HS_JOB_PARENT HS_JOB_KIND HS_JOB_INITIATOR HS_CALLER HS_ACTOR HS_OWNER \
  HS_MANAGE_CT HS_CT_BINDINGS HS_CT_UPDATE_ALL HS_CT_POOLS HS_INCUS HS_GUIDED_TTY HS_FORCE_TTY HS_ASK_DIR HS_RUN_DIR HS_ASK_TIMEOUT \
  HS_DISK_PASSPHRASE_FILE HS_UNRAID_PASSPHRASE_FILE HS_PLAIN HOBNIX_BIN HS_AUDIT_OFF HS_AUDIT_FORCE 2>/dev/null
export HS_LANG=en HS_JOB_RECORD=${HS_JOB_RECORD:-python} HS_JOB_NOBUMP=1 HS_JOBS_DIR=$WORK/jobs SUDO_USER=anna
export LOG=$WORK/calls.log EVENTS=$WORK/events.log FAKE=$WORK/fake
mkdir -p "$HS_JOBS_DIR" "$FAKE" "$WORK/bin" "$WORK/repo"
cp -r "$SCRIPTS" "$WORK/repo/scripts"
S=$WORK/repo/scripts

cat > "$S/lib/event.sh" <<'STUB'
event_emit() { { printf 'event'; printf ' [%s]' "$@"; echo; } >> "$EVENTS"; return 0; }
STUB
cat > "$S/lib/live.sh" <<'STUB'
live_refresh() { echo "live_refresh $*" >> "$EVENTS"; return 0; }
STUB
cat > "$S/live.sh" <<'STUB'
echo "live.sh $*" >> "$EVENTS"
STUB
cat > "$S/notify.sh" <<'STUB'
{ printf 'notify'; printf ' [%s]' "$@"; echo; } >> "$EVENTS"
STUB

# the instances immich (container) and win (virtual machine) exist. $FAKE/fail-<word> holds the exit code of `incus <word> ...`
cat > "$WORK/bin/incus" <<'FAKE'
#!/usr/bin/env bash
echo "incus $*" >> "$LOG"
word=$1
[ "$1" != config ] || word=config-$2
if [ -f "$FAKE/fail-$word" ]; then echo "Error: fake incus $word failed" >&2; exit "$(cat "$FAKE/fail-$word")"; fi
case "$1" in
  info) case "$2" in immich|win) exit 0 ;; *) echo "Error: Instance not found" >&2; exit 1 ;; esac ;;
  query) case "$2" in */win) echo '{"type":"virtual-machine","expanded_devices":{}}' ;; *) echo '{"type":"container","expanded_devices":{}}' ;; esac ;;
  exec) [ -f "$FAKE/no-users" ] || printf 'root 0 0 init\nimmich 1000 1000 node\nimmich 1000 1000 ffmpeg\npostgres 999 999 postgres\n_apt 42 42 apt\n' ;;
  list) echo '[]' ;;
esac
exit 0
FAKE
printf '#!/usr/bin/env bash\necho "systemctl $*" >> "$LOG"\n' > "$WORK/bin/systemctl"
# systemd-run only records its argv (NUL separated); run_job below plays the unit afterwards
cat > "$WORK/bin/systemd-run" <<'FAKE'
#!/usr/bin/env bash
echo "systemd-run" >> "$LOG"
printf '%s\0' "$@" > "$FAKE/unit.argv"
if [ -f "$FAKE/fail-systemd-run" ]; then echo "Failed to start transient service unit" >&2; exit 1; fi
FAKE
chmod +x "$WORK/bin/"*
export PATH="$WORK/bin:$PATH" HS_SYSTEMCTL=$WORK/bin/systemctl

reset() { : > "$LOG"; : > "$EVENTS"; rm -f "$FAKE"/* "$HS_JOBS_DIR"/* "$HS_JOBS_DIR"/.code.* 2>/dev/null; return 0; }
# hs <caller> <words...>: sets rc; stdout in $WORK/out, stderr in $WORK/err
hs() {
  local caller=$1; shift
  rc=0; HS_CALLER=$caller timeout 30 bash "$S/lib/hs.sh" "$@" </dev/null >"$WORK/out" 2>"$WORK/err" || rc=$?
}
web() { hs ui sys ct "$@"; }

same() {   # same "what" <file> <expected, with its final newline>: byte for byte
  printf '%s' "$3" > "$WORK/expected"
  if cmp -s "$WORK/expected" "$2"; then pass "$1"
  else fail "$1 (expected '$(od -An -c "$WORK/expected" | tr -s ' \n' ' ' | head -c 400)', got '$(od -An -c "$2" | tr -s ' \n' ' ' | head -c 400)')"; fi
}
# result "what" <exit> <stdout> [<stderr>]
result() {
  check_eq "$1: exit $2" "$2" "$rc"
  same "$1: stdout" "$WORK/out" "$3"
  same "$1: stderr" "$WORK/err" "${4:-}"
}
calls() { same "$1: calls in order" "$LOG" "$2"; }
events() { same "$1: events in order" "$EVENTS" "$2"; }
no_job() {
  if [ -z "$(ls -A "$HS_JOBS_DIR")" ] && ! grep -q '^systemd-run$' "$LOG"; then pass "$1: no job and no record"; else fail "$1: a job was started"; fi
}

PS='ps -eo user:32,uid,gid,comm --no-headers'
checked() { printf 'incus info %s\nincus query /1.0/instances/%s\n' "$1" "$1"; }   # what manage-ct.sh asks before any action

echo "-- web plan: the lines and the calls"
reset; web plan immich start
result "plan start" 0 $'status\tok\nheading\tstart immich\nstep\tstart the instance\ncommand\tincus start immich\nlong\tno\n'
calls "plan start" "$(checked immich)"$'\n'
events "plan start" ""
no_job "plan start"

reset; web plan immich stop
result "plan stop" 0 $'status\tok\nheading\tstop immich\nstep\tstop the instance\nnote\tServices that go down: immich, postgres\ncommand\tincus stop immich\nlong\tno\n'
calls "plan stop" "$(checked immich; checked immich)"$'\n'"incus exec immich -- $PS"$'\n'
no_job "plan stop"

for off in off no; do
  reset; web plan immich stop --autostart "$off"
  result "plan stop --autostart $off" 0 $'status\tok\nheading\tstop immich\nstep\tstop the instance\nstep\tkeep it off at boot\nnote\tServices that go down: immich, postgres\ncommand\tincus stop immich\ncommand\tincus config unset immich boot.autostart\nlong\tno\n'
  calls "plan stop --autostart $off (nothing is unset)" "$(checked immich; checked immich)"$'\n'"incus exec immich -- $PS"$'\n'
done

reset; web plan immich restart
result "plan restart" 0 $'status\tok\nheading\trestart immich\nstep\tstop and start the instance\nnote\tServices that go down: immich, postgres\ncommand\tincus restart immich\nlong\tno\n'
calls "plan restart" "$(checked immich; checked immich)"$'\n'"incus exec immich -- $PS"$'\n'

reset; : > "$FAKE/no-users"; web plan immich stop
result "plan stop without services" 0 $'status\tok\nheading\tstop immich\nstep\tstop the instance\ncommand\tincus stop immich\nlong\tno\n'
reset; echo 1 > "$FAKE/fail-exec"; web plan immich restart
result "plan restart when the user list fails: no note, still ok" 0 $'status\tok\nheading\trestart immich\nstep\tstop and start the instance\ncommand\tincus restart immich\nlong\tno\n'
reset; web plan win start
result "plan start of a VM" 0 $'status\tok\nheading\tstart win\nstep\tstart the instance\ncommand\tincus start win\nlong\tno\n'
reset; echo 1 > "$FAKE/fail-start"; web plan immich start
check_eq "plan never calls incus start, so a start that would fail still plans ok" "0 0" "$rc $(grep -c '^incus start' "$LOG")"

echo "-- web: refusals (plan and start answer the same)"
for verb in plan start; do
  reset; web "$verb" nope start
  result "$verb unknown instance" 1 $'status\trefused\nreason\t\'nope\' does not exist.\nreason\tFix: hs ct list\n'
  calls "$verb unknown instance" $'incus info nope\n'
  no_job "$verb unknown instance"
  for bad in Bad_Name 1abc -x 'a b' 'a;b' ''; do
    reset; web "$verb" "$bad" start
    result "$verb bad name '$bad'" 1 $'status\trefused\nreason\tinvalid instance name\ncode\tname.invalid\n'
    calls "$verb bad name '$bad'" ""
  done
  reset; web "$verb" immich fly
  result "$verb unknown action" 1 $'status\trefused\nreason\tunknown action\ncode\taction.unknown\n'
  calls "$verb unknown action" ""
  for a in start stop restart; do
    reset; web "$verb" immich "$a" now
    result "$verb $a with an extra word" 1 $'status\trefused\nreason\tunknown option now\ncode\toption.unknown\n'
    calls "$verb $a with an extra word" ""
    reset; web "$verb" all "$a"
    result "$verb all $a" 1 $'status\trefused\nreason\t\'all\' is only for update-all\ncode\tct.all-misuse\n'
    calls "$verb all $a" ""
  done
  reset; web "$verb" immich stop --keep-off
  result "$verb stop --keep-off is not a web option" 1 $'status\trefused\nreason\tunknown option --keep-off\ncode\toption.unknown\n'
  for a in start restart; do
    reset; web "$verb" immich "$a" --autostart off
    result "$verb $a --autostart off" 1 $'status\trefused\nreason\t--autostart belongs to set and stop\ncode\tct.option-misplaced\n'
    calls "$verb $a --autostart off" ""
  done
  for v in on yes; do
    reset; web "$verb" immich stop --autostart "$v"
    result "$verb stop --autostart $v" 1 $'status\trefused\nreason\ta stop can only keep the instance off at boot: --autostart off\ncode\tct.value-invalid\n'
    calls "$verb stop --autostart $v" ""
  done
  reset; web "$verb" immich stop --autostart maybe
  result "$verb stop --autostart maybe" 1 $'status\trefused\nreason\tautostart is on or off\ncode\tct.value-invalid\n'
  reset; web "$verb" immich start --ram abc
  result "$verb start --ram abc" 1 $'status\trefused\nreason\tram must be a number (or none), got \'abc\'\ncode\tct.value-invalid\n'
  reset; web "$verb" immich start --profile home
  result "$verb start --profile" 1 $'status\trefused\nreason\t--profile and --bind belong to create\ncode\tct.option-misplaced\n'
  calls "$verb start --profile" ""
  # today: an option without its value ends the script by `set -e` at `shift 2`: exit 1 and not one line
  reset; web "$verb" immich stop --autostart
  result "$verb stop --autostart without a value says nothing (today)" 1 ""
  calls "$verb stop --autostart without a value" ""
  no_job "$verb stop --autostart without a value"
done
# without an action there is no registry row: the dispatcher answers, not the script
reset; web plan immich
check_eq "no action: exit 1, nothing on stdout" "1:" "$rc:$(cat "$WORK/out")"
check_match "no action: unknown command" "unknown command 'sys ct plan immich'" "$(cat "$WORK/err")"
calls "no action" ""
# today: options of other actions are accepted and ignored by a start
reset; web plan immich start --ram 4096 --cpu 2 --disk 9 --docker yes --address 10.0.0.9 --snapshot s1 --device d1 --readonly --confirm wrong --type vm
result "start ignores the options of other actions (today)" 0 $'status\tok\nheading\tstart immich\nstep\tstart the instance\ncommand\tincus start immich\nlong\tno\n'
calls "start with ignored options" "$(checked immich)"$'\n'

echo "-- web start: the answer, the unit, the job record"
# run_job: plays the recorded unit: the -E variables, then the command systemd would run. Sets jrc.
run_job() {
  local -a argv envs=()
  local i
  mapfile -d '' -t argv < "$FAKE/unit.argv"
  for ((i = 0; i < ${#argv[@]}; i++)); do
    if [ "${argv[$i]}" = bash ]; then break; fi
    if [ "${argv[$i]}" = -E ]; then i=$((i + 1)); envs+=("${argv[$i]}"); fi
  done
  : > "$LOG"; : > "$EVENTS"
  jrc=0; env -u SUDO_USER -u HS_CALLER "${envs[@]}" "${argv[@]:$i}" </dev/null >"$WORK/out" 2>"$WORK/err" || jrc=$?
}
record_file() { find "$HS_JOBS_DIR" -name '*.json' | head -n1; }
# normal <file>: the parts that change from run to run get names
normal() {
  sed -E -e 's/[0-9]{8}-[0-9]{6}-(ct-[a-z-]+)-[a-z]{4}/<jid:\1>/g' -e 's/(hs-job-ct-[a-z-]+)-[0-9]{6}/\1-<time>/g' \
    -e 's/"[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9:]{8}Z"/"<at>"/g' "$1"
}
# record "what" action source state started ended exit error
record() {
  normal "$(record_file)" > "$WORK/record"
  same "$1: record" "$WORK/record" '{
  "id": "<jid:ct-'"$2"'-immich>",
  "slug": "ct-'"$2"'-immich",
  "description": "hs ct immich '"$2"'",
  "source": "'"$3"'",
  "initiator": "anna",
  "unit": "hs-job-ct-'"$2"'-immich-<time>",
  "queued": "<at>",
  "started": '"$5"',
  "ended": '"$6"',
  "state": "'"$4"'",
  "exit": '"$7"',
  "step": null,
  "progress": null,
  "error": '"$8"',
  "result": null,
  "cancel": null,
  "version": 1,
  "parent": null,
  "kind": null,
  "waiting": null,
  "key": "ct immich '"$2"'"
}
'
}
# unit_argv "what" action <manage-ct arguments, one per line>: the whole systemd-run command line, the wrapper script left out
unit_argv() {
  local -a argv
  local a
  mapfile -d '' -t argv < "$FAKE/unit.argv"
  for a in "${argv[@]}"; do
    case "$a" in
      *HS_JOB_PID=\$\$*) echo '<job wrapper>' ;;
      PATH=*) [ "$a" = "PATH=$PATH" ] && echo 'PATH=<path>' || echo "$a" ;;
      *) printf '%s\n' "${a//"$S"/<scripts>}" ;;
    esac
  done > "$WORK/argv"
  normal "$WORK/argv" > "$WORK/argv.n"
  same "$1: the unit" "$WORK/argv.n" "--quiet
--unit=hs-job-ct-$2-immich-<time>
--description=hs ct immich $2
--property=OnFailure=hs-notify-failure@hs-job-ct-$2-immich-<time>.service
-E
HS_CALLER=job
-E
HS_JOB_UNIT=hs-job-ct-$2-immich-<time>
-E
HS_LANG=en
-E
PATH=<path>
-E
HS_JOB_ID=<jid:ct-$2-immich>
-E
HS_JOB_KEY=ct immich $2
-E
HS_JOBS_DIR=$HS_JOBS_DIR
-E
HS_JOB_RECORD=$HS_JOB_RECORD
bash
-c
<job wrapper>
<scripts>
hs ct immich $2
bash
<scripts>/manage-ct.sh
immich
$3
"
}
started_answer() {   # started_answer "what" action
  check_eq "$1: exit 0" 0 "$rc"
  normal "$WORK/out" > "$WORK/out.n"
  same "$1: stdout" "$WORK/out.n" $'status\tstarted\nunit\ths-job-ct-'"$2"$'-immich-<time>\n'
  same "$1: stderr" "$WORK/err" ""
  [ "$(sed -n 's/^unit\t//p' "$WORK/out")" = "$(jq -r .unit "$(record_file)")" ] && pass "$1: the answer names the unit of the record" || fail "$1: unit differs"
}
queued_events() {   # queued_events "what"
  normal "$EVENTS" > "$WORK/events.n"
  same "$1: events of the start" "$WORK/events.n" $'event [job.queued] [<jid:ct-'"$2"$'-immich>] [job queued]\nlive.sh refresh event:area.jobs\n'
}
job_events() {   # job_events "what" <expected>
  normal "$EVENTS" > "$WORK/events.n"
  same "$1: events of the job" "$WORK/events.n" "$2"
}
# power <action> <what> <manage-ct arguments> <incus calls of the job> [<options>...]: a start that works, then its job
power() {
  local action=$1 what=$2 margs=$3 jobcalls=$4
  shift 4
  reset; web start immich "$action" "$@"
  started_answer "$what" "$action"
  calls "$what: only the checks, then the unit" "$(checked immich)"$'\nsystemd-run\n'
  unit_argv "$what" "$action" "$margs"
  record "$what, queued" "$action" web queued null null null null
  queued_events "$what" "$action"
  run_job
  check_eq "$what: the job ends 0 and prints nothing" "0::" "$jrc:$(cat "$WORK/out"):$(cat "$WORK/err")"
  calls "$what: the job" "$(checked immich)"$'\n'"$jobcalls"$'\n'
  record "$what, finished" "$action" web ok '"<at>"' '"<at>"' 0 null
  job_events "$what" "event [job.running] [<jid:ct-$action-immich>] [job started] [--payload] [{\"key\":\"ct immich $action\"}]
event [job.ok] [<jid:ct-$action-immich>] [job finished] [--payload] [{\"key\":\"ct immich $action\"}]
live.sh refresh --all
notify [--category] [ok] [hs] [hs ct immich $action finished]
"
}
power start "start" "--start" "incus start immich"
power stop "stop" "--stop" "incus stop immich"
power stop "stop, keep off" $'--stop\n--keep-off' $'incus stop immich\nincus config unset immich boot.autostart' --autostart off
power restart "restart" "--restart" "incus restart immich"
check_eq "systemctl is never called by start, stop or restart (so far)" "" "$(grep '^systemctl' "$LOG" || true)"

echo "-- web start: where the record says it came from, and who"
for pair in ui:web web:web test:cli cli:cli ext:extension timer:timer; do
  reset; hs "${pair%%:*}" sys ct start immich start
  check_eq "HS_CALLER=${pair%%:*} gives source ${pair#*:}" "${pair#*:}" "$(jq -r .source "$(record_file)")"
done
reset; HS_JOB_INITIATOR=WORKGROUP_bob web start immich start
check_eq "HS_JOB_INITIATOR names the initiator before SUDO_USER" WORKGROUP_bob "$(jq -r .initiator "$(record_file)")"
reset; HS_ACTOR=bob HS_AUDIT_FORCE=1 web start immich start
check_eq "the sys row writes no audit event of its own" 0 "$(grep -c audit "$EVENTS")"

echo "-- web start: failures"
# failing <action> <word of the failing incus call> <exit> <job calls> [<options>...]
failing() {
  local action=$1 word=$2 code=$3 jobcalls=$4
  shift 4
  reset; web start immich "$action" "$@"
  check_eq "$action with a failing incus $word: the start itself is ok" 0 "$rc"
  echo "$code" > "$FAKE/fail-$word"
  run_job
  check_eq "$action, incus $word fails: the job ends with its exit code" "$code" "$jrc"
  same "$action, incus $word fails: the job's stderr is incus's" "$WORK/err" "Error: fake incus $word failed"$'\n'
  same "$action, incus $word fails: no stdout" "$WORK/out" ""
  calls "$action, incus $word fails" "$(checked immich)"$'\n'"$jobcalls"$'\n'
  record "$action, incus $word fails" "$action" web failed '"<at>"' '"<at>"' "$code" "{
    \"category\": \"exit\",
    \"message\": \"exit status $code\"
  }"
  job_events "$action, incus $word fails" "event [job.running] [<jid:ct-$action-immich>] [job started] [--payload] [{\"key\":\"ct immich $action\"}]
event [job.failed] [<jid:ct-$action-immich>] [job failed (exit $code)] [--payload] [{\"exit\":$code,\"key\":\"ct immich $action\"}]
live.sh refresh --all
"
}
failing start start 1 "incus start immich"
failing restart restart 3 "incus restart immich"
failing stop stop 4 "incus stop immich" --autostart off          # the key is not unset when the stop fails
failing stop config-unset 5 $'incus stop immich\nincus config unset immich boot.autostart' --autostart off   # stopped, still on at boot

reset; web start immich start
rm -f "$LOG"; : > "$LOG"; echo 1 > "$FAKE/fail-info"; run_job
check_eq "the instance is gone when the job runs: the job fails" 1 "$jrc"
calls "gone before the job" $'incus info immich\n'

reset; : > "$FAKE/fail-systemd-run"; web start immich stop
result "the unit cannot be started" 1 $'status\trefused\nreason\tthe job could not be started\ncode\tjob.start-failed\n' $'Failed to start transient service unit\n'
record "the unit cannot be started" stop web failed null '"<at>"' 1 '{
    "category": "exit",
    "message": "exit status 1"
  }'
normal "$EVENTS" > "$WORK/events.n"
same "the unit cannot be started: events" "$WORK/events.n" $'event [job.queued] [<jid:ct-stop-immich>] [job queued]\nevent [job.failed] [<jid:ct-stop-immich>] [job failed (exit 1)] [--payload] [{"exit":1}]\n'

echo "-- terminal: hs ct <name> start|stop|restart"
term() { HS_ACTOR=bob HS_AUDIT_FORCE=1 hs test ct "$@"; }
# done_events <action> <exit>: the dispatcher reads the area again, then writes who did what
done_events() {
  local kind=audit.ok
  [ "$2" = 0 ] || kind=audit.failed
  printf 'live_refresh event:area.instances\nevent [%s] [ct %s %s] [] [--payload] [{"actor":"bob","exit":%s}]\n' "$kind" "${3:-immich}" "$1" "$2"
}
for a in start stop restart; do
  reset; term immich "$a"
  result "hs ct $a prints nothing" 0 ""
  calls "hs ct $a" "$(checked immich)"$'\n'"incus $a immich"$'\n'
  events "hs ct $a" "$(done_events "$a" 0)"$'\n'
  no_job "hs ct $a"
  reset; echo 7 > "$FAKE/fail-$a"; term immich "$a"
  result "hs ct $a, incus fails" 7 "" "Error: fake incus $a failed"$'\n'
  calls "hs ct $a, incus fails" "$(checked immich)"$'\n'"incus $a immich"$'\n'
  events "hs ct $a, incus fails" "$(done_events "$a" 7)"$'\n'
  reset; term immich "$a" --dry-run
  result "hs ct $a --dry-run" 0 "  incus $a immich"$'\n'
  calls "hs ct $a --dry-run" "$(checked immich)"$'\n'
  reset; term nope "$a"
  result "hs ct $a, unknown instance" 1 "" $'  \xe2\x9c\x97 \'nope\' does not exist.\n    Fix: hs ct list\n'
  calls "hs ct $a, unknown instance" $'incus info nope\n'
  events "hs ct $a, unknown instance" "$(done_events "$a" 1 nope)"$'\n'
  # the terminal path does not check the form of the name: incus is asked
  reset; term Bad_Name "$a"
  result "hs ct $a, a name in no allowed form" 1 "" $'  \xe2\x9c\x97 \'Bad_Name\' does not exist.\n    Fix: hs ct list\n'
  calls "hs ct $a, a name in no allowed form" $'incus info Bad_Name\n'
  for w in now --yes --plain --foreground --force --autostart=off; do
    reset; term immich "$a" "$w"
    result "hs ct $a $w is refused" 1 "  "$'\xe2\x9c\x97'" Unknown option or word: '$w'. Nothing was changed."$'\n'
    calls "hs ct $a $w: incus is not asked" ""
  done
done

echo "-- terminal: stop and keep off"
reset; term immich stop --keep-off
result "hs ct stop --keep-off" 0 ""
calls "hs ct stop --keep-off: stop first, then unset" "$(checked immich)"$'\nincus stop immich\nincus config unset immich boot.autostart\n'
reset; term immich stop --keep-off --dry-run
result "hs ct stop --keep-off --dry-run" 0 $'  incus stop immich\n  incus config unset immich boot.autostart\n'
calls "hs ct stop --keep-off --dry-run" "$(checked immich)"$'\n'
reset; echo 4 > "$FAKE/fail-stop"; term immich stop --keep-off
check_eq "keep-off, the stop fails: exit" 4 "$rc"
calls "keep-off, the stop fails: nothing is unset" "$(checked immich)"$'\nincus stop immich\n'
reset; echo 5 > "$FAKE/fail-config-unset"; term immich stop --keep-off
result "keep-off, the unset fails: exit of incus, the instance stays stopped" 5 "" $'Error: fake incus config-unset failed\n'
calls "keep-off, the unset fails" "$(checked immich)"$'\nincus stop immich\nincus config unset immich boot.autostart\n'
for a in start restart; do
  reset; term immich "$a" --keep-off
  result "hs ct $a --keep-off is refused" 1 "  "$'\xe2\x9c\x97'" Unknown option or word: '--keep-off'. Nothing was changed."$'\n'
  calls "hs ct $a --keep-off" ""
done
reset; term immich stop --keep-off now
result "hs ct stop --keep-off with a word after it" 1 "  "$'\xe2\x9c\x97'" Unknown option or word: 'now'. Nothing was changed."$'\n'
calls "hs ct stop --keep-off now" ""
reset; term immich stop now --keep-off
result "hs ct stop with a word before --keep-off" 1 "  "$'\xe2\x9c\x97'" Unknown option or word: 'now'. Nothing was changed."$'\n'

echo "-- manage-ct.sh: odd cases (today)"
# today: `incus info` failing for any reason (the daemon is down) reads as "does not exist"
reset; echo 1 > "$FAKE/fail-info"; term immich start
result "incus does not answer: reported as does not exist (today)" 1 "" $'  \xe2\x9c\x97 \'immich\' does not exist.\n    Fix: hs ct list\n'
# a failing type query does not stop the action
reset; echo 1 > "$FAKE/fail-query"; term immich start
check_eq "a failing query does not stop a start" 0 "$rc"
calls "a failing query" "$(checked immich)"$'\nincus start immich\n'
# today: the name `--list` is taken for the option: the start lists the instances, exit 0, nothing is started
reset; term --list start
check_eq "hs ct --list start: exit 0 (today)" 0 "$rc"
calls "hs ct --list start lists instead of refusing (today)" $'incus list -f json\n'
# without --hs-words (a direct call by another script) extra words are ignored
for a in start restart; do
  reset; rc=0; bash "$S/manage-ct.sh" immich "--$a" extra </dev/null >/dev/null 2>&1 || rc=$?
  check_eq "direct manage-ct.sh --$a with an extra word runs (today)" 0 "$rc"
  calls "direct --$a extra" "$(checked immich)"$'\n'"incus $a immich"$'\n'
done
reset; rc=0; bash "$S/manage-ct.sh" immich --stop --keepoff </dev/null >/dev/null 2>&1 || rc=$?
check_eq "direct manage-ct.sh --stop with a misspelled --keep-off stops only (today)" 0 "$rc"
calls "direct --stop --keepoff" "$(checked immich)"$'\nincus stop immich\n'
# a locked instance (owner) can still be started, stopped and restarted: the lock is never asked for
for a in start stop restart; do
  reset; term immich "$a"
  check_eq "$a asks incus once for the type, never for the owner" 1 "$(grep -c '^incus query' "$LOG")"
done

check_eq "no test touched systemctl" "" "$(grep '^systemctl' "$LOG" || true)"
finish
