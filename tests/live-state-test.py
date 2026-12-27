#!/usr/bin/env python3
"""scripts/live_state.py and scripts/live-collect.py with an in-memory stand-in of the state database store and a stub run (no database, no processes)."""
import importlib.util
import io
import json
import os
import re
import shlex
import tempfile
import threading
import time
import unittest
import unittest.mock

here = os.path.dirname(os.path.abspath(__file__))
scripts = os.path.join(here, "..", "scripts")
import sys
sys.path.insert(0, scripts)
import live_state as ls
import hs_ext

spec = importlib.util.spec_from_file_location("live_collect", os.path.join(scripts, "live-collect.py"))
lc = importlib.util.module_from_spec(spec)
spec.loader.exec_module(lc)


class FakeResp:
    """The DbStore of the collector (get/put/fail/delete/beat/counters) in memory. `data` holds the documents as hs:v1:<topic> -> JSON {ts, gen, rc,
    out, err, ts_err, ttl, src}: the shape the tests below read and seed; docs() is what live_state.db_read returns for it."""

    def __init__(self, hb=None):
        self.data, self.published, self.hb, self.seen = {}, [], hb, None

    def get(self, topic):
        raw = self.data.get("hs:v1:" + topic)
        if raw is None:
            return None
        d = json.loads(raw)
        return {"payload": d.get("out"), "rc": d.get("rc"), "err": d.get("err"), "gen": d.get("gen", 0), "updated": d.get("ts"), "ts_err": d.get("ts_err")}

    def put(self, topic, out, rc, ms, src, ttl, now):
        old = json.loads(self.data.get("hs:v1:" + topic) or "{}")
        gen = int(old.get("gen", 0)) + 1
        self.data["hs:v1:" + topic] = json.dumps({"ts": now, "gen": gen, "rc": rc, "out": out, "err": None, "ts_err": None, "src": src, "ttl": ttl})
        self.published.append(("changed", "%s %d" % (topic, gen)))
        return gen

    def fail(self, topic, rc, ms, err, src, ttl, now):
        old = json.loads(self.data.get("hs:v1:" + topic) or "{}")
        self.data["hs:v1:" + topic] = json.dumps({"ts": old.get("ts"), "gen": old.get("gen", 0), "rc": rc, "out": old.get("out", ""), "err": err,
                                                  "ts_err": now, "src": src, "ttl": ttl})

    def delete(self, topic):
        self.data.pop("hs:v1:" + topic, None)

    def beat(self, every, read):
        pass

    def counters(self):
        return {}

    def docs(self):
        docs = {}
        for k, v in self.data.items():
            d = json.loads(v)
            docs[k[len("hs:v1:"):]] = {"out": d.get("out"), "rc": d.get("rc"), "gen": d.get("gen"), "ts": d.get("ts"), "err": d.get("err"),
                                       "ts_err": d.get("ts_err"), "ttl": d.get("ttl"), "src": d.get("src")}
        return docs, self.hb

    def close(self):
        pass


class Collect(unittest.TestCase):
    rows = [("status", ["status"], 15, "run"), ("slow", ["slow"], 60, "skip")]

    def make(self, results):
        calls = []

        def run(words):
            calls.append(words)
            return results.pop(0)
        st = FakeResp()
        return lc.Collector(st, run=run, topic_rows=self.rows), st, calls

    def test_success_sets_the_document_and_counts_it(self):
        c, st, _ = self.make([(0, "ok\n", ""), (0, "ok2\n", "")])
        self.assertTrue(c.collect("status", ["status"]))
        d = json.loads(st.data["hs:v1:status"])
        self.assertEqual((d["gen"], d["rc"], d["out"], d["err"]), (1, 0, "ok\n", None))
        c.collect("status", ["status"])
        self.assertEqual(json.loads(st.data["hs:v1:status"])["gen"], 2)
        self.assertEqual(st.published, [("changed", "status 1"), ("changed", "status 2")])

    def test_identical_output_keeps_gen_and_does_not_publish(self):
        S = "same\n"
        c, st, _ = self.make([(0, S, ""), (0, S, ""), (0, S, ""), (1, S, "e"), (1, S, "e")])
        self.assertTrue(c.collect("status", ["status"]))
        ts1 = json.loads(st.data["hs:v1:status"])["ts"]
        self.assertFalse(c.collect("status", ["status"]))
        self.assertFalse(c.collect("status", ["status"]))
        d = json.loads(st.data["hs:v1:status"])
        self.assertEqual(d["gen"], 1)
        self.assertEqual(d["ts"], ts1)     # an unchanged answer writes nothing: its time is the time of the change (the heartbeat says it was checked)
        self.assertEqual(len(st.published), 1)
        # a changed rc with the same text counts as different
        self.assertTrue(c.collect("status", ["status"]))
        self.assertEqual(json.loads(st.data["hs:v1:status"])["gen"], 2)
        self.assertFalse(c.collect("status", ["status"]))
        self.assertEqual(len(st.published), 2)

    def test_output_back_after_an_error_counts_as_different(self):
        c, st, _ = self.make([(0, "good", ""), (2, "", "boom"), (0, "good", "")])
        c.collect("status", ["status"])
        c.collect("status", ["status"])
        self.assertTrue(c.collect("status", ["status"]))
        d = json.loads(st.data["hs:v1:status"])
        self.assertEqual((d["gen"], d["err"]), (2, None))

    def test_nonzero_with_output_counts_as_data(self):
        c, st, _ = self.make([(1, "partial", "boom")])
        self.assertTrue(c.collect("status", ["status"]))
        self.assertEqual(json.loads(st.data["hs:v1:status"])["rc"], 1)

    def test_document_has_src_and_ttl(self):
        c, st, _ = self.make([(0, "a", ""), (0, "a", ""), (2, "", "x")])
        c.collect("status", ["status"])
        d = json.loads(st.data["hs:v1:status"])
        self.assertEqual((d["src"], d["ttl"]), ("status", 45))      # 3 x interval 15
        c.info = {"status": {"ttl": 600}}
        c.collect("status", ["status"])       # identical read: nothing is written, not even a new ttl
        d2 = json.loads(st.data["hs:v1:status"])
        self.assertEqual((d2["gen"], d2["out"], d2["ttl"]), (1, "a", 45))
        c.collect("status", ["status"])
        d3 = json.loads(st.data["hs:v1:status"])
        self.assertEqual((d3["src"], d3["ttl"], d3["out"]), ("status", 600, "a"))      # a failed read writes the current ones, the data stays

    def test_identical_read_of_an_old_document_writes_nothing(self):
        c, st, _ = self.make([(0, "a", "")])
        st.data["hs:v1:status"] = json.dumps({"ts": 1.0, "gen": 3, "rc": 0, "out": "a", "err": None, "ts_err": None})
        self.assertFalse(c.collect("status", ["status"]))
        d = json.loads(st.data["hs:v1:status"])
        self.assertEqual((d["gen"], d["out"], d["ts"], st.published), (3, "a", 1.0, []))

    def test_failure_keeps_data_and_sets_err(self):
        c, st, _ = self.make([(0, "good", ""), (2, "", "x" * 300)])
        c.collect("status", ["status"])
        old = json.loads(st.data["hs:v1:status"])
        self.assertFalse(c.collect("status", ["status"]))
        d = json.loads(st.data["hs:v1:status"])
        self.assertEqual((d["out"], d["ts"], d["gen"]), ("good", old["ts"], 1))
        self.assertEqual(len(d["err"]), 200)
        self.assertGreaterEqual(d["ts_err"], d["ts"])
        self.assertEqual(len(st.published), 1)

    def test_failing_collector_keeps_last_good_and_emits_once(self):
        events = []
        res = [(0, "good", ""), (1, "", "boom"), (1, "", "boom"), (124, "", "timeout after 90 s"), (0, "better", "")]
        st = FakeResp()
        c = lc.Collector(st, run=lambda w: res.pop(0), topic_rows=self.rows, emit=lambda *a: events.append(a))
        key = "hs:v1:status"
        c.collect("status", ["status"])
        good = json.loads(st.data[key])
        self.assertIsNone(good["err"])
        c.collect("status", ["status"])
        d = json.loads(st.data[key])
        self.assertEqual((bool(d["err"]), d["out"], d["ts"], d["gen"]), (True, "good", good["ts"], 1))      # stale: the last good data and the failure
        c.collect("status", ["status"])
        c.collect("status", ["status"])
        self.assertEqual([e[0] for e in events], ["live.collector-failed"])      # one event for three failed runs
        self.assertEqual(events[0][1], "status")
        self.assertTrue(c.collect("status", ["status"]))
        d = json.loads(st.data[key])
        self.assertEqual((d["out"], d["err"], d["ts_err"]), ("better", None, None))
        self.assertEqual([e[0] for e in events], ["live.collector-failed", "live.collector-recovered"])

    def test_never_read_topic_is_error_not_stale(self):
        events = []
        c, st, _ = self.make([(3, "", "no")])
        c.emit = lambda *a: events.append(a)
        c.collect("status", ["status"])
        d = json.loads(st.data["hs:v1:status"])
        self.assertEqual((bool(d["err"]), d["ts"], d["out"]), (True, None, ""))      # error: never read
        self.assertEqual(len(events), 1)

    def test_locked_skip_runs_nothing(self):
        marker = os.path.join(tempfile.mkdtemp(), "locked")
        open(marker, "w").close()
        os.environ["HS_LOCKED_MARKER"] = marker
        try:
            c, st, calls = self.make([(0, "x", ""), (0, "y", "")])
            self.assertFalse(c.collect("slow", ["slow"], "skip"))
            self.assertEqual(calls, [])
            self.assertTrue(c.collect("status", ["status"], "run"))
        finally:
            del os.environ["HS_LOCKED_MARKER"]

    def test_refresh_wakes_the_right_topic(self):
        c, _, _ = self.make([])
        c.refresh("slow")
        self.assertTrue(c.events["slow"].is_set())
        c.refresh("*")
        self.assertTrue(c.events["status"].is_set())


class Coalesce(unittest.TestCase):
    """a burst of refreshes of one topic is one read (beta.1 read state-history again and again); a group `any` wake waits longer"""

    def make(self, groups):
        rows = [(n, [n], 300, "run") for n in groups]
        calls = []

        def run(words):
            calls.append(words[0])
            return 0, "%s %d\n" % (words[0], len(calls)), ""
        c = lc.Collector(FakeResp(), run=run, topic_rows=rows, topic_info={n: {"cap": None, "groups": g} for n, g in groups.items()}, topic_needs={})
        return c, calls

    def run_loop(self, c, topic, secs):
        t = threading.Thread(target=c.loop, args=(topic, [topic], 300, "run"), daemon=True)
        t.start()
        time.sleep(secs)
        c.stop.set()
        c.events[topic].set()
        t.join(3)

    def test_burst_is_one_read(self):
        c, calls = self.make({"hist": {"disks"}})
        c.min_gap = 0.4

        def burst():
            time.sleep(0.15)                      # the first read is done, the topic sleeps
            for _ in range(20):
                c.refresh("hist")
                c.refresh("@disks")
                time.sleep(0.01)
        b = threading.Thread(target=burst)
        b.start()
        self.run_loop(c, "hist", 1.0)
        b.join()
        self.assertEqual(calls, ["hist", "hist"])          # the first read, then ONE for the 40 refreshes

    def test_any_wake_waits_for_any_gap_but_own_group_does_not(self):
        c, calls = self.make({"st": {"any"}})
        c.min_gap, c.any_gap = 0, 30
        t = threading.Thread(target=c.loop, args=("st", ["st"], 300, "run"), daemon=True)
        t.start()
        time.sleep(0.2)
        c.refresh("@docker")                               # `any` only: held back by any_gap
        time.sleep(0.3)
        self.assertEqual(calls, ["st"])
        c.refresh("st")                                    # asked for by name: not held back by any_gap
        time.sleep(0.3)
        c.stop.set()
        c.events["st"].set()
        t.join(3)
        self.assertEqual(calls, ["st", "st"])

    def test_refresh_log_counts_the_queued(self):
        c, _ = self.make({"a": {"x"}})
        with unittest.mock.patch.object(lc, "log") as lg:
            c.refresh("a")
            c.refresh("a")
        self.assertEqual(lg.call_count, 1)                 # the second one woke nothing new: no line


class Load(unittest.TestCase):
    """the collector cannot burn a core by itself: no self-triggering loop, a duty cycle per topic, a budget for all reads (#1008)"""

    def make(self, run, interval=0.05, names=("a",)):
        rows = [(n, [n], interval, "run") for n in names]
        c = lc.Collector(FakeResp(), run=run, topic_rows=rows, topic_info={n: {"cap": None, "groups": {"g"}} for n in names}, topic_needs={})
        return c

    def spin(self, c, secs, topic="a"):
        t = threading.Thread(target=c.loop, args=(topic, [topic], c.rows[0][2], "run"), daemon=True)
        t.start()
        time.sleep(secs)
        c.stop.set()
        c.events[topic].set()
        t.join(3)

    def test_a_read_that_asks_for_itself_again_is_no_loop(self):
        """a topic whose read emits a change that refreshes the same topic (an event feedback) is read once per min_gap, not as fast as it can"""
        calls = []
        box = {}

        def run(words):
            calls.append(time.time())
            box["c"].refresh("a")                     # the read counts a change that wakes the topic again
            return 0, "x %d\n" % len(calls), ""
        c = box["c"] = self.make(run, interval=60)
        c.min_gap, c.duty = 0.3, 0
        self.spin(c, 1.6)
        self.assertGreaterEqual(len(calls), 3)
        self.assertLessEqual(len(calls), 7)         # 1.6 s / 0.3 s gap + the first read; unbounded it would be thousands
        gaps = [b - a for a, b in zip(calls, calls[1:])]
        self.assertGreaterEqual(min(gaps), 0.25)

    def test_duty_cycle_spaces_a_slow_read(self):
        """a read that takes 50 ms with a 50 ms interval is repeated at most every 10 x 50 ms"""
        calls = []

        def run(words):
            calls.append(1)
            time.sleep(0.05)
            return 0, "y\n", ""
        c = self.make(run, interval=0.05)
        c.duty = 10
        self.spin(c, 2.0)
        self.assertLessEqual(len(calls), 6)         # without the duty cycle: ~20
        c2 = self.make(run, interval=0.05)
        calls.clear()
        c2.duty, c2.budget = 0, 1000
        self.spin(c2, 1.0)
        self.assertGreaterEqual(len(calls), 8)      # the stand-in without both: the old behaviour

    def test_budget_stretches_the_timed_intervals(self):
        c = self.make(lambda w: (0, "z\n", ""))
        c.budget = 0.5
        self.assertEqual(c.stretch(), 1.0)
        now = time.time()
        c.busy_log.extend([(now, 60.0)])            # a core busy for the whole look-back
        self.assertAlmostEqual(c.stretch(), 2.0, places=1)
        c.busy_log.extend([(now, 6000.0)])
        self.assertEqual(c.stretch(), 10.0)

    def test_stats_file_counts_reads_per_topic(self):
        c = self.make(lambda w: (0, "z\n", ""), names=("a", "b"))
        for _ in range(3):
            c.collect("a", ["a"])
        c.collect("b", ["b"])
        with tempfile.TemporaryDirectory() as d:
            with unittest.mock.patch.dict(os.environ, {"HS_LIVE_LOAD_FILE": os.path.join(d, "load.json")}):
                c.write_stats()
            doc = json.load(open(os.path.join(d, "load.json"), encoding="utf-8"))
        self.assertEqual((doc["reads"], doc["topics"]["a"]["reads"], doc["topics"]["b"]["reads"]), (4, 3, 1))
        self.assertIn("cpu_s", doc)

    def test_a_loop_is_said_once(self):
        c = self.make(lambda w: (0, "z\n", ""), interval=30)
        c.window = 60.0
        with unittest.mock.patch.object(lc, "log") as lg:
            for _ in range(200):
                c.collect("a", ["a"])
        said = [x for x in lg.call_args_list if "a loop?" in x[0][0]]
        self.assertEqual(len(said), 1)


class Needs(unittest.TestCase):
    """dependency graph and waves (#153)"""

    def make(self, edges, run=None, names=None):
        names = names or sorted({k for k in edges} | {n for v in edges.values() for n in v})
        rows = [(n, [n], 30, "run") for n in names]
        calls = []
        count = {}

        def default(words):
            count[words[0]] = count.get(words[0], 0) + 1
            return 0, "%s %d\n" % (words[0], count[words[0]]), ""
        inner = run or default

        def wrapped(words):
            calls.append(words[0])
            return inner(words)
        c = lc.Collector(FakeResp(), run=wrapped, topic_rows=rows, topic_info={n: {"cap": None, "groups": set()} for n in names},
                         topic_needs=edges)
        c.min_gap = 0
        return c, calls

    def test_every_topic_web_serve_maps_has_a_row(self):
        with open(os.path.join(scripts, "web-serve.py"), encoding="utf-8") as f:
            mapped = set(re.findall(r'"topic": "([a-z0-9-]+)"', f.read()))
        known = {t[0] for t in ls.topics(os.path.join(scripts, "lib", "live-topics.tsv"))}
        self.assertTrue(mapped)
        self.assertEqual(sorted(mapped - known), [])

    def test_real_table_is_clean(self):
        own = os.path.join(scripts, "lib", "live-topics.tsv")
        self.assertEqual(ls.graph(ls.topic_needs(own), {t[0] for t in ls.topics(own)})[2], [])
        self.assertEqual(ls.topic_needs(own)["services-routes"], ("services-list",))
        self.assertEqual(ls.topic_needs(own)["status"], ())

    def test_graph_rejects(self):
        order, clean, problems = ls.graph({"a": ("nosuch",), "b": ("b",)}, {"a", "b"})
        self.assertEqual(sorted(problems), ["topic a needs unknown topic nosuch", "topic b needs itself"])
        self.assertEqual((clean["a"], clean["b"], order), ((), (), ["a", "b"]))
        order, clean, problems = ls.graph({"a": ("b",), "b": ("a",), "c": ("a",), "d": ()}, {"a", "b", "c", "d"})
        self.assertEqual(problems, ["dependency cycle among: a, b, c"])
        self.assertEqual(clean, {"a": (), "b": (), "c": (), "d": ()})
        self.assertEqual(sorted(order), ["a", "b", "c", "d"])

    def test_chain(self):
        c, calls = self.make({"b": ("a",), "c": ("b",)})
        self.assertEqual(c.wave({"a"}), ["b", "c"])
        self.assertEqual(calls, ["b", "c"])

    def test_diamond_reads_d_once_and_last(self):
        c, calls = self.make({"b": ("a",), "c": ("a",), "d": ("b", "c")})
        self.assertEqual(c.wave({"a"}), ["b", "c", "d"])
        self.assertEqual(calls.count("d"), 1)
        self.assertEqual(calls[-1], "d")

    def test_only_a_new_gen_spreads(self):
        c, calls = self.make({"b": ("a",), "c": ("b",)}, run=lambda w: (0, "same\n", ""))
        self.assertTrue(c.collect("b", ["b"]))
        self.assertFalse(c.collect("b", ["b"]))        # identical read: no new gen
        calls.clear()
        self.assertEqual(c.wave({"a"}), ["b"])         # b read, identical, so c is not read
        c.changed("x")
        self.assertEqual(c.pending, set())
        c.changed("a")
        self.assertEqual(c.pending, {"a"})

    def test_loop_does_not_queue_on_identical_read(self):
        c, _ = self.make({"b": ("a",)}, run=lambda w: (0, "same\n", ""))
        c.collect("a", ["a"])
        seen = []
        c.changed = seen.append
        t = threading.Thread(target=c.loop, args=("a", ["a"], 60, "run"), daemon=True)
        t.start()
        import time
        time.sleep(0.3)
        c.stop.set()
        c.events["a"].set()
        t.join(2)
        self.assertEqual(seen, [])

    def test_error_in_a_changes_nothing(self):
        outs = [(0, "ok\n", ""), (1, "", "boom")]
        c, calls = self.make({"b": ("a",)}, run=lambda w: outs.pop(0) if w[0] == "a" else (0, "b\n", ""))
        c.collect("b", ["b"])
        before = c.db.data["hs:v1:b"]
        self.assertTrue(c.collect("a", ["a"]))
        self.assertFalse(c.collect("a", ["a"]))        # failed: not a new gen, no wave
        self.assertEqual(c.db.data["hs:v1:b"], before)
        self.assertIsNone(json.loads(c.db.data["hs:v1:b"])["err"])

    def test_error_in_b_inside_a_wave(self):
        state = {"n": 0}

        def run(w):
            if w[0] == "b":
                state["n"] += 1
                return (0, "good\n", "") if state["n"] == 1 else (1, "", "boom")
            return 0, "c\n", ""
        c, calls = self.make({"b": ("a",), "c": ("b",)}, run=run)
        self.assertEqual(c.wave({"a"}), ["b", "c"])
        calls.clear()
        self.assertEqual(c.wave({"a"}), ["b"])
        doc = json.loads(c.db.data["hs:v1:b"])
        self.assertEqual((bool(doc["err"]), doc["out"]), (True, "good\n"))

    def test_min_gap_waits_and_a_burst_is_one_wave(self):
        import time
        c, calls = self.make({"b": ("a",)})
        c.min_gap = 0.2
        c.last_read["b"] = time.time()
        t0 = time.time()
        self.assertEqual(c.wave({"a"}), ["b"])
        self.assertGreaterEqual(time.time() - t0, 0.15)
        c.changed("a")
        c.changed("a")
        self.assertEqual(c.pending, {"a"})

    def test_bad_min_gap_env(self):
        for v, want in (("x", 5.0), ("-1", 5.0), ("0", 0.0), ("2.5", 2.5)):
            with unittest.mock.patch.dict(os.environ, {"HS_LIVE_MIN_GAP": v}):
                c = lc.Collector(FakeResp(), topic_rows=[], topic_info={}, topic_needs={})
            self.assertEqual(c.min_gap, want)

    def test_group_refresh_still_works(self):
        rows = [("a", ["a"], 30, "run"), ("b", ["b"], 30, "run")]
        info = {"a": {"cap": None, "groups": {"disks"}}, "b": {"cap": None, "groups": {"shares"}}}
        c = lc.Collector(FakeResp(), run=lambda w: (0, "x", ""), topic_rows=rows, topic_info=info, topic_needs={"b": ("a",)})
        c.refresh("@disks")
        self.assertTrue(c.events["a"].is_set())
        self.assertFalse(c.events["b"].is_set())


class Groups(unittest.TestCase):
    rows = [("a", ["a"], 15, "run"), ("b", ["b"], 15, "run"), ("c", ["c"], 15, "run"), ("d", ["d"], 15, "run")]
    info = {"a": {"cap": None, "groups": {"disks"}}, "b": {"cap": None, "groups": {"any"}},
            "c": {"cap": None, "groups": {"shares", "disks"}}, "d": {"cap": "nosuchcap", "groups": {"disks"}}}

    def make(self, run=None, **kw):
        return lc.Collector(FakeResp(), run=run or (lambda w: (0, "x", "")), topic_rows=self.rows, topic_info=self.info, **kw)

    def set_of(self, c):
        return sorted(t for t, ev in c.events.items() if ev.is_set())

    def test_group_wakes_its_topics_and_any(self):
        c = self.make()
        c.refresh("@disks")
        self.assertEqual(self.set_of(c), ["a", "b", "c", "d"])
        c = self.make()
        c.refresh("@shares")
        self.assertEqual(self.set_of(c), ["b", "c"])
        c = self.make()
        c.refresh("@nothing")
        self.assertEqual(self.set_of(c), ["b"])

    def test_named_event_wakes_exactly_its_topics(self):
        """D12: event:<kind> wakes the topics event-topics.tsv lists (hard, no `any` wake), and fewer than the group it replaces."""
        rows, info = ls.topics(), ls.topic_info()
        c = lc.Collector(FakeResp(), run=lambda w: (0, "x", ""), topic_rows=rows, topic_info=info)
        c.refresh("event:ct.started")
        want = sorted(t for t in ls.event_topics()["ct.started"] if t in c.events)
        self.assertEqual(self.set_of(c), want)
        self.assertTrue(c.soft == set())
        g = lc.Collector(FakeResp(), run=lambda w: (0, "x", ""), topic_rows=rows, topic_info=info)
        g.leases = {"*": float("inf")}      # a page is open: a group wake passes idle topics by without one (tests/live-demand-test.py)
        g.refresh("@instances")
        self.assertLess(len(self.set_of(c)), len(self.set_of(g)))

    def test_area_event_asks_like_its_group(self):
        """area.<name> lists the group @<name>: the same hard and soft (`any`) wake as the group, so the registry flags can resolve through the table."""
        rows, info = ls.topics(), ls.topic_info()
        a = lc.Collector(FakeResp(), run=lambda w: (0, "x", ""), topic_rows=rows, topic_info=info)
        a.refresh("event:area.disks")
        g = lc.Collector(FakeResp(), run=lambda w: (0, "x", ""), topic_rows=rows, topic_info=info)
        g.refresh("@disks")
        self.assertEqual(self.set_of(a), self.set_of(g))
        self.assertEqual(a.soft, g.soft)

    def test_unknown_named_event_falls_back_to_system(self):
        rows, info = ls.topics(), ls.topic_info()
        c = lc.Collector(FakeResp(), run=lambda w: (0, "x", ""), topic_rows=rows, topic_info=info)
        c.refresh("event:no.such-kind")
        s = lc.Collector(FakeResp(), run=lambda w: (0, "x", ""), topic_rows=rows, topic_info=info)
        s.refresh("@system")
        self.assertEqual(self.set_of(c), self.set_of(s))

    def test_system_groups_wake_the_system_topics(self):
        rows, info = ls.topics(), ls.topic_info()
        c = lc.Collector(FakeResp(), run=lambda w: (0, "x", ""), topic_rows=rows, topic_info=info)
        c.leases = {"*": float("inf")}      # a page is open: a group wake passes idle topics by without one (tests/live-demand-test.py)
        c.refresh("@jobs")
        woken = self.set_of(c)
        for t in ("jobs-running", "jobs-list", "deck", "status", "live", "health-next", "setup-list"):
            self.assertIn(t, woken)
        for t in ("ups", "hardware", "ssh-keys", "pool-info-bulk"):
            self.assertNotIn(t, woken)
        c = lc.Collector(FakeResp(), run=lambda w: (0, "x", ""), topic_rows=rows, topic_info=info)
        c.leases = {"*": float("inf")}      # a page is open: a group wake passes idle topics by without one (tests/live-demand-test.py)
        c.refresh("@security")
        self.assertIn("ssh-keys", self.set_of(c))
        self.assertIn("config-list", self.set_of(c))

    def test_exact_name_and_all(self):
        c = self.make()
        c.refresh("a")
        self.assertEqual(self.set_of(c), ["a"])
        c.refresh("*")
        self.assertEqual(len(self.set_of(c)), 4)

    def test_cap_off_topic_is_not_run(self):
        calls = []
        c = self.make(run=lambda w: calls.append(w) or (0, "x", ""))
        ls._CAP_CACHE["nosuchcap"] = (__import__("time").time(), False)
        try:
            self.assertFalse(c.collect("d", ["d"]))
            self.assertEqual((calls, c.db.data), ([], {}))
            self.assertTrue(c.collect("a", ["a"]))
        finally:
            ls._CAP_CACHE.clear()

    def test_semaphore_limits_parallel_reads(self):
        import time
        state = {"now": 0, "max": 0}
        lk = threading.Lock()

        def run(words):
            with lk:
                state["now"] += 1
                state["max"] = max(state["max"], state["now"])
            time.sleep(0.05)
            with lk:
                state["now"] -= 1
            return 0, "x", ""
        os.environ["HS_LIVE_PARALLEL"] = "2"
        try:
            c = self.make(run=run)
        finally:
            del os.environ["HS_LIVE_PARALLEL"]
        ts = [threading.Thread(target=c.collect, args=(t, [t])) for t in "aabbcc"]
        for t in ts:
            t.start()
        for t in ts:
            t.join()
        self.assertLessEqual(state["max"], 2)
        self.assertGreaterEqual(state["max"], 1)


SYSTEM_TOPICS = {'deck': 5, 'jobs-running': 10, 'jobs-list': 30, 'health-next': 30, 'health-list': 60, 'health-info': 60, 'hardware': 15, 'ups': 30, 'system-updates': 60, 'system-config': 300, 'setup-list': 30, 'config-list': 60, 'parts-list': 60, 'node-list': 30, 'ssh-keys': 60, 'expiry': 300, 'notify-channels': 60, 'notify-providers': 3600}

PAGE_TOPICS = {
    'incident-state': (['incident', 'state'], 10, 'run', None, {'disks', 'instances', 'system'}),
    'release-show': (['release', 'show'], 10, 'skip', None, {'system'}),
    'testlab-results': (['testlab', 'results'], 15, 'run', 'testlab', {'system'}),
}
INSTANCE_TOPICS = {
    'ct-list': (['ct', 'list'], 10, 'skip', 'incus', {'instances', 'shares', 'network'}),
    'netmap': (['netmap', 'topology'], 10, 'skip', None, {'instances', 'network'}),
    'iso-list': (['iso', 'list'], 10, 'skip', 'incus', {'instances'}),
    'ct-pools': (['ct', 'pools'], 15, 'skip', 'incus', {'instances'}),
    'ct-profiles': (['ct', 'profiles'], 120, 'skip', 'incus', {'instances', 'network', 'system'}),
    'services-list': (['services', 'list'], 30, 'skip', None, {'instances', 'network'}),
    'services-app': (['services', 'app'], 30, 'skip', None, {'instances', 'network'}),
    'services-routes': (['services', 'routes'], 30, 'skip', None, {'instances', 'network'}),
    'services-local-routes': (['services', 'local-routes'], 30, 'skip', 'gateway', {'instances', 'network', 'system'}),
    'services-tiles': (['services', 'tiles'], 60, 'skip', 'dashboard', {'instances', 'network'}),
    'services-stats': (['services', 'stats'], 30, 'skip', 'dashboard', {'network'}),
}

APP_TOPICS = {
    'pkg-market': (['pkg', 'market'], 120, 'skip', None, {'system', 'instances'}),
    'pkg-states': (['pkg', 'states'], 120, 'skip', None, {'system', 'instances'}),
    'apps-list': (['apps', 'list'], 120, 'skip', None, {'system', 'instances'}),
    'apps-health': (['apps', 'health'], 60, 'skip', None, {'instances', 'system'}),
    'pkg-repos': (['pkg', 'repos'], 300, 'run', None, {'system'}),
    'pkg-index': (['pkg', 'index'], 300, 'run', None, {'system'}),
    'recipes-list': (['recipes', 'list'], 60, 'skip', 'incus', {'instances', 'system'}),
    'recipes-versions': (['recipes', 'versions'], 60, 'skip', None, {'instances', 'system'}),
}


NET_TOPICS = {
    'gateway-status': (['gateway', 'status'], 60, 'skip', 'gateway', {'network', 'instances', 'system'}),
    'gateway-routes': (['gateway', 'routes'], 60, 'skip', 'gateway', {'network', 'instances', 'system'}),
    'gateway-health': (['gateway', 'health'], 300, 'skip', 'gateway', {'network', 'instances', 'system'}),
    'dns-list': (['dns', 'list'], 300, 'skip', 'ad', {'network', 'instances', 'system'}),
    'unifi-networks': (['unifi', 'networks'], 300, 'skip', 'network', {'network', 'system'}),
    'unifi-clients': (['unifi', 'clients'], 60, 'skip', 'network', {'network', 'instances', 'system'}),
    'ports-list': (['ports', 'list'], 120, 'skip', None, {'network', 'instances', 'system'}),
    'remote-list': (['remote', 'list'], 60, 'skip', None, {'network', 'shares', 'system'}),
}


ID_TOPICS = {
    'users-list': (['users', 'list'], 60, 'skip', 'ad', {'users', 'shares', 'instances', 'system'}),
    'users-groups': (['users', 'groups'], 60, 'skip', 'ad', {'users', 'shares', 'instances', 'system'}),
    'dc-state': (['dc', 'state'], 600, 'skip', 'ad', {'users', 'security', 'instances', 'system'}),
    'backup-state': (['backup', 'state'], 30, 'run', 'backup', {'backup', 'any'}),
    'backup-overview': (['backup', 'overview'], 60, 'skip', 'backup', {'backup', 'shares', 'instances', 'disks', 'system'}),
    'backup-shares': (['backup', 'shares'], 60, 'skip', 'backup', {'backup', 'shares', 'instances', 'disks', 'system'}),
    'docker-list': (['docker', 'list'], 300, 'skip', 'docker', {'instances', 'system', 'docker'}),
    'docker-apps': (['docker', 'apps'], 300, 'skip', 'docker', {'instances', 'system', 'docker'}),
    'docker-status': (['docker', 'status'], 60, 'skip', None, {'instances', 'system', 'docker'}),
    'docker-health': (['docker', 'health'], 60, 'skip', None, {'instances', 'system', 'docker'}),
    'docker-containers': (['docker', 'containers'], 120, 'skip', 'docker', {'instances', 'system', 'docker'}),
    'docker-registries': (['docker', 'registries'], 120, 'skip', 'docker', {'instances', 'system', 'docker'}),
}

# #886: reads that had no producer. Not in ID_TOPICS: they are not woken by every instance or system row.
PENDING_TOPICS = {
    'parts-pending': (['parts', 'pending'], 60, 'run', None, {'system', 'network'}),
    'rebuild-pending': (['rebuild', 'pending'], 60, 'run', None, {'system', 'network', 'security', 'backup'}),
    'preset-list': (['preset', 'list'], 3600, 'run', None, set()),
    'blueprint-list': (['blueprint', 'list'], 3600, 'run', None, set()),
}


class Cli(unittest.TestCase):
    def test_parts_list_wakes_on_network_changes(self):
        # gateway / vps web starts rebuild under @network and can switch a capability on
        self.assertEqual(ls.topic_info()["parts-list"]["groups"], {"system", "network"})

    def test_network_topics(self):
        info = {t: {k: v for k, v in i.items() if k != "idle"} for t, i in ls.topic_info().items()}      # idle: D14, tests/live-demand-test.py
        rows = {t[0]: t for t in ls.topics()}
        for name, (words, iv, lock, cap, groups) in NET_TOPICS.items():
            self.assertEqual(tuple(rows[name][1:]), (words, iv, lock), name)
            self.assertEqual(info[name], {"cap": cap, "groups": groups}, name)

    def test_every_change_row_wakes_the_network_topics_it_can_alter(self):
        # system rows (config set, rebuild, update, preset, ext ...) and network rows reach all of them; instance rows (ct start/stop/remove,
        # recipe) every one that lists containers or their addresses; remote rows the remote list.
        reg = os.path.join(os.path.dirname(ls.__file__), "lib", "registry.tsv")
        info = ls.topic_info()
        woken_by = lambda g: {n for n, i in info.items() if g in i["groups"] or "any" in i["groups"]}
        need = {"system": set(NET_TOPICS), "network": set(NET_TOPICS), "instances": set(NET_TOPICS) - {"unifi-networks", "remote-list"}}
        seen = set()
        with open(reg, encoding="utf-8") as fh:
            for line in fh:
                f = line.rstrip(chr(10)).split(chr(9))
                if len(f) < 7 or f[0] != "user" or "changes" not in (f[-1].split(",") if f[-1] else []):
                    continue
                topic = [x[6:] for x in f[-1].split(",") if x.startswith("topic:")]
                g = topic[0] if topic else "system"
                seen.add(g)
                for n in need.get(g, ()):
                    self.assertIn(n, woken_by(g), (f[1], n))
                if f[1].split()[0] == "remote":
                    self.assertIn("remote-list", woken_by(g), f[1])
        self.assertTrue({"system", "network", "instances", "shares"} <= seen)

    def test_page_topics(self):
        info = ls.topic_info()
        rows = {t[0]: t for t in ls.topics()}
        for name, (words, iv, lock, cap, groups) in PAGE_TOPICS.items():
            self.assertEqual(tuple(rows[name][1:]), (words, iv, lock), name)
            self.assertEqual(info[name], {"cap": cap, "groups": groups, "idle": 300}, name)      # read only while an open page wants them

    def test_pending_topics(self):
        info = {t: {k: v for k, v in i.items() if k != "idle"} for t, i in ls.topic_info().items()}      # idle: D14, tests/live-demand-test.py
        rows = {t[0]: t for t in ls.topics()}
        for name, (words, iv, lock, cap, groups) in PENDING_TOPICS.items():
            self.assertEqual(tuple(rows[name][1:]), (words, iv, lock), name)
            self.assertEqual(info[name], {"cap": cap, "groups": groups}, name)

    def test_identity_and_backup_topics(self):
        info = ls.topic_info()
        rows = {t[0]: t for t in ls.topics()}
        for name, (words, iv, lock, cap, groups) in ID_TOPICS.items():
            self.assertEqual(tuple(rows[name][1:]), (words, iv, lock), name)
            self.assertEqual({k: v for k, v in info[name].items() if k != "idle"}, {"cap": cap, "groups": groups}, name)      # idle: D14, tests/live-demand-test.py

    def test_every_change_row_wakes_the_identity_and_backup_topics_it_can_alter(self):
        # system rows (config set, rebuild, update ...) can switch ad/backup on or move the dc/timer; instance rows start/stop the dc and change
        # the mounted containers; user/dc rows the directory; share, pool and disk rows the share list and sizes; backup rows the backup;
        # vault rows (security) the dc CA and the backup vault flag.
        reg = os.path.join(os.path.dirname(ls.__file__), "lib", "registry.tsv")
        info = ls.topic_info()
        woken_by = lambda g: {n for n, i in info.items() if g in i["groups"] or "any" in i["groups"]}
        users = {"users-list", "users-groups", "dc-state"}
        bk = {"backup-state", "backup-overview", "backup-shares"}
        need = {"system": set(ID_TOPICS), "instances": set(ID_TOPICS), "users": users | {"backup-state"},
                "shares": {"users-list", "users-groups", "backup-overview", "backup-shares", "backup-state"},
                "disks": {"backup-overview", "backup-shares", "backup-state"}, "security": {"dc-state", "backup-state"}, "backup": bk}
        seen = set()
        with open(reg, encoding="utf-8") as fh:
            for line in fh:
                f = line.rstrip(chr(10)).split(chr(9))
                if len(f) < 7 or f[0] != "user" or "changes" not in (f[-1].split(",") if f[-1] else []):
                    continue
                topic = [x[6:] for x in f[-1].split(",") if x.startswith("topic:")]
                g = topic[0] if topic else "system"
                seen.add(g)
                for n in need.get(g, ()):
                    self.assertIn(n, woken_by(g), (f[1], n))
        self.assertTrue({"system", "instances", "users", "shares", "disks", "security", "backup"} <= seen)

    def test_app_topics(self):
        info = {t: {k: v for k, v in i.items() if k != "idle"} for t, i in ls.topic_info().items()}      # idle: D14, tests/live-demand-test.py
        rows = {t[0]: t for t in ls.topics()}
        for name, (words, iv, lock, cap, groups) in APP_TOPICS.items():
            self.assertEqual(tuple(rows[name][1:]), (words, iv, lock), name)
            self.assertEqual(info[name], {"cap": cap, "groups": groups}, name)

    def test_changes_of_packages_and_recipes_wake_the_app_topics(self):
        # the dispatcher asks for @<topic flag> of a changes row: every pkg/ext/recipe/update row must reach the topics that show its result
        reg = os.path.join(os.path.dirname(ls.__file__), "lib", "registry.tsv")
        info = ls.topic_info()
        woken_by = lambda g: {n for n, i in info.items() if g in i["groups"] or "any" in i["groups"]}
        seen = set()
        with open(reg, encoding="utf-8") as fh:
            for line in fh:
                f = line.rstrip(chr(10)).split(chr(9))
                if len(f) < 7 or f[0] != "user":
                    continue
                words = f[1].split()
                flags = f[-1].split(",") if f[-1] else []
                if "changes" not in flags or words[0] not in ("pkg", "recipe", "update", "ext", "parts", "system"):
                    continue
                topic = [x[6:] for x in flags if x.startswith("topic:")]
                g = topic[0] if topic else "system"
                seen.add(words[0])
                if words[0] == "pkg":
                    self.assertEqual(g, "system", f[1])
                if words[0] in ("pkg", "update", "ext", "parts", "system"):
                    for n in ("pkg-market", "pkg-repos", "recipes-list", "recipes-versions"):
                        if words[0] in ("ext", "parts") and n == "pkg-repos":
                            continue
                        self.assertIn(n, woken_by(g), (f[1], n))
                if words[0] == "recipe":
                    for n in ("pkg-market", "recipes-list", "recipes-versions"):
                        self.assertIn(n, woken_by(g), (f[1], n))
        self.assertEqual(seen, {"pkg", "recipe", "update", "ext", "system"})

    def test_changes_of_instances_and_services_wake_their_topics(self):
        # the dispatcher asks for @<topic flag> of a changes row; every such row of these areas must reach every topic that shows its result
        reg = os.path.join(os.path.dirname(ls.__file__), "lib", "registry.tsv")
        info = ls.topic_info()
        areas = ("ct", "recipe", "mac", "net", "gateway", "services")
        groups = {}
        with open(reg, encoding="utf-8") as fh:
            for line in fh:
                f = line.rstrip("\n").split("\t")
                if len(f) < 7 or f[0] != "user" or f[1].split()[0] not in areas:
                    continue
                flags = f[-1].split(",") if f[-1] else []
                if "changes" in flags:
                    topic = [x[6:] for x in flags if x.startswith("topic:")]
                    groups.setdefault(f[1].split()[0], set()).add(topic[0] if topic else "system")
        self.assertEqual(groups, {"ct": {"instances"}, "recipe": {"instances"}, "mac": {"instances"}, "net": {"network"},
                                  "gateway": {"network"}, "services": {"network"}})
        # a change of instances or of the network wakes the lists of both (an address, a route, a service)
        for g in ("instances", "network"):
            woken = {n for n, i in info.items() if g in i["groups"] or "any" in i["groups"]}
            for n in ("ct-list", "services-list", "services-app", "services-routes", "services-tiles", "services-local-routes"):
                self.assertIn(n, woken, (g, n))
        self.assertIn("services-stats", {n for n, i in info.items() if "network" in i["groups"]})
        # hs rebuild / update (topic system) changes the Incus preseed and the local routes
        for n in ("ct-profiles", "services-local-routes"):
            self.assertIn("system", info[n]["groups"])

    def test_instance_topics(self):
        info = {t: {k: v for k, v in i.items() if k != "idle"} for t, i in ls.topic_info().items()}      # idle: D14, tests/live-demand-test.py
        rows = {t[0]: t for t in ls.topics()}
        self.assertEqual(len(INSTANCE_TOPICS), 11)
        for name, (words, iv, lock, cap, groups) in INSTANCE_TOPICS.items():
            self.assertEqual(tuple(rows[name][1:]), (words, iv, lock), name)
            self.assertEqual(info[name], {"cap": cap, "groups": groups}, name)

    def test_six_column_parse(self):
        info = {t: {k: v for k, v in i.items() if k != "idle"} for t, i in ls.topic_info().items()}      # idle: D14, tests/live-demand-test.py
        self.assertEqual(info["status"], {"cap": None, "groups": {"any"}})
        self.assertEqual(info["temp-disks"]["groups"], {"disks", "shares"})
        self.assertEqual(info["vault-list"]["groups"], {"security"})
        self.assertEqual(set(info), {t[0] for t in ls.topics()})

    def test_system_topics_info(self):
        info = {t: {k: v for k, v in i.items() if k != "idle"} for t, i in ls.topic_info().items()}      # idle: D14, tests/live-demand-test.py
        self.assertEqual(set(SYSTEM_TOPICS) - set(info), set())
        self.assertEqual(info["deck"], {"cap": None, "groups": {"any"}})
        self.assertEqual(info["jobs-running"]["groups"], {"any", "jobs"})
        self.assertEqual(info["config-list"]["groups"], {"system", "network", "security", "backup"})
        self.assertEqual(info["notify-channels"], {"cap": "notifications", "groups": {"system"}})
        self.assertEqual(info["notify-providers"], {"cap": "notifications", "groups": set()})
        rows = {t[0]: t for t in ls.topics()}
        self.assertEqual(rows["system-updates"][3], "skip")
        self.assertEqual(rows["ups"][1], ["ups", "status"])

    def test_topic_info_cap_and_dash(self):
        p = os.path.join(tempfile.mkdtemp(), "t.tsv")
        with open(p, "w") as f:
            f.write("# c\nx\tx\t5\trun\tgateway\tnetwork,any\ny\ty\t5\trun\n")
        self.assertEqual(ls.topic_info(p), {"x": {"cap": "gateway", "groups": {"network", "any"}}, "y": {"cap": None, "groups": set()}})

    def test_check_skips_cap_off_topic(self):
        import time
        p = os.path.join(tempfile.mkdtemp(), "t.tsv")
        with open(p, "w") as f:
            f.write("old\told\t5\trun\tnosuchcap\tdisks\n")
        real_t, real_i = ls.topics, ls.topic_info
        ls.topics, ls.topic_info = (lambda: real_t(p)), (lambda: real_i(p))
        ls._CAP_CACHE["nosuchcap"] = (time.time(), False)
        out = io.StringIO()
        st = FakeResp((time.time(), 5))
        st.data["hs:v1:old"] = json.dumps({"ts": time.time() - 999, "gen": 1, "rc": 0, "out": "x", "err": None, "ts_err": None})
        try:
            self.assertEqual(ls.cli_check(out, docs=st.docs()), 0)
            self.assertEqual(out.getvalue(), "")
        finally:
            ls.topics, ls.topic_info = real_t, real_i
            ls._CAP_CACHE.clear()

    def fake(self, ts, err=None, ts_err=None, hb=None):
        st = FakeResp(hb)
        st.data["hs:v1:status"] = json.dumps({"ts": ts, "gen": 4, "rc": 0, "out": "x", "err": err, "ts_err": ts_err})
        return st

    def test_topics_skip_comments(self):
        self.assertEqual(ls.topics(), [
            ('status', ['status'], 15, 'run'),
            ('live', ['live', 'status'], 5, 'run'),
            ('monitor-disks', ['monitor', 'disks'], 15, 'run'),
            ('disk-health', ['disk-health', 'list'], 30, 'run'),
            ('disk-inventory', ['state', 'disks'], 30, 'run'),
            ('disk-marks', ['disk', 'marks'], 15, 'run'),
            ('pool-info-bulk', ['pool', 'info', 'bulk'], 15, 'skip'),
            ('pool-info-fast', ['pool', 'info', 'fast'], 15, 'skip'),
            ('pool-disks', ['pool', 'disks'], 30, 'skip'),
            ('pool-members-bulk', ['pool', 'members', 'bulk'], 15, 'skip'),
            ('pool-members-fast', ['pool', 'members', 'fast'], 15, 'skip'),
            ('pool-state-bulk', ['pool', 'state', 'bulk'], 10, 'run'),
            ('pool-state-fast', ['pool', 'state', 'fast'], 10, 'run'),
            ('shares-overview', ['shares', 'overview'], 30, 'skip'),
            ('shares-deleted', ['shares', 'deleted'], 60, 'skip'),
            ('shares-principals', ['shares', 'principals'], 60, 'skip'),
            ('encryption', ['encryption', 'list'], 30, 'run'),
            ('vault-list', ['vault', 'list'], 60, 'run'),
            ('vault-usage', ['vault', 'usage'], 30, 'run'),
            ('vault-uses', ['vault', 'uses'], 60, 'run'),
            ('state-history', ['state', 'history'], 30, 'run'),
            ('fm-locations', ['fm', 'locations'], 15, 'run'),
            ('temp-disks', ['temp-disk', 'raw'], 30, 'run'),
            ('deck', ['deck'], 5, 'run'),
            ('jobs-running', ['jobs', 'running'], 10, 'run'),
            ('jobs-list', ['jobs', 'list'], 30, 'run'),
            ('health-next', ['health', 'next'], 30, 'run'),
            ('health-list', ['health', 'list'], 60, 'run'),
            ('health-info', ['health', 'info'], 60, 'run'),
            ('hardware', ['hardware'], 15, 'run'),
            ('ups', ['ups', 'status'], 30, 'run'),
            ('system-updates', ['system', 'updates'], 60, 'skip'),
            ('system-config', ['system', 'config'], 300, 'run'),
            ('setup-list', ['setup', 'list'], 30, 'run'),
            ('config-list', ['config', 'list'], 60, 'run'),
            ('parts-list', ['parts', 'list'], 60, 'run'),
            ('node-list', ['node', 'list'], 30, 'run'),
            ('ssh-keys', ['ssh-key', 'list'], 60, 'run'),
            ('expiry', ['expiry', 'list'], 300, 'run'),
            ('notify-channels', ['notify', 'channels'], 60, 'run'),
            ('notify-providers', ['notify', 'providers'], 3600, 'run'),
        ] + [(n, v[0], v[1], v[2]) for n, v in INSTANCE_TOPICS.items()] + [(n, v[0], v[1], v[2]) for n, v in APP_TOPICS.items()] + [(n, v[0], v[1], v[2]) for n, v in NET_TOPICS.items()] + [(n, v[0], v[1], v[2]) for n, v in ID_TOPICS.items()] + [(n, v[0], v[1], v[2]) for n, v in PENDING_TOPICS.items()] + [(n, v[0], v[1], v[2]) for n, v in PAGE_TOPICS.items()])

    def test_status_shape(self):
        import time
        out = io.StringIO()
        self.assertEqual(ls.cli_status(out, docs=self.fake(time.time() - 7).docs()), 0)
        lines = out.getvalue().rstrip("\n").split("\n")
        self.assertEqual(len(lines), 87)
        status = [l for l in lines if l.startswith("status\t")][0].split("\t")
        live = [l for l in lines if l.startswith("live\t")][0].split("\t")
        self.assertEqual(len(status), 14)
        self.assertEqual(status[9], "-")    # fake has no heartbeat
        self.assertEqual(status[7], "-")
        self.assertEqual(status[8], "fresh")
        self.assertEqual(live[8], "-")      # no document: no status
        self.assertEqual((status[0], status[1], status[3], status[4], status[5], status[6]), ("status", "15", "4", "0", "-", "-"))
        self.assertIn(int(status[2]), (7, 8))
        self.assertEqual((live[0], live[1], live[3], live[4], live[5], live[6]), ("live", "5", "0", "-", "-", "-"))
        self.assertEqual(live[2], "-1")

    def test_status_without_data(self):
        out = io.StringIO()
        ls.cli_status(out, docs=FakeResp().docs())
        raw = out.getvalue().rstrip("\n").split("\n")
        self.assertTrue(all(len(l.split("\t")) == 14 for l in raw))
        by = {l.split("\t")[0]: l.split("\t")[7] for l in raw}
        self.assertEqual((by["services-routes"], by["status"]), ("services-list", "-"))
        self.assertTrue(all(l.split("\t")[8] == "-" for l in raw))
        lines = sorted("\t".join(l.split("\t")[:7]) for l in raw)
        old = ['disk-health	30	-1	0	-	-	-', 'disk-inventory	30	-1	0	-	-	-', 'disk-marks	15	-1	0	-	-	-', 'encryption	30	-1	0	-	-	-', 'fm-locations	15	-1	0	-	-	-', 'live	5	-1	0	-	-	-', 'monitor-disks	15	-1	0	-	-	-', 'pool-disks	30	-1	0	-	-	-', 'pool-info-bulk	15	-1	0	-	-	-', 'pool-info-fast	15	-1	0	-	-	-', 'pool-members-bulk	15	-1	0	-	-	-', 'pool-members-fast	15	-1	0	-	-	-', 'pool-state-bulk	10	-1	0	-	-	-', 'pool-state-fast	10	-1	0	-	-	-', 'shares-deleted	60	-1	0	-	-	-', 'shares-overview	30	-1	0	-	-	-', 'shares-principals	60	-1	0	-	-	-', 'state-history	30	-1	0	-	-	-', 'status	15	-1	0	-	-	-', 'temp-disks	30	-1	0	-	-	-', 'vault-list	60	-1	0	-	-	-', 'vault-usage	30	-1	0	-	-	-', 'vault-uses	60	-1	0	-	-	-']
        self.assertEqual(lines, sorted(old + ["%s	%s	-1	0	-	-	-" % (t, iv) for t, iv in SYSTEM_TOPICS.items()] + ["%s	%s	-1	0	-	-	-" % (t, v[1]) for t, v in INSTANCE_TOPICS.items()] + ["%s	%s	-1	0	-	-	-" % (t, v[1]) for t, v in APP_TOPICS.items()] + ["%s	%s	-1	0	-	-	-" % (t, v[1]) for t, v in NET_TOPICS.items()] + ["%s	%s	-1	0	-	-	-" % (t, v[1]) for t, v in ID_TOPICS.items()] + ["%s	%s	-1	0	-	-	-" % (t, v[1]) for t, v in PENDING_TOPICS.items()] + ["%s\t%s\t-1\t0\t-\t-\t-" % (t, v[1]) for t, v in PAGE_TOPICS.items()]))

    def test_status_of(self):
        n = 1000.0
        f = lambda d, iv=10: ls.status_of(d, iv, n)
        self.assertEqual(f({"ts": n - 5}), "fresh")
        self.assertEqual(f({"ts": n - 30}), "fresh")          # no ttl in the document: 3 x interval, the edge counts as fresh
        self.assertEqual(f({"ts": n - 31}), "expired")
        self.assertEqual(f({"ts": n - 31, "ttl": 60}), "fresh")      # the document's ttl wins
        self.assertEqual(f({"ts": n - 5, "err": "x", "ts_err": n - 1}), "stale")
        self.assertEqual(f({"ts": n - 50, "err": "x", "ts_err": n - 1}), "error")
        self.assertEqual(f({"ts": None, "err": "x", "ts_err": n - 1}), "error")
        self.assertEqual(f({"ts": n - 5, "err": "old", "ts_err": n - 9}), "fresh")      # a later good read cleared the failure
        self.assertEqual(f({}), "error")
        self.assertEqual(f({"ts": "junk"}), "error")

    def test_ttl_override_and_status_field(self):
        import time
        out = io.StringIO()
        st = self.fake(time.time() - 100)
        ls.cli_status(out, docs=st.docs())
        self.assertEqual([l for l in out.getvalue().split("\n") if l.startswith("status\t")][0].split("\t")[8], "expired")
        self.assertEqual(ls._ttl({}, 15, {"ttl": 600}), 600)
        self.assertEqual(ls._ttl({"ttl": 20}, 15, {"ttl": 600}), 20)
        self.assertEqual(ls._ttl({}, 15, None), 45)

    def test_check_fresh_stale_down(self):
        import time
        out = io.StringIO()
        alive = (time.time(), 5)
        self.assertEqual(ls.cli_check(out, docs=self.fake(time.time() - 5, hb=alive).docs()), 0)      # the collector runs: an unchanged answer is fresh
        self.assertEqual(out.getvalue(), "")
        self.assertEqual(ls.cli_check(out, docs=self.fake(time.time() - 100, hb=alive).docs()), 0)
        self.assertEqual(out.getvalue(), "")
        # the last try failed and the good data is past its ttl: stale
        self.assertEqual(ls.cli_check(out, docs=self.fake(time.time() - 100, err="boom", ts_err=time.time() - 1, hb=alive).docs()), 1)
        self.assertTrue(out.getvalue().startswith("live:stale:status\t"))
        # no fresh heartbeat but documents: the collector is not running (one line, not one per topic)
        out = io.StringIO()
        self.assertEqual(ls.cli_check(out, docs=self.fake(time.time() - 5, hb=(time.time() - 600, 5)).docs()), 1)
        self.assertEqual(len(out.getvalue().splitlines()), 1)
        self.assertTrue(out.getvalue().startswith("live:down\t"))
        # nothing at all yet (a fresh install, the collector has not started): no problem
        out = io.StringIO()
        self.assertEqual(ls.cli_check(out, docs=FakeResp().docs()), 0)
        self.assertEqual(out.getvalue(), "")
        # the database cannot be read
        out = io.StringIO()
        with unittest.mock.patch.object(ls, "db_read", side_effect=OSError("state.db: locked")):
            self.assertEqual(ls.cli_check(out), 1)
        self.assertTrue(out.getvalue().startswith("live:down\t"))

    def test_status_age_counts_from_the_heartbeat_while_the_collector_runs(self):
        import time
        out = io.StringIO()
        ls.cli_status(out, docs=self.fake(time.time() - 500, hb=(time.time() - 2, 5)).docs())
        status = [l for l in out.getvalue().split("\n") if l.startswith("status\t")][0].split("\t")
        self.assertEqual(status[8], "fresh")      # unchanged for 500 s, but the collector looked 2 s ago
        self.assertIn(int(status[2]), (2, 3))
        self.assertIn(int(status[9]), (2, 3))      # the heartbeat age, last column

    def test_check_includes_a_failing_live_topic(self):
        import time
        st = FakeResp((time.time(), 5))
        st.data["hs:v1:status"] = json.dumps({"ts": time.time() - 5, "gen": 1, "rc": 0, "out": "x", "err": None, "ts_err": None})
        st.data["hs:v1:live"] = json.dumps({"ts": time.time() - 20, "gen": 1, "rc": 1, "out": "x", "err": "boom", "ts_err": time.time() - 1})
        out = io.StringIO()
        self.assertEqual(ls.cli_check(out, docs=st.docs()), 1)
        self.assertIn("live:stale:live\t", out.getvalue())

    def test_refresh_counts_the_topics_up(self):
        calls = []
        with unittest.mock.patch.object(ls.subprocess, "run", lambda cmd, **kw: calls.append(cmd)):
            self.assertEqual(ls.cli_refresh(["a", "@b"]), 0)
        self.assertEqual(calls[0][1:], [os.path.join(ls.HERE, "state-db.py"), "topic-bump", "a", "@b"])
        with unittest.mock.patch.object(ls.subprocess, "run", side_effect=OSError("no python")):
            self.assertEqual(ls.cli_refresh(["--all"]), 0)      # best effort

    def test_self_read_sees_previous_generation(self):
        """The collector runs the command before it stores, so cli_status sees the previous live document."""
        import time
        st = FakeResp()
        st.data["hs:v1:status"] = json.dumps({"ts": time.time() - 5, "gen": 1, "rc": 0, "out": "x", "err": None, "ts_err": None})
        st.data["hs:v1:live"] = json.dumps({"ts": time.time() - 2, "gen": 3, "rc": 0, "out": "x", "err": None, "ts_err": None})
        out = io.StringIO()
        ls.cli_status(out, docs=st.docs())
        live = [l for l in out.getvalue().rstrip("\n").split("\n") if l.startswith("live\t")][0].split("\t")
        self.assertEqual(live[3], "3")      # the generation that existed before this collection
        self.assertEqual(st.published, [])  # status does not publish refreshes

    # --- inspect / raw (the Live state page)
    def inspect(self, st, caps=None):
        out = io.StringIO()
        with unittest.mock.patch.object(ls, "cap_on", lambda n: True if caps is None else caps.get(n, True)):
            rc = ls.cli_inspect(out, docs=st.docs())
        return rc, (json.loads(out.getvalue()) if out.getvalue() else None)

    def test_inspect_shape(self):
        import time
        st = FakeResp()
        st.data["hs:v1:status"] = json.dumps({"ts": time.time() - 5, "gen": 4, "rc": 0, "out": "abc", "err": None, "ts_err": None})
        rc, doc = self.inspect(st)
        self.assertEqual(rc, 0)
        self.assertEqual(len(doc["topics"]), len(ls.topics()))
        base = {"topic", "words", "interval", "lock", "origin", "cap", "cap_on", "groups", "age", "gen", "rc", "err", "ts_err", "bytes"}
        for e in doc["topics"]:
            self.assertEqual(set(e) & base, base)
            self.assertNotIn("needs", e)
            self.assertEqual("status" in e, e["topic"] == "status")      # status/ttl only when there is a document (#322)
            self.assertEqual("ttl" in e, e["topic"] == "status")
            self.assertEqual(e["origin"], "core")
        by = {e["topic"]: e for e in doc["topics"]}
        self.assertEqual((by["status"]["gen"], by["status"]["rc"], by["status"]["bytes"], by["status"]["interval"]), (4, 0, 3, 15))
        self.assertIn(by["status"]["age"], (5, 6))
        self.assertIsNone(by["live"]["age"])
        self.assertIsNone(by["live"]["bytes"])

    def test_inspect_cap_off(self):
        topics = [t for t in ls.topic_info().items() if t[1]["cap"]]
        if not topics:
            self.skipTest("no topic with a capability")
        t, i = topics[0]
        rc, doc = self.inspect(FakeResp(), {i["cap"]: False})
        self.assertFalse({e["topic"]: e for e in doc["topics"]}[t]["cap_on"])

    def test_inspect_passes_doc_extras(self):
        st = FakeResp()
        st.data["hs:v1:status"] = json.dumps({"ts": 1, "gen": 1, "rc": 0, "out": "x", "src": "status", "ttl": 45, "source": {"a": 1}})
        rc, doc = self.inspect(st)
        e = {e["topic"]: e for e in doc["topics"]}["status"]
        self.assertEqual((e["status"], e["ttl"], e["source"]), ("expired", 45, "status"))      # ts 1 is long past the ttl

    def test_inspect_extension_topic(self):
        row = ("ext-demo-list", ["ext", "demo", "list"], 30, "run")
        with unittest.mock.patch.object(ls, "ext_live", lambda: ([row], {"ext-demo-list": {"cap": None, "groups": {"ext-demo"}}})):
            rc, doc = self.inspect(FakeResp())
        e = {e["topic"]: e for e in doc["topics"]}["ext-demo-list"]
        self.assertEqual((e["origin"], e["groups"]), ("extension", ["ext-demo"]))
        with unittest.mock.patch.object(ls, "ext_live", lambda: ([], {})):
            rc, doc = self.inspect(FakeResp())
        self.assertNotIn("ext-demo-list", {e["topic"] for e in doc["topics"]})

    def test_inspect_down(self):
        out = io.StringIO()
        with unittest.mock.patch.object(ls, "db_read", side_effect=OSError("state.db: locked")):
            self.assertEqual(ls.cli_inspect(out), 1)
        self.assertEqual(out.getvalue(), "")

    def raw(self, args, st):
        out = io.StringIO()
        rc = ls.cli_raw(args, out, docs=st.docs())
        return rc, (json.loads(out.getvalue()) if out.getvalue() else None)

    def test_raw_caps_size(self):
        st = FakeResp()
        st.data["hs:v1:status"] = json.dumps({"ts": 1, "gen": 2, "rc": 0, "out": "x" * 100000, "err": None, "ts_err": None})
        rc, d = self.raw(["status"], st)
        self.assertEqual(rc, 0)
        self.assertEqual((d["stored"], d["bytes"], d["truncated"], len(d["out"]), d["gen"]), (True, 100000, True, 65536, 2))

    def test_raw_unknown_topic(self):
        self.assertEqual(self.raw(["nope"], FakeResp())[0], 2)
        self.assertEqual(self.raw([], FakeResp())[0], 2)
        self.assertEqual(self.raw(["status", "live"], FakeResp())[0], 2)

    def test_raw_not_stored(self):
        rc, d = self.raw(["status"], FakeResp())
        self.assertEqual((rc, d), (0, {"topic": "status", "stored": False}))


class ExtLive(unittest.TestCase):
    """live reads of extension packages: the topic list, the group, the rescan of the collector"""
    TAB = "\t"
    DECL = '[[web.reads]]\nwords = "list"\nkind = "tsv"\nttl = 10\n'

    def setUp(self):
        import shutil
        import tempfile
        self.tmp = tempfile.mkdtemp()
        self.pk = os.path.join(self.tmp, "packages")
        self.old = {k: os.environ.get(k) for k in ("HS_PACKAGES_DIR", "HS_CAPABILITIES_FILE", "HS_STATE_DIR")}
        os.environ.update(HS_PACKAGES_DIR=self.pk, HS_CAPABILITIES_FILE=os.path.join(self.tmp, "caps"), HS_STATE_DIR=os.path.join(self.tmp, "state"))
        self.write("caps", "demo\n")
        self.addCleanup(shutil.rmtree, self.tmp, True)
        self.addCleanup(self.restore)

    def restore(self):
        for k, v in self.old.items():
            if v is None:
                os.environ.pop(k, None)
            else:
                os.environ[k] = v

    def write(self, rel, text):
        p = os.path.join(self.tmp, rel)
        os.makedirs(os.path.dirname(p), exist_ok=True)
        with open(p, "w", encoding="utf-8", newline="") as f:
            f.write(text)

    def package(self, reads, name="demo"):
        self.write("packages/%s/capability.toml" % name, 'name = "%s"\ntitle = "t"\nextension = true\n%s' % (name, reads))
        words = set(re.findall(r'words = "([^"]+)"', reads))
        self.write("packages/%s/commands.tsv" % name,
                   "".join(self.TAB.join(["sys", "sys ext %s %s" % (name, w), "x.sh", "-", "h", "-"]) + "\n" for w in words))

    def ext(self):
        return [r for r in ls.topics() if r[0].startswith("ext-")]

    def test_live_read_becomes_a_topic(self):
        self.package(self.DECL + 'live = 30\n[[web.reads]]\nwords = "other"\nkind = "tsv"\nttl = 10\n')
        self.assertEqual(self.ext(), [("ext-demo-list", ["ext", "demo", "list"], 30, "skip")])
        self.assertEqual(ls.topic_info()["ext-demo-list"], {"cap": "demo", "groups": {"ext-demo"}, "idle": 300})
        own = os.path.join(scripts, "lib", "live-topics.tsv")
        self.assertEqual([r for r in ls.topics(own) if r[0].startswith("ext-")], [])

    def test_a_live_read_runs_on_demand(self):
        # #1320: `live` seconds while a stream wants the topic, else max(300, live); a lease (a page that opens) reads it at once
        for live, idle in ((10, 300), (300, 300), (3600, 3600)):
            self.package(self.DECL + "live = %d\n" % live)
            self.assertEqual(ls.topic_info()["ext-demo-list"]["idle"], idle)
        self.package(self.DECL + "live = 30\n")
        db = FakeResp()
        c = lc.Collector(db, run=lambda w: (0, "x", ""), topic_rows=[], topic_info={}, ext_rows=ls.ext_live)
        c._spawn = lambda *r: None
        c.rescan()
        self.assertEqual(c.pace("ext-demo-list", 30), 300)
        self.assertFalse(c.events["ext-demo-list"].is_set())
        db.demand = lambda now: {"ext-demo-list": now + 30}
        c.lease_round()
        self.assertTrue(c.events["ext-demo-list"].is_set())
        self.assertEqual(c.pace("ext-demo-list", 30), 30)
        db.demand = lambda now: {}
        c.lease_round()
        self.assertEqual(c.pace("ext-demo-list", 30), 300)

    def test_locked_run_and_bad_declarations(self):
        self.package(self.DECL + 'live = 10\nlocked = "run"\n')
        self.assertEqual([r[3] for r in self.ext()], ["run"])
        for bad in ('live = 9', 'live = 3601', 'live = "30"', 'live = true', 'locked = "x"\nlive = 30', "live = 30\nargs = ['^a$']"):
            self.package(self.DECL + bad + "\n")
            self.assertEqual(self.ext(), [], bad)

    def test_words_are_a_closed_alphabet_and_package_off_gives_nothing(self):
        self.package(self.DECL.replace("list", "Li_st") + "live = 30\n")
        self.assertEqual(self.ext(), [])
        self.package(self.DECL + "live = 30\n")
        self.assertEqual(len(self.ext()), 1)
        self.write("caps", "")
        self.assertEqual(self.ext(), [])

    def test_same_topic_from_two_packages_keeps_the_first(self):
        self.write("caps", "demo\ndemo-list\n")
        self.package(self.DECL.replace('"list"', '"list-x"') + "live = 30\n", "demo")
        self.package(self.DECL.replace('"list"', '"x"') + "live = 30\n", "demo-list")
        self.assertEqual([r[0] for r in self.ext()], ["ext-demo-list-x"])

    def test_a_bad_page_or_bad_changes_drop_the_package_here_too(self):
        self.package(self.DECL + 'live = 30\n[web.page]\ntitle = "x"\n[[web.page.blocks]]\ntype = "table"\nread = "nope"\n')
        self.assertEqual(self.ext(), [])
        self.package(self.DECL + "live = 30\n[[web.changes]]\npatterns = ['^go$']\n")      # changes need plan and start rows
        self.assertEqual(self.ext(), [])

    def test_names_that_join_to_the_same_topic_agree_with_the_web_interface(self):
        # package a reads "b c" (live) but has a bad page; package a-b reads "c": the topic ext-a-b-c belongs to a-b only
        self.write("caps", "a\na-b\n")
        bad = 'live = 30\n[web.page]\ntitle = "x"\n[[web.page.blocks]]\ntype = "table"\nread = "nope"\n'
        self.package(self.DECL.replace('"list"', '"b c"') + bad, "a")
        self.package(self.DECL.replace('"list"', '"c"') + "live = 30\n", "a-b")
        self.assertEqual([(r[0], r[1]) for r in self.ext()], [("ext-a-b-c", ["ext", "a-b", "c"])])
        # when both are good the first one wins, in the collector and in the web interface alike
        self.package(self.DECL.replace('"list"', '"b c"') + "live = 30\n", "a")
        self.assertEqual([(r[0], r[1]) for r in self.ext()], [("ext-a-b-c", ["ext", "a", "b", "c"])])
        reads = hs_ext.ext_load_web()[0]
        self.assertEqual({k: v["topic"] for k, v in reads.items() if "topic" in v}, {("ext", "a", "b", "c"): "ext-a-b-c"})

    def test_package_output_cannot_forge_a_check_line(self):
        self.assertEqual(ls.clean("a\nb\tc\x1b[0m"), "a b c [0m")
        st = FakeResp()
        st.data["hs:v1:t"] = json.dumps({"ts": None, "err": "bad\nlive:down\tx"})
        out = io.StringIO()
        with unittest.mock.patch.object(ls, "topics", lambda path=None: [("t", ["t"], 15, "run")]), \
                unittest.mock.patch.object(ls, "topic_info", lambda path=None: {}):
            ls.cli_check(out, docs=st.docs())
        self.assertEqual(len(out.getvalue().splitlines()), 1)
        self.assertNotIn("\t", out.getvalue().split("\t", 1)[1])

    def test_collector_picks_up_and_drops_topics_on_rescan(self):
        started = []
        c = lc.Collector(FakeResp(), run=lambda w: (0, "x", ""), topic_rows=[("status", ["status"], 15, "run")],
                         topic_info={"status": {"cap": None, "groups": {"any"}}}, ext_rows=ls.ext_live)
        c._spawn = lambda *r: started.append(r[0])
        c.rescan()
        self.assertEqual(started, [])
        self.package(self.DECL + "live = 30\n")
        c.rescan()
        self.assertEqual(started, ["ext-demo-list"])
        c.rescan()
        self.assertEqual(started, ["ext-demo-list"])        # not twice
        c.leases = {"*": float("inf")}      # a page is open: a group wake passes idle topics by without one (tests/live-demand-test.py)
        c.refresh("@ext-demo")
        self.assertTrue(c.events["ext-demo-list"].is_set())
        self.assertTrue(c.events["status"].is_set())        # status lists the group "any": every group wakes it
        stop = c.stops["ext-demo-list"]
        c.db.data["hs:v1:ext-demo-list"] = "{}"
        self.write("caps", "")
        c.rescan()
        self.assertTrue(stop.is_set())
        self.assertNotIn("ext-demo-list", c.events)
        self.assertNotIn("hs:v1:ext-demo-list", c.db.data)
        self.assertIn("status", c.events)

    def test_refresh_of_an_unknown_ext_topic_rescans(self):
        started = []
        c = lc.Collector(FakeResp(), run=lambda w: (0, "x", ""), topic_rows=[], topic_info={}, ext_rows=ls.ext_live)
        c._spawn = lambda *r: started.append(r[0])
        self.package(self.DECL + "live = 30\n")
        c.refresh("ext-demo-list")
        self.assertEqual(started, ["ext-demo-list"])
        self.assertTrue(c.events["ext-demo-list"].is_set())

    def test_rescan_follows_a_changed_needs_alone(self):
        decl = self.DECL + 'live = 30\nneeds = ["%s"]\n'
        self.package(decl % "ct-list")
        c = lc.Collector(FakeResp(), run=lambda w: (0, "x", ""),
                         topic_rows=[("ct-list", ["ct"], 15, "run"), ("services-list", ["s"], 15, "run")],
                         topic_info={}, topic_needs={}, ext_rows=ls.ext_live)
        c._spawn = lambda *r: None
        c.rescan()
        self.assertEqual(c.needs["ext-demo-list"], ("ct-list",))
        self.package(decl % "services-list")
        c.rescan()
        self.assertEqual(c.needs["ext-demo-list"], ("services-list",))

    def test_needs_of_an_extension_read(self):
        self.package(self.DECL + 'live = 30\nneeds = ["ct-list"]\n')
        self.assertEqual([r[0] for r in self.ext()], ["ext-demo-list"])
        self.assertEqual(ls.topic_info()["ext-demo-list"]["needs"], ("ct-list",))
        self.assertEqual(ls.topic_needs()["ext-demo-list"], ("ct-list",))

    def test_unknown_needs_target_switches_the_topic_off(self):
        self.package(self.DECL + 'live = 30\nneeds = ["nosuch"]\n')
        got = []
        self.assertEqual(self.ext(), [])
        reads = hs_ext.ext_declarations(got.append)[0][1]
        self.assertNotIn("topic", reads[("ext", "demo", "list")])
        self.assertIn("extension demo: live topic ext-demo-list off (needs unknown topic nosuch)", got)
        self.assertIn(("ext", "demo", "list"), hs_ext.ext_load_web()[0])

    def test_bad_needs_drops_the_package(self):
        self.package(self.DECL + 'needs = ["ct-list"]\n')
        self.assertEqual(hs_ext.ext_declarations(), [])
        self.package(self.DECL + 'live = 30\nneeds = "ct-list"\n')
        self.assertEqual(self.ext(), [])
        self.assertEqual(hs_ext.ext_declarations(), [])


FAKE_EVENTS = r"""
import sys, time
mode, counter = sys.argv[1], sys.argv[2]
try:
    n = int(open(counter).read())
except OSError:
    n = 0
n += 1
open(counter, "w").write(str(n))
def out(t):
    print(t, flush=True)
if mode == "start":
    out('{"Type":"container","Action":"start"}')
    time.sleep(30)
elif mode == "burst":
    for i in range(50):
        out('{"Type":"%s","Action":"a%d"}' % (["container", "network", "volume"][i % 3], i))
    time.sleep(30)
elif mode == "restart":
    if n == 1:
        out('{"Type":"container","Action":"start"}')
        time.sleep(0.1)
        sys.exit(1)
    if n in (2, 3):
        out("Error: cannot connect to the Docker daemon")
        sys.exit(1)
    time.sleep(30)
elif mode == "late":
    if n == 1:
        out("Error: cannot connect to the Docker daemon")
        sys.exit(1)
    time.sleep(30)
"""


class DockerEvents(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.fake = os.path.join(self.tmp.name, "fake.py")
        self.counter = os.path.join(self.tmp.name, "count")
        with open(self.fake, "w") as f:
            f.write(FAKE_EVENTS)
        self.calls, self.logs, self.watchers = [], [], []

    def tearDown(self):
        for w, t in self.watchers:
            w.stop.set()
            t.join(10)

    def runs(self):
        try:
            return int(open(self.counter).read())
        except (OSError, ValueError):
            return 0

    def make(self, mode, cap=True):
        cmd = "%s %s %s %s" % (shlex.quote(sys.executable), shlex.quote(self.fake), mode, shlex.quote(self.counter))
        p = unittest.mock.patch.dict(os.environ, {"HS_LIVE_DOCKER_EVENTS": cmd})
        p.start()
        self.addCleanup(p.stop)
        w = lc.DockerWatch(refresh=self.calls.append, stop=threading.Event(), cap=lambda: cap, logf=self.logs.append)
        w.COALESCE, w.MAX_WAIT, w.STABLE, w.BACKOFF, w.CAP_CHECK = 0.2, 1.0, 3.0, (0.05, 0.1), 0.05   # STABLE far above the start time of a fake
        t = threading.Thread(target=w.run, daemon=True)
        self.watchers.append((w, t))
        t.start()
        return w

    def wait_for(self, pred, timeout=30):
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            if pred():
                return True
            time.sleep(0.05)
        return pred()

    def test_start_event_asks_for_one_refresh(self):
        self.make("start")
        self.assertTrue(self.wait_for(lambda: self.calls))
        time.sleep(0.5)
        self.assertEqual(self.calls, ["event:docker.changed"])
        self.assertEqual(self.logs, [])

    def test_burst_is_coalesced(self):
        self.make("burst")
        self.assertTrue(self.wait_for(lambda: self.calls))
        time.sleep(0.6)
        self.assertEqual(self.calls, ["event:docker.changed"])

    def test_daemon_restart_reconnects_once_and_refreshes(self):
        self.make("restart")
        self.assertTrue(self.wait_for(lambda: self.runs() >= 4 and len(self.calls) >= 2))
        time.sleep(0.6)
        self.assertEqual(self.calls, ["event:docker.changed", "event:docker.changed"])
        down = [l for l in self.logs if "docker events down" in l]
        self.assertEqual(len(down), 1)
        self.assertIn("down", down[0])
        self.assertEqual(len([l for l in self.logs if "docker events back" in l]), 1)

    def test_first_connect_after_failures_refreshes(self):
        self.make("late")
        self.assertTrue(self.wait_for(lambda: self.calls))
        self.assertEqual(self.calls, ["event:docker.changed"])
        self.assertEqual(len([l for l in self.logs if "docker events down" in l]), 1)
        self.assertEqual(len([l for l in self.logs if "docker events back" in l]), 1)

    def test_capability_off_runs_nothing(self):
        self.make("start", cap=False)
        time.sleep(0.4)
        self.assertFalse(os.path.exists(self.counter))
        self.assertEqual(self.calls, [])
        self.assertEqual(self.logs, [])

    def test_default_command(self):
        env = {k: v for k, v in os.environ.items() if k != "HS_LIVE_DOCKER_EVENTS"}
        env["HS_INCUS"] = "/x/incus"
        with unittest.mock.patch.dict(os.environ, env, clear=True):
            cmd = lc.docker_events_cmd()
        # the whole command, word for word
        self.assertEqual(cmd, ["/x/incus", "exec", "docker", "--", "docker", "events", "--format", "{{json .}}",
                               "--filter", "type=container", "--filter", "type=network", "--filter", "type=volume"]
                         + [x for e in lc.DOCKER_ACTIONS for x in ("--filter", "event=" + e)])
        self.assertIn("type=volume", cmd)
        self.assertIn("event=die", cmd)
        self.assertFalse([c for c in cmd if c.startswith("event=exec") or c == "event=health_status"])

    def test_docker_group_wakes_the_docker_topics(self):
        got = {t for t, i in ls.topic_info().items() if "docker" in i["groups"]}
        self.assertEqual(got, {"docker-list", "docker-apps", "docker-status", "docker-health", "docker-containers", "docker-registries"})


FAKE_INCUS = r"""
import sys, time, json
mode, counter = sys.argv[1], sys.argv[2]
try:
    n = int(open(counter).read())
except (OSError, ValueError):
    n = 0
n += 1
open(counter, "w").write(str(n))
def ev(action, name="web", project="default", ctx=None):
    print(json.dumps({"type": "lifecycle", "timestamp": "2026-11-09T10:00:00Z", "project": project, "location": "none",
                      "metadata": {"action": action, "source": "/1.0/instances/" + name, "context": ctx or {}}}), flush=True)
if mode == "start":
    ev("instance-started", ctx={"token": "SECRET-VALUE"})
    ev("instance-exec"); ev("instance-console"); ev("instance-snapshot-created", "web/snap0")
    print(json.dumps({"type": "lifecycle", "metadata": {"action": "image-created", "source": "/1.0/images/abc"}}), flush=True)
    print("not json at all", flush=True)
    time.sleep(30)
elif mode == "burst":
    for i in range(80):
        ev(["instance-started", "instance-stopped", "instance-created", "instance-deleted"][i % 4], "c%d" % (i % 40))
    ev("instance-started", "c1")
    time.sleep(30)
elif mode == "restart":
    if n == 1:
        ev("instance-stopped"); time.sleep(0.1); sys.exit(1)
    if n in (2, 3):
        print("Error: unable to connect to the daemon", flush=True); sys.exit(1)
    time.sleep(30)
"""


class IncusEvents(DockerEvents):
    """IncusWatch with a fake `incus monitor` stream (same harness as DockerEvents)."""
    GROUP = "@instances"

    def setUp(self):
        super().setUp()
        with open(self.fake, "w") as f:
            f.write(FAKE_INCUS)
        self.emitted = []

    def make(self, mode, cap=True, limit=None):
        cmd = "%s %s %s %s" % (shlex.quote(sys.executable), shlex.quote(self.fake), mode, shlex.quote(self.counter))
        p = unittest.mock.patch.dict(os.environ, {"HS_LIVE_INCUS_EVENTS": cmd})
        p.start()
        self.addCleanup(p.stop)
        w = lc.IncusWatch(refresh=self.calls.append, stop=threading.Event(), cap=lambda: cap, logf=self.logs.append,
                          emit=lambda k, s, t, payload=None: self.emitted.append((k, s, t, payload)))
        w.COALESCE, w.MAX_WAIT, w.STABLE, w.BACKOFF, w.CAP_CHECK = 0.2, 1.0, 3.0, (0.05, 0.1), 0.05
        if limit:
            w.LIMIT = limit
        t = threading.Thread(target=w.run, daemon=True)
        self.watchers.append((w, t))
        t.start()
        return w

    def test_start_event_asks_for_one_refresh(self):
        self.make("start")
        self.assertTrue(self.wait_for(lambda: self.calls and self.emitted))
        time.sleep(0.5)
        self.assertEqual(self.calls, ["event:ct.started"])
        self.assertEqual(self.logs, [])

    def test_only_instance_facts_and_no_secrets(self):
        self.make("start")
        self.assertTrue(self.wait_for(lambda: self.emitted))
        time.sleep(0.5)
        self.assertEqual(self.emitted, [("ct.started", "web", "web started",
                                         {"instance": "web", "project": "default", "action": "instance-started"})])
        self.assertNotIn("SECRET", repr(self.emitted))

    def test_burst_is_coalesced_deduped_and_limited(self):
        self.make("burst", limit=25)
        self.assertTrue(self.wait_for(lambda: self.calls))
        time.sleep(0.8)
        self.assertEqual(self.calls, ["event:ct.created", "event:ct.deleted", "event:ct.started", "event:ct.stopped"])
        self.assertEqual(len(self.emitted), 25)
        self.assertEqual(len(set((k, s) for k, s, _, _ in self.emitted)), 25)   # the repeat of c1 started is not written twice
        self.assertEqual({k for k, _, _, _ in self.emitted} - {"ct.started", "ct.stopped", "ct.created", "ct.deleted"}, set())

    def test_daemon_restart_reconnects_once_and_refreshes(self):
        self.make("restart")
        self.assertTrue(self.wait_for(lambda: self.runs() >= 4 and len(self.calls) >= 2))
        time.sleep(0.6)
        self.assertEqual(self.calls, ["event:ct.stopped", "@instances"])   # the stop, then the full refresh after the reconnect
        self.assertEqual(len([l for l in self.logs if "incus events down" in l]), 1)
        self.assertEqual(len([l for l in self.logs if "incus events back" in l]), 1)
        self.assertEqual([e[0] for e in self.emitted], ["ct.stopped"])

    def test_capability_off_runs_nothing(self):
        self.make("start", cap=False)
        time.sleep(0.4)
        self.assertFalse(os.path.exists(self.counter))
        self.assertEqual((self.calls, self.logs, self.emitted), ([], [], []))

    def test_default_command(self):
        env = {k: v for k, v in os.environ.items() if k != "HS_LIVE_INCUS_EVENTS"}
        env["HS_INCUS"] = "/x/incus"
        with unittest.mock.patch.dict(os.environ, env, clear=True):
            self.assertEqual(lc.incus_events_cmd(), ["/x/incus", "monitor", "--type=lifecycle", "--format=json"])

    def test_parse(self):
        def line(action, src, project="p1"):
            return json.dumps({"type": "lifecycle", "project": project, "metadata": {"action": action, "source": src}})
        self.assertEqual(lc.parse_incus_event(line("instance-deleted", "/1.0/instances/db?project=p1")), ("deleted", "db", "p1"))
        for bad in (line("instance-created", "/1.0/instances/a/snapshots/s"), line("instance-exec", "/1.0/instances/a"),
                    line("instance-created", "/1.0/instances/a b"), line("instance-created", "/1.0/instances/a", "x/y"),
                    line("network-created", "/1.0/networks/n"), "[]", "{", ""):
            self.assertIsNone(lc.parse_incus_event(bad), bad)

    def test_instances_group_wakes_ct_list(self):
        got = {t for t, i in ls.topic_info().items() if "instances" in i["groups"]}
        self.assertIn("ct-list", got)

    # the Docker tests inherited from DockerEvents do not apply
    test_docker_group_wakes_the_docker_topics = None
    test_first_connect_after_failures_refreshes = None
    test_burst_is_coalesced = None


if __name__ == "__main__":
    unittest.main()
