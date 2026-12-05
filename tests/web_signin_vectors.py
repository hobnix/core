#!/usr/bin/env python3
"""Test vectors of the sign-in (#1430 step 0): what scripts/web-serve.py, scripts/token_store.py and scripts/first_run.py answer for fixed
inputs, written to tests/fixtures/web-signin/vectors.json. The Rust port (rust/hobnix-core/src/auth) must give the same byte for byte;
tests/web-login-test.py fails when the file and the Python code disagree. The clock and the random bytes are fixed here, nothing is random.
usage: web_signin_vectors.py check | write"""
import base64
import hashlib
import importlib.util
import json
import os
import sys
import tempfile
import types
from unittest import mock

here = os.path.dirname(os.path.abspath(__file__))
root = os.path.join(here, "..")
FILE = os.path.join(here, "fixtures", "web-signin", "vectors.json")
ROLES_FILE = os.path.join(root, "scripts", "lib", "sys-roles.tsv")
sys.path.insert(0, os.path.join(root, "scripts"))


def load(name, file):
    """The module of scripts/<file>, registered under `name` so web-serve.py imports the same one."""
    spec = importlib.util.spec_from_file_location(name, os.path.join(root, "scripts", file))
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


fr = load("first_run", "first_run.py")
tk = load("token_store", "token_store.py")
ws = load("web_serve_vectors", "web-serve.py")

BYTES = [bytes(32), bytes(range(32)), b"\xff" * 32, hashlib.sha256(b"hobnix").digest()]


def b64url(b):
    return base64.urlsafe_b64encode(b).decode().rstrip("=")


def sessions():
    tokens = [b64url(b) for b in BYTES] + ["abc", "Ünïcode-token", ""]
    return [{"token": t, "hash": ws._h(t), "sid": ws.Sessions.sid(t), "csrf": ws.csrf_for(t)} for t in tokens]


def api_tokens():
    out = []
    for b in BYTES:
        t = tk.PREFIX + b64url(b)
        out.append({"bytes": b.hex(), "token": t, "id": tk.token_id(t), "hash": tk.token_hash(t)})
    return out


def actors():
    names = ["HOME\\anna", "anna via token abcdEF12", "HOME\\anna via token Zz_-0123", "Jörg Müller", "x" * 80, "a;b$(c)`d", "日本語",
             "", "é", "😀ok", "mia@ad.home.lan", "ä" * 70]
    return [{"in": n, "out": ws.actor_name(n)} for n in names]


def role_needs():
    table = ws.RoleTable(ROLES_FILE)
    words = []
    with open(ROLES_FILE, encoding="utf-8") as f:
        for line in f:
            if line.startswith("#") or "\t" not in line:
                continue
            row = [("x%d" % i if w.startswith("<") else w) for i, w in enumerate(line.split("\t")[0].split())]
            words += [row, row + ["--json"]]
    words += [[], ["nothing"], ["nothing", "at", "all"], ["ct"], ["token"], ["ext"], ["ext", "demo", "plan", "x"]]
    return [{"words": w, "need": table.need(w), "row": (" ".join(table.match(w)[1]) if table.match(w)[1] else None)} for w in words]


def session_roles():
    handler = ws.make_handler(types.SimpleNamespace(cfg=ws.Config()))
    return [{"in": r, "out": handler._role({"role": r} if r is not None else {})} for r in (None, "admin", "app-manager", "viewer", "root", "", "Admin")]


def token_checks():
    st = tk.Store(os.path.join(tempfile.mkdtemp(), "none.json"))
    ok = {"name": "ci", "owner": "HOME_mia", "realm": "domain", "role": "viewer", "days": 90, "cap": None}
    changes = [{}, {"name": ""}, {"name": "-x"}, {"name": "a" * 40}, {"name": "a" * 41}, {"name": "a b"}, {"name": "a.b_c-d"}, {"role": "root"},
               {"realm": "x"}, {"owner": ""}, {"owner": "HOME\\mia"}, {"owner": "mia@ad"}, {"owner": "a" * 128}, {"owner": "a" * 129},
               {"owner": "_x"}, {"days": 0}, {"days": 1}, {"days": 365}, {"days": 366}, {"days": -5}, {"role": "admin", "cap": "app-manager"},
               {"role": "app-manager", "cap": "app-manager"}, {"role": "viewer", "cap": "viewer"}, {"role": "admin", "cap": "root"},
               {"name": "bad name", "role": "root"}, {"role": "root", "realm": "x"}, {"realm": "x", "owner": ""}]
    out = []
    for c in changes:
        a = dict(ok, **c)
        try:
            st.check(a["name"], a["owner"], a["realm"], a["role"], a["days"], a["cap"])
            res = None
        except ValueError as e:
            res = str(e)
        out.append(dict(a, refusal=res))
    return out


def first_runs():
    norm = ["abcde-fghjk-lmnpq-rstuv", "ABCDEFGHJKLMNPQRSTUV", "ab cd\te-FGHJK-LMNPQ-RSTUV", "ABCDE-FGHJK-LMNPQ-RSTU0", "ABCDE", "",
            "ABCDE-FGHJK-LMNPQ-RSTUV-" + "-" * 41, "ABCDE-FGHJK-LMNPQ-RSTUV-" + "-" * 40, "ßBCDE-FGHJK-LMNPQ-RSTU", "ﬀBCDE-FGHJK-LMNPQ-RSTU"]
    normalized = [{"in": t, "out": fr.normalize(t), "hash": fr._hash(fr.normalize(t)) if fr.normalize(t) else None} for t in norm]
    pws = ["", "short", "123456789", "1234567890", "x" * 256, "x" * 257, "ten chars\n", "tab\there pw", "del\x7fhere pw", "ünïcödé pw!", "😀" * 10]
    problems = [{"in": p, "out": fr.password_problem(p)} for p in pws]
    good = "ABCDE-FGHJK-LMNPQ-RSTUV"
    h = fr._hash(fr.normalize(good))
    pending = {"state": "pending", "hash": h, "issued": 1000.0, "expires": 4600.0, "fails": 0}
    cases = [(None, 2000.0, good, "adminuser"), ({"state": "done", "user": "adminuser", "done": 1.0}, 2000.0, good, "adminuser"),
             (dict(pending, fails=5), 2000.0, good, "adminuser"), (pending, 4600.0, good, "adminuser"), (pending, 2000.0, "WRONG-WRONG", "adminuser"),
             (dict(pending, fails=4), 2000.0, "ABCDE-FGHJK-LMNPQ-RSTUW", "adminuser"), (pending, 2000.0, good.lower(), "adminuser"),
             (pending, 2000.0, good, None), ({"state": "pending", "hash": "", "issued": 0, "expires": 0, "fails": 0}, 2000.0, good, "adminuser"),
             ({"state": "pending", "hash": h, "expires": 4600}, 2000.0, good, "adminuser"), ({"state": "other"}, 2000.0, good, "adminuser"),
             (dict(pending, fails=2.0), 2000.0, "x", "adminuser"), (dict(pending, extra=[1, 2]), 2000.0, "x", "adminuser")]
    redeems = []
    for rec, now, token, user in cases:
        path = os.path.join(tempfile.mkdtemp(), "first-run.json")
        if rec is not None:
            with open(path, "w") as f:
                json.dump(rec, f)
        result, got = fr.FirstRun(path, clock=lambda now=now: now).redeem(token, lambda user=user: user)
        after = None
        if os.path.exists(path):
            with open(path) as f:
                after = f.read()
        redeems.append({"record": None if rec is None else json.dumps(rec), "now": now, "token": token, "user": user, "result": result,
                        "got": got, "after": after})
    return {"normalize": normalized, "password_problem": problems, "redeem": redeems}


class Clock:
    def __init__(self):
        self.t = 0.0

    def __call__(self):
        return self.t


def throttle():
    clock, th, ops = Clock(), ws.Throttle(), []

    def run(at, op, *args):
        clock.t = at
        with mock.patch.object(ws.time, "time", clock):
            if op == "failed":
                th.failed(*args)
                ops.append({"at": at, "op": op, "keys": list(args)})
            elif op == "ok":
                th.ok(*args)
                ops.append({"at": at, "op": op, "keys": list(args)})
            elif op == "wait":
                ops.append({"at": at, "op": op, "keys": list(args), "want": th.wait(*args)})
            elif op == "slow":
                ops.append({"at": at, "op": op, "key": args[0], "delay": args[1], "want": th.slow(args[0], args[1])})
            else:
                ops.append({"at": at, "op": op, "want": len(th.fails)})

    for i in range(5):
        run(float(i), "failed", "ip:a", "user:domain:anna")
        run(i + 0.5, "wait", "ip:a")
        run(i + 0.5, "slow", "user:domain:anna", 1.0)
        run(i + 0.5, "slow", "user:domain:anna", 0.0)
        run(i + 0.5, "slow", "user:domain:anna", 0.3)
    for at in (33.9, 34.0, 34.1):
        run(at, "wait", "ip:a", "ip:b")
    t = 40.0
    for _ in range(8):
        run(t, "failed", "ip:a")
        run(t, "wait", "ip:a")
        t += 1000.0 if t > 500 else 1.0
    run(t, "wait", "ip:a")
    run(t, "slow", "ip:a", 1.0)
    run(t, "ok", "ip:a", "nothing")
    run(t, "wait", "ip:a")
    run(t, "keys")
    with mock.patch.object(ws.time, "time", clock):      # many keys: one op `failed_many` (key prefix + index, at from + index * step)
        for i in range(4100):
            clock.t = 20000.0 + i * 0.01
            th.failed("k:%d" % i)
    ops.append({"op": "failed_many", "prefix": "k:", "digits": 0, "count": 4100, "from": 20000.0, "step": 0.01})
    run(20100.0, "keys")
    for i in range(5):
        run(20100.0 + i, "failed", "ip:locked")
    run(20106.0, "keys")
    run(20106.0, "wait", "ip:locked")
    run(20106.0, "slow", "k:5", 1.0)
    run(20800.0, "failed", "ip:new")
    run(20800.0, "keys")
    return ops


def limiter():
    clock = Clock()
    lim, ops = tk.Limiter(clock), []

    def run(at, op, tid):
        clock.t = at
        if op == "locked":
            ops.append({"at": at, "op": op, "id": tid, "want": lim.locked(tid)})
        else:
            getattr(lim, op)(tid)
            ops.append({"at": at, "op": op, "id": tid})

    for i in range(59):
        run(i * 0.5, "failed", "AAAAAAAA")
    run(29.5, "locked", "AAAAAAAA")
    run(29.5, "failed", "AAAAAAAA")
    for at in (29.5, 30.0, 328.6, 329.0, 329.5, 330.0):
        run(at, "locked", "AAAAAAAA")
    for i in range(70):
        run(1000.0 + i * 2.0, "failed", "BBBBBBBB")
    run(1140.0, "locked", "BBBBBBBB")
    for i in range(30):
        run(2000.0 + i, "failed", "CCCCCCCC")
    run(2030.0, "ok", "CCCCCCCC")
    for i in range(59):
        run(2031.0 + i * 0.1, "failed", "CCCCCCCC")
    run(2040.0, "locked", "CCCCCCCC")
    for i in range(4100):      # many ids: one op `failed_many` (id = prefix + index in 7 digits, at from + index * step)
        clock.t = 3000.0 + i * 0.001
        lim.failed("x%07d" % i)
    ops.append({"op": "failed_many", "prefix": "x", "digits": 7, "count": 4100, "from": 3000.0, "step": 0.001})
    run(3100.0, "failed", "DDDDDDDD")
    run(3100.0, "locked", "DDDDDDDD")
    return ops


def owner_roles():
    clock, answers, ops = Clock(), {"now": ("role", "admin"), "asked": False}, []

    def resolver(owner, realm):
        answers["asked"] = True
        return answers["now"]

    auth = tk.TokenAuth(None, resolver, clock)
    script = [(0, "anna", "role", "admin"), (3599, "anna", "gone", None), (3600, "anna", "role", "app-manager"), (4000, "anna", "down", None),
              (7600, "anna", "down", None), (7600 + 86400, "anna", "down", None), (3600 * 2 + 86400, "anna", "down", None),
              (3600 * 3 + 86400, "anna", "down", None), (200000, "anna", "role", "viewer"), (204000, "anna", "gone", None),
              (204001, "anna", "role", "admin"), (0, "bob", "down", None), (100, "bob", "role", "admin"), (3600, "bob", "role", "admin"),
              (3700, "carl", "gone", None), (3701, "carl", "down", None), (100000, "carl", "role", "app-manager")]
    for at, owner, verdict, role in script:
        clock.t, answers["now"], answers["asked"] = float(at), (verdict, role), False
        got = auth.owner_role(owner, "domain")
        ops.append({"at": float(at), "owner": owner, "verdict": verdict, "role": role, "want": got, "asked": answers["asked"]})
    return ops


def session_life():
    cfg = types.SimpleNamespace(session_file="", idle=480 * 60, max_age=12 * 3600)
    out = []
    for realm, created, seen, now, locked in [("domain", 0.0, 0.0, 100.0, False), ("domain", 0.0, 0.0, 100.0, True), ("local", 0.0, 0.0, 100.0, True),
                                              ("local", 0.0, 1000.0, 1000.0 + 28800, False), ("local", 0.0, 1000.0, 1000.0 + 28800.5, False),
                                              ("local", 0.0, 43000.0, 43200.0, False), ("local", 0.0, 43000.0, 43200.25, False)]:
        s = ws.Sessions(cfg)
        s.items["t"] = {"user": "u", "realm": realm, "created": created, "seen": seen, "csrf": "c"}
        with mock.patch.object(ws.time, "time", lambda now=now: now):
            live = s._get("t", locked) is not None
        out.append({"realm": realm, "created": created, "seen": seen, "now": now, "locked": locked, "idle": cfg.idle, "max_age": cfg.max_age, "live": live})
    return out


def session_file():
    d = tempfile.mkdtemp()
    cfg = types.SimpleNamespace(session_file=os.path.join(d, "sessions.json"), idle=480 * 60, max_age=12 * 3600)
    s = ws.Sessions(cfg)
    s.fp_of = lambda user, fresh=False: "f" * 64
    toks = iter([b64url(b) for b in BYTES])
    with mock.patch.object(ws.secrets, "token_urlsafe", lambda n: next(toks)), mock.patch.object(ws.time, "time", lambda: 1700000000.5):
        s.create("HOME\\anna", "domain", "192.168.1.20", "Firefox", "app-manager")
        s.create("adminuser", "local", "10.0.0.2", "curl/8.0 and a long tail of text")
    with open(cfg.session_file, encoding="utf-8") as f:
        return f.read()


def token_file():
    d = tempfile.mkdtemp()
    st = tk.Store(os.path.join(d, "api-tokens.json"))
    with mock.patch.object(tk.secrets, "token_bytes", lambda n: BYTES[1]):
        st.create("ci", "HOME_mia", "domain", "app-manager", 30, None, now=1700000000.75)
    with open(st.path, encoding="utf-8") as f:
        return f.read()


def vectors():
    return {"session": sessions(), "api_token": api_tokens(), "actor": actors(), "role_need": role_needs(), "session_role": session_roles(),
            "token_denied": sorted(ws.TOKEN_DENIED), "token_change_allowed": sorted(ws.TOKEN_CHANGE_ALLOWED),
            "token_change_denied": sorted(ws.TOKEN_CHANGE_DENIED), "token_check": token_checks(), "first_run": first_runs(),
            "throttle": throttle(), "limiter": limiter(), "owner_role": owner_roles(), "session_life": session_life(),
            "session_file": session_file(), "token_file": token_file()}


def text():
    return json.dumps(vectors(), indent=1, ensure_ascii=False) + "\n"


def main(argv):
    if argv[1:] == ["write"]:
        os.makedirs(os.path.dirname(FILE), exist_ok=True)
        with open(FILE, "w", encoding="utf-8") as f:
            f.write(text())
        return 0
    if argv[1:] == ["check"]:
        with open(FILE, encoding="utf-8") as f:
            return 0 if f.read() == text() else 1
    sys.stderr.write("usage: web_signin_vectors.py check|write\n")
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv))
