#!/usr/bin/env bash
# The script of the unit hs-nss-warm (capabilities/samba/module.nix), taken out of the Nix text and run as NixOS runs it (set -e), against a
# fake getent, clock and journal: which lookups it makes and what it logs for a slow one. No root needed.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"

# shellcheck disable=SC2016
sed -n '/^  systemd\.services\.hs-nss-warm = /,/^  };/p' "$ROOT/capabilities/samba/module.nix" |
  sed -n "/^    script = ''\$/,/^    '';\$/p" | sed '1d;$d' | tr -d '\r' |
  sed -e 's/\${adminUser}/boss/g' -e 's/\${lib\.toLower ad\.realm}/ad.home.lan/g' > "$WORK/script.sh"
check "the script is found in the module" test -s "$WORK/script.sh"

mkdir "$WORK/bin"
cat > "$WORK/bin/getent" <<'F'
#!/usr/bin/env bash
{ printf 'getent'; printf ' [%s]' "$@"; echo; } >> "$WORK_DIR/calls"
echo "an answer"; echo "a complaint" >&2
exit "$GETENT_RC"
F
# every reading of the clock is STEP nanoseconds after the one before
cat > "$WORK/bin/date" <<'F'
#!/usr/bin/env bash
n=$(( $(cat "$WORK_DIR/clock") + STEP )); echo "$n" > "$WORK_DIR/clock"; echo "$n"
F
cat > "$WORK/bin/systemd-cat" <<'F'
#!/usr/bin/env bash
printf '%s | %s\n' "$*" "$(cat)" >> "$WORK_DIR/journal"
F
chmod +x "$WORK"/bin/*

warm() {   # warm <nanoseconds per reading of the clock> <exit status of getent>
  echo 0 > "$WORK/clock"; : > "$WORK/calls"; : > "$WORK/journal"
  rc=0; out=$(WORK_DIR=$WORK STEP=$1 GETENT_RC=$2 PATH=$WORK/bin:$PATH bash -e "$WORK/script.sh" 2>&1) || rc=$?
}
calls=$'getent [initgroups] [boss]\ngetent [group] [domain admins]\ngetent [hosts] [ad.home.lan]'

warm 1000000 0
check_eq "three lookups, each key one word" "$calls" "$(cat "$WORK/calls")"
check_eq "fast: status 0, nothing printed, nothing logged" "0::" "$rc:$out:$(cat "$WORK/journal")"
warm 2000000000 2
check_eq "failing lookups do not end the run" "$calls" "$(cat "$WORK/calls")"
check_eq "a slow run still ends with status 0 and prints nothing" "0:" "$rc:$out"
check_eq "a slow lookup is logged as written" '-t hs-nss-warm -p warning | slow: getent initgroups boss took 2000 ms
-t hs-nss-warm -p warning | slow: getent group "domain admins" took 2000 ms
-t hs-nss-warm -p warning | slow: getent hosts ad.home.lan took 2000 ms' "$(cat "$WORK/journal")"
finish
