#!/usr/bin/env bash
# No raw input/select/textarea or hex colour outside web/src/ui and no svelte-ignore in web/src, no baseline (tests/web-ratchet-test.py):
# the real tree passes, a fixture shows each finding failing; an own scoped <style> block is allowed.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
RT=$ROOT/tests/web-ratchet-test.py
python3 "$RT" >/dev/null 2>&1; check_eq "real tree passes" 0 "$?"
FX=$WORK/fixture
mkdir -p "$FX/ui" "$FX/pages"
printf '<div>x</div>\n<style>.a { color: var(--fg); }</style>\n' > "$FX/pages/A.svelte"
printf '<input />\n' > "$FX/ui/TextInput.svelte"
python3 "$RT" --root "$FX" >/dev/null 2>&1; check_eq "own style block and ui/ markup pass" 0 "$?"
printf '<input /><select></select>\n' > "$FX/pages/B.svelte"
out=$(python3 "$RT" --root "$FX" 2>&1); rc=$?
check_eq "raw controls fail" 1 "$rc"
check_match "raw input is named" 'pages/B.svelte: 1 raw input' "$out"
printf '<style>.a { color: #fff; }</style>\n' > "$FX/pages/B.svelte"
out=$(python3 "$RT" --root "$FX" 2>&1); rc=$?
check_eq "hex colour fails" 1 "$rc"
check_match "hex colour is named" 'pages/B.svelte: 1 raw hex' "$out"
printf '<!-- svelte-ignore a11y_x -->\n<div></div>\n' > "$FX/pages/B.svelte"
out=$(python3 "$RT" --root "$FX" 2>&1); rc=$?
check_eq "svelte-ignore fails" 1 "$rc"
check_match "svelte-ignore is named" 'pages/B.svelte:1: svelte-ignore' "$out"
finish
