#!/usr/bin/env python3
"""#1431 and #1432: the events, the live posts, the streams and the browser terminal, side by side (ADR 0037 rules 10, 19). Both real
servers run with the same settings, fake programs and state database: scripts/web-serve.py, and `hobnixd web` with the daemon's web socket
(the example web_test_daemon). Every case asks both the same and compares status, headers and body.
HS_WEB_HOBNIXD and HS_WEB_TEST_DAEMON name the two binaries. `hobnixd web` gets no web-serve.py to forward to, so a route that Rust does
not answer itself fails here."""
import base64
import getpass
import http.client
import importlib.util
import json
import os
import re
import shutil
import socket
import sqlite3
import subprocess
import sys
import tempfile
import time
import unittest

here = os.path.dirname(os.path.abspath(__file__))
scripts = os.path.join(here, "..", "scripts")
spec = importlib.util.spec_from_file_location("state_db", os.path.join(scripts, "state-db.py"))
sdb = importlib.util.module_from_spec(spec)
spec.loader.exec_module(sdb)

USER = getpass.getuser()
UNIT = "hs-bulk-sync.service"
RUST_ROUTES = ["skeleton", "signin", "reads", "changes", "events", "streams"]
FAKES = {
    # the sign-in of the local account
    "chkpwd": '[ "$(tr -d "\\0")" = pw ]',
    "hs": """case "$2 $3" in
  "jobs tail") printf 'line\\tone\\nstate\\tok\\nnext\\t2\\n' ;;
  "netmap counters") printf 'wan\\t100\\t10\\nbridge:br0\\t-\\t-\\n' ;;
  *) printf 'a\\tb\\n' ;;
esac""",
    "journalctl": "printf '{\"MESSAGE\":\"one\",\"__REALTIME_TIMESTAMP\":\"1700000000000000\",\"PRIORITY\":\"6\"}\\n'",
    "systemd-run": "printf 'shell ready\\n'; exec cat",
    "systemctl": "exit 0",
}
# what must be the same besides the status and the body
HEADERS = ("Content-Type", "Cache-Control", "Connection", "X-Accel-Buffering", "X-Content-Type-Options", "Referrer-Policy",
           "Content-Security-Policy", "Strict-Transport-Security", "Retry-After")


def picked(message):
    """the headers that must be the same"""
    return {h: message.get_all(h) or [] for h in HEADERS}


def as_rust(headers, path):
    """What `hobnixd web` sends where web-serve.py sends `headers`. The two servers differ in two places, stated here exactly, so that any
    other difference fails. With the terminal on, web-serve.py names the WebSocket of this host in `connect-src` of every answer, `hobnixd web`
    on its pages only (rust/hobnix-daemon/src/web/reply.rs). The job and log streams of `hobnixd web` also say `no-cache` after `no-store`."""
    want = dict(headers)
    want["Content-Security-Policy"] = [re.sub(r"connect-src 'self' wss://[^;]*", "connect-src 'self'", v) for v in want["Content-Security-Policy"]]
    if path.startswith(("/api/sys/jobs/stream/", "/api/logs/stream/")) and want["Content-Type"] == ["text/event-stream"]:
        want["Cache-Control"] = want["Cache-Control"] + ["no-cache"]
    return want


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


class Server:
    """one of the two, with its own folder for what it writes and the shared state database"""

    def __init__(self, kind, root, shared):
        self.kind, self.procs, self.port = kind, [], free_port()
        own = os.path.join(root, kind)
        os.makedirs(own)
        env = dict(shared, HS_WEB_PORT=str(self.port), HS_WEB_SESSION_FILE=os.path.join(own, "sessions.json"),
                   HS_RUN_DIR=own, HS_WEB_CACHE_FILE="", HS_WEB_PROBE_FILE="")
        self.log = open(os.path.join(own, "log"), "w+")
        if kind == "python":
            self.run([sys.executable, "-I", os.path.join(scripts, "web-serve.py")], env)
        else:
            # the daemon serves a group only while the setting names it; web-serve.py keeps its own, empty settings
            env["HS_SETTINGS_DIR"] = os.path.join(own, "settings")
            os.makedirs(env["HS_SETTINGS_DIR"])
            with open(os.path.join(env["HS_SETTINGS_DIR"], "webRustRoutes"), "w") as f:
                f.write(",".join(RUST_ROUTES) + "\n")
            env.update(HS_WEB_DAEMON_SOCKET=os.path.join(own, "web.sock"), HS_WEB_START_FILE=os.path.join(own, "start.json"),
                       HS_WEB_LEGACY_SOCKET=os.path.join(own, "no-web-serve.sock"))
            with open(env["HS_WEB_START_FILE"], "w") as f:
                json.dump({"host_name": "", "machine_name": "", "allowed_hosts": "", "local_domain": "",
                           "rust_routes": RUST_ROUTES}, f)
            self.run([os.environ["HS_WEB_TEST_DAEMON"]], env)
            self.wait(lambda: os.path.exists(env["HS_WEB_DAEMON_SOCKET"]))
            self.run([os.environ["HS_WEB_HOBNIXD"], "web"], env)
        self.wait(self.listens)
        status, _, body, headers = self.ask("POST", "/api/login", {"realm": "local", "user": USER, "password": "pw"}, signed=False)
        if status != 200:
            raise RuntimeError("%s: sign-in answered %d %s\n%s" % (kind, status, body, self.logged()))
        self.cookie = headers["Set-Cookie"].split(";")[0]
        self.csrf = json.loads(body)["csrf"]

    def run(self, argv, env):
        self.procs.append(subprocess.Popen(argv, env=env, stdout=self.log, stderr=self.log))

    def logged(self):
        self.log.seek(0)
        return self.log.read()[-3000:]

    def listens(self):
        try:
            socket.create_connection(("127.0.0.1", self.port), timeout=1).close()
            return True
        except OSError:
            return False

    def wait(self, ready):
        end = time.monotonic() + 15
        while not ready():
            if any(p.poll() is not None for p in self.procs) or time.monotonic() > end:
                raise RuntimeError("%s did not start:\n%s" % (self.kind, self.logged()))
            time.sleep(0.05)

    def stop(self):
        for p in self.procs:
            p.terminate()
        for p in self.procs:
            try:
                p.wait(timeout=10)
            except subprocess.TimeoutExpired:
                p.kill()
                p.wait(timeout=10)
        self.log.close()

    def headers(self, method, signed, extra):
        h = {"Host": "127.0.0.1:%d" % self.port}
        if method == "POST":
            h["Origin"] = "http://127.0.0.1:%d" % self.port
        if signed:
            h["Cookie"] = self.cookie
            if method == "POST":
                h["X-CSRF-Token"] = self.csrf
        h.update(extra or {})
        return {k: v for k, v in h.items() if v is not None}

    def open(self, method, path, body=None, signed=True, extra=None):
        c = http.client.HTTPConnection("127.0.0.1", self.port, timeout=20)
        h = self.headers(method, signed, extra)
        if body is not None:
            h["Content-Type"] = "application/json"
            body = body if isinstance(body, (str, bytes)) else json.dumps(body)
        c.request(method, path, body, h)
        return c, c.getresponse()

    def ask(self, method, path, body=None, signed=True, extra=None):
        c, r = self.open(method, path, body, signed, extra)
        data = r.read()
        c.close()
        return r.status, picked(r.msg), data.decode(), r.msg

    def frames(self, path, count, extra=None):
        """the head of a stream and its first `count` blocks (a block ends at an empty line); fewer when the stream ends"""
        c, r = self.open("GET", path, extra=extra)
        blocks, block = [], []
        while len(blocks) < count:
            line = r.readline()      # decodes the chunks `hobnixd web` sends; web-serve.py sends none
            if not line:
                break
            if line == b"\n":
                blocks.append(b"".join(block).decode())
                block = []
            else:
                block.append(line)
        c.close()
        return r.status, picked(r.msg), blocks


class SideBySide(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.root = tempfile.mkdtemp()
        cls.addClassCleanup(shutil.rmtree, cls.root, True)
        bin_dir, state, web = (os.path.join(cls.root, n) for n in ("bin", "state", "dist"))
        for d in (bin_dir, state, web, os.path.join(state, "settings")):
            os.makedirs(d)
        for name, script in FAKES.items():
            with open(os.path.join(bin_dir, name), "w") as f:
                f.write("#!/bin/sh\n%s\n" % script)
            os.chmod(os.path.join(bin_dir, name), 0o755)
        with open(os.path.join(cls.root, "shadow"), "w") as f:
            f.write("%s:x:1::::::\n" % USER)
        with open(os.path.join(cls.root, "passwd"), "w") as f:
            # who may connect to the daemon's socket, and the account the terminal's shell runs as
            f.write("hobnix-web:x:%d:%d::/:/bin/false\n%s:x:%d:%d::%s:/bin/sh\n" % (os.getuid(), os.getgid(), USER, os.getuid(), os.getgid(), cls.root))
        cls.db = os.path.join(state, "state.db")
        db = sqlite3.connect(cls.db)
        db.executescript(sdb.SCHEMA + sdb.LIVE_SCHEMA)
        for text in ("first", "second", "third"):
            db.execute("INSERT INTO events(time, kind, subject, text, source, level, payload) VALUES (1700000000, 'disk.test', 'sda', ?, 'disk', 'info', NULL)",
                       (text,))
        db.commit()
        db.close()
        shared = {
            "PATH": bin_dir + os.pathsep + os.environ.get("PATH", ""), "HS_WEB_HS": os.path.join(bin_dir, "hs"), "HS_SCRIPTS": scripts,
            "HS_STATE_DIR": state, "HS_STATE_DB": cls.db, "HS_SETTINGS_DIR": os.path.join(state, "settings"), "HS_TEST_PASSWD": os.path.join(cls.root, "passwd"),
            "HS_WEB_BIND": "127.0.0.1", "HS_WEB_ROOT": web, "HS_WEB_LOCAL_USER": USER, "HS_WEB_CHKPWD": os.path.join(bin_dir, "chkpwd"),
            "HS_WEB_SHADOW": os.path.join(cls.root, "shadow"), "HS_WEB_FAIL_DELAY": "0", "HS_WEB_TERMINAL": "1", "HS_WEB_QUIET": "1",
            "HS_LOCKED_MARKER": os.path.join(cls.root, "locked"), "HS_LIVE_SOCK": "",
        }
        cls.servers = []
        cls.addClassCleanup(lambda: [s.stop() for s in cls.servers])
        for kind in ("python", "rust"):
            cls.servers.append(Server(kind, cls.root, shared))

    def same(self, method, path, body=None, status=None, **kw):
        """both answer the same; `status` is what web-serve.py is expected to say, so that a case cannot pass by testing nothing"""
        python, rust = (s.ask(method, path, body, **kw)[:3] for s in self.servers)
        with self.subTest(method=method, path=path, body=body):
            if status is not None:
                self.assertEqual(python[0], status, python[2])
            self.assertEqual(rust, (python[0], as_rust(python[1], path), python[2]))
        return python

    def same_stream(self, path, count, extra=None, clean=lambda b: b):
        python, rust = (s.frames(path, count, extra) for s in self.servers)
        with self.subTest(path=path, extra=extra):
            self.assertEqual(python[0], 200)
            self.assertEqual((rust[0], rust[1], [clean(b) for b in rust[2]]), (python[0], as_rust(python[1], path), [clean(b) for b in python[2]]))
        return python[2]


class Events(SideBySide):
    def test_refusals(self):
        self.same("GET", "/api/events", signed=False, status=401)
        self.same("GET", "/api/events", extra={"Origin": "http://evil.example"}, status=403)
        self.same("GET", "/api/events?topics=a%20b", status=400)

    def test_replay_after_last_event_id(self):
        for last, want in (("1", "second"), ("99", "resync")):
            # retry, down (no collector runs), then the resync or the two rows after the first
            blocks = self.same_stream("/api/events?topics=", 3 if last == "99" else 4, extra={"Last-Event-ID": last})
            self.assertTrue(any(want in b for b in blocks), blocks)

    def test_a_counter_becomes_a_changed_frame(self):
        streams = [s.open("GET", "/api/events?topics=side-topic") for s in self.servers]
        time.sleep(2.5)      # both watchers have their baseline
        subprocess.run([sys.executable, "-I", os.path.join(scripts, "state-db.py"), "topic-bump", "live:side-topic"], check=True,
                       env={"HS_STATE_DB": self.db})
        got = []
        for connection, response in streams:
            while True:
                line = response.readline()
                self.assertTrue(line, "the stream ended without a changed frame")
                if line == b"event: changed\n":
                    got.append(response.readline())
                    break
            connection.close()
        self.assertEqual(got[1], got[0])

    def test_subscribe(self):
        self.same("POST", "/api/events/subscribe", {"sid": "abcdefgh9", "topics": "status"}, status=404)
        self.same("POST", "/api/events/subscribe", {"sid": "x", "topics": 5}, status=400)
        open_streams = [s.open("GET", "/api/events?topics=&sid=abcdefgh5") for s in self.servers]
        for _, response in open_streams:
            response.readline()
        self.same("POST", "/api/events/subscribe", {"sid": "abcdefgh5", "topics": "status,jobs"}, status=200)
        for connection, _ in open_streams:
            connection.close()


class LivePosts(SideBySide):
    POSTS = ("/api/live/refresh", "/api/live/sample", "/api/events/subscribe")

    def test_the_gate(self):
        for path in self.POSTS:
            self.same("POST", path, {}, signed=False, status=401)
            self.same("POST", path, {}, extra={"X-CSRF-Token": "wrong"}, status=403)
            self.same("POST", path, {}, extra={"Origin": "http://evil.example"}, status=403)
            self.same("POST", path, "not json", status=400)

    def test_refresh(self):
        self.same("POST", "/api/live/refresh", {"topic": "no-such-topic"}, status=400)
        self.same("POST", "/api/live/refresh", {}, status=400)
        self.same("POST", "/api/live/refresh", {"topic": "status"}, status=200)

    def test_sample(self):
        self.same("POST", "/api/live/sample", {"topic": "status", "ms": 40}, status=200)
        self.same("POST", "/api/live/sample", {"samples": [{"topic": "status", "ms": 1}]}, status=200)
        self.same("POST", "/api/live/sample", {"topic": "status", "ms": "soon"})
        self.same("POST", "/api/live/sample", {"samples": "none"})


class Streams(SideBySide):
    def test_job_stream(self):
        self.same("GET", "/api/sys/jobs/stream/" + UNIT, signed=False, status=401)
        self.same("GET", "/api/sys/jobs/stream/sshd.service", status=404)
        self.same("GET", "/api/sys/jobs/stream/%s?from=x" % UNIT, status=404)
        blocks = self.same_stream("/api/sys/jobs/stream/" + UNIT, 4)
        self.assertIn("event: end\ndata: {}\n", blocks)

    def test_log_stream(self):
        self.same("GET", "/api/logs/stream/system", signed=False, status=401)
        self.same("GET", "/api/logs/stream/system", extra={"Origin": "http://evil.example"}, status=403)
        self.same("GET", "/api/logs/stream/nothing")
        self.same_stream("/api/logs/stream/system", 3)

    def test_netmap_stream(self):
        self.same("GET", "/api/netmap/stream", signed=False, status=401)
        got = []
        for server in self.servers:      # pings may come before the first sample: compare the first data block
            connection, response = server.open("GET", "/api/netmap/stream")
            line = b""
            while not line.startswith(b"data: {\"t"):
                line = response.readline()
                self.assertTrue(line, "%s: the stream ended without a sample" % server.kind)
            got.append((response.status, picked(response.msg), re.sub(rb'"t": \d+', b'"t": 0', line)))
            connection.close()
        self.assertIn(b"bridge:br0", got[0][2])
        self.assertEqual(got[1], (got[0][0], as_rust(got[0][1], "/api/netmap/stream"), got[0][2]))


class Terminal(SideBySide):
    def ticket(self, server, target="host"):
        status, _, body, _ = server.ask("POST", "/api/terminal", {"target": target})
        self.assertEqual(status, 200, body)
        return json.loads(body)

    def test_ticket_rules(self):
        self.same("POST", "/api/terminal", {"target": "host"}, signed=False, status=401)
        self.same("POST", "/api/terminal", {"target": "host"}, extra={"X-CSRF-Token": "wrong"}, status=403)
        for body in ({"target": "../x"}, {"target": 5}, {}, "not json"):
            self.same("POST", "/api/terminal", body, status=400)
        python, rust = (self.ticket(s) for s in self.servers)
        self.assertEqual(sorted(rust), sorted(python))
        for ticket in (python["ticket"], rust["ticket"]):     # random, and not the same length: URL-safe base64 in Python, hex in Rust
            self.assertRegex(ticket, r"^[A-Za-z0-9_-]{32,}$")

    def upgrade(self, server, ticket, extra=None):
        h = {"Upgrade": "websocket", "Connection": "Upgrade", "Sec-WebSocket-Version": "13",
             "Sec-WebSocket-Key": base64.b64encode(b"0123456789abcdef").decode(), "Origin": "http://127.0.0.1:%d" % server.port}
        h.update(extra or {})
        return server.open("GET", "/api/terminal/ws?ticket=" + ticket, extra=h)

    def test_upgrade_refusals(self):
        self.same("GET", "/api/terminal/ws?ticket=" + "0" * 32)
        for change in ({"Origin": "http://evil.example"}, {"Sec-WebSocket-Version": "8"}, {"Cookie": None}):
            got = []
            for server in self.servers:
                connection, response = self.upgrade(server, self.ticket(server)["ticket"], change)
                got.append((response.status, response.read()))
                connection.close()
            with self.subTest(change=change):
                self.assertEqual(got[1], got[0])
        got = []
        for server in self.servers:
            connection, response = self.upgrade(server, "0" * 32)
            got.append((response.status, response.read()))
            connection.close()
        self.assertEqual(got[1], got[0])

    def test_upgrade_and_the_first_output(self):
        got = []
        for server in self.servers:
            connection, response = self.upgrade(server, self.ticket(server)["ticket"])
            head = (response.status, response.getheader("Upgrade"), response.getheader("Sec-WebSocket-Accept"))
            out = b""
            while b"shell ready" not in out:
                try:
                    chunk = response.fp.read1(4096)
                except TimeoutError:
                    self.fail("%s: no output, got %r\n%s" % (server.kind, out, server.logged()))
                self.assertTrue(chunk, "%s closed the terminal: %r" % (server.kind, out))
                out += chunk
            got.append(head)
            response.close()
            connection.close()
        self.assertEqual(got[0][0], 101)
        self.assertEqual(got[1], got[0])

if __name__ == "__main__":
    unittest.main(verbosity=1)
