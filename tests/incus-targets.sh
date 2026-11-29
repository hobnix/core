#!/usr/bin/env bash
# scripts/lib/incus-targets.sh, which instances an `incus` command changes (#1339). Reads command lines only: no lock, no
# root, no Incus. The locking is tests/ilock.sh.
# shellcheck disable=SC2016  # the child scripts are text and must stay unexpanded here
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
if ! (( BASH_VERSINFO[0] >= 5 )); then skip "bash 5 is needed: incus-targets not run"; finish; exit $?; fi

TARGETS=$SCRIPTS/lib/incus-targets.sh
export TARGETS WORK

# a fresh strict shell with the reader alone, so that it is seen to need no other file. Sets out and rc.
read_() { out=$(timeout 60 bash -c 'set -euo pipefail; . "$TARGETS"; '"$1" 2>&1); rc=$?; }
went() {   # went <what> <expected output>: the last read_ succeeded with exactly this output
  if [ "$rc" = 0 ] && [ "$out" = "$2" ]; then pass "$1"; else fail "$1 (rc $rc: $(tr '\n' ' ' <<<"$out"))"; fi
}

echo "-- which instances a command changes"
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
-|storage volume create p v size=1GiB --type block --description d
-|storage volume set p v size=1GiB
-|storage volume set p custom/v size=1GiB
-|storage volume set p image/abc k=v
-|storage volume edit p data/snap0
-|storage volume snapshot create p data s0
a|storage volume set p container/a size=1GiB
a|storage volume set --property p virtual-machine/a k=-1
a|storage volume unset p container/a size
a|storage volume edit --target n p virtual-machine/a
a|storage volume --project q delete p container/a
a|storage volume rm p container/a
a|storage volume remove p virtual-machine/a/snap0
a|storage volume rename p container/a b
a|storage volume create p container/a
a|storage volume add p container/a
a|storage volume rebuild p container/a
a|storage volume restore p container/a snap0
a|storage volume set p container/a/snap0 k=v
a|storage volume snapshot create p container/a s0
a|storage volume snapshot add --no-expiry --reuse p virtual-machine/a
a|storage volume snapshot create --expiry 1d p container/a
a|storage volume create -t block p container/a
a|storage volume snapshot delete p container/a s0
a|storage volume snapshot rm p container/a s0
a|storage volume snapshot remove p container/a s0
a|storage volume snapshot rename p container/a s0 s1
a|storage volume snapshot restore p virtual-machine/a s0
-|storage volume snapshot list p container/a
-|storage volume snapshot show p container/a/s0
-|storage volume show p container/a
-|storage volume get p container/a size
-|storage volume info p container/a
-|storage volume export p v file
-|storage volume import p file v
-|storage volume file push f p v/etc/x
?|storage volume set p
?|storage volume delete
?|storage volume set p container/
?|storage volume set --newflag p container/a k=v
?|storage volume set p container/.. k=v
?|storage volume snapshot frob p container/a
?|storage volume snapshot p container/a
-|storage volume copy p/v q/w
-|storage volume cp p/v/snap0 q/w --volume-only
-|storage volume move p/v q/w
?|storage volume copy p/container/a q/w
?|storage volume mv p/v q/virtual-machine/a
?|storage volume copy p/v
?|storage volume copy p container/a q w
b|storage volume attach p v b
b a|storage volume attach p container/a b /path
b a|storage volume detach p virtual-machine/a b
?|storage volume attach p container/ b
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
a|exec a -- timeout 5 systemctl status reboot.target
-|exec a -- sh -c x
-|exec a -t --env X=1 -- cat /etc/hosts
-|exec halt -- true
a|exec a -- echo reboot
a|query -X POST /1.0/instances/a/exec -d {"command":["reboot"]}
a|query -X POST /1.0/instances/a/exec --data={"command":["sh","-c","sync;poweroff"]}
a|query -X POST /1.0/instances/a/exec?project=default --data {"command":["/sbin/halt"]}
-|query -X POST /1.0/instances/a/exec -d {"command":["uptime"]}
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
table_out=$(timeout 60 bash -c '. "$TARGETS"; set -f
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
read_ 'ilock_targets config set "" limits.cpu=1 && echo WRONG; ilock_targets stop "" && echo WRONG; ilock_targets && echo WRONG; echo refused'
went "empty names and an empty command are refused" "refused"
echo "-- exec: a stop word anywhere in the command run inside needs the lock"
# one command per line, written as in a script. No wrapper is followed: the word alone decides.
cat >"$WORK/stops" <<'EOF'
sudo -u root reboot
timeout -s KILL 5 reboot
env -u X reboot
bash -o pipefail -c reboot
bash -euo pipefail -c reboot
bash -c -- reboot
su -c reboot
runuser -u root -- reboot
sh -c 'reboot>/dev/null'
sh -c '"reboot"'
/usr/sbin/reboot
sh -c 'sync;poweroff'
sh -c 'echo "$(halt)"'
sh -c 'true &&shutdown -h now'
sh -c '${x:-kexec}'
sh -c $'true\nreboot'
nice -n 5 systemctl --force reboot
bash -lc 'set -e; export A=1; systemctl poweroff' bash x
grep -q halt /etc/x
EOF
cat >"$WORK/others" <<'EOF'
systemctl restart nginx
cat /var/run/reboot-notifier
apt-get install unattended-autoreboot
sh -c 'test -f /var/run/reboot_required'
journalctl --grep halted
docker compose up -d
sh -c $'# note\nuptime'
EOF
judge() {   # judge <expected> <file>: prints every command of the file that is judged otherwise
  WANT=$1 read_ 'n=0
    while IFS= read -r line <&3; do
      eval "set -- $line"
      ilock_targets exec web -- "$@" || { echo "refused: $line"; continue; }
      got=${ilock_targets_found[*]-none}
      [ "$got" = "$WANT" ] || echo "$line -> $got"
      n=$((n + 1))
    done 3<"$WORK/'"$2"'"
    [ "$n" -gt 0 ] || echo "nothing was judged"'
}
judge web stops;   went "every written-out stop needs the lock" ""
judge none others; went "a word that only contains a stop word does not" ""
read_ 'ilock_targets exec web reboot; echo "${ilock_targets_found[*]-none}"
  ilock_targets exec web --env A=1 -- sh -c reboot; echo "${ilock_targets_found[*]-none}"'
went "also without -- and after options of exec" "web
web"
echo "-- every change word of the scanner is known here"
SCANNER=$SCRIPTS/dev/instance_lock_scan.py
if [ ! -f "$SCANNER" ]; then
  fail "the scanner is missing ($SCANNER): the change words cannot be compared with its definition"
elif ! command -v python3 >/dev/null 2>&1; then
  skip "python3 is not installed: the change words of the scanner were not compared"
else
  words=$(PYTHONDONTWRITEBYTECODE=1 python3 - "$SCRIPTS/dev" <<'EOF' | tr -d '\r'
import sys; sys.path.insert(0, sys.argv[1])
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
  # a list that could not be read would make the comparison below pass without comparing anything
  check "the scanner gave its list of change words" test "$(grep -c . <<<"$words")" -ge 30
  bad=$(timeout 60 bash -c '. "$TARGETS"; while read -r -a w; do
    if ilock_targets "${w[@]}" a b c && ! $ilock_target_all && [ ${#ilock_targets_found[@]} -eq 0 ]; then echo "${w[*]}"; fi
  done' <<<"$words")
  check_eq "no change word of the scanner reads as no change" "" "$bad"
  # the verbs that change an instance only on its own volume, asked with such a volume
  words=$(PYTHONDONTWRITEBYTECODE=1 python3 -c 'import sys; sys.path.insert(0, sys.argv[1]); import instance_lock_scan as s
for w in sorted(s.VOLUME_CHANGES): print(w)
for w in sorted(s.SNAPSHOT_CHANGES): print("snapshot " + w)' "$SCRIPTS/dev" | tr -d '\r')
  check "the scanner gave its list of volume verbs" test "$(grep -c . <<<"$words")" -ge 15
  bad=$(timeout 60 bash -c '. "$TARGETS"; while read -r -a w; do
    ilock_targets storage volume "${w[@]}" pool container/a x && [ "${ilock_targets_found[*]-}" = a ] || echo "${w[*]}"
  done' <<<"$words")
  check_eq "every volume verb of the scanner needs the lock of the instance" "" "$bad"
  # the same words stop an instance for both, and both read the same texts as holding one
  theirs=$(PYTHONDONTWRITEBYTECODE=1 python3 -c 'import sys,re; sys.path.insert(0, sys.argv[1]); import instance_lock_scan as s
print("|".join(sorted(re.search(r"\(([a-z|]+)\)", s.STOP_WORD.pattern).group(1).split("|"))))' "$SCRIPTS/dev" | tr -d '\r')
  mine=$(timeout 30 bash -c '. "$TARGETS"; tr "|" "\n" <<<"$ilock_stop_words" | LC_ALL=C sort | paste -sd "|"' 2>&1)
  check_eq "the list of stop words is the scanner's" "$theirs" "$mine"
  CORPUS=$(printf '%s\n' reboot poweroff halt shutdown kexec /sbin/reboot reboot.target 'reboot>x' '"halt"' "a;poweroff" '${x:-halt}' \
    pre-reboot --no-reboot reboot-notifier reboot-now autoreboot reboot_required halted unhalt 2halt shutdowns reboots restart stop)
  python_says=$(PYTHONDONTWRITEBYTECODE=1 python3 -c 'import sys; sys.path.insert(0, sys.argv[1]); import instance_lock_scan as s
for line in sys.stdin.read().splitlines(): print(line, bool(s.STOP_WORD.search(line)))' "$SCRIPTS/dev" <<<"$CORPUS" | tr -d '\r')
  shell_says=$(timeout 30 bash -c '. "$TARGETS"; while IFS= read -r line; do
    if ilock_has_stop_word "$line"; then echo "$line True"; else echo "$line False"; fi
  done' <<<"$CORPUS" 2>&1)
  check_eq "and every word of a corpus is judged alike" "$python_says" "$shell_says"
fi

finish
