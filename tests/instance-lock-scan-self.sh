#!/usr/bin/env bash
# scripts/dev/instance_lock_scan.py (#1339): fixtures for the ways of naming the program or hiding a change that it reads or refuses.
# No root, no Incus.
# shellcheck disable=SC2016  # the fixtures are shell text and must stay unexpanded
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
if ! command -v python3 >/dev/null 2>&1; then skip "python3 is not installed: instance-lock-scan-self not run"; finish; exit $?; fi
SCAN=$SCRIPTS/dev/instance_lock_scan.py

# one tree per fixture; found <file> <text>: what the scanner says, one "line kind what state" per finding
findings() { sed '$d' | tr -d '\r' | sed 's/^[^:]*://' | tr '\t' ' '; }
found() {
  local d; d=$(mktemp -d "$WORK/f.XXXXXX")
  mkdir -p "$d/$(dirname "$1")"
  printf '%s\n' "$2" > "$d/$1"
  scan --root "$d" --all
}
scan() {   # a crash must not look like "no finding"
  local out; out=$(python3 "$SCAN" "$@") || { echo "the scanner crashed"; return 0; }
  findings <<<"$out"
}
sh_is() { check_eq "$1" "$3" "$(found scripts/x.sh "$2")"; }          # sh_is <what> <script> <findings>
sh_none() { sh_is "$1" "$2" ""; }
py_is() { check_eq "$1" "$3" "$(found scripts/x.py "$2")"; }
nix_is() { check_eq "$1" "$3" "$(found capabilities/c/module.nix "$2")"; }
no() { printf '%s unreadable cannot be read, rewrite it: %s unlocked' "$1" "$2"; }        # no <line> <why>: a refused form
reaches() { no "$1" "a stop word reaches $2, which hands its arguments into an instance"; }  # reaches <line> <function>
through() { no "$1" "a stop word may reach an instance through $2"; }
unread() { printf '%s outside-rule a command inside an instance: %s -' "$1" "$2"; }
begun() { no "$1" "a variable is assigned the program with more words: $2"; }
PIPE='a shell inside an instance takes its code from a pipe or a file'

echo "-- the ways to name the program"
sh_is "the plain word" 'incus start "$ct"' "1 change start unlocked"
sh_is "a variable incus=" 'incus=${HS_INCUS:-incus}
"$incus" stop "$ct"' "2 change stop unlocked"
sh_is "a variable inc=" 'inc=${HS_INCUS:-incus}
$inc delete -f "$ct"' "2 change delete unlocked"
sh_is "a local variable" 'f() { local x inc=${HS_INCUS:-incus} y; "$inc" pause "$1"; }' "1 change pause unlocked"
sh_is "a variable of another name" 'zz=${HS_NESTED_INCUS:-incus}
"${zz}" resume a' "2 change resume unlocked"
sh_is "a variable of a variable" 'a=${HS_INCUS:-incus}
b=$a
"$b" restart c' "3 change restart unlocked"
sh_is "the expansion itself" '"${HS_INCUS:-incus}" delete -f "$id"' "1 change delete unlocked"
sh_is "the unquoted expansion" '${HS_INCUS:-incus} init a b' "1 change init unlocked"
sh_is "a full path" '/run/current-system/sw/bin/incus launch img a' "1 change launch unlocked"
sh_is "a function inc()" 'inc() { "${HS_INCUS:-incus}" "$@"; }
inc start "$ct"
inc list' "2 change start unlocked"
sh_is "a function incus_bin() behind spin" 'incus_bin() { "${HS_INCUS:-incus}" "$@"; }
spin "x" incus_bin stop a' "2 change stop unlocked"
sh_is "a variable incus_bin=" 'incus_bin=${HS_INCUS:-incus}
"$incus_bin" config device remove "$c" d' "2 change config device remove unlocked"
mkdir -p "$WORK/two/scripts/lib"
printf 'zrun() { incus "$@"; }\n' > "$WORK/two/scripts/lib/a.sh"; printf 'zrun start a\n' > "$WORK/two/scripts/b.sh"
check_eq "a function of another file (a sourced library)" "1 change start unlocked" "$(scan --root "$WORK/two")"
sh_none "an exec wrapper (on_dc): its arguments run inside the instance" 'on_dc()  { incus exec "$dc" -- "$@" </dev/null; }
on_dc_t() { incus exec "$dc" -t -- "$@"; }
on_dc samba-tool user create "$u"
on_dc_t smbcontrol "$what" start'
sh_none "a wrapper with its own subcommand" 'inc=${HS_INCUS:-incus}
sam() { local verb=$1; shift; "$inc" exec "$dc" -- samba-tool dns "$verb" -P; }
sam delete x'
sh_is "a wrapper with a change of its own" 'gone() { incus delete -f "$@"; }
gone a' "2 change delete unlocked"

echo "-- a function that hands on in another form is not followed: its definition or its calls are refused"
sh_is "shift, then config" 'f(){ local n=$1; shift; incus config "$@"; }
f a device add x d disk' '1 dynamic config $@ unlocked'
sh_is "shift, then snapshot" 'f(){ shift; incus snapshot "$@"; }
f a create x s' '1 dynamic snapshot $@ unlocked'
sh_is "shift 2, then the whole call" 'f() { shift 2; "${HS_INCUS:-incus}" "$@"; }
f a b stop c' '1 dynamic $@ unlocked'
sh_is "shift, then query: the method may be in the arguments" 'f(){ shift; incus query "$@"; }
f a -X DELETE /1.0/instances/a' '1 dynamic query $@ unlocked'
sh_is "an option that would take the arguments as its value" 'f(){ shift; incus --project "$@"; }' '1 dynamic $@ unlocked'
sh_is "a sliced hand-on to the program"'f(){ incus "${@:2}"; }' '1 dynamic ${@:2} unlocked'
sh_is "shift, then exec: a stop at a call" 'f(){ local c=$1; shift; incus exec "$c" -- "$@"; }
f a reboot
f a true' "$(reaches 2 f)
$(unread 1 '$@')"
sh_is "a body with more than the hand-on" 'f() { note x; incus exec "$c" -- "$@"; }
f reboot' "$(reaches 2 f)
$(unread 1 '$@')"
sh_is "a function that hands on to a forwarding function is followed" 'inc() { incus "$@"; }
dx() { inc exec "$CT" -- "$@"; }
dx reboot
inc stop a' "3 exec-stop reboot unlocked
4 change stop unlocked"

sh_is "an array that holds the program" 'c=("${HS_INCUS:-incus}")
"${c[@]}" start a' "2 change start unlocked"
sh_is "an array that holds a change" 'cmd=(incus stop "$a")' "1 change stop unlocked"

echo "-- a function that checks its arguments first is the checked program"
ICT='ict() {
  ilock_require "$@"
  HS_ILOCK_VIA=1 "${HS_INCUS:-incus}" "$@"
}'
sh_is "its definition is no finding; --all lists its calls as locked, also through a forwarder" "$ICT"'
ict start "$c"
inc() { ict "$@"; }
inc delete a
ict exec c -- reboot' "5 change start locked
7 change delete locked
8 exec-stop reboot locked"
sh_is "what an instance reads from its input is not in the arguments: the check does not cover it" "$ICT"'
ict exec c -- sh <<<"halt"' "5 exec-stop halt unlocked"
sh_is "a plain forwarder of the same name wins over the checked one" "$ICT"'
ict() { incus "$@"; }
ict stop a' "6 change stop unlocked"
# every other shape may run the program without that check, so its definition stays a finding
unchecked() { sh_is "$1" "f() { $2; }" "1 dynamic ${3:-\$@} unlocked"; }   # unchecked <what> <body> [what is found]
unchecked "the check after the program" 'incus "$@"; ilock_require "$@"'
unchecked "no check" 'note x; incus "$@"'
unchecked "a check that may fail without ending it" 'ilock_require "$@" || true; incus "$@"'
unchecked "the program only when the check says no" 'ilock_require "$@" || incus "$@"'
unchecked "a check joined with &&" 'ilock_require "$@" && note x; incus "$@"'
unchecked "the program joined to the check with &&" 'ilock_require "$@" && incus "$@"'
unchecked "a check in the background" 'ilock_require "$@" & incus "$@"'
unchecked "a check in a pipe" 'ilock_require "$@" | incus "$@"'
unchecked "a check in a subshell" '(ilock_require "$@"); incus "$@"'
unchecked "a check in a group that is piped" '{ ilock_require "$@"; } | cat; incus "$@"'
unchecked "a check under a condition" 'if x; then ilock_require "$@"; fi; incus "$@"'
unchecked "a check of other words" 'ilock_require list; incus "$@"'
unchecked "unquoted words, which may differ between two expansions" 'ilock_require $@; incus $@'
unchecked "the arguments changed after the check" 'ilock_require "$@"; shift; incus "$@"'
unchecked "a second run of the program" 'ilock_require "$@"; incus "$@"; incus "$@"'
unchecked "words that were not checked" 'ilock_require "$@"; incus --project p "$@"'
sh_is "a change of its own in place of the checked run" 'f() { ilock_require "$@"; incus delete -f x; }' "1 change delete unlocked"

# the check is only worth what its parts are: they are defined in their library files alone
owned() { no "$1" "$2 is defined or removed outside $3, so a check may not refuse"; }   # owned <line> <name> <owner>
LIB_FILES='scripts/lib/ilock.sh or scripts/lib/incus-targets.sh'
sh_is "another ilock_require" 'ilock_require() { :; }
c() { ilock_require "$@"; incus "$@"; }
c stop web' "$(owned 1 ilock_require "$LIB_FILES")
3 change stop locked"
sh_is "another refuse_code, also a local one" 'f() { refuse_code() { echo; }; }' "$(owned 1 refuse_code scripts/lib/refuse-code.sh)"
sh_is "an alias, the keyword form and unset -f" 'alias ilock_require=true
function ilock_holds { true; }
unset -f ilock_require
alias x=y refuse_code=echo' "$(owned 1 ilock_require "$LIB_FILES")
$(owned 2 ilock_holds "$LIB_FILES")
$(owned 3 ilock_require "$LIB_FILES")
$(owned 4 refuse_code scripts/lib/refuse-code.sh)"
sh_is "the other parts of the check, also in a substitution and in bash -c" 'lock_fd_mode() { :; }
x=$(ilock_targets() { :; })
bash -c "ilock() { shift; }"' "$(owned 1 lock_fd_mode scripts/lib/bulklock.sh)
$(owned 2 ilock_targets "$LIB_FILES")
$(owned 3 ilock "$LIB_FILES")"
check_eq "the library files own them" "" "$(found scripts/lib/ilock.sh 'ilock_require() { :; }')$(found scripts/lib/refuse-code.sh 'refuse_code() { exit 1; }')"
sh_none "other names, and the names as arguments" 'refuse() { exit 1; }; alias ll=ls; unset -f mine; declare -F refuse_code; type ilock_require'

echo "-- systemctl on the units of the daemon, which starts and stops instances"
sh_is "start, stop and the forms that start or stop" 'systemctl start incus.service
systemctl --no-block stop incus.socket
spin x systemctl restart incus-startup.service
systemctl try-restart nginx incus
systemctl reload-or-restart incus.service
systemctl try-reload-or-restart incus.service
systemctl force-reload incus.service
systemctl -s KILL kill incus.service
systemctl disable --now incus.socket
systemctl restart "incus*.socket"' "1 change systemctl start incus.service unlocked
2 change systemctl stop incus.socket unlocked
3 change systemctl restart incus-startup.service unlocked
4 change systemctl try-restart incus.service unlocked
5 change systemctl reload-or-restart incus.service unlocked
6 change systemctl try-reload-or-restart incus.service unlocked
7 change systemctl force-reload incus.service unlocked
8 change systemctl kill incus.service unlocked
9 change systemctl disable incus.socket unlocked
10 change systemctl restart incus.socket unlocked"
sh_none "reads, a plain reload, enable without --now and other units" 'systemctl cat incus.service; systemctl is-active incus
systemctl reload incus.service; systemctl enable incus.service; systemctl reset-failed incus.socket incus-startup.service
systemctl restart incus-user.service nginx incus-preseed.service
journalctl -u incus; echo "systemctl restart incus.service"'
sh_is "systemctl by a variable or a path, and under the lock over all instances" 'sc=${HS_SYSTEMCTL:-systemctl}
"$sc" stop incus.service
/run/current-system/sw/bin/systemctl stop incus
ilock_all -- systemctl restart incus.service' "2 change systemctl stop incus.service unlocked
3 change systemctl stop incus.service unlocked
4 change systemctl restart incus.service locked"
sh_is "a unit written out in a variable, an array or a loop is seen" 'u=incus.service
systemctl stop "$u"
list=(nginx incus.socket)
systemctl start "${list[@]}"
for x in nginx incus-startup; do systemctl start "$x"; done' "2 change systemctl stop incus.service unlocked
4 change systemctl start incus.socket unlocked
5 change systemctl start incus-startup.service unlocked"
sh_is "a verb that is not written out, on such a unit" 'systemctl "$verb" incus.service' '1 dynamic systemctl $verb incus.service unlocked'
sh_none "a unit that comes from a file or a parameter cannot be seen" 'units=$(cat /etc/hs/unlock-units)
for u in $units; do systemctl start "$u"; done
stop() { systemctl stop "$1"; }'
py_is "a list of Python" 'run(["systemctl", "restart", "incus.service"])
run([os.environ.get("HS_SYSTEMCTL", "systemctl"), "stop", "incus.socket"])
run(["systemctl", "stop", unit + ".service"])' "1 change systemctl restart incus.service unlocked
2 change systemctl stop incus.socket unlocked"

echo "-- the own disk volume of an instance"
sh_is "every changing verb on container/<name> and virtual-machine/<name>" 'incus storage volume set p container/a size=1GiB
incus storage volume unset p virtual-machine/a size
incus storage volume edit --target n p container/a
incus storage volume --project q delete p "virtual-machine/$vm"
incus storage volume remove p container/a/snap0
incus storage volume rename p container/a b
incus storage volume create p container/a
incus storage volume rebuild p container/a
incus storage volume restore p container/a s
incus storage volume snapshot create p container/a s
incus storage volume snapshot --no-expiry add p virtual-machine/a
incus storage volume snapshot delete p container/a s
incus storage volume snapshot rm p container/a s
incus storage volume snapshot rename p container/a s t
incus storage volume snapshot restore p "container/$ct" s
incus storage volume copy p/container/a q/b' "1 change storage volume set unlocked
2 change storage volume unset unlocked
3 change storage volume edit unlocked
4 change storage volume delete unlocked
5 change storage volume remove unlocked
6 change storage volume rename unlocked
7 change storage volume create unlocked
8 change storage volume rebuild unlocked
9 change storage volume restore unlocked
10 change storage volume snapshot create unlocked
11 change storage volume snapshot add unlocked
12 change storage volume snapshot delete unlocked
13 change storage volume snapshot rm unlocked
14 change storage volume snapshot rename unlocked
15 change storage volume snapshot restore unlocked
16 change storage volume copy unlocked"
sh_is "-t, the short --type (the content, not which volume), takes a word" 'incus storage volume create -t block p container/a' \
  "1 change storage volume create unlocked"
sh_is "attaching to a profile changes its instances"'incus storage volume attach-profile p v lan
incus storage volume detach-profile p v lan' "1 change storage volume attach-profile unlocked
2 change storage volume detach-profile unlocked"
sh_none "custom volumes, reads and the files of a volume" 'incus storage volume set p v size=1GiB; incus storage volume delete "$pool" custom/"$v"
incus storage volume create "$pool" "share-$name" size=1GiB; incus storage volume snapshot create p data s0
incus storage volume show p container/a; incus storage volume get p container/a size; incus storage volume snapshot list p container/a
incus storage volume info p container/a; incus storage volume export p v f; incus storage volume import p f v
incus storage volume copy "$a/$b" q/c; incus storage volume file push f p v/etc/x
incus storage volume set p image/abc k=v; incus storage set p k v'
sh_is "a volume whose type is not written out" 'incus storage volume create "$pool" "$vol"
incus storage volume set p "$type/$n" k v
incus storage volume snapshot delete p "con$x" s
incus storage volume delete "${args[@]}"' '1 dynamic storage volume create $vol unlocked
2 dynamic storage volume set $type/$n unlocked
3 dynamic storage volume snapshot delete con$x unlocked
4 dynamic storage volume delete ${args[@]} unlocked'
py_is "a volume in a list of Python" 'run(["incus", "storage", "volume", "set", pool, f"container/{n}", "size=1GiB"])
run(["incus", "storage", "volume", "set", pool, "data", "size=1GiB"])' \
  "1 dynamic storage volume set <f'container/{n}'> unlocked"

echo "-- the places a command hides in"
sh_is "spin, run, xargs, timeout" 'spin "Starting" incus start "$1"
run incus snapshot create "$ct" "$l"
echo a | xargs -r incus stop
timeout 30 incus restart a' "1 change start unlocked
2 change snapshot create unlocked
3 change stop unlocked
4 change restart unlocked"
sh_is "xargs without a subcommand" 'echo stop a | xargs incus' "1 dynamic xargs: the subcommand comes from its input unlocked"
sh_is "bash -c with two changes" 'spin "x" bash -c '\''incus config device add "$1" tun unix-char </dev/null && incus restart "$1"'\'' _ "$1"' \
  "1 change config device add unlocked
1 change restart unlocked"
sh_is "timeout, bash -lc and sh -c" 'timeout 5 bash -lc "incus start $a"
sh -c "incus stop b"' "1 change start unlocked
2 change stop unlocked"
sh_is "eval and trap that mention the program are refused, also through a function or a variable that is the whole code" \
  'inc() { incus "$@"; }
eval "incus start a"
trap '\''incus delete -f "$vm"'\'' EXIT
trap '\''inc stop a'\'' EXIT
later="incus restart a"
eval "$later"
trap "$later" EXIT' "$(no 2 'eval may run the program')
$(no 3 'trap may run the program')
$(no 4 'trap may run the program')
$(begun 5 later)
$(no 6 'eval may run the program')
$(no 7 'trap may run the program')"
sh_none "eval and trap that cannot run it" 'tmp=$(incus list)
trap '\''rm -f "$tmp"'\'' EXIT
trap cleanup INT
body="echo hi"
eval "$body"'
sh_is "code kept in a variable for bash -c" 'later='\''incus restart "$1"'\''
spin x bash -c "$later" _ a' "1 change restart unlocked
$(begun 1 later)"
sh_is "continuation lines (reported at the line of the program)" '"${HS_INCUS:-incus}" \
  config \
  device add a b disk' "1 change config device add unlocked"
sh_is "substitutions and backticks" 'x=$(incus create img a)
y="n: `incus rename a b`"
echo "${z:-$(incus move a b)}"' "1 change create unlocked
2 change rename unlocked
3 change move unlocked"
sh_is "a case inside a substitution does not end it" 'x=$(case $y in a) echo 1;; *) incus start a;; esac)' "1 change start unlocked"
sh_is "a here document for a shell of the host is refused; a substitution in one for cat is read" 'bash <<EOF
incus start a
EOF
cat <<EOF
$(incus stop b)
incus restart text
EOF' "$(no 2 'a here document for a shell of the host mentions the program')
5 change stop unlocked"
sh_none "a here document for a shell of the host without the program" 'bash <<EOF
echo hi
EOF'
sh_is "a method that may stand in an array" 'incus query "${args[@]}"' '1 dynamic query ${args[@]} unlocked'
sh_is "global options" 'incus --project p -q start a' "1 change start unlocked"

echo "-- a variable that is assigned the program with more words is refused"
sh_is "run unquoted, through eval and through bash -c" 'x="incus stop"
$x a1
eval "$x a2"
z="${HS_INCUS:-incus} --project p"
$z stop a4
c='\''incus stop'\''; bash -c "$c a5"' "$(begun 1 x)
$(begun 4 z)
$(begun 6 c)"
sh_is "a program variable, a forwarding function, a path, command -v, an appended and a local value" 'inc=${HS_INCUS:-incus}
inc2() { "$inc" "$@"; }
a="$inc stop"
b="inc2 delete"
c="/run/current-system/sw/bin/incus restart"
d="$(command -v incus) pause"
e+=" incus start"
f() { local g="\"$inc\" stop"; }' "$(begun 3 a)
$(begun 4 b)
$(begun 5 c)
$(begun 6 d)
$(begun 7 e)
$(begun 8 g)"
sh_is "the program alone stays a program variable" 'y="incus"; $y stop' "1 change stop unlocked"
sh_none "text that does not begin with the program" 'msg="the incus daemon is down"
unit="incus.service incus-user.service"
note="incus: not found"'
sh_none "text built at run time that never names the program cannot be seen" 'eval "$(build)"'

echo "-- printed text and reads are no change"
sh_none "printed commands" 'echo "  incus restart $1"
note "  incus config unset $ct raw.idmap"
printf '\''  incus config device remove %s %s\n'\'' a b
warn "$(t '\''Stop it (incus stop %s), then run hs mac.'\'' "$c")"
awk '\''/incus config device remove/ { print }'\'' f
# incus delete a'
sh_none "text of a quoted here document" 'cat > f <<'\''EOF'\''
incus start a
$(incus stop b)
EOF'
sh_none "reads, exec, export and files" 'incus list -f json; incus info a; incus config get a k; incus config device show a
incus snapshot list a; incus storage volume create p v; incus image delete i; incus export a f
incus exec a -- systemctl restart x; incus file push f a/etc/f; incus query /1.0/instances/a; incus query -X GET /1.0'
sh_none "what runs inside an instance is not read as host code" 'incus exec a -- bash -c "incus start nested"'
sh_none "the word as an argument" 'systemctl cat incus.service; capability_on incus || fail x; journalctl -u incus -u "incus-*"'
sh_none "a setting of the server (a key with a dot, an instance name has none)" 'incus config set core.metrics_address :8444
incus config unset core.https_address'
sh_is "a setting of an instance" 'incus config set "$ct" limits.cpu=2
incus config set web user.x=a.b' "1 change config set unlocked
2 change config set unlocked"

echo "-- the other change words"
sh_is "restore, copy, publish, import, admin recover, profile, network, volume" 'incus restore a s
incus copy a b
incus publish a
incus import f
incus admin recover
incus profile add a p
incus network attach n a
incus storage volume attach p v a /x' "1 change restore unlocked
2 change copy unlocked
3 change publish unlocked
4 change import unlocked
5 change admin recover unlocked
6 change profile add unlocked
7 change network attach unlocked
8 change storage volume attach unlocked"
sh_is "a profile is part of every instance that uses it" 'incus profile set p limits.cpu 2
incus profile unset p user.a.b
incus profile edit p
incus profile device add p d disk
incus profile device remove p d
incus profile show p; incus profile device show p; incus profile list' "1 change profile set unlocked
2 change profile unset unlocked
3 change profile edit unlocked
4 change profile device add unlocked
5 change profile device remove unlocked"
sh_is "query with a changing method" 'incus query -X PUT /1.0/instances/a/state -d "{}"
incus query --request=DELETE /1.0/instances/a
incus query -X "$m" /1.0' '1 change query -X PUT unlocked
2 change query -X DELETE unlocked
3 dynamic query -X $m unlocked'
sh_is "a subcommand that is not written out" '"${HS_INCUS:-incus}" "$action" "$ct"
incus config "$verb" a
incus "${args[@]}"' '1 dynamic $action unlocked
2 dynamic config $verb unlocked
3 dynamic ${args[@]} unlocked'
sh_is "an exec that stops the instance" 'incus exec a -- reboot
incus exec a -- sh -c "sleep 1; systemctl poweroff"' "1 exec-stop reboot unlocked
2 exec-stop systemctl poweroff unlocked"

echo "-- a helper like in_ct is not followed: a stop word that reaches its call is refused"
helper='in_ct() {
  local title=$1 snippet=$2
  shift 2
  spin "$title" incus exec "$ct" -- bash -c "set -euo pipefail; export A=1; $snippet" bash "$@"
}'
sh_is "a written-out snippet" "$helper"'
in_ct "t" "reboot"
in_ct "t" '\''apt-get update && systemctl reboot'\'' x
in_ct "t" '\''systemctl restart nginx'\''' "$(reaches 6 in_ct)
$(reaches 7 in_ct)
$(unread 4 '$snippet')"
sh_is "a snippet kept in a variable" "$helper"'
good='\''docker compose up -d'\''
bad='\''sleep 1; poweroff'\''
in_ct "t" "$good"
in_ct "t" "$bad"' "$(reaches 9 in_ct)
$(unread 4 '$snippet')"
sh_is "a snippet that cannot be read and holds no stop word" "$helper"'
made=$(build_it)
in_ct "t" "$made"' "$(unread 4 '$snippet')"
sh_is "a function that calls such a helper with its own argument" "$helper"'
step() { in_ct "t" "$1"; }
step halt' "$(reaches 7 step)
$(unread 4 '$snippet')"

echo "-- code fed to a shell inside an instance"
sh_is "a here document and a here string" 'incus exec c -- sh <<EOF
reboot
EOF
incus exec c -- bash -s <<'\''EOF'\''
true
systemctl poweroff
EOF
incus exec c -- sh <<<"halt"
in_c() { incus exec box -- "$@"; }
in_c bash <<EOF
shutdown now
EOF' "2 exec-stop reboot unlocked
6 exec-stop systemctl poweroff unlocked
8 exec-stop halt unlocked
11 exec-stop shutdown unlocked"
sh_is "a pipe or a file of the host cannot be read" 'make_it | incus exec c -- bash
incus exec c -- sh < "$script"
a |
  incus exec c -- sh -s -- x' "1 outside-rule a shell inside an instance takes its code from a pipe or a file -
2 outside-rule a shell inside an instance takes its code from a pipe or a file -
4 outside-rule a shell inside an instance takes its code from a pipe or a file -"
sh_none "data on the input of a command inside, a script on its disk, a shell a person types in" 'cat f | incus exec c -- tee /etc/x
echo y | incus exec c -- sh -c "cat > /etc/y"
echo y | incus exec c -- sh /opt/run.sh
incus exec c -- su -l
incus exec c -- bash </dev/null'
sh_is "wrappers inside, and no --" 'incus exec c -- timeout 5 env A=1 reboot
incus exec c reboot' "1 exec-stop reboot unlocked
2 exec-stop reboot unlocked"

echo "-- inside an instance, a command that is not written out is listed outside the rule, never dropped"
for form in '${@:2}' '${cmd[@]:1}' '${cmd[@]}' '${cmd[0]}' '${!name}' '${x:-run}' '${x^^}' '$x-more' '$(make_it)' '$@' '$*' '$tool'; do
  sh_is "the command $form" "incus exec c -- \"$form\"" "$(unread 1 "$form")"
  sh_is "$form with arguments, inside a snippet" "incus exec c -- bash -c '$form now'" "$(unread 1 "$form")"
done
sh_is "no --, and several words where the instance stands" 'incus exec "${args[@]:1}"' "$(unread 1 '${args[@]:1}')"
sh_is "a systemctl verb that is not written out" 'incus exec c -- systemctl "$verb" nginx' \
  '1 outside-rule a systemctl verb inside an instance: $verb -'
sh_none "a written-out name after a directory, an array element assigned, a substitution in a here document inside" 'incus exec c -- "$dir/bin/tool" --now
incus exec c -- bash -c '\''SET[$name]=$value
cat > f <<EOF
Arch: $(dpkg --print-architecture)
EOF'\'''

echo "-- a stop word that can reach such a place is refused"
sh_is "a variable, also through another one" 'tool=systemctl
verb=reboot
incus exec c -- $tool "$verb"
b=poweroff
a=$b
incus exec c -- bash -c "\$1 now" bash "$a"' "$(through 3 'a command inside an instance: $tool')
$(through 6 'a command inside an instance: $1')"
sh_is "a systemctl verb" 'v=kexec
incus exec c -- systemctl "$v"' "$(through 2 'a systemctl verb inside an instance: $v')"
sh_is "an array and a default" 'a=(systemctl reboot)
incus exec c -- "${a[@]}"
b=(timeout 5 poweroff)
incus exec c -- "${b[@]:2}"
incus exec c -- "${x:-halt}"' "$(through 2 'a command inside an instance: ${a[@]}')
$(through 4 'a command inside an instance: ${b[@]:2}')
$(through 5 'a command inside an instance: ${x:-halt}')"
sh_is "a pipe" 'echo reboot | incus exec c -- sh
cat <<EOF | tr a b | incus exec c -- bash
poweroff
EOF
printf "true\nhalt\n" | incus exec c -- sh' "$(through 1 "$PIPE")
$(through 2 "$PIPE")
$(through 5 "$PIPE")"
sh_is "a sliced hand-on" 'p() { incus exec "$1" -- "${@:2}"; }
p a reboot
p a true' "$(reaches 2 p)
$(unread 1 '${@:2}')"
sh_is "a function that passes on to one that hands into an instance" 'on_c() { incus exec c -- "$@"; }
run() { if $dry; then printf x; else on_c "$@"; fi; }
twice() { note x; run "$@"; }
run reboot
twice systemctl poweroff
run sh -c "sleep 1; halt"
run samba-tool user list' "$(reaches 4 run)
$(reaches 5 twice)
$(reaches 6 run)
$(unread 2 '$@')"
sh_is "the arguments of a shell inside" 'w() { local u=$1; shift; incus exec box -- su "$u" "$@"; }
w admin -c reboot' "$(reaches 2 w)"
printf 'incus exec c -- "$@"\n' > "$WORK/two/scripts/b.sh"; rm "$WORK/two/scripts/lib/a.sh"
check_match "what is outside the rule is counted, not a finding" '0 finding\(s\), 0 not locked; 1 not read inside an instance' \
  "$(python3 "$SCAN" --root "$WORK/two" | tr -d '\r')"

echo "-- backticks in a here document"
sh_is "backticks of an unquoted here document run on the host" 'cat <<EOF
now: `incus stop a`
and \`incus start b\`
EOF
cat <<'\''EOF'\''
`incus delete c`
EOF' "2 change stop unlocked"

echo "-- what counts as locked"
sh_is "ilock, also in front of spin, bash -c and ilock.sh run" 'ilock "$ct" -- incus start "$ct"
spin x ilock --wait 10 a -- incus pause a
ilock a -- bash -c '\''incus stop a && incus start a'\''
bash scripts/lib/ilock.sh run a -- incus restart a' "1 change start locked
2 change pause locked
3 change start locked
3 change stop locked
4 change restart locked"
sh_is "the lock covers one command, not the next, not a substitution before it" 'ilock a -- incus stop a && incus start a
ilock a -- true "$(incus delete a)"
echo "ilock a --" ; incus pause a' "1 change start unlocked
1 change stop locked
2 change delete unlocked
3 change pause unlocked"
sh_is "ilock_hold alone does not count" 'ilock_hold a
incus start a' "2 change start unlocked"
sh_is "no comment switches the rule off" 'incus start a  # instance-lock: ignore' "1 change start unlocked"

echo "-- Python"
py_is "a function incus(), plus a list" 'import os, shlex
def incus():
    return shlex.split(os.environ.get("HS_INCUS", "incus"))
run(incus() + ["start", name])
run(incus() + ["list", "-f", "csv"])
run(incus() + ["exec", i, "--", "true"])
run(incus() + args)
run([*incus(), "stop", name])
run([*incus(), *args])' "$(no 4 'a command is built with +')
$(no 5 'a command is built with +')
$(no 6 'a command is built with +')
$(no 7 'a command is built with +')
8 change stop unlocked
9 dynamic <*args> unlocked"
py_is "lists with the word or HS_INCUS first" 'import os, subprocess
subprocess.run(["incus", "delete", "-f", n])
subprocess.run([os.environ.get("HS_INCUS") or "incus", "restart", n])
B = os.environ.get("HS_INCUS", "incus")
subprocess.run([B, verb, n])
subprocess.run([os.environ.get("HS_INCUS") or "incus", "monitor"])
def incus_instances():
    return []
subprocess.run(["bash", "-c", "incus stop a"])
os.system("incus pause a")
NAMES = ("incus",)
subprocess.run(["bash", "-c", "true"])
os.system("true")' "2 change delete unlocked
3 change restart unlocked
5 dynamic <verb> unlocked
$(no 9 'code for a shell mentions the program')
$(no 10 "a command for a shell: 'incus pause a'")"
py_is "a starred program, an attribute and a parameter; a list extended later is refused" 'import os, shlex
INCUS = shlex.split(os.environ.get("HS_INCUS", "incus"))
run([*INCUS, "stop", x])
cmd = [*INCUS]
cmd += ["restart", x]
other = list(INCUS)
other.extend(["delete", x])
third = ["incus", "config"]
third.append(verb)
class A:
    def __init__(self, tool="incus"):
        self.incus = tool
    def f(self):
        run([self.incus, "pause"])
plain = []
plain.append("stop")
run([*INCUS, *args])' "3 change stop unlocked
$(no 5 'a command is extended after it is built: cmd')
$(no 7 'a command is extended after it is built: other')
$(no 9 'a command is extended after it is built: third')
14 change pause unlocked
17 dynamic <*args> unlocked"
py_is "commands for a shell: only a constant without the program passes" 'import os, subprocess
V = "incus"
subprocess.run(f"{V} stop {name}", shell=True)
subprocess.run("incus start %s" % name, shell=True)
os.system("incus pause " + name)
subprocess.run(build(), shell=True)
subprocess.run("sync", shell=True)' "$(no 3 "a command for a shell: f'{V} stop {name}'")
$(no 4 "a command for a shell: 'incus start %s' % name")
$(no 5 "a command for a shell: 'incus pause ' + name")
$(no 6 'a command for a shell: build()')"
py_is "an exec of Python" 'run(["incus", "exec", c, "--", "reboot"])
run(["incus", "exec", c, "--", "sh", "-c", "sleep 1; poweroff"])
SH = "exec bash -l"
run(["incus", "exec", c, "--", "sh", "-c", SH])
run(["incus", "exec", c, "--", "sh", "-c", make()])
run(["incus", "exec", c, "--", *cmd])
run(["incus", "exec", c, "--", tool, "reboot"])' "1 exec-stop reboot unlocked
2 exec-stop poweroff unlocked
$(through 7 'a command inside an instance: <tool>')
5 outside-rule the code of a shell inside an instance: <make()> -
6 outside-rule a command inside an instance: <*cmd> -"
py_is "the values of a format are no command" 'class A:
    NAME = "incus"
    def f(self):
        log("%s down (%s)" % (self.NAME, reason))' ""
py_is "requests with the method as a keyword" 'S = "/var/lib/incus/unix.socket"
requests.request(method="DELETE", url=f"{base}/1.0/instances/a")
urllib.request.Request("http://x/1.0/instances/a", method="PATCH")
Request(url, method="PATCH")
api.request("/1.0/instances/a", method=m)
api.call("PUT", f"{base}/state")
urllib.request.Request("http://x/1.0/instances/a", method="GET")
Request("http://x/rooms", method="PUT")' "2 socket DELETE %s/1.0/instances/a unlocked
3 socket PATCH http://x/1.0/instances/a unlocked
$(no 4 'a request to the API: PATCH url')
$(no 5 'a request to the API with a method that is not written out: /1.0/instances/a')
$(no 6 "a request to the API: PUT f'{base}/state'")"
py_is "a URL of the API built another way is refused, in any file" 'api.call("DELETE", base + "/1.0/instances/a")
api.call("PUT", "/1.0/instances/{}/state".format(n), {})' "$(no 1 "a request to the API: DELETE base + '/1.0/instances/a'")
$(no 2 "a request to the API: PUT '/1.0/instances/{}/state'.format(n)")"
py_is "the Incus socket: state and delete change, console and exec work inside" 'S = "/var/lib/incus/unix.socket"
api.call("GET", "/1.0/instances/%s" % n)
api.call("POST", "/1.0/instances/%s/console" % n, {})
api.call("POST", "/1.0/instances/%s/exec" % n, {})
api.call("PUT", "/1.0/instances/%s/state" % n, {})
api.call("DELETE", f"/1.0/instances/{n}")
api.call("POST", "/1.0/instances", {})
api.call("POST", "/1.0/instances/%s/snapshots" % n, {})
api.call("PATCH", url, {})' "5 socket PUT /1.0/instances/%s/state unlocked
6 socket DELETE /1.0/instances/%s unlocked
7 socket POST /1.0/instances unlocked
8 socket POST /1.0/instances/%s/snapshots unlocked
$(no 9 'a request to the API: PATCH url')"
py_is "a request of a file that does not talk to Incus" 'conn.request("PUT", path, body)
conn.request("DELETE", "/rooms/1")' ""

echo "-- Nix"
nix_is "a unit script and an Exec line; descriptions and unit names are text" '{ pkgs, ... }: {
  description = "incus start of nothing";
  after = [ "incus.service" ];
  systemd.services.a.script = '\'''\''
    incus start a
    echo '\'''\''${x}
  '\'''\'';
  systemd.services.b.serviceConfig.ExecStart = "${pkgs.incus}/bin/incus stop a";
  systemd.services.c.script = "bash ${./s}/${if x then "a.sh" else "b.sh"}";
}' "5 change start unlocked
8 change stop unlocked"

echo "-- the code that runs on a server: scripts/dev only as far as it is named as a path"
S=$WORK/scope; mkdir -p "$S/scripts/dev"
printf '%s\n' '(cd "$src" && bash scripts/dev/harness.sh run)' 'note "build it with scripts/dev/prose.sh first"' '# scripts/dev/comment.sh' > "$S/scripts/lab.sh"
printf '%s\n' 'lib="$root/scripts/dev/logic.py"' 'incus start vm' > "$S/scripts/dev/harness.sh"
printf '%s\n' 'import stages' 'run(["incus", "stop", "vm"])' > "$S/scripts/dev/logic.py"
printf '%s\n' 'run(["incus", "delete", "vm"])' > "$S/scripts/dev/stages.py"
for f in prose comment alone; do echo 'incus restart a' > "$S/scripts/dev/$f.sh"; done
out=$(python3 "$SCAN" --root "$S" | tr -d '\r')
check_eq "the named file, what it names and what that imports" "scripts/dev/harness.sh scripts/dev/logic.py scripts/dev/stages.py" \
  "$(sed '$d' <<<"$out" | cut -d: -f1 | paste -sd' ')"
check_match "the summary names them" 'of scripts/dev: scripts/dev/harness\.sh scripts/dev/logic\.py scripts/dev/stages\.py' "$(tail -n 1 <<<"$out")"

P=$WORK/pieces; mkdir -p "$P/scripts/dev"
printf '%s\n' 'bash "$here/dev/a.sh"' 'bash "$(dirname "$0")/dev/b.sh"' 'cat /dev/null /dev/sda' > "$P/scripts/lab.sh"
printf '%s\n' 'run(["bash", os.path.join(HERE, "dev", "c.sh")])' > "$P/scripts/lab.py"
for f in a b c; do echo 'incus stop a' > "$P/scripts/dev/$f.sh"; done
out=$(python3 "$SCAN" --root "$P" | tr -d '\r')
check_eq "a dev file named after a directory, also by os.path.join, is read" "scripts/dev/a.sh scripts/dev/b.sh scripts/dev/c.sh" \
  "$(sed '$d' <<<"$out" | cut -d: -f1 | paste -sd' ')"
printf '%s\n' 'bash "$here/dev/$name.sh"' 'tools=$here/dev' 'bash "$src/scripts/dev/${which}"' > "$P/scripts/lab.sh"
printf '%s\n' 'run(os.path.join(HERE, "dev", name))' > "$P/scripts/lab.py"
pieces='a file of scripts/dev named in pieces:'
check_eq "a name that cannot be told is a finding" "$(no 1 "$pieces \$X/dev/\$name")
$(no 1 "$pieces \$here/dev/\$name.sh")
$(no 2 "$pieces tools=\$here/dev")
$(no 3 "$pieces \$src/scripts/dev/\${which}")" "$(scan --root "$P")"

echo "-- it reports and never fails; a file it cannot read is a finding"
sh_is "an unclosed quote" 'echo "a' "$(no 1 'the file: a " is not closed')"
mkdir -p "$WORK/r/scripts/dev"; echo 'incus start a' > "$WORK/r/scripts/dev/d.sh"; echo 'incus stop a' > "$WORK/r/scripts/p.sh"
rc=0; out=$(python3 "$SCAN" --root "$WORK/r" | tr -d '\r') || rc=$?
check_eq "findings do not change the exit status" 0 "$rc"
check_match "a file of scripts/dev nothing names is not read" '^1 file\(s\) read, 1 finding\(s\), 1 not locked' "$(tail -n 1 <<<"$out")"
rc=0; python3 "$SCAN" --no-such >/dev/null 2>&1 || rc=$?
check_eq "a wrong call is 2" 2 "$rc"

echo "-- the repository itself can be read to the end"
out=$(python3 "$SCAN" | tr -d '\r')
check_eq "every file of the server's code is read to its end" "" "$(grep -F 'rewrite it: the file:' <<<"$out" || true)"
check_match "the test-lab harness is part of it" 'of scripts/dev: .*scripts/dev/nested\.sh' "$(tail -n 1 <<<"$out")"
check_match "the wrappers of the repository are found" 'functions .*inc incus_bin' "$(tail -n 1 <<<"$out")"

finish
