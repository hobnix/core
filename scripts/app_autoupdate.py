#!/usr/bin/env python3
"""Automatic app updates (docs/PLAN-app-lifecycle.md step 13, D12; EXPERIMENTAL, hidden, off, not tested on hardware).

  app_autoupdate.py [--dry-run] [--any-time]
  app_autoupdate.py --apply <app> <instance>... [--any-time]    internal: the second half of one app, started under lib/ilock.sh hold

Runs from a timer (scripts/apps-autoupdate.sh). Does nothing unless the setting appsAutoupdateEnabled is true AND the local time is inside the
quiet window (setting appsAutoupdateWindow, default 03:00-05:00; --any-time skips only this check, for tests). Then, for every installed app whose
policy is `automatic`. An app with several instances (pelican) is handled ONCE, and only when EVERY existing instance of it is `automatic` (else
none is touched: its one recipe changes all of them; an instance without a stored policy is not automatic, no default can be). Steps 3 to 5 cover
every one of them, and one instance that step 2 holds back holds back the app:
  1. only an app of a DEFAULT repository (the package's recorded repository is one of config/package-repos.toml); never an added one;
  2. only a patch or minor change: a different major version (the app, or the package) is never applied, it becomes ONE notification;
     a release that changes `needs`/`requires`, commands.tsv, [web.*] or asks for new permissions is not applied either (one notification);
  3. a snapshot of each instance (manage-ct.sh --snapshot autoupdate-<date>-<time>; if one fails, nothing is updated), then
     `hs pkg update <name> --yes`, then `hs recipe <name>` once;
  4. the declared health check (`hs sys apps health`, waits up to HS_AUTOUPDATE_WAIT s, default 60);
  5. on a failure: restore the snapshots, put the previous package copy back (`pkg rollback`), set the policy to notify, send ONE message. It says
     "put back" only if each of these commands succeeded and the health check (as in 4, then run again) is not unhealthy; else it names what failed
     or that the app does not answer, with the instance and the snapshot. Without a snapshot nothing was changed, and it says that.
Instance locks (ADR 0038, scripts/lib/ilock.sh): steps 1 and 2 hold nothing. For steps 3 to 5 this starts itself again as --apply under
`ilock.sh hold <every existing instance of the app>`, and there asks again whether the switch is on, the instances are the held ones, every one
is automatic and steps 1 and 2 still want the update: the wait for a busy app can be long. The library decides about waiting: a timer waits (and
ends quietly during a pool change), a person is refused at once. A busy app: nothing is changed, the policy stays, and for a timer one message per
app and version names the job. For a timer (HS_CALLER=timer) the quiet window is asked again before an app's first change, when its turn comes
and again under the lock: once it has closed, that app is left as it is (no failure, no message) and a later window tries again; a change already
begun is finished. A person's run asks only at the start. Only manage-ct.sh and recipe.sh get the lock descriptors; no other child gets them or HS_ILOCK_HELD.
A locked step (manage-ct.sh, recipe.sh) runs in a session of its own. After EVERY end of it (done, failed, over its time, or this run stopped by
Ctrl-C, SIGTERM or SIGHUP) every process left in that session gets SIGTERM, then SIGKILL, and nothing goes on before they are gone. One that stays
is named in the message, and nothing is restored over it. A stop of the service reaches them anyway: systemd signals the whole cgroup. It gives
the unit 90 s, so a stopped run uses the STOP_ limits below, one for every part of the way to the message.
An update that is cut off (the second half ends without a result after a snapshot) is NOT restored: one message names the app and the snapshots
taken, and the policy goes to notify. A kill of both halves at once, or a power cut, leaves no message.
A message is sent once per app and reason and version (/var/lib/hs/apps-autoupdate.json), so the next night is quiet.
Exit 0 always (a timer unit must not fail because an app did; the push message says so).
Test knobs: HS_STATE_DIR, HS_SETTINGS_DIR, HS_PKG_CMD, HS_MANAGE_CT, HS_RECIPE_CMD, HS_HEALTH_CMD, HS_NOTIFY_CMD, HS_REPOS_FILE, HS_AUTOUPDATE_NOW (HH:MM),
HS_AUTOUPDATE_WAIT, plus those of app_version.py.
"""
import datetime
import json
import os
import re
import shlex
import signal
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import app_version as av  # noqa: E402

try:
    import fcntl
except ImportError:  # not on Linux: no lock (tests on other systems only)
    fcntl = None

try:
    import tomllib
except ImportError:  # pragma: no cover
    tomllib = None


def setting(key, default=""):
    d = os.environ.get("HS_SETTINGS_DIR") or os.path.join(av.state_dir(), "settings")
    try:
        with open(os.path.join(d, key), encoding="utf-8") as f:
            return f.readline().strip() or default
    except OSError:
        return default


def in_window(now, window):
    """now 'HH:MM'; window 'HH:MM-HH:MM' (may pass midnight). A window that does not parse falls back to the default."""
    m = re.match(r"^(\d\d):(\d\d)-(\d\d):(\d\d)$", window or "")
    if not m:
        m = re.match(r"^(\d\d):(\d\d)-(\d\d):(\d\d)$", "03:00-05:00")
    a, b = int(m[1]) * 60 + int(m[2]), int(m[3]) * 60 + int(m[4])
    h, mi = now.split(":")
    n = int(h) * 60 + int(mi)
    return a <= n < b if a <= b else (n >= a or n < b)


def cmd_of(env, default):
    return shlex.split(os.environ[env]) if os.environ.get(env) else default


def window_open():
    now = os.environ.get("HS_AUTOUPDATE_NOW") or datetime.datetime.now().strftime("%H:%M")
    return in_window(now, setting("appsAutoupdateWindow", "03:00-05:00"))


ANY_TIME = False     # --any-time, set by main(); the second half gets it passed on


# HS_ILOCK_HELD, taken out of the environment by main(): a child learns of the locks only with locked=True
ILOCK_HELD = ""


def lock_fds():
    """The descriptors that HS_ILOCK_HELD names (`all:<fd>:s`, `<instance>:<fd>`). Whether they hold the lock is for lib/ilock.sh to say."""
    return [int(e.split(":")[1]) for e in ILOCK_HELD.split()]


# ── being stopped ──
# Limits of a stopped run, in seconds; tests/apps-autoupdate.sh holds that together they stay well inside systemd's 90.
STOP_TERM_WAIT, STOP_KILL_WAIT = 20, 5     # the second half ends its step: after SIGTERM, after SIGKILL
STOP_APPLY_WAIT = 35                       # the first half waits that long for the second, then kills it
STOP_REAP_WAIT = 5                         # ... and for it to be gone
STOP_CHECK_TIME = 5                        # cut_off: is the app still locked
STOP_NOTIFY_TIME = 25                      # cut_off: the push message


def within(normal, stopped):
    return stopped if STOPPING else normal


class Stop(BaseException):
    """Ctrl-C or a signal to end. Not an Exception: "one app never stops the others" must not catch it."""


STOPPING = False


def on_stop(signum, frame):
    global STOPPING
    if not STOPPING:     # once: a second signal must not cut short the ending of a step
        STOPPING = True
        raise Stop(signum)


def catch_stops():
    for name in ("SIGINT", "SIGTERM", "SIGHUP"):
        number = getattr(signal, name, None)
        if number is not None and signal.getsignal(number) != signal.SIG_IGN:
            signal.signal(number, on_stop)


# ── a step that changes instances ──
ENDING_WAIT = 30     # seconds after SIGTERM, and again after SIGKILL


class StillRunning(Exception):
    """A locked step could not be ended: its processes (self.pids) may still change instances."""

    def __init__(self, pids):
        super().__init__("processes %s" % ", ".join(map(str, pids)))
        self.pids = pids


def session_members(sid):
    """The processes of the session that run (a zombie does not). The session, not only the process group: `timeout` makes a group of its own."""
    found = []
    for entry in os.listdir("/proc"):
        if entry.isdigit():
            try:
                with open("/proc/%s/stat" % entry, "rb") as f:
                    fields = f.read().rsplit(b")", 1)[1].split()
            except (OSError, IndexError):
                continue
            if int(fields[3]) == sid and fields[0] not in (b"Z", b"X"):
                found.append(int(entry))
    return found


def end_session(proc):
    """Ends every process of the step's session and waits for it; returns those that are still there."""
    left = []
    for number, wait in zip((signal.SIGTERM, signal.SIGKILL), within((ENDING_WAIT, ENDING_WAIT), (STOP_TERM_WAIT, STOP_KILL_WAIT))):
        deadline = time.time() + wait
        signalled = set()
        while True:
            proc.poll()     # reaps the step itself
            left = session_members(proc.pid)
            if not left:
                return []
            for pid in set(left) - signalled:     # also one that was started meanwhile
                try:
                    os.kill(pid, number)
                except OSError:
                    pass
                signalled.add(pid)
            if time.time() >= deadline:
                break
            time.sleep(0.1)
    return left


def sh_locked(cmd, timeout):
    """sh() for a command that changes instances: it inherits the locks, in a session of its own. Nothing of that session is left when this
    returns, however the command ended; else StillRunning. What it prints is not read: no pipe that a left process could hold open."""
    p = subprocess.Popen(cmd, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True,
                         env=dict(os.environ, HS_ILOCK_HELD=ILOCK_HELD), pass_fds=lock_fds())
    try:
        try:
            rc = p.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            rc = 124
        left = end_session(p)
    except BaseException:     # this run is stopped: the terminal's Ctrl-C does not reach the other session
        end_session(p)
        raise
    if left:
        raise StillRunning(left)
    return rc, "", ""


def sh(cmd, timeout=1800, locked=False):
    """(returncode, stdout, stderr); a command that cannot start is 127. locked: see sh_locked; it raises StillRunning."""
    try:
        if locked:
            return sh_locked(cmd, timeout)
        r = subprocess.run(cmd, stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=timeout, check=False)
    except (OSError, subprocess.SubprocessError) as e:
        return 127, "", str(e)
    return r.returncode, r.stdout, r.stderr


def run_to_its_end(cmd):
    """(returncode, stdout, stderr) of the second half. It ends its own step; only in a stop that takes too long is it killed. It prints into
    files, so what it said can be read however it ended."""
    with tempfile.TemporaryFile("w+") as out, tempfile.TemporaryFile("w+") as err:
        p = subprocess.Popen(cmd, stdin=subprocess.DEVNULL, stdout=out, stderr=err)
        deadline = None
        while True:
            try:
                p.wait(timeout=None if deadline is None else max(0, deadline - time.time()))
                break
            except Stop:
                p.send_signal(signal.SIGTERM)     # for a signal that reached only this process
                deadline = time.time() + STOP_APPLY_WAIT
            except subprocess.TimeoutExpired:
                p.kill()
                try:
                    p.wait(timeout=STOP_REAP_WAIT)
                except subprocess.TimeoutExpired:
                    pass
                break
        out.seek(0)
        err.seek(0)
        return p.returncode, out.read(), err.read()


def pkg_cmd():
    return cmd_of("HS_PKG_CMD", ["python3", "-I", os.path.join(HERE, "pkg.py")])


def default_repos():
    f = os.environ.get("HS_REPOS_FILE") or os.path.join(os.path.dirname(HERE), "config", "package-repos.toml")
    try:
        with open(f, "rb") as fh:
            return {r.get("name") for r in tomllib.load(fh).get("repo", [])}
    except (OSError, ValueError, AttributeError):
        return set()


def recorded_repo(name):
    try:
        with open(os.path.join(av.state_dir(), "packages", "installed.toml"), "rb") as fh:
            return (tomllib.load(fh).get("package", {}).get(name) or {}).get("repo")
    except (OSError, ValueError, AttributeError):
        return None


def stored_policy(inst):
    try:
        with open(av.record_path(inst), encoding="utf-8") as f:
            for ln in av.top_lines(f.read()):
                m = re.match(r'^policy\s*=\s*"([a-z]+)"\s*$', ln)
                if m:
                    return m.group(1)
    except OSError:
        pass
    return ""


def major(v):
    m = re.match(r"^v?(\d+)", v or "")
    return int(m.group(1)) if m else None


def kv(lines):
    d = {}
    for ln in lines.splitlines():
        p = ln.split("\t")
        if len(p) >= 2 and p[0] not in d:
            d[p[0]] = p[1]
    return d


class Seen:
    """One message per app, reason and version."""

    def __init__(self):
        self.path = os.path.join(av.state_dir(), "apps-autoupdate.json")
        try:
            with open(self.path, encoding="utf-8") as f:
                self.d = json.load(f)
        except (OSError, ValueError):
            self.d = {}

    def new(self, inst, key):
        return self.d.get(inst) != key

    def mark(self, inst, key):
        self.d[inst] = key
        os.makedirs(os.path.dirname(self.path), exist_ok=True)
        with open(self.path + ".new", "w", encoding="utf-8") as f:
            json.dump(self.d, f)
        os.replace(self.path + ".new", self.path)


def notify(title, msg, category):
    cmd = cmd_of("HS_NOTIFY_CMD", ["bash", os.path.join(HERE, "notify.sh"), "--category", category])
    sh(cmd + [title, msg], within(60, STOP_NOTIFY_TIME))


def blocked_by_diff(text):
    """Why a package diff may not be applied unattended (PLAN-packages trust rule), or ''."""
    if "NEW permissions" in text:
        return "it asks for new permissions"
    cur = ""
    for ln in text.splitlines():
        m = re.match(r"^diff --git a/(\S+) b/", ln)
        if m:
            cur = m[1]
            if cur.endswith("commands.tsv"):
                return "it changes its commands"
            continue
        if cur.endswith("package.toml") and re.match(r"^[+-](needs|requires|permissions)\b|^[+-]\s*\[web[.\]]", ln):
            return "it changes what it needs or its web pages"
    return ""


def health_of(inst, wait):
    """healthy | unhealthy | none (no declaration)"""
    cmd = cmd_of("HS_HEALTH_CMD", ["bash", os.path.join(HERE, "apps-list.sh"), "--health"])
    end = time.time() + wait
    while True:
        rc, out, _ = sh(cmd, 60)
        h = ""
        for ln in out.splitlines():
            p = ln.split("\t")
            if p[0] == inst and len(p) > 1:
                h = p[1]
        if not h:
            return "none"
        if h == "healthy":
            return "healthy"
        if time.time() >= end:
            return "unhealthy"
        time.sleep(min(5, max(0.2, end - time.time())))


def update_held(name, insts, target, seen):
    """Starts the second half (--apply) while the app's instances are held; its result line, or what the lock said instead."""
    again = os.path.join(HERE, "apps-autoupdate.sh")     # by this name: it is what somebody else's refusal calls the holder
    # no limit around it: the wait is the library's, and every step inside has its own
    rc, out, err = run_to_its_end(["bash", os.path.join(HERE, "lib", "ilock.sh"), "hold"] + insts + ["--", "bash", again, "--apply", name]
                                  + insts + (["--any-time"] if ANY_TIME else []))
    said = kv(out)
    if "result" in said:
        return said["result"]
    lines = [ln.split("\t") for ln in out.splitlines()]
    taken = [(p[1], p[2]) for p in lines if p[0] == "snapshot" and len(p) == 3]
    taking = [p[1] for p in lines if p[0] == "taking" and len(p) == 3 and p[1] not in dict(taken)]
    if taken:
        return cut_off(name, insts, target, taken, taking)
    if taking:
        return "error: %s: the update ended while the first snapshot was being made; the app was not updated" % name
    if "started" in said:
        return "error: %s: the update ended before its first snapshot; the app was not changed" % name
    if STOPPING:
        return "skip: %s: the run was stopped before the update began" % name
    if said.get("code") == "instance.busy":
        key = "busy:%s" % target
        # a push for the timer only: a person reads the line
        if os.environ.get("HS_CALLER") == "timer" and seen.new(insts[0], key):
            notify("App update not done", "%s %s was not updated: %s Nothing was changed and automatic updates stay on; a later run tries again."
                   % (name, target, said.get("reason", "")), "problem")
            seen.mark(insts[0], key)
        return "busy: %s: %s" % (name, said.get("reason", ""))
    if rc == 0:     # the library's quiet end of a timer
        return "skip: %s: a pool change is running" % name
    return "error: %s: %s" % (name, said.get("reason") or " ".join((err or out).split()) or "status %d" % rc)


def to_notify(insts):
    for i in insts:
        if stored_policy(i) == "automatic":      # a pin set while the update ran stays a pin
            av.set_policy(i, "notify")


def cut_off(name, insts, target, taken, taking):
    """The second half ended after a snapshot without saying how. Nothing is restored: a person decides."""
    to_notify(insts)
    msg = "The automatic update of %s %s was cut off before it was done. Nothing more is done to it by itself." % (name, target)
    msg += " Check the app, or restore it yourself. Snapshots taken: %s." % ", ".join("%s: %s" % t for t in taken)
    if taking:
        msg += " A snapshot of %s was being made: it may be missing or not complete." % " and ".join(taking)
    # asked of the lock: what of the update still runs holds it. Not as a timer: its take ends with 0 during a pool change, held or not
    if sh(["env", "-u", "HS_CALLER", "bash", os.path.join(HERE, "lib", "ilock.sh"), "run", "--wait", "0"] + insts + ["--", "true"],
          within(60, STOP_CHECK_TIME))[0] != 0:
        msg += " An instance of it is still locked, so a command of the update may still be running: wait for it before you restore."
    notify("App update cut off", msg + " Automatic updates are off for it.", "problem")
    return "failed: %s: the update was cut off" % name


def update_one(rows, market, seen, dry, several, held=False):
    """One app. rows: all of its rows, one per existing instance. several: its recipe sets up more than one (pelican), whether all exist or not.
    held: their locks are held (--apply); without them it ends in update_held, before the first change."""
    name = rows[0]["name"]
    insts = [r["instance"] for r in rows]
    inst = insts[0]      # the key of the messages
    pkg = pkg_cmd()
    ct = cmd_of("HS_MANAGE_CT", ["bash", os.path.join(HERE, "manage-ct.sh")])
    repo = recorded_repo(name)
    if repo not in default_repos():
        return "skip: %s is not from a default repository" % name
    row = market.get(name)
    target, pkg_new = rows[0]["offered"], None     # offered comes from the manifest: the same in every row
    if row and row[5] == "update":
        rc, out, _ = sh(pkg + ["show", name, "--repo", repo], 120)     # the release of its own repository, also when another has the name
        info = kv(out) if rc == 0 else {}
        if info.get("status") != "ok":
            return "skip: %s: the new release cannot be read" % name
        pkg_new = info.get("version")
        target = info.get("app_version") if info.get("app_version", "-") != "-" else target
        if info.get("repo") not in default_repos():
            return "skip: %s: the release is not from a default repository" % name
        due = rows
    else:
        due = [r for r in rows if r["offered"] not in ("-", "") and r["offered"] != r["running"]]
        if not due:
            return "current: %s" % name
    if target in ("-", "", None) or any(r["running"] in ("-", "") for r in due):
        return "skip: %s: the running or the offered version is not known" % name
    new_pkg_major = major(pkg_new) if pkg_new else None
    jumps = [r for r in due if major(target) is None or major(target) != major(r["running"])]
    old = (jumps or due)[0]["running"]
    why = ""
    if jumps:
        why = "major"
    elif new_pkg_major is not None and row and major(row[4]) is not None and new_pkg_major != major(row[4]):
        why = "major"
    if why:
        key = "major:%s" % target
        if seen.new(inst, key) and not dry:
            notify("App update waiting", "%s %s is a major update (now %s). It is not applied automatically: update it yourself." % (name, target, old), "info")
            seen.mark(inst, key)
        return "major: %s %s -> %s not applied" % (name, old, target)
    if row and row[5] == "update":
        rc, out, _ = sh(pkg + ["update", name], 120)   # without --yes: prints the diff, then refuses without a terminal
        reason = blocked_by_diff(out)
        if reason:
            key = "manual:%s" % target
            if seen.new(inst, key) and not dry:
                notify("App update waiting", "%s %s is not applied automatically: %s. Update it yourself." % (name, target, reason), "info")
                seen.mark(inst, key)
            return "manual: %s: %s" % (name, reason)
    if dry:
        return "would update: %s %s -> %s" % (name, old, target)
    # the last look before the first change: without the locks when the app's turn comes, with them after the wait
    if os.environ.get("HS_CALLER") == "timer" and not ANY_TIME and not window_open():
        return "skip: %s: the update window has closed; a later window tries again" % name
    if not held:
        return update_held(name, sorted(insts), target, seen)

    # with the time: a snapshot that an earlier run left must not stand in the way of this one
    label = "autoupdate-" + datetime.datetime.now().strftime("%Y%m%d-%H%M%S")
    steps = []

    def healthy():     # False as soon as one instance does not answer its health check
        wait = int(os.environ.get("HS_AUTOUPDATE_WAIT", "60") or 60)
        return all(health_of(i, wait) != "unhealthy" for i in insts)

    def fail_update(what, stuck=None):
        # the way back: the instances first (their data), then the package copy, so both agree again
        broken = []
        if "snapshot" in steps and not stuck:
            steps.append("restoring")
            try:
                for i in insts:
                    if sh(ct + [i, "--restore", label], 900, locked=True)[0] != 0:
                        broken.append("instance snapshot" if len(insts) == 1 else "instance snapshot of %s" % i)
            except StillRunning as e:      # no further restore over it
                stuck = e
        if "package" in steps and not stuck and sh(pkg + ["rollback", name], 120)[0] != 0:
            broken.append("package copy")
        to_notify(insts)
        if len(insts) == 1:
            check = "check the instance %s and its snapshot %s." % (inst, label)
        else:
            check = "check the instances %s and their snapshot %s." % (" and ".join(insts), label)
        if stuck:
            back = "Nothing was put back" if "restoring" not in steps else "The way back did not finish"
            tail = "A command of it could not be ended and may still be running (%s). %s: wait for it, then %s" % (stuck, back, check)
        elif "snapshot" not in steps:      # it failed before the first change
            tail = "Nothing was changed."
        elif broken:
            tail = "Putting it back FAILED (%s): %s" % (" and ".join(broken), check)
        elif not healthy():              # "none" is also a health read that failed: so no message claims a passed check
            tail = "It was restored, but it does not answer its health check: %s" % check
        else:
            tail = "It was put back as it was."
        key = "failed:%s" % target
        if seen.new(inst, key):
            notify("App update failed", "%s %s did not work (%s). %s Automatic updates are off for it." % (name, target, what, tail), "problem")
            seen.mark(inst, key)
        return "failed: %s: %s" % (name, what)

    try:
        for i in insts:      # all of them before the first change
            # "taking" and "snapshot" are read by update_held when this half is cut off
            print("taking\t%s\t%s" % (i, label), flush=True)
            if sh(ct + [i, "--snapshot", label], 900, locked=True)[0] != 0:
                return fail_update("no snapshot could be made")
            print("snapshot\t%s\t%s" % (i, label), flush=True)
        steps.append("snapshot")
        if row and row[5] == "update":
            rc, _, _ = sh(pkg + ["update", name, "--yes"], 600)
            if rc != 0:
                return fail_update("the package could not be updated")
            steps.append("package")
        # --name only for the one instance of a recipe, named unlike it: a recipe with several does not take one instance's name
        own_name = ["--name", inst] if not several and inst != name else []
        recipe = cmd_of("HS_RECIPE_CMD", ["bash", os.path.join(HERE, "recipe.sh")]) + [name] + own_name
        rc, _, _ = sh(recipe, 3600, locked=True)
        if rc != 0:
            return fail_update("its recipe failed")
    except StillRunning as e:
        return fail_update("a step did not end", e)
    if not healthy():
        return fail_update("it does not answer its health check")
    seen.mark(inst, "done:%s" % target)
    return "updated: %s %s -> %s" % (name, old, target)


def installed_apps():
    """recipe -> its rows. recipes-list.sh has one line per recipe with the DEFAULT instance names, so a group is never two installs."""
    apps = {}
    for r in av.rows():
        apps.setdefault(r["name"], []).append(r)
    return apps


def all_automatic(rows):
    return all(stored_policy(r["instance"]) == "automatic" for r in rows)


def read_market():
    rc, out, _ = sh(pkg_cmd() + ["market"], 120)
    market = {}
    for ln in out.splitlines() if rc == 0 else []:
        p = ln.split("\t")
        if len(p) >= 6 and (p[0] not in market or p[4] != "-"):
            market[p[0]] = p      # of several rows of a name, the one that carries the installed copy (its own repository, #933)
    return market


def one_app(rows, market, dry, held=False):
    try:
        several = {r[0] for r in av.recipes_rows() if "," in r[2]}
        # Seen is read anew for each app: the second half of an app writes the file too
        return update_one(rows, market, Seen(), dry, rows[0]["name"] in several, held)
    except Exception as e:  # noqa: BLE001 - one app never stops the others
        if held:     # the second half ends without a result: update_held says what that means, by what was done
            raise
        return "error: %s: %s" % (rows[0]["name"], e)


def apply(name, insts):
    """The second half of one app, under the locks of insts. All of it is asked again: the wait for them can be long."""
    if not set(insts) <= {e.split(":")[0] for e in ILOCK_HELD.split()}:
        return "error: %s: its instances are not locked, so nothing is changed" % name
    if setting("appsAutoupdateEnabled") != "true":
        return "skip: %s: automatic updates were turned off while it waited" % name
    rows = installed_apps().get(name, [])
    if sorted(r["instance"] for r in rows) != sorted(insts):
        return "skip: %s: its instances changed while it waited; a later run tries again" % name
    if not all_automatic(rows):
        return "skip: %s: it is no longer set to automatic" % name
    return one_app(rows, read_market(), False, held=True)


def main(argv):
    global ILOCK_HELD, ANY_TIME
    ILOCK_HELD = os.environ.pop("HS_ILOCK_HELD", "")
    ANY_TIME = "--any-time" in argv
    if argv[:1] == ["--apply"] and len(argv) > 2:
        insts = [a for a in argv[2:] if a != "--any-time"]
        catch_stops()
        try:
            print("started\t%s" % argv[1], flush=True)
            print("result\t%s" % " ".join(apply(argv[1], insts).split()))     # one line, read by update_held
        except Stop:
            return 1     # without a result; its step is ended already (sh_locked)
        return 0
    dry = "--dry-run" in argv
    if setting("appsAutoupdateEnabled") != "true":
        return 0
    if not ANY_TIME and not window_open():
        return 0
    os.makedirs(av.state_dir(), exist_ok=True)
    lock = open(os.path.join(av.state_dir(), "apps-autoupdate.lock"), "w")
    try:
        if fcntl:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except OSError:
        return 0
    catch_stops()
    try:
        todo = [rs for rs in installed_apps().values() if all_automatic(rs)]
        if not todo:
            return 0
        if not dry:
            sh(pkg_cmd() + ["fetch"], 600)
        market = read_market()
        for rs in todo:
            print(one_app(rs, market, dry), flush=True)
            if STOPPING:     # the app that was being updated is reported; no further one is begun
                break
    except Stop:
        print("skip: the run was stopped")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
