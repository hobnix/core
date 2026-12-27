#!/usr/bin/env bash
# scripts/dev/reads-inventory.py --check: a timer on a read with a fixed key needs a live topic; a read with a free argument, one that asks a
# remote host and one a generic page names at run time are on demand. No list, no baseline. A tiny fixture, then the real tree.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
INV=$ROOT/scripts/dev/reads-inventory.py
FX=$WORK/fx
mkdir -p "$FX/src/pages"
cat > "$FX/serve.py" <<'X'
NAME = r"^x$"
READS = {
    ("status",): {"kind": "tsv", "ttl": 10, "topic": "status"},
    ("pool", "info"): {"kind": "tsv", "ttl": 15, "query": {"pool": (NAME, "")}, "topic": {"bulk": "a", "fast": "b"}},
    ("ct", "logs"): {"kind": "text", "ttl": 3, "args": [NAME]},
    ("release", "show"): {"kind": "tsv", "ttl": 30},
    ("node", "status"): {"kind": "tsv", "ttl": 30, "args": [NAME]},
}
X
cat > "$FX/src/pages/A.svelte" <<'X'
<script>
  // const old = poll('/api/sys/release/show', 1000);
  const a = poll('/api/sys/status', 5000);
  const b = poll('/api/sys/release/show', 5000, 'release');
  const c = poll(() => (x ? `/api/sys/ct/logs/${name}` : ''), 5000);
  const d = poll('/api/sys/pool/info?pool=bulk', 5000);
  const e = poll(PATH, 5000);
  const CH = '/api/sys/status';
  const g = poll(CH, 5000);
  const i = poll('/api/sys/pool/info?pool=other', 5000);
  const t = poll('/api/sys/release/show', 5000);
  const n = poll(() => `/api/sys/node/status/${node}`, 5000);
  const v = poll('/api/proxy/status', 5000);
</script>
X
run() { python3 "$INV" --root "$FX/src" --serve "$FX/serve.py" "$@"; }

check_out "tsv: a topic read polled with a topic is live" $'poll\tstatus\tpages/A.svelte:3\tmap\tlive' run --tsv
check_out "tsv: explicit topic is live" $'poll\trelease show\tpages/A.svelte:4\texplicit\tlive' run --tsv
check_out "tsv: free argument is on demand" $'poll\tct logs\tpages/A.svelte:5\t-\tfree argument' run --tsv
check_out "tsv: the pool mapped to a topic is live" $'poll\tpool info\tpages/A.svelte:6\tmap\tlive' run --tsv
check_out "tsv: a dynamic path is a generic page" $'poll\tdynamic:pages/A.svelte\tpages/A.svelte:7\t-\tgeneric page' run --tsv
check_out "tsv: the node group is remote" $'poll\tnode status\tpages/A.svelte:12\t-\tremote' run --tsv
check_out "tsv: the VPS probe is remote" $'poll\tpath:/api/proxy/status\tpages/A.svelte:13\t-\tremote' run --tsv
check_out "tsv: a pool other than bulk/fast has a free argument" $'poll\tpool info\tpages/A.svelte:10\t-\tfree argument' run --tsv
check_out "tsv: a fixed key polled without a topic is timed" $'poll\trelease show\tpages/A.svelte:11\t-\ttimed' run --tsv
check_eq "tsv: a poll in a comment is not a call" 0 "$(run --tsv | grep -c 'A.svelte:2')"

out=$(run --check 2>&1); rc=$?
check_eq "a timer on a fixed key fails" 1 "$rc"
check_match "the timed poll is named" 'pages/A.svelte:11: timer on the fixed-key read release show' "$out"
check_eq "only that one is named" 1 "$(printf '%s\n' "$out" | grep -c .)"
sed -i "/release\/show\x27, 5000);/d" "$FX/src/pages/A.svelte"
run --check >/dev/null 2>&1; check_eq "without it the fixture passes" 0 "$?"

python3 "$INV" --check >/dev/null 2>&1; check_eq "real tree passes" 0 "$?"
check_out "real tree lists reads" '^read	status	' python3 "$INV" --tsv
finish
