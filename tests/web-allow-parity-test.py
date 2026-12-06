#!/usr/bin/env python3
"""The allowlists READS and CHANGES of scripts/web-serve.py against their copy in hobnix-core (rust/hobnix-core/src/api/allow/*.jsonl, #1431):
the same entries, the tier of ADR 0039 rule 2, a sys-roles.tsv row for each (roles live there only). `--probes FILE` writes the requests and
the answers of web-serve.py that the Rust test `the_answers_of_web_serve_py_are_the_same` checks (HOBNIX_ALLOW_PROBES). Deleted with the
Python lists once the hardware box of #1431 is ticked."""
import importlib.util
import json
import os
import re
import sys
import tempfile
import types
import unittest

here = os.path.dirname(os.path.abspath(__file__))
root = os.path.join(here, "..")
ALLOW = os.path.join(root, "rust", "hobnix-core", "src", "api", "allow")
os.environ["HS_WEB_QUIET"] = "1"
os.environ["HS_STATE_DIR"] = tempfile.mkdtemp()      # no package is on: the lists are the core's
spec = importlib.util.spec_from_file_location("web_serve", os.path.join(root, "scripts", "web-serve.py"))
ws = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ws)
ws.ext_refresh(force=True)

# values tried for every argument; the first one a pattern takes builds a request that should pass, all of them probe refusals
CANDIDATES = ["x", "x1", "1", "12", "a.b", "web", "media", "disk:x", "share:media", "x:x", "xx-1", "data-1", "hs-x.service", "on", "off", "/a",
              "/a/b", "shares/a", "a=b", "x=read", "", "..", "a..b", "/a/../b", "shares/../x", "a b", "A", "-x", "--x", "20261204-120000-backup-abcd",
              "shares:media:/a", "shares:media:/a/../b", "sda", "sda,sdb", "aa:bb:cc:dd:ee:ff", "ext4", "2026-12-04", "abc1234", "é", "x\ny",
              "a‍", "é", "a‿", "x²", "x٣", "x　y", "x\x1cy"]   # \w, \d, \s: marks and joiners are no word
LITERAL = re.compile(r"\^\(?(-{0,2}[a-z][a-z0-9-]*(?:\|-{0,2}[a-z][a-z0-9-]*)*)\)?\$")


def lines(name):
    with open(os.path.join(ALLOW, name), encoding="utf-8") as f:
        return [json.loads(line) for line in f]


def change_entry(e):
    """an entry of CHANGES in the form of changes.jsonl"""
    if isinstance(e, list):
        return list(e)
    o = {"fixed": list(e["fixed"])}
    if e.get("opts"):
        o["opts"] = [{"flag": f, "pattern": p, "repeats": r} for f, (p, r) in e["opts"].items()]
    if e.get("need"):
        o["need"] = list(e["need"])
    for k in ("stdin", "selection", "document"):
        if e.get(k):
            o[k] = True
    return o


def values(pattern):
    """the values a pattern is probed with: its literal words and the candidates"""
    m = LITERAL.fullmatch(pattern)
    return (m.group(1).split("|") if m else []) + CANDIDATES


def good(pattern):
    return next((v for v in values(pattern) if re.fullmatch(pattern, v)), None)


def resolve(segments, query):
    q = {}
    for name, value in query:
        q.setdefault(name, []).append(value)
    hit = ws.Reads.resolve(types.SimpleNamespace(_resolve_topic=lambda s, q: s), segments, q)      # the topic is not compared
    return None if hit is None else hit[1]


def change(area, args):
    hits = [(e, ws._entry_match(e, args)) for e in ws.CHANGES.get(area, [])]
    if not any(ok for _, (ok, _) in hits):
        return None
    takes = lambda k: any(ok and isinstance(e, dict) and bool(e.get(k)) for e, (ok, _) in hits)
    return [any(ok and st for _, (ok, st) in hits), takes("selection"), takes("document")]


def probes():
    reads, changes = [], []
    for words, s in ws.READS.items():
        args = [good(p) for p in s.get("args", [])]
        if None in args:
            continue
        base = list(words) + args
        reads.append([base, [], resolve(base, [])])
        reads.append([base + ["x"], [], resolve(base + ["x"], [])])
        for i, p in enumerate(s.get("args", [])):
            for v in values(p):
                seg = list(base)
                seg[len(words) + i] = v
                reads.append([seg, [], resolve(seg, [])])
        for name, (p, _) in s.get("query", {}).items():
            for v in values(p):
                reads.append([base, [[name, v]], resolve(base, [(name, v)])])
        reads.append([base, [[n, good(p) or "x"] for n, (p, _) in s.get("query", {}).items()],
                      resolve(base, [(n, good(p) or "x") for n, (p, _) in s.get("query", {}).items()])])
    for area, entries in ws.CHANGES.items():
        for e in entries:
            fixed = e if isinstance(e, list) else e["fixed"]
            args = [good(p) for p in fixed]
            if None in args:
                continue
            opts = {} if isinstance(e, list) else e.get("opts", {})
            for flag in ([] if isinstance(e, list) else e.get("need", [])):
                p = opts[flag][0]
                args += [flag] if p is None else [flag, good(p) or "x"]
            tries = [args, args[:-1], args + ["--nothing"]]
            for i, p in enumerate(fixed):
                for v in values(p):
                    tries.append(args[:i] + [v] + args[i + 1:])
            for flag, (p, _) in opts.items():
                tries.append(args + [flag])
                tries.append(args + [flag, flag] if p is None else args + [flag, good(p) or "x", flag, good(p) or "x"])
                for v in ([] if p is None else values(p)):
                    tries.append(args + [flag, v])
            changes += [[area, t, change(area, t)] for t in tries]
    return {"reads": reads, "changes": changes}


class Parity(unittest.TestCase):
    def test_the_reads_are_the_same(self):
        rust = lines("reads.jsonl")
        self.assertEqual([tuple(r["words"]) for r in rust], list(ws.READS), "same words, same order")
        for r in rust:
            s = ws.READS[tuple(r["words"])]
            self.assertEqual(r["kind"], s["kind"], r["words"])
            self.assertEqual((r["ttl"], r.get("nocache", False), r.get("ondemand", False)),
                             (s["ttl"], bool(s.get("nocache")), bool(s.get("ondemand"))), r["words"])      # the cache of the daemon (#1431 step 3a)
            self.assertEqual(r.get("args", []), list(s.get("args", [])), r["words"])
            self.assertEqual({q["name"]: (q["pattern"], q["flag"]) for q in r.get("query", [])}, dict(s.get("query", {})), r["words"])
            t = s.get("topic")      # the live topic of features.topics (#1430 step 4c)
            self.assertEqual(r.get("topic"), list(t) if isinstance(t, tuple) else t, r["words"])

    def test_the_changes_are_the_same(self):
        rust = lines("changes.jsonl")
        self.assertEqual([a["area"] for a in rust], list(ws.CHANGES), "same areas, same order")
        for a in rust:
            self.assertEqual(a["entries"], [change_entry(e) for e in ws.CHANGES[a["area"]]], a["area"])

    def test_only_the_job_reads_are_public(self):
        public = [r["words"] for r in lines("reads.jsonl") if r["tier"] == "public"]
        self.assertEqual(public, [list(w) for w in ws.READS if w[0] == "jobs"])
        self.assertEqual({a["tier"] for a in lines("changes.jsonl")}, {"internal"})
        self.assertTrue(all(r["tier"] in ("public", "internal") for r in lines("reads.jsonl")))

    def test_every_entry_has_a_row_in_sys_roles(self):
        table = ws.RoleTable(os.path.join(root, "scripts", "lib", "sys-roles.tsv"))
        bare = [r["words"] for r in lines("reads.jsonl") if table.match(r["words"] + ["x"] * len(r.get("args", [])))[1] is None]
        self.assertEqual(bare, [], "a read without a row in docs/api/sys.toml")
        table.match(["x"])
        missing = [a["area"] + " " + verb for a in lines("changes.jsonl") for verb in ("plan", "start")      # "pkg/bundle" = the words `pkg bundle`
                   if not any(row[:len(a["area"].split("/")) + 1] == tuple(a["area"].split("/") + [verb]) for row, _ in table.rows)]
        self.assertEqual(missing, [], "an area without its plan and start rows")

    def test_the_probes_refuse_and_take(self):
        p = probes()
        self.assertGreater(len(p["reads"]), 1000)
        self.assertGreater(len(p["changes"]), 1000)
        self.assertTrue(any(a is None for _, _, a in p["reads"]) and any(a is not None for _, _, a in p["reads"]))
        self.assertTrue(any(a is None for _, _, a in p["changes"]) and any(a is not None for _, _, a in p["changes"]))


if __name__ == "__main__":
    if sys.argv[1:2] == ["--probes"]:
        with open(sys.argv[2], "w", encoding="utf-8") as f:
            json.dump(probes(), f)
        sys.exit(0)
    unittest.main()
