#!/usr/bin/env python3
"""scripts/web-serve.py on the legacy socket (#1429 step 3): the Unix socket behind hobnix-web, its mode and group, and the client address and
scheme taken from the forwarder's headers (ADR 0037 rule 3). Real HTTP over a temp Unix socket, fake helpers."""
import http.client
import importlib.util
import json
import os
import socket
import stat
import tempfile
import threading
import unittest
from unittest import mock

here = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("web_serve", os.path.join(here, "..", "scripts", "web-serve.py"))
ws = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ws)
os.environ["HS_WEB_QUIET"] = "1"


class FakeAuth:
    """Domain: anna (admin) and bob (no admin), password 'pw'."""

    def __init__(self, cfg):
        self.cfg, self.locked = cfg, False

    def local_fingerprint(self, user, fresh=False):
        return "fp-1"

    def storage_locked(self):
        return self.locked

    def domain_password_ok(self, user, password):
        return user in ("anna", "bob") and password == "pw"

    def domain_is_admin(self, user):
        return user == "anna"

    def domain_role(self, user):
        return "admin" if user == "anna" else None

    def local_password_ok(self, user, password):
        return False


class UnixConnection(http.client.HTTPConnection):
    """HTTP over the socket file; the Host header stays the one the browser sent to hobnix-web."""

    def __init__(self, path):
        super().__init__("127.0.0.1", 8480)
        self.path = path

    def connect(self):
        self.sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.sock.connect(self.path)


class LegacySocket(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp()
        with open(os.path.join(self.tmp, "index.html"), "w") as f:
            f.write("<html>app</html>")
        cfg = ws.Config()
        cfg.root, cfg.workgroup, cfg.realm, cfg.fail_delay = self.tmp, "HOME", "ad.home.lan", 0
        cfg.hs = "/nonexistent/hs"
        cfg.secure, cfg.trust_proxy = True, True       # set as on a tailscale server: on the socket neither may make a header count by itself
        self.path = cfg.legacy_socket = os.path.join(self.tmp, "legacy.sock")
        self.cfg = cfg
        self.app = ws.App(cfg, FakeAuth(cfg))
        self.chowns = []
        stale = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)      # a socket file left by a killed process
        stale.bind(self.path)
        stale.close()
        with mock.patch.object(ws.os, "chown", lambda *a: self.chowns.append(a)), \
                mock.patch("grp.getgrnam", lambda name: mock.Mock(gr_gid={"hobnix-web": 4242}[name])):
            self.srv = ws.legacy_server(self.path, ws.make_handler(self.app))
        threading.Thread(target=self.srv.serve_forever, daemon=True).start()

    def tearDown(self):
        self.srv.shutdown()
        self.srv.server_close()

    def req(self, method, path, body=None, headers=None):
        h = dict(headers or {})
        if body is not None:
            h["Content-Type"] = "application/json"
        if method == "POST":
            h.setdefault("Origin", "http://127.0.0.1:8480")
        c = UnixConnection(self.path)
        c.request(method, path, json.dumps(body) if body is not None else None, h)
        r = c.getresponse()
        data = r.read()
        c.close()
        return r.status, data, r

    def login(self, user="anna", password="pw", headers=None):
        return self.req("POST", "/api/login", {"realm": "domain", "user": user, "password": password}, headers)

    def test_the_socket_is_root_hobnix_web_0660(self):
        self.assertTrue(stat.S_ISSOCK(os.lstat(self.path).st_mode))
        self.assertEqual(stat.S_IMODE(os.lstat(self.path).st_mode), 0o660)
        self.assertEqual(self.chowns, [(self.path, 0, 4242)])

    def test_https_only_when_the_forwarder_says_so(self):
        s, _, r = self.login(headers={"X-Forwarded-Proto": "https", "X-Forwarded-For": "100.64.0.2"})
        self.assertEqual(s, 200)
        self.assertIn("; Secure", r.getheader("Set-Cookie"))
        self.assertIn("max-age=", r.getheader("Strict-Transport-Security"))
        for proto in (None, "http", "", "https-ish"):
            h = {"X-Forwarded-For": "100.64.0.2"}
            if proto is not None:
                h["X-Forwarded-Proto"] = proto
            s, _, r = self.login(headers=h)
            self.assertEqual(s, 200, proto)
            self.assertNotIn("Secure", r.getheader("Set-Cookie"), proto)
            self.assertIsNone(r.getheader("Strict-Transport-Security"), proto)

    def test_the_throttle_counts_the_forwarded_client(self):
        for _ in range(5):
            self.login(password="bad", headers={"X-Forwarded-For": "8.8.8.8, 100.64.0.7"})
        self.assertEqual(self.login(password="bad", headers={"X-Forwarded-For": "10.1.1.1, 100.64.0.7"})[0], 429)
        # another client behind the same forwarder is not locked out by the first one's address
        self.assertEqual(self.login(user="bob", headers={"X-Forwarded-For": "100.64.0.8"})[0], 403)

    def test_no_forwarded_client_counts_as_dash(self):
        seen = []
        orig = self.app.throttle.wait
        self.app.throttle.wait = lambda *k: (seen.append(k), orig(*k))[1]
        self.login(password="bad")
        self.login(password="bad", headers={"X-Forwarded-For": "not an address"})
        self.assertEqual(seen, [("ip:-",), ("ip:-",)])
        self.assertFalse(ws.private_client("-"))


class Main(unittest.TestCase):
    """main(): with HS_WEB_LEGACY_SOCKET the socket is bound before any thread starts and there is no TCP listener; without it TCP as before."""

    def run_main(self, env):
        calls = []
        app = mock.Mock()
        app.reads.load = lambda f: calls.append("load")
        app.warmer.start = lambda: calls.append("warmer")
        app.events.start_watch = lambda: calls.append("watch")
        server = mock.Mock()
        server.serve_forever = lambda: calls.append("serve")
        with mock.patch.dict(os.environ, env), mock.patch.object(ws, "App", lambda cfg: app), \
                mock.patch.object(ws, "make_handler", lambda a: "handler"), mock.patch.object(ws.sys, "argv", ["web-serve.py"]), \
                mock.patch.object(ws, "legacy_server", lambda path, h: (calls.append(("socket", path, h)), server)[1]), \
                mock.patch.object(ws, "Server", lambda addr, h: (calls.append(("tcp", addr, h)), server)[1]):
            ws.main()
        return calls

    def test_the_socket_and_never_tcp(self):
        calls = self.run_main({"HS_WEB_LEGACY_SOCKET": "/run/hs-web-legacy/legacy.sock", "HS_WEB_BIND": "", "HS_WEB_PORT": "8480"})
        self.assertEqual(calls, [("socket", "/run/hs-web-legacy/legacy.sock", "handler"), "load", "warmer", "watch", "serve"])

    def test_tcp_as_before_without_the_socket(self):
        calls = self.run_main({"HS_WEB_LEGACY_SOCKET": "", "HS_WEB_BIND": "127.0.0.1", "HS_WEB_PORT": "8481"})
        self.assertEqual(calls, ["load", "warmer", "watch", ("tcp", ("127.0.0.1", 8481), "handler"), "serve"])


if __name__ == "__main__":
    unittest.main(verbosity=1)
