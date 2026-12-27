#!/usr/bin/env python3
"""Action-row check (#457, docs/PLAN-navigation.md step 6): no action row with more than three visible buttons.

  web-actions.py [--root DIR]

An action row is a `{#snippet actions()}` block (PageHeader, Section, ...) or an element whose class is `actions`, `acts` or ends in
`-actions`. Visible buttons are the `<Button` tags in the row that can be shown at the same time: the branches of one `{#if}`/`{:else}` are alternatives,
so only the largest branch counts; a `<Menu` inside the row is not counted. A file's number is its largest row.
Exit 1 if any file has a row with more than three; there is no baseline and no list (ADR 0035).
"""
import argparse
import re
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
LIMIT = 3
VOID = ("input", "br", "img", "hr")
TAG = re.compile(
    r"""<(/?)([a-zA-Z][\w.-]*)((?:"[^"]*"|'[^']*'|\{(?:[^{}]|\{[^{}]*\})*\}|[^>"'{])*)>"""
    r"""|\{(#snippet\s+\w+|/snippet)[^}]*\}"""
    r"""|\{(\#if|:else|/if)(?:[^{}]|\{[^{}]*\})*\}""",
    re.S,
)
ROWCLASS = re.compile(r'class\s*=\s*"([^"]*)"')


def is_row_class(attrs):
    m = ROWCLASS.search(attrs)
    return bool(m) and any(t in ("actions", "acts") or t.endswith("-actions") for t in m.group(1).split())


def rows(text):
    """Yield the number of visible Button tags of each action row in text."""
    text = re.sub(r"<!--.*?-->", "", text, flags=re.S)
    for tag in ("script", "style"):
        text = re.sub(r"<%s\b.*?</%s>" % (tag, tag), "", text, flags=re.S)
    stack = []      # ("snip", row|None) / ("el", name, row|None) / ("menu", "Menu", None)
    live = []       # rows that are open
    ifs = []        # open {#if}: [row it counts into, count at its start, largest finished branch]; the branches are alternatives
    for m in TAG.finditer(text):
        if m.group(5):
            kw = m.group(5)
            if kw == "#if":
                ifs.append([live[-1] if live else None, live[-1]["n"] if live else 0, 0])
            elif ifs and ifs[-1][0] is not None and ifs[-1][0] in live:
                f = ifs[-1]
                f[2] = max(f[2], f[0]["n"] - f[1])
                f[0]["n"] = f[1] if kw == ":else" else f[1] + f[2]
                if kw == "/if":
                    ifs.pop()
            elif kw == "/if" and ifs:
                ifs.pop()
            continue
        if m.group(4):
            if m.group(4) == "/snippet":
                while stack and stack[-1][0] != "snip":
                    stack.pop()
                if stack:
                    row = stack.pop()[1]
                    if row is not None:
                        live.remove(row)
                        yield row["n"]
            else:
                row = {"n": 0} if re.fullmatch(r"#snippet\s+actions", m.group(4)) else None
                if row is not None:
                    live.append(row)
                stack.append(("snip", row))
            continue
        closing, name, attrs = m.group(1) == "/", m.group(2), m.group(3)
        if closing:
            for i in range(len(stack) - 1, -1, -1):
                if stack[i][0] != "snip" and stack[i][1] == name:
                    for s in stack[i:]:
                        if s[0] == "snip":
                            continue
                        if s[2] is not None:
                            live.remove(s[2])
                            yield s[2]["n"]
                    del stack[i:]
                    break
            continue
        if name == "Button":
            if live and not any(s[0] == "menu" for s in stack):
                live[-1]["n"] += 1
            continue
        if name in VOID or attrs.rstrip().endswith("/"):
            continue
        row = {"n": 0} if is_row_class(attrs) else None
        if row is not None:
            live.append(row)
        stack.append(("menu" if name == "Menu" else "el", name, row))
    for row in live:
        yield row["n"]


def current(root):
    root = Path(root)
    out = {}
    for p in sorted(root.rglob("*.svelte")):
        n = max(rows(p.read_text(encoding="utf-8", errors="replace")), default=0)
        if n > LIMIT:
            out[p.relative_to(root).as_posix()] = n
    return out


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--root", default=str(REPO / "web" / "src"))
    a = ap.parse_args()
    over = current(a.root)
    for f in sorted(over):
        print("web/src/%s: %d visible buttons in an action row > %d: keep at most %d visible, put the rest in a Menu" % (f, over[f], LIMIT, LIMIT))
    return 1 if over else 0


if __name__ == "__main__":
    sys.exit(main())
