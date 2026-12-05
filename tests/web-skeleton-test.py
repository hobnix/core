#!/usr/bin/env python3
"""#1429 step 0: characterization of the skeleton group, the routes hobnix-web serves first: static files (index.html with the hs-hello meta,
the fallback to index.html, the 404 of a missing file), /theme.css, /favicon.svg, /api/hello and the 421 of a foreign Host, each with GET and
HEAD. HS_WEB_TARGET picks the server under test: `python` (default, scripts/web-serve.py) or `rust` (hobnix-web, from #1429 step 6). The target
runs on a free port against a temporary frontend folder; every target must give these answers byte for byte (ADR 0037 rules 15, 20).
When the owner's server was recorded (scripts/dev/web-p6-record.sh skeleton), status, Content-Type and Cache-Control are compared with it too."""
import hashlib
import html
import http.client
import importlib.util
import json
import os
import shutil
import tempfile
import threading
import unittest

here = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("web_serve", os.path.join(here, "..", "scripts", "web-serve.py"))
ws = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ws)
os.environ["HS_WEB_QUIET"] = "1"
TARGET = os.environ.get("HS_WEB_TARGET", "python")
FIXTURES = os.path.join(here, "fixtures", "web-p6", "skeleton")

INDEX = '<!doctype html><html><head><meta name="hs-hello" content="" /></head><body>app</body></html>'
HELLO = {"locked": False, "domain": {"available": True, "workgroup": "HOME", "realm": "ad.home.lan"}, "local_user": "adminuser",
         "setup": {"open": False}}
CSP = ("default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src 'self'; base-uri 'none'; "
       "form-action 'self'; frame-ancestors 'none'")
REFUSED_HOST = {"error": "unknown host name", "hint": "set webAllowedHosts (hs config set webAllowedHosts <name>) to let this name in"}
# sha256 of /theme.css and /favicon.svg per accent, as web-serve.py writes them today; the default and an invalid accent give the same
ACCENTS = {
    "#4f46e5": ("7713bd45ebdff44d09c9d9a238089a501bcd299ed9a4ade5e1c8cc5954bd9ba0", "65f0825fb367000dbaf9f95796949e2429eb3b2a58a620a867f9ca1334f55579"),
    "#e11d48": ("a22cc9c81fa285e1e9e5b610b0c68f3dc92b47a74c505a70b8070d232ee5ba9f", "eee93cf1fc76bb9f943012482b47371da3d82a0853146f62957fb78267685ef9"),
    "#9184d9": ("8975509800441894d45fedb45cfa3142d853a7af14bbdbd3ce022ac1f6d95abd", "72ef960f2ea508b2d9e82232a6919af27e4b2f9b00ccf946ccb40cfb590d577a"),
    "not a colour": ("8975509800441894d45fedb45cfa3142d853a7af14bbdbd3ce022ac1f6d95abd", "72ef960f2ea508b2d9e82232a6919af27e4b2f9b00ccf946ccb40cfb590d577a"),
}


class FakeAuth:
    """What _hello_static asks: the storage is open."""

    def storage_locked(self):
        return False


class PythonTarget:
    """scripts/web-serve.py in this process (as tests/web-login-test.py starts it); the settings are fixed, nothing is read from the host"""

    def start(self, root, accent):
        cfg = ws.Config()
        cfg.root, cfg.workgroup, cfg.realm, cfg.local_user, cfg.first_run_file = root, "HOME", "ad.home.lan", "adminuser", ""
        cfg.hs, cfg.accent, cfg.terminal = "/nonexistent/hs", accent, False
        self.srv = ws.Server(("127.0.0.1", 0), ws.make_handler(ws.App(cfg, FakeAuth())))
        threading.Thread(target=self.srv.serve_forever, daemon=True).start()
        return self.srv.server_address[1]

    def stop(self):
        self.srv.shutdown()
        self.srv.server_close()


class RustTarget:
    """hobnix-web; it serves the skeleton group from #1429 step 6, which fills this in"""

    def start(self, root, accent):
        raise RuntimeError("HS_WEB_TARGET=rust: hobnix-web serves the skeleton group from #1429 step 6")

    def stop(self):
        pass


def target():
    if TARGET not in ("python", "rust"):
        raise RuntimeError("HS_WEB_TARGET is python or rust, not %r" % TARGET)
    return PythonTarget() if TARGET == "python" else RustTarget()


class Skeleton(unittest.TestCase):
    accent = "#9184d9"

    def setUp(self):
        self.root = tempfile.mkdtemp()
        os.makedirs(os.path.join(self.root, "assets"))
        with open(os.path.join(self.root, "index.html"), "w", encoding="utf-8") as f:
            f.write(INDEX)
        with open(os.path.join(self.root, "assets", "app.js"), "w", encoding="utf-8") as f:
            f.write("x")
        self.target = target()
        self.port = self.target.start(self.root, self.accent)

    def tearDown(self):
        self.target.stop()
        shutil.rmtree(self.root, ignore_errors=True)

    def req(self, method, path, host=None):
        c = http.client.HTTPConnection("127.0.0.1", self.port, timeout=30)
        c.request(method, path, headers={"Host": host or "127.0.0.1:%d" % self.port})
        r = c.getresponse()
        body = r.read()
        c.close()
        return r, body

    def answer(self, path, status, ctype, cache, body=None, host=None):
        """GET and HEAD of `path`: status, headers, body (bytes, or a function that checks it); HEAD has the same headers and no body"""
        got = {}
        for method in ("GET", "HEAD"):
            r, data = self.req(method, path, host)
            with self.subTest(method=method, path=path):
                self.assertEqual(r.status, status)
                self.assertEqual(r.msg.get_all("Content-Type"), [ctype])
                self.assertEqual(r.msg.get_all("Cache-Control"), cache)
                self.assertEqual(r.msg.get_all("X-Content-Type-Options"), ["nosniff"])
                self.assertEqual(r.msg.get_all("Referrer-Policy"), ["no-referrer"])
                self.assertEqual(r.msg.get_all("Content-Security-Policy"), [CSP])
                self.assertIsNone(r.getheader("Strict-Transport-Security"))      # plain HTTP: never HSTS
                got[method] = (r, data)
        get, head = got["GET"], got["HEAD"]
        self.assertEqual(head[1], b"")
        self.assertEqual(head[0].getheader("Content-Length"), str(len(get[1])))
        if callable(body):
            body(get[1])
        elif body is not None:
            self.assertEqual(get[1], body)
        return get[1]

    def index_body(self):
        tag = '<meta name="hs-hello" content="' + html.escape(json.dumps(HELLO), quote=True) + '">'
        return INDEX.replace('<meta name="hs-hello" content="" />', tag).encode()

    def test_index_carries_the_hello_meta(self):
        for path in ("/", "/index.html", "/disks/bulk"):        # an unknown path outside /api/ gets index.html
            self.answer(path, 200, "text/html; charset=utf-8", ["no-store", "no-cache"], self.index_body())

    def test_assets(self):
        r, data = self.req("GET", "/assets/app.js")
        self.assertEqual((r.status, data), (200, b"x"))
        self.assertTrue(r.getheader("Content-Type").endswith("; charset=utf-8"))      # the JS type itself comes from the platform
        self.assertEqual(r.msg.get_all("Cache-Control"), ["no-store", "public, max-age=31536000, immutable"])
        for path in ("/assets/missing.js", "/nothing.png"):
            self.answer(path, 404, "application/json", ["no-store"], json.dumps({"error": "not found"}).encode())

    def test_hello(self):
        def shape(data):
            d = json.loads(data)
            self.assertEqual({k: d[k] for k in HELLO}, HELLO)
            self.assertEqual(sorted(d), sorted(list(HELLO) + ["facts"]))
            for fact in d["facts"]:
                self.assertEqual(sorted(fact), ["dot", "text"])
        self.answer("/api/hello", 200, "application/json", ["no-store"], shape)

    def test_foreign_host_is_421(self):
        self.answer("/", 421, "application/json", ["no-store"], json.dumps(REFUSED_HOST).encode(), host="foreign.invalid")

    def test_other_methods_are_501_before_any_route(self):
        """hobnixd web checks the Host for GET, HEAD and POST only and forwards the rest: web-serve.py must refuse them all (#1429)"""
        for method in ("PUT", "DELETE", "PATCH", "OPTIONS", "TRACE", "PROPFIND"):
            for host in (None, "foreign.invalid"):
                with self.subTest(method=method, host=host):
                    r, _ = self.req(method, "/api/hello", host)
                    self.assertEqual(r.status, 501)

    def test_theme_and_favicon_per_accent(self):
        for accent, (theme, icon) in ACCENTS.items():
            self.target.stop()
            self.port = self.target.start(self.root, accent)
            with self.subTest(accent=accent):
                css = self.answer("/theme.css", 200, "text/css; charset=utf-8", ["no-store", "no-cache"])
                self.assertEqual(hashlib.sha256(css).hexdigest(), theme)
                svg = self.answer("/favicon.svg", 200, "image/svg+xml", ["no-store", "no-cache"])
                self.assertEqual(hashlib.sha256(svg).hexdigest(), icon)

    def test_recorded_answers_agree(self):
        """the recordings of the owner's server (none until the [metal] box of #1429 step 0 is done): same status and headers of the route"""
        names = sorted(os.listdir(FIXTURES)) if os.path.isdir(FIXTURES) else []
        for name in names:
            with open(os.path.join(FIXTURES, name), encoding="utf-8") as f:
                doc = json.load(f)
            r, _ =self.req(doc["method"], doc["path"], "foreign.invalid" if doc["foreign_host"] else None)
            with self.subTest(recording=name):
                self.assertEqual(r.status, doc["status"])
                for h in ("Content-Type", "Cache-Control", "X-Content-Type-Options", "Referrer-Policy"):
                    self.assertEqual(r.msg.get_all(h), doc["headers"].get(h), h)


if __name__ == "__main__":
    unittest.main(verbosity=1)
