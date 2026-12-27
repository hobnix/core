#!/usr/bin/env bash
# The [[operation]] tables of a package.toml (ADR 0045 step a, scripts/lib/pkg_operations.py): `pkg validate` takes a good one and refuses each
# wrong one; a package without the table validates as before. No root.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
export HS_LANG=en HS_PLAIN=1
PKG="python3 -I $SCRIPTS/pkg.py"
T=$WORK/tree/capabilities/opext
mkdir -p "$T"
printf 'name = "opext"\nkind = "feature"\nrequires = []\nprovides = []\nneeds = []\nextension = true\ntitle = "Op ext"\n' > "$T/capability.toml"
: > "$T/run.sh"
manifest() {   # manifest <level> <tables>
  printf 'name = "opext"\nversion = "1.0.0"\nkind = "extension"\ntitle = "Op ext"\nrequires_core = ">=%s"\naudience = "generic"\n%b\n' "$1" "$2" > "$T/package.toml"
}
validate() { HS_PACKAGES_ROOT=$WORK/tree $PKG validate 2>&1; }
good() { manifest 12 "$2"; if validate >/dev/null; then pass "$1"; else fail "$1: $(validate)"; fi; }
bad() {   # bad <what> <text> <tables> [level]
  manifest "${4:-12}" "$3"
  local out rc=0
  out=$(validate) || rc=$?
  if [ "$rc" = 1 ] && printf '%s' "$out" | grep -qF -- "$2"; then pass "$1"; else fail "$1 (rc $rc: $out)"; fi
}

IN='[[operation.input]]\nname = "ct"\ntype = "name"\nhelp = "The instance"\nrequired = true\n'
READ='[[operation]]\nname = "opext status"\nsummary = "Show it"\nkind = "read"\ncallers = ["cli", "web"]\nrun = "run.sh"\n'
HEAD='[[operation]]\nname = "opext world restore"\nsummary = "Restore"\nkind = "change"\ncallers = ["web"]\nrun = "run.sh"\n'
CH='danger = "destructive"\ncancel = "at-safe-point"\ntime_rule = { longest_quiet = 300 }\nafter_interrupt = { inspect_first = "Look at the world" }\n'
PLAN='[operation.plan]\nrun = "run.sh"\nconfirm = "input.ct"\n'
CHANGE="$HEAD$CH$IN$PLAN"

good "a package without operations is as before" ''
good "a read and a destructive change pass" "$READ$CHANGE"
good "a German summary is taken" "${READ}summary_de = \"Anzeigen\"\n"
bad "a German summary is one line" "summary_de is one line" "${READ}summary_de = 1\n"
bad "an older level is refused" 'needs requires_core = ">=12"' "$READ" 11
bad "an unknown key is refused" "unknown key shell" "${READ}shell = true\n"
bad "the name starts with the package" 'name is "opext <word>' "${READ/opext status/other status}"
bad "a name is used once" "is used twice" "$READ$READ"
bad "a change is never for a viewer" "never for a viewer" "${HEAD}role = \"viewer\"\n$CH$IN$PLAN"
bad "a destructive change asks a typed name" 'not "none"' "${CHANGE/input.ct/none}"
bad "a destructive change is inspect_first" "destructive change is inspect_first" "$HEAD${CH/\{ inspect_first = \"Look at the world\" \}/\"safe-to-repeat\"}$IN$PLAN"
bad "the caller timer needs safe-to-repeat" "caller timer" "${CHANGE/\[\"web\"\]/[\"timer\"]}"
bad "run stays in the package" "run must name a file" "${READ/run.sh/..\/run.sh}"
bad "run must exist" "no file gone.sh" "${READ/run.sh/gone.sh}"
TG="${READ}targets = [\"instance:web\"]\n"
P='permissions = ["target:instance"]\n'
good "a target with its permission passes" "$P$TG"
good "a target from a checked input passes" "$P${HEAD}targets = [\"instance:{ct}\"]\n$CH$IN$PLAN"
bad "a target without its permission is refused" 'needs "target:instance" in permissions' "$TG"
bad "a volume target needs its own permission" 'needs "target:volume" in permissions' "$P${READ}targets = [\"volume:tank/world\"]\n"
bad "a package is no target" "must be instance:<name> or volume:<pool>/<name>" "$P${READ}targets = [\"package:opext\"]\n"
bad "a placeholder is a checked input" "is not an input of type name or enum" "$P${READ}targets = [\"instance:{gone}\"]\n"
bad "an unknown permission of targets is refused" "target: argument" 'permissions = ["target:pool"]\n'
good "an empty list of targets is fine" "${READ}targets = []\n"
bad "a read has no change keys" "danger belongs to a change" "${READ}danger = \"normal\"\n"
NORMAL="$P${HEAD}targets = [\"instance:web\"]\n${CH/\"destructive\"/\"normal\"}$IN$PLAN"
bad "a change with targets asks a typed name" 'not "none"' "${NORMAL/input.ct/none}"
bad "a change with targets is inspect_first" "change with targets is destructive" "${NORMAL/\{ inspect_first = \"Look at the world\" \}/\"safe-to-repeat\"}"
bad "confine is true or false" "confine must be true or false" "${READ}confine = 1\n"
bad "a confined operation needs permissions" "needs permissions" "${READ}confine = true\n"
good "a confined operation with permissions passes" "permissions = []\n${READ}confine = true\n"
said=$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import pkg_operations as o
print("|".join(o.disclosure({"operation": [{"name": "x a"}, {"name": "x b", "confine": True}]})))' "$ROOT/scripts/lib")
check_eq "the install says who an operation runs as" "operations that run as root: x a|operations that run confined to its permissions: x b" "$said"
sed -i 's/opext/backup/g' "$T/capability.toml"
mv "$T" "$WORK/tree/capabilities/backup"; T=$WORK/tree/capabilities/backup
manifest 12 "${READ/opext status/backup status}"; sed -i 's/^name = "opext"/name = "backup"/' "$T/package.toml"
rc=0; out=$(validate) || rc=$?
if [ "$rc" = 1 ] && printf '%s' "$out" | grep -qF "is a word of the core"; then pass "a package named like a core word has no operations"; else fail "core word (rc $rc: $out)"; fi
finish
