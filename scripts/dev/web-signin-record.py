#!/usr/bin/env python3
"""Record what the sign-in routes of a real server answer today (#1430 step 0). Run by scripts/dev/web-signin-record.sh, which makes a
throwaway API token and gives it on stdin (never argv or the environment). Only reads, the refusals of a wrong or missing credential and one
sign-in with a wrong password; writes one JSON file per call. A token, a cookie value, a password or the people in the session list are never
written (the list is reduced to its count and the keys of a row); a file that still looks like a secret is skipped.
usage: web-signin-record.py <output folder> [base url, default http://127.0.0.1:8480]"""
import json
import os
import re
import secrets
import socket
import sys
import urllib.error
import urllib.parse
import urllib.request

HEADERS = ("Content-Type", "Cache-Control", "Set-Cookie", "Retry-After", "WWW-Authenticate")
SECRET = re.compile(r"hn_[A-Za-z0-9_-]+|hs_session=[^;\" ]|\"password\" *:", re.I)


def call(base, method, path, headers=None, body=None, timeout=30):
    data = None if body is None else json.dumps(body).encode()
    req = urllib.request.Request(base + path, data=data, method=method)
    for k, v in (headers or {}).items():
        req.add_header(k, v)
    if data is not None:
        req.add_header("Content-Type", "application/json")
        req.add_header("Origin", base)
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            stream = (r.headers.get("Content-Type") or "").startswith("text/event-stream")
            return r.status, r.headers, b"" if stream else r.read()
    except urllib.error.HTTPError as e:
        return e.code, e.headers, e.read()
    except (socket.timeout, TimeoutError):
        return 0, {}, b""


def reduce(path, body):
    """the session list names people and addresses: keep how many and the keys of a row; csrf is a secret of a session"""
    if isinstance(body, dict) and isinstance(body.get("sessions"), list):
        rows = body["sessions"]
        return {"sessions": len(rows), "row_keys": sorted(rows[0]) if rows else []}
    if isinstance(body, dict) and "csrf" in body:
        return dict(body, csrf="<%d chars>" % len(str(body["csrf"])), features=sorted(body.get("features") or {}))
    return body


def record(out, name, method, path, status, headers, raw, request=None):
    text = raw.decode("utf-8", "replace")
    try:
        body = reduce(path, json.loads(text))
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


def main():
    out = sys.argv[1]
    base = (sys.argv[2] if len(sys.argv) > 2 else "http://127.0.0.1:8480").rstrip("/")
    bearer = {"Authorization": "Bearer " + sys.stdin.readline().strip()}
    os.makedirs(out, exist_ok=True)
    for name, path in (("session", "/api/session"), ("sessions", "/api/sessions")):
        record(out, name + "-none", "GET", path, *call(base, "GET", path))
        record(out, name + "-token", "GET", path, *call(base, "GET", path, bearer))
    record(out, "events-token", "GET", "/api/events?topics=", *call(base, "GET", "/api/events?topics=", bearer, timeout=5))
    record(out, "token-unknown", "GET", "/api/session", *call(base, "GET", "/api/session", {"Authorization": "Bearer hn_" + "A" * 43}))
    record(out, "token-garbage", "GET", "/api/session", *call(base, "GET", "/api/session", {"Authorization": "Bearer nonsense"}))
    record(out, "token-post", "POST", "/api/sessions/end-others", *call(base, "POST", "/api/sessions/end-others", bearer, {}), request={})
    record(out, "logout-none", "POST", "/api/logout", *call(base, "POST", "/api/logout", None, {}), request={})
    who = {"realm": "local", "user": "hs-record-nobody"}
    wrong = dict(who, password=secrets.token_urlsafe(12))      # thrown away; the file gets the request without it
    record(out, "login-wrong", "POST", "/api/login", *call(base, "POST", "/api/login", None, wrong), request=who)
    print("recorded into %s" % urllib.parse.quote(out), flush=True)


if __name__ == "__main__":
    main()
