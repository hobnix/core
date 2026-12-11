#!/usr/bin/env python3
"""Rule check for raw markup in web/src (no baseline, no exceptions: ADR 0035 items 5 and 6).

  web-ratchet-test.py [--root DIR]

Outside web/src/ui no file has a raw <input>, <select>, <textarea> or a hex colour, and no file has a `svelte-ignore` comment.
An own scoped <style> block for the layout of one component is allowed (web/CLAUDE.md). Exit 1 and one line per finding otherwise.
"""
import argparse
import re
import subprocess
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
INV = REPO / "scripts" / "dev" / "web-inventory.py"
COLS = ["input", "select", "textarea", "style", "hex"]
FORBIDDEN = ["input", "select", "textarea", "hex"]
IGNORE = re.compile(r"svelte-ignore\b")


def current(root):
    p = subprocess.run([sys.executable, str(INV), "--root", str(root), "--files"], capture_output=True, text=True)
    if p.returncode != 0:
        print(p.stderr.strip(), file=sys.stderr)
        sys.exit(2)
    return p.stdout


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--root", default=str(REPO / "web" / "src"))
    a = ap.parse_args()
    bad = 0
    for line in current(a.root).splitlines()[1:]:
        if not line.strip():
            continue
        f = line.split("\t")
        vals = dict(zip(COLS, (int(x) for x in f[1:])))
        for c in FORBIDDEN:
            if vals[c]:
                print("web/src/%s: %d raw %s; use the ui components (or add one to ui first) and the tokens" % (f[0], vals[c], c))
                bad += 1
    for p in sorted(Path(a.root).rglob("*.svelte")):
        if "node_modules" in p.parts:
            continue
        for i, ln in enumerate(p.read_text(encoding="utf-8", errors="replace").splitlines(), 1):
            if IGNORE.search(ln):
                print("%s:%d: svelte-ignore; fix the cause" % (p.relative_to(a.root).as_posix(), i))
                bad += 1
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
