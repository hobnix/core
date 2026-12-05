#!/usr/bin/env python3
"""API tokens (ADR 0012 decisions 4 to 6, D4 of docs/PLAN-extensions-access.md): the store, the rate limit and the owner re-check.

A token is `hn_` + 32 random bytes in base64url (43 characters). Its id is the first 8 of those 43 characters: the id names the token in the list, in the
audit line and in the rate limit; the other 35 characters (210 bits) are what nobody can guess. Only the sha256 of the whole token is stored, in
$HS_STATE_DIR/api-tokens.json (mode 0600, on the system disk, not in the vault: a token must work after a boot before anyone unlocks).
The token is printed once, by `create`, and never again.

CLI (scripts/token.sh is the front end; the token goes to stdout only, never into an argument or the environment):
  token_store.py create --name N --owner U --realm domain|local --role R [--days D] [--cap R]   one line: token<TAB>id<TAB>expires
  token_store.py validate <the same options>        exit 0 when create would be allowed, else the reason on stderr (writes nothing)
  token_store.py list [--owner U]                  id, name, owner, realm, role, created, expires, state (active|expired); one per line
  token_store.py find <name>                       the list line of one token, exit 1 when there is none
  token_store.py revoke <name> [--owner U]         exit 0 revoked, 1 no such token
Test knobs: HS_TOKEN_FILE (the file), HS_STATE_DIR.
"""
import hashlib
import hmac
import json
import os
import re
import threading
import time

ROLES = ("viewer", "app-manager", "admin")
PREFIX = "hn_"
TOKEN_RE = re.compile(r"^hn_[A-Za-z0-9_-]{43}$")
RECHECK = 3600            # seconds: how old the owner's role may be before it is read again (ADR 0012 decision 6)
DC_GRACE = 86400          # seconds without a domain controller after which a token above viewer is refused
FAIL_LIMIT, FAIL_WINDOW, LOCK_SECONDS = 60, 60, 300       # D4: 60 failures a minute lock the id for 5 minutes


def role_rank(r):
    return ROLES.index(r) if r in ROLES else -1


def store_path():
    return os.environ.get("HS_TOKEN_FILE") or os.path.join(os.environ.get("HS_STATE_DIR", "/var/lib/hs"), "api-tokens.json")


def token_hash(token):
    return hashlib.sha256(token.encode()).hexdigest()


def token_id(token):
    return token[len(PREFIX):len(PREFIX) + 8]


class Store:
    """The token file, read only (the writer is `hobnix token-store`)."""

    def __init__(self, path=None):
        self.path = path or store_path()

    def _read(self):
        try:
            with open(self.path, encoding="utf-8") as f:
                d = json.load(f)
            return [r for r in d.get("tokens", []) if isinstance(r, dict) and re.fullmatch(r"[0-9a-f]{64}", str(r.get("hash", "")))]
        except (OSError, ValueError, AttributeError):
            return []

    def rows(self):
        return self._read()

    def find(self, token, now=None):
        """The record of a token (any state), or None. Compares the hash in constant time."""
        if not isinstance(token, str) or not TOKEN_RE.fullmatch(token):
            return None
        h = token_hash(token)
        hit = None
        for r in self._read():
            if hmac.compare_digest(r["hash"], h):
                hit = r
        return hit

    def by_id(self, tid):
        return next((r for r in self._read() if r.get("id") == tid), None)


class Limiter:
    """D4: 60 failures in a minute lock one token id for 5 minutes. A failure is a token that names an id and is wrong, expired, or whose owner is gone.
    The clock is injected so a test can move it."""

    def __init__(self, clock=time.time):
        self.clock, self.lock, self.fails, self.until = clock, threading.Lock(), {}, {}

    def locked(self, tid):
        with self.lock:
            return max(0, int(self.until.get(tid, 0) - self.clock() + 0.999))

    def failed(self, tid):
        now = self.clock()
        with self.lock:
            if len(self.fails) > 4096:
                self.fails = {k: v for k, v in self.fails.items() if v and now - v[-1] < FAIL_WINDOW}
                self.until = {k: v for k, v in self.until.items() if v > now}
            f = [t for t in self.fails.get(tid, []) if now - t < FAIL_WINDOW] + [now]
            self.fails[tid] = f
            if len(f) >= FAIL_LIMIT:
                self.until[tid] = now + LOCK_SECONDS
                self.fails[tid] = []

    def ok(self, tid):
        with self.lock:
            self.fails.pop(tid, None)


class TokenAuth:
    """Turns `Authorization: Bearer <token>` into (record, role) or a refusal. The role of a token is never above its owner's role as the owner
    has it now: it is read from `resolver(record)` at most once an hour per owner (ADR 0012 decision 6), and a token that has not been seen to
    work for a day while the domain controller is down stays at viewer.

    resolver(owner, realm) -> ("role", <role>) the owner has this role now
                              ("gone", None)    the account is disabled, removed, or in none of the three groups any more
                              ("down", None)    the domain controller does not answer (no verdict)
    """

    def __init__(self, store, resolver, clock=time.time, limiter=None):
        self.store, self.resolver, self.clock = store, resolver, clock
        self.limiter = limiter or Limiter(clock)
        self.cache = {}      # (owner, realm) -> {"role", "at" (when read), "good" (last time a verdict was a role)}
        self.lock = threading.Lock()

    def owner_role(self, owner, realm):
        """-> role or None (gone). Reads the resolver when the cached answer is older than RECHECK."""
        now, key = self.clock(), (owner, realm)
        with self.lock:
            c = self.cache.get(key)
        if c and now - c["at"] < RECHECK:
            return c["role"]
        verdict, role = self.resolver(owner, realm)
        with self.lock:
            if verdict == "role" and role in ROLES:
                self.cache[key] = {"role": role, "at": now, "good": now}
                return role
            if verdict == "down" and c:
                # no verdict: keep what we knew, for a day; after that nothing above viewer (ADR 0012 decision 6)
                keep = c["role"] if now - c["good"] <= DC_GRACE else "viewer"
                self.cache[key] = {"role": keep, "at": now, "good": c["good"]}
                return keep
            if verdict == "down":
                self.cache[key] = {"role": "viewer", "at": now, "good": 0}      # never known: the least a token can be
                return "viewer"
            self.cache.pop(key, None)
            return None

    def check(self, header):
        """-> ("ok", info) | ("refused", status, text, tid or None, count_failure). info = {id, name, owner, realm, role, expires}.
        The caller counts failure=True against the address (and this counts it against the id)."""
        h = (header or "").strip()
        if not h[:7].lower() == "bearer ":
            return ("none",)
        token = h[7:].strip()
        if not TOKEN_RE.fullmatch(token):
            return ("refused", 401, "That is not a token.", None, True)
        tid = token_id(token)
        wait = self.limiter.locked(tid)
        if wait:
            return ("refused", 429, "Too many wrong tries for this token. Wait %d seconds." % wait, tid, False)
        rec = self.store.find(token)
        if rec is None:
            known = self.store.by_id(tid) is not None
            if known:
                self.limiter.failed(tid)      # the id exists, the secret is wrong: that is what the per id limit is for
            return ("refused", 401, "That token is not valid.", tid if known else None, True)
        if rec["expires"] <= self.clock():
            self.limiter.failed(tid)
            return ("refused", 401, "That token has expired.", tid, True)
        owner_role = self.owner_role(rec["owner"], rec["realm"])
        if owner_role is None:
            self.limiter.failed(tid)
            return ("refused", 401, "The owner of that token can no longer sign in.", tid, True)
        role = rec["role"] if role_rank(rec["role"]) <= role_rank(owner_role) else owner_role
        self.limiter.ok(tid)
        return ("ok", {"id": rec["id"], "name": rec["name"], "owner": rec["owner"], "realm": rec["realm"], "role": role,
                       "expires": rec["expires"]})
