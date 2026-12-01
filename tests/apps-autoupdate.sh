#!/usr/bin/env bash
# Automatic app updates (scripts/apps-autoupdate.sh, app_autoupdate.py, docs/PLAN-app-lifecycle.md step 13, #470): hidden, off by default.
# Stand-ins (all executable): incus, hs pkg, manage-ct (snapshot/restore), hs recipe, the health read and the push message.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
have python3 || { skip "needs python3"; finish; exit 0; }
if ! have flock || [ ! -r /proc/self/fdinfo/0 ]; then skip "no flock or no /proc/self/fdinfo (Linux only): an update takes the instance locks"; finish; exit $?; fi
tab=$'\t'
export HS_LANG=en HS_PLAIN=1 HS_STATE_DIR=$WORK/state HS_SETTINGS_DIR=$WORK/state/settings HS_RECIPES_DIR=$WORK/recipes HS_INCUS=$WORK/incus
export HS_PKG_CMD=$WORK/pkg HS_MANAGE_CT=$WORK/ct HS_RECIPE_CMD=$WORK/recipe HS_HEALTH_CMD=$WORK/health HS_NOTIFY_CMD=$WORK/notify HS_AUTOUPDATE_WAIT=0
mkdir -p "$HS_STATE_DIR/apps" "$HS_STATE_DIR/packages" "$HS_SETTINGS_DIR" "$HS_RECIPES_DIR"
CALLS=$WORK/calls.log; : > "$CALLS"; NOTES=$WORK/notes.log; : > "$NOTES"
apps="good bad maj added"
for a in $apps; do
  mkdir -p "$HS_RECIPES_DIR/$a"
  printf '#!/usr/bin/env bash\n# kind: generic\n# recipe: %s: a test app\nct=${RECIPE_NAME:-%s}\necho x\n' "$a" "$a" > "$HS_RECIPES_DIR/$a/run.sh"
  printf 'name = "%s"\nversion = "1.0.0"\nkind = "recipe"\ntitle = "%s"\napp_version = "1.0.0"\n[app]\n[app.version]\nsource = "exec"\ncommand = ["v"]\n' "$a" "$a" > "$HS_RECIPES_DIR/$a/package.toml"
  printf 'app = "%s"\npolicy = "automatic"\n' "$a" > "$HS_STATE_DIR/apps/$a.toml"
  echo 1.0.0 > "$WORK/run-$a"
  printf '1.1.0' > "$WORK/new-$a"
done
printf '2.0.0' > "$WORK/new-maj"
cat > "$HS_STATE_DIR/packages/installed.toml" <<'F'
[package.good]
version = "1.0.0"
repo = "official"
[package.bad]
version = "1.0.0"
repo = "official"
[package.maj]
version = "1.0.0"
repo = "official"
[package.added]
version = "1.0.0"
repo = "mine"
F
cat > "$WORK/incus" <<F
#!/usr/bin/env bash
case "\$1 \$2" in
  "list -f") case "\$*" in *"-c n4"*) printf 'good,"10.0.0.5 (eth0)"\n' ;; *) printf 'good\nbad\nmaj\nadded\n' ;; esac ;;
  "exec "*) cat "$WORK/run-\$2" ;;
  *) exit 1 ;;
esac
F
cat > "$WORK/pkg" <<F
#!/usr/bin/env bash
echo "pkg \$*" >> "$CALLS"
case "\$1" in
  fetch|rollback) exit 0 ;;
  market) for a in $apps; do v=\$(cat "$WORK/new-\$a"); r=official; [ \$a = added ] && r=mine; printf '%s\trecipe\t%s\t%s\t1.0.0\tupdate\tno\tgeneric\t%s\n' \$a \$r "\$v" \$a; done
          # the same name in an added repository: since #933 that row does not carry the installed copy, and it is never the update
          printf 'good\trecipe\tmine\t9.0.0\t-\tnew\tno\tgeneric\tgood\n' ;;
  show) v=\$(cat "$WORK/new-\$2"); r=official; [ "\$2" = added ] && r=mine; printf 'status\tok\nname\t%s\nrepo\t%s\nversion\t%s\napp_version\t%s\n' "\$2" \$r "\$v" "\$v" ;;
  update) case "\$*" in *--yes*) exit 0 ;; esac; cat "$WORK/diff-\$2" 2>/dev/null; exit 1 ;;
esac
F
printf '#!/usr/bin/env bash\necho "ct $*" >> "%s"\n' "$CALLS" > "$WORK/ct"
printf '#!/usr/bin/env bash\necho "recipe $*" >> "%s"\n' "$CALLS" > "$WORK/recipe"
printf '#!/usr/bin/env bash\nprintf "good\thealthy\nbad\tunhealthy\nmaj\thealthy\nadded\thealthy\n"\n' > "$WORK/health"
printf '#!/usr/bin/env bash\necho "$*" >> "%s"\n' "$NOTES" > "$WORK/notify"
chmod +x "$WORK/incus" "$WORK/pkg" "$WORK/ct" "$WORK/recipe" "$WORK/health" "$WORK/notify"
A="bash $SCRIPTS/apps-autoupdate.sh"
calls() { grep -c "$1" "$CALLS" || true; }

# the switch is off (the default): nothing runs, whatever the time
HS_AUTOUPDATE_NOW=03:30 $A >/dev/null 2>&1
check_eq "switch off: no call at all" 0 "$(wc -l < "$CALLS" | tr -d ' ')"
rc=0; bash "$SCRIPTS/apps-version.sh" policy good automatic >/dev/null 2>&1 || rc=$?
rm -f "$HS_SETTINGS_DIR/appsAutoupdateEnabled"
check_eq "switch off: hs apps policy automatic is refused" 1 "$rc"

echo true > "$HS_SETTINGS_DIR/appsAutoupdateEnabled"
rc=0; bash "$SCRIPTS/apps-version.sh" policy good automatic >/dev/null 2>&1 || rc=$?
check_eq "switch on: hs apps policy automatic is accepted" 0 "$rc"
check "the record says automatic" grep -q '^policy = "automatic"' "$HS_STATE_DIR/apps/good.toml"

# outside the quiet window: nothing runs
HS_AUTOUPDATE_NOW=12:00 $A >/dev/null 2>&1
check_eq "outside the window: no call at all" 0 "$(wc -l < "$CALLS" | tr -d ' ')"
echo "22:00-02:00" > "$HS_SETTINGS_DIR/appsAutoupdateWindow"
HS_AUTOUPDATE_NOW=03:30 $A >/dev/null 2>&1
check_eq "a window that passes midnight: 03:30 is outside" 0 "$(wc -l < "$CALLS" | tr -d ' ')"
rm -f "$HS_SETTINGS_DIR/appsAutoupdateWindow"

# inside the window
HS_AUTOUPDATE_NOW=03:30 $A >/dev/null 2>&1
check "good: snapshotted first" grep -q "^ct good --snapshot autoupdate-" "$CALLS"
check "good: package updated" grep -q "^pkg update good --yes" "$CALLS"
check "good: recipe run" grep -q "^recipe good\$" "$CALLS"
check_eq "good: never restored" 0 "$(calls 'ct good --restore')"
check "bad: snapshotted" grep -q "^ct bad --snapshot" "$CALLS"
check "bad: restored after the failed health check" grep -q "^ct bad --restore autoupdate-" "$CALLS"
check "bad: previous package copy put back" grep -q "^pkg rollback bad" "$CALLS"
check_eq "bad: the policy is notify again" 'policy = "notify"' "$(grep '^policy' "$HS_STATE_DIR/apps/bad.toml")"
check_eq "a major version is not applied: no snapshot" 0 "$(calls 'ct maj')"
check_eq "a major version is not applied: no recipe" 0 "$(calls 'recipe maj')"
check_eq "an added repository is skipped: no snapshot" 0 "$(calls 'ct added')"
check_eq "an added repository is skipped: no update" 0 "$(calls 'update added')"
check_eq "one message for the failure, one for the major" 2 "$(wc -l < "$NOTES" | tr -d ' ')"
check_eq "the failure message came once" 1 "$(grep -c 'bad .* did not work' "$NOTES" || true)"

# the next night: bad is on notify, maj is still automatic and stays quiet, no repeat
: > "$CALLS"
HS_AUTOUPDATE_NOW=04:00 $A >/dev/null 2>&1
check_eq "no repeat message" 2 "$(wc -l < "$NOTES" | tr -d ' ')"
check_eq "bad is not tried again" 0 "$(calls 'bad')"
# put bad back on automatic: the same failed version is not announced twice
printf 'app = "bad"\npolicy = "automatic"\n' > "$HS_STATE_DIR/apps/bad.toml"
HS_AUTOUPDATE_NOW=04:00 $A >/dev/null 2>&1
check_eq "the same failure is not announced again" 2 "$(wc -l < "$NOTES" | tr -d ' ')"

# a diff that touches the commands is not applied
printf 'diff --git a/recipes/good/commands.tsv b/recipes/good/commands.tsv\n+x\n' > "$WORK/diff-good"
echo 1.0.0 > "$WORK/run-good"; printf '1.2.0' > "$WORK/new-good"; : > "$CALLS"
printf 'app = "good"\npolicy = "automatic"\n' > "$HS_STATE_DIR/apps/good.toml"
HS_AUTOUPDATE_NOW=04:00 $A >/dev/null 2>&1
check_eq "a changed commands.tsv is not applied automatically" 0 "$(calls 'ct good')"
check_eq "... and says so once" 1 "$(grep -c 'good 1.2.0 is not applied automatically' "$NOTES" || true)"

# the way back (#1476): the message says what really happened. Stand-ins that fail on a flag file; the health read is logged and set per case.
cat > "$WORK/ct" <<F
#!/usr/bin/env bash
echo "ct \$*" >> "$CALLS"
case "\$2" in
  --snapshot) [ ! -e "$WORK/fail-snapshot" ] ;;
  --restore) [ ! -e "$WORK/fail-restore" ] ;;
esac
F
cat > "$WORK/pkg-way-back" <<F
#!/usr/bin/env bash
if [ "\$1" = rollback ] && [ -e "$WORK/fail-rollback" ]; then echo "pkg \$*" >> "$CALLS"; exit 1; fi
exec "$WORK/pkg" "\$@"
F
printf '#!/usr/bin/env bash\necho "recipe $*" >> "%s"\n[ ! -e "%s" ]\n' "$CALLS" "$WORK/fail-recipe" > "$WORK/recipe"
cat > "$WORK/health" <<F
#!/usr/bin/env bash
echo health >> "$CALLS"
[ ! -e "$WORK/fail-health" ] || exit 1
printf 'bad\t%s\n' "\$(cat "$WORK/health-bad")"
F
chmod +x "$WORK/pkg-way-back"
export HS_PKG_CMD=$WORK/pkg-way-back
for a in good maj added; do printf 'app = "%s"\npolicy = "notify"\n' "$a" > "$HS_STATE_DIR/apps/$a.toml"; done
# way_back <health after: healthy|unhealthy> [flag ...]: one night in which only bad is tried; its message is in $NOTES
way_back() {
  local f
  rm -f "$WORK"/fail-* "$HS_STATE_DIR/apps-autoupdate.json"; : > "$CALLS"; : > "$NOTES"
  echo "$1" > "$WORK/health-bad"; shift
  for f in "$@"; do : > "$WORK/fail-$f"; done
  printf 'app = "bad"\npolicy = "automatic"\n' > "$HS_STATE_DIR/apps/bad.toml"
  OUT=$(HS_AUTOUPDATE_NOW=04:00 $A 2>&1)
}
said() { grep -c -- "$1" "$NOTES" || true; }
order() { sed -n 's/^\(ct bad --[a-z]*\).*/\1/p; s/^\(pkg rollback\) .*/\1/p; /^health$/p' "$CALLS" | tr '\n' ',' ; }
# every case: one message, the policy is notify again
one_message() {
  check_eq "$1: one message" 1 "$(wc -l < "$NOTES" | tr -d ' ')"
  check_eq "$1: the policy is notify again" 'policy = "notify"' "$(grep '^policy' "$HS_STATE_DIR/apps/bad.toml")"
}

way_back healthy snapshot
one_message "no snapshot"
check_eq "no snapshot: says nothing was changed" 1 "$(said 'Nothing was changed')"
check_eq "no snapshot: never says put back" 0 "$(said 'put back')"
check_eq "no snapshot: no way back is tried" "ct bad --snapshot," "$(order)"
check "no snapshot: the printed line is unchanged" grep -q "failed: bad: no snapshot could be made" <<<"$OUT"

way_back healthy recipe
one_message "healthy way back"
check_eq "healthy way back: says it was put back" 1 "$(said 'It was put back as it was')"
check_eq "healthy way back: the health check runs after it" "ct bad --snapshot,ct bad --restore,pkg rollback,health," "$(order)"

way_back healthy recipe restore
one_message "failed restore"
check_eq "failed restore: says it failed and what" 1 "$(said 'Putting it back FAILED (instance snapshot)')"
check_eq "failed restore: names the instance and the snapshot" 1 "$(said 'instance bad and its snapshot autoupdate-')"
check_eq "failed restore: never says put back" 0 "$(said 'put back')"
check_eq "failed restore: the package rollback still runs" 1 "$(calls 'pkg rollback bad')"

way_back healthy recipe rollback
one_message "failed package rollback"
check_eq "failed package rollback: says it failed and what" 1 "$(said 'Putting it back FAILED (package copy)')"
check_eq "failed package rollback: names the instance and the snapshot" 1 "$(said 'instance bad and its snapshot autoupdate-')"
check_eq "failed package rollback: never says put back" 0 "$(said 'put back')"

way_back healthy recipe restore rollback
one_message "both failed"
check_eq "both failed: names both" 1 "$(said 'Putting it back FAILED (instance snapshot and package copy)')"

way_back unhealthy
one_message "unhealthy after the way back"
check_eq "unhealthy after the way back: says so" 1 "$(said 'It was restored, but it does not answer its health check')"
check_eq "unhealthy after the way back: names the instance and the snapshot" 1 "$(said 'instance bad and its snapshot autoupdate-')"
check_eq "unhealthy after the way back: never says put back" 0 "$(said 'put back')"

way_back healthy recipe health
one_message "health cannot be read"
check_eq "health cannot be read: put back" 1 "$(said 'It was put back as it was')"
check_eq "health cannot be read: no health check is claimed" 0 "$(said 'health')"

# an app with two instances (pelican: the recipe changes both): both snapshotted, one recipe run, both restored on a failure
for a in good bad maj added; do printf 'app = "%s"\npolicy = "notify"\n' "$a" > "$HS_STATE_DIR/apps/$a.toml"; done
mkdir -p "$HS_RECIPES_DIR/pelican"
printf '#!/usr/bin/env bash\n# kind: generic\n# recipe: pelican: a test app with two instances\necho x\n' > "$HS_RECIPES_DIR/pelican/run.sh"
printf 'name = "pelican"\nversion = "1.0.0"\nkind = "recipe"\ntitle = "pelican"\napp_version = "1.0.0"\n[app]\n[app.version]\nsource = "exec"\ncommand = ["v"]\n' > "$HS_RECIPES_DIR/pelican/package.toml"
printf '[package.pelican]\nversion = "1.0.0"\nrepo = "official"\n' >> "$HS_STATE_DIR/packages/installed.toml"
cat > "$WORK/incus" <<F
#!/usr/bin/env bash
case "\$1 \$2" in
  "list -f") printf 'pelican-panel\npelican-wings\n' ;;
  "exec "*) cat "$WORK/run-\$2" ;;
  *) exit 1 ;;
esac
F
cat > "$WORK/pkg-way-back" <<F
#!/usr/bin/env bash
echo "pkg \$*" >> "$CALLS"
case "\$1" in
  market) printf 'pelican\trecipe\tofficial\t1.1.0\t1.0.0\tupdate\tno\tgeneric\tpelican\n' ;;
  show) printf 'status\tok\nname\tpelican\nrepo\tofficial\nversion\t1.1.0\napp_version\t1.1.0\n' ;;
  update) case "\$*" in *--yes*) exit 0 ;; esac; exit 1 ;;
esac
F
cat > "$WORK/ct" <<F
#!/usr/bin/env bash
echo "ct \$*" >> "$CALLS"
case "\$2" in
  --snapshot) [ ! -e "$WORK/fail-snapshot-\$1" ] ;;
  --restore) [ ! -e "$WORK/fail-restore-\$1" ] ;;
esac
F
cat > "$WORK/health" <<F
#!/usr/bin/env bash
printf 'pelican-panel\thealthy\npelican-wings\t%s\n' "\$(cat "$WORK/health-wings")"
F
# two_instances <policy of the panel> <policy of wings> [flag ...]: one night with only pelican
two_instances() {
  local f
  rm -f "$WORK"/fail-* "$HS_STATE_DIR/apps-autoupdate.json"; : > "$CALLS"; : > "$NOTES"
  printf 'app = "pelican-panel"\npolicy = "%s"\n' "$1" > "$HS_STATE_DIR/apps/pelican-panel.toml"
  printf 'app = "pelican-wings"\npolicy = "%s"\n' "$2" > "$HS_STATE_DIR/apps/pelican-wings.toml"
  shift 2
  for f in "$@"; do : > "$WORK/fail-$f"; done
  OUT=$(HS_AUTOUPDATE_NOW=04:00 $A 2>&1)
}
# the changing calls in order, without the date of the snapshot
changes() { sed -n 's/^\(ct [a-z-]* --[a-z]*\).*/\1/p; s/^\(pkg update pelican --yes\)$/\1/p; s/^\(pkg rollback pelican\)$/\1/p; /^recipe /p' "$CALLS" | tr '\n' ',' ; }
policy() { sed -n 's/^policy = "\(.*\)"/\1/p' "$HS_STATE_DIR/apps/$1.toml"; }
both_snapshots="ct pelican-panel --snapshot,ct pelican-wings --snapshot,"
both_restores="ct pelican-panel --restore,ct pelican-wings --restore,pkg rollback pelican,"
echo 1.0.0 > "$WORK/run-pelican-panel"; echo 1.0.0 > "$WORK/run-pelican-wings"; echo healthy > "$WORK/health-wings"

two_instances automatic automatic
check_eq "two instances: both snapshotted first, one update, one recipe run without --name" "${both_snapshots}pkg update pelican --yes,recipe pelican," "$(changes)"
check_eq "two instances: one result line" 1 "$(grep -c 'updated: pelican 1.0.0 -> 1.1.0' <<<"$OUT")"

two_instances automatic automatic recipe
check_eq "two instances, recipe fails: both restored" "${both_snapshots}pkg update pelican --yes,recipe pelican,${both_restores}" "$(changes)"
check_eq "two instances, recipe fails: one message" 1 "$(wc -l < "$NOTES" | tr -d ' ')"
check_eq "two instances, recipe fails: both are on notify" "notify notify" "$(policy pelican-panel) $(policy pelican-wings)"

two_instances automatic automatic snapshot-pelican-wings
check_eq "two instances, second snapshot fails: nothing is updated or restored" "$both_snapshots" "$(changes)"
check_eq "two instances, second snapshot fails: says nothing was changed" 1 "$(said 'Nothing was changed')"

echo unhealthy > "$WORK/health-wings"
two_instances automatic automatic
check_eq "two instances, one unhealthy: both restored" "${both_snapshots}pkg update pelican --yes,recipe pelican,${both_restores}" "$(changes)"
check_eq "two instances, one unhealthy: the message names both" 1 "$(said 'instances pelican-panel and pelican-wings and their snapshot autoupdate-')"
echo healthy > "$WORK/health-wings"

two_instances automatic automatic recipe restore-pelican-panel
check_eq "two instances, one restore fails: the other is still restored" "${both_snapshots}pkg update pelican --yes,recipe pelican,${both_restores}" "$(changes)"
check_eq "two instances, one restore fails: names it" 1 "$(said 'Putting it back FAILED (instance snapshot of pelican-panel)')"

# the recipe changes both, so every existing instance must be on automatic; else neither is touched
for other in pinned notify; do
  two_instances "$other" automatic
  check_eq "one $other, one automatic: nothing changes" "" "$(changes)"
  check_eq "one $other, one automatic: no message of this run" 0 "$(wc -l < "$NOTES" | tr -d ' ')"
  check_eq "one $other, one automatic: both policies stay" "$other automatic" "$(policy pelican-panel) $(policy pelican-wings)"
done
two_instances automatic notify
check_eq "the other way round: nothing changes" "" "$(changes)"
# a record without a policy line, and no record at all: the default (notify, or the manifest's notify|pinned), never automatic
printf 'app = "pelican-panel"\n' > "$HS_STATE_DIR/apps/pelican-panel.toml"; : > "$CALLS"
HS_AUTOUPDATE_NOW=04:00 $A >/dev/null 2>&1
check_eq "no stored policy: nothing changes" "" "$(changes)"
rm "$HS_STATE_DIR/apps/pelican-panel.toml"; : > "$CALLS"
HS_AUTOUPDATE_NOW=04:00 $A >/dev/null 2>&1
check_eq "no record: nothing changes" "" "$(changes)"
# the weekly message about offered updates still reaches the person for the instance that is not automatic
echo 0.9.0 > "$WORK/run-pelican-panel"; echo 0.9.0 > "$WORK/run-pelican-wings"; : > "$NOTES"
bash "$SCRIPTS/apps-version.sh" --summary >/dev/null 2>&1
check_eq "mixed policy: the weekly summary still names the app" 1 "$(grep -c 'update offered: .*pelican' "$NOTES" || true)"
echo 1.0.0 > "$WORK/run-pelican-panel"; echo 1.0.0 > "$WORK/run-pelican-wings"

# only one of the two exists: it alone must be automatic, and the recipe still gets no --name (it would only drop --applied)
sed -i "s/printf 'pelican-panel.npelican-wings.n'/printf 'pelican-panel\\\\n'/" "$WORK/incus"
two_instances automatic notify
check_eq "one instance of two exists: no --name" "ct pelican-panel --snapshot,pkg update pelican --yes,recipe pelican," "$(changes)"
sed -i "s/printf 'pelican-panel.n'/printf 'pelican-panel\\\\npelican-wings\\\\n'/" "$WORK/incus"

# a major step of one instance holds back the whole app
echo 0.9.0 > "$WORK/run-pelican-wings"
two_instances automatic automatic
check_eq "two instances, major on one: nothing changes" "" "$(changes)"
check_eq "two instances, major on one: one message" 1 "$(wc -l < "$NOTES" | tr -d ' ')"
echo 1.0.0 > "$WORK/run-pelican-wings"

# ── the instance locks (ADR 0038): the app's instances are held from the first snapshot to the end of the way back ──
LIB=$SCRIPTS/lib/ilock.sh
FDLOG=$WORK/fds.log
export LIB FDLOG HS_LOCK=$WORK/bulk.lock HS_LOCK_ADMIN=$WORK/bulk.admin
unset HS_ILOCK_HELD HS_CALLER HS_JOB_UNIT HS_JOB_ID HS_JOB_PID
# every stand-in notes which lock files it has open and whether it was told about them: <call>|<files>|<env or empty>
cat > "$WORK/probe.sh" <<'F'
probe() {
  local link f held=""
  for f in "$HS_ILOCK_DIR/instance-all" "$HS_ILOCK_DIR"/instance/*; do
    [[ $f != *.holder* ]] || continue
    for link in /proc/$$/fd/*; do
      if [ "$link" -ef "$f" ]; then held+="${f##*/} "; break; fi
    done
  done
  printf '%s|%s|%s\n' "$1" "$held" "${HS_ILOCK_HELD+env}" >> "$FDLOG"
}
F
# probed <name> <more lines>: the stand-in $WORK/<name>, which probes first and then does what it did before
probed() {
  mv "$WORK/$1" "$WORK/$1.plain"
  printf '#!/usr/bin/env bash\n. "%s"\nprobe "%s $*"\n%s\nexec "%s" "$@"\n' "$WORK/probe.sh" "$1" "${2:-}" "$WORK/$1.plain" > "$WORK/$1"
  chmod +x "$WORK/$1" "$WORK/$1.plain"
}
printf '#!/usr/bin/env bash\necho "recipe $*" >> "%s"\n[ ! -e "%s" ]\n' "$CALLS" "$WORK/fail-recipe" > "$WORK/recipe"
probed incus
probed pkg-way-back
probed health
probed notify
# the two that change instances ask the library, which believes only the kernel
probed ct 'HS_INCUS=true bash "$LIB" ict snapshot create "$1" probe || exit 1'
probed recipe 'for i in pelican-panel pelican-wings; do HS_INCUS=true bash "$LIB" ict restart "$i" || exit 1; done
if [ -e "'"$WORK"'/block-recipe" ]; then : > "'"$WORK"'/in-recipe"; for _ in {1..300}; do [ -e "'"$WORK"'/block-recipe" ] || break; sleep 0.1; done; fi'
all_three="instance-all pelican-panel pelican-wings "
# seen_by <call regex>: the distinct "files|env" of those calls
seen_by() { grep -E "^($1)" "$FDLOG" | cut -d'|' -f2- | sort -u; }

: > "$FDLOG"
two_instances automatic automatic recipe
check_eq "locks: snapshot and restore hold both instances" "$all_three|env" "$(seen_by 'ct ')"
check_eq "locks: so does the recipe" "$all_three|env" "$(seen_by 'recipe ')"
for c in snapshot restore; do check "locks: the $c passed the library's check" grep -q "^ct pelican-wings --$c autoupdate-" "$CALLS"; done
check_eq "locks: the failed run is the recipe's own failure" 1 "$(grep -c 'failed: pelican: its recipe failed' <<<"$OUT")"
for who in 'pkg-way-back fetch' 'pkg-way-back market' 'pkg-way-back show' 'pkg-way-back update pelican --yes' 'pkg-way-back rollback' 'incus ' 'health' 'notify'; do
  check_eq "no lock and no word of it for: $who" "|" "$(seen_by "$who")"
done
check "afterwards the instances are free" flock -n -x "$HS_ILOCK_DIR/instance-all" true

# holder <script that takes>: another process that holds until `release` (30 s at most)
HOLDER=""
holder() {
  rm -f "$WORK/holder.ready"; : > "$WORK/holder.keep"
  timeout 30 bash -c '. "$LIB"; '"$1"' || exit 1; : > "$1/holder.ready"; for _ in {1..280}; do [ -e "$1/holder.keep" ] || break; sleep 0.1; done' \
    other-job.sh "$WORK" > "$WORK/holder.out" 2>&1 &
  HOLDER=$!
  for _ in {1..100}; do [ ! -e "$WORK/holder.ready" ] || return 0; sleep 0.1; done
  fail "the holder did not start: $(cat "$WORK/holder.out")"
}
release() { rm -f "$WORK/holder.keep"; wait "$HOLDER" 2>/dev/null || true; }
untouched() {   # untouched <what>: nothing was changed and both stay automatic
  check_eq "$1: nothing changes" "" "$(changes)"
  check_eq "$1: both stay automatic" "automatic automatic" "$(policy pelican-panel) $(policy pelican-wings)"
}

# direction 1: another job holds, the auto-update keeps off
holder 'ilock_hold pelican-wings'
start=$SECONDS
two_instances automatic automatic
check "a person is refused at once" test $((SECONDS - start)) -lt 20
untouched "one instance held, by a person"
check_out "... and the line names the job in the way" "busy: pelican: 'pelican-wings' is being changed by other-job.sh" echo "$OUT"
check_eq "... without a push: the person reads the line" 0 "$(wc -l < "$NOTES" | tr -d ' ')"
release
hold_recipe pelican-wings
two_instances automatic automatic
untouched "one instance held by a recipe at a question"
check_out "... and the line names the install" "busy: pelican: 'pelican-wings' is being changed by install of demo \(job hs-job-recipe-demo-101010\)" echo "$OUT"
release_instance
holder 'ilock_all_hold'
two_instances automatic automatic
untouched "all instances held"
check_out "all instances held: names the job" "busy: pelican: all instances are being changed by other-job.sh" echo "$OUT"
release

# a timer waits as long as the library says. This copy of the scripts says 2 seconds instead of half an hour.
mkdir -p "$WORK/tree"; cp -r "$SCRIPTS" "$ROOT/config" "$WORK/tree/"
sed -i 's/^ilock_timer_wait=.*/ilock_timer_wait=2/' "$WORK/tree/scripts/lib/ilock.sh"
check "the short copy has the short wait" grep -qx 'ilock_timer_wait=2' "$WORK/tree/scripts/lib/ilock.sh"
short="bash $WORK/tree/scripts/apps-autoupdate.sh"
night() { OUT=$(HS_CALLER=timer HS_AUTOUPDATE_NOW=04:00 $short 2>&1); }
two_instances notify notify
printf 'app = "pelican-panel"\npolicy = "automatic"\n' > "$HS_STATE_DIR/apps/pelican-panel.toml"
printf 'app = "pelican-wings"\npolicy = "automatic"\n' > "$HS_STATE_DIR/apps/pelican-wings.toml"
holder 'ilock_hold pelican-panel'
night
untouched "a timer, the app stays busy"
check_eq "a timer, the app stays busy: one message" 1 "$(wc -l < "$NOTES" | tr -d ' ')"
check_eq "... that names the app, the version and the job" 1 "$(said "pelican 1.1.0 was not updated: 'pelican-panel' is being changed by other-job.sh")"
check_eq "... and says that automatic updates stay on" 1 "$(said 'automatic updates stay on')"
night
check_eq "the next run, still busy: no second message" 1 "$(wc -l < "$NOTES" | tr -d ' ')"
: > "$HS_LOCK_ADMIN"; rm -f "$HS_STATE_DIR/apps-autoupdate.json"; : > "$NOTES"
night
untouched "a pool change is running"
check_eq "a pool change is running: no message" 0 "$(wc -l < "$NOTES" | tr -d ' ')"
check_out "a pool change is running: one quiet line" 'skip: pelican: a pool change is running' echo "$OUT"
rm -f "$HS_LOCK_ADMIN"
release
night
check_eq "a later run, free again: updated" "${both_snapshots}pkg update pelican --yes,recipe pelican," "$(changes)"

# what was true before a long wait is asked again under the lock
# while_waiting <script>: a timer run (with the library's own wait) meets a held app; <script> runs, then the app is free
while_waiting() {
  local pid
  : > "$CALLS"; : > "$NOTES"; rm -f "$HS_STATE_DIR/apps-autoupdate.json"
  for i in pelican-panel pelican-wings; do printf 'app = "%s"\npolicy = "automatic"\n' "$i" > "$HS_STATE_DIR/apps/$i.toml"; done
  holder 'ilock_hold pelican-wings'
  HS_CALLER=timer HS_AUTOUPDATE_NOW=04:00 $A > "$WORK/waiting.out" 2>&1 &
  pid=$!
  for _ in {1..150}; do ! grep -q '^pkg update pelican$' "$CALLS" || break; sleep 0.1; done
  sleep 1.5
  check "it waits and has changed nothing" bash -c 'kill -0 "$0" && [ -z "$1" ]' "$pid" "$(changes)"
  eval "$1"
  release
  wait "$pid"
  OUT=$(cat "$WORK/waiting.out")
}
while_waiting ':'
check_eq "after the wait: updated" "${both_snapshots}pkg update pelican --yes,recipe pelican," "$(changes)"
check_eq "after the wait: one result line" 1 "$(grep -c 'updated: pelican 1.0.0 -> 1.1.0' <<<"$OUT")"
while_waiting 'printf "app = \"pelican-wings\"\npolicy = \"pinned\"\n" > "$HS_STATE_DIR/apps/pelican-wings.toml"'
check_eq "pinned while it waited: nothing changes" "" "$(changes)"
check_out "pinned while it waited: says so" 'skip: pelican: .*no longer.*automatic' echo "$OUT"
while_waiting 'echo false > "$HS_SETTINGS_DIR/appsAutoupdateEnabled"'
check_eq "switched off while it waited: nothing changes" "" "$(changes)"
echo true > "$HS_SETTINGS_DIR/appsAutoupdateEnabled"
cp "$WORK/pkg-way-back.plain" "$WORK/pkg-way-back.update"
while_waiting 'sed -i "s/\\\\tupdate\\\\t/\\\\tinstalled\\\\t/" "$WORK/pkg-way-back.plain"; echo 1.1.0 > "$WORK/run-pelican-panel"; echo 1.1.0 > "$WORK/run-pelican-wings"; sed -i "s/^app_version = .*/app_version = \"1.1.0\"/" "$HS_RECIPES_DIR/pelican/package.toml"'
check_eq "updated by somebody while it waited: nothing changes" "" "$(changes)"
check_out "updated by somebody while it waited: current" 'current: pelican' echo "$OUT"
cp "$WORK/pkg-way-back.update" "$WORK/pkg-way-back.plain"
sed -i 's/^app_version = .*/app_version = "1.0.0"/' "$HS_RECIPES_DIR/pelican/package.toml"
echo 1.0.0 > "$WORK/run-pelican-panel"; echo 1.0.0 > "$WORK/run-pelican-wings"
# the second instance appears while it waits: it is not held, so nothing is done now
sed -i "s/printf 'pelican-panel.npelican-wings.n'/printf 'pelican-panel\\\\n'/" "$WORK/incus.plain"
: > "$CALLS"; : > "$NOTES"
printf 'app = "pelican-panel"\npolicy = "automatic"\n' > "$HS_STATE_DIR/apps/pelican-panel.toml"
printf 'app = "pelican-wings"\npolicy = "automatic"\n' > "$HS_STATE_DIR/apps/pelican-wings.toml"
holder 'ilock_hold pelican-panel'
HS_CALLER=timer HS_AUTOUPDATE_NOW=04:00 $A > "$WORK/waiting.out" 2>&1 &
pid=$!
for _ in {1..150}; do ! grep -q '^pkg update pelican$' "$CALLS" || break; sleep 0.1; done
sleep 1.5
sed -i "s/printf 'pelican-panel.n'/printf 'pelican-panel\\\\npelican-wings\\\\n'/" "$WORK/incus.plain"
release
wait "$pid"
check_eq "an instance more after the wait: nothing changes" "" "$(changes)"
check_out "an instance more after the wait: says so" 'skip: pelican: its instances changed' cat "$WORK/waiting.out"

# the quiet window is asked again under the lock: a timer whose window closed during the wait changes nothing
window=$HS_SETTINGS_DIR/appsAutoupdateWindow
while_waiting 'echo 01:00-02:00 > "$window"'
check_eq "the window closed while it waited: nothing changes" "" "$(changes)"
check_eq "... both stay automatic" "automatic automatic" "$(policy pelican-panel) $(policy pelican-wings)"
check_eq "... no message" 0 "$(wc -l < "$NOTES" | tr -d ' ')"
check_out "... and it is no failure" '^ *[^a-z]*skip: pelican: the update window has closed' echo "$OUT"
check "... and the instances are free again" bash "$LIB" run pelican-panel pelican-wings -- true
rm -f "$window"
: > "$CALLS"; night
check_eq "a later window: updated" "${both_snapshots}pkg update pelican --yes,recipe pelican," "$(changes)"
check_eq "... --any-time skips the window under the lock too" 1 "$(echo 01:00-02:00 > "$window"; HS_CALLER=timer HS_AUTOUPDATE_NOW=04:00 $A --any-time 2>&1 | grep -c 'updated: pelican')"
rm -f "$window"

# direction 2: the auto-update holds, others keep off and are told who is in the way
: > "$CALLS"; : > "$WORK/block-recipe"; rm -f "$WORK/in-recipe" "$HS_STATE_DIR/apps-autoupdate.json"
HS_AUTOUPDATE_NOW=04:00 $A > "$WORK/holding.out" 2>&1 &
pid=$!
for _ in {1..150}; do [ ! -e "$WORK/in-recipe" ] || break; sleep 0.1; done
check "the run is in its recipe" test -e "$WORK/in-recipe"
for i in pelican-panel pelican-wings; do
  check_out "a person's change of $i is refused and names it" "'$i' is being changed by apps-autoupdate.sh" bash "$LIB" run "$i" -- echo ran
done
check_out "so is what needs all instances (rebuild, update)" 'is being changed by apps-autoupdate.sh' bash -c '. "$LIB"; ilock_hold_for_switch'
check "another instance stays free" bash "$LIB" run web -- true
rm -f "$WORK/block-recipe"
wait "$pid"
check_out "and the run ends well" 'updated: pelican' cat "$WORK/holding.out"
check "then both are free again" bash "$LIB" run pelican-panel pelican-wings -- true

# ── a step that does not end, and a run that is cut off ──
# the stand-ins from before, kept to put back
for f in ct recipe pkg-way-back health; do cp "$WORK/$f" "$WORK/$f.kept"; done
cat > "$WORK/health" <<F
#!/usr/bin/env bash
printf 'pelican-panel\thealthy\npelican-wings\thealthy\n'
F
PIDS=$WORK/step.pids
# alive: how many processes of the stuck recipe still run (a zombie does not)
alive() {
  local p n=0 s
  while read -r p; do
    s=$(sed 's/.*) //' "/proc/$p/stat" 2>/dev/null) || continue
    [ "${s%% *}" = Z ] || n=$((n + 1))
  done < <(cat "$PIDS" 2>/dev/null)
  echo "$n"
}
gone_all() { local p; while read -r p; do kill -9 "$p" 2>/dev/null || true; done < <(cat "$PIDS" 2>/dev/null); : > "$PIDS"; }
# a recipe whose children outlive it: one ignores TERM, one is in a process group of its own (as under `timeout`)
cat > "$WORK/recipe" <<F
#!/usr/bin/env bash
echo "recipe \$*" >> "$CALLS"
bash -c 'trap "" TERM; echo \$\$ >> "$PIDS"; exec sleep 60' &
timeout 60 bash -c 'echo \$\$ >> "$PIDS"; exec sleep 60' &
wait
F
# like Incus, it refuses a snapshot name that is there; a restore notes whether the recipe's processes still run
cat > "$WORK/ct" <<F
#!/usr/bin/env bash
echo "ct \$*" >> "$CALLS"
HS_INCUS=true bash "$LIB" ict snapshot create "\$1" probe || exit 1
case "\$2" in
  --snapshot)
    ! grep -qx "\$1 \$3" "$WORK/labels" 2>/dev/null || exit 1
    if [ -e "$WORK/kill-at-snapshot-\$1" ]; then kill -9 \$PPID; [ ! -e "$WORK/linger" ] || { echo \$\$ >> "$PIDS"; exec sleep 60; }; exit 0; fi
    echo "\$1 \$3" >> "$WORK/labels" ;;
  --restore)
    for p in \$(cat "$PIDS" 2>/dev/null); do
      s=\$(sed 's/.*) //' "/proc/\$p/stat" 2>/dev/null) || continue
      [ "\${s%% *}" = Z ] || echo restore-over-a-running-step >> "$CALLS"
    done ;;
esac
F
chmod +x "$WORK/ct" "$WORK/recipe" "$WORK/health"
# a copy of the scripts whose recipe may take 3 seconds, and whose end of a step waits 2 seconds after each signal
quick_tree() {   # quick_tree <folder> [<sed script>]
  mkdir -p "$1"; cp -r "$SCRIPTS" "$ROOT/config" "$1/"
  sed -i 's/sh(recipe, 3600, locked=True)/sh(recipe, 3, locked=True)/; s/^ENDING_WAIT = .*/ENDING_WAIT = 2/'"${2:+; $2}" "$1/scripts/app_autoupdate.py"
}
quick_tree "$WORK/quick"
check "the quick copy has the short limits" bash -c 'grep -q "sh(recipe, 3, locked=True)" "$0" && grep -qx "ENDING_WAIT = 2" "$0"' "$WORK/quick/scripts/app_autoupdate.py"
quick="bash $WORK/quick/scripts/apps-autoupdate.sh"
# fresh: both automatic, nothing noted
fresh() {
  local i
  gone_all; : > "$CALLS"; : > "$NOTES"
  rm -f "$HS_STATE_DIR/apps-autoupdate.json" "$WORK/labels" "$WORK"/kill-* "$WORK/linger"
  for i in pelican-panel pelican-wings; do printf 'app = "%s"\npolicy = "automatic"\n' "$i" > "$HS_STATE_DIR/apps/$i.toml"; done
}
free_again() { bash "$LIB" run pelican-panel pelican-wings -- true; }
back="${both_snapshots}pkg update pelican --yes,recipe pelican,${both_restores}"

fresh
OUT=$(HS_AUTOUPDATE_NOW=04:00 $quick 2>&1)
check_eq "a recipe over its time: its processes have run" 2 "$(wc -l < "$PIDS" | tr -d ' ')"
check_eq "... none of them is left" 0 "$(alive)"
check_eq "... nothing is restored while one runs" 0 "$(calls restore-over-a-running-step)"
check_eq "... then both are restored" "$back" "$(changes)"
check_eq "... as a failure of the recipe" 1 "$(grep -c 'failed: pelican: its recipe failed' <<<"$OUT")"
check "... and the locks are free" free_again

# processes that cannot be ended (this copy's signals do nothing)
quick_tree "$WORK/stuck" 's/os.kill(pid, number)/None/'
check "the stuck copy sends no signal" bash -c '! grep -q "os.kill(pid, number)" "$0"' "$WORK/stuck/scripts/app_autoupdate.py"
fresh
OUT=$(HS_AUTOUPDATE_NOW=04:00 timeout 90 bash "$WORK/stuck/scripts/apps-autoupdate.sh" 2>&1)
check_eq "a step that cannot be ended: nothing is restored or rolled back over it" "${both_snapshots}pkg update pelican --yes,recipe pelican," "$(changes)"
check_eq "... one message" 1 "$(wc -l < "$NOTES" | tr -d ' ')"
check_eq "... that says it may still run" 1 "$(said 'could not be ended and may still be running')"
check_eq "... that nothing was put back" 1 "$(said 'Nothing was put back')"
check_eq "... and names the instances and the snapshot" 1 "$(said 'pelican-panel and pelican-wings and their snapshot autoupdate-')"
check_eq "... never that it was put back as it was" 0 "$(said 'put back as it was')"
check_eq "... both are on notify" "notify notify" "$(policy pelican-panel) $(policy pelican-wings)"
gone_all

# cut_off <what>: after a run that ended in the middle
cut_off() {
  printf "DEBUG %s
" "$OUT"; sed "s/^/DEBUGNOTE /" "$NOTES"
  check_eq "$1: nothing is restored or rolled back" 0 "$(grep -cE -- '--restore|pkg rollback' "$CALLS")"
  check_eq "$1: one message" 1 "$(wc -l < "$NOTES" | tr -d ' ')"
  check_eq "$1: that the update was cut off" 1 "$(said 'pelican 1.1.0 was cut off')"
  check_eq "$1: never that nothing changed" 0 "$(said 'Nothing was changed')"
  check_eq "$1: both are on notify" "notify notify" "$(policy pelican-panel) $(policy pelican-wings)"
  check_eq "$1: the printed line says it" 1 "$(grep -c 'failed: pelican: the update was cut off' <<<"$OUT")"
}
label_of() { sed -n "s/^$1 //p" "$WORK/labels"; }

# interrupted <signal>: a run in a process group of its own, as at a terminal; the signal goes to the whole group during the recipe
interrupted() {
  local pid
  fresh
  python3 -c 'import os, signal, sys; os.setsid(); signal.signal(signal.SIGINT, signal.SIG_DFL); os.execvp(sys.argv[1], sys.argv[1:])' \
    env HS_AUTOUPDATE_NOW=04:00 bash "$WORK/tree/scripts/apps-autoupdate.sh" > "$WORK/cut.out" 2>&1 &
  pid=$!
  for _ in {1..150}; do [ "$(wc -l < "$PIDS" | tr -d ' ')" != 2 ] || break; sleep 0.1; done
  check_eq "SIG$1: the recipe runs" 2 "$(alive)"
  kill -s "$1" -- "-$pid"
  for _ in {1..450}; do kill -0 "$pid" 2>/dev/null || break; sleep 0.1; done     # a stop gives the step 20 s before SIGKILL
  check "SIG$1: the run ends" bash -c '! kill -0 "$0" 2>/dev/null' "$pid"
  OUT=$(cat "$WORK/cut.out")
  check_eq "SIG$1: no process of the recipe is left" 0 "$(alive)"
  check "SIG$1: the locks are free" free_again
}
sed -i 's/^ENDING_WAIT = .*/ENDING_WAIT = 2/' "$WORK/tree/scripts/app_autoupdate.py"
interrupted INT     # Ctrl-C of a person's run: the locked step is in a session of its own, so the run has to end it
cut_off "Ctrl-C"
for i in pelican-panel pelican-wings; do check_eq "Ctrl-C: the message names the snapshot of $i" 1 "$(said "$i: $(label_of "$i")")"; done
interrupted TERM
cut_off "TERM to the run"

# the second half is killed (out of memory): the first half reports
fresh; : > "$WORK/kill-at-snapshot-pelican-wings"
OUT=$(HS_AUTOUPDATE_NOW=04:00 $A 2>&1)
cut_off "killed at the second snapshot"
check_eq "... it names the snapshot that was taken" 1 "$(said "pelican-panel: $(label_of pelican-panel)")"
check_eq "... and the one that was being made" 1 "$(said 'A snapshot of pelican-wings was being made')"
# the next time: the old snapshot is still there, and its name is not taken again
sleep 1; rm -f "$WORK"/kill-*; : > "$CALLS"; : > "$NOTES"
for i in pelican-panel pelican-wings; do printf 'app = "%s"\npolicy = "automatic"\n' "$i" > "$HS_STATE_DIR/apps/$i.toml"; done
printf '#!/usr/bin/env bash\necho "recipe $*" >> "%s"\n' "$CALLS" > "$WORK/recipe"
OUT=$(HS_AUTOUPDATE_NOW=04:00 $A 2>&1)
check_eq "the next run takes its snapshots although the old one is there" 1 "$(grep -c 'updated: pelican' <<<"$OUT")"
check_eq "... without a word that nothing was changed" 0 "$(said 'Nothing was changed')"

# killed, and the command it started runs on and keeps the lock
fresh; : > "$WORK/kill-at-snapshot-pelican-wings"; : > "$WORK/linger"
OUT=$(HS_AUTOUPDATE_NOW=04:00 $A 2>&1)
check_eq "something runs on: the message says that it may" 1 "$(said 'may still be running')"
check_eq "something runs on: nothing is restored" 0 "$(grep -cE -- '--restore|pkg rollback' "$CALLS")"
gone_all

# killed after both snapshots, in the package update
fresh
cp "$WORK/pkg-way-back.kept" "$WORK/pkg-way-back"
sed -i '1a case "$*" in "update pelican --yes") kill -9 $PPID; exit 0 ;; esac' "$WORK/pkg-way-back"
OUT=$(HS_AUTOUPDATE_NOW=04:00 $A 2>&1)
cut_off "killed in the package update"
for i in pelican-panel pelican-wings; do check_eq "... it names the snapshot of $i" 1 "$(said "$i: $(label_of "$i")")"; done

# ended before any snapshot was done: that is no cut-off update
cp "$WORK/pkg-way-back.kept" "$WORK/pkg-way-back"
fresh; : > "$WORK/kill-at-snapshot-pelican-panel"
OUT=$(HS_AUTOUPDATE_NOW=04:00 $A 2>&1)
check_eq "killed in the first snapshot: says what happened" 1 "$(grep -c 'error: pelican: the update ended while the first snapshot was being made; the app was not updated' <<<"$OUT")"
check_eq "... no message, both stay automatic, nothing else ran" "0 automatic automatic ct pelican-panel --snapshot," "$(wc -l < "$NOTES" | tr -d ' ') $(policy pelican-panel) $(policy pelican-wings) $(changes)"
fresh
sed -i '1a if [ "$1" = show ] && grep -qa -- --apply /proc/$PPID/cmdline; then kill -9 $PPID; exit 0; fi' "$WORK/pkg-way-back"
OUT=$(HS_AUTOUPDATE_NOW=04:00 $A 2>&1)
check_eq "killed before the first snapshot: says what happened" 1 "$(grep -c 'error: pelican: the update ended before its first snapshot; the app was not changed' <<<"$OUT")"
check_eq "... no message, both stay automatic, nothing ran" "0 automatic automatic " "$(wc -l < "$NOTES" | tr -d ' ') $(policy pelican-panel) $(policy pelican-wings) $(changes)"

# a step that ends and leaves a process behind: it is ended before anything else happens
# leaving <exit status of the recipe> <where the leftover writes>: a recipe that leaves one process, which ignores TERM and keeps the locks
leaving() {
  cat > "$WORK/recipe" <<F
#!/usr/bin/env bash
echo "recipe \$*" >> "$CALLS"
bash -c 'trap "" TERM; echo \$\$ >> "$PIDS"; exec sleep 60' $2 &
for _ in {1..100}; do [ ! -s "$PIDS" ] || break; sleep 0.1; done
exit $1
F
}
cp "$WORK/pkg-way-back.kept" "$WORK/pkg-way-back"
# the rollback of the package notes what still runs, as the restore does
sed -i "1a case \"\$*\" in \"rollback pelican\") for p in \$(cat \"$PIDS\" 2>/dev/null); do s=\$(sed 's/.*) //' /proc/\$p/stat 2>/dev/null) || continue; [ \"\${s%% *}\" = Z ] || echo restore-over-a-running-step >> \"$CALLS\"; done ;; esac" "$WORK/pkg-way-back"
for where in '>/dev/null 2>\&1' ''; do
  what="a failed recipe leaves a process${where:+ that holds no output}"
  fresh; leaving 1 "${where//\\/}"
  OUT=$(HS_AUTOUPDATE_NOW=04:00 timeout 90 bash "$WORK/tree/scripts/apps-autoupdate.sh" 2>&1)
  check_eq "$what: it has run" 1 "$(wc -l < "$PIDS" | tr -d ' ')"
  check_eq "$what: it is ended" 0 "$(alive)"
  check_eq "$what: nothing is restored or rolled back while it runs" 0 "$(calls restore-over-a-running-step)"
  check_eq "$what: then both are restored" "$back" "$(changes)"
  check_eq "$what: reported as the recipe's failure" 1 "$(grep -c 'failed: pelican: its recipe failed' <<<"$OUT")"
  check "$what: the locks are free" free_again
done
fresh; leaving 0 '>/dev/null 2>&1'
OUT=$(HS_AUTOUPDATE_NOW=04:00 timeout 90 bash "$WORK/tree/scripts/apps-autoupdate.sh" 2>&1)
check_eq "a recipe that ends well and leaves a process: it is ended" 0 "$(alive)"
check_eq "... and the app is updated" 1 "$(grep -c 'updated: pelican' <<<"$OUT")"
fresh; leaving 1 '>/dev/null 2>&1'
OUT=$(HS_AUTOUPDATE_NOW=04:00 timeout 90 bash "$WORK/stuck/scripts/apps-autoupdate.sh" 2>&1)
check_eq "a left process that cannot be ended: nothing is restored or rolled back" "${both_snapshots}pkg update pelican --yes,recipe pelican," "$(changes)"
check_eq "... and the message says that it may still run" 1 "$(said 'could not be ended and may still be running (processes [0-9]')"
gone_all

# a stop of the service: systemd gives it 90 s, so every part of the way out has a limit of its own, well inside that
limits=$(python3 -c 'import sys; sys.path.insert(0, sys.argv[1]); import app_autoupdate as a
print(a.STOP_TERM_WAIT + a.STOP_KILL_WAIT, a.STOP_APPLY_WAIT, a.STOP_APPLY_WAIT + a.STOP_REAP_WAIT + a.STOP_CHECK_TIME + a.STOP_NOTIFY_TIME)' "$SCRIPTS")
read -r step_limit apply_limit all_limit <<<"$limits"
check "the first half waits longer than the second half needs to end its step ($step_limit < $apply_limit)" test "$step_limit" -lt "$apply_limit"
check "all parts together stay well inside 90 s ($all_limit)" test "${all_limit:-99}" -le 75
# and it holds with the real limits: a step that ignores TERM, and a push message that hangs
fresh
cp "$WORK/notify" "$WORK/notify.kept"
printf '#!/usr/bin/env bash\necho "$*" >> "%s"\necho $$ >> "%s"\nexec sleep 150\n' "$NOTES" "$WORK/notify.pid" > "$WORK/notify"
printf '#!/usr/bin/env bash\necho "recipe $*" >> "%s"\nbash -c '\''trap "" TERM; echo $$ >> "%s"; exec sleep 150'\'' &\nbash -c '\''trap "" TERM; echo $$ >> "%s"; exec sleep 150'\'' &\nwait\n' "$CALLS" "$PIDS" "$PIDS" > "$WORK/recipe"
python3 -c 'import os, sys; os.setsid(); os.execvp(sys.argv[1], sys.argv[1:])' env HS_AUTOUPDATE_NOW=04:00 $A > "$WORK/cut.out" 2>&1 &
pid=$!
for _ in {1..150}; do [ "$(wc -l < "$PIDS" | tr -d ' ')" != 2 ] || break; sleep 0.1; done
start=$SECONDS
kill -s TERM -- "-$pid"
for _ in {1..1000}; do kill -0 "$pid" 2>/dev/null || break; sleep 0.1; done
took=$((SECONDS - start))
check "a stop with a step that ignores TERM and a hanging push ends in time (${took}s)" test "$took" -le 75
check_eq "... the message was begun" 1 "$(said 'pelican 1.1.0 was cut off')"
check_eq "... and the step is gone" 0 "$(alive)"
check_eq "... both are on notify" "notify notify" "$(policy pelican-panel) $(policy pelican-wings)"
kill "$(head -n1 "$WORK/notify.pid")" 2>/dev/null || true
kill -9 -- "-$pid" 2>/dev/null || true
cp "$WORK/notify.kept" "$WORK/notify"

# the lock is asked honestly also during a pool change, when a timer's own take would end quietly
fresh
cp "$WORK/pkg-way-back.kept" "$WORK/pkg-way-back"
cat > "$WORK/recipe" <<F
#!/usr/bin/env bash
echo "recipe \$*" >> "$CALLS"
echo \$\$ >> "$PIDS"
: > "$HS_LOCK_ADMIN"
kill -9 \$PPID
exec sleep 60
F
OUT=$(HS_CALLER=timer HS_AUTOUPDATE_NOW=04:00 timeout 90 $A 2>&1)
check_eq "a timer during a pool change, something runs on: the message says that it may" 1 "$(said 'may still be running')"
rm -f "$HS_LOCK_ADMIN"
gone_all
for f in ct recipe pkg-way-back health; do cp "$WORK/$f.kept" "$WORK/$f"; done
fresh

# without the lock the second half does not run, however it is called
: > "$CALLS"
OUT=$(bash "$SCRIPTS/apps-autoupdate.sh" --apply pelican pelican-panel pelican-wings 2>&1)
check_eq "--apply without the lock: nothing changes" "" "$(changes)"

# the window also holds for the apps that still wait their turn: two apps, and the window closes in the first one's recipe
cat > "$WORK/incus.plain" <<F
#!/usr/bin/env bash
case "\$1 \$2" in
  "list -f") printf 'good\npelican-panel\npelican-wings\n' ;;
  "exec "*) cat "$WORK/run-\$2" ;;
  *) exit 1 ;;
esac
F
cat > "$WORK/pkg-way-back.plain" <<F
#!/usr/bin/env bash
echo "pkg \$*" >> "$CALLS"
case "\$1" in
  market) for a in good pelican; do printf '%s\trecipe\tofficial\t1.1.0\t1.0.0\tupdate\tno\tgeneric\t%s\n' \$a \$a; done ;;
  show) printf 'status\tok\nname\t%s\nrepo\tofficial\nversion\t1.1.0\napp_version\t1.1.0\n' "\$2" ;;
  update) case "\$*" in *--yes*) exit 0 ;; esac; exit 1 ;;
esac
F
printf '#!/usr/bin/env bash\necho "recipe $*" >> "%s"\necho 01:00-02:00 > "%s"\n' "$CALLS" "$window" > "$WORK/recipe"
echo 1.0.0 > "$WORK/run-good"
# turns <HS_CALLER>: one run with both apps automatic, in an open window
turns() {
  local i
  : > "$CALLS"; : > "$NOTES"; rm -f "$window" "$HS_STATE_DIR/apps-autoupdate.json"
  for i in good pelican-panel pelican-wings; do printf 'app = "%s"\npolicy = "automatic"\n' "$i" > "$HS_STATE_DIR/apps/$i.toml"; done
  OUT=$(HS_CALLER=$1 HS_AUTOUPDATE_NOW=04:00 $A 2>&1)
}
turns timer
check_eq "timer: the app already being updated is finished" 1 "$(grep -c 'updated: good' <<<"$OUT")"
check_eq "timer: the one whose turn comes after the window closed is not started" 1 "$(grep -c 'skip: pelican: the update window has closed' <<<"$OUT")"
check_eq "timer: nothing of it is changed" 0 "$(grep -cE '^(ct pelican|pkg update pelican --yes|recipe pelican)' "$CALLS")"
check_eq "timer: it stays automatic, without a message" "automatic automatic 0" "$(policy pelican-panel) $(policy pelican-wings) $(wc -l < "$NOTES" | tr -d ' ')"
turns ""
check_eq "a person: the window is asked at the start only, both are updated" 2 "$(grep -c 'updated: ' <<<"$OUT")"
rm -f "$window"
finish
