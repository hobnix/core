#!/usr/bin/env bash
# hs sys users list|groups|details|group-details: the Rust operations (rust:users, hobnix_core::ops "users list", "users groups", "users details",
# "users group-details") and manage-users.sh
# --list|--groups|--details side by side, with the same fake pdbedit, getent and incus on both. The contract of the rows is stdout and the exit code:
# both must be the same, byte for byte, for the local back end (Unix accounts with a Samba password) and for the domain (the answers of
# `ldbsearch` on the domain controller: base64 values, folded lines, the groups the domain needs itself, Domain Users through the primary
# group, names that differ only in case).
# Not compared, because the row does not promise it:
#   - the text of a refusal (the shell writes it on stdout with a mark, the program on stderr): only the exit code is compared, and only
#     for the refusals both sides give with the code 1;
#   - a failing tool: pdbedit that fails ends both with a failure, but with the code of its own (the shell 1, the program 1 too, checked);
#     a failing search of the first kind (users) is ignored by the shell and by the program, the search of the groups ends both;
#     the shell prints what it found before it fails, the program prints nothing;
#   - the order of `sort -f` follows the locale: both are compared in the C locale, where the program sorts as the C locale does. A server
#     with another locale (en_US.UTF-8 ignores punctuation when it sorts) can differ for names with other characters than letters and
#     digits: the hardware test looks at it.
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
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_INCUS HS_DC HS_USERS_BACKEND
export HS_LANG=en HS_PLAIN=1 LC_ALL=C HS_MACHINE_FILE=$WORK/machine.toml HS_STATE_DIR=$WORK/state WORK
mkdir -p "$WORK/bin" "$WORK/state"
printf 'hostName = "h"\n' > "$WORK/machine.toml"

# fakes: the answers are files of the test
cat > "$WORK/bin/pdbedit" <<'FAKE'
#!/usr/bin/env bash
[ ! -e "$WORK/fail-pdbedit" ] || exit 1
cat "$WORK/pdb"
FAKE
cat > "$WORK/bin/getent" <<'FAKE'
#!/usr/bin/env bash
f=$WORK/$1; [ -f "$f" ] || exit 2
if [ $# -eq 1 ]; then cat "$f"; exit 0; fi
grep -m1 "^$2:" "$f" || exit 2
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
      *"sAMAccountName="*) [ ! -e "$WORK/fail-entry" ] || exit 1; cat "$WORK/entry" ;;
      *objectCategory*) [ ! -e "$WORK/fail-people" ] || exit 1; cat "$WORK/people.$inst" ;;
      *"objectClass=group"*) [ ! -e "$WORK/fail-groups" ] || exit 1; cat "$WORK/groups.$inst" ;;
    esac ;;
esac
FAKE
# the program clears the environment of what it starts: the fakes carry the folder of the test in their text
sed -i "s#\$WORK#$WORK#g" "$WORK"/bin/pdbedit "$WORK"/bin/getent "$WORK"/bin/incus
chmod +x "$WORK"/bin/*
export PATH=$WORK/bin:$PATH

answer() {   # answer <side> <command...>
  local side=$1 rc=0; shift
  timeout 30 "$@" </dev/null >"$WORK/$side.out" 2>"$WORK/$side.err" || rc=$?
  echo "$rc" > "$WORK/$side.rc"
}
compare() {   # compare <what> list|groups [rc-only]: the script and the program on what is in $WORK now
  local what=$1 kind=$2
  case "$kind" in list) sflag=--list; word=--list ;; *) sflag=--groups; word=--groups ;; esac
  answer sh bash "$SCRIPTS/manage-users.sh" "$sflag"
  answer rs "$bin" users "$word"
  if [ "${3:-}" = rc-only ]; then
    if [ "$(cat "$WORK/sh.rc")" = "$(cat "$WORK/rs.rc")" ] && [ "$(cat "$WORK/rs.rc")" != 0 ]; then pass "same exit code, a refusal: $what"
    else fail "differs: $what: sh rc $(cat "$WORK/sh.rc") | rs rc $(cat "$WORK/rs.rc")"; fi
  elif cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.rc" "$WORK/rs.rc"; then pass "same: $what"
  else fail "differs: $what: sh rc $(cat "$WORK/sh.rc") $(cat -A "$WORK/sh.out" | head -c 700) | rs rc $(cat "$WORK/rs.rc") $(cat -A "$WORK/rs.out" | head -c 700) $(head -c 300 "$WORK/rs.err")"; fi
}
both() { compare "$1 (users)" list "${3:-}"; compare "$1 (groups)" groups "${3:-}"; }
details() {   # details <what> user|group <name> [rc-only]: --details of the script and of the program
  local what=$1 kind=$2 name=$3
  answer sh bash "$SCRIPTS/manage-users.sh" --details "$kind" "$name"
  answer rs "$bin" users --details "$kind" "$name"
  if [ "${4:-}" = rc-only ]; then
    if [ "$(cat "$WORK/sh.rc")" = "$(cat "$WORK/rs.rc")" ] && [ "$(cat "$WORK/rs.rc")" != 0 ]; then pass "same exit code, a refusal: $what"
    else fail "differs: $what: sh rc $(cat "$WORK/sh.rc") | rs rc $(cat "$WORK/rs.rc")"; fi
  elif cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.rc" "$WORK/rs.rc"; then pass "same: $what"
  else fail "differs: $what: sh rc $(cat "$WORK/sh.rc") $(cat -A "$WORK/sh.out" | head -c 700) | rs rc $(cat "$WORK/rs.rc") $(cat -A "$WORK/rs.out" | head -c 700) $(head -c 300 "$WORK/rs.err")"; fi
}

echo "-- the local back end"
export HS_USERS_BACKEND=local
cat > "$WORK/passwd" <<'EOF'
root:x:0:0:root:/root:/bin/sh
adminuser:x:1000:100:Admin:/home/adminuser:/bin/zsh
anna:x:2000:100:Anna A,,,:/var/empty:/test/nologin
bob:x:2001:100::/var/empty:/test/nologin
Zed:x:2002:100:Zed Z,room 1:/var/empty:/test/nologin
EOF
cat > "$WORK/group" <<'EOF'
users:x:100:
sys:x:3:anna
staff:x:2000:anna,bob
empty:x:2001:
Kids:x:2002:bob,Zed
alpha:x:2003:anna
edge-low:x:1999:anna
edge-high:x:3000:anna
EOF
cat > "$WORK/pdb" <<'EOF'
Unix username:        adminuser
NT username:          adminuser
Account Flags:        [U          ]
User SID:             S-1-5-21-1-2-3-1000
---------------
Unix username:        anna
NT username:          anna
Account Flags:        [U          ]
---------------
Unix username:        bob
Account Flags:        [DU         ]
---------------
Unix username:        Zed
Account Flags:        [U          ]
EOF
both "accounts, locked ones, groups, a comment with commas" x
: > "$WORK/pdb"
both "no accounts" x
cat > "$WORK/pdb" <<'EOF'
Unix username:        anna
Account Flags:        [U          ]
EOF
: > "$WORK/group"
both "no groups" x
touch "$WORK/fail-pdbedit"
compare "pdbedit fails (users)" list rc-only
rm -f "${WORK:?}/fail-pdbedit"
printf 'Unix username:        anna\nAccount Flags:        [U          ]\n---------------\nUnix username:        bob\nAccount Flags:        [U          ]\n' > "$WORK/pdb"
printf 'staff:x:2000:anna\n' > "$WORK/group"
details "details of a local user with a full name" user anna
details "details of a local user without one" user bob
details "details of a local user that is not there" user nobody rc-only
details "details of a user in other case" user Anna rc-only
details "details of a local group" group staff
details "details of a local group that is not there" group nobody rc-only

echo "-- the domain"
export HS_USERS_BACKEND=ad
printf '[{"name":"dc1","type":"container","status":"Running","expanded_devices":{}},{"name":"web","type":"container","status":"Running","expanded_devices":{}}]\n' > "$WORK/instances.json"
printf 'dc1 RUNNING\nweb RUNNING\n' > "$WORK/instances.csv"
cat > "$WORK/people.dc1" <<'EOF'
# record 1
dn: CN=Anna A,CN=Users,DC=home,DC=lan
sAMAccountName: anna
displayName: Anna A
userAccountControl: 512
primaryGroupID: 513

# record 2
dn: CN=Bob,CN=Users,DC=home,DC=lan
sAMAccountName: bob
userAccountControl: 514
primaryGroupID: 513

# record 3
dn: CN=krbtgt,CN=Users,DC=home,DC=lan
sAMAccountName: krbtgt
userAccountControl: 514
primaryGroupID: 513

# record 4
dn: CN=Administrator,CN=Users,DC=home,DC=lan
sAMAccountName: Administrator
userAccountControl: 66048
primaryGroupID: 513

# record 5
dn: CN=Zoe,CN=Users,DC=home,DC=lan
sAMAccountName: zoe
displayName:: WsO2ZSBNw7xsbGVy
userAccountControl: 512
primaryGroupID: 1105

# record 6
dn: CN=dns-dc1,CN=Users,DC=home,DC=lan
sAMAccountName: dns-dc1
userAccountControl: 514
primaryGroupID: 513

# record 7
dn: CN=Long Name With A Very Long Distinguished Name Folded By The Tool,CN=Users,DC=home,DC=lan
sAMAccountName: long
displayName: A folded
  display name
userAccountControl: 512
primaryGroupID: 513

# returned 7 records
EOF
sed -i 's/^dn: CN=Long Name With A Very Long Distinguished Name Folded By The Tool,CN=Users,DC=home,DC=lan$/dn: CN=Long Name With A Very Long Distinguished Name Folded By\n The Tool,CN=Users,DC=home,DC=lan/' "$WORK/people.dc1"
cat > "$WORK/groups.dc1" <<'EOF'
# record 1
dn: CN=Family,CN=Users,DC=home,DC=lan
sAMAccountName: Family
member: CN=Anna A,CN=Users,DC=home,DC=lan
member: CN=Bob,CN=Users,DC=home,DC=lan
member: cn=zoe,cn=users,dc=home,dc=lan
member: CN=Long Name With A Very Long Distinguished Name Folded By
 The Tool,CN=Users,DC=home,DC=lan

# record 2
dn: CN=Domain Users,CN=Users,DC=home,DC=lan
sAMAccountName: Domain Users

# record 3
dn: CN=Domain Admins,CN=Users,DC=home,DC=lan
sAMAccountName: Domain Admins
member: CN=Administrator,CN=Users,DC=home,DC=lan

# record 4
dn: CN=Administrators,CN=Builtin,DC=home,DC=lan
sAMAccountName: Administrators
member: CN=Administrator,CN=Users,DC=home,DC=lan

# record 5
dn: CN=DnsAdmins,CN=Users,DC=home,DC=lan
sAMAccountName: DnsAdmins

# record 6
dn: CN=Empty,CN=Users,DC=home,DC=lan
sAMAccountName: Empty

# record 7
dn: CN=Enterprise Admins,CN=Users,DC=home,DC=lan
sAMAccountName: Enterprise Admins
member: CN=Administrator,CN=Users,DC=home,DC=lan

# record 8
dn:: Q049w5xtbGF1dCxDTj1Vc2VycyxEQz1ob21lLERDPWxhbg==
sAMAccountName:: w5xtbGF1dA==
member: CN=Bob,CN=Users,DC=home,DC=lan

# returned 8 records
EOF
both "the users and groups of a domain"
printf 'dn: CN=Anna A,CN=Users,DC=home,DC=lan\ndisplayName:: WsO2ZSBN\n w7xsbGVy\nmail: anna@home.lan\n' > "$WORK/entry"
details "details of a domain user: base64, a folded line, a missing field" user anna
details "details of a domain user in other case" user ANNA
printf 'dn: CN=Bob,CN=Users,DC=home,DC=lan\n' > "$WORK/entry"
details "details of a domain user with no field" user bob
printf 'dn: CN=Anna A,DC=h\ndescription:: b25lCnR3bwl0aHJlZQ==\nMAIL: shouting@home.lan\ndisplayName:  two spaces\n' > "$WORK/entry"
details "details with a value that has a line end and a tab, other case of an attribute, two spaces" user anna
details "details of a domain user that is not there" user nobody rc-only
details "details of a user: a name that tries to change the filter" user 'anna)(objectClass=*' rc-only
printf 'dn: CN=Family,DC=h\ndescription: Our family\n' > "$WORK/entry"
details "details of a domain group" group Family
details "details of a domain group in other case" group family
details "details of a domain group that is not there" group nobody rc-only
touch "$WORK/fail-entry"
details "the search of one entry fails" user anna rc-only
rm -f "${WORK:?}/fail-entry"
printf 'dn: CN=Ghost,DC=h\ndisplayName: Ghost Name\nuserAccountControl: 514\n\ndn: CN=Real,DC=h\nsAMAccountName: real\n' > "$WORK/people.dc1"
printf 'dn: CN=G,DC=h\nsAMAccountName: g\nmember: CN=Real,DC=h\n' > "$WORK/groups.dc1"
both "a record without a name hands its values to the next one"
: > "$WORK/people.dc1"; : > "$WORK/groups.dc1"
both "an empty directory"
cp "$WORK/people.dc1" "$WORK/people.dc2"; cp "$WORK/groups.dc1" "$WORK/groups.dc2"
printf 'dn: CN=Two,DC=h\nsAMAccountName: two\nuserAccountControl: 512\nprimaryGroupID: 513\n' > "$WORK/people.dc2"
printf '[{"name":"dc10","type":"container","status":"Running","expanded_devices":{}},{"name":"dc2","type":"container","status":"Running","expanded_devices":{}}]\n' > "$WORK/instances.json"
printf 'dc10 RUNNING\ndc2 RUNNING\n' > "$WORK/instances.csv"
both "the first of dc1, dc2 that exists is the controller"
printf 'dcName = "dc2"\n' > "$WORK/machine.toml"
both "dcName of machine.toml names the controller"
printf 'hostName = "h"\n' > "$WORK/machine.toml"
export HS_DC=dc2
both "HS_DC names the controller"
unset HS_DC

echo "-- refusals: the same exit code"
printf '[{"name":"web","type":"container","status":"Running","expanded_devices":{}}]\n' > "$WORK/instances.json"
printf 'web RUNNING\n' > "$WORK/instances.csv"
both "no instance dc1" x rc-only
printf '[{"name":"dc1","type":"container","status":"Stopped","expanded_devices":{}}]\n' > "$WORK/instances.json"
printf 'dc1 STOPPED\n' > "$WORK/instances.csv"
both "the controller is not running" x rc-only
printf '[{"name":"dc1","type":"container","status":"Running","expanded_devices":{}}]\n' > "$WORK/instances.json"
printf 'dc1 RUNNING\n' > "$WORK/instances.csv"
touch "$WORK/fail-groups"
compare "the search of the groups fails (groups)" groups rc-only
rm -f "${WORK:?}/fail-groups"

echo "-- the row"
printf '#!/usr/bin/env bash\necho "$*" >> "%s"\n' "$WORK/hobnix-words" > "$WORK/hobnix-words.sh"; chmod +x "$WORK/hobnix-words.sh"
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys users list
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys users groups
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys users details anna
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys users group-details Family
check_eq "the rows run hobnix users --list, --groups and --details" "users --list
users --groups
users --details user anna
users --details group Family" "$(cat "$WORK/hobnix-words" 2>/dev/null)"
if command -v hobnix >/dev/null 2>&1; then skip "a hobnix on PATH: the fallback is not reached"
else
  : > "$WORK/people.dc1"; : > "$WORK/groups.dc1"
  printf 'dn: CN=A,DC=h\nsAMAccountName: a\nuserAccountControl: 512\nprimaryGroupID: 513\n' > "$WORK/people.dc1"
  answer sh bash "$SCRIPTS/manage-users.sh" --list
  answer rs env HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys users list
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.rc" "$WORK/rs.rc"; then pass "hs sys users list without the program runs manage-users.sh"
  else fail "the fallback differs: $(cat "$WORK/sh.out") | $(cat "$WORK/rs.out")"; fi
fi
finish
