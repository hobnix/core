#!/usr/bin/env bash
# hs sys hardware: the Rust operation (rust:hardware, hobnix_core::ops "hardware") and scripts/hardware.sh side by side, over the same fixture
# of /proc/cpuinfo and /sys/class/hwmon. The contract of the row is stdout and the exit code: both must be the same, byte for byte.
# Not compared, because the script does not do what it says or the row does not promise it:
#   - a sensor value with a leading zero (bash reads it as octal, or stops with "value too great for base"), a minus sign inside the number
#     or a lone minus (bash does arithmetic on it); the program reads plain decimal text and leaves such a value out;
#   - a value above 9223372036854775807 (bash wraps around, the program leaves it out);
#   - text that is not UTF-8 in a label, a chip name or the model (the program shows U+FFFD);
#   - "core id" lines before the first "physical id" line (awk counts the missing id as the empty text, not as 0);
#   - a number with a fraction or an exponent in "physical id" or "core id" (the awk of the machine decides);
#   - files that cannot be read as root (-r is true for root, so the case needs another user);
#   - the order of file names that the glob puts by the locale: the program sorts the bytes, and the test runs with LC_ALL=C.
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
export HS_LANG=en HS_PLAIN=1 LC_ALL=C

answer() {   # answer <side> <command...>: stdout and exit code into files
  local side=$1 rc=0; shift
  timeout 20 "$@" </dev/null >"$WORK/$side.out" 2>"$WORK/$side.err" || rc=$?
  echo "$rc" > "$WORK/$side.rc"
}
same_answer() {   # same_answer <what>
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.rc" "$WORK/rs.rc"; then pass "same: $1"
  else fail "differs: $1: sh rc $(cat "$WORK/sh.rc") $(cat -A "$WORK/sh.out" | head -c 600) | rs rc $(cat "$WORK/rs.rc") $(cat -A "$WORK/rs.out" | head -c 600) $(head -c 300 "$WORK/rs.err")"; fi
}
chip() {   # chip <number> <name>: a folder hwmon<number> with its name
  mkdir -p "$HWMON/hwmon$1"; [ -z "${2+x}" ] || printf '%s\n' "$2" > "$HWMON/hwmon$1/name"
}
put() {   # put <number> <file> <content>: a file in a chip, with a newline
  printf '%s\n' "$3" > "$HWMON/hwmon$1/$2"
}
compare() {   # compare <what> <lines>: both read $CPUINFO and $HWMON and give this many lines, the same bytes
  answer sh env HS_CPUINFO="$CPUINFO" HS_HWMON_DIR="$HWMON" bash "$SCRIPTS/hardware.sh"
  answer rs env HS_CPUINFO="$CPUINFO" HS_HWMON_DIR="$HWMON" "$bin" hardware
  same_answer "$1"
  check_eq "$1: lines and exit code" "$2 0" "$(wc -l < "$WORK/sh.out" | tr -d ' ') $(cat "$WORK/sh.rc")"
}
fresh() { rm -rf "$HWMON" "$CPUINFO"; mkdir -p "$HWMON"; }
HWMON=$WORK/hwmon; CPUINFO=$WORK/cpuinfo

echo "-- shell and Rust give the same lines"
fresh
: > "$CPUINFO"
compare "nothing to read" 0

fresh
printf 'processor\t: 0\nvendor_id\t: GenuineIntel\nmodel name\t: Intel(R) Core(TM) i7-6700K CPU @ 4.00GHz\nphysical id\t: 0\ncore id\t\t: 0\ncpu cores\t: 4\n\nprocessor\t: 1\nmodel name\t: Intel(R) Core(TM) i7-6700K CPU @ 4.00GHz\nphysical id\t: 0\ncore id\t\t: 0\ncpu cores\t: 4\n\nprocessor\t: 2\nmodel name\t: Intel(R) Core(TM) i7-6700K CPU @ 4.00GHz\nphysical id\t: 0\ncore id\t\t: 1\ncpu cores\t: 4\n' > "$CPUINFO"
compare "hyper-threading: cores by physical and core id" 3

fresh
printf 'processor\t: 0\nmodel name\t: Two Sockets\nphysical id\t: 0\ncore id\t\t: 0\nprocessor\t: 1\nmodel name\t: Two Sockets\nphysical id\t: 1\ncore id\t\t: 0\n' > "$CPUINFO"
compare "two sockets with the same core id" 3

fresh
printf 'processor\t: 0\nmodel name\t: Virtual   CPU \t (spaces\t and tabs)\nprocessor\t: 1\ncpu cores\t: 2\n' > "$CPUINFO"
compare "a VM: cpu cores line, spaces in the model" 3

fresh
printf 'processor : 0\nprocessor : 1\nprocessor : 2\ncpu cores : lots\n' > "$CPUINFO"
compare "no core id and a cpu cores line that is no number: the threads" 2

fresh
printf 'processor : 0\ncpu cores : 0\nprocessor : 1\n' > "$CPUINFO"
compare "cpu cores 0: the threads" 2

fresh
printf 'model name\t: Only a model\n' > "$CPUINFO"
compare "a model and no processor line" 1

fresh
printf 'processor\t: 0\nmodel name:Compact\n' > "$CPUINFO"
compare "a model line without blanks around the colon" 3

fresh
rm -f "$CPUINFO"
compare "no cpuinfo file" 0

fresh
printf 'processor\t: 0\n' > "$CPUINFO"
chip 0 coretemp
put 0 temp1_input 45000; put 0 temp1_label "Package id 0"
put 0 temp2_input 41999; put 0 temp2_label "Core 0"
put 0 temp3_input 62000; put 0 temp3_label "Core 1"
put 0 temp10_input 33000
chip 1 k10temp
put 1 temp1_input 60500; put 1 temp1_label Tctl
put 1 temp2_input 55000
compare "CPU sensors and their names" 8

fresh
chip 0 nct6798
put 0 temp1_input 30000
put 0 temp2_input 31000; put 0 temp2_label SYSTIN
put 0 temp3_input 0
put 0 temp4_input 1000; put 0 temp4_label LOW
put 0 temp5_input 149999; put 0 temp5_label HIGH
put 0 temp6_input 150000; put 0 temp6_label TOOHOT
put 0 temp7_input 999; put 0 temp7_label TOOCOLD
put 0 temp8_input ""
put 0 temp9_input 4x
put 0 temp11_input 29000; put 0 temp11_label "  two   spaces  "
put 0 fan1_input 1200; put 0 fan1_label CPU_FAN
put 0 fan2_input 0
put 0 fan3_input -5
put 0 fan4_input 12.5
put 0 fan5_input 900; put 0 fan5_label ""
put 0 fan10_input 7
compare "board chip: limits, empty and broken values, labels and fans" 9

fresh
for n in nvme drivetemp nvidia amdgpu iwlwifi iwlwifi_1 coretemp; do chip "${#n}$n" "$n"; put "${#n}$n" temp1_input 40000; put "${#n}$n" fan1_input 100; done
chip 1
put 1 temp1_input 40000
compare "chips that are left out, and a chip without a name" 2

fresh
chip 0 "it8688"
put 0 temp1_input 40000
chip 2 "it8688"
put 2 temp1_input 41000
chip 10 "ten"
put 10 temp1_input 42000
mkdir -p "$HWMON/hwmon3"; : > "$HWMON/hwmonfile"
compare "several chips in the order of the glob" 3

fresh
chip 0 "tab	in	name"
put 0 temp1_input 40000; put 0 temp1_label $'la\tb\r'
compare "a tab in a name and a carriage return in a label" 1

echo "-- the exit code is 0 for a folder that is not there"
answer sh env HS_CPUINFO="$WORK/none" HS_HWMON_DIR="$WORK/none" bash "$SCRIPTS/hardware.sh"
answer rs env HS_CPUINFO="$WORK/none" HS_HWMON_DIR="$WORK/none" "$bin" hardware
same_answer "no folders"

echo "-- through the dispatcher"
fresh
printf 'processor\t: 0\nmodel name\t: Dispatch\n' > "$CPUINFO"
chip 0 nct; put 0 temp1_input 31000
answer sh env HS_CPUINFO="$CPUINFO" HS_HWMON_DIR="$HWMON" bash "$SCRIPTS/hardware.sh"
for caller in web ui timer test; do
  answer rs env HOBNIX_BIN="$bin" HS_CALLER="$caller" HS_CPUINFO="$CPUINFO" HS_HWMON_DIR="$HWMON" bash "$SCRIPTS/lib/hs.sh" sys hardware
  same_answer "hs sys hardware with the program (HS_CALLER=$caller)"
done
printf '#!/usr/bin/env bash\necho "$*" >> "%s"\n' "$WORK/hobnix-words" > "$WORK/hobnix-words.sh"; chmod +x "$WORK/hobnix-words.sh"
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys hardware
check_eq "the row runs hobnix hardware" "hardware" "$(cat "$WORK/hobnix-words" 2>/dev/null)"
if command -v hobnix >/dev/null 2>&1; then skip "a hobnix on PATH: the fallback is not reached"
else
  answer fallback env HS_CALLER=test HS_CPUINFO="$CPUINFO" HS_HWMON_DIR="$HWMON" bash "$SCRIPTS/lib/hs.sh" sys hardware
  cp "$WORK/fallback.out" "$WORK/rs.out"; cp "$WORK/fallback.rc" "$WORK/rs.rc"
  same_answer "hs sys hardware without the program runs hardware.sh"
fi
finish
