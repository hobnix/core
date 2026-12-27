#!/usr/bin/env bash
# The secrets of packages (ADR 0057, scripts/lib/pkg-secret.sh): declare, set, list, remove, the vault, and the hand-over on every way the
# core starts package code (a command row, a protocol row, a confined command, a service, a recipe). No root, python3 and jq.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
command -v python3 >/dev/null || { echo "python3 missing: skipped"; exit 0; }
export HS_LANG=en HS_PLAIN=1 HS_CALLER=test HS_STATE_DIR=$WORK/state HS_PKG_CRED_DIR=$WORK/cred HS_PKG_SECRET_LOG=$WORK/log
export HS_PACKAGES_ROOT=$WORK/tree HS_PACKAGES_DIR=$WORK/state/packages/current HS_CAPABILITIES_FILE=$WORK/caps HS_MACHINE_FILE=$WORK/machine.toml
export HS_VAULT_DIR=$WORK/vault HS_EXT_EVENTS=off
mkdir -p "$HS_STATE_DIR/packages/current" "$HS_PACKAGES_ROOT"
: > "$HS_MACHINE_FILE"; echo demo > "$HS_CAPABILITIES_FILE"; : > "$HS_PKG_SECRET_LOG"
P=$HS_STATE_DIR/packages/current/demo
mkdir -p "$P"
cat > "$P/package.toml" <<'T'
name = "demo"
version = "1.0.0"
kind = "capability"
title = "Demo"
requires_core = ">=12"
permissions = ["secrets:app_key", "secrets:password"]

[[secret]]
name = "password"
label = "Password"
kind = "line"

[[secret]]
name = "app_key"
label = "Private key"
kind = "text"
T
S="bash $SCRIPTS/pkg.sh secret"
L="bash $SCRIPTS/lib/pkg-secret.sh"
export HS_SYSTEMCTL=$WORK/systemctl
printf '#!/bin/sh\necho "$@" >> %s/systemctl.log\n' "$WORK" > "$HS_SYSTEMCTL"; chmod +x "$HS_SYSTEMCTL"
VALUE=sk-4f1c9a-not-for-logs

echo "-- declared"
check_eq "the declared names and kinds" "password:line app_key:text" "$($L declared demo | tr '\t' ':' | paste -sd' ' -)"
check_eq "nothing is set yet" "missing missing" "$($L grant demo | cut -f2 | paste -sd' ' -)"

echo "-- set"
out=$(printf '%s\n' "$VALUE" | $S set demo password 2>&1); rc=$?
check_eq "a line secret is set from stdin" 0 "$rc"
check_match "without a vault it says so" "no vault" "$out"
check_eq "nothing prints the value" "0" "$(grep -c "$VALUE" <<<"$out")"
F=$HS_STATE_DIR/pkg-secrets/demo/password
check_eq "the file holds the line without its newline" "$VALUE" "$(cat "$F"; echo)"
check_eq "mode of the file and the folders" "600 700 700" "$(stat -c %a "$F") $(stat -c %a "$HS_STATE_DIR/pkg-secrets") $(stat -c %a "$HS_STATE_DIR/pkg-secrets/demo")"
rc=0; printf 'two\nlines\n' | $S set demo password >/dev/null 2>&1 || rc=$?
check_eq "a second line is refused and the old value stays" "1 $VALUE" "$rc $(cat "$F")"
rc=0; printf '' | $S set demo password >/dev/null 2>&1 || rc=$?
check_eq "an empty value is refused" 1 "$rc"
rc=0; head -c 65537 /dev/zero | tr '\0' a | $S set demo app_key >/dev/null 2>&1 || rc=$?
check_eq "more than 64 KiB is refused" 1 "$rc"
rc=0; printf 'a\0b' | $S set demo app_key >/dev/null 2>&1 || rc=$?
check_eq "a zero byte is refused" 1 "$rc"
printf 'BEGIN\nabc\nEND\n' | $S set demo app_key >/dev/null 2>&1
check_eq "a text secret is kept byte for byte" "BEGIN\nabc\nEND\n" "$(od -An -c "$HS_STATE_DIR/pkg-secrets/demo/app_key" | tr -d ' \n')"
check_eq "no file of an unfinished set is left" "app_key password" "$(ls -A "$HS_STATE_DIR/pkg-secrets/demo" | paste -sd' ' -)"
rc=0; echo x | $S set demo other >/dev/null 2>&1 || rc=$?
check_eq "a name the package does not declare is refused" 1 "$rc"
rc=0; echo x | $S set demo ../../restic-password >/dev/null 2>&1 || rc=$?
check_eq "a path as a name is refused" 1 "$rc"
rc=0; echo x | $S set ../demo password >/dev/null 2>&1 || rc=$?
check_eq "a path as a package is refused" 1 "$rc"
check_match "the log names the set" "secret set: demo/password" "$(cat "$HS_PKG_SECRET_LOG")"
check_match "an active service restarts after set" "restart --no-block hs-ext-svc@demo.service" "$(cat "$WORK/systemctl.log")"

echo "-- list"
out=$($S list 2>&1)
check_match "list shows the state" "demo +password +line +ok" "$out"
check_eq "list shows no value" "0" "$(grep -c "$VALUE" <<<"$out")"

echo "-- hand-over: a plain command row"
printf 'user\text demo show\t@/show.sh\t-\tshow\t-\t-\n' > "$P/commands.tsv"
cat > "$P/show.sh" <<'T'
echo "dir=$CREDENTIALS_DIRECTORY"
ls -A "$CREDENTIALS_DIRECTORY" | paste -sd' ' -
stat -c %a "$CREDENTIALS_DIRECTORY" "$CREDENTIALS_DIRECTORY/secret-password" | paste -sd' ' -
cat "$CREDENTIALS_DIRECTORY/secret-password"; echo
T
out=$(CREDENTIALS_DIRECTORY=/somebody/else bash "$SCRIPTS/lib/hs.sh" ext demo show 2>&1)
check_match "the folder is the package's own, below the private root" "dir=$HS_PKG_CRED_DIR/demo\." "$out"
check_match "each set secret is a file secret-<name>" "secret-app_key secret-password" "$out"
check_match "the folder and the file are private" "700 600" "$out"
check_match "the file holds the value" "^$VALUE\$" "$out"
check_eq "the folder is gone after the call" "0" "$(ls -A "$HS_PKG_CRED_DIR" | wc -l)"
check_match "the hand-over is logged" "secret handed-over: demo/password" "$(cat "$HS_PKG_SECRET_LOG")"
check_eq "the log holds no value" "0" "$(grep -c "$VALUE" "$HS_PKG_SECRET_LOG")"
printf 'read -r line; echo "got $line"\n' > "$P/show.sh"
check_eq "stdin still reaches the command" "got from-stdin" "$(echo from-stdin | bash "$SCRIPTS/lib/hs.sh" ext demo show 2>&1)"
printf 'exit 7\n' > "$P/show.sh"
rc=0; bash "$SCRIPTS/lib/hs.sh" ext demo show >/dev/null 2>&1 || rc=$?
check_eq "the exit code is the command's and the folder is gone" "7 0" "$rc $(ls -A "$HS_PKG_CRED_DIR" | wc -l)"

echo "-- hand-over: a protocol row and a confined command"
printf 'user\text demo ask\t@/ask.py\t-\task\t-\tproto\nuser\text demo boxed\t@/ask.py\t-\tboxed\t-\tproto,confine\n' >> "$P/commands.tsv"
cat > "$P/ask.py" <<'T'
import json, os, sys
r = json.loads(sys.stdin.readline())
d = os.environ.get("CREDENTIALS_DIRECTORY", "")
text = "%s files=%s" % (json.dumps(r.get("secrets"), sort_keys=True), ",".join(sorted(os.listdir(d))) if d else "-")
print(json.dumps({"v": 1, "type": "result", "ok": True, "text": text}))
T
out=$(bash "$SCRIPTS/lib/hs.sh" ext demo ask 2>&1)
check_match "the request says the states" '\{"app_key": "ok", "password": "ok"\}' "$out"
check_match "a protocol command finds the files" "files=secret-app_key,secret-password" "$out"
check_eq "its folder is gone after the call" "0" "$(ls -A "$HS_PKG_CRED_DIR" | wc -l)"
printf '#!/bin/sh\nprintf "%%s\\n" "$@" > %s/unit.txt\nexit 0\n' "$WORK" > "$WORK/systemd-run"; chmod +x "$WORK/systemd-run"
HS_SYSTEMD_RUN=$WORK/systemd-run HS_EXT_STATE_DIR=$WORK/hs-ext HS_PRIVATE_DIR=$WORK/private bash "$SCRIPTS/lib/hs.sh" ext demo boxed >/dev/null 2>&1 || true
check_match "a confined command gets LoadCredential per set secret" "property=LoadCredential=secret-password:$HS_STATE_DIR/pkg-secrets/demo/password" "$(cat "$WORK/unit.txt" 2>/dev/null)"
check_eq "and no copy is made for it" "0" "$(ls -A "$HS_PKG_CRED_DIR" | wc -l)"
check_match "the unit hides the copies of other calls" "InaccessiblePaths=.*-/run/hs-pkg-cred" "$(cat "$WORK/unit.txt" 2>/dev/null)"

echo "-- hand-over: the program of an operation (ext_proto.py call, as a job runs it)"
{ echo '#!/usr/bin/env python3'; cat "$P/ask.py"; } > "$P/op.py"; chmod +x "$P/op.py"
op=(python3 -I "$SCRIPTS/lib/ext_proto.py" call --job --input-stdin --command demo --command ask)
out=$(printf '{}' | CREDENTIALS_DIRECTORY=/somebody/else "${op[@]}" -- "$P/op.py" 2>&1)
check_match "an operation is told the states and finds the files" 'password.*ok.*files=secret-app_key,secret-password' "$out"
check_eq "its folder is gone after the job" "0" "$(ls -A "$HS_PKG_CRED_DIR" | wc -l)"
: > "$WORK/unit.txt"
printf '{}' | HS_SYSTEMD_RUN=$WORK/systemd-run HS_EXT_STATE_DIR=$WORK/hs-ext HS_PRIVATE_DIR=$WORK/private "${op[@]}" --confine demo -- "$P/op.py" >/dev/null 2>&1 || true
check_match "a confined operation gets LoadCredential" "property=LoadCredential=secret-password:$HS_STATE_DIR/pkg-secrets/demo/password" "$(cat "$WORK/unit.txt")"

echo "-- hand-over: a service"
out=$(python3 - "$SCRIPTS/lib" "$P" <<'T'
import importlib.util, os, sys
def load(name):
    spec = importlib.util.spec_from_file_location(name, os.path.join(sys.argv[1], name + ".py"))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod
proto, svc = load("ext_proto"), load("ext_service")
print("declares", proto.declares_secrets(os.path.join(sys.argv[2], "package.toml")))
states, props = proto.unit_secrets("demo")
print("states", sorted(states.items()))
os.environ["HS_CRED_DIR"] = os.path.join(os.environ["HS_STATE_DIR"], "keys")
cmd, bad = svc.confined_program("demo", sys.argv[2], ["true"], (), props)
print("\n".join(cmd or [bad]))
T
)
check_match "the manifest is seen to declare secrets" "declares True" "$out"
check_match "the service unit gets LoadCredential" "property=LoadCredential=secret-app_key:$HS_STATE_DIR/pkg-secrets/demo/app_key" "$out"

echo "-- hand-over: a recipe"
R=$HS_STATE_DIR/packages/current/kitchen
mkdir -p "$R"
printf 'name = "kitchen"\nversion = "1.0.0"\nkind = "recipe"\nrequires_core = ">=12"\npermissions = ["secrets:pin"]\n[[secret]]\nname = "pin"\nlabel = "Pin"\nkind = "line"\n' > "$R/package.toml"
printf '# recipe: kitchen\nls -A "$CREDENTIALS_DIRECTORY" | paste -sd" " -\n' > "$R/run.sh"
echo 1234 | $L set kitchen pin >/dev/null 2>&1
out=$(HS_RECIPES_DIR=$HS_STATE_DIR/packages/current bash "$SCRIPTS/recipe.sh" kitchen --dry-run 2>&1)
check_match "a recipe run gets its own secrets only" "^secret-pin\$" "$out"

echo "-- the vault"
printf 'uuid\n' > "$HS_STATE_DIR/vault-uuid"
mkdir -p "$HS_VAULT_DIR/secrets"
printf '%s\n' "$VALUE" | HS_VAULT_OPEN=1 $S set demo password >/dev/null 2>&1
check_eq "with a vault the path is a link into it" "$HS_VAULT_DIR/secrets/pkg-secrets/demo/password" "$(readlink "$F")"
check_eq "the value is in the vault" "$VALUE" "$(cat "$HS_VAULT_DIR/secrets/pkg-secrets/demo/password")"
mv "$HS_VAULT_DIR" "$WORK/closed"
check_eq "a closed vault reads as locked" "locked" "$($L grant demo | awk -F'\t' '$1 == "password" { print $2 }')"
out=$(bash "$SCRIPTS/lib/hs.sh" ext demo ask 2>&1)
check_match "the request says locked and no file is there" '"password": "locked"' "$out"
rc=0; echo x | $S set demo password >/dev/null 2>&1 || rc=$?
check_eq "set is refused while the vault is closed" 1 "$rc"
rc=0; $S remove demo password --yes >/dev/null 2>&1 || rc=$?
check_eq "remove of a locked secret is refused" "1 1" "$rc $([ -L "$F" ] && echo 1)"
rc=0; $L drop demo >/dev/null 2>&1 || rc=$?
check_eq "dropping a package with locked secrets is refused" "1 2" "$rc $($L names demo | wc -l)"
mv "$WORK/closed" "$HS_VAULT_DIR"

echo "-- remove"
rc=0; $S remove demo password </dev/null >/dev/null 2>&1 || rc=$?
check_eq "remove without a terminal needs a word" 1 "$rc"
HS_VAULT_OPEN=1 $S remove demo password --confirm-name password >/dev/null 2>&1
left=0; for f in "$HS_VAULT_DIR/secrets/pkg-secrets/demo/password" "$HS_STATE_DIR/pkg-secrets/demo/password"; do [ ! -e "$f" ] && [ ! -L "$f" ] || left=$((left + 1)); done
check_eq "the value and the link are gone" 0 "$left"
check_match "the removal is logged" "secret removed: demo/password" "$(cat "$HS_PKG_SECRET_LOG")"
HS_VAULT_OPEN=1 $L drop demo
check_eq "drop leaves nothing of the package" "0" "$([ -e "$HS_STATE_DIR/pkg-secrets/demo" ] && echo 1 || echo 0)"

echo "-- the manifest"
problems() { python3 -I -c 'import sys, tomllib, importlib.util
spec = importlib.util.spec_from_file_location("p", sys.argv[1]); p = importlib.util.module_from_spec(spec); spec.loader.exec_module(p)
print("; ".join(p.secret_problems(tomllib.loads(sys.stdin.read()))) or "ok")' "$SCRIPTS/lib/pkg_perms.py"; }
good='requires_core = ">=12"
permissions = ["secrets:a"]
[[secret]]
name = "a"
label = "A"
kind = "line"'
check_eq "a good declaration" ok "$(problems <<<"$good")"
check_match "the permission is needed" "needs the permission secrets:a" "$(sed 's/"secrets:a"//' <<<"$good" | problems)"
check_match "the API level is needed" 'requires_core = ">=12"' "$(sed 's/>=12/>=11/' <<<"$good" | problems)"
check_match "the kind is line or text" "kind is line or text" "$(sed 's/"line"/"file"/' <<<"$good" | problems)"
check_match "an unknown key is refused" "no key path" "$(printf '%s\npath = "/etc/shadow"\n' "$good" | problems)"
check_match "a name is not a path" "name is a-z" "$(sed 's|name = "a"|name = "../a"|' <<<"$good" | problems)"
upgrade=$(python3 -I -c 'import sys, importlib.util
spec = importlib.util.spec_from_file_location("p", sys.argv[1]); p = importlib.util.module_from_spec(spec); spec.loader.exec_module(p)
m = lambda kind: {"permissions": ["secrets:a"], "secret": [{"name": "a", "label": "A", "kind": kind}]}
print(p.upgrade(m("line"), m("text")), p.upgrade(m("line"), m("line")))' "$SCRIPTS/lib/pkg_perms.py")
check_match "a changed kind shows in the permission diff" "secrets:a .its kind is now text.'\] \[\]" "$upgrade"

echo "-- the web form of a package (ADR 0057 S3)"
C="bash $SCRIPTS/pkg-change.sh"
export HS_VAULT_OPEN=1
out=$($C plan secret-set demo password 2>&1); rc=$?
check_eq "a plan for a declared secret is allowed" "0 status	ok" "$rc $(head -n 1 <<<"$out")"
check_match "the plan names the fixed command" "command	hs pkg secret set demo password" "$out"
rc=0; out=$(printf '%s' "$VALUE" | $C start secret-set demo password 2>&1) || rc=$?
check_eq "start stores what comes on stdin" "0 status	done $VALUE" "$rc $(head -n 1 <<<"$out") $(cat "$F")"
check_eq "and prints no value" "0" "$(grep -c "$VALUE" <<<"$out")"
out=$($C plan secret-set demo password 2>&1)
check_match "a plan says that a set value is replaced" "it is replaced" "$out"
out=$(printf 'two\nlines' | $C start secret-set demo password 2>&1 || true)
check_match "a second line is refused and the value stays" "one line" "$out"
check_eq "the old value is there" "$VALUE" "$(cat "$F")"
for bad in "demo other" "nosuch password" "demo ../../restic-password" "../demo password" "demo"; do
  rc=0
  read -ra words <<<"$bad"
  out=$(echo x | $C start secret-set "${words[@]}" 2>&1) || rc=$?
  check_eq "refused: secret-set $bad" "1 status	refused" "$rc $(head -n 1 <<<"$out")"
done
unset HS_VAULT_OPEN
out=$($C plan secret-set demo password 2>&1 || true)
check_match "a closed vault refuses the plan" "code	vault.locked" "$out"

echo "-- the form of a package page"
forms() { python3 -I -c 'import sys, json, importlib.util
spec = importlib.util.spec_from_file_location("b", sys.argv[1]); b = importlib.util.module_from_spec(spec); spec.loader.exec_module(b)
block = json.loads(sys.stdin.read())
print("; ".join(b.form_problems("demo", block, "form", [], ["password"])) or "ok")' "$SCRIPTS/lib/pkg_blocks.py"; }
field='{"key": "value", "label": "Password", "type": "secret", "secret": "password"}'
check_eq "a form that sets a secret" ok "$(forms <<<"{\"fields\": [$field]}")"
check_match "it may not have a plan of the package" "has no plan" "$(forms <<<"{\"fields\": [$field], \"plan\": [\"ext/demo\", \"x\"]}")"
check_match "it may not put the value on stdin of a command" "has no stdin" "$(forms <<<"{\"fields\": [$field], \"stdin\": \"value\"}")"
check_match "only a declared secret" "names no" "$(forms <<<"{\"fields\": [${field/\"password\"/\"other\"}]}")"
check_match "no second field" "one field only" "$(forms <<<"{\"fields\": [$field, $field]}")"
check_match "a manifest cannot name the package" "no key package" "$(forms <<<"{\"fields\": [${field%\}}, \"package\": \"victim\"}]}")"

finish
