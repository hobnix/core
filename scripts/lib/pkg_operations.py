"""The [[operation]] tables of a package.toml (ADR 0045 O1, O2, O5, O8; hobnix/core#1126). Python stdlib only, no CLI.

Parse and validate only: nothing lists or runs these operations yet (ADR 0045 steps (b) and (c)). Every key that is not
named here refuses the manifest. The fields are those of an operation of the core (ADR 0036 OP3 to OP5).

manifest_problems(m, folder=None) -> [text]; `folder` = the package folder (the programs of `run` are looked up only then).
"""
import os
import re

OPERATION_LEVEL = 12     # the API level that brought [[operation]] (docs/Package-API.md)
KINDS = ("read", "change")
ROLES = ("viewer", "app-manager", "admin")
CALLERS = ("cli", "web", "timer")
DANGERS = ("normal", "destructive")
CANCELS = ("now", "at-safe-point", "never")
TYPES = ("string", "int", "bool", "enum", "name", "secret")
MAX_OPERATIONS, MAX_INPUTS = 64, 16
MAX_SECONDS = 7 * 24 * 3600
COMMON = ("name", "summary", "summary_de", "kind", "role", "callers", "run", "input", "targets", "confine")
CHANGE_ONLY = ("danger", "cancel", "push_on_success", "time_rule", "after_interrupt", "plan")
INPUT_KEYS = ("name", "type", "help", "required", "positional", "values")
WORD = re.compile(r"^[a-z][a-z0-9-]{0,30}$")
FIELD = re.compile(r"^[a-z][a-z0-9_]{0,30}$")
PLACEHOLDER = re.compile(r"\{([a-z0-9_]*)\}")
TARGET_KINDS = ("instance", "volume")
_NAME = r"[a-z0-9][a-z0-9._-]*"
TARGET_SHAPE = {"instance": _NAME, "volume": _NAME + "/" + _NAME}
REQUIRES = re.compile(r"^>=\s*(\d+)$")


def core_words():
    """The first words of the core's own commands (scripts/lib/registry.tsv): a package with such a name has no operations (ADR 0045 O2)."""
    out = set()
    with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "registry.tsv"), encoding="utf-8") as f:
        for line in f:
            c = line.rstrip("\n").split("\t")
            if not line.startswith("#") and len(c) > 1 and c[1].split():
                out.add(c[1].split()[0])
    return out


def _line(v, longest=200):
    return isinstance(v, str) and 0 < len(v) <= longest and not re.search(r"[\x00-\x1f\x7f]", v)


def _run(where, v, folder):
    if not _line(v) or v.startswith("/") or ".." in v.split("/") or " " in v:
        return ["%s: run must name a file in the package folder" % where]
    if folder is None:
        return []
    real, top = os.path.realpath(os.path.join(folder, v)), os.path.realpath(folder)
    if not real.startswith(top + os.sep) or not os.path.isfile(real):
        return ["%s: run: no file %s in the package" % (where, v)]
    return []


def _keys(where, table, allowed):
    return ["%s: unknown key %s (allowed: %s)" % (where, k, ", ".join(allowed)) for k in table if k not in allowed]


def _inputs(where, v):
    """-> (problems, {name: type})"""
    if not isinstance(v, list) or len(v) > MAX_INPUTS:
        return ["%s: input is a list of at most %d [[operation.input]] tables" % (where, MAX_INPUTS)], {}
    out, fields = [], {}
    for i, f in enumerate(v):
        w = "%s.input[%d]" % (where, i)
        if not isinstance(f, dict):
            out.append("%s: an input is a table" % w)
            continue
        out += _keys(w, f, INPUT_KEYS)
        name, typ = f.get("name"), f.get("type")
        if not isinstance(name, str) or not FIELD.match(name):
            out.append("%s: name must be lowercase letters, digits and underscores" % w)
        elif name in fields:
            out.append("%s: name %s is used twice" % (w, name))
        else:
            fields[name] = typ
        if typ not in TYPES:
            out.append("%s: type must be one of %s" % (w, ", ".join(TYPES)))
        if not _line(f.get("help")):
            out.append("%s: help is one line, 1 to 200 characters" % w)
        for k in ("required", "positional"):
            if k in f and not isinstance(f[k], bool):
                out.append("%s: %s must be true or false" % (w, k))
        if typ == "enum":
            vals = f.get("values")
            if not isinstance(vals, list) or not vals or not all(_line(x, 80) for x in vals) or len(set(vals)) != len(vals):
                out.append("%s: an enum needs values, a list of different texts" % w)
        elif "values" in f:
            out.append("%s: values belongs to type enum" % w)
        if typ == "secret" and f.get("positional") is True:
            out.append("%s: a secret comes on stdin, never as a positional argument" % w)
    return out, fields


def _time_rule(where, v):
    if (isinstance(v, dict) and len(v) == 1 and set(v) <= {"limit", "longest_quiet"}
            and all(isinstance(x, int) and not isinstance(x, bool) and 0 < x <= MAX_SECONDS for x in v.values())):
        return []
    return ["%s: time_rule is { limit = <seconds> } or { longest_quiet = <seconds> }, 1 to %d" % (where, MAX_SECONDS)]


def _change(where, op, fields, folder):
    out = []
    danger = op.get("danger")
    if danger not in DANGERS:
        out.append("%s: a change declares danger, one of %s" % (where, ", ".join(DANGERS)))
    if op.get("cancel") not in CANCELS:
        out.append("%s: a change declares cancel, one of %s" % (where, ", ".join(CANCELS)))
    if "push_on_success" in op and not isinstance(op["push_on_success"], bool):
        out.append("%s: push_on_success must be true or false" % where)
    out += _time_rule(where, op.get("time_rule"))
    after = op.get("after_interrupt")
    inspect = isinstance(after, dict) and set(after) == {"inspect_first"} and _line(after["inspect_first"])
    if after != "safe-to-repeat" and not inspect:
        out.append('%s: after_interrupt is "safe-to-repeat" or { inspect_first = "<what to look at>" }' % where)
    elif danger == "destructive" and not inspect:
        out.append("%s: a destructive change is inspect_first" % where)
    # ADR 0045 O7: a change of an instance or a volume is destructive, whatever the manifest says
    if op.get("targets"):
        danger = "destructive"
        if after == "safe-to-repeat":
            out.append("%s: a change with targets is destructive (ADR 0045 O7), so it is inspect_first" % where)
    plan = op.get("plan")
    if not isinstance(plan, dict):
        return out + ["%s: a change needs [operation.plan] with run and confirm" % where]
    out += _keys(where + ".plan", plan, ("run", "confirm"))
    out += _run(where + ".plan", plan.get("run"), folder)
    confirm = plan.get("confirm")
    named = isinstance(confirm, str) and confirm.startswith("input.") and fields.get(confirm[6:]) not in (None, "secret", "bool")
    if confirm != "none" and not named:
        out.append('%s.plan: confirm is "none" or "input.<field>" of an input that is a name or text' % where)
    elif danger == "destructive" and confirm == "none":
        out.append("%s.plan: a destructive change asks for a typed name, not \"none\"" % where)
    return out


def _targets(where, v, fields, perms):
    """A target is a fixed template over the inputs (ADR 0045 O8); its kind needs the permission target:<kind> (ADR 0014)."""
    if not isinstance(v, list) or not all(isinstance(t, str) for t in v):
        return ["%s: targets is a list of texts" % where]
    out = []
    for t in v:
        kind, _, rest = t.partition(":")
        if kind not in TARGET_KINDS or not re.fullmatch(TARGET_SHAPE[kind], PLACEHOLDER.sub("x", rest)):
            out.append("%s: target %r must be instance:<name> or volume:<pool>/<name>" % (where, t))
            continue
        for u in PLACEHOLDER.findall(rest):
            if fields.get(u) not in ("name", "enum"):
                out.append("%s: target %r: {%s} is not an input of type name or enum" % (where, t, u))
        if "target:" + kind not in perms:
            out.append('%s: target %r needs "target:%s" in permissions (ADR 0014)' % (where, t, kind))
    return out


def manifest_problems(m, folder=None):
    """[text] for the [[operation]] tables of a parsed package.toml; nothing for a manifest without them."""
    if "operation" not in m:
        return []
    ops, pkg = m["operation"], str(m.get("name", "?"))
    if not isinstance(ops, list) or len(ops) > MAX_OPERATIONS:
        return ["operation: a list of at most %d [[operation]] tables" % MAX_OPERATIONS]
    out = []
    rq = REQUIRES.match(str(m.get("requires_core", "")))
    if not rq or int(rq.group(1)) < OPERATION_LEVEL:
        out.append('[[operation]] needs requires_core = ">=%d" or higher' % OPERATION_LEVEL)
    if pkg in core_words():
        out.append("operation: %s is a word of the core, a package with this name cannot declare operations" % pkg)
    perms = m.get("permissions") if isinstance(m.get("permissions"), list) else []
    names = set()
    for i, op in enumerate(ops):
        w = "operation[%d]" % i
        if not isinstance(op, dict):
            out.append("%s: an operation is a table" % w)
            continue
        out += _keys(w, op, COMMON + CHANGE_ONLY)
        name = op.get("name")
        words = name.split(" ") if isinstance(name, str) else []
        if len(words) < 2 or len(words) > 5 or words[0] != pkg or not all(WORD.match(x) for x in words):
            out.append('%s: name is "%s <word> [<word> ...]", lowercase words, at most 4 after the package name' % (w, pkg))
        elif name in names:
            out.append("%s: name %r is used twice" % (w, name))
        else:
            names.add(name)
        if not _line(op.get("summary")):
            out.append("%s: summary is one English line, 1 to 200 characters" % w)
        if "summary_de" in op and not _line(op["summary_de"]):
            out.append("%s: summary_de is one line, 1 to 200 characters" % w)
        kind = op.get("kind")
        if kind not in KINDS:
            out.append("%s: kind is read or change" % w)
        role = op.get("role", "admin")
        if role not in ROLES:
            out.append("%s: role must be one of %s" % (w, ", ".join(ROLES)))
        callers = op.get("callers")
        if not isinstance(callers, list) or not callers or not all(c in CALLERS for c in callers) or len(set(callers)) != len(callers):
            out.append("%s: callers is a list of %s" % (w, ", ".join(CALLERS)))
        elif "timer" in callers and not (kind == "change" and op.get("after_interrupt") == "safe-to-repeat"):
            out.append("%s: the caller timer is only for a change that is safe-to-repeat" % w)
        out += _run(w, op.get("run"), folder)
        if "confine" in op:
            if not isinstance(op["confine"], bool):
                out.append("%s: confine must be true or false" % w)
            elif op["confine"] and not isinstance(m.get("permissions"), list):
                out.append("%s: confine = true needs permissions in the manifest (ADR 0014)" % w)
        bad, fields = _inputs(w, op.get("input", []))
        out += bad
        out += _targets(w, op.get("targets", []), fields, perms)
        if kind == "change":
            if role == "viewer":
                out.append("%s: a change is never for a viewer" % w)
            out += _change(w, op, fields, folder)
        elif kind == "read":
            out += ["%s: %s belongs to a change" % (w, k) for k in CHANGE_ONLY if k in op]
    return out


def disclosure(m):
    """The lines for the install and update prompt: which operations run as root and which confined (ADR 0045 A5)."""
    root, confined = [], []
    for op in m.get("operation", []) if isinstance(m.get("operation"), list) else []:
        if isinstance(op, dict) and WORD.match(str(op.get("name", "")).split(" ")[-1]):
            (confined if op.get("confine") is True else root).append(str(op["name"]))
    out = []
    if root:
        out.append("operations that run as root: %s" % ", ".join(sorted(root)))
    if confined:
        out.append("operations that run confined to its permissions: %s" % ", ".join(sorted(confined)))
    return out
