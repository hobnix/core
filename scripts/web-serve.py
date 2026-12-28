#!/usr/bin/env python3
"""Web interface backend (machine.toml: webUi = true, hs-web.service). Runs on the HOST as root, never in Incus.

This file is the whole HTTP side of the entry page:
  GET  /api/hello     no login: what the sign-in page shows (storage locked?, realm, three status lines, accent)
  GET  /api/session   the signed-in user and the CSRF token, 401 without a session
  POST /api/login     {realm: "domain"|"local", user, password}; a session cookie comes back
  POST /api/unlock    {passphrase}: opens the encrypted storage (`hs sys unlock stdin`, passphrase on stdin only), only while locked; {status: ok|failed|busy, reason}
  POST /api/logout
  GET  /api/changes/seen   the revision this user has seen in What's new ({rev}, "" = never); session needed
  POST /api/changes/seen   {rev: 40 hex}: remember it for the signed-in user (web-changes-seen.json in the state folder); session + CSRF
  POST /api/live/refresh   {topic}: ask the live collector to read that topic again (the collector counts it up and reads it again); session + CSRF
  POST /api/live/sample    {topic, ms} or {samples: [{topic, ms}, ... up to 20]}: the Live state page says how long after `changed` it showed the new data (#486); any signed-in role, session + CSRF, rate limited, only the numbers are kept (state-db.py live-sample)
  GET  /api/settings-layout  layout.overlay.json: the Settings page of the options of installed capability packages ({} when none), session needed
  GET  /api/sys/...   a read-only `hs sys` call from the allowlist READS below (session needed), e.g. /api/sys/ct/list
  GET  /api/sys/jobs/stream/<unit>  the same job journal as `sys jobs tail`, as server-sent events (one JSON {rows} per look, `event: end` when the unit ended), session needed
  GET  /api/netmap/stream  the byte counters of the network map nodes as server-sent events (one JSON {t, rows} about every 2 s, sampled only while a stream is open, at most HS_WEB_NETMAP_MAX streams), session needed
  GET  /api/events    (?topics=a,b&sid=<id>: only those topics; POST /api/events/subscribe {sid, topics} changes the set of an open stream, D13) server-sent events `changed` ({topic, gen}) (a watcher reads the table `topics` of state.db once a second; a `live:<topic>` counter is sent as `changed` <topic>), `down`/`up` when the heartbeat of hs-live stops or returns; session, same Origin
  GET  /api/board     the dashboard tiles and their stats, only while the dashboard variant is web; a session, or (setting dashboardOpen) a private address
  GET  /api/proxy/status  the VPS status document (machine.toml proxyStatusUrl, env HS_WEB_PROXY_URL; 404 while not configured), session needed
  GET  /api/docs/index|page/<lang>/<slug>|search?q=  the guides (capability docs; `hs docs build` writes them), session needed
  GET  /api/poster/<file>  a poster the web interface drew ($HS_STATE_DIR/posters, name checked), session needed
  GET  /api/pkg/asset/<repo>/<name>/<file>  the svg icon or a png/webp screenshot of a package (`hs sys pkg asset`), names checked, type checked
                      against the bytes, at most 300 KB, sandboxed; session and the role of that row needed
  GET  /theme.css     the colour tokens derived from machine.toml `webAccent`
  GET  /favicon.svg   the logo with that accent (the ring follows light/dark)
  GET  anything else  the built frontend (web/dist), index.html for unknown paths
  POST /api/plan|start  {area, args, confirm, stdin, ...}: a change from the allowlist CHANGES (validate_change), session + CSRF; /api/start also takes
                      the header Idempotency-Key (ADR 0039 rule 13; optional until the api level is raised; one per click): the same key again
                      within 24 h runs nothing and gets the first answer (RequestIds)
Nothing else. Changes (plan/start) will go through the same session check and their own allowlist.

Who may sign in: members of Domain Admins, hn-app-managers or hn-viewers (checked with winbind after ntlm_auth accepted the password;
the highest role wins, ADR 0012), and the one local
account (default adminuser, checked with unix_chkpwd) which is the only way in while the storage is locked and dc1 is down.
Passwords travel on stdin of the helper, never in an argument list.

Protection: random session token in a HttpOnly SameSite=Strict cookie; every POST needs Content-Type application/json, an Origin
that equals the Host, and (after sign-in) the X-CSRF-Token of the session; failed logins are delayed and, after five in ten
minutes, refused for a growing time per client address and per user name. The page is plain HTTP on the home network and
Tailscale: there is NO Zoraxy rule for it (docs/PLAN-web-backend.md).

Usage: web-serve.py [port]      (default 8480). Settings come from the environment (see CONFIG below); every helper command can be replaced
(tests do that).
"""
import base64
import hashlib
import html
import http.server
import ipaddress
import json
import math
import mimetypes
import os
import queue
import re
import importlib.util
import sqlite3
import secrets
import select
import shutil
import signal
import socket
import socketserver
import stat
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.parse
import urllib.request

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import web_terminal as wt      # the in-browser terminal (WebSocket, tickets, pty shell)
import web_vmconsole as vc    # the graphical VM console (Incus VGA console relayed over a WebSocket, ADR 0021)
import live_state as ls        # live state: the topic list, the read side of the state database tables live and heartbeat
import token_store as tk      # API tokens: the store, the per token rate limit, the hourly owner re-check (ADR 0012, step 17)
import first_run as fr         # first-run flag and the one-time console token (docs/adr/0022-first-run-console-token.md)
from hs_ext import (env, runtime_setting, capabilities, applied_recipes, ext_roots, ext_sys_rows, ext_packages, ext_manifest,
                    ext_read, ext_load_web, ext_slots, EXT_NAME, EXT_KINDS, EXT_BLOCKS)

# ─────────────────────────── CONFIG ───────────────────────────
DEFAULT_ACCENT = "#9184d9"


PRIVATE_NETS = [ipaddress.ip_network(n) for n in (
    "10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16", "100.64.0.0/10", "127.0.0.0/8", "::1/128", "fc00::/7", "fe80::/10")]


def private_client(ip):
    """True for an address of the home network, Tailscale or this machine (the open dashboard answers only these); False for anything unparsable."""
    ip = (ip or "").strip()
    if ip.lower().startswith("::ffff:"):
        ip = ip[7:]
    ip = ip.split("%", 1)[0]
    try:
        addr = ipaddress.ip_address(ip)
    except ValueError:
        return False
    return any(addr in net for net in PRIVATE_NETS if net.version == addr.version)


def board_host_ok(host_header, secure=False):
    """The Host header of EVERY request must name this server (checked in do_GET/do_POST; the open dashboard uses the same rule): an IP literal, the host name, <host>.local, a name below the
    gateway's local domain (<site>.<realm>, scripts/lib/localdomain.sh) or <host>.<tailnet>.ts.net or a name in the setting webAllowedHosts. A foreign name (DNS rebinding) is refused."""
    h = (host_header or "").strip().lower()
    if h.startswith("["):
        h = h[1:].split("]", 1)[0]
    elif h.count(":") == 1:
        h = h.split(":", 1)[0]
    if not h:
        return False
    try:
        ipaddress.ip_address(h)
        return True
    except ValueError:
        pass
    h = h.rstrip(".")
    names = {socket.gethostname().lower()}
    name = runtime_setting("hostName") or env("HS_WEB_HOSTNAME", "")
    if name:
        names.add(name.lower())
    if h in names or any(h == n + ".local" for n in names):
        return True
    if h.endswith(".ts.net") and (secure or h.split(".", 1)[0] in names):
        return True       # behind `tailscale serve` any *.ts.net name is ours: Tailscale owns that DNS, and the machine name there can differ from hostName
    extra = (runtime_setting("webAllowedHosts") or env("HS_WEB_ALLOWED_HOSTS", "")).lower().replace(" ", "")
    if extra == "*" or h in [x.rstrip(".") for x in extra.split(",") if x]:
        return True       # the documented escape: machine.toml-free runtime setting webAllowedHosts, `*` = no check
    dom = local_domain()
    return bool(dom) and (h == dom or h.endswith("." + dom))


def local_domain():
    """<siteName>.<realm> of the gateway (same as scripts/lib/localdomain.sh), or ''."""
    import tomllib
    try:
        with open(env("HS_MACHINE_FILE", "/etc/nixos/machine.toml"), "rb") as f:
            realm = str((tomllib.load(f).get("adDomain") or {}).get("realm", "")).strip().lower()
        with open(env("HS_SITE_NAME_FILE", "/etc/hs/site-name"), encoding="utf-8") as f:
            site = f.read().strip().lower()
    except (OSError, ValueError):
        return ""
    return "%s.%s" % (site, realm) if realm and re.fullmatch(r"[a-z0-9]([a-z0-9-]{0,30}[a-z0-9])?", site) else ""


# ── The guides (capability docs): Markdown pages that `hs docs build` writes to <state>/docs-site; the frontend renders them ──
DOCS_LANG = re.compile(r"^(de|en)$")
DOCS_SLUG = re.compile(r"^[a-z0-9][a-z0-9-]{0,100}$")


def docs_root():
    return env("HS_DOCS_OUT", os.path.join(env("HS_STATE_DIR", "/var/lib/hs"), "docs-site"))


def docs_read(rel):
    """the bytes of one file under the docs folder, or None (the name is checked by the callers; the real path must stay inside)"""
    root = os.path.realpath(docs_root())
    full = os.path.realpath(os.path.join(root, rel))
    if not (full.startswith(root + os.sep) and os.path.isfile(full)):
        return None
    try:
        with open(full, "rb") as f:
            return f.read()
    except OSError:
        return None


def docs_search(query, lang=""):
    """Find `query` (case-insensitive, 2 to 80 characters) in the pages: [{lang, slug, title, heading, anchor, snippet}], best first.
    A hit in a title counts most, then one in a heading, then one in the text; at most one result per page and heading."""
    q = (query or "").strip().lower()
    if not 2 <= len(q) <= 80:
        return []
    raw = docs_read("index.json")
    try:
        index = json.loads(raw) if raw else {}
    except ValueError:
        return []
    hits = []
    for lg, info in (index.get("langs") or {}).items():
        if lang and lg != lang:
            continue
        for group in info.get("groups", []):
            for page in group.get("pages", []):
                slug = page.get("slug", "")
                if not DOCS_SLUG.match(slug):
                    continue
                data = docs_read(f"{lg}/{slug}.md")
                if not data:
                    continue
                title = page.get("title", slug)
                score = 10 if q in title.lower() else 0
                heading, anchor, seen, best = "", "", set(), None
                in_code = False
                for line in data.decode("utf-8", "replace").splitlines():
                    if line.lstrip().startswith(("```", "~~~")):
                        in_code = not in_code
                    m = None if in_code else re.match(r"^(#{1,6})\s+(.*?)\s*#*$", line)
                    if m:
                        heading = re.sub(r"[`*_]", "", m.group(2))
                        anchor = re.sub(r"\s", "-", re.sub(r"[^\w\s-]", "", heading.lower(), flags=re.UNICODE).strip())
                        if q in heading.lower():
                            score += 5
                            if best is None or best[0] < 5:
                                best = (5, heading, anchor, heading)
                        continue
                    i = line.lower().find(q)
                    if i >= 0:
                        score += 1
                        if best is None or best[0] < 1:
                            a = max(0, i - 50)
                            cut = re.sub(r"^\s*(?:[-*+]\s+(?:\[[ xX]\]\s+)?|>\s*)", "", line[a:i + len(q) + 80]).strip()
                            best = (1, heading, anchor, ("…" if a else "") + re.sub(r"[*`]", "", cut.replace("\\|", "|")) + ("…" if len(line) > i + len(q) + 80 else ""))
                if score:
                    hits.append((score, lg, slug, title, best))
    hits.sort(key=lambda h: (-h[0], h[1] != "de", h[3].lower()))
    out = []
    for score, lg, slug, title, best in hits[:25]:
        _, heading, anchor, snippet = best if best else (0, "", "", "")
        out.append({"lang": lg, "slug": slug, "title": title, "heading": heading, "anchor": anchor, "snippet": snippet})
    return out


def features(cfg, first_run=None):
    """what the server switched on, for the session answer; setup_wizard = the first-run wizard is still to be shown (never token or expiry)"""
    return {"setup_wizard": bool(first_run) and first_run.wizard() == "open", "terminal": cfg.terminal, "vps": cfg.vps, "capabilities": capabilities(), "extensions": ext_pages(), "slots": ext_slot_list(), "host": socket.gethostname(), "language": runtime_setting("language") or "", "dashboard": runtime_setting("dashboard") or "", "live": True, "topics": live_topic_map()}   # host: the local node's name = the first part of every address (/node/<host>/...)


def live_topic_map():
    """Read URL -> live-state topic, from READS: a string topic is /api/sys/<words>, a pool topic (kind, word) is /api/sys/pool/<word>?pool=<x> for each pool with a live topic.
    The session answer carries it so poll(path) follows the live stream without a topic argument on each page."""
    out = {}
    for words, spec in READS.items():
        t = spec.get("topic")
        base = "/api/sys/" + "/".join(words)
        if isinstance(t, str):
            out[base] = t
        elif isinstance(t, tuple):
            for name in sorted(_live_topic_names()):
                prefix = "%s-%s-" % t
                if name.startswith(prefix) and re.fullmatch(POOL_NAME, name[len(prefix):]):
                    out["%s?pool=%s" % (base, name[len(prefix):])] = name
    return out


_live_names = {"at": 0.0, "names": set()}


def _live_topic_names():
    """the names of the live-state topics (scripts/lib/live-topics.tsv), cached 30 s; unreadable = none"""
    now = time.monotonic()
    if now - _live_names["at"] > 30 or not _live_names["at"]:
        try:
            _live_names["names"] = {t[0] for t in ls.topics()}
        except OSError:
            _live_names["names"] = set()
        _live_names["at"] = now
    return _live_names["names"]


def _runtime(fn):
    """A Config attribute that is looked up in the runtime settings each time it is read; assigning to it (tests) fixes a value."""
    name = fn.__name__

    def get(self):
        ov = self.__dict__.get("_ov", {})
        return ov[name] if name in ov else fn(self)

    def put(self, value):
        self.__dict__.setdefault("_ov", {})[name] = value
    return property(get, put)


class Config:
    @_runtime
    def manager_group(self):                # ADR 0012 / D2: the group of the role app-manager; visible in the domain, so it carries the final prefix
        return runtime_setting("webAppManagerGroup") or env("HS_WEB_APP_GROUP", "hn-app-managers")

    @_runtime
    def viewer_group(self):                 # the group of the role viewer
        return runtime_setting("webViewerGroup") or env("HS_WEB_VIEWER_GROUP", "hn-viewers")

    @_runtime
    def accent(self):                       # main colour (webAccent)
        return runtime_setting("webAccent") or env("HS_WEB_ACCENT", DEFAULT_ACCENT)

    @_runtime
    def proxy_url(self):                    # the VPS status document (proxyStatusUrl); set by the operator only, never from a request
        v = runtime_setting("proxyStatusUrl")
        return v if v is not None else env("HS_WEB_PROXY_URL", "")

    @_runtime
    def terminal(self):                     # the browser terminal (webTerminal): the shell runs as local_user, never as root
        v = runtime_setting("webTerminal")
        return (v == "true") if v is not None else env("HS_WEB_TERMINAL", "") == "1"

    @_runtime
    def vps(self):                          # the buttons vps update / vps watch (vpsHost); the page only needs to know whether they are on
        v = runtime_setting("vpsHost")
        return bool(v if v is not None else env("HS_WEB_VPS_HOST", ""))

    @_runtime
    def term_idle(self):                    # webTerminalIdleMinutes
        return float(runtime_setting("webTerminalIdleMinutes") or env("HS_WEB_TERM_IDLE_MINUTES", "30")) * 60

    @_runtime
    def term_max(self):                     # webTerminalMaxHours
        return float(runtime_setting("webTerminalMaxHours") or env("HS_WEB_TERM_MAX_HOURS", "8")) * 3600

    def __init__(self):
        self.port = int(env("HS_WEB_PORT", "8480"))
        self.bind = env("HS_WEB_BIND", "")
        self.root = env("HS_WEB_ROOT", os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "web", "dist"))
        self.workgroup = env("HS_WEB_WORKGROUP", "")                 # "HOME"; empty = no domain, local account only
        self.realm = env("HS_WEB_REALM", "")                         # "ad.home.lan", only shown
        self.admin_group = env("HS_WEB_ADMIN_GROUP", "Domain Admins")
        self.roles_file = env("HS_WEB_ROLES_FILE", os.path.join(os.path.dirname(os.path.abspath(__file__)), "lib", "sys-roles.tsv"))
        self.local_user = env("HS_WEB_LOCAL_USER", "adminuser")
        self.locked_marker = env("HS_LOCKED_MARKER", "/run/hs/storage-locked")
        self.ntlm_auth = env("HS_WEB_NTLM_AUTH", "ntlm_auth")
        self.wbinfo = env("HS_WEB_WBINFO", "wbinfo")
        self.chkpwd = env("HS_WEB_CHKPWD", "/run/wrappers/bin/unix_chkpwd")
        self.chpasswd = env("HS_WEB_CHPASSWD", "chpasswd")           # first setup only: sets the local admin's password (line "user:password" on stdin)
        self.first_run_file = env("HS_FIRST_RUN_FILE", os.path.join(env("HS_STATE_DIR", "/var/lib/hs"), "first-run.json"))   # "" = no first-run setup
        self.hs = env("HS_WEB_HS", "hs")
        self.idle = int(env("HS_WEB_IDLE_MINUTES", "480")) * 60
        self.max_age = int(env("HS_WEB_MAX_HOURS", "12")) * 3600
        self.shadow = env("HS_WEB_SHADOW", "/etc/shadow")            # the local password field is fingerprinted from here (a changed password ends the local sessions)
        self.fail_delay = float(env("HS_WEB_FAIL_DELAY", "1.0"))     # seconds every failed login waits (tests set 0)
        self.facts_ttl = int(env("HS_WEB_FACTS_TTL", "20"))
        self.changes_seen_file = env("HS_WEB_CHANGES_SEEN_FILE", os.path.join(env("HS_STATE_DIR", "/var/lib/hs"), "web-changes-seen.json"))   # {user: last revision seen in What's new}; "" = memory only
        self.session_file = env("HS_WEB_SESSION_FILE", "/run/hs-web/sessions.json")   # hashes only; "" = sessions stay in memory; the directory is made by systemd (RuntimeDirectory), never here
        # ADR 0037 rule 13: while hobnixd serves the sign-in (group `signin` in webRustRoutes, read once at start), it is the one writer of the session file.
        # The format is the one of #1429: a runtime setting, one line of group names joined by commas without spaces (`skeleton,signin`), written by setting_set
        self.sessions_readonly = "signin" in (runtime_setting("webRustRoutes") or "").split(",")
        self.stale_factor = float(env("HS_WEB_STALE_FACTOR", "40"))   # a cached read may be served up to ttl*factor (and stale_max s) old while it is refreshed in the background
        self.stale_max = float(env("HS_WEB_STALE_MAX", "1800"))      # up to half an hour old is shown at once (X-HS-Age says how old) while a fresh answer is read
        self.plan_ttl = float(env("HS_WEB_PLAN_TTL", "60"))   # a finished plan is answered again for this many seconds (same area and args); 0 = off
        self.cache_file = env("HS_WEB_CACHE_FILE", "/run/hs-web/cache.json")   # the answers survive a restart of this service (tmpfs: not a reboot); "" = memory only
        self.warm_all = env("HS_WEB_WARM_ALL", "0") == "1"          # keep every read without arguments warm (see Warmer), not only the common ones
        self.warm_idle_ttl = float(env("HS_WEB_WARM_IDLE_TTL", "120")) # such a read that nobody has asked for is read again at most this often
        self.seen_for = float(env("HS_WEB_SEEN_FOR", "1800"))         # a read somebody asked for stays in the warm-up for this many seconds
        self.warm_active = float(env("HS_WEB_WARM_ACTIVE", "300"))    # the warm-up runs while a session was seen within this many seconds
        self.warm_pause = float(env("HS_WEB_WARM_PAUSE", "0.2"))
        # behind `tailscale serve` (machine.toml: webTailscale): HTTPS comes from Tailscale, the page listens on loopback only, the proxy names the real client
        self.secure = env("HS_WEB_SECURE", "") == "1"
        self.trust_proxy = env("HS_WEB_TRUST_PROXY", "") == "1"
        # behind hobnix-web (#1429): listen on this Unix socket instead of TCP; the forwarder names the client and the scheme (ADR 0037 rule 3)
        self.legacy_socket = env("HS_WEB_LEGACY_SOCKET", "")
        self.proxy_ttl = float(env("HS_WEB_PROXY_TTL", "8"))
        self.proxy_timeout = float(env("HS_WEB_PROXY_TIMEOUT", "5"))
        # the browser terminal (machine.toml: webTerminal, default false): the shell runs as local_user, never as root
        self.unlock_in_unit = env("HS_WEB_UNLOCK_IN_UNIT", "") == "1"    # the unlock runs in its own systemd unit (set by configuration.nix, tests leave it off)
        # the buttons vps update / vps watch (machine.toml: vpsHost); the page only needs to know whether they are on, the host itself stays here
        self.term_check = float(env("HS_WEB_TERM_CHECK", "3"))
        # the Tasks tab follows a job as a server-sent-events stream (GET /api/sys/jobs/stream/<unit>)
        self.stream_every = float(env("HS_WEB_STREAM_EVERY", "1"))        # seconds between two looks at the journal
        self.stream_max = int(env("HS_WEB_STREAM_MAX", "6"))              # streams open at once (one thread each)
        self.stream_hours = float(env("HS_WEB_STREAM_HOURS", "6"))        # a stream ends after this long; the page reconnects or falls back
        self.netmap_every = float(env("HS_WEB_NETMAP_EVERY", "2"))        # seconds between two samples of the network map counters (only while a stream is open)
        self.netmap_max = int(env("HS_WEB_NETMAP_MAX", "4"))              # /api/netmap/stream open at once (one thread each; they share one sample)
        self.probe_file = env("HS_WEB_PROBE_FILE", "/run/hs-web/probe.tsv")      # hs live measure: when a live:probe counter reached the streams ("" = off)
        self.live_sock = env("HS_LIVE_SOCK", os.path.join(env("HS_RUN_DIR", "/run/hs"), "live.sock"))   # push socket (D11): "" = off, the watcher polls alone
        self.live_push_file = env("HS_LIVE_PUSH_FILE", os.path.join(env("HS_RUN_DIR", "/run/hs"), "live-push.json"))   # the wake counters for hs live load ("" = off)
        self.events_watch = 1.0                                           # seconds between two reads of the change counters (table topics of state.db)
        self.events_ping = 15.0                                           # seconds of silence before a `: ping` on /api/events (tests shorten it)
        self.events_max = int(env("HS_WEB_EVENTS_MAX", "32"))             # /api/events streams open at once
        self.logs_user_max = int(env("HS_WEB_LOGS_USER_MAX", "4"))        # /api/logs/stream: open log streams per user (D15; one child process each)
        self.logs_max = int(env("HS_WEB_LOGS_MAX", "8"))                  # ... and in total, apart from events_max
        self.logs_tick = float(env("HS_WEB_LOGS_TICK", "1"))              # seconds a log stream waits for a line before it looks at the client again
        self.logs_ping = int(env("HS_WEB_LOGS_PING", "15"))               # quiet ticks before a `: ping`


# ─────────────────────────── colours ───────────────────────────
# Nocturne's accent ramp, converted once to OKLCH. A different accent keeps the lightness steps and the relative chroma of
# this ramp and takes its own hue, so every accent gets the same family of tints (text on dark ground, tag grounds, bars).
REF_ACCENT = DEFAULT_ACCENT
REF_RAMP = {100: "#f5f4ff", 200: "#e7e5fe", 300: "#d2cefd", 400: "#b5abfc", 500: "#968ae0",
            600: "#796cbf", 700: "#5d5294", 800: "#423a6a", 900: "#2b2741"}
REF_SECTION = {"section": "#262a60", "section-glow": "#353b80", "section-ghost": "#4c5397"}
HEX_RE = re.compile(r"^#[0-9a-fA-F]{6}$")


def _lin(c):
    return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4


def _gam(c):
    return 12.92 * c if c <= 0.0031308 else 1.055 * (c ** (1 / 2.4)) - 0.055


def hex_to_oklch(h):
    r, g, b = (_lin(int(h[i:i + 2], 16) / 255) for i in (1, 3, 5))
    l = math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b)
    m = math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b)
    s = math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b)
    L = 0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s
    a = 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s
    bb = 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s
    return L, math.hypot(a, bb), math.degrees(math.atan2(bb, a)) % 360


def oklch_to_rgb(L, C, H):
    a, b = C * math.cos(math.radians(H)), C * math.sin(math.radians(H))
    l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3
    m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3
    s = (L - 0.0894841775 * a - 1.2914855480 * b) ** 3
    return (4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
            -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
            -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s)


def oklch_to_hex(L, C, H):
    # Too saturated for sRGB: take chroma away until it fits (keeps lightness and hue).
    for _ in range(40):
        rgb = oklch_to_rgb(L, C, H)
        if all(-0.0005 <= v <= 1.0005 for v in rgb):
            break
        C *= 0.95
    return "#" + "".join("%02x" % round(min(1, max(0, _gam(min(1, max(0, v))))) * 255) for v in rgb)


def valid_accent(value):
    return bool(HEX_RE.fullmatch(value or ""))


def theme_tokens(accent):
    """The custom properties that depend on the accent. The default accent returns the design's own values untouched."""
    if not valid_accent(accent) or accent.lower() == REF_ACCENT:
        accent = REF_ACCENT
        tokens = {"--color-accent": accent}
        tokens.update({"--color-accent-%d" % k: v for k, v in REF_RAMP.items()})
        tokens.update({"--color-" + k: v for k, v in REF_SECTION.items()})
        return tokens
    _, c_ref, h_ref = hex_to_oklch(REF_ACCENT)
    _, c_user, h_user = hex_to_oklch(accent.lower())
    k = c_user / c_ref if c_ref else 1.0

    def derive(ref_hex):
        L, C, H = hex_to_oklch(ref_hex)
        return oklch_to_hex(L, C * k, (H - h_ref + h_user) % 360)

    tokens = {"--color-accent": accent.lower()}
    tokens.update({"--color-accent-%d" % n: derive(v) for n, v in REF_RAMP.items()})
    tokens.update({"--color-" + n: derive(v) for n, v in REF_SECTION.items()})
    return tokens


def theme_css(accent):
    body = "".join("  %s: %s;\n" % kv for kv in theme_tokens(accent).items())
    return ":root {\n%s}\n" % body


def favicon_svg(accent):
    """the mark (web/src/ui/Logo.svelte, .github/branding/logo-auto.svg) with the accent of this server; the ring follows the browser's light/dark"""
    accent = accent.lower() if re.fullmatch(r"#[0-9a-fA-F]{6}", accent or "") else "#9184d9"
    return ('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100" width="64" height="64">'
            '<style>.r{stroke:#17161d}@media (prefers-color-scheme:dark){.r{stroke:#f1f0f6}}</style>'
            '<circle class="r" cx="50" cy="50" r="38" fill="none" stroke-width="6"/>'
            '<path d="M36.5 33.5 L63.5 66.5 M50 50 L36.5 66.5" fill="none" stroke="%s" stroke-width="7"/></svg>' % accent)


# ─────────────────────────── roles (ADR 0012) ───────────────────────────
ROLES = ("viewer", "app-manager", "admin")      # ordered, each includes the one before


def role_ok(have, need):
    """True when the role `have` may do what `need` asks. An unknown role on either side is refused."""
    return have in ROLES and need in ROLES and ROLES.index(have) >= ROLES.index(need)


class RoleTable:
    """The least role of every `hs sys` row: scripts/lib/sys-roles.tsv, generated from docs/api/sys.toml (rust/hobnix-core/examples/openapi). A row is the
    words of the registry with `<name>` for an argument. match(words) takes the words after `hs sys` (more words than the row are fine, a query
    flag at the end too) and answers the role of the best matching row: most fixed words, then the longest. No row = admin (ADR 0012 decision 2),
    and an unreadable table = admin for everything, so a missing file locks a viewer out and never lets one in."""

    def __init__(self, path):
        self.path, self.rows, self.loaded = path, [], False

    def _load(self):
        self.loaded, rows = True, []
        try:
            with open(self.path, encoding="utf-8") as f:
                for line in f:
                    cols = line.rstrip("\n").split("\t")
                    if line.startswith("#") or len(cols) < 2 or cols[1] not in ROLES:
                        continue
                    rows.append((tuple(cols[0].split()), cols[1]))
        except OSError:
            pass
        self.rows = rows

    def match(self, words):
        """-> (role, row words) of the best row, or ("admin", None) when no row fits"""
        if not self.loaded:
            self._load()
        words, best, key = list(words), None, (-1, -1)
        for row, role in self.rows:
            if len(row) > len(words):
                continue
            fixed = 0
            for r, w in zip(row, words):
                if r.startswith("<") and r.endswith(">"):
                    continue
                if r != w:
                    break
                fixed += 1
            else:
                if (fixed, len(row)) > key:
                    best, key = (role, row), (fixed, len(row))
        return best or ("admin", None)

    def need(self, words):
        return self.match(words)[0]


TOKEN_DENIED = frozenset(("token", "users", "secrets", "unlock", "vault", "terminal", "vmconsole"))      # words a bearer token never gets, whatever its role
# A change (plan/start) a token may start: only areas that give no access outliving the token (#944). Every area of CHANGES is in exactly one of the two
# sets (tests/token-test.py fails for a new one); the denied areas can add keys, packages, routes, people or settings that survive a revoked token.
TOKEN_CHANGE_ALLOWED = frozenset(("ct", "backup", "shares", "docker", "docker-app", "docker-registry", "apps", "recipes", "jobs", "notify", "health", "expiry", "iso"))
TOKEN_CHANGE_DENIED = frozenset(("token", "users", "secrets", "ssh-key", "pkg", "config", "system", "routes", "net", "dc", "node", "migrate", "incident",
                                 "pool", "disk", "peers", "testlab", "admin", "setup", "preset", "blueprint", "vps", "parts", "release", "gateway", "fm", "ext", "ops"))

_actor = threading.local()      # who a command runs for: _run hands it to the command as HS_ACTOR (the audit line, scripts/lib/audit.sh); .request = HS_REQUEST_ID


def current_actor():
    return getattr(_actor, "name", "")


def actor_name(user):
    """The name the audit log gets for a signed-in person: the same characters audit_actor keeps (a domain user is WORKGROUP\\anna -> WORKGROUP_anna)."""
    return re.sub(r"[^A-Za-z0-9._@-]", "_", str(user))[:64]


# ─────────────────────────── sign-in checks ───────────────────────────
USER_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$")


def _command_env():
    """The environment of a command: ours, plus HS_ACTOR when a person asked for it, plus HS_REQUEST_ID for a Start that carried one
    (RequestId::from_env in rust/hobnix-core/src/jobs/request.rs). A name and an id only, never a secret."""
    who = current_actor()
    if not who:
        return None
    e = dict(os.environ)
    e["HS_ACTOR"] = who
    e.pop("HS_REQUEST_ID", None)        # never one left over from our own environment
    rid = getattr(_actor, "request", "")
    if rid:
        e["HS_REQUEST_ID"] = rid
    return e


RC_TIMEOUT = 124      # the web server stopped waiting (the time limit passed); the shell's `timeout` uses the same number
RC_NOT_RUN = 127      # the command could not be started


def _run(cmd, stdin=None, timeout=10):
    """-> (rc, stdout). A timeout is RC_TIMEOUT, a command that could not be started RC_NOT_RUN, both with empty output."""
    try:
        p = subprocess.run(cmd, input=stdin, capture_output=True, timeout=timeout, env=_command_env())
        return p.returncode, p.stdout.decode("utf-8", "replace")
    except subprocess.TimeoutExpired:
        return RC_TIMEOUT, ""
    except (OSError, subprocess.SubprocessError):
        return RC_NOT_RUN, ""


_run_plain = _run      # tests replace _run with a fake; while they do, plans go through that fake and the plan cache is off (see _change)


def pkg_asset_type(file, data):
    """the content type of a package picture, or None: the name says the type and the first bytes must agree (the browser never sniffs)"""
    if file.endswith(".png"):
        return "image/png" if data.startswith(b"\x89PNG\r\n\x1a\n") else None
    if file.endswith(".webp"):
        return "image/webp" if data[:4] == b"RIFF" and data[8:12] == b"WEBP" else None
    if file.endswith(".svg"):
        head = data.lstrip(b"\xef\xbb\xbf \t\r\n")[:5].lower()
        return "image/svg+xml" if head.startswith((b"<svg", b"<?xml")) else None
    return None


_pkg_assets = {}       # (repo, name, file) -> (time, type, bytes): a page of cards asks for every icon at once; 300 s, at most 200 kept
_pkg_assets_lock = threading.Lock()


def pkg_asset(hs, repo, name, file):
    """-> (content type, bytes) of a package picture (hs sys pkg asset), (None, b"") when it is refused, too big or not the picture it says"""
    key = (repo, name, file)
    with _pkg_assets_lock:
        hit = _pkg_assets.get(key)
    if hit and time.time() - hit[0] < 300:
        return hit[1], hit[2]
    # at most PKG_ASSET_MAX + 1 bytes are read: a bigger answer is cut off and refused, never held in memory whole; 30 s at most
    try:
        p = subprocess.Popen([hs, "sys", "pkg", "asset", name, file, "--repo", repo], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                             stdin=subprocess.DEVNULL, env=_command_env())
    except (OSError, subprocess.SubprocessError):
        return None, b""
    timer = threading.Timer(30, p.kill)
    timer.start()
    try:
        data = p.stdout.read(PKG_ASSET_MAX + 1)
        if len(data) > PKG_ASSET_MAX:
            p.kill()
        rc = p.wait(timeout=5)
    except (OSError, subprocess.SubprocessError):
        p.kill()
        return None, b""
    finally:
        timer.cancel()
        p.stdout.close()
    if rc != 0 or not data or len(data) > PKG_ASSET_MAX:
        return None, b""
    ctype = pkg_asset_type(file, data)
    if not ctype:
        return None, b""
    with _pkg_assets_lock:
        if len(_pkg_assets) >= 200:
            _pkg_assets.pop(min(_pkg_assets, key=lambda k: _pkg_assets[k][0]), None)
        _pkg_assets[key] = (time.time(), ctype, data)
    return ctype, data


def _client_gone(sock):
    """True when the browser closed the connection (it aborted the request): readable and a peek reads nothing. poll, not select: select
    raises for a descriptor above 1024; an error we cannot read is "not gone" (the plan runs to its end)."""
    try:
        if hasattr(select, "poll"):
            po = select.poll()
            po.register(sock, select.POLLIN)
            readable = bool(po.poll(0))
        else:
            readable = bool(select.select([sock], [], [], 0)[0])
        return readable and sock.recv(1, socket.MSG_PEEK) == b""
    except BlockingIOError:
        return False
    except (OSError, ValueError):
        return False


def _kill_tree(p):
    """End a plan and everything it started (its own session = process group): TERM, up to 2 s for the leader, then KILL to the whole group
    even when the leader is gone (a child may ignore TERM). Never waits forever."""
    kill = getattr(signal, "SIGKILL", signal.SIGTERM)
    for sig in (signal.SIGTERM, kill):
        try:
            if hasattr(os, "killpg"):
                os.killpg(p.pid, sig)
            else:
                p.kill()
        except OSError:
            pass            # ProcessLookupError: the group is gone already
        if sig == kill:
            break
        try:
            p.wait(timeout=2)
        except subprocess.TimeoutExpired:
            pass
    try:
        p.wait(timeout=2)
    except subprocess.TimeoutExpired:
        pass
    for f in (p.stdin, p.stdout):
        try:
            if f:
                f.close()
        except OSError:
            pass


def _run_watched(cmd, stdin=None, timeout=60, gone=None):
    """-> (rc, stdout, how), how = "run" | "timeout" | "gone". Like _run, but polls every 0.2 s and kills the process group when the client
    went away (gone() is True) or the timeout passed. Only for plans: a plan changes nothing, so stopping it is safe. Never for start."""
    try:
        p = subprocess.Popen(cmd, stdin=subprocess.PIPE if stdin is not None else subprocess.DEVNULL, stdout=subprocess.PIPE,
                             stderr=subprocess.DEVNULL, start_new_session=hasattr(os, "killpg"), env=_command_env())
    except (OSError, ValueError):
        return RC_NOT_RUN, "", "run"
    end, data = time.monotonic() + timeout, stdin
    while True:
        try:
            out, _ = p.communicate(input=data, timeout=0.2)
            return p.returncode, out.decode("utf-8", "replace"), "run"
        except subprocess.TimeoutExpired:
            data = None            # communicate() keeps sending the first input; passing it again raises
            how = "gone" if gone is not None and gone() else "timeout" if time.monotonic() > end else None
            if how:
                _kill_tree(p)
                return RC_TIMEOUT, "", how


LOG_KINDS = ("system", "ct", "docker", "events")      # what /api/logs/stream/<kind> can follow


def log_follow_words(kind, query):
    """-> the words after `hs sys` for a log stream, or None when the kind or an argument is not valid (D15). Every value is checked
    against the pattern of the read it replaces, nothing else reaches a command line. `target` is the instance or the app."""
    def one(key, rx, default=""):
        v = (query.get(key) or [default])[0]
        return v if re.fullmatch(rx, v) else None
    lines = one("lines", r"[0-9]{1,4}", "200")
    if lines is None or not 1 <= int(lines) <= 2000:
        return None
    if kind == "ct":
        t = one("target", NAME[1:-1], "")
        return ["ct", "follow", t, lines] if t else None
    if kind == "docker":
        t = one("target", APP[1:-1], "")
        return ["docker", "follow", t, lines] if t else None
    if kind == "events":
        return ["state", "events-follow", lines]
    if kind == "system":
        unit, level = one("unit", r"[a-z0-9-]{1,32}", "all"), one("level", r"err|warning|info", "info")
        if unit is None or level is None:
            return None
        return ["logs", "follow", "--unit", unit, "--level", level, "--lines", lines]
    return None


class Auth:
    """The three questions a sign-in asks. Tests replace this class' methods."""

    def __init__(self, cfg):
        self.cfg = cfg
        self._fp_cache, self._fp_warned = {}, False

    def storage_locked(self):
        return os.path.exists(self.cfg.locked_marker)

    def domain_password_ok(self, user, password):
        """True = accepted, False = refused, None = the helper could not decide (winbind or the domain controller is in trouble).
        squid-2.5-basic helper: one line "<user> <password>", both URL-escaped, answer "OK", "ERR" (wrong) or "BH <message>" (helper error)."""
        # The helper hands the name to winbind as it is, and winbind only knows names with the domain in front (WORKGROUP, a backslash, the user):
        # a bare "anna" is refused (checked on the server). Both fields are URL-unescaped by the helper in this mode (ntlm_auth.c, SQUID_2_5_BASIC),
        # so the user and the password are escaped, the separator is not.
        line = "%s%s%s %s" % (self.cfg.workgroup, chr(92), urllib.parse.quote(user, safe=""), urllib.parse.quote(password, safe=""))
        try:
            p = subprocess.run([self.cfg.ntlm_auth, "--helper-protocol=squid-2.5-basic", "--domain=" + self.cfg.workgroup],
                               input=(line + chr(10)).encode(), capture_output=True, timeout=15)
            rc, out, err = p.returncode, p.stdout.decode("utf-8", "replace").strip(), p.stderr.decode("utf-8", "replace").strip()
        except (OSError, subprocess.SubprocessError) as e:
            print("web login: ntlm_auth could not run: %s" % e.__class__.__name__, flush=True)
            return None
        if out.startswith("OK"):
            return True
        if out.startswith("ERR"):
            return False
        # anything else is the helper failing, not the person typing a wrong password: say what it said (the line it got is not in the log)
        print("web login: ntlm_auth did not decide: rc=%s out=%r err=%r" % (rc, out[:120], err[:200]), flush=True)
        return None

    def domain_in_group(self, user, group):
        wg = self.cfg.workgroup
        rc, out = _run([self.cfg.wbinfo, "--group-info", "%s\\%s" % (wg, group)])
        parts = out.strip().split(":")
        if rc != 0 or len(parts) < 3 or not parts[2].isdigit():
            return False
        rc, out = _run([self.cfg.wbinfo, "-r", "%s\\%s" % (wg, user)])
        return rc == 0 and parts[2] in out.split()

    def domain_reachable(self):
        """True when winbind can reach a domain controller (`wbinfo -t`). A token owner who is in no group while this is False is not gone, the answer is only missing."""
        return not self.storage_locked() and _run([self.cfg.wbinfo, "-t"])[0] == 0

    def domain_is_admin(self, user):
        return self.domain_in_group(user, self.cfg.admin_group)

    def domain_role(self, user):
        """The highest role the person's domain groups give (ADR 0012), or None when they are in none of the three groups.
        A group that does not exist (a domain that never ran `hs users groups`) gives nothing: the sign-in is refused, never widened."""
        if self.domain_is_admin(user):
            return "admin"
        if self.domain_in_group(user, self.cfg.manager_group):
            return "app-manager"
        if self.domain_in_group(user, self.cfg.viewer_group):
            return "viewer"
        return None

    def local_password_ok(self, user, password):
        # unix_chkpwd reads the password (NUL terminated) from stdin; as root it may check any account. Empty passwords never pass.
        if not password:
            return False
        rc, _ = _run([self.cfg.chkpwd, user, "nonull"], stdin=password.encode() + b"\0")
        return rc == 0

    def set_local_password(self, user, password):
        """First setup only. chpasswd reads "user:password" from stdin (never an argument); True when it accepted."""
        rc, _ = _run([self.cfg.chpasswd], stdin=("%s:%s\n" % (user, password)).encode())
        self._fp_cache.pop(user, None)
        return rc == 0

    def local_fingerprint(self, user, fresh=False):
        """sha256 of the password field of the user's /etc/shadow line; it changes when the password changes. "" when it cannot be read
        (then nothing is compared: fail open, logged once). Cached 30 s per user; fresh=True reads the file now (a new sign-in stores it)."""
        now = time.time()
        hit = self._fp_cache.get(user)
        if hit and not fresh and now - hit[0] < 30:
            return hit[1]
        fp = ""
        try:
            with open(self.cfg.shadow, encoding="utf-8", errors="replace") as f:
                for line in f:
                    parts = line.split(":")
                    if parts[0] == user and len(parts) > 1:
                        fp = hashlib.sha256(parts[1].encode()).hexdigest()
                        break
        except OSError:
            pass
        if not fp and not self._fp_warned:
            self._fp_warned = True
            print("web sessions: the password of %s cannot be read from %s; a password change will not end its sessions" % (user, self.cfg.shadow), flush=True)
        self._fp_cache[user] = (now, fp)
        return fp


# ─────────────────────────── state: sessions, throttle, facts ───────────────────────────
def _h(token):
    return hashlib.sha256(token.encode()).hexdigest()


def csrf_for(token):
    """The CSRF token is derived from the cookie token, so a session restored from its hash can hand the same one out again."""
    return base64.urlsafe_b64encode(hashlib.sha256(b"csrf:" + token.encode()).digest()[:24]).decode().rstrip("=")


class Sessions:
    """Sessions live in memory; with cfg.session_file they are also written (only sha256 of the cookie token, user, realm, times) so that a
    restart of hs-web does not sign everybody out. The CSRF token is derived from the cookie token (csrf_for), so nothing secret is stored."""

    KEYS = ("user", "realm", "role", "created", "seen", "ip", "ua", "fp")      # what is written; fp = fingerprint of the local password at sign-in (local sessions only)

    def __init__(self, cfg):
        self.cfg, self.lock, self.items, self.restored, self.saved_at = cfg, threading.Lock(), {}, {}, 0.0
        self.owner_role = None  # App sets this to a function (user, realm) -> the role of a domain person now, or None = gone (#945); None here = no re-check
        self.fp_of = None       # App sets this to Auth.local_fingerprint; tests may leave it None (no password check)
        self.readonly = bool(getattr(cfg, "sessions_readonly", False))
        self.file_mark = None   # (st_mtime_ns, st_size) of the file last read in reader mode
        self._load()

    def _rows(self):
        """The rows of the session file, or None when it cannot be read."""
        try:
            with open(self.cfg.session_file, encoding="utf-8") as f:
                data = json.load(f)
            return {h: {k: r[k] for k in self.KEYS if k in r} for h, r in data.items()
                    if re.fullmatch(r"[0-9a-f]{64}", h) and isinstance(r, dict) and all(k in r for k in ("user", "realm", "created", "seen"))}
        except (OSError, ValueError, AttributeError):
            return None

    def _load(self):
        if not self.cfg.session_file:
            return
        self.restored.update(self._rows() or {})

    def _reload(self):
        """Reader mode (the daemon writes the file): take what the file says when it changed. A row that is gone ends its session here, a new row
        is a session here too; for a row in both, the later `seen` and the file's role count."""
        if not self.readonly or not self.cfg.session_file:
            return
        try:
            st = os.stat(self.cfg.session_file)
            mark = (st.st_mtime_ns, st.st_size)
        except OSError:
            mark = None
        if mark == self.file_mark:
            return
        rows = self._rows() if mark else {}
        if rows is None:
            return      # caught between two writes of another program: the next request reads it
        with self.lock:
            self.file_mark = mark
            for t in list(self.items):
                self._merge(self.items, t, rows.pop(_h(t), None))
            for h in list(self.restored):
                self._merge(self.restored, h, rows.pop(h, None))
            self.restored.update(rows)

    @staticmethod
    def _merge(where, key, row):
        if row is None:
            del where[key]
            return
        s = where[key]
        s["seen"] = max(s["seen"], row["seen"])
        if "role" in row:
            s["role"] = row["role"]
        else:
            s.pop("role", None)

    def _save(self):
        """Caller holds the lock. Never raises; a write that fails leaves the old file. Writes nothing in reader mode."""
        path = self.cfg.session_file
        if self.readonly or not path or not os.path.isdir(os.path.dirname(path)):
            return
        now = self.saved_at = time.time()
        data = dict(self.restored)
        for t, s in self.items.items():
            data[_h(t)] = {k: s[k] for k in self.KEYS if k in s}
        data = {h: r for h, r in data.items() if now - r["seen"] <= self.cfg.idle and now - r["created"] <= self.cfg.max_age}
        tmp = path + ".tmp"
        try:
            fd = os.open(tmp, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
            with os.fdopen(fd, "w", encoding="utf-8") as f:
                json.dump(data, f)
            os.replace(tmp, path)
        except OSError:
            pass

    def create(self, user, realm, ip, ua="", role="admin"):
        token, now = secrets.token_urlsafe(32), time.time()
        s = {"user": user, "realm": realm, "role": role, "csrf": csrf_for(token), "created": now, "seen": now, "ip": ip, "ua": ua[:24]}
        fp = self.fp_of(user, fresh=True) if realm == "local" and self.fp_of else ""      # never the cached one: a password just changed
        if fp:
            s["fp"] = fp
        with self.lock:
            self.items[token] = s
            self._save()
        return token

    @staticmethod
    def sid(token):
        """The public name of a session: 16 hex characters of the token's hash. Never the token."""
        return _h(token)[:16]

    def listing(self, current_token):
        """Every live or restored session that has not expired, newest activity first (no token, no full hash)."""
        self._reload()
        now, cur, rows = time.time(), self.sid(current_token) if current_token else "", []
        with self.lock:
            recs = [(_h(t), s) for t, s in self.items.items()] + list(self.restored.items())
        for h, s in recs:
            if now - s["seen"] > self.cfg.idle or now - s["created"] > self.cfg.max_age:
                continue
            rows.append({"id": h[:16], "user": s["user"], "realm": s["realm"], "created": s["created"], "seen": s["seen"],
                         "ip": s.get("ip", ""), "ua": s.get("ua", ""), "current": h[:16] == cur})
        return sorted(rows, key=lambda r: r["seen"], reverse=True)

    def end(self, sid):
        """End the session with this id; the number ended (0 = no such session)."""
        n = 0
        with self.lock:
            for t in [t for t in self.items if self.sid(t) == sid]:
                del self.items[t]
                n += 1
            for h in [h for h in self.restored if h[:16] == sid]:
                del self.restored[h]
                n += 1
            if n:
                self._save()
        return n

    def end_others(self, current_token, user=None):
        """End every session but this one; with `user` only that person's (a viewer or an app manager never ends somebody else's)."""
        cur, n = self.sid(current_token), 0
        with self.lock:
            for t in [t for t in self.items if self.sid(t) != cur and (user is None or self.items[t]["user"] == user)]:
                del self.items[t]
                n += 1
            for h in [h for h in self.restored if h[:16] != cur and (user is None or self.restored[h]["user"] == user)]:
                del self.restored[h]
                n += 1
            if n:
                self._save()
        return n

    def _find(self, token):
        """Caller holds the lock. The session record; a restored one becomes a live one when its cookie shows up."""
        s = self.items.get(token)
        if s is None and self.restored:
            r = self.restored.pop(_h(token), None)
            if r is not None:
                s = self.items[token] = dict(r, csrf=csrf_for(token), ip=r.get("ip", ""))
        return s

    def fp_changed(self, s, fp_of=None):
        """True when a local session's password changed since sign-in. Caller holds the lock. An unreadable fingerprint ("") is no evidence."""
        fp_of = fp_of or self.fp_of
        if s["realm"] == "local" and s.get("fp") and fp_of:
            cur = fp_of(s["user"])
            return bool(cur) and cur != s["fp"]
        return False

    def get(self, token, locked, fp_of=None):
        """The live session of this cookie token, or None. A domain session has the role its person has NOW, read at most once an hour like a
        token's (ADR 0012 decision 6): gone (disabled, out of all three groups) ends it, a lower role lowers it. Asked outside the lock (the domain may be slow)."""
        s = self._get(token, locked, fp_of)
        if s is None or s["realm"] != "domain" or not self.owner_role:
            return s
        role = self.owner_role(s["user"], s["realm"])
        with self.lock:
            if role is None:
                self.items.pop(token, None)
                self._save()
                return None
            if s.get("role") != role:
                s["role"] = role
                self._save()
        return s

    def _get(self, token, locked, fp_of=None):
        if not token:
            return None
        self._reload()
        fp_of = fp_of or self.fp_of
        with self.lock:
            s, now = self._find(token), time.time()
            if s is None:
                return None
            # a local session ends when the password changed since sign-in (an unreadable fingerprint, "", is no evidence)
            if self.fp_changed(s, fp_of):
                del self.items[token]
                self._save()
                return None
            # dc1 is down while the storage is locked: a domain session cannot be trusted any more
            if now - s["seen"] > self.cfg.idle or now - s["created"] > self.cfg.max_age or (locked and s["realm"] == "domain"):
                del self.items[token]
                self._save()
                return None
            s["seen"] = now
            if now - self.saved_at > 60:
                self._save()
            return s

    def drop(self, token):
        with self.lock:
            self.items.pop(token, None)
            self.restored.pop(_h(token), None)
            self._save()

    def last_seen(self):
        with self.lock:
            seen = [s["seen"] for s in self.items.values()] + [r["seen"] for r in self.restored.values()]
        return max(seen) if seen else 0.0


class Throttle:
    """Five failures in ten minutes lock a key (client address, setup, unlock) for 30 s, doubling each further failure, up to 15 minutes.
    The sign-in does NOT refuse on the user name key (#502): a stranger who guesses wrong for "anna" must not lock anna out. That key only
    records failures and slows the WRONG answers (slow()); the right password is never delayed by it."""

    def __init__(self):
        self.lock, self.fails = threading.Lock(), {}

    def wait(self, *keys):
        now, longest = time.time(), 0
        with self.lock:
            for k in keys:
                e = self.fails.get(k)
                if e and e["until"] > now:
                    longest = max(longest, e["until"] - now)
        return math.ceil(longest)

    def slow(self, key, fail_delay):
        """Extra seconds a wrong answer for this key waits: 0 below 3 failures in ten minutes, then doubling, at most 4 s (0 when fail_delay is 0)."""
        now = time.time()
        with self.lock:
            e = self.fails.get(key)
            n = len([t for t in e["times"] if now - t < 600]) if e else 0
        if n < 3:
            return 0
        return min(4.0 * (fail_delay > 0), fail_delay * 2 ** (n - 3))

    MAX_KEYS = 4096    # user names come from the network: the table must not grow without a bound

    def _prune(self, now):
        """Caller holds the lock. Forget keys that are not locked and have no failure in the last ten minutes; if the table is still full, the oldest go."""
        for k in [k for k, e in self.fails.items() if e["until"] <= now and not [t for t in e["times"] if now - t < 600]]:
            del self.fails[k]
        # still full: the oldest keys that are not locked go (a locked key stays, so a flood of made-up names cannot free an address)
        free = sorted((k for k, e in self.fails.items() if e["until"] <= now), key=lambda k: self.fails[k]["times"][-1] if self.fails[k]["times"] else 0)
        for k in free[:max(0, len(self.fails) - self.MAX_KEYS * 9 // 10)]:      # down to 90 %: the next prunes are far apart
            del self.fails[k]

    def failed(self, *keys):
        now = time.time()
        with self.lock:
            if len(self.fails) >= self.MAX_KEYS:
                self._prune(now)
            for k in keys:
                e = self.fails.setdefault(k, {"times": [], "until": 0})
                e["times"] = [t for t in e["times"] if now - t < 600] + [now]
                over = len(e["times"]) - 4
                if over > 0:
                    e["until"] = now + min(900, 30 * 2 ** (over - 1))

    def ok(self, *keys):
        with self.lock:
            for k in keys:
                self.fails.pop(k, None)


class Facts:
    """The three lines next to the sign-in form, from `hs sys status` (cached: anyone on the network can ask for them)."""

    def __init__(self, cfg):
        self.cfg, self.lock, self.at, self.value = cfg, threading.Lock(), 0, []

    def get(self, locked):
        with self.lock:
            if time.time() - self.at < self.cfg.facts_ttl and self.value:
                return self.value
            self.value = self._read(locked)
            self.at = time.time()
            return self.value

    def _stored(self):
        """-> (rc, out) of the `status` topic from the state database; None when the document is not there (then the command runs)."""
        try:
            doc, _ = live_db_read("status")
        except OSError:
            return None
        return (int(doc["rc"] or 0), str(doc["out"])) if doc and doc["out"] else None

    def _read(self, locked):
        got = self._stored()
        rc, out = got if got else _run([self.cfg.hs, "sys", "status"], timeout=15)
        rows = {}
        for line in out.splitlines():
            f = line.split("\t")
            if f and f[0] not in rows:
                rows[f[0]] = f[1:]
        ok, warn = "ok", "warn"
        facts = []
        if locked:
            facts.append({"dot": warn, "text": "Storage is locked, nothing runs until it is unlocked"})
        else:
            run = rows.get("instances", [])
            if len(run) >= 2:
                lead = "Encryption open · " if rows.get("encryption", [""])[0] == "open" else ""
                facts.append({"dot": ok, "text": "%s%s of %s instances running" % (lead, run[0], run[1])})
        b = rows.get("backup", [])
        if b and b[0] == "ok" and len(b) > 1 and b[1].isdigit():
            h = int(b[1]) // 3600
            facts.append({"dot": ok, "text": "Last backup %s" % ("less than an hour ago" if h < 1 else "%d hours ago" % h if h < 48 else "%d days ago" % (h // 24))})
        elif b and b[0] in ("failed",):
            facts.append({"dot": warn, "text": "The last backup failed"})
        sm = rows.get("smart", [])
        if len(sm) > 1 and sm[1].strip():
            facts.append({"dot": warn, "text": "Disks to look at: %s" % sm[1]})
        if rc != 0 and not facts:
            facts.append({"dot": "off", "text": "Status is not available right now"})
        return facts[:3]


# ─────────────────────────── reads: the allowlist ───────────────────────────
# Every read the pages may ask for is listed here, by the words after `hs sys`. Nothing else is ever run: not a path from the request
# beyond these words, no shell, arguments go in as a list and must match their pattern. tests/web-login-test.py checks that each entry is
# a row of scripts/lib/registry.tsv, so a renamed command cannot silently break a page.
#   kind   tsv  = rows of tab separated fields -> {"rows": [[...]]};  json = the command prints one JSON document;  text = {"text": ...}
#   ttl    seconds the answer is reused (slow reads, many viewers)
#   args   one pattern per required path segment after the words (a container name, a share, ...)
#   query  optional parameters: query name -> (pattern, how it is passed: "--flag" or "" for a positional)
NAME = r"^[A-Za-z0-9][A-Za-z0-9._:@-]{0,63}$"
APP = r"^[a-z0-9][a-z0-9_-]{0,40}$"      # an app (compose project) in the Docker container; logs and files of an app may hold secrets
UNIT = r"^hs-[A-Za-z0-9@._-]{1,80}$"
GROUP = r"^[A-Za-z0-9][A-Za-z0-9._ -]{0,63}$"     # group names may hold spaces (Domain Admins); the path segment is unquoted first
PKG_NAME = r"^[a-z][a-z0-9-]{0,40}$"      # a package and a repository (the names of scripts/lib/pkg_index.py)
PKG_REPO = r"^[a-z][a-z0-9-]{0,40}$"
# a picture of a package: relative, at most four folders, no segment starts with a dot (so no . or ..), svg (the icon) or png/webp (screenshots)
PKG_ASSET = r"^[A-Za-z0-9_-][A-Za-z0-9._-]{0,79}(/[A-Za-z0-9_-][A-Za-z0-9._-]{0,79}){0,3}\.(svg|png|webp)$"
PKG_ASSET_MAX = 300 * 1024      # the largest screenshot pkg_repo.py serves (an icon is at most 20 KB)
FM_LOC = r"^(disk:data-[0-9]{1,3}|pool:(bulk|fast)|cache:bulk|share:[a-z0-9][a-z0-9-]{0,79}|temp:[a-z0-9][a-z0-9-]{0,31})$"     # a place of the file manager
# a share that EXISTS: up to 80 characters, the most Samba takes. A NEW name is at most 41 (SHARE below); older adoptions made longer ones.
SHARE_EXISTING = r"^[a-z0-9][a-z0-9-]{0,79}$"
SHARE_READ = r"^[A-Za-z0-9][A-Za-z0-9._:@-]{0,79}$"       # the reads of one share: the characters of NAME
POOL_NAME = r"^[a-z][a-z0-9]{0,11}$"     # a pool name (hs pool: lower case, at most 12 characters; reserved words are refused by the scripts)
LEGACY_POOLS = [("bulk", "data", "-", "-"), ("fast", "apps", "zfs", "-")]     # no `hs sys pool list` yet: the two fixed pools (kind - = unknown)


class PoolList:
    """The pool rows of `hs sys pool list` (name, role data|apps, kind zfs|snapraid, state), cached 15 s. A failing command = the legacy two pools."""

    def __init__(self):
        self.lock = threading.Lock()
        self.at, self.cached = 0.0, None
        self.fetch = lambda hs: _run_plain([hs, "sys", "pool", "list"], timeout=10)      # tests replace it

    def rows(self, hs):
        with self.lock:
            now = time.monotonic()
            if self.cached is not None and now - self.at < 15:
                return self.cached
            rc, out = self.fetch(hs)
            if rc != 0:
                rows = list(LEGACY_POOLS)
            else:
                rows = []
                for line in out.splitlines():
                    f = line.split("	")
                    if len(f) >= 4 and re.fullmatch(POOL_NAME, f[0]) and f[1] in ("data", "apps") and f[2] in ("zfs", "snapraid"):
                        rows.append((f[0], f[1], f[2], f[3]))
            self.at, self.cached = now, rows
            return rows


POOLS = PoolList()


def pool_change_ok(hs, args):
    """A change of the area pool names a pool that exists (add/adopt: also a new one); close/open/convert only a SnapRAID pool (kind - = unknown)."""
    if len(args) < 2 or not re.fullmatch(POOL_NAME, args[0]):
        return False
    if args[1] in ("add", "adopt", "import"):
        return True
    row = next((r for r in POOLS.rows(hs) if r[0] == args[0]), None)
    if row is None:
        return False
    if args[1] in ("close", "open", "convert"):
        return row[2] in ("snapraid", "-")
    return True


READS = {
    ("status",):{"kind": "tsv", "ttl": 10, "topic": "status"},      # topic: the live-state topic (served from the state database)
    ("deck",): {"kind": "json", "ttl": 8, "topic": "deck"},
    ("ups", "status"): {"kind": "tsv", "ttl": 15, "topic": "ups"},
    ("monitor", "disks"): {"kind": "tsv", "ttl": 15, "topic": "monitor-disks"},
    ("pool", "info"): {"kind": "tsv", "ttl": 15, "query": {"pool": (POOL_NAME, "")},
                       "topic": ("pool", "info")},
    ("pool", "members"): {"kind": "tsv", "ttl": 15, "query": {"pool": (POOL_NAME, "")},
                          "topic": ("pool", "members")},
    ("pool", "state"): {"kind": "tsv", "ttl": 10, "query": {"pool": (POOL_NAME, "")},
                        "topic": ("pool", "state")},     # bulk lock, health-check pause, last scrub / parity sync (lock, paused, scrub <pool>, sync bulk)
    ("incident", "state"): {"kind": "tsv", "ttl": 10, "topic": "incident-state"},     # the storage incident workflow (scripts/storage-incident.sh --state)
    ("storage", "discover"): {"kind": "tsv", "ttl": 30},     # what is on every whole disk (hs sys storage discover); the first-run Storage step
    ("pool", "list"): {"kind": "tsv", "ttl": 15},     # name, role, kind, state of every pool (hs pool)
    ("pool", "disks"): {"kind": "tsv", "ttl": 15, "query": {"role": (r"^adopt$", "--role")}},
    ("disk-health", "list"): {"kind": "tsv", "ttl": 30, "topic": "disk-health"},
    ("state", "disks"): {"kind": "tsv", "ttl": 15, "topic": "disk-inventory"},
    ("live", "status"): {"kind": "tsv", "ttl": 5, "topic": "live"},      # the Data page in live mode: the live topics themselves
    ("live", "inspect"): {"kind": "json", "ttl": 0},      # the Live state page; ttl 0: never cached nor warmed, re-read on each change of topic live
    ("live", "raw"): {"kind": "json", "ttl": 0, "args": [NAME]},      # one topic's stored output for the Live state page (capped in live_state.py)
    ("state", "events"): {"kind": "tsv", "ttl": 10, "query": {"n": (r"^[0-9]{1,4}$", "")}},
    ("testlab", "results"): {"kind": "tsv", "ttl": 10, "topic": "testlab-results"},      # the Test-lab page (capability testlab)
    ("event", "list"): {"kind": "tsv", "ttl": 10, "query": {"n": (r"^[0-9]{1,4}$", ""), "source": (r"^[a-z][a-z0-9-]{0,30}$", "--source"), "after": (r"^[0-9]{1,9}$", "--after"), "before": (r"^[0-9]{1,9}$", "--before")}},      # the event log (docs/adr/0005-events.md)
    ("ct", "list"): {"kind": "tsv", "ttl": 5, "topic": "ct-list"},
    ("netmap", "topology"): {"kind": "tsv", "ttl": 10, "topic": "netmap"},      # the network map graph (docs/PLAN-network-map.md); counters come from the stream
    ("netmap", "counters"): {"kind": "tsv", "ttl": 0},      # the fallback of /api/netmap/stream: the map reads it only while the stream is down
    ("ct", "profiles"): {"kind": "tsv", "ttl": 30, "topic": "ct-profiles"},
    ("ct", "pools"): {"kind": "tsv", "ttl": 15, "topic": "ct-pools"},
    ("ct", "bindings"): {"kind": "tsv", "ttl": 10, "args": [NAME]},
    ("ct", "snapshots"): {"kind": "tsv", "ttl": 10, "args": [NAME]},
    ("jobs", "list"): {"kind": "tsv", "ttl": 10, "topic": "jobs-list"},
    ("jobs", "running"): {"kind": "tsv", "ttl": 3, "topic": "jobs-running"},
    ("jobs", "records"): {"kind": "tsv", "ttl": 0, "query": {"state": (r"^(queued|running|waiting|ok|failed|cancelled|interrupted|skipped)$", "--state"), "n": (r"^[0-9]{1,3}$", "")}},   # job records, newest first (ADR 0004); the page follows job.* events
    ("jobs", "record"): {"kind": "json", "ttl": 0, "args": [r"^[0-9]{8}-[0-9]{6}-[A-Za-z0-9-]{1,60}-[a-z]{4}$"]},
    ("jobs", "tail"): {"kind": "tsv", "ttl": 0, "args": [UNIT], "query": {"from": (r"^[0-9]{1,7}$", "")}},
    ("system", "updates"): {"kind": "tsv", "ttl": 30, "topic": "system-updates"},
    ("release", "show"): {"kind": "tsv", "ttl": 30, "topic": "release-show"},        # the update channel and what the next update does (release-channel.sh)
    ("token", "list"): {"kind": "tsv", "ttl": 5, "query": {"owner": (r"^[A-Za-z0-9][A-Za-z0-9._@-]{0,127}$", "--owner")}},      # a non-admin gets their own (server side, _sys)
    ("ssh-key", "list"): {"kind": "tsv", "ttl": 30, "topic": "ssh-keys"},
    ("node", "list"): {"kind": "tsv", "ttl": 15, "topic": "node-list"},
    ("node", "show"): {"kind": "tsv", "ttl": 15, "args": [NAME]},
    ("changes", "list"): {"kind": "tsv", "ttl": 60, "query": {"from": (r"^[0-9a-f]{7,40}$", "--from"), "since": (r"^[0-9]{4}-[0-9]{2}-[0-9]{2}$", "--since")}},   # What's new
    ("parts", "pending"): {"kind": "tsv", "ttl": 15, "topic": "parts-pending"},
    ("rebuild", "pending"): {"kind": "tsv", "ttl": 15, "topic": "rebuild-pending"},
    ("blueprint", "list"): {"kind": "tsv", "ttl": 60, "topic": "blueprint-list"},                                         # the blueprints (first-run wizard)
    ("preset", "list"): {"kind": "tsv", "ttl": 60, "topic": "preset-list"},                                               # the presets (first-run wizard)
    ("net", "check"): {"kind": "tsv", "ttl": 5},                                                  # the network check rows (Network wizard)
    ("net", "nics"): {"kind": "tsv", "ttl": 15},                                                  # the physical network cards (Network wizard)
    ("parts", "list"): {"kind": "tsv", "ttl": 15, "topic": "parts-list"},                          # the optional parts and whether each is on (Settings)
    ("node", "keyline"): {"kind": "tsv", "ttl": 5, "args": [NAME]},       # the public key line a node's owner has to allow (never the private key)
    ("node", "status"): {"kind": "json", "ttl": 10, "args": [NAME]},    # a remote node over ssh, the word status only
    ("logs", "units"): {"kind": "tsv", "ttl": 300},
    ("logs", "show"): {"kind": "text", "ttl": 5, "query": {
        "unit": (r"^[a-z0-9-]{1,32}$", "--unit"), "level": (r"^(err|warning|info)$", "--level"),
        "since": (r"^(1h|today|boot)$", "--since"), "lines": (r"^[0-9]{1,4}$", "--lines")}},
    ("health", "next"): {"kind": "tsv", "ttl": 15, "topic": "health-next"},
    ("health", "list"): {"kind": "tsv", "ttl": 15, "topic": "health-list"},
    ("health", "info"): {"kind": "tsv", "ttl": 60, "topic": "health-info"},        # info rows of package health checks (the Health page; never a problem)
    ("backup", "state"): {"kind": "tsv", "ttl": 15, "topic": "backup-state"},
    ("backup", "overview"): {"kind": "tsv", "ttl": 30, "topic": "backup-overview"},
    ("backup", "shares"): {"kind": "tsv", "ttl": 30, "topic": "backup-shares"},
    ("shares", "overview"): {"kind": "tsv", "ttl": 30, "topic": "shares-overview"},
    ("shares", "list"): {"kind": "tsv", "ttl": 30},
    ("shares", "acl"): {"kind": "tsv", "ttl": 30, "args": [SHARE_READ]},
    ("shares", "visible"): {"kind": "tsv", "ttl": 30, "args": [SHARE_READ]},
    ("shares", "mounts"): {"kind": "tsv", "ttl": 30, "args": [SHARE_READ]},
    ("shares", "history"): {"kind": "tsv", "ttl": 30, "args": [SHARE_READ]},
    ("users", "list"): {"kind": "tsv", "ttl": 30, "topic": "users-list"},
    ("users", "groups"): {"kind": "tsv", "ttl": 30, "topic": "users-groups"},
    ("vault", "list"): {"kind": "tsv", "ttl": 60, "topic": "vault-list"},
    ("remote", "list"): {"kind": "tsv", "ttl": 30, "topic": "remote-list"},
    ("remote", "codes"): {"kind": "tsv", "ttl": 5, "topic": "remote-list"},      # the open pairing codes: share, server, seconds left (never a code)
    ("unifi", "networks"): {"kind": "tsv", "ttl": 60, "topic": "unifi-networks"},
    ("unifi", "clients"): {"kind": "tsv", "ttl": 30, "topic": "unifi-clients"},
    ("ports", "list"): {"kind": "tsv", "ttl": 60, "topic": "ports-list"},
    ("dns", "list"): {"kind": "tsv", "ttl": 60, "topic": "dns-list"},
    ("cache", "state"): {"kind": "tsv", "ttl": 15},
    ("share", "parity", "state"): {"kind": "tsv", "ttl": 10, "args": [SHARE_EXISTING]},     # per share: limit, default, skip (share-parity.sh --state)
    ("share", "parity", "refused"): {"kind": "tsv", "ttl": 10},     # the shares the last parity sync stopped for (share-parity.sh --refused)
    ("system", "config"): {"kind": "text", "ttl": 60, "topic": "system-config"},
    ("disk", "results"): {"kind": "tsv", "ttl": 30, "args": [NAME]},
    ("disk", "marks"): {"kind": "tsv", "ttl": 10, "topic": "disk-marks"},
    # sleep state per spinning disk and the measured watts (hdparm -C does not wake a disk; only its own counter file under the state dir is written)
    ("disk", "power"): {"kind": "tsv", "ttl": 30},
    # the file manager (fm.sh, docs/PLAN-storage-nas.md): the places, the same-files rule, one page of a folder (a cursor, never the whole tree), a job's state
    ("fm", "locations"): {"kind": "tsv", "ttl": 5, "topic": "fm-locations"},
    ("fm", "pair"): {"kind": "tsv", "ttl": 5, "args": [FM_LOC, FM_LOC]},
    ("fm", "ls"): {"kind": "tsv", "ttl": 0, "args": [FM_LOC], "query": {"path": (r"^[^\x00-\x1f]{0,1024}$", "--path"), "cursor": (r"^[0-9]{1,9}$", "--cursor"),
                                                                        "limit": (r"^[0-9]{1,4}$", "--limit")}},
    ("fm", "trash"): {"kind": "tsv", "ttl": 0, "args": [FM_LOC]},
    ("fm", "du"): {"kind": "tsv", "ttl": 0, "args": [FM_LOC], "query": {"path": (r"^[^\x00-\x1f]{0,1024}$", "--path")}},
    ("fm", "stat"): {"kind": "tsv", "ttl": 0, "args": [FM_LOC], "query": {"path": (r"^[^\x00-\x1f]{1,1024}$", "--path")}},
    ("fm", "progress"): {"kind": "tsv", "ttl": 0, "args": [UNIT]},
    ("disk", "ls"): {"kind": "tsv", "ttl": 5,"args": [r"^data-[0-9]{1,3}$"], "query": {"path": (r"^(?!.*(^|/)\.\.(/|$))(shares|sensitive)(/[^/\x00-\x1f]{1,255}){0,20}$", "--path")}},
    ("state", "smart"): {"kind": "tsv", "ttl": 30, "args": [NAME]},
    ("state", "history"): {"kind": "json", "ttl": 30, "topic": "state-history"},
    ("temp-disk", "raw"): {"kind": "tsv", "ttl": 30, "topic": "temp-disks"},
    ("ct", "storage"): {"kind": "tsv", "ttl": 15, "args": [NAME]},
    ("ct", "users"): {"kind": "tsv", "ttl": 30, "args": [NAME]},
    ("ct", "logs"): {"kind": "text", "ttl": 3, "args": [NAME], "query": {"lines": (r"^[0-9]{1,4}$", "")}},
    ("users", "access"): {"kind": "tsv", "ttl": 30, "args": [NAME]},
    ("users", "group-access"): {"kind": "tsv", "ttl": 30, "args": [GROUP]},
    ("users", "details"): {"kind": "tsv", "ttl": 30, "args": [NAME]},
    ("users", "group-details"): {"kind": "tsv", "ttl": 30, "args": [GROUP]},
    ("shares", "deleted"): {"kind": "tsv", "ttl": 60, "topic": "shares-deleted"},
    ("shares", "principals"): {"kind": "tsv", "ttl": 60, "topic": "shares-principals"},
    ("backup", "find"): {"kind": "tsv", "ttl": 30, "args": [r"^[^\x00-\x1f/\\*?\[\]]{2,80}$"]},
    ("backup", "snapshots"): {"kind": "tsv", "ttl": 30, "query": {"tag": (r"^(shares|host|ct:[a-z][a-z0-9-]{0,40})$", "")}},
    ("system", "doctor"): {"kind": "text", "ttl": 60},
    ("system", "cleanup"): {"kind": "text", "ttl": 60},
    ("system", "report"): {"kind": "text", "ttl": 60},
    # new pages (scripts and registry rows are added with the pages; the contract of each is in its script header)
    ("expiry", "list"): {"kind": "tsv", "ttl": 60, "topic": "expiry"},
    ("iso", "list"): {"kind": "tsv", "ttl": 10, "topic": "iso-list"},
    # Games and Posters are extension packages: their reads are declared in capabilities/<name>/capability.toml ([[web.reads]]), see ext_load_web
    ("hardware",): {"kind": "tsv", "ttl": 10, "topic": "hardware"},
    ("encryption", "list"): {"kind": "tsv", "ttl": 15, "topic": "encryption"},
    ("vault", "usage"): {"kind": "tsv", "ttl": 30, "topic": "vault-usage"},
    ("vault", "uses"): {"kind": "tsv", "ttl": 60, "topic": "vault-uses"},
    ("recipes", "list"): {"kind": "tsv", "ttl": 60, "topic": "recipes-list"},
    ("recipes", "versions"): {"kind": "tsv", "ttl": 60, "topic": "recipes-versions"},
    # the Marketplace: everything installable and the repositories it comes from (pkg-change.sh does the changes)
    ("pkg", "market"): {"kind": "tsv", "ttl": 30, "topic": "pkg-market"},
    ("pkg", "states"): {"kind": "tsv", "ttl": 30, "topic": "pkg-states"},   # the lifecycle stage of every package (ADR 0027)
    ("pkg", "cards"): {"kind": "tsv", "ttl": 120},   # category, icon and tested date of every package (the store cards); the page re-reads it on pkg-market
    # does an app that is not installed fit this server (pkg-fit.sh): free memory and disk space move, so the page re-reads it with the cards.
    # ondemand: only a page that shows it makes it run (no warm-up: idle CPU), and no answer older than the ttl is given ("free right now")
    ("pkg", "fit"): {"kind": "tsv", "ttl": 60, "ondemand": True},
    # one package from its newest verified release (the package page); the pictures it names come from /api/pkg/asset/<repo>/<name>/<file>
    ("pkg", "show"): {"kind": "tsv", "ttl": 60, "args": [PKG_NAME], "query": {"repo": (PKG_REPO, "--repo")}},
    # the versions the repository's index lists for one package (the package page); it changes with a fetch
    ("pkg", "history"): {"kind": "tsv", "ttl": 120, "args": [PKG_NAME], "query": {"repo": (PKG_REPO, "--repo")}},
    ("apps", "list"): {"kind": "tsv", "ttl": 30, "topic": "apps-list"},
    ("apps", "health"): {"kind": "tsv", "ttl": 30, "topic": "apps-health"},
    ("apps", "versions"): {"kind": "tsv", "ttl": 30, "topic": "apps-list"},   # package, offered and running version and the update policy of every installed app (apps-version.sh)
    ("pkg", "capabilities"): {"kind": "tsv", "ttl": 30, "topic": "pkg-market"},   # the capability packages (first-run wizard)
    ("pkg", "repos"): {"kind": "tsv", "ttl": 30, "topic": "pkg-repos"},
    ("pkg", "index"): {"kind": "tsv", "ttl": 60, "topic": "pkg-index"},   # the state of the package index (pkg-refresh.sh): last fetch, error, expiry
    ("dc", "state"): {"kind": "tsv", "ttl": 60, "topic": "dc-state"},
    ("recipes", "asks"): {"kind": "tsv", "ttl": 60, "args": [r"^[a-z0-9][a-z0-9-]{0,40}$"]},
    ("recipes", "steps"): {"kind": "tsv", "ttl": 60, "args": [r"^[a-z0-9][a-z0-9-]{0,40}$"]},
    ("services", "list"): {"kind": "tsv", "ttl": 15, "topic": "services-list"},
    ("services", "show"): {"kind": "tsv", "ttl": 10, "args": [r"^[a-z0-9][a-z0-9-]{0,40}$"]},
    ("services", "app"): {"kind": "tsv", "ttl": 15, "topic": "services-app"},
    ("services", "routes"): {"kind": "tsv", "ttl": 15, "topic": "services-routes"},
    ("services", "local-routes"): {"kind": "tsv", "ttl": 15, "topic": "services-local-routes"},
    ("services", "tiles"): {"kind": "tsv", "ttl": 30, "topic": "services-tiles"},
    ("services", "stats"): {"kind": "tsv", "ttl": 30, "topic": "services-stats"},
    ("gateway", "status"): {"kind": "tsv", "ttl": 30, "topic": "gateway-status"},
    ("gateway", "routes"): {"kind": "tsv", "ttl": 30, "topic": "gateway-routes"},
    ("gateway", "health"): {"kind": "tsv", "ttl": 300, "topic": "gateway-health"},
    ("docker", "list"): {"kind": "tsv", "ttl": 30, "topic": "docker-list"},
    ("docker", "apps"): {"kind": "tsv", "ttl": 30, "topic": "docker-apps"},
    ("docker", "logs"): {"kind": "text", "ttl": 3, "nocache": True, "args": [APP], "query": {"lines": (r"^[0-9]{1,4}$", "")}},     # logs and files of an app may hold secrets
    ("docker", "containers"): {"kind": "tsv", "ttl": 30, "topic": "docker-containers"},     # name project state of every container (the editor checks container_name); no topic
    ("docker", "app"): {"kind": "json", "ttl": 0, "nocache": True, "args": [APP]},     # compose and the real .env text (admin editor); never cached, never in a topic
    ("docker", "rev"): {"kind": "text", "ttl": 0, "nocache": True, "args": [APP]},     # one line, the revision of compose + .env: the open editor polls it
    ("docker", "registries"): {"kind": "tsv", "ttl": 15, "topic": "docker-registries"},     # host user state used_by; never a token
    ("docker", "health"): {"kind": "tsv", "ttl": 15, "topic": "docker-health"},      # container, share, mount: id state fix detail reason (the capability page, the Docker page and the tree read it)
    ("docker", "status"): {"kind": "tsv", "ttl": 15, "topic": "docker-status"},      # the docker wizard: is the container there and owned (key<TAB>value rows)
    ("setup", "list"): {"kind": "tsv", "ttl": 5, "topic": "setup-list"},
    ("config", "list"): {"kind": "tsv", "ttl": 5, "topic": "config-list"},
    ("config", "check"): {"kind": "text", "ttl": 0},
    # notification channels (capability notifications): name, provider, enabled, minprio, quiet, outside, source, ready, categories, caps
    ("notify", "channels"): {"kind": "tsv", "ttl": 10, "topic": "notify-channels"},
    ("notify", "providers"): {"kind": "tsv", "ttl": 60, "topic": "notify-providers"},
}


# ─────────────────────────── changes: plan, then start ───────────────────────────
# A change is `hs sys <area> plan <args>` (what would happen, never changes anything) and then `hs sys <area> start <args> [--confirm <word>]`.
# Like READS this is a closed list: per area the argument patterns that are allowed (alternatives; each argument must match completely).
# The script behind it repeats every check at start, and a plan that has a danger line only starts with its confirm_name typed.
CT = r"^[a-z][a-z0-9-]{0,40}$"
SHARE = r"^[a-z0-9][a-z0-9-]{0,40}$"      # a NEW share (add, rename --to); one that exists: SHARE_EXISTING
ONOFF = r"^(on|off)$"
LABEL = r"^[A-Za-z0-9._-]{1,40}$"
PARITY_FOLDER = r"^[A-Za-z0-9._ -]{1,80}(/[A-Za-z0-9._ -]{1,80}){0,6}$"     # a folder inside a share (share-parity.sh checks again, no ..)
PARITY_LIMIT = r"^([0-9]{1,9}|off|default)$"
# notification channels: the name, and the options of add / set (--set may repeat; the one secret is the first line of stdin)
NOTIFY_CHANNEL = r"^[a-z][a-z0-9-]{0,30}$"
NOTIFY_OPTS = {"--min-priority": (r"^(min|low|default|high|urgent)$", False), "--quiet": (r"^(respect|ignore)$", False),
               "--enabled": (r"^(yes|no)$", False),
               "--categories": (r"^(alarm|status|heartbeat|digest)(,(alarm|status|heartbeat|digest)){0,3}$", False),
               "--set": (r"^[a-z][a-zA-Z0-9_]{0,30}=[^\x00-\x1f]{0,200}$", True), "--secret": (r"^[a-z][a-zA-Z0-9_]{0,30}$", False)}
SNAP = r"^[A-Za-z0-9][A-Za-z0-9._:@-]{0,80}$"
# instance forms: numbers with sane bounds (RAM in MiB, disk in GiB; "none" removes a limit), IPv4, a storage name, a path inside the instance without ".."
CT_RAM = r"^(none|[1-9][0-9]{2,6})$"
CT_CPU = r"^(none|[1-9][0-9]?|1[0-9]{2}|2[0-4][0-9]|25[0-6])$"
CT_DISK = r"^[1-9][0-9]{0,4}$"
IPV4 = r"^(25[0-5]|2[0-4][0-9]|1[0-9]{2}|[1-9]?[0-9])(\.(25[0-5]|2[0-4][0-9]|1[0-9]{2}|[1-9]?[0-9])){3}$"
CT_STORE = r"^[A-Za-z0-9][A-Za-z0-9._-]{0,60}$"
CT_PATH = r"^/(?!.*\.\.)[A-Za-z0-9._/-]{1,120}$"
CT_PROFILE = r"^[A-Za-z0-9][A-Za-z0-9._-]{0,40}$"                                   # a network (VLAN) profile of Incus
CT_BIND = r"^(fast|shares|sensitive):[A-Za-z0-9][A-Za-z0-9._-]{0,60}:(?!.*\.\.)/[A-Za-z0-9._/-]{0,200}(:ro)?$"     # <kind>:<name>:<path inside>[:ro]
POOL = r"^[a-z][a-z0-9-]{0,20}$"
USER_NEW = r"^[A-Za-z][A-Za-z0-9._-]{0,31}$"                       # a new login starts with a letter
FULL_NAME = r"^\w[\w .'-]{0,63}$"                                     # a full name: letters, digits, spaces; never starts with a dash
CHANGE = r"^[A-Za-z0-9][A-Za-z0-9._-]{0,63}:[A-Za-z0-9][A-Za-z0-9._ -]{0,63}=(add|remove)$"     # <user>:<group>=add|remove
# settings the web UI may change (machine.toml keys); everything else (keys, host name, addresses, secrets) stays a terminal job
# schema:begin CONFIG_KEYS (generated by scripts/schema-gen.py; edit config/schema.toml)
CONFIG_KEYS = ("timeZone|language|keyMap|icons|loginMessage|updateChannel|webAllowedHosts|webRustRoutes|"
               "webViewerGroup|webAppManagerGroup|webAccent|webTerminal|recipeQuestionHours|historyStore|"
               "historyDetailDays|historyMaxGB|webTerminalIdleMinutes|webTerminalMaxHours|nic|smbAllow|dhcpRange|"
               "siteName|incusUi|isoDir|syncEveryHours|shareSnapshots|diskSpindownMinutes|fileManagerWrite|setupDone|"
               "backupNewShares|syncMaxRemoved|syncMaxRemovedPercent|backupNewInstances|offsiteDiskDays|"
               "notifySecondMinPriority|notifications|quietHours|autoMitigate|autoMitigateFreeze|autoMitigateBackup|"
               "metrics|metricsDays|metricsMaxGB|deckApi|dockerSize|dockerMemory|dockerCpus|gatewayPublicHttps|"
               "gatewayPublicHttp|gatewayUnknownHostLocal|gatewayUnknownHostPublic|gatewayTunnelPort|"
               "gatewayAcmeEmail|gatewayAcmeStaging|gatewayAcmeChallenge|gatewayAcmeDnsProvider")
# schema:end CONFIG_KEYS
CONFIG_SET = r"^(" + CONFIG_KEYS + r")=[A-Za-z0-9._#:/ ,\[\]-]{0,80}$"     # one --set key=value of `config apply` (hand-written, outside the generated block)
# share forms: a folder name inside the instance (absolute) and inside a share (relative or absolute, both without ..), a SID with its level, a kept folder
CT_PATH = r"^(?!.*\.\.)/[A-Za-z0-9._/-]{0,200}$"
SHARE_PATH = r"^(?!.*\.\.)/?[A-Za-z0-9_][A-Za-z0-9._/ -]{0,200}$"
UIDGID = r"^[0-9]{1,7}:[0-9]{1,7}$"
SHARE_ACCESS = r"^[a-z0-9][a-z0-9-]{0,79}=(read|write|full)$"
SID_LEVEL = r"^S-1-[0-9]{1,12}(-[0-9]{1,12}){1,15}=(none|read|write|full)$"
KEPT = r"^[a-z0-9][a-z0-9-]{0,79}\.deleted-[0-9]{8}$"
DISKID = r"^(?!.*\.\.)[A-Za-z0-9][A-Za-z0-9._:+-]{0,100}$"                 # sda, nvme0n1, ata-WDC_WD40EFRX_WD-1234 (no '/', no '..')
DISKIDS = r"^(?!.*\.\.)[A-Za-z0-9][A-Za-z0-9._:+-]{0,100}(,[A-Za-z0-9][A-Za-z0-9._:+-]{0,100}){0,15}$"
FSTYPE = r"^(ext4|xfs|btrfs)$"
DISKPATH = r"^(?!.*(^|/)\.\.(/|$))(shares|sensitive)(/[^/\x00-\x1f]{1,255}){1,20}$"                 # a folder or file below shares/ or sensitive/ of a data disk
DISKDIR = r"^(?!.*(^|/)\.\.(/|$))(shares|sensitive)(/[^/\x00-\x1f]{1,255}){0,20}$"                 # the same, or a top folder, for listing
FM_PATH = r"^[^\x00-\x1f]{0,1024}$"                                           # a path below a place of the file manager (the script refuses .. and links that leave)
MEMBER = r"^data-[0-9]{1,3}$"                                               # a data disk of the array (hs pool bulk): data-04
PCNAME = r"^[A-Za-z0-9][A-Za-z0-9._-]{0,40}$"
MAC = r"^([0-9A-Fa-f]{2}[:-]){5}[0-9A-Fa-f]{2}$"

TEMP_PART = r"^[a-z][a-z0-9]{1,20}$"                                          # a partition the temp-disk list offers: sdg1, nvme1n1p1
TEMP_NAME = r"^[a-z0-9][a-z0-9-]{0,31}$"                                      # the name of a mounted temp disk (/mnt/temp/<name>)
# the keys of the gateway steps (capabilities/gateway/capability.toml; scripts/gateway-setup.sh GW_KEYS); tests/gateway-setup.sh compares both
GW_SET = (r"^(reverseProxy|gatewayTunnelPort|gatewayPublicHttps|gatewayPublicHttp|proxyDomains|gatewayDirectDomains|gatewayAcmeEmail|"
          r"gatewayAcmeStaging|gatewayAcmeChallenge|gatewayAcmeDnsProvider|gatewayUnknownHostLocal|gatewayUnknownHostPublic)=[A-Za-z0-9.,@_+-]{0,200}$")
# the change area (first path segment of the area of a web change) -> the live-state group it refreshes: scripts/lib/live-areas.tsv; ext/<n> -> ext-<n>
def _load_area_group():
    path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "lib", "live-areas.tsv")
    out = {}
    with open(path, encoding="utf-8") as f:
        for line in f:
            cols = line.rstrip("\n").split("\t")
            if line.startswith("#") or len(cols) < 2:
                continue
            out[cols[0]] = cols[1]
    return out


AREA_GROUP = _load_area_group()


def area_refresh(area):
    """the refresh message for a started change: "@<group>", or "*" for an unknown area"""
    if area.startswith("ext/"):
        return "@ext-" + area[4:]
    g = AREA_GROUP.get(area)
    return "@" + g if g else "*"


# the keys of the docker steps (capabilities/docker/capability.toml; scripts/docker-setup.sh accepts the same ones)
OFFW = r"^[A-Za-z0-9/@:._+=,~%-]{1,200}$"   # one word of an off-site target (backup-change.sh checks it again)
DOCKER_REGISTRY_HOST = r"^[a-z0-9][a-z0-9.-]{0,99}(:[0-9]{1,5})?$"
DOCKER_SET = r"^(dockerManager=(webui|arcane|portainer|none)|dockerSize=[sml])$"
def _config_entries(extra):
    """The `config` entries of CHANGES: the core keys of CONFIG_KEYS plus `extra` (settable keys of installed capability packages, `a|b`)."""
    keys = CONFIG_KEYS + ("|" + extra if extra else "")
    return [[r"^set$", r"^(" + keys + r")$", r"^[A-Za-z0-9._#:/ ,\[\]-]{0,80}$"], [r"^(sync|migrate)$"],
            {"fixed": [r"^apply$"], "opts": {"--set": (r"^(" + keys + r")=[A-Za-z0-9._#:/ ,\[\]-]{0,80}$", True)}, "need": ["--set"]}]


def overlay_dir():
    return os.path.join(env("HS_STATE_DIR", "/var/lib/hs"), "generated")


def overlay_settable():
    """Keys the web may set that installed capability packages brought (config-keys.overlay, column 2 = yes); [] while there is none.
    Only a plain key name is taken, whatever the file says."""
    out = []
    try:
        with open(os.path.join(overlay_dir(), "config-keys.overlay"), encoding="utf-8") as f:
            for line in f:
                col = line.rstrip("\n").split("\t")
                if len(col) > 1 and col[1] == "yes" and re.fullmatch(r"[A-Za-z][A-Za-z0-9]{0,63}", col[0]):
                    out.append(col[0])
    except OSError:
        pass
    return sorted(out)


def overlay_layout():
    """layout.overlay.json (which Settings page shows a package option, the package's page entry) as a dict; {} while there is none or it is unreadable"""
    try:
        with open(os.path.join(overlay_dir(), "layout.overlay.json"), encoding="utf-8") as f:
            d = json.load(f)
        return d if isinstance(d, dict) else {}
    except (OSError, ValueError):
        return {}


OPERATION_NAME = r"^[a-z][a-z0-9-]{0,30}( [a-z][a-z0-9-]{0,30}){1,4}$"
CHANGES = {
    "jobs": [[r"^(run|stop)$", UNIT],
             # ADR 0018: the answer to a question of an interactive recipe run is ONE line on stdin; --by and --role are added by the server, never by the client
             {"fixed": [r"^answer$", r"^[0-9]{8}-[0-9]{6}-[A-Za-z0-9-]{1,60}-[a-z]{4}$"], "opts": {"--seq": (r"^[0-9]{1,9}$", False), "--key": (r"^[A-Za-z][A-Za-z0-9_]{0,40}$", False)}, "need": ["--seq", "--key"], "stdin": True}],
    # the file manager (fm.sh): copy, move, delete, rename, mkdir. The selection (names below --path) is NOT an argument: the body field `selection` (a list of names,
    # at most FM_SELECTION_MAX) goes to the script on stdin, NUL separated, never argv. The script enforces every rule itself; --by (who) is added here, not by the client.
    "fm": [{"fixed": [r"^(copy|move|delete|restore|rename|mkdir)$"],
            "opts": {"--permanent": (None, False), "--from": (FM_LOC, False), "--to": (FM_LOC, False), "--path": (FM_PATH, False), "--to-path": (FM_PATH, False),
                     "--conflict": (r"^(skip|rename|newer|overwrite)$", False), "--verify": (r"^(size|checksum)$", False), "--parity-after": (None, False),
                     "--newname": (r"^[^\x00-\x1f/]{1,255}$", False), "--conflicts": (None, False)},
            "selection": True}],
    # one public key line (type, base64 body, optional comment; no newline: fullmatch + the character classes) / the id column of `ssh-key list`
    # API tokens (token-change.sh): --by (who asks) and --cap (their role) are added by the server, never by the client; the token comes back once as `secret token`
    "token": [{"fixed": [r"^create$", r"^[A-Za-z0-9][A-Za-z0-9._-]{0,39}$"], "opts": {"--role": (r"^(viewer|app-manager|admin)$", False), "--days": (r"^[0-9]{1,3}$", False)}},
              [r"^revoke$", r"^[A-Za-z0-9][A-Za-z0-9._-]{0,39}$"]],
    "ssh-key": [[r"^add$", r"(ssh-ed25519|ssh-rsa|ecdsa-sha2-nistp(256|384|521)|sk-ssh-ed25519@openssh\.com|sk-ecdsa-sha2-nistp256@openssh\.com) "
                           r"[A-Za-z0-9+/]{16,700}={0,3}( [A-Za-z0-9@._:+=, -]{1,100})?"],
                [r"^remove$", r"[A-Za-z0-9][A-Za-z0-9@._:+/= -]{0,100}"]],
    # pool-change.sh: only the options each action defines; a passphrase (--encrypt) travels on stdin, never in the arguments
    "pool": [{"fixed": [POOL_NAME, r"^add$"],
              "opts": {"--disks": (DISKIDS, False), "--role": (r"^(data|parity)$", False), "--fs": (FSTYPE, False), "--encrypt": (None, False),
                      "--use": (r"^(data|apps)$", False), "--kind": (r"^(zfs|snapraid)$", False)}, "stdin": True},
             # import: a ZFS pool that is on the disks already (pool-import.sh; the confirm word is a disk of the pool)
             {"fixed": [POOL_NAME, r"^import$"], "opts": {"--use": (r"^data$", False)}},
             {"fixed": [POOL_NAME, r"^adopt$"],
              "opts": {"--disks": (DISKIDS, False), "--merge": (None, False), "--chown": (None, False)}},
             # replace and remove always name the member (a bare `remove` is refused here, not answered with `needs`)
             {"fixed": [POOL_NAME, r"^replace$", r"^--member$", DISKID],
              "opts": {"--disks": (DISKIDS, False), "--fs": (FSTYPE, False), "--encrypt": (None, False)}, "stdin": True},
             {"fixed": [POOL_NAME, r"^remove$", r"^--member$", DISKID],
              "opts": {"--mode": (r"^(detach|vdev|move|nomove)$", False)}},
             # close/open: a SnapRAID data disk takes no new files any more (--drain also moves its files away) / takes them again
             {"fixed": [POOL_NAME, r"^close$", r"^--member$", DISKID], "opts": {"--drain": (None, False)}},
             {"fixed": [POOL_NAME, r"^open$", r"^--member$", DISKID]},
             # convert: a SnapRAID data disk is emptied and formatted again (--fs, --encrypt); ZFS has nothing to convert, so only a SnapRAID pool (pool_change_ok)
             {"fixed": [POOL_NAME, r"^convert$", r"^--member$", DISKID],
              "opts": {"--fs": (FSTYPE, False), "--encrypt": (None, False), "--discard": (None, False)}, "stdin": True}],
    # taking over an Unraid server (migrate-unraid.sh plan|start): disks named by id, the passphrases of encrypted disks as ONE JSON line on stdin (--unlock)
    "migrate": [{"fixed": [r"^unraid$"],
                 "opts": {"--disks": (DISKIDS, False), "--parity": (DISKIDS, False), "--spare": (DISKID, False), "--pool": (POOL_NAME, False),
                          "--per-disk": (None, False), "--chown": (None, False), "--unlock": (None, False)}, "stdin": True}],
    # the storage incident workflow: freeze the apps that write to an affected share, thaw them again (storage-incident.sh plan|start)
    "incident": [[r"^(pause|resume)$"]],
    "disk": [[DISKID, r"^test$", r"^(short|long)$"],
             # wipe: erase a disk that belongs to nothing (disk-change.sh refuses a mounted, pool, array or backup disk); red, the disk name is typed
             [DISKID, r"^wipe$"],
             # forget: a MISSING disk leaves the inventory for good (the state database; the serial is typed)
             [DISKID, r"^forget$"],
             # recover: deleted files of a data disk of the array are searched (photorec, read only, a job); the disk leaves /bulk until recover-finish
             {"fixed": [MEMBER, r"^recover$"], "opts": {"--to": (MEMBER, False), "--types": (r"^(media|all)$", False)}},
             [MEMBER, r"^recover-finish$"],
             # detach / attach: a data disk out of /bulk for work by hand (disk-detach.sh); detach is typed (the files are missing in /bulk meanwhile)
             [MEMBER, r"^(detach|attach)$"],
             # move: a folder from one data disk of the array to another (disk-move.sh: disk to disk, the pool is never the source)
             {"fixed": [MEMBER, r"^move$"], "opts": {"--path": (DISKPATH, False), "--to": (MEMBER, False)}},
             # another disk (USB, hot-plug): mounted read-only and shared by temp-disk.sh, copied into a share, ejected
             {"fixed": [TEMP_PART, r"^temp-mount$"], "opts": {"--name": (TEMP_NAME, False)}},
             {"fixed": [TEMP_NAME, r"^temp-copy$"], "opts": {"--to": (SHARE_EXISTING, False)}},
             [TEMP_NAME, r"^temp-eject$"]],
    # run a recipe as a job with the stored answers or the defaults; a recipe that needs something typed is refused by the plan (recipe-change.sh)
    # the services and their routes on the reverse proxy (services-change.sh): apply (red when a route goes public, changes or goes away), adopt, import, forget one
    # shares between two homeservers (peer-change.sh): the password of an added share is one line on stdin; `offer` answers with the new password in the
    # start answer (key `secret`), once: it is never a job, so no job log keeps it, and the "web change" log line names the arguments only
    # pairing by code (docs/PLAN-remote-shares.md): code <share> and receive-code answer in `secret` lines (code, address, expires_in) like offer; add-code and
    # send-code take the code as ONE LINE on stdin (it may carry @host), never in the arguments
    "peers": [{"fixed": [r"^code$", r"^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$"], "opts": {"--peer": (r"^[a-z0-9][a-z0-9-]{0,19}$", False), "--minutes": (r"^[0-9]{1,2}$", False)}},
              {"fixed": [r"^receive-code$"], "opts": {"--minutes": (r"^[0-9]{1,2}$", False)}},
              {"fixed": [r"^add-code$"], "opts": {"--server": (r"^[A-Za-z0-9][A-Za-z0-9._:-]{0,252}$", False), "--reconnect": (r"^[a-z0-9][a-z0-9-]{0,19}$", False)}, "stdin": True},
              {"fixed": [r"^send-code$", r"^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$"], "opts": {"--peer": (r"^[a-z0-9][a-z0-9-]{0,19}$", False), "--server": (r"^[A-Za-z0-9][A-Za-z0-9._:-]{0,252}$", False)}, "need": ["--peer"], "stdin": True},
              {"fixed": [r"^offer$", r"^[a-z0-9][a-z0-9-]{0,19}$", r"^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$"], "opts": {"--new-password": (None, False)}},
{"fixed": [r"^add$", r"^[a-z0-9][a-z0-9-]{0,19}$", r"^[A-Za-z0-9][A-Za-z0-9._:-]{0,252}$", r"^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$"],
               "opts": {"--user": (r"^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$", False), "--domain": (r"^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$", False)}, "stdin": True},
              [r"^(remove|revoke)$", r"^[a-z0-9][a-z0-9-]{0,19}$"],
              [r"^(remove|revoke)$", r"^[a-z0-9][a-z0-9-]{0,19}$", r"^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$"],
              {"fixed": [r"^(attach|detach)$", r"^[a-z0-9][a-z0-9-]{0,19}$", r"^[A-Za-z0-9][A-Za-z0-9-]{0,62}$"], "opts": {"--path": (r"^/[A-Za-z0-9._/-]{1,200}$", False)}}],
    # the vault and the secrets (vault-change.sh): a header backup, move secrets in (optionally by name), close (red), root-only permissions; init, bind and open are not here
    "secrets": [[r"^(header-backup|close|secrets-fix)$"], [r"^move$"], [r"^move$", r"^[A-Za-z0-9][A-Za-z0-9._-]{0,60}$"]],
    # small chores (admin-change.sh): a test push message, pin the MACs, move the upload cache now, clean the fans
    # the test-lab (testlab-change.sh, the capability testlab): start a run as a job; the ref is a branch, tag or commit name (testlab.sh checks it again and the allowlist of repositories)
    "testlab": [{"fixed": [r"^run$"], "opts": {"--ref": (r"^[A-Za-z0-9][A-Za-z0-9._/-]{0,99}$", False), "--stage": (r"^([1-6]|install|smoke|rollback|backup|pool|browser|all)$", False)}}],
    "admin": [[r"^(test-push|pin-macs|cache-mover)$"], {"fixed": [r"^fans-clean$"], "opts": {"--seconds": (r"^[0-9]{1,2}$", False)}}],
    # the certificates of the domain controller (dc-change.sh): make the CA once, renew the certificate of a controller on this server (red: Samba restarts)
    "dc": [[r"^ca$"], {"fixed": [r"^renew$"], "opts": {"--dc": (r"^[A-Za-z0-9][A-Za-z0-9-]{0,62}$", False)}}],
    # close the first-run wizard (setup-change.sh): the one word, no argument
    "setup": [[r"^wizard-done$"]],
    # apply a preset (preset-change.sh): fills only what is not set yet; the name is a file name in presets/ (the script checks it exists)
    "preset": [[r"^apply$", r"^[a-z0-9][a-z0-9-]{0,40}$"]],
    # apply a blueprint (blueprint-change.sh): ONE background job, fills only what is not set; --confirm once per typed name the plan asks for (confirm_name lines), --tag of the shown plan
    "blueprint": [{"fixed": [r"^apply$", r"^[a-z0-9][a-z0-9-]{0,40}$"], "opts": {"--confirm": (r"^[a-z0-9][a-z0-9-]{0,40}$", True), "--tag": (r"^v[0-9]{1,9}\.[0-9]{1,9}\.[0-9]{1,9}$", False)}}],
    # posters (poster-change.sh) are the extension "posters": area "ext/posters", declared in its manifest; the picture is served by GET /api/poster/<file>
    # the router connection (net-change.sh): the address as an option, the API key as the one line on stdin
    "net": [{"fixed": [r"^setup$"], "opts": {"--address": (r"^https?://[A-Za-z0-9._:-]{1,100}/?$", False)}, "stdin": True}],
    # add / edit: describe a service or change its description (services.py checks the rest); public-ok is red (the typed word is the service name)
    "routes": [[r"^(apply|adopt|import)$"], [r"^apply$", r"^--proxy$", r"^local$"], [r"^import$", r"^--proxy$", r"^local$"], [r"^remove$", r"^[A-Za-z0-9][A-Za-z0-9._-]{0,60}$"],
               {"fixed": [r"^set$", r"^[a-z0-9][a-z0-9-]{0,40}$"],
                "opts": {"--local": (r"^(yes|no)$", False), "--public": (r"^(yes|no)$", False),
                         "--public-name": (r"^[A-Za-z0-9][A-Za-z0-9.-]{0,250}$", False)}},
               {"fixed": [r"^(add|edit)$", r"^[a-z0-9][a-z0-9-]{0,40}$"],
                "opts": {"--port": (r"^[0-9]{1,5}$", False), "--container": (r"^[A-Za-z0-9][A-Za-z0-9-]{0,62}$", False),
                         "--host": (r"^[A-Za-z0-9][A-Za-z0-9._:-]{0,100}$", False), "--title": (r"^[^\x00-\x1f]{1,160}$", False),
                         "--names": (r"^[a-z0-9][a-z0-9,-]{0,100}$", False), "--exposure": (r"^(never-public|private-ok|public-ok)$", False),
                         "--public-path": (r"^/[A-Za-z0-9._/-]{0,100}$", True), "--blocked-path": (r"^/[A-Za-z0-9._/-]{0,100}$", True),
                         "--auth-skip": (r"^/[A-Za-z0-9._/-]{0,100}$", True), "--auth": (r"^(authentik|none)$", False),
                         "--request-header": (r"^[A-Za-z0-9-]{1,64}: [ -~]{1,200}$", True), "--response-header": (r"^[A-Za-z0-9-]{1,64}: [ -~]{1,200}$", True),
                         "--want": (r"^[a-z,-]{1,80}$", False),
                         "--clear": (r"^(title|icon|group|description|names|public-path|blocked-path|auth|auth-skip|request-header|response-header)$", True),
                         "--group": (r"^[^\x00-\x1f]{1,160}$", False), "--icon": (r"^[^\x00-\x1f]{1,160}$", False),
                         "--description": (r"^[^\x00-\x1f]{1,160}$", False)}}],
    # the Marketplace (pkg-change.sh): install / update / remove a package, fetch the repositories, add a repository (its public key is ONE line on stdin) or
    # remove one; a package or repository that came from an added source is red (the typed word is its name)
    "pkg": [{"fixed": [r"^install$", r"^[a-z0-9][a-z0-9-]{0,40}$"], "opts": {"--repo": (r"^[a-z0-9][a-z0-9-]{0,40}$", False)}},
            [r"^remove$", r"^[a-z0-9][a-z0-9-]{0,40}$"],
            # --tag and --seen are what the update plan showed (the start refuses anything else; new permissions need both and the typed name)
            {"fixed": [r"^update$", r"^[a-z0-9][a-z0-9-]{0,40}$"],
             "opts": {"--tag": (r"^v[0-9]+\.[0-9]+\.[0-9]+([-.+][A-Za-z0-9.+-]{1,60})?$", False), "--seen": (r"^[0-9a-f]{32}$", False)}},
            [r"^fetch$"], [r"^fetch$", r"^[a-z0-9][a-z0-9-]{0,40}$"],
            {"fixed": [r"^repo-add$", r"^[a-z0-9][a-z0-9-]{0,40}$", r"^(https://|ssh://git@|git@)[A-Za-z0-9._:/@~+-]{3,200}$"], "stdin": True},
            [r"^repo-remove$", r"^[a-z0-9][a-z0-9-]{0,40}$"],
            # the package builder (ADR 0020): a package.toml draft as text on stdin, checked by pkg.py, never written anywhere (plan only)
            {"fixed": [r"^check-draft$"], "document": True},
            # the secret field of a package's form (ADR 0057 S3): pkg-change.sh checks both words against the manifest; the value is the document {"secret": ...}
            {"fixed": [r"^secret-set$", r"^[a-z][a-z0-9-]{0,40}$", r"^[a-z][a-z0-9_-]{0,40}$"], "document": True}],
    # the Optional parts step of the first-run wizard (pkg-bundle.sh): install, switch on, rebuild as one job; one comma list of names
    "pkg/bundle": [[r"^[a-z0-9][a-z0-9-]{0,40}(,[a-z0-9][a-z0-9-]{0,40}){0,15}$"]],
    # One Install (apps-change.sh, docs/PLAN-app-lifecycle.md Q2): `apps plan|start install <package>`; --tag is the release the plan showed (the job refuses another),
    # answers are `--set KEY=value`, ONE secret answer is a line on stdin, --from is a step of the job (the retry of step 9); --by/--role are added by the server
    "apps": [{"fixed": [r"^install$", r"^[a-z0-9][a-z0-9-]{0,40}$"],
              "opts": {"--repo": (r"^[a-z0-9][a-z0-9-]{0,40}$", False), "--tag": (r"^v[0-9]+\.[0-9]+\.[0-9]+([-.][A-Za-z0-9.]{1,20})?$", False),
                       "--name": (r"^[a-z0-9][a-z0-9-]{0,40}$", False), "--set": (r"^[A-Z][A-Z0-9_]{0,30}=[^\x00-\x1f]{0,300}$", True), "--ask": (None, False),
                       "--from": (r"^(read|needs|ask|run(:[a-z0-9][a-z0-9-]{0,30})?|check|done|on|rebuild)$", False)}, "stdin": True},
             # a failed install (apps-recover.sh, step 9, #466): retry from its step, or remove what the run created (the job id of the failed install)
             {"fixed": [r"^(retry|cleanup)$", r"^[0-9A-Za-z][0-9A-Za-z-]{6,100}$"],
              "opts": {"--set": (r"^[A-Z][A-Z0-9_]{0,30}=[^\x00-\x1f]{0,300}$", True), "--delete-data": (None, False)}, "stdin": True},
             # Remove with keep/delete data (apps-remove.sh, step 11): the instance; the second typed name for deleting the data is --confirm-data
             {"fixed": [r"^remove$", r"^[a-z0-9][a-z0-9-]{0,40}$"],
              "opts": {"--delete-data": (None, False), "--confirm-data": (r"^[a-z0-9][a-z0-9-]{0,40}$", False)}}],
    # an answer is `--set KEY=value` (no control characters); the one secret answer of a recipe is a single line on stdin
    "recipes": [{"fixed": [r"^[a-z0-9][a-z0-9-]{0,40}$", r"^run$"],
                 "opts": {"--name": (r"^[a-z0-9][a-z0-9-]{0,40}$", False), "--set": (r"^[A-Z][A-Z0-9_]{0,30}=[^\x00-\x1f]{0,300}$", True), "--interactive": (None, False)}, "stdin": True}],
    # the proxyserver (VPS): exactly these two words; scripts/vps-change.sh adds nothing else to the ssh command line, and the key on the VPS can only run them
    "vps": [[r"^(update|watch)$"]],
    # switch an optional part (part-change.sh): enable/disable <name>; off with a NixOS module is red
    "parts": [[r"^(enable|disable)$", r"^[a-z][a-z0-9-]{0,30}$"]],
    # the list of nodes (node-change.sh): add (name, host, kind, port), remove and key (--new replaces it; both red). Nothing here reaches a remote node:
    # a node is a row on THIS server and a key file; what the other server allows is its owner's business (the key line comes from the read node/keyline)
    "node": [{"fixed": [r"^add$", r"^[a-z][a-z0-9-]{0,30}$", r"^[A-Za-z0-9][A-Za-z0-9._:-]{0,100}$"],
              "opts": {"--kind": (r"^(peer|vps|edge)$", False), "--port": (r"^[0-9]{1,5}$", False)}},
             [r"^remove$", r"^[a-z][a-z0-9-]{0,30}$"],
             [r"^key$", r"^[a-z][a-z0-9-]{0,30}$"],
             [r"^key$", r"^[a-z][a-z0-9-]{0,30}$", r"^--new$"]],
    "ct": [[CT, r"^(start|stop|restart|snapshot|update|delete)$"],
           [r"^all$", r"^update-all$"],            # snapshot and update every running container (ct-change.sh update-all)
           [CT, r"^snapshot$", r"^--label$", LABEL],
           [CT, r"^(restore|delete-snapshot)$", r"^--snapshot$", SNAP],
           # forms of the Instances page (docs/PLAN-web-backend.md, Create dialog and forms)
           {"fixed": [CT, r"^create$"], "opts": {"--type": (r"^(container|docker|vm)$", False), "--ram": (CT_RAM, False), "--cpu": (CT_CPU, False),
                                                 "--disk": (CT_DISK, False), "--address": (IPV4, False),
                                                 "--profile": (CT_PROFILE, False), "--pool": (CT_PROFILE, False),
                                                 "--iso": (r"^[A-Za-z0-9][A-Za-z0-9._-]{0,80}\.[iI][sS][oO]$", False), "--bind": (CT_BIND, True)}},
           {"fixed": [CT, r"^set$"], "opts": {"--ram": (CT_RAM, False), "--cpu": (CT_CPU, False), "--disk": (CT_DISK, False),
                                             "--autostart": (r"^(on|off|yes|no)$", False), "--docker": (r"^(yes|no)$", False)}},
           {"fixed": [CT, r"^stop$"], "opts": {"--autostart": (r"^(off|no)$", False)}},     # stop and keep it off at boot (boot.autostart unset)
           {"fixed": [CT, r"^ip$"], "opts": {"--address": (IPV4, False)}},
           {"fixed": [CT, r"^add-storage$"], "opts": {"--kind": (r"^(fast|shares|sensitive)$", False), "--name": (CT_STORE, False),
                                                      "--path": (CT_PATH, False), "--readonly": (None, False), "--as": (r"^[0-9]{1,6}:[0-9]{1,6}$", False)}},
           {"fixed": [CT, r"^remove-storage$"], "opts": {"--device": (CT_STORE, False)}}],
    "backup": [[r"^(now|verify|prune|drill)$"],
               {"fixed": [r"^init$"], "opts": {"--disk": (DISKID, False)}},     # make a free disk the backup disk (red: the kernel name of the disk is typed)
               [r"^drill$", r"^--count$", r"^[0-9]{1,2}$"],
               [r"^browse$", r"^--to$", ONOFF],
               [r"^toggle$", r"^--name$", SHARE_READ, r"^--kind$", r"^(shares|sensitive|ct)$", r"^--to$", ONOFF],
               [r"^offsite-now$"], [r"^offsite-off$"],
               # the guided off-site target (backup-change.sh offsite-config): keys and passwords are lines on stdin, never an argument
               {"fixed": [r"^offsite-config$"], "stdin": True,
                "opts": {"--kind": (r"^(s3|rest|sftp|folder|typed)$", False), "--endpoint": (OFFW, False), "--bucket": (OFFW, False), "--prefix": (OFFW, False),
                         "--url": (OFFW, False), "--user": (OFFW, False), "--host": (OFFW, False), "--port": (r"^[0-9]{1,5}$", False),
                         "--path": (OFFW, False), "--repo": (OFFW, False)}}],
    "shares": [[SHARE_EXISTING, r"^(snapshot|repair)$"],
               [SHARE_EXISTING, r"^snapshot$", r"^--label$", LABEL],
               [SHARE_EXISTING, r"^(backup|cache|auto)$", r"^--to$", ONOFF],
               [SHARE_EXISTING, r"^rollback$", r"^--snapshot$", SNAP],
               # parity settings of a share (share-parity.sh): skip needs the folder name typed as --confirm, limit off the share name
               [SHARE_EXISTING, r"^parity-(skip|keep)$", r"^--folder$", PARITY_FOLDER],
               [SHARE_EXISTING, r"^parity-limit$", r"^--to$", PARITY_LIMIT],
               # forms (web/src/forms/shares): create, permissions, rename, delete, purge a kept folder, restore from the backup
               {"fixed": [SHARE, r"^add$"],
                "opts": {"--kind": (r"^(shares|sensitive)$", False), "--tier": (r"^(bulk|fast)$", False), "--pool": (POOL, False), "--ct": (CT, False), "--path": (CT_PATH, False), "--as": (UIDGID, False)}},
               {"fixed": [SHARE_EXISTING, r"^perm$"], "opts": {"--set": (SID_LEVEL, True)}},
               [SHARE_EXISTING, r"^visibility$", r"^--to$", r"^(visible|hidden)$"],
               [SHARE_EXISTING, r"^rename$", r"^--to$", SHARE],
               [SHARE_EXISTING, r"^delete$"],
               [KEPT, r"^purge$"],
               [KEPT, r"^undelete$"],      # bring a kept folder back as the share of its old name (a rename; nothing is overwritten)
               {"fixed": [SHARE_EXISTING, r"^restore$"], "opts": {"--snapshot": (r"^(latest|[A-Za-z0-9]{1,64})$", False), "--path": (SHARE_PATH, False)}}],
    "users": [[NAME, r"^(lock|unlock)$"],
              {"fixed": [USER_NEW, r"^user-add$"], "opts": {"--full": (FULL_NAME, False), "--group": (GROUP, True)}, "stdin": True},     # the password: one line on stdin; --group: existing groups to join
              {"fixed": [NAME, r"^password$"], "stdin": True},
              {"fixed": [GROUP, r"^group-add$"], "opts": {"--access": (SHARE_ACCESS, True)}},     # <share>=read|write|full, given to the new group
              # details of an account or group: only the named fields change, "-" clears one (manage-users.sh --edit)
              {"fixed": [NAME, r"^user-edit$"], "opts": {"--full": (r"^(-|\w[\w .'-]{0,63})$", False), "--mail": (r"^(-|[A-Za-z0-9._%+-]{1,64}@[A-Za-z0-9.-]{1,190})$", False),
                                                       "--description": (r"^[^\x00-\x1f\x7f]{1,255}$", False)}},
              {"fixed": [GROUP, r"^group-edit$"], "opts": {"--description": (r"^[^\x00-\x1f\x7f]{1,255}$", False)}},
              [NAME, r"^user-delete$"],
              [GROUP, r"^group-delete$"],
              [r"^all$", r"^flush$"],
              {"fixed": [GROUP, r"^membership$"], "opts": {"--change": (CHANGE, True)}}],
    # a saved game PC (wake, forget, save) is the extension "games": area "ext/games", declared in its manifest (the plan checks the MAC)
    "expiry": [{"fixed": [r"^add$", r"^[A-Za-z0-9][A-Za-z0-9 ._()-]{0,60}$"],
                "opts": {"--date": (r"^[0-9]{4}-[0-9]{2}-[0-9]{2}$", False), "--renew": (r"^[^\t\r\n\x00]{0,120}$", False)}},
               [r"^remove$", r"^[A-Za-z0-9][A-Za-z0-9 ._()-]{0,60}$"]],
    # the ISO library (iso-change.sh): add a file or URL (the checksum or --no-checksum is asked for by the plan), remove an image (red: the name is typed)
    # the changes of packages (ADR 0045, `hs sys ops`): the operation's name and its input; the core checks both and the role
    "ops": [{"fixed": [OPERATION_NAME], "opts": {"--set": (r"^[a-z][a-z0-9_]{0,30}=[^\t\r\n\x00]{0,1000}$", True)}}],
    "iso": [{"fixed": [r"^add$", r"^(https?://[A-Za-z0-9._~%/+=:@,;&?-]{1,1000}|/[A-Za-z0-9._/@+ ~-]{1,1000})$"],
             "opts": {"--name": (r"^[A-Za-z0-9][A-Za-z0-9._-]{0,80}\.[iI][sS][oO]$", False), "--checksum": (r"^(sha(256|512):)?[0-9A-Fa-f]{64,128}$", False),
                      "--no-checksum": (None, False)}},
            [r"^remove$", r"^[A-Za-z0-9][A-Za-z0-9._-]{0,80}\.[iI][sS][oO]$"]],
    # acknowledge a health problem, take it back, lift the pause of the bulk jobs (health-change.sh checks the id against the listed problems)
    "health": [{"fixed": [r"^ack$", r"^[A-Za-z0-9][A-Za-z0-9:._ ()-]{0,100}$"],
                "opts": {"--for": (r"^[0-9]{1,4}[mhdw]$", False), "--note": (r"^[^\t\r\n\x00]{1,200}$", False)}},
               [r"^unack$", r"^[A-Za-z0-9][A-Za-z0-9:._ ()-]{0,100}$"], [r"^resume$"]],
    # switching the update channel (release-change.sh): a newer channel needs its own name as the confirmation
    "release": [[r"^channel$", r"^(stable|beta|edge)$"]],
    "system": [[r"^(sync|scrub|update|rebuild|gc|rollback|reboot|shutdown)$"],
               [r"^(sync|scrub)$", r"^--pool$", POOL],
               [r"^sync$", r"^--force$"]],     # "These deletions are expected, sync now" (the table of `sys share parity refused`)
    # the gateway setup (gateway-setup.sh): all changed keys as --set key=value (may repeat); the typed port comes as --confirm
    "gateway": [{"fixed": [r"^setup$"], "opts": {"--set": (GW_SET, True)}}],
    # turning Docker on (docker-setup.sh, which calls hs docker enable): the manager and the size as --set key=value; the plan changes nothing
    # the same script gives Docker a folder: a share (or remote:<peer>) at --path, as one fixed mapped user (--as, default: the one it has, else 1000:1000)
    "docker": [{"fixed": [r"^setup$"], "opts": {"--set": (DOCKER_SET, True)}},
               {"fixed": [r"^mount$", r"^(remote:[a-z0-9][a-z0-9-]{0,19}|[A-Za-z0-9][A-Za-z0-9._-]{0,63})$"],
                "opts": {"--path": (r"^/[A-Za-z0-9._/-]{1,200}$", False), "--as": (r"^[0-9]{1,10}:[0-9]{1,10}$", False)}}],
    "docker-app": [[APP, r"^(start|stop|restart|pull)$"],
                   {"fixed": [APP, r"^app-(save|write)$"], "opts": {"--rev": (r"^(new|[0-9a-f]{16})$", False)}, "document": True},
                   [APP, r"^(rebuild|recreate)$"],
                   {"fixed": [APP, r"^delete$"], "opts": {"--delete-data": (None, False)}}],     # the data stay unless --delete-data
    # the registry logins of Docker (docker-registry-change.sh): the token of add is the one line on stdin, never an argument
    "docker-registry": [{"fixed": [r"^add$", DOCKER_REGISTRY_HOST], "opts": {"--user": (r"^[A-Za-z0-9][A-Za-z0-9._@+-]{0,99}$", False)}, "stdin": True},
                        [r"^remove$", DOCKER_REGISTRY_HOST]],
    # apply: the guided setup sets several keys in one plan, each as --set key=value (the same keys and values as set)
    "config": _config_entries(""),
    # notification channels: a secret (the topic address, the SMTP password) goes in on stdin, never as an argument; a text setting as --set key=value
    "notify": [{"fixed": [r"^add$", NOTIFY_CHANNEL],
                "opts": dict(NOTIFY_OPTS, **{"--provider": (r"^[a-z][a-z0-9-]{0,30}$", False)}), "stdin": True},
               {"fixed": [r"^set$", NOTIFY_CHANNEL], "opts": NOTIFY_OPTS, "stdin": True},
               [r"^(remove|test)$", NOTIFY_CHANNEL],
               [r"^migrate$"]],
}
CONFIRM_RE = re.compile(r"^[A-Za-z0-9._: -]{1,97}$")     # the longest: a kept folder, 80 + .deleted-YYYYMMDD


# ─────────────────────── extension packages: reads and changes from their manifests ───────────────────────
# An extension package (capabilities/<name>/, docs/PLAN-extensions.md) may declare in its capability.toml which `hs sys ext <name> ...` reads the
# web interface may ask for ([[web.reads]]) and which changes it may start ([[web.changes]]); only while the package is on. Nothing else a
# package says reaches the browser: no code, no page, only these two lists, and each entry must be a sys row of the package's own commands.tsv.
#   [[web.reads]]    words = "list"  kind = "tsv"|"json"|"text"  ttl = 30  [args = ['^pattern$', ...]]   -> GET /api/sys/ext/<name>/<words>
#                    live = 30 (10..3600, not with args) [locked = "run"|"skip"]   -> opt in to the live-state topic ext-<name>-<words joined by '-'
#                    (scripts/hs_ext.py ext_read; the collector reads it every <live> s and on a refresh of the group ext-<name>)
#   [[web.changes]]  patterns = ['^a$', '^b$']                                    (an exact shape)   or
#                    fixed = ['^a$'] opts = [{ flag = "--x", pattern = '^..$', repeats = false }]  stdin = false
#                    -> POST /api/plan|start with area "ext/<name>"; the plan and start rows `sys ext <name> plan|start ...` must exist
_ext = {"at": 0.0, "lock": threading.Lock(), "pages": [], "slots": []}


def ext_pages():
    """the page declarations of the packages that are on (the session answer carries them as features.extensions)"""
    ext_refresh()
    return list(_ext["pages"])


def ext_slot_list():
    """the [[web.actions]] of the packages that are on (the session answer carries them as features.slots; scripts/lib/pkg_slots.py)"""
    ext_refresh()
    return list(_ext["slots"])


def ext_refresh(force=False):
    """Bring READS and CHANGES in step with the packages that are on (at most every 3 s, a package switched on by `hs ext enable` needs no restart)."""
    if not force and time.time() - _ext["at"] < 3:
        return
    with _ext["lock"]:
        if not force and time.time() - _ext["at"] < 3:
            return
        _ext["at"] = time.time()
        reads, changes, pages = ext_load_web()
        _ext["pages"] = pages
        _ext["slots"] = ext_slots(lambda m: print(m, flush=True))
        for k in [k for k in READS if k[0] == "ext"]:
            del READS[k]
        for k in [k for k in CHANGES if k.startswith("ext/")]:
            del CHANGES[k]
        READS.update(reads)
        CHANGES.update(changes)
        CHANGES["config"] = _config_entries("|".join(overlay_settable()))


def ext_need(words, table_need):
    """The role an extension call needs (docs/PLAN-extensions-access.md step 18): the higher of the `role` of the package's [[web.reads]] /
    [[web.changes]] entry and `table_need`, the role of the core row it calls. `words` are the words after `hs sys`; anything that is not an
    extension call, or an entry that is gone, keeps `table_need` (an extension call that matches no entry is refused before this)."""
    if len(words) < 3 or words[0] != "ext":
        return table_need
    if words[2] in ("plan", "start"):
        entries = CHANGES.get("ext/" + words[1], [])
        roles = [e.get("role", "admin") for e in entries if isinstance(e, dict) and _entry_match(e, list(words[3:]))[0]]
    else:
        spec = next((READS.get(tuple(words[:n])) for n in range(len(words), 0, -1) if tuple(words[:n]) in READS), None)
        roles = [spec.get("role", "admin")] if spec else []
    have = min(roles, key=ROLES.index) if roles else "admin"      # no entry found: admin
    return max(have, table_need, key=ROLES.index)


def _entry_match(entry, args):
    """-> (ok, takes_stdin). An entry is a list of patterns (an exact shape) or a dict {fixed: [patterns], opts: {--flag: (pattern|None, repeats)}, stdin: bool}
    whose options may follow the fixed arguments in any order (a flag without a pattern is a switch, a flag with `repeats` may appear more than once)."""
    if isinstance(entry, list):
        return len(args) == len(entry) and all(re.fullmatch(p, a) for p, a in zip(entry, args)), False
    fixed, opts = entry["fixed"], entry.get("opts", {})
    if len(args) < len(fixed) or not all(re.fullmatch(p, a) for p, a in zip(fixed, args)):
        return False, False
    rest, seen, i = args[len(fixed):], set(), 0
    while i < len(rest):
        flag = rest[i]
        if flag not in opts or (flag in seen and not opts[flag][1]):
            return False, False
        seen.add(flag)
        pat = opts[flag][0]
        if pat is None:
            i += 1
        elif i + 1 < len(rest) and re.fullmatch(pat, rest[i + 1]):
            i += 2
        else:
            return False, False
    if not all(f in seen for f in entry.get("need", ())):      # "need": flags that must be there (apply without --set is refused here already)
        return False, False
    return True, bool(entry.get("stdin"))


STDIN_RE = re.compile("[^" + chr(13) + chr(10) + chr(0) + "]{1,256}")      # one line, no control characters
# docker app-save document: compose + env changes; the bytes travel as stdin, never in args
DOC_NAME_RE = re.compile(r"^[A-Za-z_][A-Za-z0-9_]*$")
DOC_COMPOSE_MAX = 262144          # bytes
DOC_ENV_MAX = 65536              # bytes, the whole .env text
DOC_VALUE_MAX = 4096              # Unicode characters
DOC_NAMES_MAX = 200
FM_SELECTION_MAX = 20000          # names in one file manager selection
FM_SELECTION_BYTES = 4 * 1024 * 1024


def _selection_ok(sel):
    """the `selection` of a file manager change: a list of names (no NUL, no slash, 1..255 characters; the script checks the rest)"""
    if not isinstance(sel, list) or len(sel) > FM_SELECTION_MAX:
        return False
    total = 0
    for n in sel:
        if not isinstance(n, str) or not 1 <= len(n) <= 255 or "\0" in n or "/" in n:
            return False
        total += len(n.encode("utf-8", "surrogateescape")) + 1
    return total <= FM_SELECTION_BYTES


DRAFT_MAX = 65536      # bytes of a package.toml draft
SECRET_MAX = 65536     # bytes of a secret of a package (scripts/lib/pkg-secret.sh)


def _document_bytes(doc):
    """-> bytes or None. Validates the docker app-save document and serializes it deterministically."""
    if isinstance(doc, dict) and set(doc) == {"secret"}:     # the value of a package's secret, byte for byte
        try:
            data = doc["secret"].encode("utf-8")     # a lone surrogate is refused, never stored as something else
        except (AttributeError, UnicodeEncodeError):
            return None
        return data if b"\0" not in data and 1 <= len(data) <= SECRET_MAX else None
    if isinstance(doc, dict) and set(doc) == {"manifest"}:     # a package.toml draft (pkg check-draft)
        m = doc["manifest"]
        if not isinstance(m, str) or "\0" in m or len(m.encode("utf-8")) > DRAFT_MAX:
            return None
        return m.encode("utf-8")
    if isinstance(doc, dict) and set(doc) == {"compose", "env"}:
        compose, env = doc["compose"], doc["env"]
        if not isinstance(compose, str) or "\0" in compose or len(compose.encode("utf-8")) > DOC_COMPOSE_MAX:
            return None
        if not isinstance(env, str) or "\0" in env or "\r" in env or len(env.encode("utf-8")) > DOC_ENV_MAX:
            return None
        return compose.encode("utf-8") + b"\0*" + env.encode("utf-8") + b"\0"
    if not isinstance(doc, dict) or set(doc) != {"compose", "set", "remove"}:
        return None
    compose, s, r = doc["compose"], doc["set"], doc["remove"]
    if not isinstance(compose, str) or "\0" in compose or len(compose.encode("utf-8")) > DOC_COMPOSE_MAX:
        return None
    if not isinstance(s, dict) or not isinstance(r, list):
        return None
    names = set()
    pieces = []
    for name in sorted(s):
        if not DOC_NAME_RE.fullmatch(name):
            return None
        value = s[name]
        if not isinstance(value, str) or "\0" in value or "\r" in value or "\n" in value or len(value) > DOC_VALUE_MAX:
            return None
        if name in names:
            return None
        names.add(name)
        pieces.append(("+%s=%s" % (name, value)).encode("utf-8") + b"\0")
    for name in sorted(r):
        if not DOC_NAME_RE.fullmatch(name):
            return None
        if name in names:
            return None
        names.add(name)
        pieces.append(("-%s" % name).encode("utf-8") + b"\0")
    if len(names) > DOC_NAMES_MAX:
        return None
    return compose.encode("utf-8") + b"\0" + b"".join(pieces)


CHANGE_FIELDS = frozenset(("area", "args", "confirm", "stdin", "selection", "document"))      # the envelope of plan and start


def api_level():
    """scripts/lib/api-level, the level X-HS-Api-Level names (ADR 0039 rule 5)"""
    with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "lib", "api-level"), encoding="utf-8") as f:
        return f.read().strip()


def public_route(target):
    """the public tier (ADR 0039 rule 2): plan and start, the job reads and stream, the event stream"""
    path = urllib.parse.urlsplit(target).path
    return path in ("/api/plan", "/api/start", "/api/events") or path == "/api/sys/jobs" or path.startswith("/api/sys/jobs/")


def validate_change(body):
    """-> (area, args, confirm, stdin) or None. A password or passphrase travels in `stdin` (one line), only for entries that take it, never in args.
    A docker app-save document travels as bytes on stdin, never together with a stdin line or a selection."""
    area, args, confirm, stdin = body.get("area"), body.get("args"), body.get("confirm"), body.get("stdin")
    ext_refresh()
    if not isinstance(area, str) or area not in CHANGES or not isinstance(args, list)             or not all(isinstance(a, str) for a in args):
        return None
    hits = [_entry_match(e, args) for e in CHANGES[area]]
    if not any(ok for ok, _ in hits):
        return None
    takes_stdin = any(ok and st for ok, st in hits)
    takes_document = any(ok and isinstance(e, dict) and e.get("document") for e, (ok, _) in zip(CHANGES[area], hits))
    if confirm is not None and (not isinstance(confirm, str) or not CONFIRM_RE.fullmatch(confirm)):
        return None
    if stdin is not None and (not takes_stdin or not isinstance(stdin, str) or not STDIN_RE.fullmatch(stdin)):
        return None
    sel = body.get("selection")
    doc = body.get("document")
    if doc is not None:
        if stdin is not None or sel is not None or not takes_document:
            return None
        # the value of a package's secret goes to that change only, and that change takes nothing else
        if (isinstance(doc, dict) and set(doc) == {"secret"}) != (area == "pkg" and args[:1] == ["secret-set"]):
            return None
        stdin = _document_bytes(doc)
        if stdin is None:
            return None
    if sel is not None:
        # the file manager's selection: names, NUL separated, as BYTES on stdin (no newline is added); only entries that declare "selection", never together with a stdin line
        if stdin is not None or not _selection_ok(sel) or not any(ok and isinstance(e, dict) and e.get("selection") for e, (ok, _) in zip(CHANGES[area], hits)):
            return None
        stdin = b"".join(n.encode("utf-8", "surrogateescape") + b"\0" for n in sel)
    return area, args, confirm, stdin


def share_name_refusal(body):
    """-> why a refused change was refused when a share name is too long (code share.name-too-long), else None. Only names of allowed
    characters count: anything else stays the general refusal. It only words the answer, it never allows anything."""
    area, args = body.get("area"), body.get("args")
    if area not in ("shares", "users") or not isinstance(args, list) or len(args) < 2 or not all(isinstance(a, str) for a in args):
        return None
    names = []      # (the name, True = it would be a new share)
    if area == "shares":
        name, action = args[0], args[1]
        if action in ("purge", "undelete"):
            kept = re.fullmatch(r"(.*)\.deleted-[0-9]{8}", name)
            name = kept.group(1) if kept else ""
        names.append((name, action == "add"))
        if action == "rename" and args[2:3] == ["--to"]:
            names += [(a, True) for a in args[3:4]]
    elif args[1] == "group-add":
        names = [(v.partition("=")[0], False) for f, v in zip(args[2:], args[3:]) if f == "--access"]
    for name, new in names:
        if len(name) > (41 if new else 80) and re.fullmatch(r"[a-z0-9][a-z0-9-]*", name):
            if new:
                return "The share name is too long: a new share name has at most 41 characters."
            return ("The share name is longer than 80 characters, the most Samba takes. Give the share a shorter name on the server: "
                    "hs share <share> rename <new>")
    return None


CHANGE_LIMIT = 60     # seconds a plan or start may take in _change
REQUEST_ID_RE = re.compile(r"[A-Za-z0-9_-]{16,64}")      # the Idempotency-Key of a Start (ADR 0039 rule 13); RequestId in rust/hobnix-core/src/jobs/request.rs takes it


def no_status_code(rc):
    """ADR 0028, run layer: the code (scripts/lib/error-codes.tsv) of a plan or start that ended without its own status line."""
    if rc == RC_TIMEOUT:
        return "run.timeout"
    if rc in (RC_NOT_RUN, 126):
        return "run.not-found"
    if rc < 0 or 128 < rc < 193:       # a signal: Python gives -n, the shell 128+n
        return "run.killed"
    return "run.no-status"


def no_status_reason(rc):
    """The reason for a plan or start that ended without its own status line."""
    if rc == RC_TIMEOUT:
        return ("The server stopped waiting after %d s. A start may still be running or be partly done: check Jobs and the page "
                "before you try again." % CHANGE_LIMIT)
    if rc == RC_NOT_RUN:
        return "The server could not run the command (exit %d)." % rc
    return "The server could not do this (exit %d)." % rc


def parse_change(out, rc):
    """The key<TAB>value lines of a plan or start (scripts/*-change.sh) as one object. step, note, warn, danger, section and text (the update preview lists commits) keep their order."""
    d = {"exit": rc, "status": "", "reason": "", "heading": "", "command": "", "confirm_name": "", "long": False, "unit": "",
         "needs": [], "options": [], "steps": [], "fixes": []}
    for line in out.splitlines():
        k, _, v = line.partition("\t")
        if k in ("step", "note", "warn", "danger", "section", "text"):
            d["steps"].append([k, v])
        elif k == "blueprint" and len(v.split("\t")) == 4:
            d["tag"] = v.split("\t")[3]       # name, repo, version, tag: the start sends the tag of the plan that was shown
        elif k == "part" and len(v.split("\t")) == 5:
            # a blueprint plan (blueprint-change.sh): n, part, name, state, text. What the job does is a step, what it leaves alone a note
            f = v.split("\t")
            d["steps"].append(["step" if f[3] in ("set", "install", "enable") else "note", f[4]])
        elif k == "finding":
            d.setdefault("findings", []).append(v.split("	", 2))     # the Test of the Docker editor: level, where (compose:<line|path>, env:<line>, -), text
        elif k == "fix":
            d["fixes"].append(v)       # a refused plan: the command that makes it possible
        elif k == "needs":
            d["needs"].append(v)
        elif k in ("package", "kind", "repo", "version", "tag", "seen", "commit", "title", "description"):
            d[k] = v               # the plan of One Install (apps-change.sh)
        elif k == "creates":
            d.setdefault("creates", []).append(v)
        elif k == "need":
            d.setdefault("needl", []).append((v.split("\t") + ["", "", "", ""])[:4])        # name, present|missing|recipe, text, long yes|no
        elif k == "ask":
            d.setdefault("asks", []).append((v.split("\t") + ["-"] * 7)[:7])                # key, label, kind, choices, default, pattern, when (dash kept)
        elif k == "jobstep":
            d.setdefault("jobsteps", []).append((v.split("\t", 1) + [""])[:2])               # name, text
        elif k == "option":
            d["options"].append(v)
        elif k == "long":
            d["long"] = v == "yes"
        elif k in ("files", "folders", "bytes", "free_after", "conflicts") and v.isdigit():
            d[k] = int(v)          # a file manager plan: the counts
        elif k == "parity":
            d["parity"] = v == "yes"
        elif k == "conflict":
            d.setdefault("conflict_rows", []).append(v.split("\t"))     # --conflicts: path, src bytes, dst bytes, src mtime, dst mtime
        elif k == "id":
            d["id"] = v
        elif k in ("status", "reason", "heading", "command", "confirm_name", "unit"):
            if k == "confirm_name" and d[k] and v != d[k]:
                d.setdefault("confirm_names", [d[k]]).append(v)     # several names to type (a blueprint plan); only then this list exists
            d[k] = v
        elif k == "code" and v:
            d["code"] = v          # ADR 0028: the stable name of a refusal, only when the script printed one
        elif k == "job" and re.fullmatch(r"[0-9]{8}-[0-9]{6}-[A-Za-z0-9-]{1,60}-[a-z]{4}", v):
            d["job"] = v           # the job record of an interactive recipe run (ADR 0018): the page follows it
        elif k == "secret":
            name, _, val = v.partition("\t")      # what the other side types (peer-change.sh offer, code): login, domain, host, password; code, address, expires_in
            if name in ("login", "domain", "host", "password", "token", "code", "address", "expires_in"):
                d.setdefault("secret", {})[name] = val
        elif k in ("file", "color", "seed", "size"):
            d[k] = v           # what a poster drawing reports
    no_status = not d["status"]
    if no_status:
        d["status"] = "ok" if rc == 0 else "refused"
    if d["status"] == "refused" and not d["reason"]:
        d["reason"] = no_status_reason(rc)
    if no_status and rc != 0:
        d.setdefault("code", no_status_code(rc))      # the script gave no status line: the run layer names what happened (ADR 0028)
    return d


class Plans:
    """Finished plans for cfg.plan_ttl seconds, key (area, args). Cleared by every start and by every Reads.clear(); a plan that started
    before a clear is not stored (gen). At most 64 entries, the oldest goes first."""
    MAX = 64

    def __init__(self, ttl):
        self.ttl, self.lock, self.items, self.gen = ttl, threading.Lock(), {}, 0

    def get(self, key):
        if self.ttl <= 0:
            return None
        with self.lock:
            hit = self.items.get(key)
            if hit and time.monotonic() - hit[0] < self.ttl:
                return hit[1]
            self.items.pop(key, None)
            return None

    def put(self, key, gen, d):
        if self.ttl <= 0:
            return
        with self.lock:
            if gen != self.gen:
                return
            self.items.pop(key, None)
            while len(self.items) >= self.MAX:
                self.items.pop(next(iter(self.items)))
            self.items[key] = (time.monotonic(), d)

    def clear(self):
        with self.lock:
            self.items.clear()
            self.gen += 1


def request_change(area, args, confirm, stdin):
    """What a request id stands for: the change, with the sha256 of its stdin (the stdin itself is never kept)."""
    data = stdin if isinstance(stdin, bytes) else None if stdin is None else stdin.encode()
    return area, tuple(args), confirm, hashlib.sha256(data).hexdigest() if data is not None else ""


def request_key(s, rid):
    """Keys are scoped per actor (ADR 0039 rule 13): the person, or the person and the token."""
    return s["user"], s.get("via") or "", rid


class RequestIds:
    """The answer of each Start that carried a request id (ADR 0038 JR5), key request_key (user, token, id), for SECONDS: the same click sent again runs nothing
    and gets the first answer, the id with another change is refused. In memory only (a restart of hs-web forgets them); at most MAX entries,
    the oldest goes first. Only a run that printed its own status line is kept (a timeout or crash runs again); never a secret, never stdin."""
    SECONDS = 24 * 60 * 60
    MAX = 10000

    def __init__(self, clock=time.monotonic):
        self.clock, self.lock, self.items, self.running = clock, threading.Lock(), {}, {}

    def _drop_old(self):
        now = self.clock()
        for key in list(self.items):
            if now - self.items[key][2] < self.SECONDS:
                break           # in the order they were kept: the rest is younger
            del self.items[key]

    def claim(self, key, change):
        """-> ("repeat", answer), ("reused", None), ("busy", None) when a run of this key is still going after CHANGE_LIMIT, or ("run", None):
        the caller runs the change and then calls done(key)."""
        waited = False
        while True:
            with self.lock:
                self._drop_old()
                hit = self.items.get(key)
                if hit:
                    return ("repeat", hit[1]) if hit[0] == change else ("reused", None)
                ev = self.running.get(key)
                if ev is None:
                    self.running[key] = threading.Event()
                    return "run", None
            if waited:
                return "busy", None
            ev.wait(CHANGE_LIMIT)       # the same id still running: its answer is the answer
            waited = True

    def keep(self, key, change, answer):
        with self.lock:
            self._drop_old()
            self.items.pop(key, None)
            while len(self.items) >= self.MAX:
                self.items.pop(next(iter(self.items)))
            self.items[key] = (change, {k: v for k, v in answer.items() if k != "secret"}, self.clock())

    def done(self, key):
        with self.lock:
            ev = self.running.pop(key, None)
        if ev:
            ev.set()


def plan_cacheable(area, args, stdin):
    """Never a plan that carried stdin (password, passphrase, file manager selection, docker document), nor one whose matching entry takes stdin, a selection or a document."""
    if stdin is not None or area == "ops":     # ops: the core checks the person's role, so no plan of another person is served
        return False
    for e in CHANGES.get(area, []):
        ok, st = _entry_match(e, args)
        if ok and (st or (isinstance(e, dict) and (e.get("selection") or e.get("document")))):
            return False
    return True


def plan_stable(out, rc, d):
    """Worth keeping: the script printed its own status line, it is ok/needs/refused, ok only with exit 0, no secret in it, not a failed run."""
    explicit = any(line.startswith("status\t") for line in out.splitlines())
    return (explicit and rc not in (RC_TIMEOUT, RC_NOT_RUN) and d["status"] in ("ok", "needs", "refused") and (d["status"] != "ok" or rc == 0)
            and "secret" not in d)


_LITERAL = re.compile(r"\^?\(?-{0,2}[a-z][a-z0-9-]*(\|-{0,2}[a-z][a-z0-9-]*)*\)?\$?")


def change_shape(area, args):
    """The change for the log without values: an argument stays only when its pattern is a fixed word (or a choice of fixed words) or it is an
    option flag of the entry; everything else is "*". "pool bulk convert --member * --fs *". Never the stdin."""
    for e in CHANGES.get(area, []):
        ok, _ = _entry_match(e, args)
        if not ok:
            continue
        pats = e if isinstance(e, list) else e["fixed"]
        opts = {} if isinstance(e, list) else e.get("opts", {})
        words = [a if (i < len(pats) and _LITERAL.fullmatch(pats[i])) or (i >= len(pats) and a in opts) else "*" for i, a in enumerate(args)]
        return " ".join([area] + words)
    return area


def _timing(verb, shape, t0, how, rc, status):
    """One line per plan and start in the web log (journal of hs-web): `web timing: plan pool bulk add --disks * 1834 ms run rc=0 status=ok`."""
    print("web timing: %s %s %d ms %s rc=%s status=%s" % (verb, shape, round((time.monotonic() - t0) * 1000), how,
                                                          "-" if rc is None else rc, status or "-"), flush=True)


class Reads:
    """Runs an allowlisted `hs sys` read and keeps the answer for its ttl. One run at a time per question, so ten viewers cost one call."""

    def __init__(self, cfg):
        self.cfg, self.lock, self.cache, self.locks, self.refreshing, self.gen = cfg, threading.Lock(), {}, {}, set(), 0
        self.seen = {}        # key -> (spec, argv, when it was last asked for): what the warm-up keeps fresh, also reads with arguments (an instance, a pool)
        self.dirty = False    # something new in the cache since it was last saved
        self.on_clear = None   # App sets it: the plan cache is cleared together with the reads
        self.cleared_at = 0.0  # when clear() last ran: what the collector read before that is from before the change and is not used

    def clear(self):
        with self.lock:
            self.cleared_at = time.time()
            self.cache.clear()
            self.gen += 1          # a refresh that started before this must not put its (older) answer back
        if self.on_clear:
            self.on_clear()

    def resolve(self, segments, query):
        """-> (spec, argv words, cache key) or None when this is not an allowlisted read.
        A fixed-pool topic mapping is resolved per request: only a pool with a live topic gets the topic, other pool values stay direct."""
        ext_refresh()
        for n in range(len(segments), 0, -1):
            words = tuple(segments[:n])
            spec = READS.get(words)
            if spec is None:
                continue
            extra = segments[n:]
            pats = spec.get("args", [])
            if len(extra) != len(pats) or not all(re.fullmatch(p, a) for p, a in zip(pats, extra)):
                return None
            argv = list(words) + list(extra)
            for name, (pat, flag) in sorted(spec.get("query", {}).items()):
                vals = query.get(name)
                if not vals:
                    continue
                if not re.fullmatch(pat, vals[0]):
                    return None
                argv += [flag, vals[0]] if flag else [vals[0]]
            spec = self._resolve_topic(spec, query)
            return spec, argv, tuple(argv)
        return None

    @staticmethod
    def _resolve_topic(spec, query):
        """Copy the spec and resolve a fixed-pool topic mapping to a concrete string topic."""
        topic = spec.get("topic")
        if not isinstance(topic, tuple):
            return spec
        spec = dict(spec)
        pool = (query.get("pool") or [""])[0]
        name = "%s-%s-%s" % (topic + (pool,))
        if re.fullmatch(POOL_NAME, pool) and name in _live_topic_names():
            spec["topic"] = name
        else:
            spec.pop("topic", None)
        return spec

    def get(self, spec, argv, key):
        code, obj, _ = self.get_aged(spec, argv, key)
        return code, obj

    def get_aged(self, spec, argv, key, fresh=False):
        """-> (code, object, age in seconds or None when it was just read). Stale-while-revalidate: an answer past its ttl but not older than
        min(ttl * stale_factor, stale_max) is returned at once and read again in the background; older ones (and ttl 0 reads) wait for a fresh run.
        fresh: the refresh button of the page; the script is run now, neither the cache nor what the collector kept is used."""
        ttl = spec["ttl"]
        if fresh:
            code, obj = self.fetch(spec, argv, key, force=True)
            return code, obj, 0
        if ttl > 0:
            with self.lock:
                if not spec.get("nocache"):
                    self.seen[key] = (spec, argv, time.time())
                hit = self.cache.get(key)
            if hit:
                age = time.time() - hit[0]
                if age < ttl:
                    return hit[1][0], hit[1][1], age
                if age < min(ttl * self.cfg.stale_factor, self.cfg.stale_max) and not spec.get("ondemand"):
                    self.refresh_async(spec, argv, key)
                    return hit[1][0], hit[1][1], age
        code, obj = self.fetch(spec, argv, key)
        with self.lock:
            hit = self.cache.get(key)
        # an answer the collector kept is as old as its reading, not new: the page shows that age
        return code, obj, (max(0.0, time.time() - hit[0]) if hit and hit[1][1] is obj else None)

    def fetch(self, spec, argv, key, force=False):
        """One run per question at a time; an answer younger than the ttl (read by someone else meanwhile) is reused. Errors never replace a good answer.
        force: run the script now (the refresh button), whatever the cache or the collector holds."""
        with self.lock:
            klock = self.locks.setdefault(key, threading.Lock())
        with klock:
            hit = self.cache.get(key)
            if hit and not force and time.time() - hit[0] < spec["ttl"]:
                return hit[1]
            gen = self.gen
            stamp = time.time()
            rc, out = _run([self.cfg.hs, "sys"] + argv, timeout=30)
            result = self._shape(spec, rc, out)
            if result[0] == 200 and not spec.get("nocache"):
                with self.lock:
                    if gen == self.gen:
                        self.cache[key] = (stamp, result)
                        self.dirty = True
            return result

    def refresh_async(self, spec, argv, key):
        with self.lock:
            if key in self.refreshing:
                return
            self.refreshing.add(key)

        def run():
            try:
                self.fetch(spec, argv, key)
            except Exception:
                pass
            finally:
                with self.lock:
                    self.refreshing.discard(key)
        threading.Thread(target=run, daemon=True).start()

    def age(self, key):
        with self.lock:
            hit = self.cache.get(key)
        return None if hit is None else time.time() - hit[0]

    def spec_for(self, argv):
        """the allowlist entry of a read that was kept (words first, then what the query added)"""
        ext_refresh()
        for n in range(len(argv), 0, -1):
            spec = READS.get(tuple(argv[:n]))
            if spec is not None:
                return spec if self._shape_ok(spec, argv[n:]) else None
        return None

    @staticmethod
    def _shape_ok(spec, rest):
        """the words after the read's name are exactly its arguments, then its query values (a flag and its value, or the value), each matching its pattern"""
        pats = spec.get("args", [])
        if len(rest) < len(pats) or not all(re.fullmatch(p, a) for p, a in zip(pats, rest)):
            return False
        rest, i = rest[len(pats):], 0
        for _, (pat, flag) in sorted(spec.get("query", {}).items()):
            if flag:
                if rest[i:i + 1] == [flag] and i + 1 < len(rest) and re.fullmatch(pat, rest[i + 1]):
                    i += 2
            elif i < len(rest) and re.fullmatch(pat, rest[i]):
                i += 1
        return i == len(rest)

    def save(self, path):
        """The answers to a file (0600, one JSON document), so a restart of this service does not start cold. Only good answers are kept."""
        if not path or not self.dirty:
            return
        with self.lock:
            items = [{"argv": list(k), "t": t, "code": r[0], "obj": r[1]} for k, (t, r) in self.cache.items() if r[0] == 200]
            self.dirty = False
        try:
            os.makedirs(os.path.dirname(path), exist_ok=True)
            tmp = path + ".tmp"
            fd = os.open(tmp, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
            with os.fdopen(fd, "w", encoding="utf-8") as f:
                json.dump(items, f)
            os.replace(tmp, path)
        except OSError:
            pass

    def load(self, path):
        """what save() wrote; an entry is only taken when it still names an allowlisted read, with its own age (an old one is shown stale and read again)"""
        if not path:
            return 0
        try:
            with open(path, encoding="utf-8") as f:
                items = json.load(f)
        except (OSError, ValueError):
            return 0
        n = 0
        for it in items if isinstance(items, list) else []:
            try:
                argv = [str(a) for a in it["argv"]]
                spec = self.spec_for(argv)
                t = float(it["t"])
                if spec is None or spec["ttl"] <= 0 or it["code"] != 200 or time.time() - t > self.cfg.stale_max or spec.get("nocache"):
                    continue
                with self.lock:
                    self.cache[tuple(argv)] = (t, (200, it["obj"]))
                n += 1
            except (KeyError, TypeError, ValueError):
                continue
        return n

    def warm_targets(self):
        """(spec, argv, key, how often) of every read the warm-up should keep fresh: the common ones, those somebody asked for lately (with their
        arguments), and, unless switched off, every other read without arguments (at most every warm_idle_ttl seconds). Topic reads are skipped; a fixed-pool mapping is resolved first so only its concrete fixed-pool form is skipped, while the no-pool/all-pool form
        stays warmable."""
        out, done = [], set()

        def add(spec, argv, every):
            key = tuple(argv)
            # a resolved string topic belongs to the live collector, not the warm-up; a mapping without a match has no topic and can be warmed
            is_topic = isinstance(spec.get("topic"), str)
            if key not in done and spec["ttl"] > 0 and not is_topic and not spec.get("nocache") and not spec.get("ondemand"):
                done.add(key)
                out.append((spec, argv, key, every))
        for words in WARM:
            hit = self.resolve(list(words), {})
            if hit:
                add(hit[0], hit[1], hit[0]["ttl"])
        now = time.time()
        with self.lock:
            seen = sorted(self.seen.values(), key=lambda v: -v[2])
        for spec, argv, when in seen:
            if now - when < self.cfg.seen_for:
                add(spec, list(argv), spec["ttl"])
        if self.cfg.warm_all:
            ext_refresh()
            for words, spec in list(READS.items()):
                if not spec.get("args"):
                    hit = self.resolve(list(words), {})
                    if hit:
                        add(hit[0], hit[1], max(hit[0]["ttl"], self.cfg.warm_idle_ttl))
        return out

    @staticmethod
    def _shape(spec, rc, out):
        if rc == RC_TIMEOUT and not out.strip():
            return 502, {"error": "The server stopped waiting for this answer (time limit).", "rc": rc}
        if rc != 0 and not out.strip():
            return 502, {"error": "The server could not answer this (exit %d)." % rc, "rc": rc}
        if spec["kind"] == "json":
            try:
                return 200, json.loads(out)
            except ValueError:
                return 502, {"error": "The answer was not JSON.", "rc": rc}
        if spec["kind"] == "text":
            return 200, {"text": out, "rc": rc}
        return 200, {"rows": [line.split("\t") for line in out.splitlines() if line != ""], "rc": rc}


# What the pages need first after sign-in; read again about every ttl while somebody is using the interface (see Warmer).
WARM = [("status",), ("deck",), ("monitor", "disks"), ("ct", "list"), ("shares", "overview"), ("users", "list"), ("users", "groups"),
        ("backup", "overview"), ("backup", "state"), ("pool", "info"), ("health", "next"),
        ("vault", "list"), ("jobs", "running"), ("disk-health", "list"), ("cache", "state")]


class Warmer:
    """Keeps the common reads warm while a session was seen lately, one after the other with a small pause, so the first click is already cached.
    No session lately, or storage locked: it does nothing."""

    def __init__(self, app):
        self.app, self.wake, self.stop_flag = app, threading.Event(), False

    def active(self):
        return time.time() - self.app.sessions.last_seen() < self.app.cfg.warm_active and not self.app.auth.storage_locked()

    def once(self):
        """One round; returns how many reads were run."""
        n = 0
        for spec, argv, key, every in self.app.reads.warm_targets():
            if self.stop_flag or not self.active():
                break
            age = self.app.reads.age(key)
            if age is None or age >= every:
                self.app.reads.fetch(spec, argv, key)
                n += 1
                time.sleep(self.app.cfg.warm_pause)
        return n

    def loop(self):
        while not self.stop_flag:
            try:
                if self.active():
                    self.once()
                self.app.reads.save(self.app.cfg.cache_file)
            except Exception:
                pass
            self.wake.wait(3)
            self.wake.clear()

    def start(self):
        threading.Thread(target=self.loop, daemon=True).start()


# ─────────────────────────── HTTP ───────────────────────────
CSP = ("default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; "
       "connect-src {connect}; base-uri 'none'; form-action 'self'; frame-ancestors 'none'")
COOKIE = "hs_session"


UNLOCK_LOCK = threading.Lock()
# the warn line of unlock.sh when another job held an instance and Incus was left off (ADR 0038 JR25); group 1 says who held it
UNLOCK_INCUS_SKIPPED = re.compile(r"^  ! Incus and the instances were not started: (.+?)(?:; try again when it is done\.)?\r?$", re.M)
# and its line when that start failed
UNLOCK_INCUS_FAILED = re.compile(r"^  ! The start of Incus failed\. (Incus is switched off|Switching Incus off failed too: it may still start)\.\r?$", re.M)
UNLOCK_NOT_RUN = "The unlock could not be run (or took longer than three minutes). Try `hs unlock` on the server."


def parse_unlock(rc, out, passphrase):
    """(status, reason) from the exit code and plain output of `hs sys unlock stdin`. The reason never holds the passphrase."""
    text = out.replace(passphrase, "***") if passphrase else out
    if rc == 0:
        skipped = UNLOCK_INCUS_SKIPPED.search(text)
        if skipped:
            return "ok", "Unlocked. Incus and the instances were not started: %s. Run `hs unlock` on the server when that job is done." % skipped.group(1)
        failed = UNLOCK_INCUS_FAILED.search(text)
        if failed and failed.group(1) == "Incus is switched off":
            return "ok", ("Unlocked, but the start of Incus failed. Incus is off until `hs unlock` runs again on the server. Apps that had "
                          "already started keep running and are not stopped cleanly by a shutdown now: run `hs unlock` again before one.")
        if failed:
            return "ok", ("Unlocked, but the start of Incus failed and it could not be switched off: it may still start. "
                          "Run `hs unlock` on the server again, and before a shutdown.")
        return "ok", "Unlocked. The services are starting."
    low = text.lower()
    if rc == RC_NOT_RUN:
        return "failed", UNLOCK_NOT_RUN
    if "opens nothing" in low or "not the passphrase" in low or "did not accept" in low or "vault did not open" in low:
        return "failed", "Wrong passphrase."
    if "still locked" in low:
        return "failed", "Some disks stayed locked. Check them with `hs unlock --status` on the server."
    return "failed", "Unlocking failed. Check `hs unlock --status` on the server."




class _NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *a, **k):
        return None


class Proxy:
    """The VPS status document (kind proxyserver), fetched from the one configured URL, cached for a few seconds."""
    MAX = 256 * 1024

    def __init__(self, cfg):
        self.cfg, self.lock, self.at, self.value = cfg, threading.Lock(), 0, None

    def get(self):
        url = self.cfg.proxy_url
        if not re.match(r"^https?://", url or ""):
            return 404, {"error": "not configured"}
        with self.lock:
            if self.value and time.time() - self.at < self.cfg.proxy_ttl:
                return self.value
            self.value = self._fetch(url)
            self.at = time.time()
            return self.value

    def _fetch(self, url):
        try:
            opener = urllib.request.build_opener(_NoRedirect)
            with opener.open(urllib.request.Request(url, headers={"Accept": "application/json"}), timeout=self.cfg.proxy_timeout) as r:
                raw = r.read(self.MAX + 1)
            if len(raw) > self.MAX:
                return 502, {"error": "answer too big"}
            doc = json.loads(raw.decode("utf-8"))
            if not isinstance(doc, dict):
                return 502, {"error": "not a status document"}
            return 200, doc
        except Exception as e:
            return 502, {"error": "not reachable" if isinstance(e, (urllib.error.URLError, OSError)) else "not a status document"}


def state_db_path():
    return ls.state_db_path()


_EVENT_STORE = None


def event_store_module():
    """scripts/lib/event_store.py: which file holds the event log (setting historyStore, ADR 0042). Loaded once; its rule is read each call."""
    global _EVENT_STORE
    if _EVENT_STORE is None:
        spec = importlib.util.spec_from_file_location("event_store", os.path.join(os.path.dirname(os.path.abspath(__file__)), "lib", "event_store.py"))
        _EVENT_STORE = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(_EVENT_STORE)
    return _EVENT_STORE


def collector_alive(hb, now=None):
    """The heartbeat row (time, every) of the collector is fresh: not older than max(15, 3 x every) seconds (one rule for `down` and for the status of a document)."""
    return ls.collector_alive(hb, now)


def live_db_read(topic):
    """-> (document, heartbeat) from the state database, read-only, no subprocess. The document is None when the topic has no row (or
    there is no database yet), else a dict {out, rc, gen, ts (= updated), err, ts_err, ttl, src}; the heartbeat is (time, every) or None.
    OSError when the database cannot be read now."""
    docs, hb = ls.db_read(topic)
    return docs.get(topic), hb


class LiveStore:
    """Where the web gets a read from (ADR 0026): a read with a topic is the row of the table `live` in state.db (written by the collector hs-live);
    no process is started. A read without a topic, one whose capability is off, ?fresh=1 and a state database that cannot be read are the direct
    read (Reads.get_aged): there is no 503 "state service down". No fresh heartbeat (the collector does not run) and no row for the topic: also the
    direct read, so a server without its collector still shows data; a collector and no row yet: 503 "refreshing".
    Freshness is the heartbeat, not the age of the document (a document changes only with its output): X-HS-Age is the time since the collector
    last finished a round, the document's own change time is X-HS-Updated, and the status is `expired` as soon as the collector is not running.
    get(spec, argv, key, fresh) -> (code, object, age in seconds or None, extra headers as a tuple of (name, value)); request(topic) asks for a new reading."""

    def __init__(self, cfg, reads):
        self.cfg, self.reads = cfg, reads
        try:
            self.caps = {t: i["cap"] for t, i in ls.topic_info().items()}
        except OSError:
            self.caps = {}
        try:
            self.ivals = {t[0]: t[2] for t in ls.topics()}
        except OSError:
            self.ivals = {}

    def off(self, spec, argv, key, fresh=False):
        code, obj, age = self.reads.get_aged(spec, argv, key, fresh=fresh)
        return code, obj, age, ()

    def get(self, spec, argv, key, fresh=False):
        topic = spec.get("topic")
        cap = spec["cap"] if "cap" in spec else self.caps.get(topic)
        if fresh or not isinstance(topic, str) or not ls.cap_on(cap):
            return self.off(spec, argv, key, fresh=fresh)
        try:
            doc, hb = live_db_read(topic)
        except OSError:
            return self.off(spec, argv, key, fresh=fresh)
        now = time.time()
        alive = collector_alive(hb, now)
        if doc is None:
            if not alive:
                return self.off(spec, argv, key, fresh=fresh)
            return 503, {"error": "refreshing", "retry_after": 2}, None, (("Retry-After", "2"),)
        try:
            ts = float(doc.get("ts") or 0)
            code, obj = Reads._shape(spec, int(doc.get("rc") or 0), str(doc.get("out") or ""))
            failed = bool(doc.get("err")) and float(doc.get("ts_err") or 0) > ts
        except (TypeError, ValueError):
            return 502, {"error": "The stored answer is not readable."}, None, ()
        checked = max(ts, float(hb[0])) if (hb and alive and ts) else ts      # the last time the collector looked and the answer was still this one
        if failed:
            status = ls.status_of(doc, self.ivals.get(topic, 60), now)
        elif not alive:
            status = "expired"
        else:
            status = ls.status_of(dict(doc, ts=checked), self.ivals.get(topic, 60), now)
        more = (("X-HS-Status", status), ("X-HS-Updated", str(int(ts)) if ts else "-"))
        if failed:
            more += (("X-HS-Stale", str(int(float(doc["ts_err"])))),
                     ("X-HS-State", "stale" if ts else "error"),
                     ("X-HS-Last-Ok", str(int(ts)) if ts else "-"),
                     ("X-HS-Topic", topic),
                     ("X-HS-Error", ls.clean(doc["err"], 160).encode("ascii", "replace").decode()))
        return code, obj, max(0.0, now - checked), more

    def request(self, topic):
        """count the topic up (the collector wakes on it); fire and forget, "*" = every topic"""
        threading.Thread(target=ls.cli_refresh, args=(["--all"] if topic == "*" else [topic],), daemon=True).start()


SAMPLE_BATCH = 20      # samples in one POST /api/live/sample


class SampleGate:
    """Rate limit of the delay samples of the Live state page (#486): per session and in total, a sliding minute. In memory only."""
    SAMPLE_PER_SESSION = 20
    SAMPLE_TOTAL = 120

    def __init__(self, clock=time.time):
        self.clock, self.lock, self.by, self.all = clock, threading.Lock(), {}, []

    def allow(self, key):
        now = self.clock()
        with self.lock:
            self.all = [t for t in self.all if now - t < 60]
            mine = [t for t in self.by.get(key, ()) if now - t < 60]
            if len(mine) >= self.SAMPLE_PER_SESSION or len(self.all) >= self.SAMPLE_TOTAL:
                self.by[key] = mine
                return False
            mine.append(now)
            self.all.append(now)
            self.by[key] = mine
            if len(self.by) > 500:      # sessions that are gone
                self.by = {k: v for k, v in self.by.items() if v}
            return True


SID = re.compile(r"[A-Za-z0-9_-]{8,64}$")
MAX_STREAM_TOPICS = 256


def parse_topics(raw):
    """D13: the topic list of a subscription: a comma separated string or a list of names -> frozenset; None when it is not one (a topic is a
    name, `<topic>` or `<topic>:<arg>`, at most MAX_STREAM_TOPICS of them). `*` alone or in the list means every topic."""
    if isinstance(raw, str):
        raw = [x for x in raw.split(",") if x]
    if not isinstance(raw, list) or len(raw) > MAX_STREAM_TOPICS:
        return None
    out = set()
    for t in raw:
        if not isinstance(t, str) or not (t == "*" or re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_.:@=-]{0,127}", t)):
            return None
        out.add(t)
    return frozenset(out)


class StreamQueue(queue.Queue):
    """The queue of one open stream plus what it wants: `topics` None = every `changed` (no `topics=` at connect: old clients, tests), else the
    set it subscribed to (`*` in it = all); `sid` and `owner` (the session token) let POST /api/events/subscribe find it."""
    topics = None
    sid = ""
    owner = ""

    def wants(self, topic):
        t = self.topics
        return t is None or topic in t or "*" in t


class Events:
    """The hub behind /api/events: a watcher follows the change counters and the heartbeat of the collector and hands every change to each open stream. A stream is a
    queue of ("changed", topic, gen) | ("domain", row) | ("resync",) | ("down",) | ("up",). feed() is also how tests push a message."""

    def __init__(self, cfg):
        self.cfg, self.lock, self.queues = cfg, threading.Lock(), set()
        self.by_sid = {}             # stream id (chosen by the page) -> its queue, for the subscribe call
        self.sent_changed = 0        # `changed` items put on a stream queue (after the topic filter) / offered to one: for `hs live measure` (D13)
        self.offered_changed = 0
        self.counters = None         # topic -> gen as the watcher saw it last; None = not read yet (the first read is the baseline, no event)
        self.last_event = None       # id of the newest event-log row the watcher saw; None = not read yet (the first read is the baseline)
        self.collector_up = None     # the heartbeat of hs-live is fresh; None = not looked at yet
        self.on_change = None        # App sets it: called once per round that saw a change made outside the web (clears the read cache)
        self.wake = threading.Event()  # set by the push socket: a writer said "look at the counters now" (D11)
        self.woke_push = 0           # rounds the watcher started because of a datagram
        self.woke_fallback = 0       # rounds it started because the fallback period ran out
        self.push_up = False         # the socket is bound and the listener runs
        self.lease_now = threading.Event()   # set when a stream came or changed its topics: the lease thread writes at once (D14)
        self.lease_every = 10.0      # seconds between two renewals of the leases while a stream is open
        self.lease_written = 0       # rounds that wrote leases (a test and `hs live measure` look at it)
        self._sdb = None

    def add(self, topics=None, sid="", owner=""):
        q = StreamQueue(maxsize=256)
        q.topics, q.sid, q.owner = topics, sid, owner
        with self.lock:
            self.queues.add(q)
            if sid:
                self.by_sid[sid] = q
        self.lease_now.set()
        return q

    def remove(self, q):
        with self.lock:
            self.queues.discard(q)
            if q.sid and self.by_sid.get(q.sid) is q:
                del self.by_sid[q.sid]

    def subscribe(self, sid, owner, topics):
        """D13: replace the topic set of the open stream `sid` of this session. -> (added topics, {topic: gen}) or None when there is no such stream
        (of this owner). The gens let the page see a change that came between its read and this call."""
        with self.lock:
            q = self.by_sid.get(sid)
            if q is None or q.owner != owner:
                return None
            old = q.topics
            q.topics = topics
            counters = dict(self.counters or {})
        self.lease_now.set()
        added = sorted(t for t in topics if t != "*" and (old is not None and t not in old and "*" not in old))
        gens = {}
        for t in added:
            g = counters.get("live:" + t, counters.get(t))
            if g is not None:
                gens[t] = g
        return added, gens

    def feed(self, *item):
        with self.lock:
            targets = list(self.queues)
        changed = item[0] == "changed"
        for q in targets:
            if changed:
                self.offered_changed += 1
                if not q.wants(item[1]):
                    continue                # D13: this stream did not subscribe to the topic; domain events and the rest always go out
                self.sent_changed += 1
            try:
                q.put_nowait(item)
            except queue.Full:
                # the hub never blocks on a slow stream; it drops what the stream holds and says so (ADR 0005 rule 7)
                try:
                    while True:
                        q.get_nowait()
                except queue.Empty:
                    pass
                try:
                    q.put_nowait(("resync",))
                except queue.Full:
                    pass

    def start_watch(self):
        self.start_push()
        threading.Thread(target=self._watch, daemon=True).start()
        threading.Thread(target=self._lease, daemon=True).start()

    def demanded(self):
        """D14: the topics the open streams want: the union of their sets; a stream without a set (old client) or with `*` wants every topic (`*`)."""
        with self.lock:
            sets = [q.topics for q in self.queues]
        out = set()
        for t in sets:
            if t is None or "*" in t:
                return {"*"}
            out |= set(t)
        return out

    def write_leases(self):
        """Lease the wanted topics in the table `demand` (state-db.py, 30 s). Best effort: no database, a busy one, no table: nothing happens and the
        collector runs the topics at their idle interval. Only this thread writes, so a slow database never holds up a request or the watcher."""
        topics = self.demanded()
        db = env("HS_STATE_DB", os.path.join(env("HS_STATE_DIR", "/var/lib/hs"), "state.db"))
        if not topics or not os.path.exists(db):
            return False
        try:
            if self._sdb is None:
                spec = importlib.util.spec_from_file_location("state_db", os.path.join(os.path.dirname(os.path.abspath(__file__)), "state-db.py"))
                self._sdb = importlib.util.module_from_spec(spec)
                spec.loader.exec_module(self._sdb)
            c = self._sdb.demand_open()
            try:
                self._sdb.demand_put(c, sorted(topics), time.time())
            finally:
                c.close()
        except Exception:
            return False
        self.lease_written += 1
        return True

    def _lease(self):
        while True:
            try:
                self.write_leases()
            except Exception:
                pass
            if self.lease_now.wait(self.lease_every):
                self.lease_now.clear()
                time.sleep(0.05)        # a page that registers several topics in a row is one write

    def start_push(self):
        """D11: listen on the unix datagram socket cfg.live_sock; every datagram wakes the watcher at once. Best effort: no folder, no rights, a dead
        listener: nothing else changes, the watcher keeps polling at cfg.events_watch (the fallback). Returns True when the socket is bound."""
        path = self.cfg.live_sock
        if not path or not hasattr(socket, "AF_UNIX"):
            return False
        try:
            os.makedirs(os.path.dirname(path) or ".", exist_ok=True)
            try:
                os.unlink(path)
            except FileNotFoundError:
                pass
            sock = socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM)
            sock.bind(path)
            try:
                os.chmod(path, 0o600)       # only root pokes (the collector, hs); the datagram carries no data anyway
            except OSError:
                pass
        except OSError:
            return False
        self.push_up = True
        threading.Thread(target=self._listen, args=(sock,), daemon=True).start()
        return True

    def _listen(self, sock):
        try:
            while True:
                sock.recv(64)
                self.wake.set()
        except Exception:
            pass
        finally:
            self.push_up = False
            try:
                sock.close()
            except Exception:
                pass

    def push_stats(self):
        return {"push": self.woke_push, "fallback": self.woke_fallback, "socket": self.push_up, "time": int(time.time()),
                "changed_sent": self.sent_changed, "changed_offered": self.offered_changed}

    def write_push_stats(self):
        """The counters for `hs live load` (and the Live state page, step 19): a small file in the run folder, best effort."""
        path = self.cfg.live_push_file
        if not path:
            return
        try:
            tmp = path + ".new"
            with open(tmp, "w", encoding="utf-8") as f:
                json.dump(self.push_stats(), f)
            os.replace(tmp, path)
        except OSError:
            pass

    def read_counters(self):
        """-> {topic: gen} from the table `topics` of the state database (read-only, no subprocess); {} while there is no database or table;
        None when it could not be read now (busy): the watcher keeps what it knows."""
        db = env("HS_STATE_DB", os.path.join(env("HS_STATE_DIR", "/var/lib/hs"), "state.db"))
        if not os.path.exists(db):
            return {}
        try:
            c = sqlite3.connect("file:%s?mode=ro" % db.replace("\\", "/"), uri=True, timeout=2)
            try:
                c.execute("PRAGMA query_only=1")
                return {t: int(g) for t, g in c.execute("SELECT topic, gen FROM topics")}
            finally:
                c.close()
        except sqlite3.OperationalError as e:
            return {} if "no such table" in str(e) else None
        except sqlite3.Error:
            return None

    def read_heartbeat(self):
        """-> (time, every) of the heartbeat row of the collector (mode db); () when there is no database, table or row; None when busy."""
        db = env("HS_STATE_DB", os.path.join(env("HS_STATE_DIR", "/var/lib/hs"), "state.db"))
        if not os.path.exists(db):
            return ()
        try:
            c = sqlite3.connect("file:%s?mode=ro" % db.replace("\\", "/"), uri=True, timeout=2)
            try:
                c.execute("PRAGMA query_only=1")
                row = c.execute("SELECT time, every FROM heartbeat WHERE name = 'hs-live'").fetchone()
                return (int(row[0]), int(row[1])) if row else ()
            finally:
                c.close()
        except sqlite3.OperationalError as e:
            return () if "no such table" in str(e) else None
        except sqlite3.Error:
            return None

    def poll_heartbeat(self, now=None):
        """One round: the collector is down when its heartbeat is older than max(15, 3 x every) s. The first look is the baseline (`down`
        only when it is already down); after that `down` or `up` once per change. `up` comes alone: the pages read again on their own timers."""
        hb = self.read_heartbeat()
        if hb is None:
            return
        t = time.time() if now is None else now
        alive = bool(hb) and t - hb[0] <= max(15, 3 * hb[1])
        before, self.collector_up = self.collector_up, alive
        if before is None:
            if not alive:
                self.feed("down")
        elif before != alive:
            self.feed("up" if alive else "down")

    def record_probe(self, topic, gen):
        """hs live measure: one line (topic, gen, epoch ms, open streams) when a probe counter reached the stream queues. Best effort."""
        path = self.cfg.probe_file
        if not path:
            return
        with self.lock:
            n = len(self.queues)
        try:
            mode = "a"
            try:
                if os.path.getsize(path) > 262144:
                    mode = "w"
            except OSError:
                pass
            with open(path, mode, encoding="utf-8") as f:
                f.write("%s\t%d\t%d\t%d\n" % (topic, gen, int(time.time() * 1000), n))
        except OSError:
            pass

    def _event_db(self):
        """The file that holds the event log: state.db, or history.db when the setting historyStore says so (scripts/lib/event_store.py)."""
        return event_store_module().read_path()

    def read_events(self, after, limit=None):
        """-> the event-log rows with id > after (oldest first, dicts as the stream sends them); None when the log cannot be read now.
        With limit: ("resync",) instead when the gap is not served (the id is older than the oldest kept row, newer than the newest, or more
        than `limit` rows behind)."""
        db = self._event_db()
        if not os.path.exists(db):
            return ("resync",) if limit is not None and after else []
        try:
            c = sqlite3.connect("file:%s?mode=ro" % db.replace("\\", "/"), uri=True, timeout=2)
            try:
                c.execute("PRAGMA query_only=1")
                if limit is not None and after:
                    lo, hi = c.execute("SELECT MIN(id), MAX(id) FROM events").fetchone()
                    if hi is None:
                        return []
                    if after > hi or after + 1 < lo or c.execute("SELECT COUNT(*) FROM events WHERE id > ?", (after,)).fetchone()[0] > limit:
                        return ("resync",)
                rows = c.execute("SELECT id, time, source, kind, subject, level, text, payload FROM events WHERE id > ? ORDER BY id LIMIT ?",
                                 (after, limit if limit is not None else 1000)).fetchall()
            finally:
                c.close()
        except sqlite3.Error:
            return None
        out = []
        for i, t, src, kind, subj, lvl, text, payload in rows:
            try:
                pl = json.loads(payload) if payload else None
            except ValueError:
                pl = None
            out.append({"id": i, "time": t, "source": src, "kind": kind, "subject": subj or "", "level": lvl, "text": text or "", "payload": pl})
        return out

    def poll_events(self):
        """One round: every new row of the event log becomes a `domain` item for the streams. The first read is the baseline (no item)."""
        if self.last_event is None:
            db = self._event_db()
            if not os.path.exists(db):
                return
            try:
                c = sqlite3.connect("file:%s?mode=ro" % db.replace("\\", "/"), uri=True, timeout=2)
                try:
                    self.last_event = c.execute("SELECT MAX(id) FROM events").fetchone()[0] or 0
                finally:
                    c.close()
            except sqlite3.Error:
                pass
            return
        for row in self.read_events(self.last_event) or []:
            self.last_event = row["id"]
            self.feed("domain", row)

    def poll_counters(self):
        """One round: every topic whose gen moved gets a `changed`; a change made outside the web (hs in a terminal, a
        timer) also clears the read cache. A `reads:<key>` counter is the collector keeping newer output: the event only, the cache stays."""
        now = self.read_counters()
        if now is None:
            return
        before, self.counters = self.counters, now
        if before is None:
            return
        moved = sorted((t, g) for t, g in now.items() if g != before.get(t))
        if any(not t.startswith(("reads:", "live:")) for t, _ in moved) and self.on_change:
            self.on_change()
        for t, g in moved:
            if t.startswith("live:"):
                self.feed("changed", t[5:], g)      # the document of that topic has a new gen; a page knows the topic by its own name
            elif "live:" + t in now:
                pass                                # a hook asked for a new reading; the collector answers with live:<topic> (other gen, same event)
            else:
                self.feed("changed", t, g)
            if t == "live:probe":
                self.record_probe(t, g)

    def _watch(self):
        saved = (0, 0, 0, 0)
        while True:
            try:
                self.poll_counters()
            except Exception:
                pass          # the watcher must not die
            try:
                self.poll_events()
            except Exception:
                pass
            try:
                self.poll_heartbeat()
            except Exception:
                pass
            # sleep until a datagram comes or the fallback period is over; a missing socket just means the full period every time
            if self.wake.wait(self.cfg.events_watch):
                self.wake.clear()
                self.woke_push += 1
            else:
                self.woke_fallback += 1
            now = (self.woke_push, self.woke_fallback, self.sent_changed, self.offered_changed)
            if now != saved and (self.woke_push + self.woke_fallback) % 5 == 0:
                saved = now
                self.write_push_stats()


class ChangesSeen:
    """The last revision of the changelog each web user has seen (What's new): {user: 40 hex}. Kept in a file of the state folder, 0600."""
    def __init__(self, cfg):
        self.path, self.lock, self.data = cfg.changes_seen_file, threading.Lock(), {}
        try:
            with open(self.path, encoding="utf-8") as f:
                d = json.load(f)
            if isinstance(d, dict):
                self.data = {str(k): v for k, v in d.items() if isinstance(v, str) and re.fullmatch(r"[0-9a-f]{40}", v)}
        except (OSError, ValueError):
            pass

    def get(self, user):
        with self.lock:
            return self.data.get(str(user), "")

    def set(self, user, rev):
        with self.lock:
            self.data[str(user)] = rev
            if not self.path:
                return
            tmp = self.path + ".tmp"
            try:
                fd = os.open(tmp, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
                with os.fdopen(fd, "w", encoding="utf-8") as f:
                    json.dump(self.data, f)
                os.replace(tmp, self.path)
            except OSError:
                pass


class NetmapSampler:
    """The counters stream of the network map (docs/PLAN-network-map.md, part 2). ONE sample (`hs sys netmap counters`) per tick for all open pages:
    a thread runs only while at least one stream is open (join() starts it, leave() of the last one stops it), so a server nobody looks at is
    never sampled. A stream waits for the next sample number and sends it; it never starts a process itself. Counters, not rates."""

    def __init__(self, app):
        self.app, self.cond, self.users = app, threading.Condition(), 0
        self.seq, self.sample, self.thread = 0, None, None

    def join(self):
        """-> True when a stream may open (at most cfg.netmap_max), False when the limit is reached."""
        with self.cond:
            if self.users >= self.app.cfg.netmap_max:
                return False
            self.users += 1
            if self.thread is None:
                self.thread = threading.Thread(target=self._loop, daemon=True, name="netmap-sampler")
                self.thread.start()
            return True

    def leave(self):
        with self.cond:
            self.users = max(0, self.users - 1)
            self.cond.notify_all()

    def _take(self):
        """One reading: {t: epoch ms, rows: [[id, rx, tx], ...]} or None when the command failed (the stream then sends nothing, no old value)."""
        t0 = time.time()
        rc, out = _run([self.app.cfg.hs, "sys", "netmap", "counters"], timeout=10)
        if rc != 0:
            return None
        rows = [line.split("\t") for line in out.splitlines() if line.count("\t") == 2]
        return {"t": int(t0 * 1000), "rows": rows}

    def _loop(self):
        while True:
            with self.cond:
                if self.users == 0:
                    self.thread, self.sample = None, None      # nobody is looking: stop, and forget the old numbers
                    return
            started = time.time()
            s = self._take()
            with self.cond:
                self.seq += 1
                self.sample = s
                self.cond.notify_all()
            time.sleep(max(0.2, self.app.cfg.netmap_every - (time.time() - started)))

    def wait(self, last, timeout):
        """-> (seq, sample) newer than `last`, or (last, None) after `timeout` seconds."""
        with self.cond:
            self.cond.wait_for(lambda: self.seq != last, timeout)
            return (self.seq, self.sample) if self.seq != last else (last, None)


class App:
    def _token_owner(self, owner, realm):
        """The role of the owner of a token now (tk.TokenAuth reads it at most once an hour): ("role", r), ("gone", None) or ("down", None).
        A domain owner is a name WORKGROUP_user (the audit form); the groups are asked as the plain user."""
        if realm == "local":
            return ("role", "admin") if owner == self.cfg.local_user else ("gone", None)
        wg = self.cfg.workgroup
        user = owner[len(wg) + 1:] if wg and owner.startswith(wg + "_") else owner
        if not wg or not USER_RE.fullmatch(user):
            return ("gone", None)
        role = self.auth.domain_role(user)
        if role:
            return ("role", role)
        return ("gone", None) if self.auth.domain_reachable() else ("down", None)

    def _session_role(self, user, realm):
        """The role of a domain session's person now: the same hourly answer as for their tokens (tk.TokenAuth.owner_role: a day of grace while the
        domain controller is down, then viewer). The session name is the workgroup, a backslash and the user; None = gone."""
        wg = self.cfg.workgroup
        return self.tokens.owner_role("%s_%s" % (wg, user.split("\\")[-1]), realm) if wg else None

    def __init__(self, cfg=None, auth=None):
        self.cfg = cfg or Config()
        self.auth = auth or Auth(self.cfg)
        self.sessions, self.throttle, self.facts, self.reads = Sessions(self.cfg), Throttle(), Facts(self.cfg), Reads(self.cfg)
        # looked up at call time: tests swap self.auth methods; a stand-in auth without the method means "no password check" (fail open, as an unreadable shadow)
        self.sessions.fp_of = lambda user, fresh=False: getattr(self.auth, "local_fingerprint", lambda u, fresh=False: "")(user, fresh=fresh)
        self.plans = Plans(self.cfg.plan_ttl)
        self.requests = RequestIds()
        self.roles = RoleTable(self.cfg.roles_file)
        self.tokens = tk.TokenAuth(tk.Store(), self._token_owner)
        self.sessions.owner_role = self._session_role
        self.changes_seen = ChangesSeen(self.cfg)
        self.first_run = fr.FirstRun(self.cfg.first_run_file)
        self.reads.on_clear = self.plans.clear
        self.store = LiveStore(self.cfg, self.reads)
        self.samples = SampleGate()      # rate limit of POST /api/live/sample (#486)
        self.events = Events(self.cfg)       # main() starts the watcher of the counters and the heartbeat
        self.events.on_change = self.reads.clear
        self.proxy = Proxy(self.cfg)
        self.warmer = Warmer(self)       # started by main(), not here
        self.terminals = wt.Terminals()
        self.vmconsoles = vc.consoles()
        self.incus = vc.IncusApi()                      # tests replace this with a fake
        self.stream_lock, self.streams, self.event_streams = threading.Lock(), 0, 0
        self.log_streams = {}                           # user -> open log streams (D15)
        self.netmap = NetmapSampler(self)               # the counters stream of the network map
        self.term_spawn = lambda target, name=None: wt.pty_spawn(target, self.cfg.local_user, name=name)      # tests replace this with a fake


def make_handler(app):
    cfg = app.cfg

    class Handler(http.server.BaseHTTPRequestHandler):
        server_version = "hs-web"
        sys_version = ""
        protocol_version = "HTTP/1.1"

        def log_message(self, fmt, *args):      # journal gets one line per request, without cookies or bodies
            if os.environ.get("HS_WEB_QUIET") != "1":
                super().log_message(fmt, *args)

        def address_string(self):               # the request line in the journal names the client hobnix-web saw, not the socket
            if not cfg.legacy_socket:
                return super().address_string()
            return self._client() if getattr(self, "headers", None) is not None else "-"     # a bad request line is logged before any header

        # --- helpers
        def _headers(self, code, ctype, length, extra=()):
            self.send_response(code)
            self.send_header("Content-Type", ctype)
            if length is not None:
                self.send_header("Content-Length", str(length))
            self.send_header("Cache-Control", "no-store")
            self.send_header("X-Content-Type-Options", "nosniff")
            self.send_header("Referrer-Policy", "no-referrer")
            # connect-src also names the websocket of this very host (the browser terminal), only when the Host header is a plain host[:port]
            self.send_header("Content-Security-Policy", CSP.format(connect=wt.csp_connect(self.headers.get("Host", ""), self._https()) if cfg.terminal else "'self'"))
            if self._https():
                self.send_header("Strict-Transport-Security", "max-age=31536000")
            for k, v in extra:
                self.send_header(k, v)
            if code != 401 and public_route(self.path) and self._session():      # nothing about the level before sign-in
                self.send_header("X-HS-Api-Level", api_level())
            self.end_headers()

        def _json(self, code, obj, extra=()):
            data = json.dumps(obj).encode()
            try:
                self._headers(code, "application/json", len(data), extra)
                if self.command != "HEAD":
                    self.wfile.write(data)
            except (BrokenPipeError, ConnectionResetError):
                self.close_connection = True      # the browser gave up waiting (a slow plan): nothing to tell it, no traceback in the log

        def _token(self):
            for part in self.headers.get("Cookie", "").split(";"):
                k, _, v = part.strip().partition("=")
                if k == COOKIE:
                    return v
            return ""

        def _session(self):
            """The signed-in person: a bearer token (verified once per request by _bearer_refused, never a cookie) or the session of the cookie."""
            if self.headers.get("Authorization", "")[:7].lower() == "bearer ":
                bc = getattr(self, "_bc", None)
                return bc[1] if bc and bc[0] is self.headers else None
            return app.sessions.get(self._token(), app.auth.storage_locked())

        def _csrf_ok(self, s):
            """A cookie session needs its CSRF token; a bearer token has no cookie, so there is nothing to forge (ADR 0012 decision 4)."""
            return bool(s.get("via")) or secrets.compare_digest(self.headers.get("X-CSRF-Token", ""), s["csrf"])

        def _bearer_refused(self):
            """`Authorization: Bearer <token>` (ADR 0012 decisions 4 to 6, D4): answers the request itself and returns True when the token is refused
            (401, or 429 while the address or the token id is locked). Sets self._bc = (headers, session) for _session when it is good. The address is
            counted like a wrong password (the same Throttle, key tok:<address>); the token id by the limiter of the token store."""
            h = self.headers.get("Authorization", "")
            if h[:7].lower() != "bearer ":
                return False
            ip = self._client()
            wait = app.throttle.wait("tok:" + ip)
            if wait:
                self._json(429, {"error": "Too many tries. Wait %d seconds." % wait, "retry_after": wait}, (("Retry-After", str(wait)),))
                return True
            res = app.tokens.check(h)
            if res[0] == "ok":
                i = res[1]
                self._bc = (self.headers, {"user": i["owner"], "realm": i["realm"], "role": i["role"], "csrf": "", "via": i["id"], "created": 0, "seen": 0})
                return False
            _, code, text, tid, count = res
            if count:
                app.throttle.failed("tok:" + ip)
            print("web token refused: %s from %s" % (tid or "-", ip), flush=True)      # the id, never the token
            extra = (("Retry-After", "300"),) if code == 429 else ()
            self._json(code, {"error": text}, extra + (("WWW-Authenticate", "Bearer"),))
            return True

        @staticmethod
        def _role(s):
            """The role of a session. A session written before roles existed has none: only Domain Admins and the local admin could sign in
            then, so it is an admin. Any other value that is not a role is a viewer."""
            r = s.get("role")
            return "admin" if r is None else r if r in ROLES else "viewer"

        def _allowed(self, s, words, change=False):
            """The one role check (ADR 0012 decision 3): after the session is known, before the command runs. `words` are the words after `hs sys`.
            A refused call is a 403 that names both roles, runs nothing and writes no audit line (the web log has it)."""
            need, have = app.roles.need(words), self._role(s)
            if words[:1] == ["ext"] and len(words) > 2:      # a package's entry names its own role; the core row still counts when it has one
                ext_refresh()
                need = ext_need(words, need if app.roles.match(words)[1] else "viewer")
            if s.get("via") and words[:1] and words[0] in TOKEN_DENIED:      # a token never manages tokens, people, secrets or the unlock, whatever its role
                print("web refused: token %s may not %s" % (s["via"], " ".join(words[:2])), flush=True)
                self._json(403, {"error": "A token cannot use this.", "required": "admin", "role": have})
                return False
            if change and s.get("via") and words[0] not in TOKEN_CHANGE_ALLOWED:      # a token starts changes of an explicit list of areas only (#944)
                print("web refused: token %s may not change %s" % (s["via"], words[0]), flush=True)
                self._json(403, {"error": "A token cannot use this.", "required": "admin", "role": have})
                return False
            if role_ok(have, need):
                return True
            print("web refused: %s (%s) may not %s, needs %s" % (s["user"], have, " ".join(words[:3]), need), flush=True)
            self._json(403, {"error": "Your role (%s) may not do this. It needs %s." % (have, need), "required": need, "role": have})
            return False

        def _same_origin(self):
            origin = self.headers.get("Origin", "")
            host = self.headers.get("Host", "")
            return bool(origin) and bool(host) and urllib.parse.urlsplit(origin).netloc == host

        def _read(self, limit=4096):
            # The body is always read (keep-alive: an unread body would be taken for the next request). Too big = close.
            try:
                n = int(self.headers.get("Content-Length", "0"))
            except ValueError:
                n = -1
            if n < 0 or n > limit:
                self.close_connection = True
                return None
            return self.rfile.read(n)

        def _json_body(self, raw):
            if raw is None or self.headers.get("Content-Type", "").split(";")[0].strip() != "application/json":
                return None
            try:
                obj = json.loads(raw or b"{}")
            except ValueError:
                return None
            return obj if isinstance(obj, dict) else None

        def _cookie(self, token, max_age):
            return ("Set-Cookie", "%s=%s; Path=/; HttpOnly; SameSite=Strict; Max-Age=%d%s" % (COOKIE, token, max_age, "; Secure" if self._https() else ""))

        def _https(self):
            """True for a request that came through `tailscale serve` (HTTPS ends there): it connects from this machine itself. A request straight from the home network
            (webLan) is plain HTTP, and a Secure cookie or HSTS would make the browser drop the login there. The gateway (Traefik, port 80) also connects
            from this machine but says X-Forwarded-Proto: http for a plain request: that one is not HTTPS either.
            On the legacy socket only hobnix-web can connect, and it always sets X-Forwarded-Proto after its own rule 3 check: https counts, nothing else."""
            if cfg.legacy_socket:
                return self.headers.get("X-Forwarded-Proto", "").strip().lower() == "https"
            if not cfg.secure or self.client_address[0] not in ("127.0.0.1", "::1"):
                return False
            return self.headers.get("X-Forwarded-Proto", "").strip().lower() != "http"

        def _claim_source_ok(self, ip):
            """The claim door is for servers on the same network: loopback, RFC 1918, link-local, IPv6 ULA, the tailnet (100.64.0.0/10, fd7a:115c:a1e0::/48)."""
            try:
                a = ipaddress.ip_address(ip.split("%")[0])
            except ValueError:
                return False
            if a.version == 6 and a.ipv4_mapped:
                a = a.ipv4_mapped
            # an explicit list: Python's is_private also takes Teredo, 64:ff9b:1::/48 and other ranges that are no home network
            nets = ("127.0.0.0/8", "::1/128", "10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16", "169.254.0.0/16", "fe80::/10", "fc00::/7",
                    "100.64.0.0/10", "fd7a:115c:a1e0::/48")
            return any(a in ipaddress.ip_network(n) for n in nets)

        def _pair_door(self, path, raw):
            """POST /api/remote/claim and /api/remote/push: no session (the code is the credential), a source check, one refusal shape
            ({"v":1,"error":"code.unknown|code.rate|code.unavailable"}). The body goes to hs sys remote claim|accept on stdin as it came (it is the
            associated data of the box). Nothing about the code or the answer is logged."""
            ip = self._client()
            word = "claim" if path.endswith("/claim") else "accept"
            if not self._claim_source_ok(ip) or raw is None:
                return self._json(404, {"v": 1, "error": "code.unknown"})
            rc, out = _run([cfg.hs, "sys", "remote", word, "--source", ip], stdin=raw, timeout=40)
            try:
                body = json.loads(out)
            except ValueError:
                return self._json(503, {"v": 1, "error": "code.unavailable"})
            if rc == 0:
                return self._json(200, body)
            status = {"code.unknown": 404, "code.rate": 429}.get(body.get("error") if isinstance(body, dict) else None, 503)
            return self._json(status, {"v": 1, "error": {404: "code.unknown", 429: "code.rate"}.get(status, "code.unavailable")})

        def _client(self):
            """The address the throttle counts. Behind the local proxy (tailscale serve) every request comes from 127.0.0.1: then the proxy's X-Forwarded-For names the client."""
            if cfg.legacy_socket:
                # behind hobnix-web: it replaced any client-sent header with one entry; no usable entry gives "-" (fails closed: private_client("-") is False)
                fwd = self.headers.get("X-Forwarded-For", "").split(",")[-1].strip()
                return fwd if re.fullmatch(r"[0-9a-fA-F:.]{3,45}", fwd) else "-"
            ip = self.client_address[0]
            if cfg.trust_proxy and ip in ("127.0.0.1", "::1"):
                # The LAST entry: the one our own proxy added (tailscale serve and Traefik set the header from the peer they saw; a proxy that appends
                # keeps what the client sent in front). The first entry is whatever the client wrote.
                fwd = self.headers.get("X-Forwarded-For", "").split(",")[-1].strip()
                if re.fullmatch(r"[0-9a-fA-F:.]{3,45}", fwd):
                    return fwd
            return ip

        def _ua(self):
            """A short browser name from the User-Agent header (shown in the session list); never the header itself."""
            ua = self.headers.get("User-Agent", "")
            for needle, name in (("Firefox/", "Firefox"), ("Edg/", "Edge"), ("Chrome/", "Chrome"), ("Safari/", "Safari"), ("curl/", "curl")):
                if needle in ua:
                    return name
            return "other"

        # --- GET
        def _host_refused(self):
            """DNS rebinding: a page on the attacker's name that resolves to this server would be same-origin with it (Origin == Host holds). Refuse a Host that
            is not ours, for every request; the answer names the setting that lets another name in."""
            host = self.headers.get("Host", "")
            if board_host_ok(host, cfg.secure):
                return False
            sys.stderr.write("web: refused Host %r (add it to the setting webAllowedHosts)\n" % host[:100])
            self._json(421, {"error": "unknown host name", "hint": "set webAllowedHosts (hs config set webAllowedHosts <name>) to let this name in"})
            return True

        def do_HEAD(self):
            self.do_GET()

        def do_GET(self):
            if self._host_refused() or self._bearer_refused():
                return
            path = urllib.parse.urlsplit(self.path).path
            if path == "/api/hello":
                return self._hello()
            if path == "/api/terminal/ws":
                return self._terminal_ws(urllib.parse.parse_qs(urllib.parse.urlsplit(self.path).query))
            if path == "/api/vmconsole/ws":
                return self._vmconsole_ws(urllib.parse.parse_qs(urllib.parse.urlsplit(self.path).query))
            if path == "/api/session":
                s = self._session()
                if not s:
                    return self._json(401, {"error": "not signed in"})
                return self._json(200, {"user": s["user"], "realm": s["realm"], "role": self._role(s), "csrf": s["csrf"], "features": features(cfg, app.first_run)})
            if path == "/api/settings-layout":
                if not self._session():
                    return self._json(401, {"error": "not signed in"})
                return self._json(200, overlay_layout())
            if path == "/api/sessions":
                s = self._session()
                if not s:
                    return self._json(401, {"error": "not signed in"})
                rows = app.sessions.listing(self._token())
                if self._role(s) != "admin":
                    rows = [r for r in rows if r["user"] == s["user"]]      # whose sessions exist is for admins; everybody sees their own
                return self._json(200, {"sessions": rows})
            if path == "/theme.css":
                data = theme_css(cfg.accent).encode()
                self._headers(200, "text/css; charset=utf-8", len(data), (("Cache-Control", "no-cache"),))
                if self.command != "HEAD":
                    self.wfile.write(data)
                return
            if path == "/favicon.svg":
                data = favicon_svg(cfg.accent).encode()
                self._headers(200, "image/svg+xml", len(data), (("Cache-Control", "no-cache"),))
                if self.command != "HEAD":
                    self.wfile.write(data)
                return
            if path == "/api/proxy/status":
                if not self._session():
                    return self._json(401, {"error": "not signed in"})
                code, obj = app.proxy.get()
                return self._json(code, obj)
            if path.startswith("/api/poster/"):
                return self._poster(urllib.parse.unquote(path[len("/api/poster/"):]))
            if path.startswith("/api/pkg/asset/"):
                return self._pkg_asset(path[len("/api/pkg/asset/"):])
            if path.startswith("/api/docs/"):
                return self._docs(path[len("/api/docs/"):], urllib.parse.parse_qs(urllib.parse.urlsplit(self.path).query))
            if path == "/api/changes/seen":
                s = self._session()
                if not s:
                    return self._json(401, {"error": "not signed in"})
                return self._json(200, {"rev": app.changes_seen.get(s["user"])})
            if path == "/api/board":
                return self._board()
            if path == "/api/events":
                return self._events()
            if path.startswith("/api/logs/stream/"):
                return self._logs_stream(path[len("/api/logs/stream/"):], urllib.parse.parse_qs(urllib.parse.urlsplit(self.path).query))
            if path == "/api/netmap/stream":
                return self._netmap_stream()
            if path.startswith("/api/sys/jobs/stream/"):
                return self._jobs_stream(urllib.parse.unquote(path[len("/api/sys/jobs/stream/"):]), urllib.parse.parse_qs(urllib.parse.urlsplit(self.path).query))
            if path.startswith("/api/sys/"):
                return self._sys(path, urllib.parse.parse_qs(urllib.parse.urlsplit(self.path).query))
            if path.startswith("/api/"):
                return self._json(404, {"error": "unknown"})
            return self._static(path)

        def _poster(self, name):
            """one picture of $HS_STATE_DIR/posters; the name is checked and the real path must stay in the folder"""
            if not self._session():
                return self._json(401, {"error": "not signed in"})
            if not re.fullmatch(r"poster-[A-Za-z0-9._-]{1,120}\.png", name) or ".." in name:
                return self._json(404, {"error": "no such poster"})
            root = os.path.realpath(env("HS_POSTER_DIR", os.path.join(env("HS_STATE_DIR", "/var/lib/hs"), "posters")))
            full = os.path.realpath(os.path.join(root, name))
            if not (full.startswith(root + os.sep) and os.path.isfile(full)):
                return self._json(404, {"error": "no such poster"})
            with open(full, "rb") as f:
                data = f.read()
            self._headers(200, "image/png", len(data), (("Content-Disposition", 'inline; filename="%s"' % name), ("Cache-Control", "private, max-age=300")))
            if self.command != "HEAD":
                self.wfile.write(data)

        def _pkg_asset(self, rest):
            """GET /api/pkg/asset/<repo>/<name>/<file>: the svg icon or a screenshot of a package (hs sys pkg asset, the role of that row). The bytes
            come from a repository and are not trusted: the names are checked, the size is capped, the type comes from the name and must match
            the first bytes (nosniff), and the answer runs nothing: an svg opened on its own is sandboxed by its own CSP."""
            s = self._session()
            if not s:
                return self._json(401, {"error": "not signed in"})
            parts = [urllib.parse.unquote(x) for x in rest.split("/")]
            repo, name, file = (parts[0], parts[1], "/".join(parts[2:])) if len(parts) >= 3 else ("", "", "")
            if not (re.fullmatch(PKG_REPO, repo) and re.fullmatch(PKG_NAME, name) and re.fullmatch(PKG_ASSET, file)):
                return self._json(404, {"error": "no such picture"})
            if not self._allowed(s, ["pkg", "asset", name, file]):
                return
            ctype, data = pkg_asset(cfg.hs, repo, name, file)
            if not ctype:
                return self._json(404, {"error": "no such picture"})
            self._headers(200, ctype, len(data), (("Content-Security-Policy", "default-src 'none'; style-src 'unsafe-inline'; sandbox"),
                                                  ("Content-Disposition", 'inline; filename="%s"' % file.rsplit("/", 1)[-1])))
            if self.command != "HEAD":
                self.wfile.write(data)

        def _docs(self, rest, query):
            """the guides: index.json, one page as Markdown, or a search. Only while the capability docs is on."""
            if not self._session():
                return self._json(401, {"error": "not signed in"})
            if "docs" not in capabilities():
                return self._json(404, {"error": "the documentation page is switched off"})
            if rest == "index":
                data = docs_read("index.json")
                if data is None:
                    return self._json(404, {"error": "not built", "hint": "hs docs build"})
                self._headers(200, "application/json", len(data), (("Cache-Control", "no-cache"),))
                if self.command != "HEAD":
                    self.wfile.write(data)
                return
            parts = [urllib.parse.unquote(x) for x in rest.split("/")]
            if len(parts) == 3 and parts[0] == "page" and DOCS_LANG.match(parts[1]) and DOCS_SLUG.match(parts[2]):
                data = docs_read(f"{parts[1]}/{parts[2]}.md")
                if data is None:
                    return self._json(404, {"error": "no such page"})
                self._headers(200, "text/markdown; charset=utf-8", len(data), (("Cache-Control", "no-cache"),))
                if self.command != "HEAD":
                    self.wfile.write(data)
                return
            if rest == "search":
                lang = (query.get("lang") or [""])[0]
                if lang and not DOCS_LANG.match(lang):
                    lang = ""
                return self._json(200, {"hits": docs_search((query.get("q") or [""])[0], lang)})
            return self._json(404, {"error": "unknown"})

        def _sys(self, path, query):
            s = self._session()
            if not s:
                return self._json(401, {"error": "not signed in"})
            fresh = bool(query.pop("fresh", None))      # ?fresh=1: the refresh button of a page (not part of the allowlisted query)
            words = [urllib.parse.unquote(x) for x in path[len("/api/sys/"):].split("/") if x]
            if words[:2] == ["token", "list"] and self._role(s) != "admin":
                query["owner"] = [actor_name(s["user"])]      # whose tokens exist is for admins; everybody else sees their own (the cache key holds the owner)
            hit = app.reads.resolve(words, query)
            if hit is None:
                return self._json(404, {"error": "unknown"})
            if not self._allowed(s, hit[1]):
                return
            code, obj, age, more = app.store.get(*hit, fresh=fresh)
            self._json(code, obj, extra=((("X-HS-Age", str(int(age))),) if age is not None else ()) + tuple(more))

        def _board(self):
            """The dashboard tiles for the page /dashboard and the Services page. Only while the dashboard variant is web. A session always works;
            without one the setting dashboardOpen, a private client address and a Host header that names this server are needed."""
            if runtime_setting("dashboard") != "web" or "dashboard" not in capabilities():
                return self._json(404, {"error": "the dashboard is not the web one"})
            if not self._session():
                if (runtime_setting("dashboardOpen") or "").lower() != "true":
                    return self._json(403, {"error": "open dashboard is off: hs config set dashboardOpen true"})
                if not private_client(self._client()):
                    return self._json(403, {"error": "only from the home network or Tailscale"})
                if not board_host_ok(self.headers.get("Host", ""), cfg.secure):
                    return self._json(403, {"error": "unknown host name"})
            if app.auth.storage_locked():
                return self._json(200, {"schema": 1, "locked": True, "tiles": [], "incus_ui": False})
            ages, rows = [], {}
            for words in (("services", "tiles"), ("services", "stats")):
                hit = app.reads.resolve(list(words), {})
                if hit is None:
                    rows[words] = []
                    continue
                code, obj, age, _ = app.store.get(*hit)
                rows[words] = obj.get("rows", []) if code == 200 and isinstance(obj, dict) else []
                if age is not None:
                    ages.append(int(age))
            tiles = []
            for r in rows[("services", "tiles")]:
                r = list(r) + [""] * (6 - len(r))
                group, title, link, desc, icon, name = r[:6]
                tiles.append({"service": name if name != "-" else "", "group": group if group != "-" else "Other", "title": title, "href": link,
                              "description": "" if desc == "-" else desc, "icon": "" if icon == "-" else icon, "stats": []})
            by = {t["service"]: t for t in tiles if t["service"]}
            for r in rows[("services", "stats")]:        # service, index, label, state, value, unit (hs sys services stats); only ok ones
                r = list(r) + [""] * (6 - len(r))
                if r[3] == "ok" and r[0] in by and len(by[r[0]]["stats"]) < 3:
                    by[r[0]]["stats"].append({"label": r[2], "value": r[4], "unit": "" if r[5] == "-" else r[5]})
            try:
                with open(env("HS_INCUS_UI_FILE", "/etc/hs/incus-ui"), encoding="utf-8") as f:
                    incus_ui = f.readline().strip() == "on"
            except OSError:
                incus_ui = True
            self._json(200, {"schema": 1, "locked": False, "age": max(ages) if ages else None, "incus_ui": incus_ui, "tiles": tiles})

        def _jobs_stream(self, unit, query):
            """Server-sent events for one job: the same `hs sys jobs tail` rows as the read, pushed as they appear, ended when the unit ends.
            One thread per stream (at most cfg.stream_max); the page falls back to polling the read when this answers anything but 200."""
            s = self._session()
            if not s:
                return self._json(401, {"error": "not signed in"})
            frm = (query.get("from") or ["0"])[0]
            if not re.fullmatch(UNIT, unit) or not re.fullmatch(r"[0-9]{1,7}", frm):
                return self._json(404, {"error": "unknown"})
            if not self._allowed(s, ["jobs", "tail", unit]):      # the stream is the read `jobs tail`
                return
            with app.stream_lock:
                if app.streams >= cfg.stream_max:
                    return self._json(503, {"error": "too many open streams"})
                app.streams += 1
            try:
                self.close_connection = True
                self._headers(200, "text/event-stream", None, (("Connection", "close"), ("X-Accel-Buffering", "no")))
                self.wfile.write(b"retry: 3000\n\n")
                self.wfile.flush()
                nxt, gone, quiet, first, last, t0 = int(frm), 0, 0, True, None, time.time()
                while time.time() - t0 < cfg.stream_hours * 3600:
                    if not app.sessions.get(self._token(), app.auth.storage_locked()):
                        break                                               # signed out, expired or locked: ends like the polling would (401)
                    rc, out = _run([cfg.hs, "sys", "jobs", "tail", unit, str(nxt)], timeout=30)
                    rows = [line.split("\t") for line in out.splitlines() if line != ""]
                    if rc != 0 and not rows:
                        gone += 1
                        state = "unknown"
                    else:
                        state = next((r[1] for r in rows if r[0] == "state" and len(r) > 1), "unknown")
                        nxt = next((int(r[1]) for r in rows if r[0] == "next" and len(r) > 1 and r[1].isdigit()), nxt)
                        gone = gone + 1 if state == "unknown" else 0
                    news = first or state != last or any(r[0] in ("line", "exit") for r in rows)
                    if news:
                        self.wfile.write(b"data: " + json.dumps({"rows": rows}).encode() + b"\n\n")
                        quiet = 0
                    else:
                        quiet += 1
                        if quiet % 15 == 0:
                            self.wfile.write(b": ping\n\nevent: beat\ndata: {}\n\n")   # keeps proxies from closing an idle stream
                    self.wfile.flush()
                    first, last = False, state
                    if state in ("ok", "failed") or (state == "unknown" and gone >= 4):
                        break
                    time.sleep(cfg.stream_every)
                self.wfile.write(b"event: end\ndata: {}\n\n")
                self.wfile.flush()
            except (OSError, ValueError):
                pass                                                         # the browser went away
            finally:
                with app.stream_lock:
                    app.streams -= 1

        def _netmap_stream(self):
            """The counters of the network map as server-sent events: `data: {t, rows: [[id, rx, tx], ...]}` about every cfg.netmap_every seconds
            (totals; `-` = unreadable; the page divides two readings). The samples come from one shared thread that runs only while a stream is
            open. 503 at cfg.netmap_max streams: the page then polls `sys netmap counters` as its fallback."""
            s = self._session()
            if not s:
                return self._json(401, {"error": "not signed in"})
            if not self._allowed(s, ["netmap", "counters"]):
                return
            if not app.netmap.join():
                return self._json(503, {"error": "too many open streams"})
            try:
                self.close_connection = True
                self._headers(200, "text/event-stream", None, (("Cache-Control", "no-cache"), ("Connection", "close"), ("X-Accel-Buffering", "no")))
                self.wfile.write(b"retry: 3000\n\n")
                self.wfile.flush()
                seq, t0, quiet = -1, time.time(), 0
                while time.time() - t0 < cfg.stream_hours * 3600:
                    if not app.sessions.get(self._token(), app.auth.storage_locked()):
                        break                                               # signed out, expired or locked
                    seq, sample = app.netmap.wait(seq, 5)
                    if sample is not None:
                        self.wfile.write(b"data: " + json.dumps(sample).encode() + b"\n\n")
                        quiet = 0
                    else:
                        quiet += 1
                        self.wfile.write(b": ping\n\nevent: beat\ndata: {}\n\n")   # also tells a closed browser (the write fails)
                    self.wfile.flush()
                self.wfile.write(b"event: end\ndata: {}\n\n")
                self.wfile.flush()
            except (OSError, ValueError):
                pass                                                         # the browser went away
            finally:
                app.netmap.leave()

        def _logs_stream(self, kind, query):
            """D15: follow a log as server-sent events. `data: {"lines": [...]}` batches (the first ones are the fill, then what is appended), `event: end` when
            the command ends, `: ping` after silence. One child process per stream (`hs sys ... follow`, plain lines), killed when the browser goes, the session
            ends, the time passed or the cap is hit: cfg.logs_user_max per user and cfg.logs_max in all (apart from events_max). The role is the one of the
            read it replaces (`ct logs`, `docker logs`, `logs show`, `state events`). Never cached, never in a topic: a log may hold secrets. The page
            falls back to the timed read when this answers anything but 200."""
            s = self._session()
            if not s:
                return self._json(401, {"error": "not signed in"})
            if self.headers.get("Origin") and not self._same_origin():
                return self._json(403, {"error": "origin"})
            words = log_follow_words(kind, query) if kind in LOG_KINDS else None
            if words is None:
                return self._json(404, {"error": "unknown"})
            if not self._allowed(s, words[:3] if kind in ("ct", "docker") else words[:2]):
                return
            user = s["user"]
            with app.stream_lock:
                if sum(app.log_streams.values()) >= cfg.logs_max or app.log_streams.get(user, 0) >= cfg.logs_user_max:
                    return self._json(503, {"error": "too many open log streams"})
                app.log_streams[user] = app.log_streams.get(user, 0) + 1
            p = None
            try:
                try:
                    p = subprocess.Popen([cfg.hs, "sys"] + words, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                                         start_new_session=hasattr(os, "killpg"), env=_command_env())
                except (OSError, ValueError):
                    return self._json(503, {"error": "could not start"})
                q = queue.Queue()

                def pump(f=p.stdout):
                    try:
                        for raw in iter(f.readline, b""):
                            q.put(raw.decode("utf-8", "replace").rstrip("\r\n"))
                    except (OSError, ValueError):
                        pass
                    q.put(None)
                threading.Thread(target=pump, daemon=True).start()
                self.close_connection = True
                self._headers(200, "text/event-stream", None, (("Connection", "close"), ("X-Accel-Buffering", "no")))
                self.wfile.write(b"retry: 3000\n\n")
                self.wfile.flush()
                t0, quiet, done = time.time(), 0, False
                while not done and time.time() - t0 < cfg.stream_hours * 3600:
                    batch = []
                    try:
                        item = q.get(timeout=cfg.logs_tick)
                        while True:
                            if item is None:
                                done = True
                                break
                            batch.append(item)
                            if len(batch) >= 500:
                                break
                            item = q.get_nowait()
                    except queue.Empty:
                        pass
                    if not app.sessions.get(self._token(), app.auth.storage_locked()):
                        break                                                # signed out, expired or locked
                    if batch:
                        self.wfile.write(b"data: " + json.dumps({"lines": batch}).encode() + b"\n\n")
                        quiet = 0
                    else:
                        quiet += 1
                        if quiet % cfg.logs_ping == 0 and not done:
                            self.wfile.write(b": ping\n\n")
                    self.wfile.flush()
                    if _client_gone(self.connection):
                        break
                if done:
                    self.wfile.write(b"event: end\ndata: {}\n\n")
                    self.wfile.flush()
            except (OSError, ValueError):
                pass                                                         # the browser went away
            finally:
                if p is not None:
                    _kill_tree(p)
                with app.stream_lock:
                    app.log_streams[user] = app.log_streams.get(user, 1) - 1
                    if app.log_streams[user] <= 0:
                        app.log_streams.pop(user, None)

        def _events(self):
            """Server-sent events: `changed` {topic, gen} when a change counter moved or the collector read a topic again (Events.poll_counters); `domain` (id = event log id) per new log row, replayed after Last-Event-ID (up to 500, else `resync`,
            also sent when a stream queue overflowed); `down` / `up` when the heartbeat of the collector stops or returns; `beat` after events_ping seconds of silence. One thread per stream (at most cfg.events_max). The page reads the topic again when `changed` arrives."""
            if not self._session():
                return self._json(401, {"error": "not signed in"})
            if self.headers.get("Origin") and not self._same_origin():
                return self._json(403, {"error": "origin"})
            with app.stream_lock:
                if app.event_streams >= cfg.events_max:
                    return self._json(503, {"error": "too many open streams"})
                app.event_streams += 1
            qs = urllib.parse.parse_qs(urllib.parse.urlsplit(self.path).query, keep_blank_values=True)
            topics = None
            if "topics" in qs:                                              # D13: no `topics` = every topic (old clients); `topics=` empty = none
                topics = parse_topics(qs["topics"][0])
                if topics is None:
                    with app.stream_lock:
                        app.event_streams -= 1
                    return self._json(400, {"error": "topics must be a comma separated list of topic names."})
            sid = (qs.get("sid") or [""])[0]
            if sid and not SID.match(sid):
                sid = ""
            q = app.events.add(topics, sid, self._token())
            try:
                self.close_connection = True
                self._headers(200, "text/event-stream", None, (("Cache-Control", "no-cache"), ("Connection", "close"), ("X-Accel-Buffering", "no")))
                self.wfile.write(b"retry: 3000\n\n")
                if app.events.collector_up is False:
                    self.wfile.write(b"event: down\ndata: {}\n\n")
                sent = 0                                                     # the newest log id this stream has sent (a live row up to it is a repeat)
                last = (self.headers.get("Last-Event-ID") or "").strip() or (qs.get("after") or [""])[0]      # the header wins (ADR 0039 rule 11)
                if last.isdigit():
                    rows = app.events.read_events(int(last), 500)
                    if rows is None or rows == ("resync",):
                        self.wfile.write(b"event: resync\ndata: {}\n\n")
                    else:
                        for row in rows:
                            sent = row["id"]
                            self.wfile.write(b"id: %d\nevent: domain\ndata: " % sent + json.dumps(row).encode() + b"\n\n")
                self.wfile.flush()
                t0 = time.time()
                while time.time() - t0 < cfg.stream_hours * 3600:
                    try:
                        item = q.get(timeout=cfg.events_ping)
                    except queue.Empty:
                        item = None
                    if not app.sessions.get(self._token(), app.auth.storage_locked()):
                        break                                               # signed out, expired or locked
                    if item is None:
                        self.wfile.write(b": ping\n\nevent: beat\ndata: {}\n\n")  # keeps proxies from closing an idle stream; `beat` lets the page see a stalled stream (livewatch.js)
                    elif item[0] == "domain":
                        if item[1]["id"] <= sent:
                            continue
                        sent = item[1]["id"]
                        self.wfile.write(b"id: %d\nevent: domain\ndata: " % sent + json.dumps(item[1]).encode() + b"\n\n")
                    elif item[0] == "changed":
                        self.wfile.write(b"event: changed\ndata: " + json.dumps({"topic": item[1], "gen": item[2]}).encode() + b"\n\n")
                    else:
                        self.wfile.write(b"event: " + item[0].encode() + b"\ndata: {}\n\n")
                    self.wfile.flush()
            except (OSError, ValueError):
                pass                                                         # the browser went away
            finally:
                app.events.remove(q)
                with app.stream_lock:
                    app.event_streams -= 1

        def _hello_static(self):
            """What the sign-in page needs to draw itself at once (no facts: those are read from the server)."""
            locked = app.auth.storage_locked()
            domain = bool(cfg.workgroup)
            return {
                "locked": locked,
                "domain": {"available": domain and not locked, "workgroup": cfg.workgroup, "realm": cfg.realm} if domain else None,
                "local_user": cfg.local_user,
                "setup": {"open": bool(cfg.first_run_file) and app.first_run.is_open()},      # only whether; never when it expires or what is in the file
            }

        def _hello(self):
            d = self._hello_static()
            d["facts"] = app.facts.get(d["locked"])
            self._json(200, d)

        def _static(self, path):
            root = os.path.realpath(cfg.root)
            rel = urllib.parse.unquote(path).lstrip("/")
            full = os.path.realpath(os.path.join(root, rel))
            if not (full.startswith(root + os.sep) and os.path.isfile(full)):
                if "." in os.path.basename(rel) or rel.startswith("assets/"):   # a missing file is a 404, not the app
                    return self._json(404, {"error": "not found"})
                full = os.path.join(root, "index.html")
                if not os.path.isfile(full):
                    return self._json(404, {"error": "the frontend is not built"})
            ctype = mimetypes.guess_type(full)[0] or "application/octet-stream"
            if ctype.startswith("text/") or ctype in ("application/javascript", "image/svg+xml"):
                ctype += "; charset=utf-8"
            with open(full, "rb") as f:
                data = f.read()
            if os.path.basename(full) == "index.html":
                # the sign-in page knows the realm and the lock state before its first request answers: nothing jumps into place afterwards
                tag = b'<meta name="hs-hello" content="' + html.escape(json.dumps(self._hello_static()), quote=True).encode() + b'">'
                data = re.sub(rb'<meta name="hs-hello" content=""\s*/?>', lambda m: tag, data, count=1)
            immutable = full.startswith(os.path.join(root, "assets") + os.sep)
            self._headers(200, ctype, len(data), (("Cache-Control", "public, max-age=31536000, immutable" if immutable else "no-cache"),))
            if self.command != "HEAD":
                self.wfile.write(data)

        # --- POST
        def do_POST(self):
            if self._host_refused():
                self._read(4096)
                self.close_connection = True
                return
            if self._bearer_refused():
                self._read(4096)
                self.close_connection = True
                return
            path = urllib.parse.urlsplit(self.path).path
            raw = self._read(FM_SELECTION_BYTES + 8192 if path in ("/api/plan", "/api/start") else 4096)      # a file manager selection can be long
            if path in ("/api/remote/claim", "/api/remote/push"):      # a server that types a code of this one; no session, no Origin (not a browser)
                return self._pair_door(path, raw)
            if path not in ("/api/login", "/api/logout", "/api/plan", "/api/start", "/api/unlock", "/api/terminal", "/api/vmconsole", "/api/changes/seen", "/api/live/refresh", "/api/live/sample", "/api/events/subscribe", "/api/setup", "/api/sessions/end", "/api/sessions/end-others"):
                return self._json(404, {"error": "unknown"})
            bearer = self.headers.get("Authorization", "")[:7].lower() == "bearer "
            if bearer and path not in ("/api/plan", "/api/start"):
                return self._json(403, {"error": "A token can only plan and start changes."})      # no sign-in, sessions, unlock, terminal or live calls
            if not bearer and not self._same_origin():      # a bearer token is no cookie: there is no browser to trick (ADR 0012 decision 4)
                return self._json(403, {"error": "origin"})
            # One gate for every changing request: a session and its CSRF token, checked before any handler runs, so a handler added later cannot
            # forget it. Only the requests that start a session (login, setup) and logout (which is harmless without a session) are exempt.
            if path not in ("/api/login", "/api/setup", "/api/logout"):
                gate = self._session()
                if not gate:
                    return self._json(401, {"error": "not signed in"})
                if not self._csrf_ok(gate):
                    return self._json(403, {"error": "csrf"})
            body = self._json_body(raw)
            if body is None:
                return self._json(400, {"error": "need a JSON body"})
            if path == "/api/unlock":
                return self._unlock(body)
            if path == "/api/setup":
                return self._setup(body)
            if path == "/api/terminal":
                return self._terminal_ticket(body)
            if path == "/api/vmconsole":
                return self._vmconsole_ticket(body)
            if path == "/api/changes/seen":
                return self._changes_seen(body)
            if path in ("/api/sessions/end", "/api/sessions/end-others"):
                return self._sessions_end(path, body, gate)
            if path == "/api/live/refresh":
                return self._live_refresh(body)
            if path == "/api/live/sample":
                return self._live_sample(body)
            if path == "/api/events/subscribe":
                return self._events_subscribe(body)
            if path in ("/api/plan", "/api/start"):
                return self._change(path[len("/api/"):], body)
            if path == "/api/logout":
                s = self._session()
                if s and not self._csrf_ok(s):
                    return self._json(403, {"error": "csrf"})
                app.sessions.drop(self._token())
                return self._json(200, {"ok": True}, (self._cookie("", 0),))
            return self._login(body)

        def _sessions_end(self, path, body, s):
            """End one session by its id, or all but this one. The gate in do_POST has checked the session and the CSRF token already."""
            ip, actor, token = self._client(), s["user"], self._token()
            mine = None if self._role(s) == "admin" else s["user"]      # only an admin ends other people's sessions
            if path == "/api/sessions/end-others":
                n = app.sessions.end_others(token, mine)
                print("web session ended: %s ended %d other sessions from %s" % (actor, n, ip), flush=True)
                return self._json(200, {"ok": True, "ended": n})
            sid = body.get("id")
            if not isinstance(sid, str) or not re.fullmatch(r"[0-9a-f]{16}", sid):
                return self._json(404, {"error": "no such session"})
            who = next((r["user"] for r in app.sessions.listing(token) if r["id"] == sid), "")
            if mine is not None and who != mine:
                return self._json(404, {"error": "no such session"})
            if not app.sessions.end(sid):
                return self._json(404, {"error": "no such session"})
            print("web session ended: %s ended %s (%s) from %s" % (actor, sid, who, ip), flush=True)
            if sid == app.sessions.sid(token):
                return self._json(200, {"ok": True, "ended": 1, "current": True}, (self._cookie("", 0),))
            return self._json(200, {"ok": True, "ended": 1})

        def _changes_seen(self, body):
            s = self._session()
            if not s:
                return self._json(401, {"error": "not signed in"})
            if not self._csrf_ok(s):
                return self._json(403, {"error": "csrf"})
            rev = body.get("rev")
            if not isinstance(rev, str) or not re.fullmatch(r"[0-9a-f]{40}", rev):
                return self._json(400, {"error": "That revision is not allowed."})
            app.changes_seen.set(s["user"], rev)
            print("web changes seen: %s" % s["user"], flush=True)
            return self._json(200, {"ok": True})

        def _live_refresh(self, body):
            s = self._session()
            if not s:
                return self._json(401, {"error": "not signed in"})
            if not self._csrf_ok(s):
                return self._json(403, {"error": "csrf"})
            topic = body.get("topic")
            if not isinstance(topic, str) or not re.fullmatch(NAME, topic) or topic not in {t[0] for t in ls.topics()}:
                return self._json(400, {"error": "That topic is not known."})
            app.store.request(topic)      # the same message ?fresh=1 sends
            print("web live refresh: %s %s" % (re.sub(r"[^A-Za-z0-9._@-]", "_", str(s["user"])), topic), flush=True)
            return self._json(200, {"ok": True})

        def _events_subscribe(self, body):
            """D13: change the topic set of this session's open stream `sid`. Short on purpose (no subprocess, no disk): the browser keeps only a
            few connections per server and a long request would starve the Start clicks. Any signed-in role; the answer lists the gens of the added
            topics so the page can catch a change that came before the call."""
            sid, topics = body.get("sid"), parse_topics(body.get("topics"))
            if not isinstance(sid, str) or not SID.match(sid) or topics is None:
                return self._json(400, {"error": "Need sid (the stream id) and topics (a list of topic names)."})
            r = app.events.subscribe(sid, self._token(), topics)
            if r is None:
                return self._json(404, {"error": "No such open stream."})
            return self._json(200, {"ok": True, "count": len(topics), "gens": r[1]})

        def _live_sample(self, body):
            """#486 (D8): the Live state page says how long after `changed` it showed the new data. Any signed-in role (a viewer too); only numbers
            are kept (topic, milliseconds), nothing about the person; at most SAMPLE_PER_SESSION a minute per session and SAMPLE_TOTAL for all."""
            s = self._session()
            if not s:
                return self._json(401, {"error": "not signed in"})
            if not self._csrf_ok(s):
                return self._json(403, {"error": "csrf"})
            # one sample {topic, ms} or a batch {samples: [{topic, ms}, ...]} (at most SAMPLE_BATCH); a request counts once against the limit
            raw = body.get("samples") if "samples" in body else [body]
            if not isinstance(raw, list) or not 1 <= len(raw) <= SAMPLE_BATCH or not all(isinstance(x, dict) for x in raw):
                return self._json(400, {"error": "samples must be a list of 1 to %d {topic, ms}." % SAMPLE_BATCH})
            known = {t[0] for t in ls.topics()}
            for x in raw:
                topic, ms = x.get("topic"), x.get("ms")
                if not isinstance(topic, str) or not re.fullmatch(NAME, topic) or topic not in known:
                    return self._json(400, {"error": "That topic is not known."})
                if isinstance(ms, bool) or not isinstance(ms, int) or not 0 <= ms <= 600000:
                    return self._json(400, {"error": "ms must be a whole number of milliseconds from 0 to 600000."})
            if not app.samples.allow(self._token()):
                return self._json(429, {"error": "Too many samples; try again in a minute."})
            for x in raw:
                try:
                    subprocess.run([sys.executable, os.path.join(os.path.dirname(os.path.abspath(__file__)), "state-db.py"), "live-sample", x["topic"], str(x["ms"])],
                                   capture_output=True, timeout=10)
                except (OSError, subprocess.TimeoutExpired):
                    pass      # a sample is best effort
            return self._json(200, {"ok": True})

        def _change(self, verb, body):
            s = self._session()
            if not s:
                return self._json(401, {"error": "not signed in"})
            if not self._csrf_ok(s):
                return self._json(403, {"error": "csrf"})
            if set(body) - CHANGE_FIELDS:      # a public request is strict (ADR 0039 rule 7)
                return self._json(400, {"error": "The request has a field this server does not know.", "code": "api.unknown-field"})
            ch = validate_change(body)
            if ch is None:
                why = share_name_refusal(body)
                if why:
                    return self._json(400, {"error": why, "code": "share.name-too-long"})
                return self._json(400, {"error": "That change is not allowed."})
            area, args, confirm, stdin = ch
            rid = self.headers.get("Idempotency-Key") if verb == "start" else None      # a plan only reads and ignores it (ADR 0039 rule 13)
            if rid is not None and not REQUEST_ID_RE.fullmatch(rid):
                return self._json(400, {"error": "That change is not allowed."})
            if area == "pool" and not pool_change_ok(cfg.hs, args):
                return self._json(400, {"error": "That change is not allowed."})
            if not self._allowed(s, area.split("/") + [verb] + args, change=True):      # "ext/games" = the words `ext games` (an extension package)
                return
            key = request_key(s, rid) if rid is not None else None
            if key:
                how, d = app.requests.claim(key, request_change(area, args, confirm, stdin))
                if how == "repeat":
                    print("web change repeated: %s: %s (request %s)" % (s["user"], area, rid), flush=True)
                    return self._json(200, d)
                if how == "reused":
                    return self._json(409, {"error": "This request id was used for another change.", "code": "job.request-id-reused"})
                if how == "busy":
                    return self._json(200, parse_change("", RC_TIMEOUT))      # the first send still runs: the same answer as a timeout
            _actor.name = actor_name("%s via token %s" % (s["user"], s["via"]) if s.get("via") else s["user"])      # every command below runs for this person (HS_ACTOR, the audit line)
            try:
                return self._change_run(verb, s, area, args, confirm, stdin, rid)
            finally:
                _actor.name = _actor.request = ""
                if key:
                    app.requests.done(key)

        def _change_run(self, verb, s, area, args, confirm, stdin, rid=None):
            cmd = [cfg.hs, "sys"] + area.split("/") + [verb] + args
            if verb == "start" and confirm:
                cmd += ["--confirm", confirm]
            if (area == "jobs" and args[:1] == ["answer"]) or (area == "recipes" and "--interactive" in args) or (area == "apps" and verb == "start"):
                # ADR 0018 rule 11: who answers / who started the run, and with which role (ADR 0012)
                cmd += ["--by", re.sub(r"[^A-Za-z0-9._@-]", "_", str(s["user"])), "--role", self._role(s)]
            if area == "ops":
                cmd += ["--role", self._role(s)]      # the core checks it against the operation (ADR 0045 O6); last word wins, never from the client
            if area == "token":
                cmd += ["--by", actor_name(s["user"]), "--cap", self._role(s)]      # the owner of a new token and the most it may have; never from the client
            if area == "fm" and verb == "start":
                cmd += ["--by", re.sub(r"[^A-Za-z0-9._@-]", "_", str(s["user"]))]       # who, for the audit log of the file manager
            if verb == "start":
                print("web change: %s: %s %s" % (s["user"], area, " ".join(args)), flush=True)   # never the stdin line
            data = (stdin if isinstance(stdin, bytes) else (stdin + chr(10)).encode()) if stdin is not None else None
            t0, shape = time.monotonic(), change_shape(area, args)
            if verb == "plan" and _run is _run_plain:
                key = (area, tuple(args)) if plan_cacheable(area, args, stdin) else None
                hit = app.plans.get(key) if key else None
                if hit is not None:
                    _timing("plan", shape, t0, "cached", None, hit["status"])
                    return self._json(200, hit)
                gen = app.plans.gen
                rc, out, how = _run_watched(cmd, stdin=data, timeout=CHANGE_LIMIT, gone=lambda: _client_gone(self.connection))
                if how == "gone":           # the browser asked something newer: no answer, the connection is closed
                    _timing("plan", shape, t0, how, None, None)
                    print("web plan dropped: %s after %d ms, the browser closed the connection (no answer was sent)" % (shape, (time.monotonic() - t0) * 1000), flush=True)
                    self.close_connection = True
                    return
                d = parse_change(out, rc)
                if key and how == "run" and plan_stable(out, rc, d):
                    app.plans.put(key, gen, d)
                _timing("plan", shape, t0, how, rc, d["status"])
                return self._json(200, d)
            if rid and verb == "start":
                _actor.request = rid       # the command gets HS_REQUEST_ID (_command_env), never an argument
            rc, out = _run(cmd, stdin=data, timeout=CHANGE_LIMIT)
            d = parse_change(out, rc)
            if rid and verb == "start" and rc not in (RC_TIMEOUT, RC_NOT_RUN) and any(line.startswith("status\t") for line in out.splitlines()):
                app.requests.keep(request_key(s, rid),request_change(area, args, confirm, stdin), d)      # the command ran: a resend gets this answer
            if verb == "start":
                app.reads.clear()      # what the pages show next is read again, not served from before the change (clears the plan cache too)
                app.store.request(area_refresh(area))      # the collector reads the topics of the area again
            _timing(verb, shape, t0, "run", rc, d["status"])
            self._json(200, d)

        # --- browser terminal (outside the READS/CHANGES allowlists on purpose; scripts/web_terminal.py)
        def _terminal_ticket(self, body):
            s = self._session()
            if not s:
                return self._json(401, {"error": "not signed in"})
            if not self._csrf_ok(s):
                return self._json(403, {"error": "csrf"})
            if not self._allowed(s, ["terminal"]):      # a shell on the host: no row, so admin only
                return
            if not cfg.terminal:
                return self._json(403, {"error": "Switch on the browser terminal under Settings > Users and access."})
            target = body.get("target")
            if not wt.valid_target(target):
                return self._json(400, {"error": "That terminal is not allowed."})
            if target != "host" and app.auth.storage_locked():
                return self._json(409, {"error": "The storage is locked: instances are down. Unlock it first."})
            ticket = app.terminals.issue(self._token(), target)
            if ticket is None:
                return self._json(429, {"error": "Too many terminals are being opened. Try again in a moment."})
            self._json(200, {"ticket": ticket})

        # --- graphical VM console (ADR 0021; scripts/web_vmconsole.py). Same switch, same rules as the terminal: it is a keyboard on the machine.
        def _vmconsole_ticket(self, body):
            s = self._session()
            if not s:
                return self._json(401, {"error": "not signed in"})
            if not self._csrf_ok(s):
                return self._json(403, {"error": "csrf"})
            if not self._allowed(s, ["vmconsole"]):      # the console of an instance: admin only (ADR 0012, decided 2026-11-10)
                return
            if not cfg.terminal:
                return self._json(403, {"error": "Switch on the browser terminal under Settings > Users and access."})
            target = body.get("target")
            if app.auth.storage_locked():
                return self._json(409, {"error": "The storage is locked: instances are down. Unlock it first."})
            try:
                vc.check_vm(app.incus, target)
            except vc.ConsoleError as e:
                return self._json(e.status, {"error": e.message})
            except OSError:
                return self._json(502, {"error": "The virtual machine service is not reachable."})
            ticket = app.vmconsoles.issue(self._token(), target)
            if ticket is None:
                return self._json(429, {"error": "Too many consoles are being opened. Try again in a moment."})
            self._json(200, {"ticket": ticket})

        def _vmconsole_ws(self, query):
            self.close_connection = True
            if not cfg.terminal:
                return self._json(403, {"error": "Switch on the browser terminal under Settings > Users and access."})
            if not self._same_origin():
                return self._json(403, {"error": "origin"})
            h = self.headers
            if h.get("Upgrade", "").lower() != "websocket" or "upgrade" not in h.get("Connection", "").lower() \
                    or h.get("Sec-WebSocket-Version", "") != "13" or not wt.valid_key(h.get("Sec-WebSocket-Key", "")):
                return self._json(400, {"error": "need a WebSocket upgrade"})
            token = self._token()
            s = self._session()
            target = app.vmconsoles.redeem((query.get("ticket") or [""])[0], token) if s else None
            if not s or target is None:
                return self._json(403, {"error": "ticket"})
            if app.auth.storage_locked():
                return self._json(409, {"error": "The storage is locked."})
            if not app.vmconsoles.acquire(token):
                return self._json(429, {"error": "Too many consoles are open."})
            ip = self._client()
            try:
                try:
                    data, control = vc.open_console(app.incus, target)
                except vc.ConsoleError as e:
                    return self._json(e.status, {"error": e.message})
                except Exception as e:
                    print("web vm console: could not start for %s %s: %s" % (s["user"], target, e.__class__.__name__), flush=True)
                    return self._json(502, {"error": "The console could not be started."})
                relay = vc.VgaRelay(self.connection, data, control, lambda: self._term_alive(token, target),
                                    idle=cfg.term_idle, lifetime=cfg.term_max, check=cfg.term_check)
                try:
                    self.wfile.write(("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
                                      "Sec-WebSocket-Accept: %s\r\n\r\n" % wt.accept_key(h["Sec-WebSocket-Key"])).encode("ascii"))
                    self.wfile.flush()
                except OSError:
                    relay.close()
                    return
                print("web vm console: open %s %s from %s" % (s["user"], target, ip), flush=True)
                why = relay.run()
                print("web vm console: close %s %s from %s (%s)" % (s["user"], target, ip, why), flush=True)
            finally:
                app.vmconsoles.release(token)

        def _term_alive(self, token, target):
            """Is the web session still good? Does not refresh it: an open terminal must not keep a session alive."""
            locked = app.auth.storage_locked()
            if target != "host" and locked:
                return False
            with app.sessions.lock:
                s, now = app.sessions._find(token), time.time()
                return bool(s) and not (now - s["seen"] > cfg.idle or now - s["created"] > cfg.max_age or (locked and s["realm"] == "domain")
                                        or app.sessions.fp_changed(s))

        def _terminal_ws(self, query):
            self.close_connection = True
            if not cfg.terminal:
                return self._json(403, {"error": "Switch on the browser terminal under Settings > Users and access."})
            if not self._same_origin():
                return self._json(403, {"error": "origin"})
            h = self.headers
            if h.get("Upgrade", "").lower() != "websocket" or "upgrade" not in h.get("Connection", "").lower()                     or h.get("Sec-WebSocket-Version", "") != "13" or not wt.valid_key(h.get("Sec-WebSocket-Key", "")):
                return self._json(400, {"error": "need a WebSocket upgrade"})
            token = self._token()
            s = self._session()
            target = app.terminals.redeem((query.get("ticket") or [""])[0], token) if s else None
            if not s or target is None:
                return self._json(403, {"error": "ticket"})
            if target != "host" and app.auth.storage_locked():
                return self._json(409, {"error": "The storage is locked."})
            if not app.terminals.acquire(token):
                return self._json(429, {"error": "Too many terminals are open."})
            ip = self._client()
            try:
                sess = wt.TerminalSession(self.connection, lambda: app.term_spawn(target, wt.session_name(s["user"], target)), lambda: self._term_alive(token, target),
                                          idle=cfg.term_idle, lifetime=cfg.term_max, check=cfg.term_check)
                try:
                    sess.open()
                except Exception as e:
                    print("web terminal: could not start for %s %s: %s" % (s["user"], target, e.__class__.__name__), flush=True)
                    return self._json(500, {"error": "The terminal could not be started."})
                self.wfile.write(("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
                                  "Sec-WebSocket-Accept: %s\r\n\r\n" % wt.accept_key(h["Sec-WebSocket-Key"])).encode("ascii"))
                self.wfile.flush()
                print("web terminal: open %s %s from %s" % (s["user"], target, ip), flush=True)
                why = "error"
                try:
                    why = sess.run()
                finally:
                    sess.close()
                    print("web terminal: close %s %s from %s (%s)" % (s["user"], target, ip, why), flush=True)
            finally:
                app.terminals.release(token)

        def _unlock(self, body):
            s = self._session()
            if not s:
                return self._json(401, {"error": "not signed in"})
            if not self._csrf_ok(s):
                return self._json(403, {"error": "csrf"})
            if not self._allowed(s, ["unlock", "stdin"]):
                return
            pw = body.get("passphrase")
            if not isinstance(pw, str) or not pw or len(pw) > 256 or any(ord(c) < 32 or ord(c) == 127 for c in pw):
                return self._json(400, {"status": "failed", "reason": "Enter the passphrase (one line, up to 256 characters)."})
            ip = self._client()
            keys = ("unlock-ip:" + ip, "unlock")
            wait = app.throttle.wait(*keys)
            if wait:
                return self._json(429, {"status": "failed", "reason": "Too many tries. Wait %d seconds." % wait, "retry_after": wait}, (("Retry-After", str(wait)),))
            if not app.auth.storage_locked():
                return self._json(409, {"status": "failed", "reason": "The storage is not locked."})
            if not UNLOCK_LOCK.acquire(blocking=False):
                return self._json(409, {"status": "busy", "reason": "An unlock is already running."})
            try:
                # hs-web has its own mount namespace (PrivateTmp): a vault mounted from in here would exist only in here, the disks (mapper
                # devices) open for everybody but the host would still see a closed vault. So the unlock runs in a transient unit of its own.
                cmd = [cfg.hs, "sys", "unlock", "stdin"]
                if cfg.unlock_in_unit:
                    cmd = [shutil.which("systemd-run") or "/run/current-system/sw/bin/systemd-run", "--quiet", "--pipe", "--collect", "--wait",
                           "--setenv=HS_CALLER=web", "--setenv=PATH=" + os.environ.get("PATH", "/run/current-system/sw/bin"),
                           "--"] + [shutil.which(cfg.hs) or cfg.hs] + cmd[1:]
                rc, out = _run(cmd, stdin=(pw + chr(10)).encode(), timeout=180)
            finally:
                UNLOCK_LOCK.release()
            status, reason = parse_unlock(rc, out, pw)
            app.plans.clear()      # a plan answered "locked" (or the reverse) must not be served again after this, whatever the outcome
            if status == "failed" and reason != UNLOCK_NOT_RUN:
                app.throttle.failed(*keys)
                time.sleep(cfg.fail_delay)
            elif status == "ok":
                app.throttle.ok(*keys)
            print("web unlock: %s from %s: %s" % (s["user"], ip, status), flush=True)   # never the passphrase or the script output
            self._json(200 if status == "ok" else 422 if status == "failed" else 409, {"status": status, "reason": reason})

        def _setup(self, body):
            """First setup (ADR 0022): the one-time console token + a new password for the local admin. No session needed (there is no account
            yet); LAN addresses only; the token is checked, the password set and the token consumed under one lock, then the person is signed in."""
            if not cfg.first_run_file:
                return self._json(404, {"error": "unknown"})
            token, password = body.get("token"), body.get("password")
            if not isinstance(token, str) or not isinstance(password, str):
                return self._json(400, {"error": "Enter the code from the console and a new password."})
            ip = self._client()
            if not private_client(ip):
                print("web setup refused: not a home network address (%s)" % ip, flush=True)
                return self._json(403, {"error": "The setup answers only on the home network."})
            keys = ("setup-ip:" + ip, "setup")
            wait = app.throttle.wait(*keys)
            if wait:
                return self._json(429, {"error": "Too many tries. Wait %d seconds." % wait, "retry_after": wait}, (("Retry-After", str(wait)),))
            problem = fr.password_problem(password)
            if problem:
                return self._json(400, {"error": problem})
            if not app.first_run.is_open() and app.first_run.status()["state"] == "none":
                return self._json(404, {"error": "unknown"})
            result, user = app.first_run.redeem(token, lambda: cfg.local_user if app.auth.set_local_password(cfg.local_user, password) else None)
            if result == fr.OK:
                app.throttle.ok(*keys)
                locked = app.auth.storage_locked()
                app.sessions.drop(self._token())
                st = app.sessions.create(user, "local", ip, self._ua())
                app.warmer.wake.set()
                s = app.sessions.get(st, locked)
                print("web setup done: %s from %s" % (user, ip), flush=True)      # never the token or the password
                return self._json(200, {"user": user, "realm": "local", "csrf": s["csrf"], "features": features(cfg, app.first_run)}, (self._cookie(st, cfg.max_age),))
            if result in (fr.BAD, fr.BURNED):
                app.throttle.failed(*keys)
                time.sleep(cfg.fail_delay)
                print("web setup refused: wrong code from %s" % ip, flush=True)
                if result == fr.BURNED:
                    return self._json(403, {"error": "That code is used up. On the server console run `hs setup-code issue` for a new one."})
                return self._json(401, {"error": "That code is not right."})
            if result == fr.EXPIRED:
                return self._json(403, {"error": "That code has expired. On the server console run `hs setup-code issue` for a new one."})
            if result == fr.DONE:
                return self._json(409, {"error": "The setup is already done. Sign in."})
            if result == fr.FAILED:
                print("web setup: the password could not be set", flush=True)
                return self._json(500, {"error": "The password could not be set. See the server log."})
            return self._json(404, {"error": "unknown"})

        def _login(self, body):
            realm, user, password = body.get("realm"), body.get("user"), body.get("password")
            if realm not in ("domain", "local") or not isinstance(user, str) or not isinstance(password, str) \
                    or not USER_RE.fullmatch(user) or len(password) > 256:
                return self._json(400, {"error": "Enter a user name and a password."})
            ip = self._client()
            keys = ("ip:" + ip, "user:%s:%s" % (realm, user.lower()))
            wait = app.throttle.wait(keys[0])      # only the address refuses; the user name key never does (#502: a stranger cannot lock the admin out)
            if wait:
                return self._json(429, {"error": "Too many tries. Wait %d seconds." % wait, "retry_after": wait}, (("Retry-After", str(wait)),))

            def deny(message, code=401):
                extra = app.throttle.slow(keys[1], cfg.fail_delay)
                app.throttle.failed(*keys)
                time.sleep(cfg.fail_delay + extra)
                print("web login refused: %s %s from %s" % (realm, user, ip), flush=True)
                return self._json(code, {"error": message})

            locked = app.auth.storage_locked()
            if realm == "domain":
                if not cfg.workgroup or locked:
                    return self._json(409, {"error": "Domain sign-in is not available (the storage is locked, so dc1 is down). Use the local admin."})
                ok = app.auth.domain_password_ok(user, password)
                if ok is None:
                    return self._json(503, {"error": "The domain could not check the password right now. Try again, or sign in as the local admin (see the server log)."})
                if not ok:
                    return deny("Wrong user name or password.")
                role = app.auth.domain_role(user)      # the highest of the three groups; read now, kept for the life of the session (ADR 0012 decision 6)
                if role is None:
                    return deny("Only members of %s, %s or %s can sign in." % (cfg.admin_group, cfg.manager_group, cfg.viewer_group), 403)
                name = "%s\\%s" % (cfg.workgroup, user.lower())
            else:
                role = "admin"      # the local account is the way in while the domain controller is down
                if user != cfg.local_user:
                    return deny("Wrong user name or password.")
                if not app.auth.local_password_ok(user, password):
                    return deny("Wrong user name or password.")
                name = user
            app.throttle.ok(*keys)
            app.sessions.drop(self._token())      # a cookie that came with the login is not kept alive (no session fixation)
            token = app.sessions.create(name, realm, ip, self._ua(), role)
            app.warmer.wake.set()
            s = app.sessions.get(token, locked)
            print("web login: %s (%s) from %s" % (name, role, ip), flush=True)
            self._json(200, {"user": name, "realm": realm, "role": role, "csrf": s["csrf"], "features": features(cfg, app.first_run)}, (self._cookie(token, cfg.max_age),))

    return Handler


class Server(socketserver.ThreadingMixIn, http.server.HTTPServer):
    daemon_threads = True
    allow_reuse_address = True


if hasattr(socketserver, "UnixStreamServer"):        # the module also loads where there are no Unix sockets (helpers and tests on a PC)
    class UnixServer(socketserver.ThreadingMixIn, socketserver.UnixStreamServer):
        """The legacy socket behind hobnix-web (#1429). A Unix peer has no address: the handler sees ("legacy-socket", 0), which is not
        loopback, so nothing that trusts loopback (trust_proxy, the TCP rule of _https) can take it for a local proxy."""
        daemon_threads = True

        def get_request(self):
            conn, _ = self.socket.accept()
            return conn, ("legacy-socket", 0)


def legacy_server(path, handler, group="hobnix-web"):
    """Bind the legacy socket: a stale socket file goes, the file is born 0660 (umask around the bind), then root:<group> 0660 so that only
    hobnix-web (and root) can connect. Called before any thread starts: the umask is process-wide."""
    import grp
    try:
        if stat.S_ISSOCK(os.lstat(path).st_mode):
            os.unlink(path)
    except FileNotFoundError:
        pass
    old = os.umask(0o117)
    try:
        server = UnixServer(path, handler)
    finally:
        os.umask(old)
    os.chown(path, 0, grp.getgrnam(group).gr_gid)
    os.chmod(path, 0o660)
    return server


def main():
    cfg = Config()
    if len(sys.argv) > 1:
        cfg.port = int(sys.argv[1])
    app = App(cfg)
    handler = make_handler(app)
    server = legacy_server(cfg.legacy_socket, handler) if cfg.legacy_socket else None     # never TCP on the socket
    app.reads.load(cfg.cache_file)
    app.warmer.start()
    app.events.start_watch()
    if server is None:
        server = Server((cfg.bind, cfg.port), handler)
    server.serve_forever()


if __name__ == "__main__":
    main()
