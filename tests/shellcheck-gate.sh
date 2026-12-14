#!/usr/bin/env bash
# The shellcheck gate (scripts/dev/shellcheck-gate.sh, ADR 0035): a file without a finding passes, one with a finding or with a disable
# comment fails, and there is no baseline file to hide behind. The real tree is checked on one small file.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
have shellcheck || { skip "shellcheck is not installed"; finish; exit 0; }
GATE=$ROOT/scripts/dev/shellcheck-gate.sh
FX=$WORK/fixture
mkdir -p "$FX/scripts"
printf '#!/bin/bash\ncd /a || exit 1\n' > "$FX/scripts/x.sh"
out=$(bash "$GATE" --root "$FX" scripts/x.sh 2>&1); rc=$?
check_eq "a clean file passes" 0 "$rc"
printf '#!/bin/bash\ncd /a\ncd /b\n' > "$FX/scripts/x.sh"
out=$(bash "$GATE" --root "$FX" scripts/x.sh 2>&1); rc=$?
check_eq "a file with findings fails" 1 "$rc"
check_match "the findings are printed with the file" 'scripts/x.sh:2:1: warning' "$out"
printf '#!/bin/bash\n# shellcheck disable=SC2164\ncd /a || exit 1\n' > "$FX/scripts/x.sh"
out=$(bash "$GATE" --root "$FX" scripts/x.sh 2>&1); rc=$?
check_eq "a disable comment fails" 1 "$rc"
check_match "the disable comment is named" 'scripts/x.sh: .*disable comment is not allowed' "$out"
printf '#!/bin/bash\ncd /a || exit 1\n' > "$FX/scripts/x.sh"
printf '#!/bin/bash\ncd /a\n' > "$FX/scripts/y.sh"
out=$(bash "$GATE" --root "$FX" 2>&1); rc=$?
check_eq "without a file name every shell file is checked" 1 "$rc"
check_match "the file with the finding is named" 'scripts/y.sh:2' "$out"
check_eq "there is no baseline file in the repository" "no" "$([ -e "$ROOT/tests/shellcheck-ratchet.tsv" ] && echo yes || echo no)"
(cd "$ROOT" && bash "$GATE" scripts/lib/i18n.sh) >/dev/null 2>&1; check_eq "a real file passes" 0 "$?"
finish
