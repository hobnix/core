#!/usr/bin/env python3
"""scripts/web-serve.py: sign-in rules, sessions, CSRF, throttle, theme. Real HTTP server on a free port, fake helpers."""
import contextlib
import http.client
import importlib.util
import io
import json
import os
import subprocess
import tempfile
import threading
import time
import unittest
from unittest import mock

here = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("web_serve", os.path.join(here, "..", "scripts", "web-serve.py"))
ws = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ws)
os.environ["HS_WEB_QUIET"] = "1"


class FakeAuth:
    """Domain: anna (admin) and bob (no admin), password 'pw'. Local: adminuser, password 'local pw'."""

    def __init__(self, cfg):
        self.cfg, self.locked, self.fp = cfg, False, "fp-1"

    def local_fingerprint(self, user, fresh=False):
        return self.fp

    def storage_locked(self):
        return self.locked

    def domain_password_ok(self, user, password):
        if user == "carol":
            return None          # the helper could not decide
        return user in ("anna", "bob") and password == "pw"

    def domain_is_admin(self, user):
        return user == "anna"

    def domain_role(self, user):
        return "admin" if user == "anna" else None      # bob is in no role group (tests/web-roles-test.py covers the three roles)

    def local_password_ok(self, user, password):
        return user == "adminuser" and password == "local pw"


class Base(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp()
        os.makedirs(os.path.join(self.tmp, "assets"))
        with open(os.path.join(self.tmp, "index.html"), "w") as f:
            f.write("<html>app</html>")
        with open(os.path.join(self.tmp, "assets", "a.js"), "w") as f:
            f.write("x")
        cfg = ws.Config()
        cfg.root, cfg.workgroup, cfg.realm, cfg.fail_delay = self.tmp, "HOME", "ad.home.lan", 0
        cfg.hs = "/nonexistent/hs"
        self.cfg = cfg
        self.auth = FakeAuth(cfg)
        self.app = ws.App(cfg, self.auth)
        self.srv = ws.Server(("127.0.0.1", 0), ws.make_handler(self.app))
        self.port = self.srv.server_address[1]
        threading.Thread(target=self.srv.serve_forever, daemon=True).start()

    def tearDown(self):
        self.srv.shutdown()
        self.srv.server_close()

    def req(self, method, path, body=None, headers=None, origin=True, ctype="application/json"):
        h = dict(headers or {})
        if body is not None:
            h["Content-Type"] = ctype
        if method == "POST" and origin:
            h.setdefault("Origin", "http://127.0.0.1:%d" % self.port)
        c = http.client.HTTPConnection("127.0.0.1", self.port)
        c.request(method, path, json.dumps(body) if body is not None else None, h)
        r = c.getresponse()
        data = r.read()
        out = (r.status, data, r)
        c.close()
        return out

    def login(self, realm="domain", user="anna", password="pw", **kw):
        s, d, r = self.req("POST", "/api/login", {"realm": realm, "user": user, "password": password}, **kw)
        return s, (json.loads(d) if d[:1] == b"{" else d), r

    @staticmethod
    def cookie(r):
        c = r.getheader("Set-Cookie") or ""
        return c.split(";")[0]


class Login(Base):
    def test_domain_admin_signs_in(self):
        s, d, r = self.login()
        self.assertEqual(s, 200)
        self.assertEqual(d["user"], "HOME\\anna")
        c = r.getheader("Set-Cookie")
        for part in ("HttpOnly", "SameSite=Strict", "Path=/"):
            self.assertIn(part, c)
        s2, d2, _ = self.req("GET", "/api/session", headers={"Cookie": self.cookie(r)})
        self.assertEqual(s2, 200)
        self.assertEqual(json.loads(d2)["csrf"], d["csrf"])

    def test_helper_trouble_is_a_503_and_is_not_counted_as_a_wrong_password(self):
        for _ in range(8):
            self.assertEqual(self.login(user="carol")[0], 503)
        self.assertEqual(self.login()[0], 200)       # no lock-out from the trouble

    def test_wrong_password(self):
        s, d, r = self.login(password="nope")
        self.assertEqual(s, 401)
        self.assertIsNone(r.getheader("Set-Cookie"))

    def test_domain_user_who_is_not_admin_is_refused(self):
        s, d, r = self.login(user="bob")
        self.assertEqual(s, 403)
        self.assertIn("Domain Admins", d["error"])
        self.assertIsNone(r.getheader("Set-Cookie"))

    def test_local_admin(self):
        s, d, r = self.login(realm="local", user="adminuser", password="local pw")
        self.assertEqual((s, d["user"]), (200, "adminuser"))

    def test_local_realm_only_for_the_one_account(self):
        s, _, _ = self.login(realm="local", user="anna", password="pw")
        self.assertEqual(s, 401)

    def test_locked_storage_closes_the_domain_door_and_ends_domain_sessions(self):
        _, _, r = self.login()
        ck = self.cookie(r)
        self.auth.locked = True
        s, _, _ = self.login()
        self.assertEqual(s, 409)
        self.assertEqual(self.req("GET", "/api/session", headers={"Cookie": ck})[0], 401)
        s, d, _ = self.login(realm="local", user="adminuser", password="local pw")
        self.assertEqual(s, 200)

    def test_bad_input(self):
        for bad in ({"realm": "domain", "user": "a b", "password": "x"}, {"realm": "x", "user": "anna", "password": "pw"},
                    {"realm": "domain", "user": "anna"}, {"realm": "domain", "user": "HOME\\anna", "password": "pw"}):
            self.assertEqual(self.req("POST", "/api/login", bad)[0], 400, bad)

    def test_throttle(self):
        for _ in range(5):
            self.assertEqual(self.login(password="bad")[0], 401)
        s, d, r = self.login(password="bad")
        self.assertEqual(s, 429)
        self.assertTrue(int(r.getheader("Retry-After")) >= 1)
        self.assertEqual(self.login()[0], 429)       # even the right password waits


class Csrf(Base):
    def test_login_needs_same_origin_and_json(self):
        body = {"realm": "domain", "user": "anna", "password": "pw"}
        self.assertEqual(self.req("POST", "/api/login", body, origin=False)[0], 403)
        self.assertEqual(self.req("POST", "/api/login", body, headers={"Origin": "http://evil.example"})[0], 403)
        self.assertEqual(self.req("POST", "/api/login", body, ctype="text/plain")[0], 400)

    def test_logout_needs_the_token(self):
        _, d, r = self.login()
        ck = {"Cookie": self.cookie(r)}
        self.assertEqual(self.req("POST", "/api/logout", {}, headers=ck)[0], 403)
        self.assertEqual(self.req("POST", "/api/logout", {}, headers=dict(ck, **{"X-CSRF-Token": d["csrf"]}))[0], 200)
        self.assertEqual(self.req("GET", "/api/session", headers=ck)[0], 401)

    def test_session_without_cookie(self):
        self.assertEqual(self.req("GET", "/api/session")[0], 401)


class CsrfGate(Base):
    """Issue #433: every changing request needs a session and the CSRF token, whatever its handler does. The list is every POST path of do_POST."""
    SESSION_POSTS = ["/api/plan", "/api/start", "/api/unlock", "/api/terminal", "/api/vmconsole", "/api/changes/seen", "/api/live/refresh", "/api/live/sample", "/api/events/subscribe",
                     "/api/sessions/end", "/api/sessions/end-others"]

    def test_every_changing_request_needs_session_and_token(self):
        _, d, r = self.login()
        ck = {"Cookie": self.cookie(r)}
        for path in self.SESSION_POSTS:
            self.assertEqual(self.req("POST", path, {}, headers={})[0], 401, path)                       # no session
            self.assertEqual(self.req("POST", path, {}, headers=ck)[0], 403, path)                       # no token
            self.assertEqual(self.req("POST", path, {}, headers=dict(ck, **{"X-CSRF-Token": "x"}))[0], 403, path)
            self.assertEqual(self.req("POST", path, {}, headers=dict(ck, **{"X-CSRF-Token": d["csrf"]}), origin=False)[0], 403, path)     # no Origin
            self.assertEqual(self.req("POST", path, {}, headers=dict(ck, **{"X-CSRF-Token": d["csrf"], "Origin": "http://evil.example"}))[0], 403, path)

    def test_the_token_of_another_session_is_refused(self):
        _, d1, _ = self.login()
        _, d2, r2 = self.login()
        s = self.req("POST", "/api/start", {}, headers={"Cookie": self.cookie(r2), "X-CSRF-Token": d1["csrf"]})[0]
        self.assertEqual(s, 403)

    def test_every_post_path_of_the_handler_is_in_the_list(self):
        """A new POST path must be added to SESSION_POSTS (and so is covered by the gate): the path list of do_POST is read from the source."""
        import re
        with open(os.path.join(here, "..", "scripts", "web-serve.py"), encoding="utf-8") as f:
            src = f.read()
        m = re.search(r'if path not in \(("/api/login".*?)\):\n\s+return self._json\(404', src)
        paths = set(re.findall(r'"(/api/[a-z/-]+)"', m.group(1)))
        self.assertEqual(paths - {"/api/login", "/api/logout", "/api/setup"}, set(self.SESSION_POSTS))

    def test_a_login_replaces_the_cookie_it_came_with(self):
        _, _, r = self.login()
        old = {"Cookie": self.cookie(r)}
        self.assertEqual(self.req("GET", "/api/session", headers=old)[0], 200)
        self.login(headers=old)
        self.assertEqual(self.req("GET", "/api/session", headers=old)[0], 401)

    def test_cookie_flags(self):
        _, _, r = self.login()
        c = r.getheader("Set-Cookie")
        for flag in ("HttpOnly", "SameSite=Strict", "Path=/", "Max-Age="):
            self.assertIn(flag, c)


class RunExitCodes(unittest.TestCase):
    def test_a_timeout_is_124_and_a_missing_command_127(self):
        import sys
        self.assertEqual(ws._run([sys.executable, "-c", "import time; time.sleep(5)"], timeout=0.5), (124, ""))
        self.assertEqual(ws._run(["/nonexistent/hs-no-such-command"]), (127, ""))


class ThrottleBounds(unittest.TestCase):
    def test_the_table_does_not_grow_without_a_bound(self):
        t = ws.Throttle()
        for i in range(ws.Throttle.MAX_KEYS * 3):
            t.failed("user:local:name%d" % i)
        self.assertLessEqual(len(t.fails), ws.Throttle.MAX_KEYS + 1)

    def test_a_locked_key_survives_a_flood_of_other_names(self):
        t = ws.Throttle()
        for _ in range(8):
            t.failed("ip:1.2.3.4")
        for i in range(ws.Throttle.MAX_KEYS * 2):
            t.failed("user:local:n%d" % i)
        self.assertGreater(t.wait("ip:1.2.3.4"), 0)


class ThrottleUserKey(Base):
    """#502 option C: only the address refuses; the user name key records and slows wrong answers but never blocks the right password."""

    def test_a_stranger_failing_for_anna_does_not_lock_anna_out(self):
        for _ in range(20):
            self.app.throttle.failed("user:domain:anna")
        self.assertEqual(self.login()[0], 200)
        self.assertEqual(self.login(password="nope")[0], 401)

    def test_the_address_still_refuses(self):
        for _ in range(5):
            self.assertEqual(self.login(password="bad")[0], 401)
        self.assertEqual(self.login(password="bad")[0], 429)

    def test_a_success_clears_the_user_key(self):
        for _ in range(4):
            self.app.throttle.failed("user:domain:anna")
        self.assertEqual(self.login()[0], 200)
        self.assertNotIn("user:domain:anna", self.app.throttle.fails)

    def test_wrong_answers_are_recorded_on_the_user_key(self):
        self.login(password="bad")
        self.assertEqual(len(self.app.throttle.fails["user:domain:anna"]["times"]), 1)

    def test_slow(self):
        t = ws.Throttle()
        self.assertEqual(t.slow("k", 1.0), 0)
        for n in range(1, 12):
            t.failed("k")
            if n < 3:
                self.assertEqual(t.slow("k", 1.0), 0)
        self.assertEqual(t.slow("k", 1.0), 4.0)                       # 11 failures: capped
        self.assertEqual(t.slow("k", 0), 0)                           # no delay configured, no sleeping
        u = ws.Throttle()
        for _ in range(3):
            u.failed("k")
        self.assertEqual(u.slow("k", 1.0), 1.0)
        u.failed("k")
        self.assertEqual(u.slow("k", 1.0), 2.0)


class PasswordChange(Base):
    def test_a_changed_local_password_ends_the_local_session(self):
        _, _, r = self.login(realm="local", user="adminuser", password="local pw")
        ck = {"Cookie": self.cookie(r)}
        self.assertEqual(self.req("GET", "/api/session", headers=ck)[0], 200)
        self.auth.fp = "fp-2"
        self.assertEqual(self.req("GET", "/api/session", headers=ck)[0], 401)

    def test_a_domain_session_has_no_fingerprint_and_stays(self):
        _, _, r = self.login()
        ck = {"Cookie": self.cookie(r)}
        self.auth.fp = "fp-2"
        self.assertEqual(self.req("GET", "/api/session", headers=ck)[0], 200)

    def test_an_unreadable_fingerprint_fails_open(self):
        _, _, r = self.login(realm="local", user="adminuser", password="local pw")
        self.auth.fp = ""
        self.assertEqual(self.req("GET", "/api/session", headers={"Cookie": self.cookie(r)})[0], 200)

    def test_a_session_without_fp_stays_valid(self):
        _, _, r = self.login(realm="local", user="adminuser", password="local pw")
        for s in self.app.sessions.items.values():
            s.pop("fp", None)
        self.auth.fp = "fp-2"
        self.assertEqual(self.req("GET", "/api/session", headers={"Cookie": self.cookie(r)})[0], 200)

    def test_fp_survives_a_restart(self):
        self.cfg.session_file = os.path.join(tempfile.mkdtemp(), "sessions.json")
        a = ws.Sessions(self.cfg)
        a.fp_of = self.auth.local_fingerprint
        token = a.create("adminuser", "local", "1.2.3.4", "Firefox")
        b = ws.Sessions(self.cfg)
        b.fp_of = self.auth.local_fingerprint
        self.assertIsNotNone(b.get(token, False))
        self.auth.fp = "fp-2"
        c = ws.Sessions(self.cfg)
        c.fp_of = self.auth.local_fingerprint
        self.assertIsNone(c.get(token, False))

    def test_a_sign_in_right_after_a_password_change_stores_the_new_fingerprint(self):
        sh = os.path.join(tempfile.mkdtemp(), "shadow")
        open(sh, "w").write("adminuser:$6$old:19000:0:99999:7:::\n")
        self.cfg.shadow = sh
        a = ws.Auth(self.cfg)
        sess = ws.Sessions(self.cfg)
        sess.fp_of = a.local_fingerprint
        a.local_fingerprint("adminuser")                                  # warms the 30 s cache with the old fingerprint
        open(sh, "w").write("adminuser:$6$new:19000:0:99999:7:::\n")
        token = sess.create("adminuser", "local", "1.2.3.4")
        self.assertIsNotNone(sess.get(token, False))
        with sess.lock:
            self.assertFalse(sess.fp_changed(sess.items[token]))
        open(sh, "w").write("adminuser:$6$newer:19000:0:99999:7:::\n")
        a._fp_cache.clear()
        with sess.lock:
            self.assertTrue(sess.fp_changed(sess.items[token]))           # the check _term_alive shares with get()

    def test_local_fingerprint_reads_the_password_field_and_caches(self):
        sh = os.path.join(tempfile.mkdtemp(), "shadow")
        open(sh, "w").write("root:x:1:::::\nadminuser:$6$abc:19000:0:99999:7:::\n")
        self.cfg.shadow = sh
        a = ws.Auth(self.cfg)
        fp = a.local_fingerprint("adminuser")
        self.assertEqual(len(fp), 64)
        open(sh, "w").write("adminuser:$6$changed:19000:0:99999:7:::\n")
        self.assertEqual(a.local_fingerprint("adminuser"), fp)             # cached for 30 s
        a._fp_cache.clear()
        self.assertNotEqual(a.local_fingerprint("adminuser"), fp)
        self.assertEqual(a.local_fingerprint("nobody"), "")
        self.cfg.shadow = sh + ".missing"
        self.assertEqual(ws.Auth(self.cfg).local_fingerprint("adminuser"), "")


class SessionList(Base):
    def two(self):
        _, d1, r1 = self.login(headers={"User-Agent": "Mozilla/5.0 Firefox/130.0"})
        _, d2, r2 = self.login(realm="local", user="adminuser", password="local pw", headers={"User-Agent": "curl/8"})
        return ({"Cookie": self.cookie(r1)}, d1["csrf"]), ({"Cookie": self.cookie(r2)}, d2["csrf"])

    def post(self, who, path, body):
        return self.req("POST", path, body, headers=dict(who[0], **{"X-CSRF-Token": who[1]}))

    def test_the_list_shows_both_with_current_marked_and_no_secret(self):
        a, b = self.two()
        s, d, _ = self.req("GET", "/api/sessions", headers=a[0])
        self.assertEqual(s, 200)
        rows = json.loads(d)["sessions"]
        self.assertEqual(len(rows), 2)
        self.assertEqual([r["current"] for r in rows].count(True), 1)
        cur = next(r for r in rows if r["current"])
        self.assertEqual((cur["user"], cur["ua"]), ("HOME\\anna", "Firefox"))
        self.assertTrue(all(len(r["id"]) == 16 for r in rows))
        raw = d.decode()
        for token in self.app.sessions.items:
            self.assertNotIn(token, raw)
            self.assertNotIn(ws._h(token), raw)
            self.assertNotIn(ws.csrf_for(token), raw)

    def test_the_list_needs_a_session(self):
        self.assertEqual(self.req("GET", "/api/sessions")[0], 401)

    def test_end_one_other(self):
        a, b = self.two()
        other = next(r["id"] for r in json.loads(self.req("GET", "/api/sessions", headers=a[0])[1])["sessions"] if not r["current"])
        s, d, r = self.post(a, "/api/sessions/end", {"id": other})
        self.assertEqual(s, 200)
        self.assertIsNone(r.getheader("Set-Cookie"))
        self.assertEqual(self.req("GET", "/api/session", headers=b[0])[0], 401)
        self.assertEqual(self.req("GET", "/api/session", headers=a[0])[0], 200)

    def test_end_current_clears_the_cookie(self):
        a, b = self.two()
        cur = next(r["id"] for r in json.loads(self.req("GET", "/api/sessions", headers=a[0])[1])["sessions"] if r["current"])
        s, d, r = self.post(a, "/api/sessions/end", {"id": cur})
        self.assertEqual(s, 200)
        self.assertIn("Max-Age=0", r.getheader("Set-Cookie"))
        self.assertEqual(self.req("GET", "/api/session", headers=a[0])[0], 401)
        self.assertEqual(self.req("GET", "/api/session", headers=b[0])[0], 200)

    def test_end_others(self):
        a, b = self.two()
        s, d, _ = self.post(a, "/api/sessions/end-others", {})
        self.assertEqual((s, json.loads(d)["ended"]), (200, 1))
        self.assertEqual(self.req("GET", "/api/session", headers=b[0])[0], 401)
        self.assertEqual(self.req("GET", "/api/session", headers=a[0])[0], 200)

    def test_unknown_id_is_404(self):
        a, _ = self.two()
        for bad in ({"id": "0" * 16}, {"id": "nothex"}, {}):
            self.assertEqual(self.post(a, "/api/sessions/end", bad)[0], 404, bad)

    def test_an_old_session_file_without_ua_and_fp_loads(self):
        path = os.path.join(tempfile.mkdtemp(), "sessions.json")
        now = __import__("time").time()
        h = ws._h("tok")
        json.dump({h: {"user": "adminuser", "realm": "local", "created": now, "seen": now}}, open(path, "w"))
        self.cfg.session_file = path
        a = ws.Sessions(self.cfg)
        a.fp_of = self.auth.local_fingerprint
        rows = a.listing("")
        self.assertEqual((len(rows), rows[0]["ua"], rows[0]["id"]), (1, "", h[:16]))
        self.assertIsNotNone(a.get("tok", False))
        self.assertEqual(a.end(h[:16]), 1)
        self.assertEqual(a.end(h[:16]), 0)


class ReaderMode(Base):
    """#1430 step 3 (ADR 0037 rule 13): while hobnixd serves the sign-in it writes sessions.json; Python only reads it."""

    def file(self, rows):
        now = time.time()
        with open(self.cfg.session_file, "w", encoding="utf-8") as f:
            json.dump({ws._h(t): {"user": "adminuser", "realm": "local", "role": role, "created": now, "seen": now} for t, role in rows}, f)

    def reader(self, rows):
        self.cfg.session_file = os.path.join(tempfile.mkdtemp(), "sessions.json")
        self.file(rows)
        self.cfg.sessions_readonly = True
        return ws.Sessions(self.cfg)

    def set_routes(self, d, value):
        # the real writer of a runtime setting (scripts/lib/setting.sh, behind `hs config set`); the value goes as an argument, not in the script
        lib = os.path.join(here, "..", "scripts", "lib", "setting.sh")
        subprocess.run(["bash", "-c", 'source "$1" && setting_set webRustRoutes "$2"', "set", lib, value],
                       env=dict(os.environ, HS_SETTINGS_DIR=d), check=True)

    def test_the_setting_turns_it_on(self):
        # the format of #1429: group names joined by commas, no spaces
        d = tempfile.mkdtemp()
        with mock.patch.dict(os.environ, {"HS_SETTINGS_DIR": d}):
            for value, on in (("skeleton,signin", True), ("signin", True), ("skeleton", False), ("skeleton,signins", False), ("", False)):
                self.set_routes(d, value)
                self.assertEqual(ws.Config().sessions_readonly, on, value)

    def test_the_file_is_never_written(self):
        s = self.reader([("tok", "admin")])
        def state():
            with open(self.cfg.session_file, "rb") as f:
                return os.stat(self.cfg.session_file).st_mtime_ns, f.read()
        before = state()
        for _ in range(100):
            self.assertIsNotNone(s.get("tok", False))
            s.listing("tok")
        s.end_others("tok")
        s.drop("nope")
        self.assertEqual(state(), before)

    def test_a_row_gone_from_the_file_ends_the_session_and_a_new_row_is_taken(self):
        s = self.reader([("tok", "admin")])
        self.assertIsNotNone(s.get("tok", False))
        self.assertIsNone(s.get("new", False))
        self.file([("new", "app-manager")])
        self.assertIsNone(s.get("tok", False))
        self.assertEqual(s.get("new", False)["role"], "app-manager")
        self.assertEqual([r["user"] for r in s.listing("new")], ["adminuser"])

    def test_the_role_comes_from_the_file(self):
        s = self.reader([("tok", "admin")])
        self.assertEqual(s.get("tok", False)["role"], "admin")
        self.file([("tok", "viewer"), ("other", "viewer")])
        self.assertEqual(s.get("tok", False)["role"], "viewer")

    def test_normal_mode_still_writes(self):
        self.cfg.session_file = os.path.join(tempfile.mkdtemp(), "sessions.json")
        self.cfg.sessions_readonly = False
        token = ws.Sessions(self.cfg).create("adminuser", "local", "1.2.3.4")
        with open(self.cfg.session_file, encoding="utf-8") as f:
            self.assertIn(ws._h(token), json.load(f))


class Pages(Base):
    def test_hello_needs_no_login(self):
        s, d, _ = self.req("GET", "/api/hello")
        d = json.loads(d)
        self.assertEqual(s, 200)
        self.assertTrue(d["domain"]["available"])
        self.assertEqual(d["local_user"], "adminuser")
        self.auth.locked = True
        d = json.loads(self.req("GET", "/api/hello")[1])
        self.assertTrue(d["locked"])
        self.assertFalse(d["domain"]["available"])

    def test_index_carries_what_the_sign_in_page_needs(self):
        with open(os.path.join(self.tmp, "index.html"), "w") as f:
            f.write('<head><meta name="hs-hello" content="" /></head>')
        body = self.req("GET", "/")[1].decode()
        self.assertNotIn('content=""', body)
        import html as h
        raw = body.split('content="', 1)[1].split('"', 1)[0]
        d = json.loads(h.unescape(raw))
        self.assertEqual((d["domain"]["workgroup"], d["domain"]["available"], d["local_user"], d["locked"]), ("HOME", True, "adminuser", False))
        self.assertNotIn("facts", d)

    def test_no_domain_configured(self):
        self.cfg.workgroup = ""
        self.assertIsNone(json.loads(self.req("GET", "/api/hello")[1])["domain"])
        self.assertEqual(self.login()[0], 409)

    def test_static_and_fallback(self):
        self.assertEqual(self.req("GET", "/")[1], b"<html>app</html>")
        self.assertEqual(self.req("GET", "/disks/bulk")[1], b"<html>app</html>")
        self.assertEqual(self.req("GET", "/assets/a.js")[0], 200)
        self.assertEqual(self.req("GET", "/assets/missing.js")[0], 404)
        self.assertEqual(self.req("GET", "/nothing.png")[0], 404)
        for evil in ("/../../etc/passwd", "/%2e%2e/%2e%2e/etc/passwd", "/..%2f..%2fetc%2fpasswd"):
            s, d, _ = self.req("GET", evil)
            self.assertNotIn(b"root:", d)

    def test_security_headers(self):
        _, _, r = self.req("GET", "/")
        self.assertIn("frame-ancestors 'none'", r.getheader("Content-Security-Policy"))
        self.assertEqual(r.getheader("X-Content-Type-Options"), "nosniff")

    def test_unknown_api_and_methods(self):
        self.assertEqual(self.req("GET", "/api/nothing")[0], 404)
        self.assertEqual(self.req("POST", "/api/session", {})[0], 404)


TAB, NL = chr(9), chr(10)
PLAN_WITH_COMMITS = NL.join(["status" + TAB + "ok", "heading" + TAB + "update", "section" + TAB + "New changes", "text" + TAB + "abc123 fix something",
                             "step" + TAB + "build", "command" + TAB + "x", "long" + TAB + "yes"]) + NL


# reads and change areas whose script/registry rows are still to be written (each is removed from here when its row exists)
PENDING_READS = set()
PENDING_CHANGES = set()


class Reads(Base):
    def setUp(self):
        super().setUp()
        self.calls = []
        self.answer = (0, "a\tb\nc\td\n")
        self.real_run = ws._run

        def fake(cmd, stdin=None, timeout=10):
            self.calls.append(cmd)
            return self.answer
        ws._run = fake
        _, d, r = self.login()
        self.ck = {"Cookie": self.cookie(r)}
        self.calls.clear()

    def tearDown(self):
        ws._run = self.real_run
        super().tearDown()

    def get(self, path):
        s, d, _ = self.req("GET", path, headers=self.ck)
        return s, json.loads(d)

    def test_needs_a_session(self):
        self.assertEqual(self.req("GET", "/api/sys/ct/list")[0], 401)
        self.assertEqual(self.calls, [])

    def test_rows_and_argv(self):
        s, d = self.get("/api/sys/ct/list")
        self.assertEqual((s, d["rows"]), (200, [["a", "b"], ["c", "d"]]))
        self.assertEqual(self.calls[-1], ["/nonexistent/hs", "sys", "ct", "list"])

    def test_json_and_text_kinds(self):
        self.answer = (0, '{"host": "x"}')
        self.assertEqual(self.get("/api/sys/deck")[1], {"host": "x"})
        self.answer = (0, "line one\nline two\n")
        self.assertEqual(self.get("/api/sys/system/config")[1]["text"], "line one\nline two\n")
        ws.READS[("deck",)]["ttl"] = 0
        self.answer = (0, "not json")
        self.assertEqual(self.get("/api/sys/deck")[0], 502)
        ws.READS[("deck",)]["ttl"] = 8

    def test_answers_are_cached_per_question(self):
        self.get("/api/sys/ct/list")
        self.get("/api/sys/ct/list")
        self.get("/api/sys/ct/bindings/docker")
        self.get("/api/sys/ct/bindings/docker")
        self.assertEqual(len(self.calls), 2)

    def test_only_the_allowlist(self):
        for bad in ("/api/sys/ct/plan/docker/stop", "/api/sys/ct/start/docker/stop", "/api/sys/jobs/stop/hs-x", "/api/sys/state/forget/abc",
                    "/api/sys/registry", "/api/sys/ct", "/api/sys/ct/list/extra", "/api/sys/ct/bindings", "/api/sys/ct/bindings/a/b",
                    "/api/sys/ct/bindings/..", "/api/sys/ct/bindings/a;ls", "/api/sys/ct/bindings/-rf", "/api/sys/ct/bindings/a%0A", "/api/sys/"):
            self.assertEqual(self.get(bad)[0], 404, bad)
        self.assertEqual(self.calls, [])

    def test_query_options_are_checked_and_become_flags(self):
        self.answer = (0, "")
        self.assertEqual(self.get("/api/sys/logs/show?level=err&lines=50&unit=incus")[0], 200)
        self.assertEqual(self.calls[-1][2:], ["logs", "show", "--level", "err", "--lines", "50", "--unit", "incus"])
        self.assertEqual(self.get("/api/sys/logs/show?level=bad")[0], 404)
        self.assertEqual(self.get("/api/sys/logs/show?lines=1;ls")[0], 404)
        self.get("/api/sys/state/events?n=20")
        self.assertEqual(self.calls[-1][2:], ["state", "events", "20"])
        self.get("/api/sys/ct/list?evil=1")      # unknown parameters are ignored, never passed on
        self.assertEqual(self.calls[-1][2:], ["ct", "list"])

    def test_group_names_with_spaces_and_positional_options(self):
        self.get("/api/sys/users/group-access/Domain%20Admins")
        self.assertEqual(self.calls[-1][2:], ["users", "group-access", "Domain Admins"])
        self.assertEqual(self.get("/api/sys/users/group-access/a%2Fb")[0], 404)
        self.get("/api/sys/pool/info?pool=bulk")
        self.assertEqual(self.calls[-1][2:], ["pool", "info", "bulk"])
        self.get("/api/sys/backup/snapshots?tag=ct:docker")
        self.assertEqual(self.calls[-1][2:], ["backup", "snapshots", "ct:docker"])
        self.assertEqual(self.get("/api/sys/backup/snapshots?tag=--x")[0], 404)

    def test_a_failing_read_is_a_502_and_not_cached(self):
        self.answer = (1, "")
        self.assertEqual(self.get("/api/sys/ct/list")[0], 502)
        self.answer = (0, "x\n")
        self.assertEqual(self.get("/api/sys/ct/list")[0], 200)

    def test_every_entry_is_a_registry_row_and_none_changes_anything(self):
        reg = os.path.join(here, "..", "scripts", "lib", "registry.tsv")
        rows = set()
        with open(reg, encoding="utf-8") as f:
            for line in f:
                c = line.rstrip("\n").split("\t")
                if c[0] == "sys":
                    rows.add(tuple("<x>" if w.startswith("<") else w for w in c[1].split()[1:]))
        changing = {"plan", "start", "stop", "forget", "test", "collect", "delete", "purge", "measure", "unlock", "scheduled",
                    "mount-all", "event", "history-record", "alarm", "boot", "stdin", "started", "stopping"}
        for words, spec in ws.READS.items():
            if words in PENDING_READS:
                continue
            self.assertFalse((changing - ({"event"} if "list" in words else set())) & set(words), words)
            key = words + tuple("<x>" for _ in spec.get("args", []))
            self.assertIn(key, rows, "%s is not a registry row" % (words,))


class Changes(Base):
    PLAN = ("status\tok\nheading\trun Health check now\nstep\tstart hs-health-check.service at once\nnote\tThe unit follows its own conditions.\n"
            "command\tsystemctl start --no-block hs-health-check.service\nlong\tyes\n")

    def setUp(self):
        super().setUp()
        self.calls = []
        self.answer = (0, self.PLAN)
        self.real_run = ws._run

        def fake(cmd, stdin=None, timeout=10):
            self.calls.append(cmd)
            return self.answer
        ws._run = fake
        _, d, r = self.login()
        self.ck = {"Cookie": self.cookie(r), "X-CSRF-Token": d["csrf"]}
        self.calls.clear()

    def tearDown(self):
        ws._run = self.real_run
        super().tearDown()

    def post(self, path, body, headers=None):
        s, d, _ = self.req("POST", path, body, headers=self.ck if headers is None else headers)
        return s, json.loads(d)

    RUN = {"area": "jobs", "args": ["run", "hs-health-check.service"]}

    def test_plan_is_parsed(self):
        s, d = self.post("/api/plan", self.RUN)
        self.assertEqual(s, 200)
        self.assertEqual((d["status"], d["heading"], d["long"], d["exit"]), ("ok", "run Health check now", True, 0))
        self.assertEqual(d["steps"], [["step", "start hs-health-check.service at once"], ["note", "The unit follows its own conditions."]])
        self.assertEqual(self.calls[-1], ["/nonexistent/hs", "sys", "jobs", "plan", "run", "hs-health-check.service"])

    def test_a_refusal_keeps_its_reason(self):
        self.answer = (1, "status\trefused\nreason\tHealth check is running already.\n")
        d = self.post("/api/plan", self.RUN)[1]
        self.assertEqual((d["status"], d["reason"], d["exit"]), ("refused", "Health check is running already.", 1))
        self.answer = (127, "")
        self.assertIn("exit 127", self.post("/api/plan", self.RUN)[1]["reason"])

    def test_a_timeout_says_so(self):
        # the web server stopped waiting (subprocess timeout): never "exit 127", and the reason says a start may still be running
        self.answer = (124, "")
        d = self.post("/api/start", self.RUN)[1]
        self.assertEqual((d["status"], d["exit"]), ("refused", 124))
        self.assertIn("stopped waiting after 60 s", d["reason"])
        self.assertNotIn("exit", d["reason"])
        self.assertEqual(d["code"], "run.timeout")

    def test_the_run_layer_names_a_run_without_status(self):
        # ADR 0028: no status line -> a run.* code; a script's own code and a plain refusal are left alone
        for rc, code in ((127, "run.not-found"), (137, "run.killed"), (-9, "run.killed"), (2, "run.no-status")):
            self.answer = (rc, "")
            self.assertEqual(self.post("/api/plan", self.RUN)[1]["code"], code)
        self.answer = (1, "status\trefused\nreason\tThe vault is closed.\nfix\ths vault open\ncode\tvault.locked\n")
        d = self.post("/api/plan", self.RUN)[1]
        self.assertEqual((d["code"], d["fixes"]), ("vault.locked", ["hs vault open"]))
        self.answer = (1, "status\trefused\nreason\tNo.\n")
        self.assertNotIn("code", self.post("/api/plan", self.RUN)[1])

    def test_danger_plan_and_start_with_confirm(self):
        self.answer = (0, "status\tok\nheading\tstop Parity sync\nstep\tstop it\ndanger\tHalf way is bad.\ncommand\tsystemctl stop x\nconfirm_name\tstop\nlong\tno\n")
        d = self.post("/api/plan", {"area": "jobs", "args": ["stop", "hs-bulk-sync.service"]})[1]
        self.assertEqual((d["confirm_name"], d["steps"][-1][0]), ("stop", "danger"))
        self.answer = (0, "status\tstarted\nunit\ths-bulk-sync.service\n")
        d = self.post("/api/start", {"area": "jobs", "args": ["stop", "hs-bulk-sync.service"], "confirm": "stop"})[1]
        self.assertEqual((d["status"], d["unit"]), ("started", "hs-bulk-sync.service"))
        self.assertEqual(self.calls[-1][2:], ["jobs", "start", "stop", "hs-bulk-sync.service", "--confirm", "stop"])

    def test_session_and_csrf_are_required(self):
        self.assertEqual(self.post("/api/start", self.RUN, headers={})[0], 401)
        self.assertEqual(self.post("/api/start", self.RUN, headers={"Cookie": self.ck["Cookie"]})[0], 403)
        self.assertEqual(self.post("/api/start", self.RUN, headers={"Cookie": self.ck["Cookie"], "X-CSRF-Token": "x"})[0], 403)
        self.assertEqual(self.calls, [])

    def test_only_the_allowlist(self):
        bad = [{"area": "jobs", "args": ["delete", "hs-x"]},
               {"area": "jobs", "args": ["run", "sshd.service"]}, {"area": "jobs", "args": ["run", "hs-x;ls"]},
               {"area": "jobs", "args": ["run"]}, {"area": "jobs", "args": ["run", "hs-x", "extra"]},
               {"area": "jobs", "args": "run"}, {"area": "jobs", "args": ["run", 5]}, {"args": ["run", "hs-x"]},
               {"area": "jobs", "args": ["run", "hs-x"], "confirm": "a;b"}, {"area": "jobs", "args": ["run", "hs-x\n"]}]
        for b in bad:
            self.assertEqual(self.post("/api/start", b)[0], 400, b)
            self.assertEqual(self.post("/api/plan", b)[0], 400, b)
        self.assertEqual(self.calls, [])

    def test_instance_actions(self):
        ok = [["docker", "restart"], ["docker", "snapshot"], ["docker", "snapshot", "--label", "before-update"], ["dc1", "stop"]]
        for args in ok:
            self.assertEqual(self.post("/api/plan", {"area": "ct", "args": args})[0], 200, args)
            self.assertEqual(self.calls[-1][2:], ["ct", "plan"] + args)
        n = len(self.calls)
        bad = [["docker", "restore"], ["docker", "set", "--ram", "1"], ["Docker", "stop"], ["docker", "stop", "--force"],
               ["docker", "snapshot", "--label", "a b"], ["docker", "snapshot", "--name", "x"], ["../x", "stop"], ["docker"]]
        for args in bad:
            self.assertEqual(self.post("/api/start", {"area": "ct", "args": args})[0], 400, args)
        self.assertEqual(len(self.calls), n)

    def test_section_and_text_lines_of_a_plan_are_kept(self):
        self.answer = (0, PLAN_WITH_COMMITS)
        d = self.post("/api/plan", {"area": "system", "args": ["update"]})[1]
        self.assertEqual(d["steps"], [["section", "New changes"], ["text", "abc123 fix something"], ["step", "build"]])

    def test_more_change_areas(self):
        ok = [("backup", ["now"]), ("backup", ["init", "--disk", "ata-WDC_WD40EFRX_WD-1234"]), ("config", ["sync"]), ("config", ["migrate"]),
              ("admin", ["test-push"]), ("admin", ["fans-clean", "--seconds", "12"]),
              ("recipes", ["qbittorrent", "run", "--set", "VPN_TYPE=wireguard", "--set", "WG_ADDR=10.2.0.2/32"]), ("backup", ["drill", "--count", "5"]), ("backup", ["browse", "--to", "on"]),
              ("backup", ["toggle", "--name", "media", "--kind", "shares", "--to", "off"]),
              ("shares", ["media", "snapshot"]), ("shares", ["media", "backup", "--to", "on"]), ("shares", ["media", "rollback", "--snapshot", "auto-2026-10-11"]),
              ("users", ["anna", "lock"]), ("system", ["sync"]), ("system", ["scrub", "--pool", "fast"]), ("system", ["update"]),
              ("ct", ["docker", "update"]), ("ct", ["docker", "restore", "--snapshot", "snap1"]),
              ("config", ["set", "webAccent", "#4fb286"]), ("config", ["set", "language", "de"]),
              ("config", ["apply", "--set", "backupNewShares=true", "--set", "syncEveryHours=6"]),
              ("config", ["apply", "--set", "webTerminal=true"]),
              ("config", ["apply", "--set", "dhcpRange=[100, 150]"])]
        for area, args in ok:
            self.assertEqual(self.post("/api/plan", {"area": area, "args": args})[0], 200, (area, args))
        n = len(self.calls)
        bad = [("backup", ["init", "--disk", "a/b"]), ("backup", ["init", "--bogus", "x"]), ("backup", ["offsite-set", "--repo", "sftp:x"]), ("backup", ["browse", "--to", "maybe"]),
               ("shares", ["media", "perm", "--set", "x=full"]), ("shares", ["Media", "snapshot"]),
               ("system", ["sync", "--pool", "a;b"]),
               ("config", ["set", "sshKeys", "x"]), ("config", ["set", "hostName", "x"]), ("config", ["set", "language", "a;b"]),
               ("config", ["set", "language", "x" * 100]),
               ("config", ["apply", "--set", "hostName=x"]), ("config", ["apply"]),("pool", ["bulk", "remove"])]
        for area, args in bad:
            self.assertEqual(self.post("/api/start", {"area": area, "args": args})[0], 400, (area, args))
        self.assertEqual(len(self.calls), n)

    def test_tail_is_a_read_that_is_not_cached(self):
        self.answer = (0, "state\trunning\nline\thello\nnext\t1\n")
        for _ in range(2):
            s, d, _ = self.req("GET", "/api/sys/jobs/tail/hs-health-check.service?from=0", headers=self.ck)
            self.assertEqual(json.loads(d)["rows"][0], ["state", "running"])
        self.assertEqual(len(self.calls), 2)
        self.assertEqual(self.calls[-1][2:], ["jobs", "tail", "hs-health-check.service", "0"])
        self.assertEqual(self.req("GET", "/api/sys/jobs/tail/sshd?from=0", headers=self.ck)[0], 404)

    def stream(self, path, headers=None):
        c = http.client.HTTPConnection("127.0.0.1", self.port, timeout=10)
        c.request("GET", path, headers=self.ck if headers is None else headers)
        r = c.getresponse()
        body = r.read().decode()
        c.close()
        return r.status, r, body

    def test_stream_pushes_the_journal_and_ends_with_the_unit(self):
        self.cfg.stream_every = 0.01
        seq = [(0, "state\trunning\nnext\t0\n"),
               (0, "state\trunning\nline\tone\nnext\t1\n"),
               (0, "state\trunning\nnext\t1\n"),
               (0, "state\trunning\nline\ttwo\nnext\t2\n"),
               (0, "state\tok\nexit\t0\nnext\t2\n")]
        calls = []

        def fake(cmd, stdin=None, timeout=10):
            calls.append(cmd)
            return seq[min(len(calls) - 1, len(seq) - 1)]
        ws._run = fake
        s, r, body = self.stream("/api/sys/jobs/stream/hs-health-check.service?from=0")
        self.assertEqual(s, 200)
        self.assertEqual(r.getheader("Content-Type"), "text/event-stream")
        self.assertIsNone(r.getheader("Content-Length"))
        self.assertEqual(r.getheader("Cache-Control"), "no-store")
        events = [json.loads(line[6:]) for line in body.splitlines() if line.startswith("data: ") and line != "data: {}"]
        lines = [row[1] for e in events for row in e["rows"] if row[0] == "line"]
        self.assertEqual(lines, ["one", "two"])
        self.assertEqual(events[-1]["rows"][0], ["state", "ok"])
        self.assertTrue(body.rstrip().endswith("event: end\ndata: {}"))
        # each look resumes where the last one stopped (the `next` row), and only the tail read is run
        self.assertEqual([c[2:] for c in calls], [["jobs", "tail", "hs-health-check.service", n] for n in ("0", "0", "1", "1", "2")])
        self.assertEqual(self.app.streams, 0)

    def test_stream_gives_up_on_a_unit_that_does_not_exist(self):
        self.cfg.stream_every = 0.01
        self.answer = (0, "state\tunknown\nnext\t0\n")
        s, r, body = self.stream("/api/sys/jobs/stream/hs-nothing.service")
        self.assertEqual(s, 200)
        self.assertTrue(body.rstrip().endswith("event: end\ndata: {}"))
        self.assertEqual(len(self.calls), 4)

    def test_stream_rules(self):
        self.assertEqual(self.stream("/api/sys/jobs/stream/hs-x.service", headers={})[0], 401)
        for bad in ("/api/sys/jobs/stream/sshd", "/api/sys/jobs/stream/hs-x.service?from=-1", "/api/sys/jobs/stream/hs-x.service?from=a",
                    "/api/sys/jobs/stream/hs-x%2F..", "/api/sys/jobs/stream/"):
            self.assertEqual(self.stream(bad)[0], 404, bad)
        self.assertEqual(self.calls, [])
        self.app.streams = self.cfg.stream_max
        s, r, body = self.stream("/api/sys/jobs/stream/hs-x.service")
        self.assertEqual(s, 503)
        self.app.streams = 0

    def test_stream_ends_when_the_session_does(self):
        self.cfg.stream_every = 0.01
        self.answer = (0, "state\trunning\nnext\t0\n")
        n = []

        def fake(cmd, stdin=None, timeout=10):
            n.append(1)
            if len(n) == 3:
                self.app.sessions.drop(self.ck["Cookie"].split("=", 1)[1])
            return self.answer
        ws._run = fake
        s, r, body = self.stream("/api/sys/jobs/stream/hs-x.service")
        self.assertEqual(s, 200)
        self.assertEqual(len(n), 3)
        self.assertTrue(body.rstrip().endswith("event: end\ndata: {}"))

    def test_updates_is_a_plain_read(self):
        self.answer = (0, "behind\t3\nahead\t0\nupstream\torigin/main\nfetched\t1\n")
        s, d, _ = self.req("GET", "/api/sys/system/updates", headers=self.ck)
        self.assertEqual(s, 200)
        self.assertEqual(json.loads(d)["rows"][0], ["behind", "3"])
        self.assertEqual(self.calls[-1][2:], ["system", "updates"])

    def test_every_change_is_a_registry_pair(self):
        reg = os.path.join(here, "..", "scripts", "lib", "registry.tsv")
        with open(reg, encoding="utf-8") as f:
            paths = [line.split("\t")[1] for line in f if line.startswith("sys\t")]
        for area in ws.CHANGES:
            if area in PENDING_CHANGES:
                continue
            for verb in ("plan", "start"):
                self.assertTrue(any(p.startswith("sys %s %s " % (area.replace("/", " "), verb)) for p in paths), (area, verb))


class PairDoor(Base):
    """POST /api/remote/claim and /api/remote/push (docs/PLAN-remote-shares.md): no session, a source check, one refusal shape, nothing logged.
    The throttle (5 failures per source per minute, 20 in 10 minutes burn every code) is the store in rust/hobnix-core/src/pair/store.rs, tested in
    tests/remote-pair.sh and in cargo; here only what the door in front of it decides."""
    BODY = {"v": 1, "id": "ab" * 16, "nonce": "AAAA", "box": "BBBB"}

    def setUp(self):
        super().setUp()
        self.calls = []
        self.answer = (0, json.dumps({"v": 1, "nonce": "N", "box": "B"}))
        self.real_run = ws._run

        def fake(cmd, stdin=None, timeout=10):
            self.calls.append((cmd, stdin))
            return self.answer
        ws._run = fake
        self.handler = ws.make_handler(self.app)

    def tearDown(self):
        ws._run = self.real_run
        super().tearDown()

    def door(self, path="/api/remote/claim", body=None):
        c = http.client.HTTPConnection("127.0.0.1", self.port)
        raw = json.dumps(self.BODY if body is None else body).encode()
        c.request("POST", path, raw, {"Content-Type": "application/json"})      # no Origin, no cookie: a server, not a browser
        r = c.getresponse()
        data = r.read()
        c.close()
        return r.status, json.loads(data), r

    def from_peer(self, peer, path="/api/remote/claim", xff=None, raw=b"{}"):
        """The door as a request from `peer` would reach it (the test socket is loopback only): the real handler methods on a bare instance."""
        h = self.handler.__new__(self.handler)
        h.client_address = (peer, 40000)
        h.headers = http.client.HTTPMessage()
        if xff:
            h.headers["X-Forwarded-For"] = xff
        seen = []
        h._json = lambda code, obj, extra=(): seen.append((code, obj))
        h._pair_door(path, raw)
        return seen[0]

    def test_no_session_no_origin_and_the_body_goes_to_hs_on_stdin(self):
        for path, word in (("/api/remote/claim", "claim"), ("/api/remote/push", "accept")):
            self.calls.clear()
            s, d, r = self.door(path)
            self.assertEqual((s, d["v"]), (200, 1))
            cmd, stdin = self.calls[0]
            self.assertEqual(cmd, ["/nonexistent/hs", "sys", "remote", word, "--source", "127.0.0.1"])
            self.assertEqual(json.loads(stdin), self.BODY)        # as it came: it is the associated data of the box
            self.assertNotIn(self.BODY["id"], " ".join(cmd))      # never in argv
            self.assertEqual(r.getheader("Cache-Control"), "no-store")

    def test_the_source_check_takes_the_home_network_and_the_tailnet(self):
        ok = ("127.0.0.1", "::1", "10.1.2.3", "172.16.0.1", "172.31.255.255", "192.168.1.5", "169.254.1.1", "fe80::1", "fd12::1", "fc00::1",
              "100.64.0.1", "100.127.255.255", "fd7a:115c:a1e0::1", "::ffff:192.168.1.5", "fe80::1%eth0")
        no = ("8.8.8.8", "172.32.0.1", "172.15.255.255", "100.128.0.1", "100.63.255.255", "192.169.0.1", "2001::1", "2001:db8::1", "64:ff9b:1::1",
              "::ffff:8.8.8.8", "garbage", "")
        for ip in ok:
            self.assertTrue(self.handler._claim_source_ok(None, ip), ip)
        for ip in no:
            self.assertFalse(self.handler._claim_source_ok(None, ip), ip)

    def test_a_public_source_gets_the_refusal_and_hs_is_never_asked(self):
        for path in ("/api/remote/claim", "/api/remote/push"):
            self.assertEqual(self.from_peer("203.0.113.9", path), (404, {"v": 1, "error": "code.unknown"}))
            self.assertEqual(self.from_peer("2001:db8::7", path), (404, {"v": 1, "error": "code.unknown"}))
        self.assertEqual(self.calls, [])

    def test_a_spoofed_forwarded_for_does_not_help_a_peer_that_is_not_the_proxy(self):
        self.cfg.trust_proxy = True
        self.assertEqual(self.from_peer("203.0.113.9", xff="10.0.0.5"), (404, {"v": 1, "error": "code.unknown"}))
        self.assertEqual(self.from_peer("198.51.100.4", xff="127.0.0.1, 192.168.1.2"), (404, {"v": 1, "error": "code.unknown"}))
        self.assertEqual(self.calls, [])
        # behind our own proxy (loopback peer) the LAST entry counts: the one the proxy added, not what the client wrote in front of it
        self.assertEqual(self.from_peer("127.0.0.1", xff="10.0.0.5, 8.8.8.8")[0], 404)
        self.assertEqual(self.from_peer("127.0.0.1", xff="8.8.8.8, 10.0.0.5")[0], 200)
        self.assertEqual(self.calls[-1][0][-1], "10.0.0.5")
        # without trust_proxy the header is ignored even from loopback
        self.cfg.trust_proxy = False
        self.calls.clear()
        self.assertEqual(self.from_peer("127.0.0.1", xff="8.8.8.8")[0], 200)
        self.assertEqual(self.calls[-1][0][-1], "127.0.0.1")

    def test_on_the_legacy_socket_the_forwarder_names_the_source_and_no_name_fails_closed(self):
        """#1429: behind hobnix-web the peer is ("legacy-socket", 0); the last X-Forwarded-For entry is the client, none gives "-" (refused)."""
        self.cfg.legacy_socket = "/run/hs-web-legacy/legacy.sock"
        self.assertEqual(self.from_peer("legacy-socket"), (404, {"v": 1, "error": "code.unknown"}))
        self.assertEqual(self.from_peer("legacy-socket", xff="not an address"), (404, {"v": 1, "error": "code.unknown"}))
        self.assertEqual(self.from_peer("legacy-socket", xff="8.8.8.8"), (404, {"v": 1, "error": "code.unknown"}))
        self.assertEqual(self.calls, [])
        self.assertEqual(self.from_peer("legacy-socket", xff="8.8.8.8, 192.168.1.2")[0], 200)
        self.assertEqual(self.calls[-1][0][-1], "192.168.1.2")

    def test_one_refusal_shape_whatever_hs_said(self):
        shapes = (((1, '{"v":1,"error":"code.unknown"}'), 404, "code.unknown"),
                  ((1, '{"v":1,"error":"code.rate"}'), 429, "code.rate"),
                  ((1, '{"v":1,"error":"code.unavailable"}'), 503, "code.unavailable"),
                  ((1, '{"v":1,"error":"something else","detail":"the share media of beta"}'), 503, "code.unavailable"),
                  ((1, "not json"), 503, "code.unavailable"),
                  ((127, ""), 503, "code.unavailable"),
                  ((124, ""), 503, "code.unavailable"))
        for answer, status, name in shapes:
            self.answer = answer
            s, d, _ = self.door()
            self.assertEqual((s, d), (status, {"v": 1, "error": name}), answer)      # nothing else in the answer: no hint what was wrong

    def test_a_body_that_is_too_big_is_refused_before_hs_runs(self):
        s, d, _ = self.door(body={"v": 1, "box": "x" * 5000})
        self.assertEqual((s, d), (404, {"v": 1, "error": "code.unknown"}))
        self.assertEqual(self.calls, [])

    def test_nothing_about_a_pairing_request_is_logged(self):
        out, err = io.StringIO(), io.StringIO()
        quiet = os.environ.pop("HS_WEB_QUIET", None)
        try:
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                self.door()
                self.answer = (1, '{"v":1,"error":"code.rate"}')
                self.door("/api/remote/push")
                self.from_peer("203.0.113.9")
        finally:
            if quiet is not None:
                os.environ["HS_WEB_QUIET"] = quiet
        log = out.getvalue() + err.getvalue()
        for secret in (self.BODY["id"], self.BODY["box"], self.BODY["nonce"]):
            self.assertNotIn(secret, log)

    def test_other_paths_and_methods_stay_closed(self):
        self.assertEqual(self.req("POST", "/api/remote/claim2", {}, origin=False)[0], 404)
        self.assertEqual(self.req("GET", "/api/remote/claim")[0], 404)
        self.assertEqual(self.calls, [])


class PairStart(Base):
    """The start answers of the pairing words: code and address come back once, never cached, never logged, never an argument or a job."""
    CODE = "ABCD-EFGH-JKLM-NPQR"
    ANSWER = "status\tok\nheading\tmake a code\nsecret\tcode\t%s\nsecret\taddress\talpha.local:8480\nsecret\texpires_in\t600\n" % CODE

    def setUp(self):
        super().setUp()
        self.calls = []
        self.answer = (0, self.ANSWER)
        self.real_run = ws._run

        def fake(cmd, stdin=None, timeout=10):
            self.calls.append((cmd, stdin))
            return self.answer
        ws._run = fake
        _, d, r = self.login()
        self.ck = {"Cookie": self.cookie(r), "X-CSRF-Token": d["csrf"]}
        self.calls.clear()

    def tearDown(self):
        ws._run = self.real_run
        super().tearDown()

    def start(self, body):
        out, err = io.StringIO(), io.StringIO()
        quiet = os.environ.pop("HS_WEB_QUIET", None)
        try:
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                s, d, r = self.req("POST", "/api/start", body, headers=self.ck)
        finally:
            if quiet is not None:
                os.environ["HS_WEB_QUIET"] = quiet
        return s, json.loads(d), r, out.getvalue() + err.getvalue()

    def test_the_start_answer_carries_the_code_once_and_is_not_stored(self):
        s, d, r, log = self.start({"area": "peers", "args": ["code", "media", "--minutes", "10"]})
        self.assertEqual(s, 200)
        self.assertEqual(r.getheader("Cache-Control"), "no-store")
        self.assertEqual(d["secret"], {"code": self.CODE, "address": "alpha.local:8480", "expires_in": "600"})
        self.assertNotIn("job", d)
        self.assertIn("web change: HOME\\anna: peers code media --minutes 10", log)      # the arguments only
        for secret in (self.CODE, "alpha.local"):
            self.assertNotIn(secret, log)
        for cmd, _ in self.calls:
            self.assertNotIn(self.CODE, " ".join(cmd))

    def test_the_code_a_person_types_goes_on_stdin_only(self):
        self.answer = (0, "status\tok\n")
        line = "WXYZ-WXYZ-WXYZ-WXYZ@beta.local:8480"
        for body in ({"area": "peers", "args": ["add-code"], "stdin": line},
                     {"area": "peers", "args": ["send-code", "docs", "--peer", "gamma"], "stdin": line}):
            self.calls.clear()
            s, d, r, log = self.start(body)
            self.assertEqual((s, d["status"]), (200, "ok"))
            self.assertEqual(r.getheader("Cache-Control"), "no-store")
            cmd, stdin = self.calls[-1]
            self.assertEqual(stdin, (line + chr(10)).encode())
            self.assertNotIn("WXYZ", " ".join(cmd))
            self.assertNotIn("WXYZ", log)
            self.assertNotIn("beta.local", log)


class HelperLine(unittest.TestCase):
    """What the real Auth sends to ntlm_auth: the domain in front of the user (a bare name is refused by winbind), the password escaped."""

    def run_with(self, stdout):
        seen = {}

        class P:
            returncode = 0
            stderr = b""

        P.stdout = stdout

        def fake(cmd, input=None, capture_output=True, timeout=None):
            seen["cmd"], seen["input"] = cmd, input
            return P
        real = ws.subprocess.run
        ws.subprocess.run = fake
        try:
            cfg = ws.Config()
            cfg.workgroup = "HOME"
            ok = ws.Auth(cfg).domain_password_ok("anna", "pw with %")
        finally:
            ws.subprocess.run = real
        return ok, seen

    def test_line_and_arguments(self):
        ok, seen = self.run_with(b"OK" + bytes([10]))
        self.assertTrue(ok)
        self.assertEqual(seen["input"], b"HOME" + bytes([92]) + b"anna pw%20with%20%25" + bytes([10]))
        self.assertIn("--helper-protocol=squid-2.5-basic", seen["cmd"])
        self.assertNotIn("pw", " ".join(seen["cmd"]))

    def test_answers(self):
        self.assertIs(self.run_with(b"ERR" + bytes([10]))[0], False)
        self.assertIsNone(self.run_with(b"BH something broke" + bytes([10]))[0])
        self.assertIsNone(self.run_with(b"")[0])


class HostAllowlist(Base):
    """DNS rebinding: a Host header that does not name this server is refused for every request (421), before any handler."""

    def setUp(self):
        super().setUp()
        self.sd = tempfile.mkdtemp()
        os.environ["HS_SETTINGS_DIR"] = self.sd
        os.environ["HS_WEB_HOSTNAME"] = "homebox"

    def tearDown(self):
        os.environ.pop("HS_SETTINGS_DIR", None)
        os.environ.pop("HS_WEB_HOSTNAME", None)
        super().tearDown()

    def get(self, host, path="/api/hello"):
        return self.req("GET", path, headers={"Host": host})[0]

    def test_own_names_pass(self):
        for h in ("127.0.0.1:8080", "192.168.1.5", "[::1]:8080", "homebox", "homebox:8080", "homebox.local", "HOMEBOX.LOCAL."):
            self.assertEqual(self.get(h), 200, h)

    def test_a_foreign_name_is_refused_for_get_and_post(self):
        for path in ("/api/hello", "/", "/api/session"):
            self.assertEqual(self.get("evil.example.com", path), 421, path)
        s, d, r = self.req("POST", "/api/login", {"realm": "domain", "user": "anna", "password": "pw"},
                           headers={"Host": "evil.example.com", "Origin": "http://evil.example.com"})
        self.assertEqual(s, 421)
        self.assertIn(b"webAllowedHosts", d)
        self.assertEqual(self.get(""), 421)

    def test_a_tailnet_name_needs_our_machine_name_without_tailscale_serve(self):
        self.assertEqual(self.get("homebox.tail1234.ts.net"), 200)
        self.assertEqual(self.get("other.tail1234.ts.net"), 421)

    def test_the_setting_lets_a_name_in_and_star_switches_off(self):
        self.assertEqual(self.get("nas.example.org"), 421)
        with open(os.path.join(self.sd, "webAllowedHosts"), "w") as f:
            f.write("nas.example.org, files.lan\n")
        self.assertEqual(self.get("nas.example.org"), 200)
        self.assertEqual(self.get("FILES.lan:8080"), 200)
        self.assertEqual(self.get("evil.example.com"), 421)
        with open(os.path.join(self.sd, "webAllowedHosts"), "w") as f:
            f.write("*\n")
        self.assertEqual(self.get("evil.example.com"), 200)


class Tls(Base):
    """Behind `tailscale serve` (HS_WEB_SECURE, HS_WEB_TRUST_PROXY): Secure cookie, HSTS, throttle by the forwarded client address."""

    def setUp(self):
        super().setUp()
        self.cfg.secure = True
        self.cfg.trust_proxy = True

    def test_secure_cookie_and_hsts(self):
        s, d, r = self.login()
        self.assertEqual(s, 200)
        self.assertIn("; Secure", r.getheader("Set-Cookie"))
        self.assertIn("max-age=", r.getheader("Strict-Transport-Security"))

    def test_a_request_from_the_home_network_stays_plain_http(self):
        """webLan: a client that connects to the page directly (not through tailscale serve on this machine) gets no Secure cookie and no HSTS."""
        import http.client
        c = http.client.HTTPConnection("127.0.0.1", self.port, source_address=("127.0.0.2", 0))
        body = json.dumps({"realm": "domain", "user": "anna", "password": "pw"})
        c.request("POST", "/api/login", body, {"Content-Type": "application/json", "Origin": "http://127.0.0.1:%d" % self.port})
        r = c.getresponse()
        r.read()
        self.assertEqual(r.status, 200)
        self.assertNotIn("Secure", r.getheader("Set-Cookie"))
        self.assertIsNone(r.getheader("Strict-Transport-Security"))
        c.close()

    def test_the_gateway_on_this_machine_keeps_plain_http_plain(self):
        """The gateway (Traefik, port 80) connects from loopback too, but says X-Forwarded-Proto: http: no Secure cookie, no HSTS."""
        s, d, r = self.login(headers={"X-Forwarded-Proto": "http"})
        self.assertEqual(s, 200)
        self.assertNotIn("Secure", r.getheader("Set-Cookie"))
        self.assertIsNone(r.getheader("Strict-Transport-Security"))
        s, d, r = self.login(headers={"X-Forwarded-Proto": "https"})
        self.assertIn("; Secure", r.getheader("Set-Cookie"))

    def test_plain_http_has_neither(self):
        self.cfg.secure = False
        s, d, r = self.login()
        self.assertNotIn("Secure", r.getheader("Set-Cookie"))
        self.assertIsNone(r.getheader("Strict-Transport-Security"))

    def test_throttle_counts_the_forwarded_client(self):
        for _ in range(5):
            self.login(password="bad", headers={"X-Forwarded-For": "100.64.0.7"})
        s, _, _ = self.login(password="bad", headers={"X-Forwarded-For": "100.64.0.7"})
        self.assertEqual(s, 429)
        # another client behind the same proxy is not locked out by the first one's address, only by the user name
        s, _, _ = self.login(user="bob", headers={"X-Forwarded-For": "100.64.0.8"})
        self.assertEqual(s, 403)

    def test_a_spoofed_first_entry_does_not_choose_the_throttle_key(self):
        """A proxy that appends keeps what the client wrote in front; the entry our proxy added is the last one."""
        for i in range(5):
            self.login(password="bad", headers={"X-Forwarded-For": "10.9.9.%d, 100.64.0.7" % i})
        s, _, _ = self.login(password="bad", headers={"X-Forwarded-For": "10.1.1.1, 100.64.0.7"})
        self.assertEqual(s, 429)

    def test_any_tailnet_name_is_ours_behind_tailscale_serve(self):
        s, _, _ = self.req("GET", "/api/hello", headers={"Host": "box-2.tail1234.ts.net"})
        self.assertEqual(s, 200)

    def test_unlock_throttle_counts_the_forwarded_client(self):
        self.auth.locked = True
        seen = []
        orig = self.app.throttle.wait
        self.app.throttle.wait = lambda *k: (seen.append(k), orig(*k))[1]
        s, d, r = self.login(realm="local", user="adminuser", password="local pw")
        self.assertEqual(s, 200)
        h = {"Cookie": self.cookie(r), "X-CSRF-Token": d["csrf"], "X-Forwarded-For": "100.64.0.5"}
        self.req("POST", "/api/unlock", {"passphrase": "x"}, headers=h)
        self.assertIn(("unlock-ip:100.64.0.5", "unlock"), seen)

    def test_a_forged_header_is_ignored_without_the_proxy(self):
        self.cfg.trust_proxy = False
        for _ in range(5):
            self.login(password="bad", headers={"X-Forwarded-For": "100.64.0.9"})
        self.assertEqual(self.login(password="bad", headers={"X-Forwarded-For": "100.64.0.10"})[0], 429)

    def test_the_legacy_socket_rules_need_the_socket(self):
        """#1429: on TCP a client-sent X-Forwarded-Proto: https from a peer that is not loopback never makes a request HTTPS."""
        handler = ws.make_handler(self.app)
        h = handler.__new__(handler)
        h.client_address = ("192.168.1.9", 40000)
        h.headers = http.client.HTTPMessage()
        h.headers["X-Forwarded-Proto"] = "https"
        h.headers["X-Forwarded-For"] = "100.64.0.3"
        self.assertFalse(h._https())
        self.assertEqual(h._client(), "192.168.1.9")
        self.cfg.legacy_socket = "/run/hs-web-legacy/legacy.sock"      # the same headers from the forwarder's socket count
        self.assertTrue(h._https())
        self.assertEqual(h._client(), "100.64.0.3")
        self.assertEqual(h.address_string(), "100.64.0.3")


class Theme(unittest.TestCase):
    def test_default_is_the_design(self):
        t = ws.theme_tokens("#9184d9")
        self.assertEqual(t["--color-accent"], "#9184d9")
        self.assertEqual(t["--color-accent-900"], "#2b2741")
        self.assertEqual(t["--color-section"], "#262a60")

    def test_bad_value_falls_back(self):
        self.assertEqual(ws.theme_tokens("purple")["--color-accent"], "#9184d9")
        self.assertFalse(ws.valid_accent("#fff"))
        self.assertTrue(ws.valid_accent("#E06C75"))

    def test_roundtrip(self):
        for h in ("#9184d9", "#e06c75", "#4fb286", "#2b2741"):
            self.assertEqual(ws.oklch_to_hex(*ws.hex_to_oklch(h)), h)

    def test_other_accent_keeps_the_lightness_steps_and_changes_hue(self):
        t = ws.theme_tokens("#4fb286")
        self.assertEqual(t["--color-accent"], "#4fb286")
        ref = [ws.hex_to_oklch(ws.REF_RAMP[k])[0] for k in sorted(ws.REF_RAMP)]
        got = [ws.hex_to_oklch(t["--color-accent-%d" % k])[0] for k in sorted(ws.REF_RAMP)]
        for a, b in zip(ref, got):
            self.assertAlmostEqual(a, b, delta=0.03)
        self.assertNotEqual(t["--color-accent-800"], ws.REF_RAMP[800])
        h_ref = ws.hex_to_oklch(ws.REF_RAMP[500])[2]
        h_new = ws.hex_to_oklch(t["--color-accent-500"])[2]
        self.assertGreater(abs(h_ref - h_new), 30)
        self.assertTrue(all(v.startswith("#") and len(v) == 7 for v in t.values()))

    def test_css(self):
        self.assertTrue(ws.theme_css("#4fb286").startswith(":root {\n  --color-accent: #4fb286;"))

    def test_favicon_has_the_accent_and_follows_the_scheme(self):
        svg = ws.favicon_svg("#4FB286")
        self.assertIn('stroke="#4fb286"', svg)
        self.assertIn("prefers-color-scheme:dark", svg)
        self.assertIn('stroke="#9184d9"', ws.favicon_svg("not a colour"))


class Speed(Reads):
    def test_stale_answer_is_served_and_refreshed_in_the_background(self):
        import time
        self.get("/api/sys/ct/list")
        key = ("ct", "list")
        t, v = self.app.reads.cache[key]
        self.app.reads.cache[key] = (t - 20, v)           # ttl 5, so stale, far inside 10x
        self.answer = (0, "new\tone\n")
        s, d, r = self.req("GET", "/api/sys/ct/list", headers=self.ck)
        self.assertEqual(json.loads(d)["rows"], [["a", "b"], ["c", "d"]])      # the old answer, at once
        self.assertGreaterEqual(int(r.getheader("X-HS-Age")), 19)
        for _ in range(100):
            if self.app.reads.cache[key][0] > t:
                break
            time.sleep(0.02)
        self.assertEqual(self.get("/api/sys/ct/list")[1]["rows"], [["new", "one"]])

    def test_failed_refresh_keeps_the_old_answer_and_too_old_waits(self):
        import time
        self.get("/api/sys/ct/list")
        key = ("ct", "list")
        t, v = self.app.reads.cache[key]
        self.app.reads.cache[key] = (t - 20, v)
        self.answer = (1, "")
        self.assertEqual(self.get("/api/sys/ct/list")[1]["rows"], [["a", "b"], ["c", "d"]])
        time.sleep(0.2)
        self.assertEqual(self.app.reads.cache[key][1], v)
        self.app.reads.cache[key] = (t - 1000, v)          # past the cap: waits for the (failing) fresh run
        self.assertEqual(self.get("/api/sys/ct/list")[0], 502)

    def test_ttl_zero_is_never_stale(self):
        self.answer = (0, "x\n")
        self.get("/api/sys/jobs/tail/hs-x")
        self.get("/api/sys/jobs/tail/hs-x")
        self.assertEqual(len(self.calls), 2)

    def test_clear_wins_over_a_running_refresh(self):
        reads = self.app.reads
        gen = reads.gen
        reads.clear()
        self.assertEqual(reads.gen, gen + 1)

    def test_warmer_reads_only_while_somebody_is_active(self):
        w = self.app.warmer
        self.cfg.warm_pause = 0
        self.answer = (0, "{}")      # valid for the json read too
        self.assertGreater(w.once(), 0)
        self.assertEqual(w.once(), 0)                       # everything is fresh now
        self.app.reads.clear()
        self.app.sessions.items.clear()
        self.calls.clear()
        self.assertEqual(w.once(), 0)                       # no session: nothing runs
        self.assertEqual(self.calls, [])


class SessionFile(Base):
    def test_sessions_survive_a_restart_as_hashes_in_a_0600_file(self):
        d = tempfile.mkdtemp()
        path = os.path.join(d, "sessions.json")
        self.cfg.session_file = path
        a = ws.Sessions(self.cfg)
        token = a.create("HOME\anna", "domain", "1.2.3.4")
        csrf = a.get(token, False)["csrf"]
        raw = open(path).read()
        self.assertNotIn(token, raw)
        self.assertNotIn(csrf, raw)
        if os.name == "posix":
            self.assertEqual(os.stat(path).st_mode & 0o777, 0o600)
        b = ws.Sessions(self.cfg)                          # "restart"
        s = b.get(token, False)
        self.assertEqual((s["user"], s["csrf"]), ("HOME\anna", csrf))
        self.assertIsNone(b.get("other", False))
        b.drop(token)
        self.assertIsNone(ws.Sessions(self.cfg).get(token, False))

    def test_expired_and_broken_files_are_ignored(self):
        d = tempfile.mkdtemp()
        path = os.path.join(d, "sessions.json")
        self.cfg.session_file = path
        a = ws.Sessions(self.cfg)
        token = a.create("u", "local", "")
        a.items[token]["created"] -= self.cfg.max_age + 10
        self.assertIsNone(ws.Sessions(self.cfg).get(token, False) if a._save() is None else None)
        open(path, "w").write("{not json")
        self.assertEqual(ws.Sessions(self.cfg).restored, {})


class LogStreams(Base):
    """D15 (live step 16): GET /api/logs/stream/<kind> follows a log as server-sent events, one child process per open stream. The child is a fake `hs`
    (a shell script) that prints two fill lines and then every line appended to a feed file, so a line "appended to a fake journal" can be timed and the
    processes can be counted. Needs a POSIX shell (the Linux test run)."""

    FAKE = """#!/bin/sh
echo $$ >> "$FAKE_PIDS"
echo "$*" >> "$FAKE_ARGS"
echo "fill 1"
echo "fill 2"
pos=0
while :; do
  n=$(wc -l < "$FAKE_FEED")
  if [ "$n" -gt "$pos" ]; then tail -n +$((pos + 1)) "$FAKE_FEED"; pos=$n; fi
  sleep 0.05
done
"""

    def setUp(self):
        super().setUp()
        d = os.path.join(self.tmp, "fake")
        os.makedirs(d)
        self.feed, self.pids, self.args = (os.path.join(d, n) for n in ("feed", "pids", "args"))
        for f in (self.feed, self.pids, self.args):
            open(f, "w").close()
        hs = os.path.join(d, "hs")
        with open(hs, "w") as f:
            f.write(self.FAKE)
        os.chmod(hs, 0o755)
        self.cfg.hs = hs
        self.cfg.logs_tick = 0.1
        self.saved = {k: os.environ.get(k) for k in ("FAKE_PIDS", "FAKE_ARGS", "FAKE_FEED")}
        os.environ.update(FAKE_PIDS=self.pids, FAKE_ARGS=self.args, FAKE_FEED=self.feed)
        self.open = []
        self.admin = self.session("adminuser")

    def tearDown(self):
        for c, r in self.open:
            r.close()
            c.close()
        time.sleep(0.3)
        for pid in self.child_pids():
            try:
                os.killpg(pid, 9)
            except OSError:
                pass
        for k, v in self.saved.items():
            if v is None:
                os.environ.pop(k, None)
            else:
                os.environ[k] = v
        super().tearDown()

    def session(self, user, role="admin"):
        token = self.app.sessions.create(user, "local", "127.0.0.1", role=role)
        return {"Cookie": "hs_session=" + token, "X-CSRF-Token": ws.csrf_for(token)}

    def child_pids(self):
        with open(self.pids) as f:
            return [int(x) for x in f.read().split()]

    def alive(self):
        n = 0
        for pid in self.child_pids():
            try:
                os.kill(pid, 0)
                n += 1
            except OSError:
                pass
        return n

    def wait(self, cond, secs=4.0):
        end = time.time() + secs
        while time.time() < end:
            if cond():
                return True
            time.sleep(0.05)
        return cond()

    def open_stream(self, path, headers=None):
        c = http.client.HTTPConnection("127.0.0.1", self.port, timeout=5)
        c.request("GET", path, headers=self.admin if headers is None else headers)
        r = c.getresponse()
        self.open.append((c, r))
        return c, r

    def hangup(self, c, r):
        """what closing the tab does: the socket goes (the response holds a second handle of it)"""
        r.close()
        c.close()

    def read_until(self, r, text, secs=4.0):
        """-> the seconds it took until a line with `text` came, or None"""
        t0 = time.time()
        while time.time() - t0 < secs:
            line = r.fp.readline().decode()
            if not line:
                return None
            if text in line:
                return time.time() - t0
        return None

    def test_fill_then_follow_and_the_child_ends_with_the_client(self):
        c, r = self.open_stream("/api/logs/stream/system?unit=incus&level=err&lines=50")
        self.assertEqual((r.status, r.getheader("Content-Type"), r.getheader("Cache-Control")), (200, "text/event-stream", "no-store"))
        self.assertIsNotNone(self.read_until(r, "fill 2"))
        self.assertEqual(self.alive(), 1)
        with open(self.args) as f:
            self.assertEqual(f.read().strip(), "sys logs follow --unit incus --level err --lines 50")
        with open(self.feed, "a") as f:                      # a line appended to the fake journal shows within the D9 limit (5 s, here far less)
            f.write("appended later\n")
        took = self.read_until(r, "appended later", 5)
        self.assertIsNotNone(took)
        self.assertLess(took, 2.0)
        self.hangup(c, r)
        self.assertTrue(self.wait(lambda: self.alive() == 0), "the child process is still running after the client went")
        self.assertTrue(self.wait(lambda: app_streams(self) == {}), "the stream is still counted")

    def test_the_kinds_map_to_commands(self):
        for path, words in (("/api/logs/stream/ct?target=web&lines=100", "sys ct follow web 100"),
                            ("/api/logs/stream/docker?target=paperless", "sys docker follow paperless 200"),
                            ("/api/logs/stream/events?lines=60", "sys state events-follow 60"),
                            ("/api/logs/stream/system", "sys logs follow --unit all --level info --lines 200")):
            c, r = self.open_stream(path)
            self.assertEqual(r.status, 200, path)
            self.assertIsNotNone(self.read_until(r, "fill 1"), path)
            self.hangup(c, r)
            with open(self.args) as f:
                self.assertEqual(f.read().strip().splitlines()[-1], words)
        self.assertTrue(self.wait(lambda: self.alive() == 0))

    def test_bad_arguments_start_nothing(self):
        for bad in ("/api/logs/stream/nothing", "/api/logs/stream/ct", "/api/logs/stream/ct?target=a;b", "/api/logs/stream/ct?target=x&lines=0",
                    "/api/logs/stream/ct?target=x&lines=2001", "/api/logs/stream/ct?target=x&lines=-1", "/api/logs/stream/docker?target=Bad",
                    "/api/logs/stream/system?unit=a/b", "/api/logs/stream/system?level=debug", "/api/logs/stream/"):
            c, r = self.open_stream(bad)
            self.assertEqual(r.status, 404, bad)
        self.assertEqual(self.child_pids(), [])
        self.assertEqual(self.open_stream("/api/logs/stream/events", headers={})[1].status, 401)

    def test_a_foreign_origin_is_refused(self):
        h = dict(self.admin, Origin="http://evil.example")
        self.assertEqual(self.open_stream("/api/logs/stream/events", headers=h)[1].status, 403)
        self.assertEqual(self.child_pids(), [])

    def test_roles_are_those_of_the_reads(self):
        viewer = self.session("vera", "viewer")
        self.assertEqual(self.open_stream("/api/logs/stream/system", headers=viewer)[1].status, 403)      # logs show: admin
        self.assertEqual(self.open_stream("/api/logs/stream/ct?target=web", headers=viewer)[1].status, 403)   # ct logs: app-manager
        self.assertEqual(self.open_stream("/api/logs/stream/docker?target=x", headers=viewer)[1].status, 403)  # docker logs: app-manager
        self.assertEqual(self.child_pids(), [])
        c, r = self.open_stream("/api/logs/stream/events", headers=viewer)                              # state events: viewer
        self.assertEqual(r.status, 200)
        self.assertIsNotNone(self.read_until(r, "fill 1"))

    def test_caps_per_user_and_in_total(self):
        self.assertEqual((self.cfg.logs_user_max, self.cfg.logs_max), (4, 8))
        for _ in range(4):
            c, r = self.open_stream("/api/logs/stream/events")
            self.assertEqual(r.status, 200)
            self.assertIsNotNone(self.read_until(r, "fill 1"))
        self.assertEqual(self.alive(), 4)
        c, r = self.open_stream("/api/logs/stream/events")
        self.assertEqual(r.status, 503)                                 # the 5th of one user
        self.assertEqual(self.alive(), 4)                               # no child was started for it
        self.cfg.logs_max = 4
        other = self.session("vera", "viewer")
        c, r = self.open_stream("/api/logs/stream/events", headers=other)
        self.assertEqual(r.status, 503)                                 # the total is reached, another user is refused too
        self.assertEqual(self.alive(), 4)
        self.assertEqual(self.app.event_streams, 0)                     # apart from the events_max streams
        self.hangup(*self.open[0])                                      # one goes: its slot is free again
        self.assertTrue(self.wait(lambda: self.alive() == 3))
        c, r = self.open_stream("/api/logs/stream/events", headers=other)
        self.assertEqual(r.status, 200)

    def test_the_session_ending_ends_the_child(self):
        c, r = self.open_stream("/api/logs/stream/events")
        self.assertIsNotNone(self.read_until(r, "fill 1"))
        self.app.sessions.drop(self.admin["Cookie"].split("=", 1)[1])
        with open(self.feed, "a") as f:
            f.write("x\n")
        self.assertTrue(self.wait(lambda: self.alive() == 0), "the child is still running after sign-out")

    def test_the_command_ending_ends_the_stream_with_end(self):
        with open(self.fake_path(), "w") as f:
            f.write("#!/bin/sh\necho one\necho two\n")
        c, r = self.open_stream("/api/logs/stream/events")
        body = r.read().decode()
        self.assertIn('"lines": ["one", "two"]', body)
        self.assertTrue(body.rstrip().endswith("event: end\ndata: {}"))

    def fake_path(self):
        return self.cfg.hs


def app_streams(t):
    with t.app.stream_lock:
        return dict(t.app.log_streams)


class SigninAnswers(Base):
    """#1430 step 0: the exact answers of the sign-in routes today (cookie, CSRF, session id, the session file, every status and body), so the
    port to hobnix-web + hobnixd can be held to them. Records what Python does; the vectors are in tests/fixtures/web-signin/vectors.json."""
    COOKIE = r"hs_session=([A-Za-z0-9_-]{43}); Path=/; HttpOnly; SameSite=Strict; Max-Age=%d"

    def body(self, out):
        return json.loads(out[1])

    def test_the_cookie_csrf_and_session_id_are_exact(self):
        import hashlib
        import re
        s, d, r = self.login()
        m = re.fullmatch(self.COOKIE % self.cfg.max_age, r.getheader("Set-Cookie"))
        self.assertIsNotNone(m, r.getheader("Set-Cookie"))
        token = m.group(1)
        digest = hashlib.sha256(b"csrf:" + token.encode()).digest()[:24]
        self.assertEqual(d["csrf"], __import__("base64").urlsafe_b64encode(digest).decode().rstrip("="))
        self.assertEqual(len(d["csrf"]), 32)
        self.assertEqual(sorted(d), ["csrf", "features", "realm", "role", "user"])
        rows = self.body(self.req("GET", "/api/sessions", headers={"Cookie": "hs_session=" + token}))["sessions"]
        self.assertEqual([x["id"] for x in rows if x["current"]], [hashlib.sha256(token.encode()).hexdigest()[:16]])
        self.assertEqual(sorted(rows[0]), ["created", "current", "id", "ip", "realm", "seen", "ua", "user"])

    def test_logout_clears_the_cookie_with_max_age_0(self):
        _, d, r = self.login()
        out = self.req("POST", "/api/logout", {}, headers={"Cookie": self.cookie(r), "X-CSRF-Token": d["csrf"]})
        self.assertEqual((out[0], self.body(out)), (200, {"ok": True}))
        self.assertEqual(out[2].getheader("Set-Cookie"), "hs_session=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0")
        out = self.req("POST", "/api/logout", {})      # without a session too
        self.assertEqual((out[0], out[2].getheader("Set-Cookie")), (200, "hs_session=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0"))

    def test_the_session_file_keys_types_and_a_restart(self):
        import hashlib
        path = os.path.join(tempfile.mkdtemp(), "sessions.json")
        self.cfg.session_file = path
        _, d, r = self.login(headers={"User-Agent": "Mozilla/5.0 Firefox/130.0"})
        _, _, r2 = self.login(realm="local", user="adminuser", password="local pw")
        token = self.cookie(r).split("=", 1)[1]
        with open(path, encoding="utf-8") as f:
            data = json.load(f)
        self.assertEqual(set(data), {hashlib.sha256(t.encode()).hexdigest() for t in (token, self.cookie(r2).split("=", 1)[1])})
        row = data[hashlib.sha256(token.encode()).hexdigest()]
        self.assertEqual(list(row), ["user", "realm", "role", "created", "seen", "ip", "ua"])
        self.assertEqual((row["user"], row["realm"], row["role"], row["ip"], row["ua"]), ("HOME\\anna", "domain", "admin", "127.0.0.1", "Firefox"))
        self.assertTrue(isinstance(row["created"], float) and isinstance(row["seen"], float))
        local = next(v for v in data.values() if v["realm"] == "local")
        self.assertEqual(list(local), ["user", "realm", "role", "created", "seen", "ip", "ua", "fp"])
        if os.name == "posix":
            self.assertEqual(os.stat(path).st_mode & 0o777, 0o600)
        app2 = ws.App(self.cfg, self.auth)      # a restart: a new server on the same file
        srv = ws.Server(("127.0.0.1", 0), ws.make_handler(app2))
        threading.Thread(target=srv.serve_forever, daemon=True).start()
        try:
            c = http.client.HTTPConnection("127.0.0.1", srv.server_address[1])
            c.request("GET", "/api/session", headers={"Cookie": self.cookie(r)})
            got = c.getresponse()
            body = json.loads(got.read())
            c.close()
        finally:
            srv.shutdown()
            srv.server_close()
        self.assertEqual((got.status, body["user"], body["csrf"]), (200, "HOME\\anna", d["csrf"]))

    def test_the_answers_of_the_login(self):
        cases = [({"realm": "domain", "user": "a b", "password": "x"}, 400, {"error": "Enter a user name and a password."}),
                 ({"realm": "domain", "user": "anna", "password": "x" * 257}, 400, {"error": "Enter a user name and a password."}),
                 ({"realm": "domain", "user": "anna", "password": "no"}, 401, {"error": "Wrong user name or password."}),
                 ({"realm": "local", "user": "anna", "password": "pw"}, 401, {"error": "Wrong user name or password."}),
                 ({"realm": "domain", "user": "carol", "password": "pw"}, 503,
                  {"error": "The domain could not check the password right now. Try again, or sign in as the local admin (see the server log)."}),
                 ({"realm": "domain", "user": "bob", "password": "pw"}, 403,
                  {"error": "Only members of Domain Admins, %s or %s can sign in." % (self.cfg.manager_group, self.cfg.viewer_group)})]
        for body, status, answer in cases:
            out = self.req("POST", "/api/login", body)
            self.assertEqual((out[0], self.body(out)), (status, answer), body)
            self.assertIsNone(out[2].getheader("Set-Cookie"))
        self.auth.locked = True
        out = self.req("POST", "/api/login", {"realm": "domain", "user": "anna", "password": "pw"})
        self.assertEqual((out[0], self.body(out)), (409, {"error": "Domain sign-in is not available (the storage is locked, so dc1 is down). Use the local admin."}))

    def test_the_lock_answer_and_retry_after(self):
        for _ in range(5):
            self.login(password="bad")
        out = self.req("POST", "/api/login", {"realm": "domain", "user": "anna", "password": "pw"})
        self.assertEqual((out[0], self.body(out), out[2].getheader("Retry-After")), (429, {"error": "Too many tries. Wait 30 seconds.", "retry_after": 30}, "30"))
        self.assertIsNone(out[2].getheader("WWW-Authenticate"))

    def test_the_answers_of_the_post_gate(self):
        _, d, r = self.login()
        ck = {"Cookie": self.cookie(r)}
        cases = [("/api/nothing", {}, {}, True, 404, {"error": "unknown"}), ("/api/start", {}, {}, False, 403, {"error": "origin"}),
                 ("/api/start", {}, {}, True, 401, {"error": "not signed in"}), ("/api/start", {}, dict(ck, **{"X-CSRF-Token": "x"}), True, 403, {"error": "csrf"})]
        for path, body, headers, origin, status, answer in cases:
            out = self.req("POST", path, body, headers=headers, origin=origin)
            self.assertEqual((out[0], self.body(out)), (status, answer), path)
        out = self.req("POST", "/api/changes/seen", {}, headers=dict(ck, **{"X-CSRF-Token": d["csrf"]}), ctype="text/plain")
        self.assertEqual((out[0], self.body(out)), (400, {"error": "need a JSON body"}))

    def test_the_answers_of_the_session_routes(self):
        for path in ("/api/session", "/api/sessions"):
            out = self.req("GET", path)
            self.assertEqual((out[0], self.body(out)), (401, {"error": "not signed in"}), path)
        _, d, r = self.login()
        h = {"Cookie": self.cookie(r), "X-CSRF-Token": d["csrf"]}
        s = self.body(self.req("GET", "/api/session", headers=h))
        self.assertEqual((sorted(s), s["user"], s["realm"], s["role"], s["csrf"]), (["csrf", "features", "realm", "role", "user"], "HOME\\anna", "domain", "admin", d["csrf"]))
        for bad in ({"id": "0" * 16}, {"id": "ABC"}, {}):
            out = self.req("POST", "/api/sessions/end", bad, headers=h)
            self.assertEqual((out[0], self.body(out)), (404, {"error": "no such session"}), bad)
        out = self.req("POST", "/api/sessions/end-others", {}, headers=h)
        self.assertEqual((out[0], self.body(out)), (200, {"ok": True, "ended": 0}))
        cur = next(x["id"] for x in self.body(self.req("GET", "/api/sessions", headers=h))["sessions"] if x["current"])
        out = self.req("POST", "/api/sessions/end", {"id": cur}, headers=h)
        self.assertEqual((out[0], self.body(out)), (200, {"ok": True, "ended": 1, "current": True}))
        self.assertEqual(out[2].getheader("Set-Cookie"), "hs_session=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0")


class SigninThrottleClock(unittest.TestCase):
    """#1430 step 0: the throttle numbers with a fake clock: 5 failures in 10 minutes lock for 30 s, doubling to 900 s; the user key only slows."""

    def test_lock_times_and_slowing(self):
        from unittest import mock
        now = [1000.0]
        th = ws.Throttle()
        with mock.patch.object(ws.time, "time", lambda: now[0]):
            for i in range(4):
                th.failed("ip:a")
                self.assertEqual(th.wait("ip:a"), 0)
            self.assertEqual(th.slow("ip:a", 1.0), 2.0)
            th.failed("ip:a")
            self.assertEqual(th.wait("ip:a"), 30)
            now[0] += 29.5
            self.assertEqual(th.wait("ip:a"), 1)
            now[0] += 0.5
            self.assertEqual(th.wait("ip:a"), 0)
            for want in (60, 120, 240, 480, 900, 900):
                th.failed("ip:a")
                self.assertEqual(th.wait("ip:a"), want)
            self.assertEqual(th.slow("ip:a", 1.0), 4.0)
            self.assertEqual(th.slow("ip:a", 0), 0)
            now[0] += 601
            self.assertEqual(th.slow("ip:a", 1.0), 0)


if __name__ == "__main__":
    unittest.main(verbosity=1)
