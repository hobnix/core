#!/usr/bin/env bash
# hs sys users plan|start: the Rust changes (rust:users, hobnix_core::ops "users lock|unlock|flush|membership|user-edit|group-edit") and user-change.sh side by side,
# with the same fake pdbedit, getent and incus on both, for the local back end and for the domain. The contract of the rows is stdout and
# the exit code: for plan both must be the same byte for byte, the `command` line included (it names the script and its words as the script
# writes them). Every other action of the script, and every call these four actions do not take in their plain shape, is handed to the script
# by the program: those are compared too, and must be the same. start gives `status started` and a unit; the job it starts is run here by a
# stand-in for systemd-run, and the tools it calls (smbpasswd, gpasswd, net, incus exec) are written down and compared with what the script's
# own job calls (manage-users.sh and its `apply`, run here for the same words); for the edits that includes what ldbmodify is given.
# Not compared: the records of the jobs (the script's job runs `manage-users.sh`, the program's runs the change itself).
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix. Without one, or off Linux, the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "${CARGO_TARGET_DIR:-$root/rust/target}/debug/hobnix" "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_INCUS HS_DC HS_USERS_BACKEND HS_MANAGE_USERS HS_REQUEST_ID HS_GUIDED_TTY
export HOBNIX_BIN=$bin HS_LANG=en HS_PLAIN=1 LC_ALL=C HS_MACHINE_FILE=$WORK/machine.toml HS_STATE_DIR=$WORK/state HS_SCRIPTS=$SCRIPTS HS_JOBS_DIR=$WORK/jobs HS_ILOCK_DIR=$WORK/locks HS_LOCK=$WORK/bulk.lock HS_LOCK_ADMIN=$WORK/bulk.admin HS_ADMIN_USER_FILE=$WORK/admin-user HS_RUN_DIR=$WORK/run WORK
mkdir -p "$WORK/bin" "$WORK/state" "$WORK/jobs" "$WORK/locks" "$WORK/run"
printf 'hostName = "h"\n' > "$WORK/machine.toml"
echo adminuser > "$WORK/admin-user"

# fakes: the answers are files of the test; every change is written down in $WORK/calls
cat > "$WORK/bin/pdbedit" <<'FAKE'
#!/usr/bin/env bash
cat "$WORK/pdb"
FAKE
cat > "$WORK/bin/getent" <<'FAKE'
#!/usr/bin/env bash
f=$WORK/$1; [ -f "$f" ] || exit 2
if [ $# -eq 1 ]; then cat "$f"; exit 0; fi
grep -m1 "^$2:" "$f" || exit 2
FAKE
for tool in gpasswd net usermod userdel groupadd; do
  cat > "$WORK/bin/$tool" <<'FAKE'
#!/usr/bin/env bash
echo "$(basename "$0") $*" >> "$WORK/calls"
FAKE
done
# useradd: the account exists from now on (the groups of a new user are checked against it by the script's own job)
cat > "$WORK/bin/useradd" <<'FAKE'
#!/usr/bin/env bash
echo "$(basename "$0") $*" >> "$WORK/calls"
echo "${*: -1}:x:2100:100::/var/empty:/test/nologin" >> "$WORK/passwd"
FAKE
# smbpasswd: what it is given on its input is written down too (the password of a new login, twice)
cat > "$WORK/bin/smbpasswd" <<'FAKE'
#!/usr/bin/env bash
{ echo "$(basename "$0") $*"; cat; } >> "$WORK/calls"
[ "$1 $2" != "-s -a" ] || printf 'Unix username:        %s\nAccount Flags:        [U          ]\n---------------\n' "$3" >> "$WORK/pdb"
FAKE
cat > "$WORK/bin/incus" <<'FAKE'
#!/usr/bin/env bash
case "$1" in
  list)
    case " $* " in
      *" json "*) cat "$WORK/instances.json" ;;
      *"^"*) grep -m1 "^$(sed -n 's/^\^\(.*\)\$$/\1/p' <<<"$2") " "$WORK/instances.csv" | cut -d' ' -f2 ;;
      *) cut -d' ' -f1 "$WORK/instances.csv" ;;
    esac ;;
  exec)
    inst=$2; shift 2; [ "$1" != -t ] || shift; shift
    case "$*" in
      ldbsearch*objectCategory*) cat "$WORK/people.$inst" ;;
      ldbsearch*"objectClass=group"*) cat "$WORK/groups.$inst" ;;
      ldbmodify*|*setpassword*) { echo "incus exec $inst -- $*"; cat; } >> "$WORK/calls" ;;
      *"user create"*) { echo "incus exec $inst -- $*"; cat; } >> "$WORK/calls"
        printf '\ndn: CN=%s,CN=Users,DC=home,DC=lan\nsAMAccountName: %s\nuserAccountControl: 512\nprimaryGroupID: 513\n' "$4" "$4" >> "$WORK/people.$inst" ;;
      *) echo "incus exec $inst -- $*" >> "$WORK/calls" ;;
    esac ;;
esac
FAKE
# systemd-run: the unit runs at once; the program's job gets the settings of the test
cat > "$WORK/bin/systemd-run" <<'FAKE'
#!/usr/bin/env bash
extra=(); creds=""
while [ $# -gt 0 ]; do case "$1" in
  --setenv=*) extra+=("${1#--setenv=}") ;;
  --property=LoadCredential=*) v=${1#--property=LoadCredential=}; [ -n "$creds" ] || { creds=$(mktemp -d "$WORK/creds.XXXXXX"); extra+=("CREDENTIALS_DIRECTORY=$creds"); }; cp "${v#*:}" "$creds/${v%%:*}" ;;
  --) shift; break ;; esac; shift; done
echo "systemd-run $*" >> "$WORK/runs"
env "${extra[@]}" "HS_USERS_BACKEND=$(cat "$WORK/backend")" "HS_MACHINE_FILE=$WORK/machine.toml" "HS_STATE_DIR=$WORK/state" "HS_SCRIPTS=$HS_SCRIPTS" \
  "HS_ILOCK_DIR=$WORK/locks" "HS_LOCK=$WORK/bulk.lock" "HS_LOCK_ADMIN=$WORK/bulk.admin" "HS_ADMIN_USER_FILE=$WORK/admin-user" "$@" >/dev/null 2>"$WORK/unit.err" || true
[ -z "$creds" ] || rm -rf "$creds"
FAKE
# the program clears the environment of what it starts: the fakes carry the folder of the test in their text
sed -i "s#\$WORK#$WORK#g; s#\$HS_SCRIPTS#$HS_SCRIPTS#g" "$WORK"/bin/*
chmod +x "$WORK"/bin/*
export PATH=$WORK/bin:$PATH

answer() {   # answer <side> <command...>
  local side=$1 rc=0; shift
  timeout 60 "$@" </dev/null >"$WORK/$side.out" 2>"$WORK/$side.err" || rc=$?
  echo "$rc" > "$WORK/$side.rc"
}
both() {   # both <what> <verb> <name> <action> [options...]: the script and the program
  local what=$1; shift
  answer sh bash "$SCRIPTS/user-change.sh" "$@"
  answer rs "$bin" users "$@"
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.rc" "$WORK/rs.rc"; then pass "same: $what"
  else fail "differs: $what: sh rc $(cat "$WORK/sh.rc") $(cat -A "$WORK/sh.out" | head -c 900) | rs rc $(cat "$WORK/rs.rc") $(cat -A "$WORK/rs.out" | head -c 900) $(head -c 300 "$WORK/rs.err")"; fi
}

both_in() {   # both_in <what> <input> <args...>: as both, with this text on standard input (a start that is refused before its job)
  local what=$1 input=$2; shift 2
  printf '%b' "$input" | timeout 60 bash "$SCRIPTS/user-change.sh" "$@" >"$WORK/sh.out" 2>/dev/null; echo "${PIPESTATUS[1]}" > "$WORK/sh.rc"
  printf '%b' "$input" | timeout 60 "$bin" users "$@" >"$WORK/rs.out" 2>/dev/null; echo "${PIPESTATUS[1]}" > "$WORK/rs.rc"
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.rc" "$WORK/rs.rc"; then pass "same: $what"
  else fail "differs: $what: sh rc $(cat "$WORK/sh.rc") $(cat -A "$WORK/sh.out" | head -c 900) | rs rc $(cat "$WORK/rs.rc") $(cat -A "$WORK/rs.out" | head -c 900)"; fi
}

echo "-- the local back end"
export HS_USERS_BACKEND=local; echo local > "$WORK/backend"
cat > "$WORK/passwd" <<'EOF'
root:x:0:0:root:/root:/bin/sh
adminuser:x:1000:100:Admin:/home/adminuser:/bin/zsh
anna:x:2000:100:Anna A,,,:/var/empty:/test/nologin
bob:x:2001:100::/var/empty:/test/nologin
EOF
cat > "$WORK/group" <<'EOF'
users:x:100:
staff:x:2000:anna
kids:x:2001:
EOF
cat > "$WORK/pdb" <<'EOF'
Unix username:        adminuser
Account Flags:        [U          ]
---------------
Unix username:        anna
Account Flags:        [U          ]
---------------
Unix username:        bob
Account Flags:        [DU         ]
EOF
both "plan lock" plan anna lock
both "plan unlock" plan bob unlock
both "plan lock of the admin" plan adminuser lock
both "plan unlock of the admin" plan adminuser unlock
both "plan lock of nobody" plan nobody lock
both "plan flush" plan "" flush
both "plan flush with a name" plan whoever flush
both "plan membership" plan anna membership --change anna:staff=remove --change bob:kids=add
both "plan membership, a wrong form" plan anna membership --change anna
both "plan membership, a second mode" plan anna membership --change anna:staff=maybe
both "plan membership, an unknown user" plan anna membership --change nobody:staff=add
both "plan membership, an unknown group" plan anna membership --change anna:nope=add
both "plan membership, a good change and then a bad one" plan anna membership --change anna:staff=add --change anna:nope=add
both "plan membership, other case" plan anna membership --change ANNA:Staff=add
both "plan membership without a change: needs" plan anna membership
both "plan lock with --confirm" plan anna lock --confirm anna
both "plan group-add" plan newgrp group-add
both "plan group-add, a name with a capital" plan Newgrp group-add
both "plan group-add, a name with a space" plan "new grp" group-add
both "plan group-add, a name of 32 letters" plan "$(printf 'a%.0s' $(seq 1 32))" group-add
both "plan group-add, a name of 33 letters" plan "$(printf 'a%.0s' $(seq 1 33))" group-add
both "plan group-add, a name that starts with a digit" plan 1grp group-add
both "plan group-add, a group of the shares that exists" plan staff group-add
both "plan group-add, a Unix group that exists" plan users group-add
both "plan group-add with --confirm" plan newgrp group-add --confirm x
both "plan group-add with an access (the script's)" plan newgrp group-add --access docs=read
both "plan group-add with an option of another action" plan newgrp group-add --full X
both "plan group-add, a name that is not ASCII" plan "gruppé" group-add
both "plan user-add" plan newbie user-add
both "plan user-add with a full name" plan newbie user-add --full "New Bee"
both "plan user-add with groups, in their order" plan newbie user-add --full "New Bee" --group staff --group kids
both "plan user-add, a group in other case" plan newbie user-add --group STAFF
both "plan user-add, a group that is not there" plan newbie user-add --group nope --group staff
both "plan user-add, the same group twice" plan newbie user-add --group staff --group staff
both "plan user-add, a login that exists" plan anna user-add
both "plan user-add, a login with capitals" plan Newbie user-add
both "plan user-add, a login with a dot" plan new.bie user-add
both "plan user-add, a login with 31 letters" plan "$(printf 'a%.0s' $(seq 1 31))" user-add
both "plan user-add, a login with 32 letters" plan "$(printf 'a%.0s' $(seq 1 32))" user-add
both "plan user-add, a bad full name" plan newbie user-add --full "-New"
both "plan user-add, an empty full name" plan newbie user-add --full ""
both "plan user-add with --confirm" plan newbie user-add --confirm x
both "plan user-add with an option of another action" plan newbie user-add --mail a@b.lan
both "plan user-add, a group with a character that is not ASCII" plan newbie user-add --group "Gruppé"
both_in "start user-add without input" "" start newbie user-add
both_in "start user-add, a login that exists" "pw\n" start anna user-add
both_in "start user-add, a group that is not there" "pw\n" start newbie user-add --group nope
both "plan password" plan anna password
both "plan password of the admin" plan adminuser password
both "plan password of nobody" plan nobody password
both "plan password with --confirm" plan anna password --confirm anna
both "plan password with an option of another action" plan anna password --full X
both_in "start password without input" "" start nobody password
both_in "start password, a user that is not there" "pw\n" start nobody password
both_in "start password without a line" "" start anna password
both_in "start password, an empty line" "\npw\n" start anna password
both_in "start password, a line without its end" "pw" start anna password
echo "-- what the program hands to the script"
both "plan user-edit, the full name" plan anna user-edit --full "Anna Muster"
both "plan user-edit, the full name cleared" plan anna user-edit --full -
both "plan user-edit, an email: only with a domain" plan anna user-edit --mail a@b.lan
both "plan user-edit, a name and a description: only with a domain" plan anna user-edit --full Anna --description x
both "plan user-edit, an unknown user" plan nobody user-edit --full Nobody
both "plan user-edit, an invalid full name" plan anna user-edit --full "-Anna"
both "plan user-edit, a full name that is too long" plan anna user-edit --full "$(printf 'a%.0s' $(seq 1 65))"
both "plan user-edit, the same option twice" plan anna user-edit --full One --full Two
both "plan user-edit, nothing to change" plan anna user-edit
both "plan user-edit, a value that is not ASCII" plan anna user-edit --full "Änna"
both "plan user-edit, a value with the word of the note" plan anna user-edit --full "--full"
both "plan user-edit, an option without a value" plan anna user-edit --full
both "plan group-edit, a description: only with a domain" plan staff group-edit --description "the staff"
both "plan group-edit, a full name is for users" plan staff group-edit --full x
both "plan password" plan anna password
both "plan an unknown action" plan anna frobnicate
both "plan lock with an option of another action" plan anna lock --group staff
both "plan lock with an unknown option" plan anna lock --evil x
both "plan lock without a name" plan "" lock
both "plan with a name that has a tab" plan $'an\tna' lock
both "plan user-delete (red)" plan anna user-delete
both "usage" nonsense

echo "-- the domain"
export HS_USERS_BACKEND=ad; echo ad > "$WORK/backend"
printf '[{"name":"dc1","type":"container","status":"Running","expanded_devices":{}}]\n' > "$WORK/instances.json"
printf 'dc1 RUNNING\n' > "$WORK/instances.csv"
cat > "$WORK/people.dc1" <<'EOF'
dn: CN=Anna A,CN=Users,DC=home,DC=lan
sAMAccountName: anna
displayName: Anna A
userAccountControl: 512
primaryGroupID: 513

dn: CN=Administrator,CN=Users,DC=home,DC=lan
sAMAccountName: Administrator
userAccountControl: 512
primaryGroupID: 513
EOF
cat > "$WORK/groups.dc1" <<'EOF'
dn: CN=Family,CN=Users,DC=home,DC=lan
sAMAccountName: Family
member: CN=Anna A,CN=Users,DC=home,DC=lan

dn: CN=Domain Users,CN=Users,DC=home,DC=lan
sAMAccountName: Domain Users

dn: CN=Domain Admins,CN=Users,DC=home,DC=lan
sAMAccountName: Domain Admins
member: CN=Administrator,CN=Users,DC=home,DC=lan
EOF
both "plan lock" plan anna lock
both "plan lock in other case" plan ANNA lock
both "plan lock of Administrator" plan administrator lock
both "plan unlock of Administrator" plan Administrator unlock
both "plan lock of nobody" plan nobody lock
both "plan flush" plan "" flush
both "plan membership" plan anna membership --change anna:Family=remove --change Administrator:Family=add
both "plan group-add" plan "New Group" group-add
both "plan group-add, a single word" plan newgrp group-add
both "plan group-add, a name with a character that is not allowed" plan "New;Group" group-add
both "plan group-add, a name that starts with a space" plan " Group" group-add
both "plan group-add, a name of 63 characters" plan "$(printf 'a%.0s' $(seq 1 63))" group-add
both "plan group-add, a name of 64 characters" plan "$(printf 'a%.0s' $(seq 1 64))" group-add
both "plan group-add, a group that exists" plan Family group-add
both "plan group-add, a group that exists in other case" plan FAMILY group-add
both "plan group-add with an access (the script's)" plan "New Group" group-add --access docs=read
both "plan user-add" plan newbie user-add
both "plan user-add with a full name and groups" plan newbie user-add --full "New Bee Third" --group Family --group "Domain Admins"
both "plan user-add, Domain Users is no choice" plan newbie user-add --group "Domain Users"
both "plan user-add, Domain Users in other case" plan newbie user-add --group Family --group "DOMAIN users"
both "plan user-add, a group that is not there" plan newbie user-add --group Nope
both "plan user-add, a login that exists" plan anna user-add
both "plan user-add, a login that exists in other case" plan ANNA user-add
both "plan user-add, a login with capitals" plan Newbie user-add
both "plan user-add, a login with a dot" plan new.bie user-add
both "plan user-add, a login with 21 letters" plan "$(printf 'a%.0s' $(seq 1 21))" user-add
both "plan user-add, a login with 20 letters" plan "$(printf 'a%.0s' $(seq 1 20))" user-add
both "plan user-add, a bad full name" plan newbie user-add --full "New;Bee"
both_in "start user-add, Domain Users is no choice" "pw\n" start newbie user-add --group "Domain Users"
both_in "start user-add without input" "" start newbie user-add
both "plan password" plan anna password
both "plan password in other case" plan ANNA password
both "plan password of nobody" plan nobody password
both_in "start password, a user that is not there" "pw\n" start nobody password
both_in "start password without a line" "" start anna password
both "plan membership into Domain Users" plan anna membership --change anna:"Domain Users"=add
both "plan membership: Administrator out of Domain Admins" plan anna membership --change Administrator:"Domain Admins"=remove
both "plan membership: Administrator into Domain Admins" plan anna membership --change Administrator:"Domain Admins"=add
both "plan user-edit" plan anna user-edit --full "Anna Muster" --mail anna@home.lan --description "the mother"
both "plan user-edit, other order" plan anna user-edit --description - --mail anna@home.lan
both "plan user-edit, everything cleared" plan ANNA user-edit --full - --mail - --description -
both "plan user-edit, a mail without a name" plan anna user-edit --mail @home.lan
both "plan user-edit, a mail with no at" plan anna user-edit --mail anna.home.lan
both "plan user-edit, a bad full name" plan anna user-edit --full "Anna;"
both "plan user-edit, a description that is too long" plan anna user-edit --description "$(printf 'a%.0s' $(seq 1 256))"
both "plan user-edit, a description of 255 characters" plan anna user-edit --description "$(printf 'a%.0s' $(seq 1 255))"
both "plan user-edit, an unknown user" plan nobody user-edit --full Nobody
both "plan user-edit with --confirm" plan anna user-edit --full Anna --confirm anna
both "plan group-edit" plan Family group-edit --description "the family"
both "plan group-edit, cleared" plan family group-edit --description -
both "plan group-edit, a group the domain needs" plan "Domain Users" group-edit --description x
both "plan group-edit, an unknown group" plan Nope group-edit --description x
both "plan group-edit, a mail is for users" plan Family group-edit --mail a@b.lan
printf '[{"name":"dc1","type":"container","status":"Stopped","expanded_devices":{}}]\n' > "$WORK/instances.json"
printf 'dc1 STOPPED\n' > "$WORK/instances.csv"
both "plan lock, the controller is stopped" plan anna lock
printf '[]\n' > "$WORK/instances.json"; : > "$WORK/instances.csv"
both "plan lock, there is no controller" plan anna lock
both "plan membership, there is no controller" plan anna membership --change anna:Family=add
both "plan user-edit, there is no controller" plan anna user-edit --full Anna
both "plan password, there is no controller" plan anna password
both "plan user-add, there is no controller" plan newbie user-add
both "plan group-add, there is no controller" plan "New Group" group-add
both "plan user-add with a group, there is no controller" plan newbie user-add --group Family
both "plan group-edit, there is no controller" plan Family group-edit --description x
printf '[{"name":"dc1","type":"container","status":"Running","expanded_devices":{}}]\n' > "$WORK/instances.json"
printf 'dc1 RUNNING\n' > "$WORK/instances.csv"

echo "-- start and the job"
shell_calls() {   # shell_calls <command...>: what the tools were asked when the script's job ran this command
  : > "$WORK/calls"
  "$@" </dev/null >/dev/null 2>&1 || true
  cat "$WORK/calls"
}
same_calls() {   # same_calls <what> <the calls the program's job made> <the command of the script's job...>
  local what=$1 mine=$2; shift 2
  check_eq "$what: the same tool calls as the script's job" "$(shell_calls "$@")" "$mine"
}
start_and_run() {   # start_and_run <what> <args...>: the program starts the job, which runs at once
  : > "$WORK/calls"; rm -f "$WORK/runs"
  answer rs "$bin" users start "$@"
  check_eq "$1: the answer is started with a unit" "ok" "$(awk -F'\t' 'NR == 1 && $0 == "status\tstarted" { a = 1 } NR == 2 && $1 == "unit" && $2 ~ /^hs-job-/ { b = 1 } END { print (a && b && NR == 2) ? "ok" : "no" }' "$WORK/rs.out")"
  check_eq "$1: exit 0" 0 "$(cat "$WORK/rs.rc")"
}
start_secret() {   # start_secret <name> <password line>: as start_and_run, the password on standard input
  : > "$WORK/calls"; rm -f "$WORK/runs"
  printf '%s\n' "$2" | timeout 60 "$bin" users start "$1" password >"$WORK/rs.out" 2>"$WORK/rs.err"; echo $? > "$WORK/rs.rc"
  check_eq "password of $1: the answer is started with a unit" "ok" "$(awk -F'\t' 'NR == 1 && $0 == "status\tstarted" { a = 1 } NR == 2 && $1 == "unit" && $2 ~ /^hs-job-/ { b = 1 } END { print (a && b && NR == 2) ? "ok" : "no" }' "$WORK/rs.out")"
  check_eq "password of $1: exit 0" 0 "$(cat "$WORK/rs.rc")"
}
script_secret() {   # script_secret <name> <password line>: the calls of the script's job for the same password
  printf %s "$2" > "$WORK/passfile"
  shell_calls bash "$SCRIPTS/user-change.sh" apply-secret password "$1" "$WORK/passfile"
}
no_trace() {   # no_trace <secret>: it is in no record, state, unit setting or file of the jobs, and no password file is left
  check_eq "the password is in no job file, record or unit setting" "" "$(grep -rl -- "$1" "$WORK/jobs" "$WORK/state" "$WORK/runs" "$WORK/rs.out" "$WORK/rs.err" "$WORK/unit.err" 2>/dev/null || true)"
  check_eq "and the program leaves no password file" "" "$(find "$WORK/run" "$WORK"/creds.* -iname '*pass*' 2>/dev/null || true)"
}
world() {   # world save|restore: the fake accounts of the test before and after a user-add made one
  case "$1" in
    save) cp "$WORK/passwd" "$WORK/passwd.orig"; cp "$WORK/pdb" "$WORK/pdb.orig"; cp "$WORK/people.dc1" "$WORK/people.dc1.orig" ;;
    restore) cp "$WORK/passwd.orig" "$WORK/passwd"; cp "$WORK/pdb.orig" "$WORK/pdb"; cp "$WORK/people.dc1.orig" "$WORK/people.dc1" ;;
  esac
}
world save
start_add() {   # start_add <password line> <name> [options...]: the program starts a user-add whose password is on standard input
  : > "$WORK/calls"; rm -f "$WORK/runs"
  printf '%s\n' "$1" | timeout 60 "$bin" users start "$2" user-add "${@:3}" >"$WORK/rs.out" 2>"$WORK/rs.err"; echo $? > "$WORK/rs.rc"
  check_eq "user-add of $2: the answer is started with a unit" "ok" "$(awk -F'\t' 'NR == 1 && $0 == "status\tstarted" { a = 1 } NR == 2 && $1 == "unit" && $2 ~ /^hs-job-/ { b = 1 } END { print (a && b && NR == 2) ? "ok" : "no" }' "$WORK/rs.out")"
}
script_add() {   # script_add <password line> <name> <full> [groups...]: the calls of the script's job for the same words
  printf %s "$1" > "$WORK/passfile"
  shell_calls bash "$SCRIPTS/user-change.sh" apply-secret user-add "$2" "$WORK/passfile" "${@:3}"
}
export HS_USERS_BACKEND=local; echo local > "$WORK/backend"
start_secret anna 'Secret pw 1'
mine=$(cat "$WORK/calls"); no_trace 'Secret pw 1'
check_eq "a local password: the same tool calls as the script's job" "$(script_secret anna 'Secret pw 1')" "$mine"
check_out "and the password went to the input of smbpasswd, twice" "smbpasswd -s -a anna" printf %s "$mine"
check_eq "and it is there twice" 2 "$(grep -c 'Secret pw 1' <<<"$mine")"
start_add 'Add pw 1' newbie --full "New Bee" --group staff --group kids
mine=$(cat "$WORK/calls"); no_trace 'Add pw 1'; world restore
check_eq "a local user-add: the same tool calls as the script's job" "$(script_add 'Add pw 1' newbie "New Bee" staff kids)" "$mine"
world restore
check_out "and the account is made, then the password set" "useradd -K UID_MIN=2000" printf %s "$mine"
check_out "and the groups follow" "gpasswd -a newbie -- kids" printf %s "$mine"
start_add 'Add pw 2' newbie
mine=$(cat "$WORK/calls"); world restore
check_eq "a local user-add without full name and groups" "$(script_add 'Add pw 2' newbie "")" "$mine"
world restore
start_and_run anna lock
same_calls "lock of a local account" "$(cat "$WORK/calls")" bash "$SCRIPTS/manage-users.sh" --disable anna
start_and_run bob unlock
same_calls "unlock of a local account" "$(cat "$WORK/calls")" bash "$SCRIPTS/manage-users.sh" --enable bob
start_and_run anna membership --change anna:staff=remove --change bob:kids=add
same_calls "memberships of local accounts" "$(cat "$WORK/calls")" bash "$SCRIPTS/user-change.sh" apply anna:staff=remove bob:kids=add
check_out "and they are not empty" "gpasswd -d anna -- staff" cat "$WORK/calls"
start_and_run anna user-edit --full "Anna Muster"
same_calls "the full name of a local account" "$(cat "$WORK/calls")" bash "$SCRIPTS/manage-users.sh" --edit user anna --full "Anna Muster"
check_out "and it is not empty" "usermod -c Anna Muster -- anna" cat "$WORK/calls"
start_and_run bob user-edit --full -
same_calls "a cleared full name of a local account" "$(cat "$WORK/calls")" bash "$SCRIPTS/manage-users.sh" --edit user bob --full -
start_and_run newgrp group-add
same_calls "a local group-add" "$(cat "$WORK/calls")" bash "$SCRIPTS/manage-users.sh" --group-add newgrp
check_out "and it is not empty" "groupadd -K GID_MIN=2000 -K GID_MAX=2999 -- newgrp" cat "$WORK/calls"
start_and_run "" flush
same_calls "a flush without a domain" "$(cat "$WORK/calls")" bash "$SCRIPTS/manage-users.sh" --flush
export HS_USERS_BACKEND=ad; echo ad > "$WORK/backend"
start_secret anna 'Secret pw 2'
mine=$(cat "$WORK/calls"); no_trace 'Secret pw 2'
check_eq "a domain password: the same tool calls as the script's job" "$(script_secret anna 'Secret pw 2')" "$mine"
check_out "and the password went to the input of samba-tool" "samba-tool user setpassword anna" printf %s "$mine"
start_add 'Add pw 3' newbie --full "New Bee Third" --group Family
mine=$(cat "$WORK/calls"); no_trace 'Add pw 3'; world restore
check_eq "a domain user-add: the same tool calls as the script's job" "$(script_add 'Add pw 3' newbie "New Bee Third" Family)" "$mine"
check_out "and the name is split into given name and surname" "user create newbie --given-name=New Bee --surname=Third" printf %s "$mine"
world restore
start_add 'Add pw 4' newbie
mine=$(cat "$WORK/calls"); world restore
check_eq "a domain user-add without full name and groups" "$(script_add 'Add pw 4' newbie "")" "$mine"
world restore
start_and_run anna lock
same_calls "lock in the domain" "$(cat "$WORK/calls")" bash "$SCRIPTS/manage-users.sh" --disable anna
start_and_run anna unlock
same_calls "unlock in the domain" "$(cat "$WORK/calls")" bash "$SCRIPTS/manage-users.sh" --enable anna
start_and_run anna membership --change anna:Family=remove
same_calls "membership in the domain, then the flush" "$(cat "$WORK/calls")" bash "$SCRIPTS/user-change.sh" apply anna:Family=remove
check_out "and they are not empty" "samba-tool group removemembers Family anna" cat "$WORK/calls"
start_and_run "New Group" group-add
same_calls "a group-add in the domain" "$(cat "$WORK/calls")" bash "$SCRIPTS/manage-users.sh" --group-add "New Group"
check_out "and it is not empty" "samba-tool group add New Group" cat "$WORK/calls"
start_and_run "" flush
same_calls "a flush in the domain" "$(cat "$WORK/calls")" bash "$SCRIPTS/manage-users.sh" --flush
start_and_run anna user-edit --full "Anna Muster" --mail anna@home.lan --description "the mother"
same_calls "the details of a domain user" "$(cat "$WORK/calls")" bash "$SCRIPTS/manage-users.sh" --edit user anna --full "Anna Muster" --mail anna@home.lan --description "the mother"
check_out "and ldbmodify is given the change" "changetype: modify" cat "$WORK/calls"
start_and_run anna user-edit --mail -
same_calls "a cleared email of a domain user" "$(cat "$WORK/calls")" bash "$SCRIPTS/manage-users.sh" --edit user anna --mail -
start_and_run Family group-edit --description "the family"
same_calls "the description of a domain group" "$(cat "$WORK/calls")" bash "$SCRIPTS/manage-users.sh" --edit group Family --description "the family"
: > "$WORK/calls"
answer rs "$bin" users start administrator lock
check_eq "a refused start gives a refusal and starts nothing" "status	refused" "$(head -n1 "$WORK/rs.out")"
check_eq "and calls no tool" "" "$(cat "$WORK/calls")"

echo "-- the row"
printf '#!/usr/bin/env bash\necho "$*" >> "%s"\n' "$WORK/hobnix-words" > "$WORK/hobnix-words.sh"; chmod +x "$WORK/hobnix-words.sh"
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys users plan anna lock
check_eq "the row runs hobnix users plan <name> <action>" "users plan anna lock" "$(cat "$WORK/hobnix-words" 2>/dev/null)"
finish
