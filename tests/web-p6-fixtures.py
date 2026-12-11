#!/usr/bin/env python3
"""Characterization of the web routes that move to hobnix-web (#1431 step 0): the answers a real server gave, recorded by
scripts/dev/web-p6-record.sh into tests/fixtures/web-p6/, keep the shapes the Python tests assume (status, the read headers, body keys,
the frame names and keys of /api/events). The Rust routes of step 4 must give the same. No secret is in a recording (hn_..., sid=...).
usage: web-p6-fixtures.py <group> [folder]   group: reads | plan | events | live | roles | skeleton
The group skeleton (#1429 step 0) is the static files, /theme.css, /favicon.svg, /api/hello and the Host refusal, GET and HEAD each.
Prints `none` (exit 0) while nothing is recorded, `ok <n>` (exit 0) when n recorded answers pass, else one line per problem (exit 1)."""
import json
import os
import re
import sys

here = os.path.dirname(os.path.abspath(__file__))
SECRET = re.compile(r"hn_[A-Za-z0-9_-]+|sid=[A-Za-z0-9_-]+")
FRAMES = {"domain", "resync", "beat", "changed", "down", "up"}
DOMAIN_KEYS = ["id", "kind", "level", "payload", "source", "subject", "text", "time"]      # today's row, no `v` (ADR 0039 rule 10 adds it)
EMPTY_FRAMES = {"resync", "beat", "down", "up"}
GROUPS = {"reads": ["reads"], "plan": ["plan-*"], "events": ["events"], "live": ["refresh", "sample"], "roles": ["read-unknown"],
          "skeleton": ["skeleton"]}
HELLO_KEYS = ["domain", "local_user", "locked", "setup"]                                  # the hs-hello meta of index.html (no facts)


def files(folder, group):
    out = []
    for name in GROUPS[group]:
        if name in ("reads", "skeleton"):
            d = os.path.join(folder, name)
            out += [os.path.join(d, f) for f in sorted(os.listdir(d)) if f.endswith(".json")] if os.path.isdir(d) else []
        elif name.endswith("*"):
            out += [os.path.join(folder, f) for f in sorted(os.listdir(folder)) if f.startswith(name[:-1]) and f.endswith(".json")] if os.path.isdir(folder) else []
        elif os.path.isfile(os.path.join(folder, name + ".json")):
            out.append(os.path.join(folder, name + ".json"))
    return out


def answer_problems(doc):
    """status, read headers and body of one recorded call"""
    bad = []
    if not isinstance(doc.get("status"), int):
        bad.append("no status")
    headers = doc.get("headers", {})
    if not str(headers.get("Content-Type", "")).startswith("application/json"):
        bad.append("not JSON: %s" % headers.get("Content-Type"))
    if ("X-HS-Status" in headers) != ("X-HS-Updated" in headers):
        bad.append("X-HS-Status and X-HS-Updated come together")
    body = doc.get("body")
    if not isinstance(body, dict):
        bad.append("the body is not an object")
    elif doc.get("status") != 200 and "error" not in body and "status" not in body:
        bad.append("a refusal without error or status")
    return bad


def event_problems(doc):
    bad = []
    if doc.get("status") != 200:
        return [] if doc.get("error") else ["no stream and no error"]
    for f in doc.get("frames", []):
        name = f.get("event")
        if name not in FRAMES:
            bad.append("unknown frame %s" % name)
        elif name == "domain" and (not f.get("id") or f.get("keys") != DOMAIN_KEYS):
            bad.append("domain frame: id %s, keys %s" % (f.get("id"), f.get("keys")))
        elif name == "changed" and f.get("keys") != ["gen", "topic"]:
            bad.append("changed frame keys %s" % f.get("keys"))
        elif name in EMPTY_FRAMES and f.get("keys") != []:
            bad.append("%s frame with data %s" % (name, f.get("keys")))
    return bad


def skeleton_problems(doc):
    """one answer of the skeleton group: the security headers on every answer, no-store first, HSTS only over HTTPS, HEAD without body"""
    bad = []
    if not isinstance(doc.get("status"), int):
        return ["no status"]
    h = doc.get("headers", {})
    if h.get("X-Content-Type-Options") != ["nosniff"] or h.get("Referrer-Policy") != ["no-referrer"]:
        bad.append("nosniff or no-referrer missing")
    if "frame-ancestors 'none'" not in "".join(h.get("Content-Security-Policy", [])):
        bad.append("no Content-Security-Policy with frame-ancestors 'none'")
    if h.get("Cache-Control", [""])[0] != "no-store":
        bad.append("Cache-Control does not start with no-store: %s" % h.get("Cache-Control"))
    if ("Strict-Transport-Security" in h) != bool(doc.get("https")):
        bad.append("Strict-Transport-Security only and always over HTTPS")
    if doc.get("method") == "HEAD" and doc.get("length") != 0:
        bad.append("HEAD with a body")
    if doc.get("foreign_host") and doc.get("status") != 421:
        bad.append("a foreign Host got %s, not 421" % doc.get("status"))
    if "hello" in doc and sorted(doc["hello"]) != HELLO_KEYS:
        bad.append("hs-hello keys %s" % sorted(doc["hello"]))
    return bad


def main():
    group = sys.argv[1]
    folder = sys.argv[2] if len(sys.argv) > 2 else os.path.join(here, "fixtures", "web-p6")
    paths = files(folder, group)
    if not paths:
        print("none")
        return 0
    bad = []
    for p in paths:
        with open(p, encoding="utf-8") as f:
            text = f.read()
        if SECRET.search(text):
            bad.append("%s: holds a token or session id" % p)
            continue
        doc = json.loads(text)
        found = event_problems(doc) if group == "events" else skeleton_problems(doc) if group == "skeleton" else answer_problems(doc)
        bad += ["%s: %s" % (os.path.basename(p), b) for b in found]
    if bad:
        print("\n".join(bad))
        return 1
    print("ok %d" % len(paths))
    return 0


if __name__ == "__main__":
    sys.exit(main())
