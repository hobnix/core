#!/usr/bin/env bash
# The OpenAPI document (docs/api/openapi.json, generator rust/hobnix-core/examples/openapi) matches the registry, docs/api/sys.toml, the route
# table and the allowlists. No root, no server. Needs the generator: HS_OPENAPI=<built example>, else cargo builds it; skipped (77) without
# cargo and in CI's `tests` job, where the job `rust` runs this with the binary it built.
# Where nix is there and no binary is given, the whole test runs in scripts/dev/rust-shell.nix (the SQLite hobnix-core links).
if [ -z "${CI:-}${HS_OPENAPI:-}${HOBNIX_RUST_SHELL:-}" ] && [ "$(uname -s)" = Linux ] && command -v nix-shell >/dev/null; then
  exec nix-shell "$(dirname "$0")/../scripts/dev/rust-shell.nix" --run "$(printf 'exec bash %q' "$0")"
fi
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
GEN=${HS_OPENAPI:-}
if [ -z "$GEN" ]; then
  [ -z "${CI:-}" ] || { echo "  skip  CI runs this in the job rust"; exit 77; }
  command -v cargo >/dev/null || { echo "  skip  cargo missing"; exit 77; }
  cargo build -q --locked -p hobnix-core --example openapi --manifest-path "$ROOT/rust/Cargo.toml" > "$WORK/cargo.log" 2>&1 </dev/null \
    || { fail "cargo build of the generator: $(tail -n 8 "$WORK/cargo.log" | tr '\n' ' ')"; finish; }
  GEN=${CARGO_TARGET_DIR:-$ROOT/rust/target}/debug/examples/openapi
fi

echo "-- the committed document is current"
check "docs/api/openapi.json is up to date (else, in rust/: cargo run -p hobnix-core --example openapi -- write)" $GEN check

echo "-- a new sys row makes it stale"
cp "$SCRIPTS/lib/registry.tsv" "$WORK/reg.tsv"
printf 'sys\tsys zz-test probe\tjobs.sh\t--list\tprobe\t-\t\n' >> "$WORK/reg.tsv"
rc=0; err=$($GEN check --registry "$WORK/reg.tsv" 2>&1 >/dev/null) || rc=$?
check_eq "check exits 1 with an extra row" "1" "$rc"
check_out "check says the row has no role" "no role for 'sys zz-test probe'" echo "$err"

echo "-- a new row with a role still makes the document stale"
cp "$SCRIPTS/../docs/api/sys.toml" "$WORK/shapes.toml"
printf '
["zz-test probe"]
role = "viewer"
' >> "$WORK/shapes.toml"
rc=0; err=$($GEN check --registry "$WORK/reg.tsv" --shapes "$WORK/shapes.toml" 2>&1 >/dev/null) || rc=$?
check_eq "check exits 1 with a decided extra row" "1" "$rc"
check_out "check says stale" "stale" echo "$err"

echo "-- a plan row cannot be viewer; an unknown role is refused"
printf 'sys	sys zz-test plan <action>	jobs.sh	--list	probe	-	
' >> "$WORK/reg.tsv"
printf '
["zz-test plan <action>"]
role = "viewer"
' >> "$WORK/shapes.toml"
rc=0; err=$($GEN check --registry "$WORK/reg.tsv" --shapes "$WORK/shapes.toml" 2>&1 >/dev/null) || rc=$?
check_eq "check exits 1 for a viewer plan row" "1" "$rc"
check_out "check names the rule" "cannot be viewer" echo "$err"
sed -i 's/^role = "viewer"$/role = "root"/' "$WORK/shapes.toml"
rc=0; err=$($GEN check --registry "$WORK/reg.tsv" --shapes "$WORK/shapes.toml" 2>&1 >/dev/null) || rc=$?
check_out "check names the unknown role" "unknown role" echo "$err"

echo "-- docs/api/sys.toml has no entry without a row"
bad=$(python3 - "$ROOT" <<'EOF'
import sys, tomllib
root = sys.argv[1]
rows = set()
import glob
for line in [l for f in [root + "/scripts/lib/registry.tsv"] + glob.glob(root + "/capabilities/*/commands.tsv") for l in open(f, encoding="utf-8")]:
    c = line.rstrip("\n").split("\t")
    if c[0] == "sys":
        rows.add(c[1].split(" ", 1)[1])
for k in tomllib.load(open(root + "/docs/api/sys.toml", "rb")):
    if k not in rows:
        print(k)
EOF
)
check_eq "every sys.toml key is a sys row" "" "$bad"

echo "-- the document parses and agrees with the registry"
got=$(python3 - "$ROOT" <<'EOF'
import json, sys
root = sys.argv[1]
d = json.load(open(root + "/docs/api/openapi.json", encoding="utf-8"))
ops = sum(len(v) for v in d["paths"].values() if "servers" not in v)
import glob
rows = sum(1 for f in [root + "/scripts/lib/registry.tsv"] + glob.glob(root + "/capabilities/*/commands.tsv") for l in open(f, encoding="utf-8") if l.startswith("sys	"))
level = open(root + "/scripts/lib/api-level", encoding="utf-8").read().strip()
print("ok" if ops == rows and d["info"]["version"] == level else "operations %d, rows %d, version %s, api-level %s" % (ops, rows, d["info"]["version"], level))
EOF
)
check_eq "one operation per sys row, version equals api-level" "ok" "$got"

echo "-- every operation has a role, and the ADR table lists the same rows"
got=$(python3 - "$ROOT" <<'EOF'
import json, sys
root = sys.argv[1]
d = json.load(open(root + "/docs/api/openapi.json", encoding="utf-8"))
roles = {"viewer", "app-manager", "admin"}
ops = [o for v in d["paths"].values() if "servers" not in v for o in v.values()]
bad = [o["operationId"] for o in ops if o.get("x-hs-role") not in roles or (o["x-hs-role"] == "viewer" and o["x-hs-sys"]["class"] in ("plan", "start"))]
table = [l for l in open(root + "/docs/adr/0012-roles-sys-rows.tsv", encoding="utf-8") if l.strip() and not l.startswith("#")]
print("ok" if not bad and len(table) == len(ops) else "bad roles %s, table rows %d, operations %d" % (bad, len(table), len(ops)))
EOF
)
check_eq "x-hs-role on every operation, none viewer on plan or start, ADR table complete" "ok" "$got"

echo "-- the status words the scripts print are in the document"
got=$(python3 - "$ROOT" <<'EOF'
import glob, json, re, sys
root = sys.argv[1]
found = set()
for f in glob.glob(root + "/scripts/*-change.sh"):
    found |= set(re.findall(r"""['"]status\\t([a-z_-]+)""", open(f, encoding="utf-8").read()))
d = json.load(open(root + "/docs/api/openapi.json", encoding="utf-8"))
enum = set(d["components"]["schemas"]["ChangeLines"]["items"]["oneOf"][0]["prefixItems"][1]["enum"])
print("ok" if found == enum else "scripts print %s, STATUS has %s (edit STATUS in rust/hobnix-core/examples/openapi/shape.rs)" % (sorted(found), sorted(enum)))
EOF
)
check_eq "STATUS of the generator equals the status words of scripts/*-change.sh" "ok" "$got"

echo "-- the HTTP routes (ADR 0037 rule 20, ADR 0039 rules 1, 2 and 10)"
got=$(python3 - "$ROOT" <<'EOF'
import json, sys
d = json.load(open(sys.argv[1] + "/docs/api/openapi.json", encoding="utf-8"))
web = {(m, p): o for p, v in d["paths"].items() if "servers" in v for m, o in v.items() if m != "servers"}
untiered = sorted(p for (m, p), o in web.items() if o.get("x-hobnix-tier") not in ("public", "internal"))
public = sorted("%s %s" % k for k, o in web.items() if o.get("x-hobnix-tier") == "public")
want = sorted(["get /api/events", "get /api/sys/jobs/list", "get /api/sys/jobs/record/{arg1}", "get /api/sys/jobs/records",
               "get /api/sys/jobs/running", "get /api/sys/jobs/stream/{unit}", "get /api/sys/jobs/tail/{arg1}", "post /api/plan", "post /api/start"])
frames = sorted(web.get(("get", "/api/events"), {}).get("x-hobnix-frames", {}))
ok = not untiered and public == want and frames == ["beat", "domain", "resync"]
print("ok" if ok else "without tier %s, public %s, frames %s" % (untiered, public, frames))
EOF
)
check_eq "every route has a tier, the public ones are those of rule 2, the three public frames are listed" "ok" "$got"

got=$(python3 - "$ROOT" <<'EOF'
import glob, json, re, sys
root = sys.argv[1]
listed = [p for p, v in json.load(open(root + "/docs/api/openapi.json", encoding="utf-8"))["paths"].items() if "servers" in v]
sources = [root + "/scripts/web-serve.py"] + glob.glob(root + "/rust/hobnix-daemon/src/web/**/*.rs", recursive=True)
missing = set()
for f in sources:
    if f.endswith("tests.rs") or "/tests/" in f:      # test code names example paths
        continue
    text = open(f, encoding="utf-8").read().split("#[cfg(test)]")[0]
    for path in re.findall(r'"(/api/[A-Za-z0-9/_.-]*|/theme\.css|/favicon\.svg)"', text):
        # a literal may be a route or the start of one (the route reads the rest of the path)
        start = path.rstrip("/") + "/"
        if not (path in listed or any(p.startswith(start) for p in listed)):
            missing.add(path)
print("ok" if not missing else "not in the route table: %s" % " ".join(sorted(missing)))
EOF
)
check_eq "every route of web-serve.py and of hobnixd web is in the document" "ok" "$got"

finish
