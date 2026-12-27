#!/usr/bin/env bash
# `hobnix forecast` (hobnix_core::forecast) and scripts/forecast.py side by side: the same words and the same input give the same line and the
# same exit code, over hand-made edges and many generated series. Not compared, because the program is stricter or differs on purpose: the text
# of a usage error; a number with underscores; readings that are not UTF-8. Also here: _cap_fc (scripts/lib/capacity.sh) picks the right one.
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix (cargo build in rust/). Without one, python3 or off Linux the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
command -v python3 >/dev/null 2>&1 || { echo "  skip  needs python3"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG
PY=$SCRIPTS/forecast.py
IN=$WORK/in

same() {   # same <what> <words...>: both read $IN
  local what=$1 py rs py_rc=0 rs_rc=0; shift
  py=$(python3 "$PY" "$@" <"$IN" 2>/dev/null) || py_rc=$?
  rs=$("$bin" forecast "$@" <"$IN" 2>/dev/null) || rs_rc=$?
  if [ "$py_rc:$py" = "$rs_rc:$rs" ]; then pass "same: $what ($py)"; else fail "differs: $what: py $py_rc:$py | rs $rs_rc:$rs"; fi
}
series() {   # series <count> <step seconds> <first used> <per step> <jitter> <size> <seed>
  awk -v n="$1" -v st="$2" -v a="$3" -v d="$4" -v j="$5" -v s="$6" -v seed="$7" 'BEGIN { srand(seed); for (i = 0; i < n; i++) printf "%.0f\t%.0f\t%.0f\n", 1800000000 + i * st, a + i * d + int((rand() - 0.5) * j), s }' >"$IN"
}
both() { same "$1, days" days-to-full "${@:2}"; same "$1, growth" growth-pct-per-day "${@:2}"; }

echo "-- series"
series 7 86400 0 10 0 100 1; both "a straight line"
series 7 86400 0 10 0 100 1; both "eight readings needed" --min-samples 8
series 7 86400 0 10 0 100 1; both "nine days needed" --min-days 9
series 7 86400 80 -1 0 100 1; both "shrinking"
series 7 86400 50 0 0 100 1; both "flat"
series 7 86400 94 1 0 100 1; both "full"
series 7 3600 0 10 0 100 1; both "a short span"
series 1 86400 1 1 0 100 1; both "one reading"
series 9 0 1 1 0 100 1; both "all at one time"
series 40 86400 0 10 0 1000 1; both "a window of five days" --window 5
series 40 86400 0 10 0 1000 1; both "a bad option value" --window x --min-days
series 7 86400 60 1 0 0 1; both "a size of zero"
for seed in 1 2 3 4 5 6 7 8 9 10 11 12; do
  series 720 3600 $((seed * 1000000000000 / 20)) $((seed * 37000000)) $((seed * 500000000)) 1000000000000 "$seed"; both "a month of hours, noisy, seed $seed"
  series 30 86400 $((seed * 100000)) $((seed * 997)) $((seed * 50)) $((seed * 1000000)) "$seed"; both "a month of days, seed $seed"
done
# whole numbers of days: the float error decides which side of the edge
for left in 1 3 7 30 41; do
  for step in 3 7 9 11 13; do series 9 86400 0 "$step" 0 $((8 * step + left * step)) 1; same "exactly $left days at $step a day" days-to-full; done
done
printf 'x y z\n1 2\n\n' >"$IN"; series_text=$(printf '%d\t%d\t100 more\n' 0 0 86400 10 172800 20 259200 30 345600 40 432000 50 518400 60); printf '%s\n' "$series_text" >>"$IN"
both "junk lines and a fourth column"
: >"$IN"; both "no input"

echo "-- wear"
w() { printf '%b' "$2" >"$IN"; same "$1" wear; }
w "nvme" 'Critical Warning: 0x00\nPercentage Used:                    37%\n'
w "nvme over 100" 'Percentage Used: 150%\n'
w "nvme number on the next line" 'Percentage Used:\n 12 %\n'
w "nvme without a percent sign" 'Percentage Used: 12\n'
w "not at the start of a line" ' Percentage Used: 12%\n'
w "a second line matches" 'Percentage Used: x\nPercentage Used: 5%\n'
w "sata" '177 Wear_Leveling_Count 0x0013 088 088 000 Pre-fail Always - 132\n'
w "sata over 100" '233 Media_Wearout_Indicator 0x0032 200 200 000 Old_age Always - 0\n'
w "sata, a value that is no number, then one that is" '231 SSD_Life_Left 0x0013 --- 0 0 P A - 0\n202 Percent_Lifetime_Remain 0x0030 097 097 001 Old_age Offline - 3\n'
w "sata with too few columns" '177 Wear_Leveling_Count 0x0013 088\n'
w "another attribute" '5 Reallocated_Sector_Ct 0x0033 100 100 010 Pre-fail Always - 0\n'
w "nothing" ''

echo "-- the age of the cache, and calls that are wrong"
: >"$IN"
for pair in "180000 0" "172656 0" "171000 0" "0 3600" "x 0" "5" ""; do
  read -ra words <<<"$pair"
  same "cache age $pair" cache-age-hours ${words[@]+"${words[@]}"}
done
same "an unknown word" nothing
same "no word"

echo "-- _cap_fc picks the program"
cat >"$WORK/hobnix" <<FAKE
#!/usr/bin/env bash
case "\$2" in probe) exit 0 ;; esac
echo from-hobnix
FAKE
printf '#!/usr/bin/env bash\nexit 2\n' >"$WORK/old-hobnix"
chmod +x "$WORK/hobnix" "$WORK/old-hobnix"
fc() { HOBNIX_BIN=$1 bash -c '. "$1/lib/capacity.sh"; _cap_fc cache-age-hours 7200 0' _ "$SCRIPTS"; }
check_eq "a hobnix that knows the command answers" "from-hobnix" "$(fc "$WORK/hobnix")"
check_eq "an older hobnix: the script answers" "2.0" "$(fc "$WORK/old-hobnix")"
check_eq "no hobnix at all: the script answers" "2.0" "$(fc /nonexistent)"
series 7 86400 0 10 0 100 1
check_eq "the probe leaves the input to the call" "4" "$(HOBNIX_BIN=$bin bash -c '. "$1/lib/capacity.sh"; _cap_fc days-to-full' _ "$SCRIPTS" <"$IN")"
finish
