#!/usr/bin/env python3
"""scripts/web-serve.py: the request id of a Start (ADR 0038 JR5). The same id sent again within 24 hours runs nothing and gets the first answer,
the id with another change is refused (job.request-id-reused), another user's id is another request, a bad id is a 400, no id runs every time, a
timed-out run is not kept, and the command gets the id as HS_REQUEST_ID. Real HTTP server on a free port, fake _run, no domain controller."""
import http.client
import importlib.util
import json
import os
import tempfile
import threading
import unittest

here = os.path.dirname(os.path.abspath(__file__))
root = os.path.join(here, "..")
spec = importlib.util.spec_from_file_location("web_serve", os.path.join(root, "scripts", "web-serve.py"))
ws = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ws)
os.environ["HS_WEB_QUIET"] = "1"

USERS = {"mia": "app-manager", "anna": "admin"}
START = {"area": "ct", "args": ["docker", "update"]}


class FakeAuth:
    def __init__(self, cfg):
        self.cfg = cfg

    def local_fingerprint(self, user, fresh=False):
        return "fp"

    def storage_locked(self):
        return False

    def domain_password_ok(self, user, password):
        return user in USERS

    def domain_role(self, user):
        return USERS.get(user)

    def local_password_ok(self, user, password):
        return False


class RequestIdTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp()
        cfg = ws.Config()
        cfg.root, cfg.workgroup, cfg.realm, cfg.fail_delay = self.tmp, "HOME", "ad.home.lan", 0
        cfg.hs = "/nonexistent/hs"
        cfg.session_file = ""
        cfg.roles_file = os.path.join(root, "scripts", "lib", "sys-roles.tsv")
        self.calls, self.envs, self.n = [], [], 0
        self.answer = None
        self.real_run = ws._run

        def fake(cmd, stdin=None, timeout=10):
            self.calls.append(cmd)
            self.envs.append((ws._command_env() or {}).get("HS_REQUEST_ID"))
            self.n += 1
            return self.answer or (0, "status\tstarted\nunit\tjob-%d\n" % self.n)
        ws._run = fake
        self.now = [1000.0]
        self.app = ws.App(cfg, FakeAuth(cfg))
        self.app.requests.clock = lambda: self.now[0]
        self.srv = ws.Server(("127.0.0.1", 0), ws.make_handler(self.app))
        self.port = self.srv.server_address[1]
        threading.Thread(target=self.srv.serve_forever, daemon=True).start()
        self.sessions = {}

    def tearDown(self):
        ws._run = self.real_run
        self.srv.shutdown()
        self.srv.server_close()

    def req(self, path, body, headers):
        h = dict(headers, **{"Content-Type": "application/json", "Origin": "http://127.0.0.1:%d" % self.port})
        c = http.client.HTTPConnection("127.0.0.1", self.port)
        c.request("POST", path, json.dumps(body), h)
        r = c.getresponse()
        data = json.loads(r.read())
        c.close()
        return r.status, data

    def start(self, user, rid=None, body=START):
        if user not in self.sessions:
            c = http.client.HTTPConnection("127.0.0.1", self.port)
            c.request("POST", "/api/login", json.dumps({"realm": "domain", "user": user, "password": "pw"}),
                      {"Content-Type": "application/json", "Origin": "http://127.0.0.1:%d" % self.port})
            r = c.getresponse()
            self.sessions[user] = {"Cookie": (r.getheader("Set-Cookie") or "").split(";")[0], "X-CSRF-Token": json.loads(r.read())["csrf"]}
            c.close()
        return self.req("/api/start", body, dict(self.sessions[user], **({"Idempotency-Key": rid} if rid is not None else {})))

    def test_the_same_id_twice_runs_once_with_one_answer(self):
        a = self.start("mia", "click-0123456789ab")
        b = self.start("mia", "click-0123456789ab")
        self.assertEqual(a, b)
        self.assertEqual((a[0], a[1]["unit"], len(self.calls)), (200, "job-1", 1))

    def test_the_same_id_with_another_change_is_refused(self):
        self.start("mia", "click-0123456789ab")
        s, d = self.start("mia", "click-0123456789ab", {"area": "ct", "args": ["docker", "update"], "confirm": "docker"})
        self.assertEqual((s, d["code"], len(self.calls)), (409, "job.request-id-reused", 1))

    def test_another_user_with_the_same_id_runs(self):
        self.start("mia", "click-0123456789ab")
        self.start("anna", "click-0123456789ab")
        self.assertEqual(len(self.calls), 2)

    def test_a_bad_id_is_refused_and_runs_nothing(self):
        for bad in ("a b c d e f g h i j", "x" * 65, "x" * 15, ""):
            s, _ = self.start("mia", bad)
            self.assertEqual(s, 400, bad)
        self.assertEqual(self.calls, [])

    def test_no_id_runs_every_time(self):
        self.start("mia")
        self.start("mia")
        self.assertEqual((len(self.calls), self.envs), (2, [None, None]))

    def test_an_id_older_than_a_day_runs_again(self):
        self.start("mia", "click-0123456789ab")
        self.now[0] += ws.RequestIds.SECONDS
        self.start("mia", "click-0123456789ab")
        self.assertEqual(len(self.calls), 2)

    def test_a_timed_out_run_is_not_kept(self):
        self.answer = (ws.RC_TIMEOUT, "")
        self.start("mia", "click-0123456789ab")
        self.answer = None
        s, d = self.start("mia", "click-0123456789ab")
        self.assertEqual((s, d["status"], len(self.calls)), (200, "started", 2))

    def test_the_command_gets_the_id_in_its_environment(self):
        self.start("mia", "click-0123456789ab")
        self.assertEqual(self.envs, ["click-0123456789ab"])
        self.assertNotIn("click-0123456789ab", self.calls[0])      # never an argument
        self.assertEqual(getattr(ws._actor, "request", ""), "")

    def test_a_plan_ignores_the_id(self):
        self.start("mia", "signin-0123456789")
        s, _ = self.req("/api/plan", START, dict(self.sessions["mia"], **{"Idempotency-Key": "a b"}))
        self.assertEqual(s, 200)

    def test_a_body_field_is_no_request_id(self):
        status, answer = self.start("mia", body=dict(START, request_id="click-0123456789ab"))      # an unknown field (ADR 0039 rules 7, 13)
        self.assertEqual((status, answer["code"], len(self.calls)), (400, "api.unknown-field", 0))

    def test_keys_are_per_token(self):
        k = ws.request_key
        self.assertNotEqual(k({"user": "mia"}, "click-0123456789ab"), k({"user": "mia", "via": "t1"}, "click-0123456789ab"))

    def test_no_secret_is_kept(self):
        self.answer = (0, "status\tok\nsecret\ttoken\tabc\n")
        self.start("mia", "click-0123456789ab")
        self.assertNotIn("secret", self.start("mia", "click-0123456789ab")[1])

    def test_at_most_10000_ids_are_kept_and_the_oldest_goes_first(self):
        r = self.app.requests
        self.assertEqual(r.MAX, 10000)
        change = ws.request_change("ct", ["docker", "update"], None, None)
        for i in range(r.MAX + 1):
            r.keep(("mia", "id-%d" % i), change, {"status": "started"})
        self.assertEqual(len(r.items), r.MAX)
        self.assertNotIn(("mia", "id-0"), r.items)
        self.assertIn(("mia", "id-1"), r.items)
        self.assertIn(("mia", "id-%d" % r.MAX), r.items)

    def test_a_repeat_while_the_first_still_runs_waits_for_its_answer(self):
        go, first_ran = threading.Event(), threading.Event()
        real = ws._run

        def slow(cmd, stdin=None, timeout=10):
            first_ran.set()
            go.wait(10)
            return real(cmd, stdin, timeout)
        ws._run = slow
        self.start("mia", "signin-0123456789")           # signs in (and keeps one id of its own)
        self.calls.clear()
        first_ran.clear()
        got = []
        t1 = threading.Thread(target=lambda: got.append(self.start("mia", "click-0123456789ab")))
        t1.start()
        self.assertTrue(first_ran.wait(10))
        t2 = threading.Thread(target=lambda: got.append(self.start("mia", "click-0123456789ab")))
        t2.start()
        t2.join(0.5)
        self.assertTrue(t2.is_alive())      # the repeat waits for the first send
        go.set()
        t1.join(10)
        t2.join(10)
        self.assertEqual(len(got), 2)
        self.assertEqual(got[0], got[1])
        self.assertEqual(len(self.calls), 1)


if __name__ == "__main__":
    unittest.main()
