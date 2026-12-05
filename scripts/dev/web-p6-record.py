#!/usr/bin/env python3
"""Record what the web server of a real server answers today (#1431 step 0), for the characterization tests (tests/web-p6-fixtures.py).
Run by scripts/dev/web-p6-record.sh, which asks for an API token and gives it on stdin (never argv or the environment).
Only read-only calls: GET /api/sys/<words> of every READS entry without arguments, POST /api/plan (never /api/start), GET /api/events for
a short while, POST /api/live/refresh and /api/live/sample (to record the token's reach), and a few refusals. Writes one JSON file per call
to the output folder; the token, cookies and anything that looks like a token or a session id are never written.
usage: web-p6-record.py <output folder> [base url, default http://127.0.0.1:8480] [seconds of the event stream, default 40]
       web-p6-record.py skeleton <output folder> [base url]   (#1429 step 0: the skeleton group into <output folder>/skeleton, no token)"""
import hashlib
import html
import http.client
import importlib.util
import json
import os
import re
import socket
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

here = os.path.dirname(os.path.abspath(__file__))
HEADERS = ("Content-Type", "X-HS-Age", "X-HS-Updated", "X-HS-Status", "X-HS-Api-Level", "Cache-Control")
SECRET = re.compile(r"hn_[A-Za-z0-9_-]+|sid=[A-Za-z0-9_-]+")
PLANS = [{"area": "jobs", "args": ["run", "hs-health-check.service"]}, {"area": "nothing", "args": []}]
# the skeleton group (#1429): name, path, foreign Host; every one with GET and HEAD, no token, no cookie
SKELETON = [("root", "/", False), ("index", "/index.html", False), ("unknown", "/hobnix-skeleton-check", False),
            ("asset-missing", "/assets/hobnix-skeleton-missing.js", False), ("theme", "/theme.css", False),
            ("favicon", "/favicon.svg", False), ("hello", "/api/hello", False), ("foreign-host", "/", True)]
FOREIGN_HOST = "foreign.invalid"
HELLO_META = re.compile(rb'<meta name="hs-hello" content="([^"]*)"')


def load_web_serve():
    spec = importlib.util.spec_from_file_location("web_serve", os.path.join(here, "..", "web-serve.py"))
    ws = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(ws)
    return ws


def call(base, token, method, path, body=None, timeout=60):
    data = None if body is None else json.dumps(body).encode()
    req = urllib.request.Request(base + path, data=data, method=method)
    req.add_header("Authorization", "Bearer " + token)
    if data is not None:
        req.add_header("Content-Type", "application/json")
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            return r.status, r.headers, r.read()
    except urllib.error.HTTPError as e:
        return e.code, e.headers, e.read()


def record(out, name, method, path, status, headers, raw, request=None):
    text = raw.decode("utf-8", "replace")
    try:
        body = json.loads(text)
    except ValueError:
        body = text
    doc = {"method": method, "path": path, "request": request, "status": status,
           "headers": {h: headers.get(h) for h in HEADERS if headers.get(h) is not None}, "body": body}
    dump = json.dumps(doc, indent=1, ensure_ascii=False)
    if SECRET.search(dump):
        print("skipped (looks like a secret): %s %s" % (method, path), flush=True)
        return
    with open(os.path.join(out, name + ".json"), "w", encoding="utf-8") as f:
        f.write(dump + "\n")


def events(base, token, seconds):
    """-> [{event, id (bool), keys}] of the frames of /api/events in `seconds`; the data is reduced to its keys (no ids, no texts)"""
    req = urllib.request.Request(base + "/api/events")
    req.add_header("Authorization", "Bearer " + token)
    frames, frame, end = [], {}, time.time() + seconds
    try:
        with urllib.request.urlopen(req, timeout=seconds + 5) as r:
            status, headers = r.status, r.headers
            while time.time() < end:
                line = r.readline().decode("utf-8", "replace").rstrip("\n")
                if line.startswith("event: "):
                    frame["event"] = line[7:]
                elif line.startswith("id: "):
                    frame["id"] = True
                elif line.startswith("data: "):
                    try:
                        d = json.loads(line[6:])
                        frame["keys"] = sorted(d) if isinstance(d, dict) else type(d).__name__
                    except ValueError:
                        frame["keys"] = "not json"
                elif line == "" and frame:
                    frames.append(frame)
                    frame = {}
    except urllib.error.HTTPError as e:
        return e.code, e.headers, e.read().decode("utf-8", "replace"), []
    except (socket.timeout, TimeoutError, OSError):
        status, headers = 200, {}
    return status, headers, None, frames


def skeleton_doc(method, path, foreign, https, status, header_items, raw):
    """one answer of the skeleton group: status, every header but Date (a header sent twice keeps both values), the body's sha256 and
    length, a JSON body itself, and for index.html the decoded hs-hello meta"""
    headers = {}
    for k, v in header_items:
        if k.lower() != "date":
            headers.setdefault(k, []).append(v)
    doc = {"method": method, "path": path, "foreign_host": foreign, "https": https, "status": status, "headers": headers,
           "length": len(raw), "sha256": hashlib.sha256(raw).hexdigest()}
    if "application/json" in "".join(headers.get("Content-Type", [])) and raw:
        doc["body"] = json.loads(raw.decode("utf-8", "replace"))
    m = HELLO_META.search(raw)
    if m:
        doc["hello"] = json.loads(html.unescape(m.group(1).decode("utf-8", "replace")))
    return doc


def skeleton(out, base):
    """#1429 step 0: GET and HEAD of the skeleton routes, written to <out>/skeleton/<name>-<method>.json"""
    url = urllib.parse.urlsplit(base)
    https = url.scheme == "https"
    folder = os.path.join(out, "skeleton")
    os.makedirs(folder, exist_ok=True)
    for name, path, foreign in SKELETON:
        for method in ("GET", "HEAD"):
            conn = (http.client.HTTPSConnection if https else http.client.HTTPConnection)(url.hostname, url.port, timeout=30)
            conn.request(method, path, headers={"Host": FOREIGN_HOST if foreign else url.netloc})
            r = conn.getresponse()
            doc = skeleton_doc(method, path, foreign, https, r.status, r.getheaders(), r.read())
            conn.close()
            dump = json.dumps(doc, indent=1, ensure_ascii=False)
            if SECRET.search(dump):
                print("skipped (looks like a secret): %s %s" % (method, path), flush=True)
                continue
            with open(os.path.join(folder, "%s-%s.json" % (name, method.lower())), "w", encoding="utf-8") as f:
                f.write(dump + "\n")
    print("recorded into %s" % folder, flush=True)


def main():
    if sys.argv[1] == "skeleton":
        return skeleton(sys.argv[2], (sys.argv[3] if len(sys.argv) > 3 else "http://127.0.0.1:8480").rstrip("/"))
    out = sys.argv[1]
    base = (sys.argv[2] if len(sys.argv) > 2 else "http://127.0.0.1:8480").rstrip("/")
    seconds = int(sys.argv[3]) if len(sys.argv) > 3 else 40
    token = sys.stdin.readline().strip()
    os.makedirs(os.path.join(out, "reads"), exist_ok=True)
    ws = load_web_serve()
    for words, spec in ws.READS.items():
        if spec.get("args") or words[0] == "ext":
            continue
        path = "/api/sys/" + "/".join(words)
        record(os.path.join(out, "reads"), "-".join(words), "GET", path, *call(base, token, "GET", path))
    record(out, "read-unknown", "GET", "/api/sys/nothing/here", *call(base, token, "GET", "/api/sys/nothing/here"))
    for i, body in enumerate(PLANS):
        record(out, "plan-%d" % i, "POST", "/api/plan", *call(base, token, "POST", "/api/plan", body), request=body)
    for path, body in (("/api/live/refresh", {"topics": ["status"]}), ("/api/live/sample", {"samples": []})):
        record(out, path.rsplit("/", 1)[1], "POST", path, *call(base, token, "POST", path, body), request=body)
    status, headers, error, frames = events(base, token, seconds)
    doc = {"status": status, "headers": {h: headers.get(h) for h in HEADERS if headers.get(h) is not None}, "error": error, "frames": frames}
    with open(os.path.join(out, "events.json"), "w", encoding="utf-8") as f:
        f.write(json.dumps(doc, indent=1) + "\n")
    print("recorded into %s" % out, flush=True)


if __name__ == "__main__":
    main()
