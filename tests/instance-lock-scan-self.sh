#!/usr/bin/env bash
# scripts/dev/instance_lock_scan.py (#1339): one fixture per way the code names the incus program or hides a change. No root, no Incus.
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
on_dc_t "$cmd" start'
sh_none "a wrapper with its own subcommand" 'inc=${HS_INCUS:-incus}
sam() { local verb=$1; shift; "$inc" exec "$dc" -- samba-tool dns "$verb" -P; }
sam delete x'
sh_is "a wrapper with a change of its own" 'gone() { incus delete -f "$@"; }
gone a' "2 change delete unlocked"
sh_is "a function that forwards after shift is not trusted" 'f() { shift; incus "$@"; }' '1 dynamic $@ unlocked'
sh_is "an array that holds the program" 'c=("${HS_INCUS:-incus}")
"${c[@]}" start a' "2 change start unlocked"
sh_is "an array that holds a change" 'cmd=(incus stop "$a")' "1 change stop unlocked"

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
sh_is "eval and trap" 'eval "incus start a"
trap '\''incus delete -f "$vm"'\'' EXIT' "1 change start unlocked
2 change delete unlocked"
sh_is "code kept in a variable for bash -c" 'later='\''incus restart "$1"'\''
spin x bash -c "$later" _ a' "1 change restart unlocked"
sh_is "continuation lines (reported at the line of the program)" '"${HS_INCUS:-incus}" \
  config \
  device add a b disk' "1 change config device add unlocked"
sh_is "substitutions and backticks" 'x=$(incus create img a)
y="n: `incus rename a b`"
echo "${z:-$(incus move a b)}"' "1 change create unlocked
2 change rename unlocked
3 change move unlocked"
sh_is "a case inside a substitution does not end it" 'x=$(case $y in a) echo 1;; *) incus start a;; esac)' "1 change start unlocked"
sh_is "a here document for a shell of the host, and a substitution in one for cat" 'bash <<EOF
incus start a
EOF
cat <<EOF
$(incus stop b)
incus restart text
EOF' "2 change start unlocked
5 change stop unlocked"
sh_is "global options" 'incus --project p -q start a' "1 change start unlocked"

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
run(incus() + args)' "4 change start unlocked
7 dynamic args unlocked"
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
NAMES = ("incus",)' "2 change delete unlocked
3 change restart unlocked
5 dynamic <verb> unlocked
9 change stop unlocked
10 change pause unlocked"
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
9 socket PATCH url unlocked"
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

echo "-- it reports and never fails; a file it cannot read is a finding"
sh_is "an unclosed quote" 'echo "a' '1 unreadable a " is not closed unlocked'
mkdir -p "$WORK/r/scripts/dev"; echo 'incus start a' > "$WORK/r/scripts/dev/d.sh"; echo 'incus stop a' > "$WORK/r/scripts/p.sh"
rc=0; out=$(python3 "$SCAN" --root "$WORK/r" | tr -d '\r') || rc=$?
check_eq "findings do not change the exit status" 0 "$rc"
check_match "scripts/dev is not runtime code" '^1 file\(s\) read, 1 change\(s\), 1 not locked' "$(tail -n 1 <<<"$out")"
rc=0; python3 "$SCAN" --no-such >/dev/null 2>&1 || rc=$?
check_eq "a wrong call is 2" 2 "$rc"

echo "-- the repository itself can be read to the end"
out=$(python3 "$SCAN" | tr -d '\r')
check_eq "no file of the runtime code is unreadable" "" "$(grep -F $'\tunreadable\t' <<<"$out" || true)"
check_match "the wrappers of the repository are found" 'functions .*inc incus_bin' "$(tail -n 1 <<<"$out")"

finish
