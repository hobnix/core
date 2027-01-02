#!/usr/bin/env bash
# hs sys logs units|show: the Rust operations (rust:logs, hobnix_core::ops "logs units" and "logs show") and scripts/logs.sh side by side, with the
# same fake journalctl. The contract of the rows is stdout and the exit code, and so are the arguments journalctl is called with: all must be
# the same, byte for byte. `logs follow` is not ported: it stays in the script.
# Not compared, because the row does not promise it:
#   - the text on stderr of a refusal: the script prints its sentence, the program puts "hobnix: " before it;
#   - a journal line that is not UTF-8: the script passes the bytes on, the program writes the replacement character;
#   - the words after `units`: both ignore them, but only the script is tested with it here once.
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix (cargo build in rust/). Without one or off Linux the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT
export HS_LANG=en HS_PLAIN=1

cat > "$WORK/journalctl" <<'FAKE'
#!/usr/bin/env bash
printf '%s\n' "$*" > "$(dirname "$0")/args"
printf -- '-- Boot abcdef --\n2026-10-08T05:00:00+0000 host sshd[1]: Accepted key\n--x kept\n-- \n2026-10-08T05:00:01+0000 host kernel: error on sdz\nlast line without newline'
FAKE
chmod +x "$WORK/journalctl"
export HS_JOURNALCTL=$WORK/journalctl

# answer <tool> <words...>: stdout, then the exit code, then the arguments of journalctl
answer() {
  local tool=$1; shift
  rm -f "$WORK/args"
  local out rc=0
  if [ "$tool" = bash ]; then out=$(bash "$root/scripts/logs.sh" "$@" 2>/dev/null </dev/null; echo "rc=$?")
  else out=$("$bin" logs "$@" 2>/dev/null </dev/null; echo "rc=$?"); fi
  printf '%s\n%s\n' "$out" "$(cat "$WORK/args" 2>/dev/null || echo no-call)"
  return $rc
}
same() {   # same <words...>
  check_eq "logs $*" "$(answer bash "$@")" "$(answer rust "$@")"
}

echo "-- units"
same units
same units extra words
echo "-- show: the arguments"
same show
same show --unit jobs --level err --since 1h --lines 50
same show --unit kernel --level warning --since boot
same show --unit zfs
same show --unit incus --level warning
same show --unit samba --since boot
same show --unit ssh --level err
same show --unit all --level info --since today
same show --unit jobs --unit ssh
echo "-- show: the count"
same show --lines 1
same show --lines 0
same show --lines 000
same show --lines 007
same show --lines 2000
same show --lines 2001
same show --lines 99999
same show --lines 99999999999999999999999999
echo "-- show: what is refused"
same show --unit sshd
same show --unit ""
same show --level debug
same show --since yesterday
same show --lines many
same show --lines ""
same show --lines -5
same show --lines 1.5
same show --bogus
same show --unit=jobs
same show --unit
same show --lines many --unit sshd
echo "-- the words of the call"
same
same units2
same follow-not-ported-here-is-bash-only
echo "-- a slow journalctl: both wait for it (the program stopped it after 30 s before, #2009)"
cat > "$WORK/slow-journalctl" <<'FAKE'
#!/usr/bin/env bash
printf '%s\n' "$*" > "$(dirname "$0")/args"
sleep 31
printf '2026-10-08T05:00:00+0000 host hs-backup[1]: late line\n'
FAKE
chmod +x "$WORK/slow-journalctl"
export HS_JOURNALCTL=$WORK/slow-journalctl
same show --unit jobs --level warning --since 1h --lines 50
echo "-- no journalctl: nothing is printed and it ends well"
export HS_JOURNALCTL=$WORK/not-there
same show
same show --unit jobs
finish
