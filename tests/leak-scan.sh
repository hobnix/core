#!/usr/bin/env bash
# scripts/dev/leak-scan.py: a published contact address in a community file is not a `mail` finding; the same address elsewhere is one, and
# the other kinds still apply to a community file. A fixture folder; the address is built at run time, so the scan of this file stays empty.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
LS=$ROOT/scripts/dev/leak-scan.py
FX=$WORK/fx
mkdir -p "$FX/.github" "$FX/docs"
addr="contact@""project.org"
for f in CODE_OF_CONDUCT.md .github/SECURITY.md; do echo "Write to $addr." > "$FX/$f"; done
scan() { rc=0; out=$(python3 "$LS" "$FX" --all-files "$@" 2>&1) || rc=$?; }
scan
check_eq "a contact address in a community file is no finding" "0:" "$rc:$out"
echo "Write to $addr." > "$FX/docs/SECURITY.md"
echo "Write to $addr." > "$FX/README.md"
scan
check_eq "elsewhere it is a finding" "README.md:1: mail: $addr docs/SECURITY.md:1: mail: $addr" "$(sort <<<"$out" | paste -sd' ')"
rm "$FX/docs/SECURITY.md" "$FX/README.md"
echo 'project\.org' > "$WORK/patterns"
scan --patterns "$WORK/patterns"
check_eq "own patterns apply to a community file" 1 "$rc"
check_out "the own finding is named" 'CODE_OF_CONDUCT.md:1: own: project.org' echo "$out"
finish
