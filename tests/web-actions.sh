#!/usr/bin/env bash
# No action row (`{#snippet actions()}` or an element with class actions/acts/*-actions) with more than three visible Buttons, with no baseline
# and no list (#457, #1450, scripts/dev/web-actions.py): the real tree passes, a fixture with four visible buttons fails, a Menu does not count.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
AC=$ROOT/scripts/dev/web-actions.py
python3 "$AC" >/dev/null 2>&1; check_eq "no action row of the real tree is over three" 0 "$?"
FX=$WORK/fixture
mkdir -p "$FX/pages"
three='{#snippet actions()}<Button>A</Button><Button>B</Button><Button>C</Button>{/snippet}'
four='{#snippet actions()}<Button>A</Button><Button>B</Button><Button>C</Button><Button>D</Button>{/snippet}'
printf '<PageHeader title="x">%s</PageHeader>\n' "$three" > "$FX/pages/A.svelte"
python3 "$AC" --root "$FX" >/dev/null 2>&1; check_eq "three visible buttons pass" 0 "$?"
printf '<PageHeader title="x">%s</PageHeader>\n' "$four" > "$FX/pages/A.svelte"
out=$(python3 "$AC" --root "$FX" 2>&1); rc=$?
check_eq "four visible buttons fail" 1 "$rc"
check_match "the file and the count are named" 'pages/A.svelte: 4 visible buttons in an action row > 3' "$out"
printf '<div class="head-actions"><Button>A</Button><Button>B</Button><Button>C</Button><Button>D</Button></div>\n' > "$FX/pages/A.svelte"
python3 "$AC" --root "$FX" >/dev/null 2>&1; check_eq "four buttons in a div.actions row fail" 1 "$?"
printf '<PageHeader>{#snippet actions()}<Button>A</Button><Button>B</Button><Menu><Button>C</Button><Button>D</Button></Menu>{/snippet}</PageHeader>\n' > "$FX/pages/A.svelte"
python3 "$AC" --root "$FX" >/dev/null 2>&1; check_eq "buttons inside a Menu do not count" 0 "$?"
printf '<div class="dialog-actions"><Button>A</Button>{#if x}<Button>B</Button>{/if}{#if y}<Button>C</Button>{:else}<Button>D</Button>{/if}</div>\n' > "$FX/pages/A.svelte"
python3 "$AC" --root "$FX" >/dev/null 2>&1; check_eq "the branches of an if/else are alternatives, not counted together" 0 "$?"
printf '<div class="dialog-actions"><Button>A</Button>{#if y}<Button>B</Button><Button>C</Button><Button>D</Button>{:else}<Button>E</Button>{/if}</div>\n' > "$FX/pages/A.svelte"
python3 "$AC" --root "$FX" >/dev/null 2>&1; check_eq "a branch that shows four buttons at once fails" 1 "$?"
printf '<div class="row"><Button>A</Button><Button>B</Button><Button>C</Button><Button>D</Button></div>\n' > "$FX/pages/A.svelte"
python3 "$AC" --root "$FX" >/dev/null 2>&1; check_eq "a row that is not an action row is not counted" 0 "$?"
printf '<PageHeader title="x">%s</PageHeader>\n' "$four" > "$FX/pages/A.svelte"
printf 'file\tbuttons\npages/A.svelte\t4\n' > "$WORK/base.tsv"
python3 "$AC" --root "$FX" --baseline "$WORK/base.tsv" >/dev/null 2>&1; check_eq "there is no option that lets a file off" 2 "$?"
check_eq "there is no baseline file in the repository" "no" "$([ -e "$ROOT/tests/web-actions.tsv" ] && echo yes || echo no)"
finish
