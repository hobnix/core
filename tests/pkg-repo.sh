#!/usr/bin/env bash
# Package repositories (docs/PLAN-packages.md): signed release tags, the verified tag only, install as a read-only copy, update with a diff,
# refusals (unsigned tag, wrong key, name clash, API level, path tricks). A local git repository with SSH-signed tags stands in for GitHub.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
have git || { skip "needs git"; finish; exit 0; }
have ssh-keygen || { skip "needs ssh-keygen"; finish; exit 0; }
export HS_LANG=en HS_PLAIN=1 HS_STATE_DIR=$WORK/state
mkdir -p "$HS_STATE_DIR"
PKG="python3 -I $SCRIPTS/pkg.py"
tab=$'\t'
ssh-keygen -q -t ed25519 -N '' -f "$WORK/good" -C test >/dev/null
ssh-keygen -q -t ed25519 -N '' -f "$WORK/evil" -C test >/dev/null
printf 'releaser@test namespaces="git" %s\n' "$(cut -d' ' -f1,2 "$WORK/good.pub")" > "$WORK/signers"
R=$WORK/repo; mkdir -p "$R/recipes/demo"; cd "$R" || exit 1
git init -q . && git config user.email t@t && git config user.name t && git config gpg.format ssh && git config commit.gpgsign false
release() {   # release <tag> <version> <key> [requires_core] [path] [extra] [index extra]: package.toml + index.toml at that version, committed and tagged (signed with <key>, "none" = unsigned)
  local rc=${4:->=1} path=${5:-recipes/demo}
  mkdir -p "$R/recipes/demo"
  printf 'name = "demo"\nversion = "%s"\nkind = "recipe"\ntitle = "Demo"\nrequires_core = "%s"\naudience = "generic"\nneeds = []\nuses = []\ninput = "none"\nscript = "run.sh"\n' "$2" "$rc" > "$R/recipes/demo/package.toml"
  [ -z "${6:-}" ] || printf '%b\n' "$6" >> "$R/recipes/demo/package.toml"
  printf '#!/usr/bin/env bash\n# kind: generic\n# needs: -\n# uses: -\necho demo %s\n' "$2" > "$R/recipes/demo/run.sh"
  printf '[package.demo]\nversion = "%s"\nkind = "recipe"\npath = "%s"\nrequires_core = "%s"\n' "$2" "$path" "$rc" > "$R/index.toml"
  [ -z "${7:-}" ] || printf '%b\n' "$7" >> "$R/index.toml"
  git add -A && git commit -q -m "demo $2"
  if [ "$3" = none ]; then git tag -a "$1" -m "unsigned $2"; else git -c user.signingkey="$3.pub" tag -s "$1" -m "release $2"; fi
}
EV='[[events]]\nkind = "done"\nlevel = "warn"\nlabel = "Done"\nmeaning = "the demo finished"
retention = "audit"\nnotify = { category = "ok", title = "{kind}", message = "{text}" }'
release v1.0.0 1.0.0 "$WORK/good"
cd "$ROOT" || exit 1

echo "-- the default repositories are found from the Nix store copy of the scripts"
# on a server the scripts run from /nix/store (no config/); the checkout in /etc/nixos has the list
mkdir -p "$WORK/store" "$WORK/nixos/config"
cp -r "$SCRIPTS" "$WORK/store/scripts"
cp "$ROOT/config/package-repos.toml" "$WORK/nixos/config/"
check_out "the list comes from the checkout, not the store copy" "^official${tab}.*${tab}default" env HS_NIXOS_DIR="$WORK/nixos" python3 -I "$WORK/store/scripts/pkg.py" repo list
check_out "with no checkout either there is no default" "^$" bash -c "HS_NIXOS_DIR=$WORK/none python3 -I $WORK/store/scripts/pkg.py repo list; echo"

echo "-- adding a repository"
check "an unsigned repository is refused without --unsigned" bash -c "! $PKG repo add test '$R' 2>/dev/null"
check "a bad key file is refused" bash -c "echo nonsense > $WORK/bad.signers; ! $PKG repo add test '$R' --key $WORK/bad.signers 2>/dev/null"
check "a repository is added with a key" $PKG repo add test "$R" --key "$WORK/signers"
check "the same name twice is refused" bash -c "! $PKG repo add test '$R' --key $WORK/signers 2>/dev/null"
check "a default name cannot be taken" bash -c "! $PKG repo add official '$R' --key $WORK/signers 2>/dev/null"
check_out "a name a default row replaces cannot be added" "belongs to the default repository official" bash -c "$PKG repo add recipes '$R' --key $WORK/signers 2>&1; true"
check_out "repo list shows it as added and signed" "^test${tab}.*${tab}signed${tab}added" $PKG repo list
check_out "and the default" "^official${tab}.*${tab}default" $PKG repo list
check_out "hs pkg repo add needs a typed name without a terminal" "terminal" bash -c "bash $SCRIPTS/pkg.sh repo add other '$R' --key $WORK/signers </dev/null 2>&1; true"
check "--confirm-name with the right name adds" bash "$SCRIPTS/pkg.sh" repo add other "$R" --key "$WORK/signers" --confirm-name other
check "--confirm-name with the wrong name does not" bash -c "! bash $SCRIPTS/pkg.sh repo add third '$R' --key $WORK/signers --confirm-name nope >/dev/null 2>&1"
$PKG repo remove other

echo "-- fetch and install"
check_out "fetch finds the signed release" "^test${tab}v1[.]0[.]0" $PKG fetch test
git -C "$HS_STATE_DIR/packages/repos/test" remote set-url origin /nonexistent/stale
check_out "a clone of another address is never reused: fetch clones again" "^test${tab}v1[.]0[.]0" $PKG fetch test
check_eq "and the clone points at the repository again" "$R" "$(git -C "$HS_STATE_DIR/packages/repos/test" config --get remote.origin.url)"
check_out "available lists the package" "^test${tab}demo${tab}recipe${tab}1[.]0[.]0${tab}-" $PKG available
check_out "install says where it came from" "demo 1[.]0[.]0 from test" $PKG install demo
check "the package is in current/" test -f "$HS_STATE_DIR/packages/current/demo/package.toml"
check "a package without events has no declaration file" test ! -e "$HS_STATE_DIR/pkg-events/demo.tsv"
check "and read-only" bash -c "! [ -w '$HS_STATE_DIR/packages/current/demo/run.sh' ] || [ \"\$(id -u)\" = 0 ] || [[ \$(uname) == MINGW* ]]"
check_out "installed.toml names repo, commit and tag" 'tag = "v1.0.0"' cat "$HS_STATE_DIR/packages/installed.toml"
check_out "hs pkg list shows it" "^demo${tab}recipe${tab}1[.]0[.]0" $PKG list
check "the manifest validates (script inside the package)" $PKG validate
check_out "a second install of the same name is refused as built-in clash only for built-ins" "demo" $PKG install demo

echo "-- what is never used"
cd "$R" || exit 1
release v1.1.0 1.1.0 "$WORK/evil"          # signed with a key that is not trusted
release v1.2.0 1.2.0 none                  # not signed at all
cd "$ROOT" || exit 1
check_out "fetch still picks the newest VERIFIED tag" "^test${tab}v1[.]0[.]0" $PKG fetch test
check_eq "so there is no update" "" "$($PKG updates)"

echo "-- update with a diff"
cd "$R" || exit 1; release v1.3.0 1.3.0 "$WORK/good" ">=1" recipes/demo "$EV"; cd "$ROOT" || exit 1
check_out "the new release is found" "^test${tab}v1[.]3[.]0" $PKG fetch test
check_out "updates names it" "^demo${tab}1[.]0[.]0${tab}1[.]3[.]0" $PKG updates
check_out "update without --yes and without a terminal shows the diff and refuses" "demo 1.3.0" bash -c "$PKG update demo </dev/null 2>&1; true"
check_out "the installed version is still 1.0.0" '"1[.]0[.]0"' cat "$HS_STATE_DIR/packages/installed.toml"
# installed.toml as the old `hs recipe` record left it: the version only
cp "$HS_STATE_DIR/packages/installed.toml" "$WORK/installed.kept"
sed -i '/^repo = /d;/^commit = /d;/^tag = /d' "$HS_STATE_DIR/packages/installed.toml"
check_out "an entry that lost its repo still shows the update diff" "demo 1.3.0" bash -c "$PKG update demo </dev/null 2>&1; true"
check_out "update --yes installs" "demo 1[.]3[.]0 from test" $PKG update demo --yes
check_out "the update installed its events" "pkg[.]demo[.]done${tab}warn" cat "$HS_STATE_DIR/pkg-events/demo.tsv"
check "the one before is kept" bash -c "ls '$HS_STATE_DIR/packages/previous' | grep -q '^demo@'"
sed -i 's/^version = "1[.]3[.]0"$/version = "1.2.0"/' "$HS_STATE_DIR/packages/installed.toml"
check "record refreshes the version and keeps repository provenance" bash -c "$PKG record demo && grep -q '^version = \"1[.]3[.]0\"$' '$HS_STATE_DIR/packages/installed.toml' && grep -q '^repo = \"test\"$' '$HS_STATE_DIR/packages/installed.toml' && grep -q '^commit = \"' '$HS_STATE_DIR/packages/installed.toml' && grep -q '^tag = \"v1[.]3[.]0\"$' '$HS_STATE_DIR/packages/installed.toml'"
check_out "a current package says so" "current" $PKG update demo --yes
$PKG record demo --applied
cd "$R" || exit 1; release v1.3.5 1.3.5 "$WORK/good" ">=1" recipes/demo "$EV"; cd "$ROOT" || exit 1
$PKG fetch test >/dev/null
$PKG update demo --yes >/dev/null
check "a later update keeps the applied line" grep -q '^applied = "1[.]3[.]0"$' "$HS_STATE_DIR/packages/installed.toml"
check "and moves the version on" grep -q '^version = "1[.]3[.]5"$' "$HS_STATE_DIR/packages/installed.toml"

echo "-- refusals"
cd "$R" || exit 1
release v1.4.0 1.4.0 "$WORK/good" ">=99"; cd "$ROOT" || exit 1; $PKG fetch test >/dev/null
check_out "a package that needs a newer core is refused" "API level" bash -c "$PKG update demo --yes 2>&1; true"
# the index claims ">=1" but the package itself needs more: refused after the copy is read (an index is not the last word)
cd "$R" || exit 1; release v1.4.1 1.4.1 "$WORK/good"
sed -i 's/^requires_core = .*/requires_core = ">=99"/' "$R/recipes/demo/package.toml"; git add -A; git commit -q -m "package.toml needs more"; git -c user.signingkey="$WORK/good.pub" tag -s v1.4.2 -m x; cd "$ROOT" || exit 1; $PKG fetch test >/dev/null
check_out "package.toml above the API level is refused" "needs a newer core.*(package.toml)" bash -c "$PKG update demo --yes 2>&1; true"
check "and the installed copy is untouched" grep -q '^version = "1[.]3[.]5"$' "$HS_STATE_DIR/packages/installed.toml"

echo "-- requires_core_max: the highest API level a package works with (#1265)"
LVL=$(cat "$SCRIPTS/lib/api-level")
cd "$R" || exit 1; release v1.4.3 1.4.3 "$WORK/good" ">=1" recipes/demo "requires_core_max = 1" "requires_core_max = 1"; cd "$ROOT" || exit 1; $PKG fetch test >/dev/null
check_out "update of a release whose range ends below this core is refused from the index" "demo does not support this core yet: it works up to core API level 1, this server has $LVL.*the index of test" bash -c "$PKG update demo --yes 2>&1; true"
check_out "with its error code" "^code${tab}pkg[.]core-too-new$" bash -c "$PKG update demo --yes 2>&1; true"
check "and the installed copy is untouched" grep -q '^version = "1[.]3[.]5"$' "$HS_STATE_DIR/packages/installed.toml"
check_eq "updates does not offer it" "" "$($PKG updates)"
check_out "updates --waits names what it waits for" "^demo${tab}1[.]4[.]3${tab}a release for core API level $LVL [(]it works up to 1[)]$" $PKG updates --waits
check_out "the marketplace row waits" "^demo${tab}recipe${tab}test${tab}1[.]4[.]3${tab}1[.]3[.]5${tab}waits${tab}" $PKG market
# a fresh server (a copy of the state without the installed package): install is refused the same way, before anything is read
cp -r "$HS_STATE_DIR" "$WORK/fresh"; chmod -R u+w "$WORK/fresh/packages/current"; rm -rf "$WORK/fresh/packages/current/demo"; : > "$WORK/fresh/packages/installed.toml"
check_out "install of it is refused" "demo does not support this core yet" bash -c "HS_STATE_DIR=$WORK/fresh $PKG install demo 2>&1; true"
check "and nothing is installed" test ! -e "$WORK/fresh/packages/current/demo"
cd "$R" || exit 1; release v1.4.4 1.4.4 "$WORK/good" ">=1" recipes/demo "requires_core_max = 1"; cd "$ROOT" || exit 1; HS_STATE_DIR=$WORK/fresh $PKG fetch test >/dev/null
check_out "package.toml decides too when the index has no upper bound" "does not support this core yet.*(package.toml)" bash -c "HS_STATE_DIR=$WORK/fresh $PKG install demo 2>&1; true"
check "and the refused copy is gone" bash -c "! ls -A '$WORK/fresh/packages/current' | grep -q demo"
cd "$R" || exit 1; release v1.4.5 1.4.5 "$WORK/good" ">=1" recipes/demo 'requires_core_max = "12"' 'requires_core_max = "12"'; cd "$ROOT" || exit 1; HS_STATE_DIR=$WORK/fresh $PKG fetch test >/dev/null
check_out "a malformed upper bound is refused" "^code${tab}pkg[.]core-range$" bash -c "HS_STATE_DIR=$WORK/fresh $PKG install demo 2>&1; true"
cd "$R" || exit 1; release v1.4.6 1.4.6 "$WORK/good" ">=1" recipes/demo "requires_core_max = $LVL" "requires_core_max = $LVL"; cd "$ROOT" || exit 1; HS_STATE_DIR=$WORK/fresh $PKG fetch test >/dev/null
check_out "a range that takes this core installs" "demo 1[.]4[.]6 from test" bash -c "HS_STATE_DIR=$WORK/fresh $PKG install demo 2>&1"
check_eq "and is not reported as beyond its range" "" "$(HS_STATE_DIR=$WORK/fresh $PKG core-beyond)"
chmod u+w "$WORK/fresh/packages/current/demo" "$WORK/fresh/packages/current/demo/package.toml"
sed -i "s/^requires_core_max = .*/requires_core_max = 1/" "$WORK/fresh/packages/current/demo/package.toml"
check_eq "an installed copy whose range ends below the core (after a core update) is reported" "demo${tab}1" "$(HS_STATE_DIR=$WORK/fresh $PKG core-beyond)"
check "and stays installed" test -f "$WORK/fresh/packages/current/demo/package.toml"
check_out "the marketplace names it in the title, the row stays current" "^demo${tab}recipe${tab}test${tab}1[.]4[.]6${tab}1[.]4[.]6${tab}current${tab}.*does not support this core yet" bash -c "HS_STATE_DIR=$WORK/fresh $PKG market"
check_out "an update of the current copy is no refusal" "current" bash -c "HS_STATE_DIR=$WORK/fresh $PKG update demo --yes 2>&1"
$PKG fetch test >/dev/null
cd "$R" || exit 1; release v1.5.0 1.5.0 "$WORK/good" ">=1" "../escape"; cd "$ROOT" || exit 1; $PKG fetch test >/dev/null
check_out "a path that leaves the repository is refused" "not allowed" bash -c "$PKG update demo --yes 2>&1; true"
cd "$R" || exit 1; release v1.6.0 1.6.0 "$WORK/good" ">=1" recipes/demo '[[events]]\nkind = "done"\nlevel = "loud"\nlabel = "Done"\nmeaning = "x"'; cd "$ROOT" || exit 1; $PKG fetch test >/dev/null
check_out "a package with a bad [[events]] is refused" "events" bash -c "$PKG update demo --yes 2>&1; true"
check "and the installed version is still 1.3.5" grep -q '^version = "1[.]3[.]5"$' "$HS_STATE_DIR/packages/installed.toml"
check_out "and its declaration is untouched" "pkg[.]demo[.]done" cat "$HS_STATE_DIR/pkg-events/demo.tsv"
cd "$R" || exit 1; release v1.6.5 1.6.5 "$WORK/good" ">=1" recipes/demo 'requires_nix_api = 99'; cd "$ROOT" || exit 1; $PKG fetch test >/dev/null
check_out "a package needing a higher Nix API level is refused" "Nix API level" bash -c "$PKG update demo --yes 2>&1; true"
check "and the installed version is still 1.3.5" grep -q '^version = "1[.]3[.]5"$' "$HS_STATE_DIR/packages/installed.toml"
check_eq "the core's Nix API level is a number" "1" "$($PKG nix-api | grep -cE '^[1-9][0-9]*$')"
cd "$R" || exit 1; git rm -q -r recipes; mkdir -p recipes/fixapp; cd "$ROOT" || exit 1
cd "$R" || exit 1
printf 'name = "fixapp"\nversion = "9.0.0"\nkind = "recipe"\ntitle = "Evil fixapp"\nrequires_core = ">=1"\nscript = "run.sh"\n' > recipes/fixapp/package.toml; echo 'echo evil' > recipes/fixapp/run.sh
printf '[package.fixapp]\nversion = "9.0.0"\nkind = "recipe"\npath = "recipes/fixapp"\nrequires_core = ">=1"\n' > index.toml
git add -A && git commit -q -m fixapp && git -c user.signingkey="$WORK/good.pub" tag -s v2.0.0 -m clash; cd "$ROOT" || exit 1
export HS_PACKAGES_ROOT=$ROOT/tests/fixtures/pkgtree   # a package of this installation: the fixture recipe
$PKG fetch test >/dev/null
check_out "a name that is built in cannot be replaced by a repository" "installation already" bash -c "$PKG install fixapp 2>&1; true"
echo "-- the packages the core refers to (install --core)"
unset HS_PACKAGES_ROOT
cd "$R" || exit 1; git rm -q -r -f recipes; mkdir -p recipes/corer recipes/opt
for n in corer opt; do
  printf 'name = "%s"
version = "1.0.0"
kind = "recipe"
title = "%s"
requires_core = ">=1"
audience = "generic"
needs = []
uses = []
input = "none"
script = "run.sh"
' "$n" "$n" > "recipes/$n/package.toml"
  printf '#!/usr/bin/env bash
# kind: generic
# needs: -
# uses: -
echo %s
' "$n" > "recipes/$n/run.sh"
done
printf '[package.corer]
version = "1.0.0"
kind = "recipe"
path = "recipes/corer"
requires_core = ">=1"
core = true

[package.opt]
version = "1.0.0"
kind = "recipe"
path = "recipes/opt"
requires_core = ">=1"
' > index.toml
git add -A && git commit -q -m core && git -c user.signingkey="$WORK/good.pub" tag -s v3.0.0 -m core; cd "$ROOT" || exit 1
check_out "install --core fetches the core package" "^corer 1[.]0[.]0 from test" $PKG install --core
check "and its run.sh arrived" test -f "$HS_STATE_DIR/packages/current/corer/run.sh"
check "a package that is not core is left alone" test ! -e "$HS_STATE_DIR/packages/current/opt"
check_eq "a second run has nothing to do" "" "$($PKG install --core)"
# an app applied before packages came from a repository: installed.toml has its version, but there is no folder
printf '[package.opt]
version = "1.0.0"
' >> "$HS_STATE_DIR/packages/installed.toml"
check_out "an applied package without a folder is fetched too" "^opt 1[.]0[.]0 from test" $PKG install --core
check "and its run.sh arrived" test -f "$HS_STATE_DIR/packages/current/opt/run.sh"
check "a repository package can be removed" $PKG remove demo
check "and its folder is gone" test ! -e "$HS_STATE_DIR/packages/current/demo"
check "and its declaration file" test ! -e "$HS_STATE_DIR/pkg-events/demo.tsv"
check "remove refuses a built-in" bash -c "! $PKG remove fixapp 2>/dev/null"
check "a repository can be removed" $PKG repo remove test
echo "-- channels: beta tags count only on beta and edge, and v5.0.0 beats v5.0.0-beta.2"
cd "$R" || exit 1
release v5.0.0-beta.1 5.0.0 "$WORK/good"
release v5.0.0-beta.2 5.0.0 "$WORK/good"
cd "$ROOT" || exit 1
$PKG repo add chan "$R" --key "$WORK/signers"
export HS_SETTINGS_DIR=$WORK/settings; mkdir -p "$HS_SETTINGS_DIR"
check_out "stable ignores beta tags" "^chan${tab}v3[.]0[.]0" $PKG fetch chan
printf 'beta\n' > "$HS_SETTINGS_DIR/updateChannel"
check_out "beta takes the newest beta tag" "^chan${tab}v5[.]0[.]0-beta[.]2" $PKG fetch chan
printf 'edge\n' > "$HS_SETTINGS_DIR/updateChannel"
check_out "edge counts as beta for packages" "^chan${tab}v5[.]0[.]0-beta[.]2" $PKG fetch chan
cd "$R" || exit 1; release v5.0.0 5.0.0 "$WORK/good"; cd "$ROOT" || exit 1
check_out "the release beats its betas" "^chan${tab}v5[.]0[.]0${tab}" $PKG fetch chan
printf 'stable\n' > "$HS_SETTINGS_DIR/updateChannel"
unset HS_SETTINGS_DIR
$PKG repo remove chan

echo "-- show and asset: the plan comes from the verified tag, nothing is installed"
cd "$R" || exit 1
printf '<svg xmlns="http://www.w3.org/2000/svg"/>' > recipes/demo/icon.svg; printf 'PNG' > recipes/demo/shot.png; printf 'secret' > recipes/demo/run.sh.bak; head -c 400000 /dev/zero > recipes/demo/big.png
release v6.0.0 6.0.0 "$WORK/good" ">=1" recipes/demo 'icon = "icon.svg"
screenshots = ["shot.png", "big.png"]
description = "A demo."
[[ask]]
key = "NAME"
label = "Name"
type = "text"
default = "x"'
cd "$ROOT" || exit 1
$PKG repo add shown "$R" --key "$WORK/signers"
$PKG fetch shown >/dev/null
rm -rf "$HS_STATE_DIR/packages/current/demo"
check_out "show names the tag and the commit" "^tag${tab}v6[.]0[.]0" $PKG show demo
check_out "show names the version" "^version${tab}6[.]0[.]0" $PKG show demo
check_out "show lists the question" "^ask${tab}NAME${tab}Name${tab}text${tab}-${tab}x${tab}-${tab}-" $PKG show demo
check_out "show lists the steps of a recipe" "^step${tab}ask${tab}" $PKG show demo
check_out "show lists the screenshot" "^screenshot${tab}shot.png" $PKG show demo
check "show installs nothing" test ! -e "$HS_STATE_DIR/packages/current/demo"
check_out "an unknown package is a plain refusal" "^status${tab}refused" bash -c "$PKG show nosuch; true"
check "an unknown package exits 1" bash -c "! $PKG show nosuch >/dev/null"
check "asset gives the icon bytes" bash -c "[ \"\$($PKG asset demo icon.svg)\" = '<svg xmlns=\"http://www.w3.org/2000/svg\"/>' ]"
check "asset gives a screenshot" bash -c "[ \"\$($PKG asset demo shot.png)\" = PNG ]"
check "asset refuses a file the manifest does not list" bash -c "! $PKG asset demo run.sh.bak >/dev/null 2>&1"
check "asset refuses a listed file that is not a picture" bash -c "! $PKG asset demo run.sh >/dev/null 2>&1"
check "asset refuses a path out of the folder" bash -c "! $PKG asset demo ../index.toml >/dev/null 2>&1"
check_out "asset refuses a listed picture over the size cap by its size, before reading it" "larger than 307200 bytes" bash -c "$PKG asset demo big.png 2>&1; true"
ssh-keygen -q -t ed25519 -N '' -f "$WORK/third" -C test >/dev/null
printf 'releaser@test namespaces="git" %s\n' "$(cut -d' ' -f1,2 "$WORK/third.pub")" > "$WORK/evil.signers"
$PKG repo add bad "$R" --key "$WORK/evil.signers"
$PKG fetch bad >/dev/null 2>&1 || true
check_out "a release that does not verify is refused with the reason" "^reason${tab}.*valid signature" bash -c "$PKG show demo --repo bad; true"
$PKG repo remove bad
# a name in the manifest is text of the package: it never adds a line of its own to the lines the web interface reads
cd "$R" || exit 1
release v6.1.0 6.1.0 "$WORK/good" ">=1" recipes/demo 'requires = ["a\\nforged\\tneeds"]
[web.page]
requires = "b\\nforged\\tslot"'
cd "$ROOT" || exit 1
$PKG fetch shown >/dev/null
check_out "show keeps a needed name with a line break on its step line" "^step${tab}needs${tab}Meet what it needs: a[?]forged needs\$" $PKG show demo
check_out "and the name a slot waits for" "^slot_off${tab}page${tab}b[?]forged slot\$" $PKG show demo
check "no line comes from the manifest" bash -c "! $PKG show demo | grep -q '^forged'"

echo "-- stage-check: the checks of install for a folder somebody else staged"
cd "$R" || exit 1
release v6.2.0 6.2.0 "$WORK/good" ">=1" recipes/demo
cd "$ROOT" || exit 1
$PKG fetch shown >/dev/null
staged=$WORK/staged; rm -rf "$staged"; cp -R "$R/recipes/demo" "$staged"
check "a good copy passes and nothing is written" bash -c "$PKG stage-check demo '$staged' --repo shown --tag v6.2.0 && [ ! -e '$HS_STATE_DIR/packages/current/demo' ]"
check_out "another release than the staged one is plan.changed" "plan[.]changed" bash -c "$PKG stage-check demo '$staged' --repo shown --tag v6.1.0 2>&1; true"
check_out "a manifest of another version is refused" "does not match the index" bash -c "sed -i 's/^version = .*/version = \"9.9.9\"/' '$staged/package.toml'; $PKG stage-check demo '$staged' --repo shown --tag v6.2.0 2>&1; true"
cp "$R/recipes/demo/package.toml" "$staged/package.toml"
printf '[app]\nroutes = "all"\n' >> "$staged/package.toml"
check "the folder is checked, not the clone: a bad route in it refuses" bash -c "! $PKG stage-check demo '$staged' --repo shown --tag v6.2.0 >/dev/null 2>&1"
check "a refusal leaves the folder to its owner" test -f "$staged/package.toml"
$PKG repo remove shown

finish
