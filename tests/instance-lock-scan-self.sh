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
on_dc_t smbcontrol "$what" start'
sh_none "a wrapper with its own subcommand" 'inc=${HS_INCUS:-incus}
sam() { local verb=$1; shift; "$inc" exec "$dc" -- samba-tool dns "$verb" -P; }
sam delete x'
sh_is "a wrapper with a change of its own" 'gone() { incus delete -f "$@"; }
gone a' "2 change delete unlocked"

echo "-- a function that shifts before \"\$@\": the shift is applied to each call"
sh_is "shift, then config" 'f(){ local n=$1; shift; incus config "$@"; }
f a device add x d disk
f a get x k' "2 change config device add unlocked"
sh_is "shift, then snapshot" 'f(){ shift; incus snapshot "$@"; }
f a create x s
f a list x' "2 change snapshot create unlocked"
sh_is "shift 2, then the subcommand comes from the call" 'f() { shift 2; "${HS_INCUS:-incus}" "$@"; }
f a b stop c
f a b list' "2 change stop unlocked"
sh_is "shift, then exec" 'f(){ local c=$1; shift; incus exec "$c" -- "$@"; }
f a reboot
f a true' "2 exec-stop reboot unlocked"
sh_is "a call that passes several words where one is taken" 'f(){ shift; incus config "$@"; }
f "$@"' "2 unreadable the call passes several words where the function takes one unlocked"
sh_is "a shift that is not a number: nothing is assumed" 'f() { shift "$k"; incus snapshot "$@"; }' '1 dynamic snapshot $@ unlocked'
sh_is "a body with more than local and shift hands on what cannot be told" 'f() { note x; incus exec "$c" -- "$@"; }
f reboot' '2 exec-stop reboot unlocked
1 outside-rule a command inside an instance: $@ -'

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

echo "-- the snippets of a helper like in_ct are read where it is called"
helper='in_ct() {
  local title=$1 snippet=$2
  shift 2
  spin "$title" incus exec "$ct" -- bash -c "set -euo pipefail; export A=1; $snippet" bash "$@"
}'
sh_is "a written-out snippet" "$helper"'
in_ct "t" "reboot"
in_ct "t" '\''apt-get update && systemctl reboot'\'' x
in_ct "t" '\''systemctl restart nginx'\''' "6 exec-stop reboot unlocked
7 exec-stop systemctl reboot unlocked"
sh_is "a snippet kept in a variable" "$helper"'
good='\''docker compose up -d'\''
bad='\''sleep 1; poweroff'\''
in_ct "t" "$good"
in_ct "t" "$bad"' "9 exec-stop poweroff unlocked"
sh_is "a snippet that cannot be read" "$helper"'
made=$(build_it)
in_ct "t" "$made"
in_ct "t" "$unknown"
read -r typed
in_ct "t" "$typed"' '7 outside-rule a command inside an instance from $made -
8 outside-rule a command inside an instance from $unknown -
10 outside-rule a command inside an instance from $typed -'

echo "-- code fed to a shell inside an instance"
sh_is "a here document and a here string" 'incus exec c -- sh <<EOF
reboot
EOF
incus exec c -- bash -s <<'\''EOF'\''
true
systemctl poweroff
EOF
incus exec c -- sh <<<"halt"
f() { incus exec "$1" -- "$@"; }
in_c() { incus exec box -- "$@"; }
in_c bash <<EOF
shutdown now
EOF' "2 exec-stop reboot unlocked
6 exec-stop systemctl poweroff unlocked
8 exec-stop halt unlocked
12 exec-stop shutdown unlocked"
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
unread() { printf '%s outside-rule a command inside an instance: %s -' "$1" "$2"; }
for form in '${@:2}' '${cmd[@]:1}' '${cmd[@]}' '${cmd[0]}' '${!name}' '${x:-run}' '${x^^}' '$x-more' '$(make_it)' '$@' '$*'; do
  sh_is "the command $form" "incus exec c -- \"$form\"" "$(unread 1 "$form")"
  sh_is "$form with arguments, inside a snippet" "incus exec c -- bash -c '$form now'" "$(unread 1 "$form")"
done
sh_is "no --, and several words where the instance stands" 'incus exec "${args[@]:1}"' "$(unread 1 '${args[@]:1}')"
sh_is "a variable with arguments is looked up" 'tool=systemctl
incus exec c -- $tool reboot
incus exec c -- bash -c "\$1 now" bash "$halt_it"
halt_it=poweroff
incus exec c -- bash -c '\''$1 update -qq'\'' bash "apt-get -q"
incus exec c -- bash -c '\''$2 reboot'\'' bash only' '2 exec-stop systemctl reboot unlocked
3 exec-stop poweroff unlocked
6 outside-rule a command inside an instance from $2 -'
sh_is "a systemctl verb that is not written out" 'incus exec c -- systemctl "$verb" nginx' \
  '1 outside-rule a systemctl verb inside an instance: $verb -'
sh_none "a written-out name after a directory, an array element assigned, a substitution in a here document inside" 'incus exec c -- "$dir/bin/tool" --now
incus exec c -- bash -c '\''SET[$name]=$value
cat > f <<EOF
Arch: $(dpkg --print-architecture)
EOF'\'''

echo "-- written-out words reach the finding, however they are handed in; the rest is no finding"
sh_is "a sliced hand-on is followed at its calls" 'p() { incus exec "$1" -- "${@:2}"; }
p a reboot
p a true' '2 exec-stop reboot unlocked'
sh_is "a function that does more than hand on: the stops of its calls" 'on_c() { incus exec c -- "$@"; }
run() { if $dry; then printf x; else on_c "$@"; fi; }
twice() { note x; run "$@"; }
run reboot
twice systemctl poweroff
run sh -c "sleep 1; halt"
run samba-tool user list' '4 exec-stop reboot unlocked
5 exec-stop systemctl poweroff unlocked
6 exec-stop halt unlocked
2 outside-rule a command inside an instance: $@ -'
sh_is "an array of the file and a default are written out" 'a=(systemctl reboot)
incus exec c -- "${a[@]}"
b=(timeout 5 poweroff)
incus exec c -- "${b[@]:2}"
incus exec c -- "${x:-halt}"' '2 exec-stop systemctl reboot unlocked
4 exec-stop poweroff unlocked
5 exec-stop halt unlocked
5 outside-rule a command inside an instance: ${x:-halt} -'
sh_is "a written-out text in a pipe is read" 'echo reboot | incus exec c -- sh
cat <<EOF | incus exec c -- bash
poweroff
EOF
printf "true\nhalt\n" | incus exec c -- sh' '1 exec-stop reboot unlocked
3 exec-stop poweroff unlocked
5 exec-stop halt unlocked'
sh_is "a call of an exec wrapper with several words is inside the instance" 'w() { local u=$1; shift; incus exec box -- su "$u" "$@"; }
w "$@"' '2 outside-rule the call passes several words where the function takes one -'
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
run(incus() + args)' "4 change start unlocked
7 dynamic <args> unlocked"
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
py_is "a starred program, extensions, an attribute and a parameter" 'import os, shlex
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
reads = ["incus", "list"]
reads += ["-f", "json"]
run([*INCUS, *args])' "3 change stop unlocked
5 change restart unlocked
7 change delete unlocked
9 dynamic config <verb> unlocked
14 change pause unlocked
17 dynamic <*args> unlocked"
py_is "commands for a shell" 'import os, subprocess
V = "incus"
subprocess.run(f"{V} stop {name}", shell=True)
subprocess.run("incus start %s" % name, shell=True)
os.system("incus pause " + name)
subprocess.run(f"incus {verb} a", shell=True)
subprocess.run(build(), shell=True)' '3 change stop unlocked
4 change start unlocked
5 change pause unlocked
6 dynamic $value unlocked
7 unreadable a command for a shell: build() unlocked'
py_is "an exec of Python" 'run(["incus", "exec", c, "--", "reboot"])
run(["incus", "exec", c, "--", "sh", "-c", "sleep 1; poweroff"])
SH = "exec bash -l"
run(["incus", "exec", c, "--", "sh", "-c", SH])
run(["incus", "exec", c, "--", "sh", "-c", make()])
run(["incus", "exec", c, "--", *cmd])' "1 exec-stop reboot unlocked
2 exec-stop poweroff unlocked
5 outside-rule the code of a shell inside an instance: <make()> -
6 outside-rule a command inside an instance: <*cmd> -"
py_is "the values of a format are no command" 'class A:
    NAME = "incus"
    def f(self):
        log("%s down (%s)" % (self.NAME, reason))' ""
py_is "requests with the method as a keyword" 'S = "/var/lib/incus/unix.socket"
requests.request(method="DELETE", url=base + "/1.0/instances/a")
urllib.request.Request("http://x/1.0/instances/a", method="PATCH")
Request(url, method="PATCH")
api.request("/1.0/instances/a", method=m)
api.call("PUT", f"{base}/state")
urllib.request.Request("http://x/1.0/instances/a", method="GET")
Request("http://x/rooms", method="PUT")' "2 socket DELETE %s/1.0/instances/a unlocked
3 socket PATCH http://x/1.0/instances/a unlocked
4 unreadable a request to the API: PATCH url unlocked
5 unreadable a request to the API with a method that is not written out: /1.0/instances/a unlocked
6 unreadable a request to the API: PUT f'{base}/state' unlocked"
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
9 unreadable a request to the API: PATCH url unlocked"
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
check_eq "a name that cannot be told is a finding" '1 unreadable a file of scripts/dev named in pieces: $X/dev/$name unlocked
1 unreadable a file of scripts/dev named in pieces: $here/dev/$name.sh unlocked
2 unreadable a file of scripts/dev named in pieces: tools=$here/dev unlocked
3 unreadable a file of scripts/dev named in pieces: $src/scripts/dev/${which} unlocked' "$(scan --root "$P")"

echo "-- it reports and never fails; a file it cannot read is a finding"
sh_is "an unclosed quote" 'echo "a' '1 unreadable the file: a " is not closed unlocked'
mkdir -p "$WORK/r/scripts/dev"; echo 'incus start a' > "$WORK/r/scripts/dev/d.sh"; echo 'incus stop a' > "$WORK/r/scripts/p.sh"
rc=0; out=$(python3 "$SCAN" --root "$WORK/r" | tr -d '\r') || rc=$?
check_eq "findings do not change the exit status" 0 "$rc"
check_match "a file of scripts/dev nothing names is not read" '^1 file\(s\) read, 1 finding\(s\), 1 not locked' "$(tail -n 1 <<<"$out")"
rc=0; python3 "$SCAN" --no-such >/dev/null 2>&1 || rc=$?
check_eq "a wrong call is 2" 2 "$rc"

echo "-- the repository itself can be read to the end"
out=$(python3 "$SCAN" | tr -d '\r')
check_eq "every file of the server's code is read to its end" "" "$(grep -F $'\tunreadable\tthe file:' <<<"$out" || true)"
check_match "the test-lab harness is part of it" 'of scripts/dev: .*scripts/dev/nested\.sh' "$(tail -n 1 <<<"$out")"
check_match "the wrappers of the repository are found" 'functions .*inc incus_bin' "$(tail -n 1 <<<"$out")"

finish
