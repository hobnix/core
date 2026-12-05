#!/usr/bin/env python3
"""sessions.json between hobnixd and web-serve.py (#1430 step 4, ADR 0037 rule 13): tests/fixtures/web-signin/sessions.json is what
hobnixd writes (rust/hobnix-daemon/src/web_socket/auth/session_file.rs checks that it writes exactly these rows and loads them back).
Here web-serve.py in reader mode takes those sessions, and a file web-serve.py writes has the keys and types of that file."""
import importlib.util
import json
import os
import shutil
import tempfile
import unittest

here = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("web_serve", os.path.join(here, "..", "scripts", "web-serve.py"))
ws = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ws)
SHARED = os.path.join(here, "fixtures", "web-signin", "sessions.json")
VECTORS = os.path.join(here, "fixtures", "web-signin", "vectors.json")
FP = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08"


def shared_rows():
    with open(SHARED, encoding="utf-8") as f:
        return json.load(f)


class SessionFile(unittest.TestCase):
    def setUp(self):
        with open(VECTORS, encoding="utf-8") as f:
            self.local, self.domain = (v["token"] for v in json.load(f)["session"][:2])
        self.cfg = ws.Config()
        # the rows of the file are from 2023: no idle or age limit ends them here
        self.cfg.idle = self.cfg.max_age = 10 ** 12
        self.cfg.session_file = os.path.join(tempfile.mkdtemp(), "sessions.json")

    def sessions(self, readonly, fp=FP):
        self.cfg.sessions_readonly = readonly
        s = ws.Sessions(self.cfg)
        s.fp_of = lambda user, fresh=False: fp
        return s

    def test_python_reads_the_file_of_the_daemon(self):
        shutil.copyfile(SHARED, self.cfg.session_file)
        s = self.sessions(True)
        local, domain = s.get(self.local, False), s.get(self.domain, False)
        self.assertEqual((local["user"], local["realm"], local["role"]), ("adminuser", "local", "admin"))
        self.assertEqual((domain["user"], domain["realm"], domain["role"]), ("anna", "domain", "viewer"))
        self.assertEqual(sorted(r["id"] for r in s.listing(self.local)), sorted(ws._h(t)[:16] for t in (self.local, self.domain)))
        self.assertIsNone(s.get("not-a-session", False))

    def test_a_changed_local_password_ends_the_daemons_local_session(self):
        shutil.copyfile(SHARED, self.cfg.session_file)
        s = self.sessions(True, fp="another")
        self.assertIsNone(s.get(self.local, False))
        self.assertIsNotNone(s.get(self.domain, False))

    def test_python_writes_what_the_daemon_loads(self):
        # the daemon loads the shared file (the Rust test); a file of web-serve.py has the same keys with the same types
        s = self.sessions(False)
        local = ws._h(s.create("adminuser", "local", "192.168.1.5", "Firefox"))
        domain = ws._h(s.create("anna", "domain", "10.0.0.2", "Edge", role="viewer"))
        with open(self.cfg.session_file, encoding="utf-8") as f:
            written = json.load(f)
        shape = lambda row: {k: type(v).__name__ for k, v in row.items()}
        want = list(shared_rows().values())
        self.assertEqual([shape(written[local]), shape(written[domain])], [shape(r) for r in want])


if __name__ == "__main__":
    unittest.main()
