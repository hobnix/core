#!/usr/bin/env python3
"""Packages: recipes and extensions as one thing (docs/PLAN-packages.md, step 1). Standard library only.

  pkg.py list [--kind recipe|extension|capability] [--all] [--json]   name, kind, version, audience, title (personal ones only with --all)
  pkg.py states --market F --parts F --pending F --recipes F --running F   the lifecycle stage and flags of every package (pkg_states.py, ADR 0027)
  pkg.py updates                                           packages whose tree version is newer than the recorded one
  pkg.py repo-check [--release] [<folder>]                             check a package repository checkout: index.toml against its folders
  pkg.py validate [--warn]                                 check every manifest (--warn: also print what is only advised, on stderr) (and that a recipe's header agrees); exit 1 on a problem
    return out


  pkg.py repo-unbumped <tag> [<folder>]                    packages of a repository checkout whose folder changed since <tag> without a version rise (package.toml AND index.toml); exit 1 when any (docs and comment-only edits do not count)
  pkg.py validate                                          check every manifest (and that a recipe's header agrees); exit 1 on a problem
  pkg.py check-draft                                       a package.toml draft on stdin: level, where, text per finding; exit 1 on an error (web package builder)
  pkg.py convert <recipe-script>                           print the package.toml for a recipe written with header lines
  pkg.py record <name> [--applied]                         remember the tree's version as installed (installed.toml); --applied: a run applied it
  pkg.py applied                                           name, version the last successful run applied
  pkg.py api                                               the API level of the core helpers
  pkg.py perms-check <folder> [name]                       exit 1 and the reasons when the declared permissions do not cover what the package uses (hs ext enable refuses it)
  pkg.py backup-paths <name>                               the paths of [app.backup] mode = "paths", one per line (the recipe run seeds the backup rules from them)
  pkg.py secrets <name>                                    name TAB kind of every [[secret]] the package declares (ADR 0057)
  pkg.py perms <name>                                     the permissions the package declares, one per line; "-" when it declares none (ADR 0014: declared, not enforced)
  pkg.py vendor --from <package folder> --to <checkout>   copy a capability module into <checkout>/vendor/ and write the lock (lib/pkg_vendor.py)
  pkg.py unvendor <name> --to <checkout> | vendor-check --to <checkout>
  pkg.py index tree|build|validate|sign|verify|assemble|diff|pin ...  the signed package index index.json of a repository (lib/pkg_index.py; CI builds and signs it)
  pkg.py new <name> --template recipe|extension [--dir <path>]  start a package in a checkout of a package repository (pkg_new.py)

Repositories (docs/PLAN-packages.md, "Repositories" and "Trust"); the git work is `git`, signatures are SSH signatures on release tags:
  pkg.py repo list                                         name, url, signed|unsigned, default|added
  pkg.py repo add <name> <url> (--key <allowed_signers> | --unsigned)
  pkg.py repo remove <name>                                an added repository (the two defaults stay)
  pkg.py fetch [<repo>]                                    update the local clones and find the newest tag whose signature verifies
  pkg.py available                                         packages in the repositories (cache): repo, name, kind, version, installed
  pkg.py market                                            everything installable as data: name, kind, repo, version, installed, state (new|current|update|orphan), core, audience, title
  pkg.py capabilities                                      the capability packages of the repositories: name, repo, version, installed, state, requires, type, title
  pkg.py stage-check <name> <folder> --repo <repo> --tag <tag> [--accept <list>]
                                                           the checks of install for a folder the core staged; writes nothing
  pkg.py install <name> [--repo <repo>]                    fetch the package at the verified tag into <state>/packages/current/<name>
  pkg.py update <name> [--yes] [--accept-permissions]     show the diff and the permissions, ask, install the new tag; NEW permissions need the typed name (or the flag)
  pkg.py remove <name>                                     forget an installed repository package (a recipe's container is never touched)

Manifests: packages/<name>/package.toml (a recipe: its script is run.sh beside it) and
capabilities/<name>/package.toml (an extension). [[events]] of a manifest -> <state>/pkg-events/<name>.tsv (scripts/lib/pkg_events.py).
Knobs for tests: HS_PACKAGES_ROOT (the checkout), HS_STATE_DIR (installed.toml), HS_PKG_EVENTS_DIR (the installed events).
"""
import json
import os
import re
import shutil
import subprocess
import sys
import tarfile
import io
import importlib.util
import tomllib

HERE = os.path.dirname(os.path.abspath(__file__))


def _load_pkg_events():
    spec = importlib.util.spec_from_file_location("pkg_events", os.path.join(HERE, "lib", "pkg_events.py"))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


pkg_events = _load_pkg_events()


def _load_pkg_vendor():
    spec = importlib.util.spec_from_file_location("pkg_vendor", os.path.join(HERE, "lib", "pkg_vendor.py"))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


pkg_vendor = _load_pkg_vendor()


def _load_pkg_perms():
    spec = importlib.util.spec_from_file_location("pkg_perms", os.path.join(HERE, "lib", "pkg_perms.py"))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


pkg_perms = _load_pkg_perms()


def _load_pkg_roles():
    spec = importlib.util.spec_from_file_location("pkg_roles", os.path.join(HERE, "lib", "pkg_roles.py"))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


pkg_roles = _load_pkg_roles()


def _load_pkg_blocks():
    spec = importlib.util.spec_from_file_location("pkg_blocks", os.path.join(HERE, "lib", "pkg_blocks.py"))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


pkg_blocks = _load_pkg_blocks()


def _load_pkg_app():
    spec = importlib.util.spec_from_file_location("pkg_app", os.path.join(HERE, "lib", "pkg_app.py"))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


pkg_app = _load_pkg_app()


def _load_pkg_protocol():
    spec = importlib.util.spec_from_file_location("pkg_protocol", os.path.join(HERE, "lib", "pkg_protocol.py"))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


pkg_protocol = _load_pkg_protocol()


def _load_pkg_binary():
    spec = importlib.util.spec_from_file_location("pkg_binary", os.path.join(HERE, "lib", "pkg_binary.py"))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


pkg_binary = _load_pkg_binary()


def _load_pkg_blueprint():
    spec = importlib.util.spec_from_file_location("pkg_blueprint", os.path.join(HERE, "lib", "pkg_blueprint.py"))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


pkg_blueprint = _load_pkg_blueprint()


def _load_pkg_integrations():
    spec = importlib.util.spec_from_file_location("pkg_integrations", os.path.join(HERE, "lib", "pkg_integrations.py"))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


pkg_integrations = _load_pkg_integrations()


def _load_pkg_slots():
    spec = importlib.util.spec_from_file_location("pkg_slots", os.path.join(HERE, "lib", "pkg_slots.py"))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


pkg_slots = _load_pkg_slots()


def _load_pkg_operations():
    spec = importlib.util.spec_from_file_location("pkg_operations", os.path.join(HERE, "lib", "pkg_operations.py"))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


pkg_operations = _load_pkg_operations()


def capability_toml(folder):
    """The parsed capability.toml beside a package.toml (an extension's [[web.*]] live there), {} when absent or invalid."""
    try:
        with open(os.path.join(folder, "capability.toml"), "rb") as f:
            return tomllib.load(f)
    except (OSError, tomllib.TOMLDecodeError):
        return {}
KINDS = ("recipe", "extension", "capability", "blueprint")
CAP_TYPES = ("feature", "provider")
CAP_LISTS = ("requires", "provides", "needs", "variants", "implied_by")
NIX_FILE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]*\.nix$")
AUDIENCES = ("generic", "personal")
NEEDS = ("docker", "share", "tailscale")
USES = ("gpu",)
INPUTS = ("none", "form", "terminal")
RUNS = ("lxc", "docker", "vm")
ASK_TYPES = re.compile(r"^(text|secret|choice)$")
NAME = re.compile(r"^[a-z][a-z0-9-]{0,40}$")
SEMVER = re.compile(r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$")
REQUIRES = re.compile(r"^>=\s*([1-9]\d*)$")


def root():
    """The tree with config/ (the default repositories, the trusted keys) and, in a checkout that still has them, packages/ and capabilities/.
    The scripts run from a copy in the Nix store that has no config/: the checkout in /etc/nixos (HS_NIXOS_DIR in tests) is the source then."""
    env = os.environ.get("HS_PACKAGES_ROOT")
    if env and os.path.isdir(env):
        return env
    for r in (os.path.dirname(HERE), os.environ.get("HS_NIXOS_DIR", "/etc/nixos")):
        if os.path.isfile(os.path.join(r, "config", "package-repos.toml")):
            return r
    return os.path.dirname(HERE)


def api_level():
    with open(os.path.join(HERE, "lib", "api-level"), encoding="utf-8") as f:
        return int(f.read().split()[0])


def core_range(m):
    """(low, high) of a manifest or index entry: `requires_core = ">=low"` and the optional `requires_core_max = high` (an API level, inclusive;
    None = no upper bound). None when either is malformed. The upper bound is its own key: a released core refuses a whole signed index whose
    requires_core is not exactly ">=N", and ignores a key it does not know."""
    rq = REQUIRES.match(str(m.get("requires_core", "")))
    if not rq:
        return None
    low, high = int(rq.group(1)), m.get("requires_core_max")
    if high is None:
        return low, None
    if isinstance(high, bool) or not isinstance(high, int) or high < low:
        return None
    return low, high


def core_misfit(name, m, level=None):
    """None when the API level of this core (or `level`) is in the range of `m`, else (code, text) of scripts/lib/error-codes.tsv."""
    level = api_level() if level is None else level
    rg = core_range(m)
    if rg is None:
        return ("pkg.core-range", '%s: requires_core must look like ">=1" and requires_core_max, when given, be a whole number from that level' % name)
    if rg[0] > level:
        return ("pkg.core-too-old", "%s needs a newer core: it works from core API level %d, this server has %d (hs update first)" % (name, rg[0], level))
    if rg[1] is not None and rg[1] < level:
        return ("pkg.core-too-new", "%s does not support this core yet: it works up to core API level %d, this server has %d (wait for a release of the package that does)" % (name, rg[1], level))
    return None


def nix_api_level():
    """The Nix interface level of this core (capabilities/nix-api-level): what a capability module may rely on from `hs.*`. Goes up only
    when a name a module may use is removed or changes meaning (docs/PLAN-capabilities-repo.md, Q3)."""
    for r in (root(), os.path.dirname(HERE)):
        try:
            with open(os.path.join(r, "capabilities", "nix-api-level"), encoding="utf-8") as f:
                return int(f.read().split()[0])
        except (OSError, ValueError, IndexError):
            continue
    return 1


def waits_for(entry):
    """"" when this core meets what a release needs, else the words for it ("core API level 3", "Nix API level 2"): the release waits for a newer core."""
    rq = REQUIRES.match(str(entry.get("requires_core", "")))
    if rq and int(rq.group(1)) > api_level():
        return "core API level %s" % rq.group(1)
    rg = core_range(entry)
    if rg and rg[1] is not None and rg[1] < api_level():
        return "a release for core API level %d (it works up to %d)" % (api_level(), rg[1])
    v = entry.get("requires_nix_api")
    if isinstance(v, int) and not isinstance(v, bool) and v > nix_api_level():
        return "Nix API level %d" % v
    return ""


def core_check():
    """[(name, text)]: installed vendored packages (a Nix module) whose needs the core in this checkout does not meet, for `hs update` after the
    pull and before the rebuild (docs/PLAN-capabilities-repo.md, Q6)."""
    out = []
    for n in sorted(installed()):
        try:
            with open(os.path.join(state_dir(), "current", n, "package.toml"), "rb") as f:
                m = tomllib.load(f)
        except (OSError, tomllib.TOMLDecodeError):
            continue
        if m.get("kind") != "capability" or not m.get("module"):
            continue
        w = waits_for(dict(m, requires_core_max=None))    # an upper bound never stops an update: core_beyond() reports it
        if w:
            out.append((n, "needs %s, this core has core API level %d and Nix API level %d" % (w, api_level(), nix_api_level())))
    return out


def core_beyond():
    """[(name, max)]: installed packages whose `requires_core_max` is below the API level of the core in this checkout. `hs update` names
    them after the pull; they stay installed and on (nothing is removed or switched off), and no update of theirs is offered until a release
    whose range takes this core (docs/PLAN-packages.md, "The core API")."""
    out = []
    for n in sorted(installed()):
        try:
            with open(os.path.join(state_dir(), "current", n, "package.toml"), "rb") as f:
                m = tomllib.load(f)
        except (OSError, tomllib.TOMLDecodeError):
            continue
        rg = core_range(m)
        if rg and rg[1] is not None and rg[1] < api_level():
            out.append((n, rg[1]))
    return out


def semver_key(v):
    return tuple(int(x) for x in v.split("."))


def state_dir():
    return os.path.join(os.environ.get("HS_STATE_DIR", "/var/lib/hs"), "packages")


def manifests(identity=False):
    """[(path, dict)] of every package.toml: recipes under packages/, extensions under capabilities/, then the packages installed from repositories. identity=True (what grants, integrations and perms use) drops a package whose name is not its folder name and a duplicate name."""
    r, out, seen = root(), [], set()
    for d in (os.path.join(r, "packages"), os.path.join(r, "capabilities"), os.path.join(state_dir(), "current")):
        if not os.path.isdir(d):
            continue
        for n in sorted(os.listdir(d)):
            p = os.path.join(d, n, "package.toml")
            if os.path.isfile(p):
                with open(p, "rb") as f:
                    m = tomllib.load(f)
                # the name is the identity of a package (integrations, permissions, key files are looked up by it): it must be the folder name and
                # unique, the first one wins (the core's own come first), so a package cannot take over the name of another
                if identity and (m.get("name") != n or n in seen):
                    print("pkg.py: %s is ignored: %s" % (p, "its name is not its folder name" if m.get("name") != n else "another package has the name %s" % n), file=sys.stderr)
                    continue
                seen.add(n)
                out.append((p, m))
    return out


def installed_file():
    return os.path.join(state_dir(), "installed.toml")


def installed():
    try:
        with open(installed_file(), "rb") as f:
            return tomllib.load(f).get("package", {})
    except (OSError, tomllib.TOMLDecodeError):
        return {}


def save_installed(data):
    f = installed_file()
    os.makedirs(os.path.dirname(f), exist_ok=True)
    with open(f + ".new", "w", encoding="utf-8") as o:
        for n in sorted(data):
            o.write(f"[package.{n}]\n")
            for k in ("version", "applied", "repo", "commit", "tag"):
                if k in data[n]:
                    o.write(f"{k} = {q(str(data[n][k]))}\n")
            o.write("\n")
    os.replace(f + ".new", f)


def header(path):
    """The comment header of a recipe script: dict of key -> value, asks as a list."""
    h, asks = {}, []
    with open(path, encoding="utf-8") as f:
        for line in f:
            m = re.match(r"^# ([a-z.]+): ?(.*)$", line.rstrip("\n"))
            if not m:
                continue
            k, v = m.groups()
            if k == "ask":
                asks.append(v)
            else:
                h.setdefault(k, v)
    h["asks"] = asks
    return h


def q(s):
    return json.dumps(s, ensure_ascii=False)


def convert(script):
    """package.toml text for a recipe script with header lines."""
    h = header(script)
    name = os.path.basename(script)[:-3]
    title = (h.get("recipe") or name).split(": ", 1)[-1] if h.get("recipe") else name
    title_de = (h.get("recipe.de") or h.get("recipe") or name).split(": ", 1)[-1]
    needs = [w for w in h.get("needs", "-").split() if w != "-"]
    uses = [w for w in h.get("uses", "-").split() if w != "-"]
    runs = h.get("runs", "lxc").split() or ["lxc"]
    lines = [
        "# Manifest of a package (docs/PLAN-packages.md). Until the packages move out of this repository the header lines of the",
        "# script still say the same (tests/pkg.sh keeps both in step).",
        f"name = {q(name)}",
        'version = "1.0.0"',
        'kind = "recipe"',
        f"title = {q(title)}",
        f"title_de = {q(title_de)}",
        "requires_core = \">=1\"",
        f"audience = {q(h.get('kind', 'generic'))}",
        f"needs = {json.dumps(needs)}",
        f"uses = {json.dumps(uses)}",
        f"runs = {json.dumps(runs)}",
        f"input = {q(h.get('input', 'none'))}",
        f"script = {q('run.sh')}",
    ]
    for a in h["asks"]:
        f = a.split("|")
        f += [""] * (8 - len(f))
        key, label, typ, default, pattern, when = f[0], f[1], f[2], f[3], f[4], f[5]
        kind, _, choices = typ.partition(":")
        lines += ["", "[[ask]]", f"key = {q(key)}", f"label = {q(label)}", f"type = {q(kind)}"]
        if choices:
            lines.append(f"choices = {json.dumps(choices.split(','))}")
        if default:
            lines.append(f"default = {q(default)}")
        if pattern:
            lines.append(f"pattern = {q(pattern)}")
        if when:
            lines.append(f"when = {q(when)}")
    return "\n".join(lines) + "\n"


def capability_problems(m, path=None):
    """[text] for the capability fields of a package.toml with kind = "capability" (docs/PLAN-capabilities-repo.md, Q1).
    `path` = the file: the files `module` and `options` name must exist beside it then."""
    out = []
    bad = out.append
    folder = os.path.dirname(path) if path else None
    if m.get("type") not in CAP_TYPES:
        bad("type is not feature or provider")
    for k in CAP_LISTS:
        v = m.get(k, [])
        if not isinstance(v, list) or not all(isinstance(x, str) and NAME.match(x) for x in v):
            bad(f"{k} is not a list of capability names")
    if folder and os.path.isfile(os.path.join(folder, "capability.toml")):
        bad("a capability package has no capability.toml (package.toml holds its fields)")
    mod = m.get("module")
    if mod is not None:
        if not isinstance(mod, str) or not NIX_FILE.match(mod):
            bad("module must be the name of a .nix file in the package folder")
        elif folder and not os.path.isfile(os.path.join(folder, mod)):
            bad(f"module {mod} not found in the package")
    nix = m.get("requires_nix_api")
    if mod is not None and nix is None:
        bad("requires_nix_api is required when module is set")
    if nix is not None and (isinstance(nix, bool) or not isinstance(nix, int) or nix < 1):
        bad("requires_nix_api must be a whole number from 1")
    if nix is not None and mod is None:
        bad("requires_nix_api without module")
    if isinstance(nix, int) and not isinstance(nix, bool) and nix > nix_api_level():
        bad(f"requires_nix_api {nix} is above the Nix API level {nix_api_level()}")
    opt = m.get("options")
    if opt is not None:
        if not isinstance(opt, str) or not re.match(r"^[A-Za-z0-9][A-Za-z0-9._-]*\.toml$", opt):
            bad("options must be the name of a .toml file in the package folder")
        elif folder:
            of = os.path.join(folder, opt)
            try:
                with open(of, "rb") as f:
                    items = tomllib.load(f).get("item", [])
            except OSError:
                bad(f"options {opt} not found in the package")
                items = []
            except tomllib.TOMLDecodeError as e:
                bad(f"options {opt} is not valid TOML: {e}")
                items = []
            for it in items:
                if not isinstance(it, dict) or it.get("capability") != m.get("name"):
                    bad(f"options {opt}: every [[item]] needs capability = \"{m.get('name')}\"")
                    break
    return out


def manifest_problems(m, path=None, seen=None, core=False, warnings=None):
    """[text] for one package.toml dict. `path` = its file: the checks that need the folder (name = folder, the script and its header, the
    capability.toml of an extension) run only then; None = a draft that is not on disk yet (hs pkg check-draft, the web package builder, ADR 0018)."""
    out = []
    r = root()
    level = api_level()
    n = m.get("name", "?")
    bad = out.append
    if not NAME.match(str(n)):
        bad("name is not a lowercase word")
    if path:
        folder = os.path.basename(os.path.dirname(path))
        if n != folder:
            bad(f"name differs from the folder ({folder})")
        if seen is not None:
            if n in seen:
                bad(f"name also used in {seen[n]}")
            seen[n] = path
    if not SEMVER.match(str(m.get("version", ""))):
        bad("version is not semver (1.2.3)")
    if m.get("kind") not in KINDS:
        bad("kind is not recipe, extension, capability or blueprint")
    if not m.get("title"):
        bad("title missing")
    rq = REQUIRES.match(str(m.get("requires_core", "")))
    if not rq:
        bad('requires_core must look like ">=1"')
    elif int(rq.group(1)) > level:
        bad(f"requires_core {rq.group(1)} is above the API level {level}")
    hi = m.get("requires_core_max")
    if hi is not None and (isinstance(hi, bool) or not isinstance(hi, int)):
        bad("requires_core_max must be a whole number (the highest API level the package works with)")
    elif hi is not None and rq and hi < int(rq.group(1)):
        bad(f"requires_core_max {hi} is below requires_core {rq.group(1)}")
    if m.get("audience", "generic") not in AUDIENCES:
        bad("audience is not generic or personal")
    if m.get("kind") == "recipe":
        for w in m.get("needs", []):
            if w not in NEEDS:
                bad(f"unknown need {w}")
        for w in m.get("uses", []):
            if w not in USES:
                bad(f"unknown use {w}")
        for w in m.get("runs", ["lxc"]):
            if w not in RUNS:
                bad(f"unknown runtime {w} in runs")
        if m.get("input", "none") not in INPUTS:
            bad("input is not none, form or terminal")
        s = m.get("script", "")
        if path:
            sp = os.path.join(r, s) if s.startswith("scripts/") else os.path.join(os.path.dirname(path), s)
            if not s or ".." in s or s.startswith("/") or not os.path.isfile(sp):
                bad(f"script {s!r} not found (scripts/... of the core, or a file in the package)")
            else:
                h = header(sp)
                if h.get("kind", "generic") != m.get("audience", "generic"):
                    bad("audience differs from the script's '# kind:' header")
                if sorted(w for w in h.get("needs", "-").split() if w != "-") != sorted(m.get("needs", [])):
                    bad("needs differ from the script's '# needs:' header")
                if sorted(w for w in h.get("uses", "-").split() if w != "-") != sorted(m.get("uses", [])):
                    bad("uses differ from the script's '# uses:' header")
                if sorted(h.get("runs", "lxc").split()) != sorted(m.get("runs", ["lxc"])):
                    bad("runs differ from the script's '# runs:' header")
                if h.get("input", "none") != m.get("input", "none"):
                    bad("input differs from the script's '# input:' header")
                keys = [a.split("|")[0] for a in h["asks"]]
                if keys != [a.get("key") for a in m.get("ask", [])]:
                    bad("questions differ from the script's '# ask:' headers")
        elif not s or ".." in s or s.startswith("/"):
            bad(f"script {s!r} must be a file name in the package or scripts/... of the core")
        if m.get("input", "none") == "form" and not m.get("ask"):
            bad("a form recipe declares questions")
        for a in m.get("ask", []):
            if not ASK_TYPES.match(str(a.get("type", ""))):
                bad(f"question {a.get('key')}: type is not text, secret or choice")
            if a.get("type") == "choice" and not a.get("choices"):
                bad(f"question {a.get('key')}: a choice needs choices")
            if not a.get("label"):
                bad(f"question {a.get('key')}: label missing")
    elif m.get("kind") == "capability":
        for t in capability_problems(m, path):
            bad(t)
    elif m.get("kind") == "blueprint":
        for t in pkg_blueprint.manifest_problems(m):
            bad(t)
    elif path and not os.path.isfile(os.path.join(os.path.dirname(path), "capability.toml")):
        bad("an extension needs its capability.toml beside package.toml")
    for t in pkg_events.manifest_problems(n, m.get("events", [])):
        bad(t)
    # the document with the [web] tables: package.toml itself for a capability package, else the capability.toml of an extension
    cap = capability_toml(os.path.dirname(path)) if path else None
    web = m if m.get("kind") == "capability" else cap
    for t in pkg_perms.manifest_problems(n, m, web):
        bad("permissions: " + t)
    for t in pkg_perms.secret_problems(m):
        bad(t)
    for t in pkg_roles.manifest_problems(web):
        bad(t)
    for t in pkg_blocks.manifest_problems(web, [s[0] for s in pkg_perms.secrets_of(m)], n):
        bad(t)
    out += pkg_slots.manifest_problems(n, pkg_slots.doc_of(cap, m))
    out += pkg_protocol.manifest_problems(m, os.path.dirname(path) if path else None)
    out += pkg_binary.manifest_problems(m, os.path.dirname(path) if path else None)
    out += pkg_integrations.manifest_problems(m)
    out += pkg_operations.manifest_problems(m, os.path.dirname(path) if path else None)
    errs, warns = pkg_app.check(m, os.path.dirname(path) if path else None, core)
    out += errs
    if warnings is not None:
        warnings += warns
    return out


def problems(warnings=None):
    """[(package, text)] for every manifest; `warnings` (a list) collects (package, text) for what is only advised (hs pkg validate --warn)."""
    out, seen = [], {}
    for path, m in manifests():
        w = [] if warnings is not None else None
        out += [(m.get("name", "?"), t) for t in manifest_problems(m, path, seen, warnings=w)]
        if warnings is not None:
            warnings += [(m.get("name", "?"), t) for t in w]
    return out


def draft_findings(text):
    """[(level, where, text)] for a package.toml draft given as text: what `hs sys pkg plan check-draft` prints as `finding` lines.
    The same checks as `hs pkg validate` (manifest_problems); only what needs files on disk waits until the package is built."""
    try:
        m = tomllib.loads(text)
    except tomllib.TOMLDecodeError as e:
        return [("error", "-", f"not valid TOML: {e}")]
    out = []
    for t in manifest_problems(m):
        key = t.split(" ", 1)[0].rstrip(":")
        out.append(("error", key if key in ("name", "version", "kind", "title", "requires_core", "requires_core_max", "audience", "script", "permissions", "icon", "category", "description", "description_de", "upstream", "app_version", "screenshots") else "-", t))
    if not out:
        out.append(("warn", "-", "Checked without files: the script and its header lines, and capability.toml, are checked when the package is built (hs pkg validate)."))
    return out


def vendor_verify(enabled, nixos=None):
    """[(name, problem, command)] for the capabilities that are switched on, before `hs rebuild` builds (docs/PLAN-capabilities-repo.md, Q3 rule 5):
    every name is a folder of the core, an installed package or a package folder; a package with a module is vendored and its lock entry says what
    installed.toml says. Nothing is built when this finds something."""
    nixos = nixos or os.environ.get("HS_NIXOS_DIR", "/etc/nixos")
    inst = installed()
    known = {m.get("name") for _, m in manifests()}
    lock = pkg_vendor.read_lock(nixos)
    bad = {}
    for n, t in pkg_vendor.problems(nixos):
        bad.setdefault(n, t)
    out = []
    for n in sorted(set(enabled)):
        if any(os.path.isdir(os.path.join(r, "capabilities", n)) for r in (root(), nixos)):
            continue
        if n in inst:
            try:
                with open(os.path.join(state_dir(), "current", n, "package.toml"), "rb") as f:
                    m = tomllib.load(f)
            except (OSError, tomllib.TOMLDecodeError):
                m = {}
            if m.get("kind") != "capability" or not m.get("module"):
                continue
            fix = "hs pkg install " + n
            e = lock.get(n)
            if e is None:
                out.append((n, "has a Nix module but is not vendored", fix))
            elif n in bad:
                out.append((n, "vendor/ differs from the lock: " + bad[n], fix))
            elif e.get("version") != inst[n].get("version") or (inst[n].get("commit") and e.get("commit") not in (None, inst[n].get("commit"))):
                out.append((n, "vendor/ holds another release than the installed one", fix))
        elif n not in known:
            out.append((n, "is neither a part of the core nor an installed package", "hs ext disable " + n))
    return out


def _git_show(folder, rev, path):
    r = subprocess.run(["git", "-C", folder, "show", f"{rev}:{path}"], capture_output=True)
    return tomllib.loads(r.stdout.decode("utf-8", "replace")) if r.returncode == 0 else None


def _ver(v):
    return tuple(int(x) for x in str(v).split(".")) if SEMVER.match(str(v)) else None


def _code_lines(text):
    """The lines of a text without blank lines and whole-line comments (first non-space character is #); a trailing comment stays."""
    return [ln for ln in text.splitlines() if ln.strip() and not ln.lstrip().startswith("#")]


def _file_changed(folder, since, path):
    """True when a changed file matters for a release: *.md never; any other file when its lines differ after dropping blank and whole-line comment lines
    (package.toml: when the parsed content differs); added, deleted, binary or undecodable files count as changed."""
    if path.endswith(".md"):
        return False
    r = subprocess.run(["git", "-C", folder, "show", f"{since}:./{path}"], capture_output=True)
    try:
        with open(os.path.join(folder, path), "rb") as f:
            new = f.read()
    except OSError:
        return True
    if r.returncode != 0:
        return True
    try:
        old_t, new_t = r.stdout.decode("utf-8"), new.decode("utf-8")
        if "\x00" in old_t or "\x00" in new_t:
            return True
        if os.path.basename(path) == "package.toml":
            try:
                return tomllib.loads(old_t) != tomllib.loads(new_t)
            except tomllib.TOMLDecodeError:
                pass
        return _code_lines(old_t) != _code_lines(new_t)
    except UnicodeDecodeError:
        return True


def repo_unbumped(folder, since):
    """Packages whose folder changed since the tag `since` while the version did not rise in package.toml AND index.toml (CI of the package repositories, release PRs).
    A package that is new since the tag, or gone, is not listed; neither is a change outside the package folders.
    Only a real change counts: *.md files and blank or whole-line comment (#) lines are ignored (see _file_changed); a trailing comment after a value is a change."""
    old_idx = _git_show(folder, since, "index.toml")
    if old_idx is None:
        raise ValueError(f"no index.toml at {since}")
    old_idx = old_idx.get("package", {})
    try:
        with open(os.path.join(folder, "index.toml"), "rb") as f:
            idx = tomllib.load(f).get("package", {})
    except (OSError, tomllib.TOMLDecodeError) as e:
        raise ValueError(f"index.toml: {e}")
    out = []
    for name, e in sorted(idx.items()):
        old = old_idx.get(name)
        if old is None:
            continue
        path, oldpath = str(e.get("path", "")), str(old.get("path", ""))
        d = subprocess.run(["git", "-C", folder, "diff", "--name-only", "--no-renames", "--relative", since, "--", path, oldpath], capture_output=True, text=True)
        if d.returncode != 0:
            raise ValueError(f"git diff against {since} failed")
        if not any(_file_changed(folder, since, f) for f in d.stdout.splitlines() if f.strip()):
            continue
        try:
            with open(os.path.join(folder, path, "package.toml"), "rb") as f:
                now_pkg = tomllib.load(f).get("version")
        except (OSError, tomllib.TOMLDecodeError):
            now_pkg = None
        old_pkg = (_git_show(folder, since, f"{oldpath}/package.toml") or {}).get("version")
        rose_pkg = _ver(now_pkg) is not None and _ver(old_pkg) is not None and _ver(now_pkg) > _ver(old_pkg)
        rose_idx = _ver(e.get("version")) is not None and _ver(old.get("version")) is not None and _ver(e.get("version")) > _ver(old.get("version"))
        if not (rose_pkg and rose_idx):
            out.append(f"{name}: changed since {since}, version {old_pkg} -> package.toml {now_pkg}, index.toml {old.get('version')} -> {e.get('version')}")
    return out


FOLDER_KINDS = {"recipes": "recipe", "extensions": "extension", "capabilities": "capability", "blueprints": "blueprint"}


def repo_check(folder, warnings=None, release=False):
    """Problems of a package REPOSITORY checkout: index.toml against the package folders (what CI of a repository runs)."""
    out = []
    try:
        with open(os.path.join(folder, "index.toml"), "rb") as f:
            idx = tomllib.load(f).get("package", {})
    except (OSError, tomllib.TOMLDecodeError) as e:
        return [f"index.toml: {e}"]
    level = api_level()
    warnings = [] if warnings is None else warnings
    listed = set()
    for name, e in sorted(idx.items()):
        listed.add(os.path.normpath(e.get("path", "")))
        path = str(e.get("path", ""))
        if not re.match(r"^[A-Za-z0-9._/-]+$", path) or ".." in path.split("/"):
            out.append(f"{name}: path {path!r} is not allowed")
            continue
        mf = os.path.join(folder, path, "package.toml")
        try:
            with open(mf, "rb") as f:
                m = tomllib.load(f)
        except (OSError, tomllib.TOMLDecodeError):
            out.append(f"{name}: {path}/package.toml is missing or invalid")
            continue
        if m.get("name") != name:
            out.append(f"{name}: package.toml says name {m.get('name')!r}")
        if m.get("version") != e.get("version"):
            out.append(f"{name}: index version {e.get('version')} differs from package.toml {m.get('version')}")
        if m.get("kind") != e.get("kind"):
            out.append(f"{name}: kind differs between index and package.toml")
        if m.get("requires_core") != e.get("requires_core"):
            out.append(f"{name}: requires_core differs between index and package.toml")
        if m.get("requires_core_max") != e.get("requires_core_max"):
            out.append(f"{name}: requires_core_max differs between index and package.toml")
        rq = REQUIRES.match(str(e.get("requires_core", "")))
        if not rq or int(rq.group(1)) > level:
            out.append(f"{name}: requires_core {e.get('requires_core')!r} is not usable at API level {level}")
        elif core_range(e) is None:
            out.append(f"{name}: requires_core_max {e.get('requires_core_max')!r} is not a whole number from requires_core")
        if not SEMVER.match(str(e.get("version", ""))):
            out.append(f"{name}: version is not semver")
        out += [f"{name}: {t}" for t in pkg_events.manifest_problems(name, m.get("events", []))]
        if pkg_perms.undeclared(m) and m.get("kind") != "blueprint":     # a blueprint installs nothing itself and may not carry the key
            out.append(f"{name}: {pkg_perms.missing_text(name)}")
        out += [f"{name}: permissions: {t}" for t in pkg_perms.manifest_problems(name, m, capability_toml(os.path.join(folder, path)))]
        out += [f"{name}: {t}" for t in pkg_protocol.manifest_problems(m, os.path.join(folder, path))]
        out += [f"{name}: {t}" for t in pkg_binary.manifest_problems(m, os.path.join(folder, path), release)]
        if release:
            out += ["%s: %s: %s" % (name, *c) for c in pkg_binary.sdk_pin_problems(os.path.join(folder, path))]
        out += [f"{name}: {t}" for t in pkg_slots.manifest_problems(name, pkg_slots.doc_of(capability_toml(os.path.join(folder, path)), m))]
        out += [f"{name}: {t}" for t in pkg_operations.manifest_problems(m, os.path.join(folder, path))]
        if m.get("kind") == "blueprint":
            out += [f"{name}: {t}" for t in pkg_blueprint.manifest_problems(m)]
        errs, warns = pkg_app.check(m, os.path.join(folder, path), e.get("core") is True)
        out += [f"{name}: {t}" for t in errs]
        warnings += [f"{name}: {t}" for t in warns]
        for k in ("icon", "category", "app_version"):
            if m.get(k) != e.get(k):
                out.append(f"{name}: {k} differs between index and package.toml")
    for sub, kind in FOLDER_KINDS.items():
        d = os.path.join(folder, sub)
        if os.path.isdir(d):
            for n in sorted(os.listdir(d)):
                mf = os.path.join(d, n, "package.toml")
                if not os.path.isfile(mf):
                    continue
                if os.path.normpath(f"{sub}/{n}") not in listed:
                    out.append(f"{sub}/{n}: has a package.toml but is not in index.toml")
                try:
                    with open(mf, "rb") as f:
                        k = tomllib.load(f).get("kind")
                except (OSError, tomllib.TOMLDecodeError):
                    continue   # reported above when it is listed
                if k != kind:
                    out.append(f"{sub}/{n}: kind {k} does not belong in {sub}/")
    out += licence_problems(folder, warnings)
    return out


def licence_problems(folder, warnings):
    """One repository for several kinds (hobnix/official): AGPL-3.0 at the root, MIT only in recipes/. Only a repository that publishes an index
    (`publish = "index"` in index.toml) is held to it; a licence file that is absent is a warning, one that says the wrong thing is an error."""
    try:
        with open(os.path.join(folder, "index.toml"), "rb") as f:
            idx = tomllib.load(f)
    except (OSError, tomllib.TOMLDecodeError):
        return []
    if idx.get("publish") != "index":
        return []
    if idx.get("licences") == "per-package":
        return per_package_licence_problems(folder, idx, warnings)
    out = []
    for rel, word, name in (("LICENSE", "GNU AFFERO GENERAL PUBLIC LICENSE", "AGPL-3.0"), ("recipes/LICENSE", "MIT License", "MIT")):
        if rel.startswith("recipes/") and not os.path.isdir(os.path.join(folder, "recipes")):
            continue
        try:
            with open(os.path.join(folder, rel), encoding="utf-8", errors="replace") as f:
                text = f.read()
        except OSError:
            warnings.append(f"{rel}: is missing (expected {name})")
            continue
        if word.lower() not in text.lower():
            out.append(f"{rel}: is not the {name} licence")
    return out


def per_package_licence_problems(folder, idx, warnings):
    """A repository of other people's packages (hobnix/community, `licences = "per-package"`): no licence of its own is imposed; each package
    folder needs a LICENSE, LICENSE.md or COPYING file (error when none and no [meta] license; a warning when only the meta field names it)."""
    out = []
    for name, e in sorted(idx.get("package", {}).items()):
        path = os.path.join(folder, str(e.get("path", "")))
        if any(os.path.isfile(os.path.join(path, n)) for n in ("LICENSE", "LICENSE.md", "COPYING")):
            continue
        try:
            with open(os.path.join(path, "package.toml"), "rb") as f:
                meta = tomllib.load(f).get("meta", {})
        except (OSError, tomllib.TOMLDecodeError):
            continue    # reported by the package check
        if isinstance(meta, dict) and meta.get("license"):
            warnings.append(f"{name}: has no licence file, only [meta] license")
        else:
            out.append(f"{name}: has neither a LICENSE file nor [meta] license")
    return out


def rows(all_=False, kind=None):
    inst = installed()
    out = []
    for _, m in manifests():
        if kind and m.get("kind") != kind:
            continue
        if m.get("audience", "generic") == "personal" and not all_:
            continue
        have = inst.get(m["name"], {}).get("version", "-")
        out.append(dict(name=m["name"], kind=m["kind"], version=m["version"], installed=have,
                        audience=m.get("audience", "generic"), title=m.get("title", "")))
    return out


def main(argv):
    sys.stdout.reconfigure(encoding="utf-8")   # the German titles; a Windows checkout would write its code page
    if not argv:
        print(__doc__)
        return 1
    cmd, rest = argv[0], argv[1:]
    if cmd == "api":
        print(api_level())
    elif cmd in ("vendor", "unvendor", "vendor-check"):
        # vendor --from <package folder> --to <checkout> [--repo R --tag T --commit C --tree X] | unvendor <name> --to <checkout> | vendor-check --to <checkout>
        return pkg_vendor.main([{"vendor-check": "check"}.get(cmd, cmd)] + rest)
    elif cmd == "vendor-verify":     # names of the enabled capabilities as arguments: name TAB problem TAB command per finding, exit 1 when any
        found = vendor_verify(rest)
        for f in found:
            print("	".join(f))
        # a name that is nowhere (games and posters now live in hobnix/extensions) is only named: the evaluation ignores it, so it must not stop an update
        return 1 if any(not f[1].startswith("is neither") for f in found) else 0
    elif cmd == "core-check":      # name TAB text per installed vendored package this core does not suit, exit 1 when any
        found = core_check()
        for n, t in found:
            print("%s	%s" % (n, t))
        return 1 if found else 0
    elif cmd == "core-beyond":     # name TAB requires_core_max per installed package whose range ends below this core; always exit 0 (a report, not a stop)
        for n, hi in core_beyond():
            print("%s\t%d" % (n, hi))
    elif cmd == "nix-api":
        print(nix_api_level())
    elif cmd == "list":
        kind = rest[rest.index("--kind") + 1] if "--kind" in rest else None
        data = rows("--all" in rest, kind)
        if "--json" in rest:
            print(json.dumps(data))
        else:
            for r in data:
                print("\t".join([r["name"], r["kind"], r["version"], r["installed"], r["audience"], r["title"]]))
    elif cmd == "integrations":   # integrations [--only <name>] [--services <dir>] [--unresolved <file>] <available package names...>: package, integration, source, api_url, key_file, extras, key_header
        only = rest[rest.index("--only") + 1] if "--only" in rest else None
        sdir = rest[rest.index("--services") + 1] if "--services" in rest else None
        ufile = rest[rest.index("--unresolved") + 1] if "--unresolved" in rest else None
        skip = ("--only", "--services", "--unresolved")
        names = [w for i, w in enumerate(rest) if w not in skip and (i == 0 or rest[i - 1] not in skip)]
        miss = []
        for r in pkg_integrations.rows(manifests(True), set(names), only, sdir, miss):
            print("\t".join(r))
        if ufile and miss:
            with open(ufile, "w") as fh:
                fh.write("\n".join(miss) + "\n")
    elif cmd == "integration-key":   # integration-key <integration> <caller> <provider|-> <available names...>: the key file path, or code<TAB>reason (exit 1)
        path, why = pkg_integrations.grant(manifests(True), set(rest[3:]), rest[0], rest[1], None if rest[2] == "-" else rest[2])
        print(path or "\t".join(why))
        return 0 if path else 1
    elif cmd == "integration-grant":   # integration-grant <integration> <caller> <available names...>: key file TAB providing package, or code<TAB>reason (exit 1)
        path, prov, why = pkg_integrations.grant_full(manifests(True), set(rest[2:]), rest[0], rest[1])
        print(path + "\t" + prov if path else "\t".join(why))
        return 0 if path else 1
    elif cmd == "integration-grants":   # integration-grants <integration> <caller> <available names...>: one "key file TAB providing package" line per keyed provider
        ok, bad, why = pkg_integrations.grant_all(manifests(True), set(rest[2:]), rest[0], rest[1])
        for p, prov in ok:
            print(p + "\t" + prov)
        for prov, reason in bad:    # a provider that failed the key file check: on stderr, the others still go
            print(f"integration.denied\t{prov}: {reason}", file=sys.stderr)    # code TAB reason, like the other refusals
        if why:
            print("\t".join(why))
        return 1 if why else 0
    elif cmd == "updates":
        seen = set()
        inst_now = installed()
        for r in rows(True):
            if "repo" in inst_now.get(r["name"], {}):
                continue       # installed from a repository: compared with its newest release below
            if "--waits" not in rest and r["installed"] != "-" and semver_key(r["version"]) > semver_key(r["installed"]):
                print("\t".join([r["name"], r["installed"], r["version"]]))
                seen.add(r["name"])
        # packages from a repository: the newest verified release in the cached clones (hs pkg fetch refreshes them)
        spec = importlib.util.spec_from_file_location("pkg_repo", os.path.join(HERE, "pkg_repo.py"))
        mod = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(mod)
        cat = mod.Repos(MAIN).catalog()
        for n, have in installed().items():
            if "repo" not in have or n in seen:
                continue
            for r_name, e, _, _ in cat.get(n, []):
                if r_name == have["repo"] and not e.get("yanked") and semver_key(e["version"]) > semver_key(have["version"]):
                    w = waits_for(e)
                    if "--waits" in rest:     # newer releases this core cannot take yet: name, available, what they wait for
                        if w:
                            print("\t".join([n, e["version"], w]))
                    elif not w:
                        print("\t".join([n, have["version"], e["version"]]))
    elif cmd == "capabilities":
        # the capability packages the repositories offer (hs sys pkg capabilities): name, repo, available version, installed version (- = none),
        # state (new|current|update), requires (comma list, - = none), type (feature|provider, - = not given), title. requires and type come from
        # package.toml at the verified tag of the cached clone (hs pkg fetch refreshes it); a package.toml that cannot be read gives - for both.
        spec = importlib.util.spec_from_file_location("pkg_repo", os.path.join(HERE, "pkg_repo.py"))
        mod = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(mod)
        R = mod.Repos(MAIN)
        have = installed()
        cur = os.path.join(R.state, "current")
        for pname, found in sorted(R.catalog().items()):
            for r_name, e, tag, _ in found:
                path = str(e.get("path", ""))
                if e.get("kind") != "capability" or not re.match(r"^[A-Za-z0-9._/-]+$", path) or ".." in path.split("/"):
                    continue
                ver = str(e.get("version"))
                inst = str(have.get(pname, {}).get("version", "?")) if os.path.isdir(os.path.join(cur, pname)) else "-"
                if inst == "-":
                    state = "new"
                elif inst == ver:
                    state = "current"
                else:
                    try:
                        state = "update" if semver_key(ver) > semver_key(inst) else "current"
                    except ValueError:
                        state = "update"
                try:
                    m = tomllib.loads(R.read_at(r_name, e, tag, "package.toml").decode("utf-8"))
                except Exception:
                    m = {}
                req = m.get("requires") if isinstance(m.get("requires"), list) else []
                req = [x for x in req if isinstance(x, str) and NAME.match(x)]
                typ = m.get("type") if m.get("type") in ("feature", "provider") else "-"
                title = (e.get("title") or m.get("title") or "-").replace("\t", " ")
                print("\t".join([pname, r_name, ver, inst, state, ",".join(req) or "-", typ, title]))
    elif cmd in ("repo", "fetch", "available", "market", "cards", "market-cards", "history", "blueprint", "show", "asset", "stage-check", "install", "update", "remove", "rollback", "rollback-candidates"):
        spec = importlib.util.spec_from_file_location("pkg_repo", os.path.join(HERE, "pkg_repo.py"))
        mod = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(mod)
        return mod.run(MAIN, cmd, rest)
    elif cmd == "states":
        spec = importlib.util.spec_from_file_location("pkg_states", os.path.join(HERE, "pkg_states.py"))
        mod = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(mod)
        return mod.run(rest)
    elif cmd == "new":
        spec = importlib.util.spec_from_file_location("pkg_new", os.path.join(HERE, "pkg_new.py"))
        mod = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(mod)
        return mod.run(MAIN, rest)
    elif cmd == "index":     # index tree|build|validate|sign|verify ...: the signed package index (lib/pkg_index.py, docs/PLAN-registry.md)
        spec = importlib.util.spec_from_file_location("pkg_index", os.path.join(HERE, "lib", "pkg_index.py"))
        mod = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(mod)
        return mod.run(rest)
    elif cmd == "perms":
        found = [m for _, m in manifests(True) if m.get("name") == (rest[0] if rest else "")]
        if not found:
            print("unknown package", file=sys.stderr)
            return 1
        got = pkg_perms.of(found[0])
        for x in ["-"] if got is None else got:
            print(x)
    elif cmd == "secrets":      # secrets <name>: name TAB kind of every declared [[secret]] (ADR 0057); exit 1 for an unknown package
        found = [m for _, m in manifests(True) if m.get("name") == (rest[0] if rest else "")]
        if not found:
            print("unknown package", file=sys.stderr)
            return 1
        for name, kind, _ in pkg_perms.secrets_of(found[0]):
            print("%s\t%s" % (name, kind))
    elif cmd == "backup-paths":     # backup-paths <name>: the paths of [app.backup] mode = "paths", one per line (nothing for another mode); exit 1 for an unknown package
        found = [m for _, m in manifests() if m.get("name") == (rest[0] if rest else "")]
        if not found:
            return 1
        for x in pkg_app.backup_paths(found[0]):
            print(x)
    elif cmd == "perms-check":      # perms-check <folder> [name]: what the declared permissions do not cover (exit 1), used by hs ext enable (ADR 0014)
        if not rest:
            print("usage: pkg.py perms-check <folder> [name]", file=sys.stderr)
            return 2
        p = pkg_perms.folder_problems(rest[1] if len(rest) > 1 else os.path.basename(os.path.abspath(rest[0])), rest[0])
        for t in p:
            print(t)
        return 1 if p else 0
    elif cmd == "repo-check":
        warns = []
        args = [a for a in rest if a != "--release"]     # --release: every [[binary]] must be built and match (the release pull request)
        p = repo_check(args[0] if args else ".", warns, "--release" in rest)
        for t in p:
            print(t)
        for t in warns:
            print("warning: " + t, file=sys.stderr)
        return 1 if p else 0
    elif cmd == "repo-unbumped":    # repo-unbumped <tag> [<folder>]: changed since the tag without a version rise (exit 1)
        if not rest:
            print("usage: pkg.py repo-unbumped <tag> [<folder>]", file=sys.stderr)
            return 2
        try:
            p = repo_unbumped(rest[1] if len(rest) > 1 else ".", rest[0])
        except ValueError as e:
            print(e, file=sys.stderr)
            return 2
        for t in p:
            print(t)
        return 1 if p else 0
    elif cmd == "check-draft":
        # a package.toml draft on stdin -> level<TAB>where<TAB>text per finding; exit 1 when there is an error
        found = draft_findings(sys.stdin.buffer.read(262144).decode("utf-8", "replace"))
        for lv, where, t in found:
            print(f"{lv}\t{where}\t{t}")
        return 1 if any(f[0] == "error" for f in found) else 0
    elif cmd == "validate":
        p = problems(warns := [] if "--warn" in rest else None)
        for n, t in warns or []:
            print(f"warning: {n}	{t}", file=sys.stderr)
        for n, t in p:
            print(f"{n}\t{t}")
        return 1 if p else 0
    elif cmd == "convert":
        sys.stdout.write(convert(rest[0]))
    elif cmd == "record":
        known = {m["name"]: m["version"] for _, m in manifests()}
        if not rest or rest[0] not in known:
            print("unknown package", file=sys.stderr)
            return 1
        data = installed()
        have = data.get(rest[0], {})
        # keep repo/commit/tag of a package installed from a repository, else `hs pkg remove|update` refuse it
        data[rest[0]] = dict(have, version=known[rest[0]])
        if "--applied" in rest[1:]:
            data[rest[0]]["applied"] = known[rest[0]]
        save_installed(data)
    elif cmd == "applied":
        for n, have in sorted(installed().items()):
            if "applied" in have:
                print(f"{n}\t{have['applied']}")
    else:
        print(__doc__)
        return 1
    return 0


MAIN = sys.modules[__name__]
if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
