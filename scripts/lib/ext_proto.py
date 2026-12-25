#!/usr/bin/env python3
"""Reference runner of the command-extension protocol, version 1 (docs/adr/0010-extension-command-protocol.md). Python stdlib only.

The core side of one call: start the extension process, send ONE request line on its stdin, read JSON lines from its stdout until the
`result` line, enforce the timeout and the cancellation rules, and map the outcome to an exit code. The dispatcher (scripts/lib/hs.sh) runs the rows
flagged `proto` (a package with `protocol = [1]`) through `dispatch` below; tests/ext-proto.sh is the proof.

  ext_proto.py call [--timeout SECONDS] [--grace SECONDS] [--command WORD]... [--lang en|de] [--caller cli|web|boot] -- PROGRAM [ARG...]
      The words after --command are the command words of the request; the arguments after `--` that the program is started with are
      its argv. The request's `argv` is set with --arg VALUE (repeatable). Progress and log lines are copied to stdout as they come,
      then ONE final line {"v":1,"type":"outcome",...} says what the core makes of the call. Exit code: 0 ok, 1 the extension
      answered ok=false, 124 timeout, 130 cancelled (SIGTERM or SIGINT to this runner), 70 protocol error, 69 the program did not start.

  ext_proto.py dispatch --kind user|sys --package NAME --path "<row words>" [--flags FLAGS] -- PROGRAM [ARG...]
      What `hs ext <name> <cmd>` and `hs sys ext <name> <cmd>` run for a protocol row: the command words are the row's words after the
      package name, the argv of the request is ARG..., the timeout is the row's `timeout:<s>` flag (default 30). Nothing but the
      rendered answer goes to stdout (a `sys` row: TSV only), errors to stderr, the exit codes of `call`. PROGRAM is run by its
      extension (.py python3, .sh bash, else directly). A row with the flag `confine` is run through `systemd-run --pipe --wait --property=...`
      with the properties of the package's declared permissions (scripts/lib/ext_confine.py), as the dynamic user hsx-<package> with the state
      folder of the package (scripts/lib/ext_state.py, the same as its service); when that cannot be set up the command does NOT run
      (exit 69). Test knob: HS_SYSTEMD_RUN (the systemd-run program).
      Rendering of result.data: a list = one line per item (a list item = its cells joined by TAB, an object item = its values in key
      order); an object = key TAB value per member; a scalar = itself. An empty or null cell is `-`, a nested value is compact JSON. A user
      row prints result.text when it has one and else the same rendering.

Schema of the messages: docs/api/ext-protocol-v1.schema.json. Knobs for tests: none (every limit is an option or a constant below).
"""
import argparse
import contextlib
import importlib.util
import json
import os
import re
import selectors
import shutil
import signal
import subprocess
import sys
import threading
import time
import uuid

VERSION = 1
MAX_REQUEST = 1 << 20          # bytes of the request line
MAX_LINE = 1 << 20             # bytes of one output line
MAX_TOTAL = 16 << 20           # bytes of all stdout
MAX_STDERR = 64 << 10          # bytes of stderr kept (the rest is read and dropped)
DEFAULT_TIMEOUT = 30           # seconds
MAX_TIMEOUT = 3600
MAX_JOB_TIMEOUT = 7 * 24 * 3600   # a program of an [[operation]] that runs as a job (its time_rule)
DEFAULT_GRACE = 5              # seconds between SIGTERM and SIGKILL
TYPES = ("progress", "log", "event", "result")
LEVELS = ("debug", "info", "warn", "error")
ERROR_CODES = ("failed", "not_found", "bad_request", "unsupported_version", "cancelled", "timeout", "protocol_error")
WORD = re.compile(r"^[a-z0-9][a-z0-9-]*$")
KIND = re.compile(r"^pkg\.[a-z][a-z0-9-]*\.[a-z][a-z0-9-]*$")
EXIT = {"ok": 0, "failed": 1, "timeout": 124, "cancelled": 130, "protocol_error": 70, "spawn_failed": 69}


def make_request(command, argv, lang="en", caller="cli", timeout=DEFAULT_TIMEOUT, secrets=None, input=None, longest=MAX_TIMEOUT):
    command = list(command)
    if not command or not all(WORD.match(w) for w in command):
        raise ValueError("command needs at least one word of a-z, 0-9 and -")
    if lang not in ("en", "de") or caller not in ("cli", "web", "boot"):
        raise ValueError("lang is en|de, caller is cli|web|boot")
    timeout = max(1, min(float(timeout), longest))
    req = {"v": VERSION, "type": "request", "id": uuid.uuid4().hex[:16], "command": command, "argv": [str(a) for a in argv],
           "lang": lang, "caller": caller, "timeout_ms": int(timeout * 1000)}
    if input is not None:    # the fields of an [[operation]] (ADR 0045 amendment A4)
        if not isinstance(input, dict):
            raise ValueError("input is an object")
        req["input"] = input
    if secrets:    # only for a package that declares secrets (ADR 0057): name -> ok|missing|locked, never a value
        req["secrets"] = dict(secrets)
    return req


def check_message(m):
    """None when the stdout line is a valid message of version 1, else the reason."""
    if not isinstance(m, dict):
        return "a message is a JSON object"
    if m.get("v") != VERSION:
        return f"v must be {VERSION}"
    t = m.get("type")
    if t not in TYPES:
        return f"unknown type {t!r}"
    if t == "progress":
        f = m.get("fraction")
        if f is not None and (isinstance(f, bool) or not isinstance(f, (int, float)) or not 0 <= f <= 1):
            return "progress.fraction is a number from 0 to 1"
        if not isinstance(m.get("text", ""), str) or len(m.get("text", "")) > 200:
            return "progress.text is a string of at most 200 characters"
    elif t == "log":
        if m.get("level") not in LEVELS or not isinstance(m.get("text"), str) or len(m["text"]) > 1000:
            return "log needs level (debug|info|warn|error) and text of at most 1000 characters"
    elif t == "event":
        if not isinstance(m.get("kind"), str) or not KIND.match(m["kind"]) or not isinstance(m.get("subject"), str):
            return "event needs kind (pkg.<package>.<what>) and subject (a string)"
        if "level" in m and m["level"] not in ("info", "warn", "error"):
            return "event.level is info|warn|error"
        if "payload" in m and not isinstance(m["payload"], dict):
            return "event.payload is an object"
        if "text" in m and not isinstance(m["text"], str):
            return "event.text is a string"
    elif t == "result":
        if not isinstance(m.get("ok"), bool):
            return "result.ok is a boolean"
        if not m["ok"]:
            e = m.get("error")
            if not isinstance(e, dict) or e.get("code") not in ERROR_CODES or not isinstance(e.get("message"), str):
                return "result with ok=false needs error.code (a known code) and error.message"
        elif "error" in m:
            return "result with ok=true has no error"
    return None


def _stop(proc, grace):
    """SIGTERM to the process group, SIGKILL after the grace time. Returns once the process is gone."""
    try:
        os.killpg(proc.pid, signal.SIGTERM)
    except (ProcessLookupError, PermissionError):
        pass
    try:
        proc.wait(timeout=grace)
    except subprocess.TimeoutExpired:
        pass
    try:   # the group may still hold children of the extension: SIGKILL it either way
        os.killpg(proc.pid, signal.SIGKILL)
    except (ProcessLookupError, PermissionError):
        pass
    proc.wait()


def run(argv_prog, request, timeout=DEFAULT_TIMEOUT, grace=DEFAULT_GRACE, on_message=None, cancel=None, quiet=None, longest=MAX_TIMEOUT):
    """Run one call. `cancel` is a threading.Event; when set the extension is stopped like on SIGTERM. Returns the outcome dict:
    {"ok": bool, "code": ok|failed|timeout|cancelled|protocol_error|spawn_failed, "result": the result message or None,
    "messages": [progress/log/event messages], "stderr": str, "exit": the process exit status or None, "reason": str}."""
    timeout = max(1, min(float(timeout), longest))
    cancel = cancel or threading.Event()
    out = {"ok": False, "code": "protocol_error", "result": None, "messages": [], "stderr": "", "exit": None, "reason": ""}
    line = json.dumps(request, separators=(",", ":")).encode() + b"\n"
    if len(line) > MAX_REQUEST:
        out["reason"] = "request too large"
        return out
    try:
        proc = subprocess.Popen(argv_prog, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                start_new_session=True)
    except OSError as e:
        out.update(code="spawn_failed", reason=str(e))
        return out
    err = bytearray()

    def drain():
        while True:
            b = proc.stderr.read(4096)
            if not b:
                return
            if len(err) < MAX_STDERR:
                err.extend(b[:MAX_STDERR - len(err)])
    th = threading.Thread(target=drain, daemon=True)
    th.start()
    def feed():   # in a thread: an extension that never reads a large request must not block the timeout or a cancel
        try:
            proc.stdin.write(line)
            proc.stdin.close()
        except (BrokenPipeError, OSError, ValueError):
            pass   # the extension did not read its request; the missing result is reported below
    threading.Thread(target=feed, daemon=True).start()

    try:
        deadline = time.monotonic() + (quiet or timeout)
        sel = selectors.DefaultSelector()
        sel.register(proc.stdout, selectors.EVENT_READ)
        fd = proc.stdout.fileno()
        buf = b""
        total = 0
        final = None            # the reason the core stopped the process: timeout | cancelled | protocol_error
        eof = False
        while not eof and final is None:
            if cancel.is_set():
                final = "cancelled"
                break
            left = deadline - time.monotonic()
            if left <= 0:
                final = "timeout"
                break
            if not sel.select(min(left, 0.1)):
                continue
            chunk = os.read(fd, 65536)
            if not chunk:
                eof = True
                break
            total += len(chunk)
            buf += chunk
            if total > MAX_TOTAL or (b"\n" not in buf and len(buf) > MAX_LINE):
                out["reason"] = "output too large"
                final = "protocol_error"
                break
            while b"\n" in buf and final is None:
                raw, buf = buf.split(b"\n", 1)
                if not raw.strip():
                    continue
                if len(raw) > MAX_LINE:
                    out["reason"], final = "line too long", "protocol_error"
                    break
                if out["result"] is not None:
                    out["reason"], final = "output after the result", "protocol_error"
                    break
                try:
                    m = json.loads(raw)
                except ValueError:
                    out["reason"], final = "stdout line is not JSON", "protocol_error"
                    break
                why = check_message(m)
                if why:
                    out["reason"], final = why, "protocol_error"
                    break
                if quiet:    # the longest quiet time, not a limit of the whole run
                    deadline = time.monotonic() + quiet
                if m["type"] == "result":
                    out["result"] = m
                else:
                    out["messages"].append(m)
                    if on_message:
                        try:
                            on_message(m)
                        except Exception:   # a reader that went away must not abort the call
                            on_message = None
        if final is None and buf.strip():
            try:
                m = json.loads(buf)
                why = check_message(m)
                if why or m["type"] != "result" or out["result"] is not None:
                    out["reason"], final = why or "line without newline", "protocol_error"
                else:
                    out["result"] = m
            except ValueError:
                out["reason"], final = "stdout ends in a partial line", "protocol_error"
        if final is not None:
            _stop(proc, grace)
            if final in ("timeout", "cancelled") and out["result"] is None:   # an answer written inside the grace time is kept for the report
                for raw in (buf + proc.stdout.read(MAX_LINE)).splitlines():
                    try:
                        m = json.loads(raw)
                    except ValueError:
                        continue
                    if check_message(m) is None and m["type"] == "result":
                        out["result"] = m
                        break
        else:
            while proc.poll() is None and final is None:   # the result is in or stdout is closed: wait, but stay cancellable
                if cancel.is_set():
                    final = "cancelled"
                elif time.monotonic() >= deadline:
                    final = "timeout"
                else:
                    time.sleep(0.05)
            if final:
                _stop(proc, grace)
    finally:
        if proc.poll() is None:   # an error above must not leave the extension running
            _stop(proc, 0)
    th.join(timeout=2)
    out["exit"] = proc.returncode
    out["stderr"] = err.decode("utf-8", "replace")
    res = out["result"]
    if final in ("timeout", "cancelled"):
        out.update(code=final, reason=f"stopped: {final}")
    elif final == "protocol_error":
        out["code"] = "protocol_error"
    elif res is None:
        out.update(code="protocol_error", reason=out["reason"] or "no result line before the process ended")
    elif res["ok"] and proc.returncode == 0:
        out.update(ok=True, code="ok", reason="")
    elif not res["ok"] and proc.returncode == 1:
        out.update(code="failed", reason=res["error"]["message"])
    else:
        out.update(code="protocol_error", reason=f"result ok={res['ok']} but exit status {proc.returncode}")
    return out


def _cell(v):
    if v is None or v == "" or v == []:
        return "-"
    if isinstance(v, bool):
        return "true" if v else "false"
    if isinstance(v, (dict, list)):
        return json.dumps(v, separators=(",", ":"), ensure_ascii=False)
    return re.sub(r"[\t\r\n]+", " ", str(v)) or "-"


def render(data):
    """The lines of result.data as TSV (see the module doc)."""
    if data is None:
        return []
    if isinstance(data, list):
        lines = []
        for it in data:
            cells = it if isinstance(it, list) else list(it.values()) if isinstance(it, dict) else [it]
            lines.append("\t".join(_cell(c) for c in cells))
        return lines
    if isinstance(data, dict):
        return [_cell(k) + "\t" + _cell(v) for k, v in data.items()]
    return [_cell(data)]


def program_of(prog):
    """The command that starts the extension file PROG[0]."""
    p = prog[0]
    if p.endswith(".py"):
        return ["python3", "-I", p] + prog[1:]
    if p.endswith(".sh"):
        return ["bash", p] + prog[1:]
    return prog


def _lib_module(name):
    spec = importlib.util.spec_from_file_location(name, os.path.join(os.path.dirname(os.path.abspath(__file__)), name + ".py"))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def declared_permissions(package):
    """The permissions of an installed package as a list, None when it declares none; raises OSError when they cannot be read (`pkg.py perms`)."""
    pkg_py = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "pkg.py")
    r = subprocess.run(["python3", pkg_py, "perms", package], stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=30)
    if r.returncode != 0:
        raise OSError("the permissions of %s could not be read" % package)
    lines = r.stdout.splitlines()
    return None if lines == ["-"] else [x for x in lines if x]


def secret_owner(program):
    """The name of the package `program` lies in when its manifest may declare a secret (ADR 0057; pkg-secret.sh reads it properly),
    else None. The name is that of the package folder, as in hs.sh."""
    d = os.path.dirname(os.path.abspath(program))
    while d != os.path.dirname(d):
        manifest = os.path.join(d, "package.toml")
        if os.path.isfile(manifest):
            try:
                with open(manifest, encoding="utf-8", errors="replace") as fh:
                    return os.path.basename(d) if "secrets:" in fh.read() else None
            except OSError:
                return None
        d = os.path.dirname(d)
    return None


def secret_rows(verb, package):
    """The tab separated lines of `pkg-secret.sh <verb> <package>` (open: a private folder with the files; grant: the files for
    LoadCredential=). Raises OSError when it fails: a package that declares secrets then does not run. No value passes through here."""
    script = os.path.join(os.path.dirname(os.path.abspath(__file__)), "pkg-secret.sh")
    r = subprocess.run(["bash", script, verb, package], stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=60)
    if r.returncode != 0:
        raise OSError("the secrets of %s could not be handed over" % package)
    return [line.split("\t") for line in r.stdout.splitlines() if line]


def unit_secrets(package):
    """({name: state}, [systemd properties]) for a unit of the package: one LoadCredential=secret-<name> per secret that is ok."""
    states, props = {}, []
    for name, state, path in secret_rows("grant", package):
        states[name] = state
        if state == "ok":
            props.append("LoadCredential=secret-%s:%s" % (name, path))
    return states, props


def declares_secrets(program):
    return secret_owner(program) is not None


@contextlib.contextmanager
def handed_over(package, is_confined):
    """The secrets of `package` (None: it declares none) for one start of its program (ADR 0057 S4): yields ({name: state}, [systemd
    properties]). A confined program gets LoadCredential= properties; any other gets CREDENTIALS_DIRECTORY, a private folder that is
    removed afterwards. Raises OSError, ValueError, IndexError or subprocess.SubprocessError when they cannot be handed over."""
    states, load, folder = {}, [], None
    try:
        if package and is_confined:
            states, load = unit_secrets(package)
        elif package:
            rows = secret_rows("open", package)
            folder = rows[0][1]
            states = dict(rows[1:])
            os.environ["CREDENTIALS_DIRECTORY"] = folder    # a path, not a value
        yield states, load
    finally:
        if folder:
            shutil.rmtree(folder, ignore_errors=True)
            os.environ.pop("CREDENTIALS_DIRECTORY", None)


def confined(prog, package, extra=()):
    """(command, None) or (None, problem): PROG wrapped in `systemd-run --pipe --wait` with the properties of the declared permissions
    (scripts/lib/ext_confine.py, the same mapping as the service unit: the dynamic user hsx-<package>, #1134). Fails closed: no systemd-run, no
    permissions, a bad path, or a state folder that cannot be prepared = no run. The state is moved only after everything else passed.
    Opt-in per row (flag `confine`), partial by design (ADR 0014, D7). Not tested on hardware yet: the real systemd-run was not run."""
    try:
        perms = declared_permissions(package)
    except (OSError, subprocess.SubprocessError) as e:
        return None, str(e)
    if perms is None:
        return None, "%s does not declare permissions, so its command cannot be confined" % package
    props, _, bad = _lib_module("ext_confine").properties(perms, package, dynamic=True)
    if bad:
        return None, bad
    root = os.environ.get("HS_STATE_DIR") or "/var/lib/hs"
    pkgdir = os.path.abspath(os.path.join(root, "current", package))
    if os.path.isdir(pkgdir):    # an installed package: the empty read-only /var/lib/hs of the unit hides it, so its own program comes back (as ext_service.py does)
        props.append("BindReadOnlyPaths=-" + pkgdir)
    runner = os.environ.get("HS_SYSTEMD_RUN", "systemd-run")
    if not shutil.which(runner):
        return None, "%s is not there, so the command cannot be confined" % runner
    st = _lib_module("ext_state")
    moved, bad = st.prepare(package)
    if bad:
        return None, bad
    if moved == "moved":
        old, pub = st._paths(package)[:2]
        sys.stderr.write("moved the state of %s from %s to %s\n" % (package, old, pub))
    bad = st.repair_owner(package)[1]    # files a root command left behind; a problem is only said
    if bad:
        sys.stderr.write(bad + "\n")
    cmd = [runner, "--pipe", "--wait", "--collect", "--quiet",
           "--description=hs extension command of %s" % package, "--property=KillMode=control-group"]
    cmd += ["--property=" + x for x in props + list(extra)]
    return cmd + ["--"] + prog, None


def timeout_of(flags):
    for f in (flags or "").split(","):
        if f.startswith("timeout:") and f[8:].isdigit():
            return int(f[8:])
    return DEFAULT_TIMEOUT


def dispatch(a):
    prog = a.prog[1:] if a.prog[:1] == ["--"] else a.prog
    if not prog:
        print("usage: ext_proto.py dispatch --kind K --package N --path P [--flags F] -- PROGRAM [ARG...]", file=sys.stderr)
        return 2
    words = a.path.split()
    if a.package not in words:
        print("ext_proto.py: the package name is not in the row words", file=sys.stderr)
        return 2
    words = words[words.index(a.package) + 1:]
    for i, w in enumerate(words):   # a placeholder such as <name> or [x] in the row's words is an argument, not a command word
        if not WORD.match(w):
            words = words[:i]
            break
    lang = "de" if os.environ.get("HS_LANG") == "de" or os.environ.get("LANG", "").startswith("de") else "en"
    caller = os.environ.get("HS_CALLER", "cli")
    caller = "web" if caller in ("ui", "web", "job") else "boot" if caller in ("boot", "timer") else "cli"
    timeout = timeout_of(a.flags)
    cancel = threading.Event()
    for s in (signal.SIGTERM, signal.SIGINT):
        signal.signal(s, lambda *_: cancel.set())

    def show(m):   # progress and log of a user row on stderr; nothing of it on a sys row; events are the core's business (step 5)
        if a.kind == "user" and m["type"] in ("progress", "log") and m.get("text"):
            sys.stderr.write(m["text"] + "\n")
            sys.stderr.flush()
    argv_prog = program_of([prog[0]])
    is_confined = "confine" in [f.strip() for f in (a.flags or "").split(",")]
    os.environ.pop("CREDENTIALS_DIRECTORY", None)    # never somebody else's secrets
    try:
        with handed_over(a.package if secret_owner(prog[0]) else None, is_confined) as (states, load):
            try:
                req = make_request(words, prog[1:], lang, caller, timeout, states)
            except ValueError as e:
                print(f"ext_proto.py: {e}", file=sys.stderr)
                return 2
            if is_confined:
                argv_prog, why = confined(argv_prog, a.package, load)
                if why:
                    print("ext_proto.py: refused, confinement was asked for and cannot be set up: " + why, file=sys.stderr)
                    return EXIT["spawn_failed"]
            o = run(argv_prog, req, timeout, DEFAULT_GRACE, show, cancel)
    except (OSError, ValueError, IndexError, subprocess.SubprocessError) as e:
        print(f"ext_proto.py: {e}", file=sys.stderr)
        return EXIT["spawn_failed"]
    if is_confined:    # after every run, also a failed one: systemd may have made the folder, and root tools need /var/lib/hs/<package> to lead to it
        problem = _lib_module("ext_state").link_after_start(a.package)
        if problem:
            sys.stderr.write(problem + "\n")
    # run() starts PROGRAM without its arguments: they are in the request (argv); the extension is told nothing else
    res = o["result"]
    if o["code"] == "ok":
        text = res.get("text") if a.kind == "user" else None
        lines = [text] if text else render(res.get("data"))
        if lines:
            sys.stdout.write("\n".join(lines) + "\n")
        return 0
    msg = res["error"]["message"] if res and not res["ok"] else o["reason"]
    if o["stderr"].strip() and o["code"] != "failed":
        msg += ": " + o["stderr"].strip().splitlines()[-1]
    sys.stderr.write(msg + "\n")
    return EXIT[o["code"]]


def main(argv):
    ap = argparse.ArgumentParser(prog="ext_proto.py")
    sub = ap.add_subparsers(dest="cmd", required=True)
    c = sub.add_parser("call")
    c.add_argument("--timeout", type=float, default=DEFAULT_TIMEOUT)
    c.add_argument("--grace", type=float, default=DEFAULT_GRACE)
    c.add_argument("--command", action="append", default=[])
    c.add_argument("--arg", action="append", default=[])
    c.add_argument("--lang", default="en")
    c.add_argument("--caller", default="cli")
    c.add_argument("--job", action="store_true", help="a job: the time limit may be as long as a time_rule, print the outcome only")
    c.add_argument("--quiet", type=float, help="with --job: stop after this many seconds without a message, in place of --timeout")
    c.add_argument("--input-stdin", action="store_true", help="the object of the field input comes on stdin")
    c.add_argument("--confine", metavar="PACKAGE", help="run confined with the permissions of PACKAGE (ADR 0014)")
    c.add_argument("prog", nargs=argparse.REMAINDER)
    d = sub.add_parser("dispatch")
    d.add_argument("--kind", choices=("user", "sys"), required=True)
    d.add_argument("--package", required=True)
    d.add_argument("--path", required=True)
    d.add_argument("--flags", default="")
    d.add_argument("prog", nargs=argparse.REMAINDER)
    a = ap.parse_args(argv)
    if a.cmd == "dispatch":
        return dispatch(a)
    prog = a.prog[1:] if a.prog[:1] == ["--"] else a.prog
    if not prog:
        print("usage: ext_proto.py call [options] -- PROGRAM [ARG...]", file=sys.stderr)
        return 2
    cancel = threading.Event()
    for s in (signal.SIGTERM, signal.SIGINT):
        signal.signal(s, lambda *_: cancel.set())
    try:
        given = json.loads(sys.stdin.read(MAX_REQUEST)) if a.input_stdin else None
    except ValueError as e:
        print(f"ext_proto.py: {e}", file=sys.stderr)
        return 2

    def show(m):
        sys.stdout.write(json.dumps(m, separators=(",", ":")) + "\n")
        sys.stdout.flush()
    longest = MAX_JOB_TIMEOUT if a.job else MAX_TIMEOUT
    try:
        with handed_over(secret_owner(prog[0]), bool(a.confine)) as (states, load):
            try:
                req = make_request(a.command, a.arg, a.lang, a.caller, a.quiet or a.timeout, states, given, longest)
            except ValueError as e:
                print(f"ext_proto.py: {e}", file=sys.stderr)
                return 2
            if a.confine:
                prog, why = confined(program_of(prog), a.confine, load)
                if why:
                    print("ext_proto.py: refused, confinement was asked for and cannot be set up: " + why, file=sys.stderr)
                    return EXIT["spawn_failed"]
            o = run(prog, req, a.timeout, a.grace, None if a.job else show, cancel, a.quiet, longest)
    except (OSError, ValueError, IndexError, subprocess.SubprocessError) as e:
        print(f"ext_proto.py: {e}", file=sys.stderr)
        return EXIT["spawn_failed"]
    if a.confine:    # as dispatch: after every run
        problem = _lib_module("ext_state").link_after_start(a.confine)
        if problem:
            sys.stderr.write(problem + "\n")
    show({"v": VERSION, "type": "outcome", "ok": o["ok"], "code": o["code"], "reason": o["reason"], "exit": o["exit"],
          "result": o["result"], "stderr": o["stderr"]})
    return EXIT[o["code"]]


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
