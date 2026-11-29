#!/usr/bin/env bash
# hs sys ct list: the Rust operation (rust:ct, hobnix_core::ops "instance list") and manage-ct.sh --list side by side, with the same
# answer of a fake incus. The contract of the row is stdout and the exit code: both must be the same, byte for byte.
# Not compared, because Incus does not do it or the row does not promise it:
#   - the text on stderr when incus fails: the shell passes on what incus said, the program puts it into its own line;
#   - the exit code of an incus that fails with another code than 1: the shell passes the code on, the program exits 1;
#   - an incus that ends well and prints nothing: the shell lists nothing with exit 0, the program exits 1;
#   - JSON that Incus does not produce (a config value that is not a text, a usage that is not a whole number, expanded_devices
#     that is not an object): jq prints it or fails in the middle of the list, the program refuses with exit 1;
#   - no incus at all: exit 127 of bash, exit 2 of the program;
#   - words after the list (hs sys ct list <word>, also --plain and --dry-run): manage-ct.sh --list exits 0 (--plain gives the
#     table for people), the program refuses them with exit 1;
#   - HS_INCUS: only the program asks the client it names; manage-ct.sh, also as the fallback of the row, does not read it.
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix (cargo build in rust/). Without one, off Linux or without jq, the
# test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
command -v jq >/dev/null 2>&1 || { echo "  skip  needs jq"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_INCUS
export HS_LANG=en HS_PLAIN=1

# The program clears the environment of what it starts, so the fake takes what to answer from files.
mkdir -p "$WORK/bin"
cat > "$WORK/bin/incus" <<FAKE
#!/usr/bin/env bash
if [ "\$*" != "list -f json" ]; then echo "\$*" >> "$WORK/other-calls"; exit 3; fi
cat "$WORK/fixture.json"
cat "$WORK/incus-stderr" >&2
exit "\$(cat "$WORK/incus-rc")"
FAKE
chmod +x "$WORK/bin/incus"
export PATH=$WORK/bin:$PATH
: > "$WORK/incus-stderr"; echo 0 > "$WORK/incus-rc"

answer() {   # answer <side> <command...>: stdout, stderr and exit code into files
  local side=$1 rc=0; shift
  timeout 20 "$@" </dev/null >"$WORK/$side.out" 2>"$WORK/$side.err" || rc=$?
  echo "$rc" > "$WORK/$side.rc"
}
same_answer() {   # same_answer <what> <side> <side>: stdout and exit code, and stderr after a success
  local what=$1 a=$2 b=$3
  if cmp -s "$WORK/$a.out" "$WORK/$b.out" && cmp -s "$WORK/$a.rc" "$WORK/$b.rc" &&
     { [ "$(cat "$WORK/$a.rc")" != 0 ] || cmp -s "$WORK/$a.err" "$WORK/$b.err"; }; then
    pass "same: $what"
  else
    fail "differs: $what: $a rc $(cat "$WORK/$a.rc") $(cat -A "$WORK/$a.out" | head -c 600) | $b rc $(cat "$WORK/$b.rc") $(cat -A "$WORK/$b.out" | head -c 600) $(head -c 300 "$WORK/$b.err")"
  fi
}
compare() {   # compare <what> <lines>: the answer of incus on stdin; both give this many lines and the same bytes
  cat > "$WORK/fixture.json"
  answer sh bash "$SCRIPTS/manage-ct.sh" --list
  answer rs "$bin" ct --list
  same_answer "$1" sh rs
  # two empty answers are the same too: the shell must have listed what the case is about
  check_eq "$1: lines and exit code" "$2 0" "$(wc -l < "$WORK/sh.out" | tr -d ' ') $(cat "$WORK/sh.rc")"
}

echo "-- shell and Rust give the same lines"
compare "no instance" 0 <<'JSON'
[]
JSON

compare "the instances of tests/ct-read.sh" 3 <<'JSON'
[{"name":"web","type":"container","status":"Running","state":{"network":{"eth0":{"addresses":[{"family":"inet6","address":"fe80::1"},{"family":"inet","address":"10.10.95.21"}]}}},
  "expanded_devices":{"eth0":{"hwaddr":"00:16:3e:00:00:01"}}},
 {"name":"db","type":"container","status":"Stopped","state":{"network":null},"expanded_devices":{"eth0":{"name":"eth0"}}},
 {"name":"vm1","type":"virtual-machine","status":"Running","state":{"network":{"enp5s0":{"addresses":[{"family":"inet","address":"10.10.95.40"}]}}},
  "expanded_devices":{"eth0":{"hwaddr":"00:16:3e:00:00:03"}}}]
JSON

compare "state and network that are not there, and which interface counts" 7 <<'JSON'
[{"name":"no-network","type":"container","status":"Stopped","state":{"network":null},"expanded_devices":{}},
 {"name":"null-state","type":"container","status":"Stopped","state":null,"expanded_devices":{}},
 {"name":"no-state","type":"container","expanded_devices":{}},
 {"name":"null-status","type":"container","status":null,"expanded_devices":{}},
 {"name":"eth0-without-inet","status":"Running","state":{"network":{"eth0":{"addresses":[{"family":"inet6","address":"fe80::2"}]},
   "enp5s0":{"addresses":[{"family":"inet","address":"10.0.0.9"}]}}},"expanded_devices":{}},
 {"name":"inet-without-address","status":"Running","state":{"network":{"eth0":{"addresses":[{"family":"inet"},{"family":"inet","address":"10.0.0.8"}]}}},"expanded_devices":{}},
 {"name":"empty-address","status":"Running","state":{"network":{"eth0":{"addresses":[{"family":"inet","address":""}]}}},"expanded_devices":{}}]
JSON

compare "limits, autostart, MAC address, nesting and root size" 5 <<'JSON'
[{"name":"set","config":{"limits.memory":"4GiB","limits.cpu":"2","boot.autostart":"true","security.nesting":"true"},
  "expanded_devices":{"eth0":{"hwaddr":"00:16:3e:00:00:01"},"root":{"type":"disk","path":"/","size":"20GiB"}}},
 {"name":"unset","config":{},"expanded_devices":{"eth0":{},"root":{"type":"disk","path":"/"}}},
 {"name":"empty","config":{"limits.memory":"","limits.cpu":"","boot.autostart":"false","security.nesting":""},
  "expanded_devices":{"eth0":{"hwaddr":""},"root":{"type":"disk","path":"/","size":""}}},
 {"name":"autostart-1","config":{"boot.autostart":"1"},"expanded_devices":{}},
 {"name":"no-config","expanded_devices":{}}]
JSON

compare "snapshots" 5 <<'JSON'
[{"name":"none","snapshots":null,"expanded_devices":{}},
 {"name":"empty-list","snapshots":[],"expanded_devices":{}},
 {"name":"one","snapshots":[{"created_at":"2026-11-20T01:02:03.5Z"}],"expanded_devices":{}},
 {"name":"three","snapshots":[{"created_at":"2026-01-01T00:00:00Z"},{"created_at":"2026-02-01T00:00:00Z"},{"created_at":"2026-03-01T00:00:00Z"}],"expanded_devices":{}},
 {"name":"short-and-empty","snapshots":[{"created_at":"2026"}],"expanded_devices":{}}]
JSON

compare "a snapshot without a time, or with an empty one" 2 <<'JSON'
[{"name":"no-time","snapshots":[{}],"expanded_devices":{}},
 {"name":"empty-time","snapshots":[{"created_at":""}],"expanded_devices":{}}]
JSON

compare "memory and CPU use" 4 <<'JSON'
[{"name":"missing","state":{},"expanded_devices":{}},
 {"name":"zero","state":{"memory":{"usage":0},"cpu":{"usage":0}},"expanded_devices":{}},
 {"name":"large","state":{"memory":{"usage":123456789012},"cpu":{"usage":123456789012}},"expanded_devices":{}},
 {"name":"largest","state":{"memory":{"usage":9223372036854775807},"cpu":{"usage":9223372036854775807}},"expanded_devices":{}}]
JSON

compare "disks that count as bindings" 3 <<'JSON'
[{"name":"root-only","expanded_devices":{"root":{"type":"disk","path":"/"}}},
 {"name":"two-binds","expanded_devices":{"root":{"type":"disk","path":"/"},"media":{"type":"disk","path":"/media"},"data":{"type":"disk","path":"/data"},"eth0":{"type":"nic"}}},
 {"name":"no-path","expanded_devices":{"root":{"type":"disk","path":"/"},"iso":{"type":"disk","source":"/x.iso"},"gone":null,"eth0":{"type":"nic","path":"/x"}}}]
JSON

compare "last start and owner" 7 <<'JSON'
[{"name":"no-start","expanded_devices":{}},
 {"name":"empty-start","last_used_at":"","expanded_devices":{}},
 {"name":"never","last_used_at":"0001-01-01T00:00:00Z","expanded_devices":{}},
 {"name":"started","last_used_at":"2026-11-28T10:11:12.123456789Z","expanded_devices":{}},
 {"name":"short-start","last_used_at":"2026T1T","expanded_devices":{}},
 {"name":"empty-owner","config":{"user.hs.managed_by":""},"expanded_devices":{}},
 {"name":"owned","config":{"user.hs.managed_by":"game-servers"},"expanded_devices":{}}]
JSON

# the JSON escapes reach jq and the program as a tab, a newline, a carriage return, a backslash and the other control characters
compare "characters that need escaping, and slices counted in characters" 2 <<'JSON'
[{"name":"escapes","status":"a\tb\\c","config":{"limits.cpu":"Grüße\tx\\y\nz\r","limits.memory":"\u0000\u0001\u001b\u007f","user.hs.managed_by":"a\tb"},
  "snapshots":[{"created_at":"Grüße\tx\\y\nz"}],"last_used_at":"Grüße-Grüße-Grüße-Grüße","expanded_devices":{}},
 {"name":"emoji","snapshots":[{"created_at":"123456789🙂🙂"}],"last_used_at":"123456789012345678🙂T","expanded_devices":{}}]
JSON

echo "-- incus refuses: nothing on stdout and exit 1 on both sides"
: > "$WORK/fixture.json"; echo "Error: not authorized" > "$WORK/incus-stderr"; echo 1 > "$WORK/incus-rc"
answer sh bash "$SCRIPTS/manage-ct.sh" --list
answer rs "$bin" ct --list
same_answer "incus refuses" sh rs
check_eq "nothing is listed" "0 1" "$(wc -c < "$WORK/rs.out" | tr -d ' ') $(cat "$WORK/rs.rc")"
check_eq "the program's line holds what incus said" "hobnix: incus list instances: exited with 1: Error: not authorized" "$(cat "$WORK/rs.err")"
: > "$WORK/incus-stderr"; echo 0 > "$WORK/incus-rc"

echo "-- through the dispatcher"
cat > "$WORK/fixture.json" <<'JSON'
[{"name":"web","type":"container","status":"Running","expanded_devices":{}}]
JSON
answer sh bash "$SCRIPTS/manage-ct.sh" --list
for caller in web ui timer test; do
  answer rs env HOBNIX_BIN="$bin" HS_CALLER="$caller" bash "$SCRIPTS/lib/hs.sh" sys ct list
  same_answer "hs sys ct list with the program (HS_CALLER=$caller)" sh rs
done
printf '#!/usr/bin/env bash\necho "$*" >> "%s"\n' "$WORK/hobnix-words" > "$WORK/hobnix-words.sh"; chmod +x "$WORK/hobnix-words.sh"
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys ct list
check_eq "the row runs hobnix ct --list" "ct --list" "$(cat "$WORK/hobnix-words" 2>/dev/null)"
if command -v hobnix >/dev/null 2>&1; then skip "a hobnix on PATH: the fallback is not reached"
else
  answer fallback env HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys ct list
  same_answer "hs sys ct list without the program runs manage-ct.sh" sh fallback
fi

check_eq "incus was only asked for the list" "" "$(cat "$WORK/other-calls" 2>/dev/null)"
finish
