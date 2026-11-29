#!/usr/bin/env python3
"""Finds every command that changes an Incus instance and is not run through `ilock` (#1339). Developer tool, not an `hs` command.

  instance_lock_scan.py [--root DIR] [--all] [PATH...]

Without PATH it reads the runtime code of DIR (default: this repository): scripts/ without scripts/dev, capabilities/**/*.nix and
configuration.nix. With PATH (files or folders, relative to DIR) it reads those instead (the recipes repository, the self-test).
Output, one line per finding: <file>:<line> TAB <kind> TAB <what> TAB <locked|unlocked>. Only unlocked ones unless --all.
Kinds: change (a change word), dynamic (the subcommand is not written out), socket (a changing request to the API), exec-stop (a command
inside the instance that stops or reboots it), unreadable (the file could not be read to its end: nothing of it can be trusted).
This version only reports: the exit status is 0 whatever it finds (2: wrong call). There is no allow list and no ignore comment (ADR 0035):
what counts as a change is the definition below.

How it reads: a small shell reader splits the code into commands and words, so printed text ("incus restart x" in one quoted word) is data.
Code inside `$(...)`, backticks, `bash|sh|su -c STRING`, `eval`, `trap`, a here document fed to a host shell and a variable later run with
`bash -c "$name"` is read as code. The program names are not listed here: a first pass over all files collects every variable that holds the
incus program and every function that hands its own arguments on to it.

What it cannot see: a program name built at run time or taken from a parameter, a function that forwards "$@" in any other way than one
command (that line itself is reported as dynamic only when the subcommand is not written out), code built as text and run later, daemons
that act through `systemctl` (incus.service starts instances), `hs` and other scripts (the called script is read itself), compiled code
(Rust), and files outside the paths read.
"""
import ast
import os
import re
import sys

# ───────── the definition of "a change" ─────────
TOP = {"start", "stop", "restart", "pause", "resume", "freeze", "unfreeze", "init", "launch", "create", "copy", "cp", "move", "mv",
       "rename", "delete", "rm", "rebuild", "publish", "import", "restore"}
GROUPS = {
    "snapshot": {"create", "delete", "rm", "restore", "rename"},
    "config": {"set": None, "unset": None, "edit": None, "device": {"add", "remove", "rm", "set", "unset", "override"}},
    "profile": {"assign", "apply", "add", "remove"},
    "storage": {"volume": {"attach", "detach"}},
    "network": {"attach", "detach"},
    "admin": {"recover", "shutdown"},
}
METHODS = {"POST", "PUT", "PATCH", "DELETE"}
VALUE_OPTIONS = {"--project"}                      # global options of the client that take the next word
STOP_INSIDE = {"reboot", "poweroff", "halt", "shutdown"}   # run inside an instance, these change the instance itself
LOCKERS = {"ilock", "ilock_all"}                   # the commands of scripts/lib/ilock.sh that run another command under the lock
SHELLS = {"bash", "sh", "su", "runuser", "$BASH", "${BASH}"}


# ───────── the shell reader ─────────
class Word:
    def __init__(self, line):
        self.line = line
        self.value = ""          # quotes removed, expansions kept as written
        self.literal = True      # nothing in it is expanded at run time
        self.subs = []           # command lists of $(...) and backticks
        self.array = None        # for name=( ... ): its elements, as one command


class Cmd:
    def __init__(self):
        self.words = []
        self.heredocs = []       # (text, line)
        self.extra = []          # the substitutions inside its here documents
        self.func = None         # the name, on the marker of a function definition


class Unreadable(Exception):
    pass


class Shell:
    def __init__(self, text, line=1):
        self.s = text
        self.i = 0
        self.n = len(text)
        self.line = line
        self.pending = []        # here documents waiting for the end of the line

    def peek(self, k=0):
        return self.s[self.i + k] if self.i + k < self.n else ""

    def take(self, k=1):
        t = self.s[self.i:self.i + k]
        self.line += t.count("\n")
        self.i += k
        return t

    def parse(self, end=""):
        """Commands up to `end` (")" for a substitution; "" = end of text). Nested ( ) and case patterns do not end it."""
        cmds, cur, word = [], Cmd(), None
        depth = case = 0

        def finish_word():
            nonlocal word, case
            if word is not None:
                if not cur.words and word.literal:
                    if word.value == "case":
                        case += 1
                    elif word.value == "esac":
                        case -= 1
                cur.words.append(word)
                word = None

        def finish_cmd():
            nonlocal cur
            finish_word()
            if cur.words or cur.heredocs:
                cmds.append(cur)
                cur = Cmd()

        while True:
            c = self.peek()
            if c == "":
                if end:
                    raise Unreadable("a substitution is not closed")
                finish_cmd()
                return cmds
            if c == "\\":
                if self.peek(1) == "\n":
                    self.take(2)
                    continue
                self.take()
                word = word or Word(self.line)
                word.value += self.take()
                continue
            if c in " \t\r":
                finish_word()
                self.take()
                continue
            if c == "\n":
                finish_word()
                self.take()
                self.read_heredocs()
                finish_cmd()
                continue
            if c == "#" and word is None:
                while self.peek() not in ("", "\n"):
                    self.take()
                continue
            if c in ";|&":
                if c == "&" and self.peek(1) == ">":
                    finish_word()
                    self.take()
                    continue
                finish_cmd()
                self.take()
                continue
            if c in "<>":
                if word is not None and word.value.isdigit():
                    word = None
                finish_word()
                if self.peek(1) == "(":                      # process substitution
                    self.take(2)
                    w = Word(self.line)
                    w.literal = False
                    w.subs.append(self.parse(")"))
                    cur.words.append(w)
                    continue
                if self.s.startswith("<<<", self.i):
                    self.take(3)
                    self.skip_blank()
                    w = self.read_word()
                    cur.heredocs.append((w.value, w.line))
                    if w.subs:
                        cmds.extend(x for sub in w.subs for x in sub)
                    continue
                if self.s.startswith("<<", self.i):
                    self.take(2)
                    dash = self.peek() == "-"
                    if dash:
                        self.take()
                    self.skip_blank()
                    w = self.read_word()
                    quoted = self.last_quoted
                    self.pending.append((w.value, dash, quoted, cur))
                    continue
                while self.peek() and self.peek() in "<>&|":
                    self.take()
                self.skip_blank()
                w = self.read_word()                         # the target of a redirection is not an argument
                for sub in w.subs:
                    cmds.extend(sub)
                continue
            if c == "(":
                if self.peek(1) == "(" and word is None:     # (( arithmetic ))
                    self.skip_balanced()
                    continue
                if word is not None and word.value.endswith("="):      # array=( ... )
                    self.take()
                    inner = self.parse(")")
                    elements = [w for x in inner for w in x.words]
                    arr = Cmd()
                    arr.words = elements
                    word.literal = False
                    word.array = arr
                    word.subs.append([arr] if elements else [])      # the elements are read like a command
                    finish_word()
                    continue
                if word is not None or len(cur.words) == 1 or (len(cur.words) == 2 and cur.words[0].value == "function"):
                    save, saveline = self.i, self.line
                    self.take()
                    self.skip_blank()
                    if self.peek() == ")":
                        self.take()
                        finish_word()
                        name = cur.words[-1].value
                        cur = Cmd()
                        marker = Cmd()
                        marker.func = name
                        cmds.append(marker)
                        continue
                    self.i, self.line = save, saveline
                finish_cmd()
                self.take()
                depth += 1
                continue
            if c == ")":
                finish_cmd()
                self.take()
                if depth > 0:
                    depth -= 1
                elif case <= 0 and end == ")":
                    return cmds
                continue
            word = word or Word(self.line)
            self.word_part(word)

    def skip_blank(self):
        while self.peek() and self.peek() in " \t":
            self.take()

    def skip_balanced(self):
        depth = 0
        while True:
            c = self.take()
            if c == "":
                raise Unreadable("a parenthesis is not closed")
            if c == "(":
                depth += 1
            elif c == ")":
                depth -= 1
                if depth == 0:
                    return

    def read_word(self):
        w = Word(self.line)
        self.last_quoted = False
        while self.peek() and self.peek() not in " \t\r\n;|&<>()":
            if self.peek() in "'\"\\":
                self.last_quoted = True
            if self.peek() == "\\":
                self.take()
                w.value += self.take()
                continue
            self.word_part(w)
        return w

    def word_part(self, w):
        c = self.peek()
        if c == "'":
            self.take()
            j = self.s.find("'", self.i)
            if j < 0:
                raise Unreadable("a ' is not closed")
            w.value += self.take(j - self.i)
            self.take()
        elif c == '"':
            self.take()
            self.quoted(w, '"')
        elif c == "$":
            self.dollar(w, False)
        elif c == "`":
            self.backtick(w)
        else:
            w.value += self.take()

    def quoted(self, w, close):
        while True:
            c = self.peek()
            if c == "":
                raise Unreadable('a " is not closed')
            if c == close:
                self.take()
                return
            if c == "\\":
                self.take()
                e = self.take()
                if e == "\n":
                    continue
                w.value += e if e in '$`"\\' else "\\" + e
            elif c == "$":
                self.dollar(w, True)
            elif c == "`":
                self.backtick(w)
            else:
                w.value += self.take()

    def backtick(self, w):
        self.take()
        line = self.line
        j = self.i
        while j < self.n and self.s[j] != "`":
            j += 2 if self.s[j] == "\\" else 1
        if j >= self.n:
            raise Unreadable("a ` is not closed")
        inner = self.take(j - self.i)
        self.take()
        w.literal = False
        w.value += "`" + inner + "`"
        w.subs.append(Shell(inner, line).parse())

    def dollar(self, w, in_quotes):
        nxt = self.peek(1)
        if nxt == "'" and not in_quotes:
            self.take(2)
            while self.peek() != "'":
                if self.peek() == "":
                    raise Unreadable("a $' is not closed")
                if self.peek() == "\\":
                    w.value += self.take()
                w.value += self.take()
            self.take()
            return
        if nxt == "(":
            w.literal = False
            if self.peek(2) == "(":
                start = self.i
                self.take()
                self.skip_balanced()
                w.value += self.s[start:self.i]
                return
            self.take(2)
            start = self.i
            w.subs.append(self.parse(")"))
            w.value += "$(" + self.s[start:self.i]
            return
        if nxt == "{":
            w.literal = False
            w.value += self.take(2)
            depth = 1
            while depth:
                c = self.peek()
                if c == "":
                    raise Unreadable("a ${ is not closed")
                if c == "\\":
                    w.value += self.take(2)
                elif c == "'" and not in_quotes:
                    self.word_part(w)
                elif c == '"':
                    self.take()
                    w.value += '"'
                    self.quoted(w, '"')
                    w.value += '"'
                elif c == "$" and self.peek(1) in "({":
                    self.dollar(w, in_quotes)
                elif c == "`":
                    self.backtick(w)
                else:
                    if c == "{":
                        depth += 1
                    elif c == "}":
                        depth -= 1
                    w.value += self.take()
            return
        w.value += self.take()
        if re.match(r"[A-Za-z0-9_@*#?!$-]", self.peek() or " "):
            w.literal = False

    def read_heredocs(self):
        while self.pending:
            delim, dash, quoted, cmd = self.pending.pop(0)
            line = self.line
            body = []
            while True:
                if self.i >= self.n:
                    raise Unreadable("a here document is not closed: " + delim)
                j = self.s.find("\n", self.i)
                j = self.n if j < 0 else j
                text = self.s[self.i:j]
                self.take(j - self.i + 1)
                if (text.lstrip("\t") if dash else text) == delim:
                    break
                body.append(text)
            text = "\n".join(body)
            cmd.heredocs.append((text, line))
            if not quoted:                                   # substitutions in the body run on this host
                for m in re.finditer(r"(?<!\\)\$\((?!\()", text):
                    sub = Shell(text[m.end():], line + text[:m.start()].count("\n"))
                    w = Word(sub.line)
                    w.literal = False
                    w.subs.append(sub.parse(")"))
                    extra = Cmd()
                    extra.words = [w]
                    cmd.extra.append(extra)


# ───────── program names ─────────
class Names:
    def __init__(self):
        self.variables = set()   # variables whose value is the incus program
        self.functions = {}      # name -> the fixed words it puts before its caller's arguments
        self.scripts = set()     # variables later run with bash -c "$name"

    def is_program(self, w):
        v = w.value
        if v == "incus" or v.endswith("/bin/incus"):
            return True
        if re.fullmatch(r"\$\{HS_\w*INCUS(:?-[^}]*)?\}", v):
            return True
        if re.fullmatch(r"\$\{\w+:?-(\S*/)?incus\}", v):
            return True
        m = re.fullmatch(r"\$(\w+)|\$\{(\w+)(:?-[^}]*)?\}|\$\{(\w+)\[@\]\}", v)
        if m:
            name = m.group(1) or m.group(2)
            if name:
                return name in self.variables
            return m.group(4) + "[]" in self.variables
        return False


ASSIGN = re.compile(r"^([A-Za-z_]\w*)\+?=(.*)$", re.S)
PROGRAM_VALUE = re.compile(r"incus|\$\{HS_\w*INCUS(:?-[^}]*)?\}|\$\{\w+:?-(\S*/)?incus\}|\$\(command -v incus\)|\S*/bin/incus")


def walk(cmds):
    """Every command, also the ones inside substitutions."""
    for c in cmds:
        yield c
        for w in c.words:
            for sub in w.subs:
                yield from walk(sub)
        yield from walk(c.extra)


def function_bodies(cmds):
    """(name, the commands of its { } body) for every function definition."""
    for k, c in enumerate(cmds):
        if c.func is None:
            continue
        body, depth, started = [], 0, False
        for d in cmds[k + 1:]:
            if d.func is not None and not started:
                break
            keep = Cmd()
            for w in d.words:
                if w.value == "{" and w.literal:
                    depth += 1
                    started = True
                    if depth == 1:
                        continue
                if w.value == "}" and w.literal:
                    depth -= 1
                    if depth == 0:
                        break
                keep.words.append(w)
            if keep.words:
                body.append(keep)
            if depth <= 0:
                break
        yield c.func, body


def collect(trees, names):
    while True:
        before = (len(names.variables), len(names.functions), len(names.scripts))
        for cmds in trees:
            for c in walk(cmds):
                for w in c.words:
                    m = ASSIGN.match(w.value)
                    if not m:
                        continue
                    arr = w.array
                    if arr is not None:
                        if len(arr.words) == 1 and names.is_program(arr.words[0]):
                            names.variables.add(m.group(1) + "[]")
                        continue
                    val = Word(w.line)
                    val.value = m.group(2)
                    if PROGRAM_VALUE.fullmatch(val.value) or (re.fullmatch(r"\$\{?\w+\}?", val.value) and names.is_program(val)):
                        names.variables.add(m.group(1))
                for k, w in enumerate(c.words):
                    if w.value in SHELLS:
                        code = dash_c(c.words, k)
                        if code is not None:
                            m = re.fullmatch(r"\$\{?(\w+)\}?", code.value)
                            if m:
                                names.scripts.add(m.group(1))
            for name, body in function_bodies(cmds):
                alias = forwards(body, names)
                if alias is not None:
                    names.functions[name] = alias[0]
        if before == (len(names.variables), len(names.functions), len(names.scripts)):
            return


def forwards(body, names):
    """(prefix words, the command) when the function is `program [words] "$@"` (after local and shift), else None."""
    rest = [c for c in body if not (c.words and c.words[0].value in ("local", "shift"))]
    if len(rest) != 1:
        return None
    words = rest[0].words
    if not words or words[-1].value != "$@":
        return None
    for k, w in enumerate(words[:-1]):
        if names.is_program(w) or w.value in names.functions:
            prefix = list(names.functions.get(w.value, [])) + words[k + 1:-1]
            if prefix:                                       # the subcommand is the function's own: it must not depend on shift
                return prefix, rest[0]
            return ([], rest[0]) if len(rest) == len(body) else None
    return None


def dash_c(words, k):
    """The word that `words[k] ... -c WORD` runs as code, or None."""
    for j in range(k + 1, len(words)):
        v = words[j].value
        if re.fullmatch(r"-[A-Za-z]*c", v):
            return words[j + 1] if j + 1 < len(words) else None
        if not (v.startswith("-") or words[k].value in ("su", "runuser")):
            return None
    return None


# ───────── what a command changes ─────────
def operands(words):
    """The words from the subcommand on, global options skipped."""
    k = 0
    while k < len(words) and words[k].value.startswith("-") and words[k].value != "--":
        k += 2 if words[k].value in VALUE_OPTIONS else 1
    return words[k:]


def classify(args):
    """(kind, text) for the words after the program, or None when nothing changes."""
    rest = operands(args)
    if not rest:
        return None
    sub = rest[0]
    if not sub.literal:
        return "dynamic", sub.value
    v = sub.value
    if v in TOP:
        return "change", v
    if v == "exec":
        return inside(rest[1:])
    if v == "query":
        for k, w in enumerate(rest[1:], 1):
            m = re.fullmatch(r"(?:-X|--request)(?:=?(.+))?", w.value)
            if m:
                method = m.group(1) or (rest[k + 1].value if k + 1 < len(rest) else "")
                if method.upper() in METHODS:
                    return "change", "query -X " + method
                if method.upper() != "GET":
                    return "dynamic", "query -X " + method
        return None
    node, path = GROUPS.get(v), [v]
    while node is not None:
        rest = operands(rest[1:])
        if not rest:
            return None
        if not rest[0].literal:
            return "dynamic", " ".join(path + [rest[0].value])
        v = rest[0].value
        path.append(v)
        if isinstance(node, set):
            return ("change", " ".join(path)) if v in node else None
        if v not in node:
            return None
        node = node[v]
        if node is None:
            # an instance name has no dot: `config set core.https_address ...` is a setting of the server
            target = operands(rest[1:])
            if path[-1] in ("set", "unset") and target and "." in target[0].value.split("=")[0] and target[0].literal:
                return None
            return "change", " ".join(path)
    return None


def inside(args):
    """`exec <instance> ... -- <command>` that stops or reboots the instance."""
    values = [w.value for w in args]
    if "--" not in values:
        return None
    cmd = args[values.index("--") + 1:]
    if not cmd:
        return None
    queue = [cmd]
    if os.path.basename(cmd[0].value) in SHELLS:
        code = dash_c(cmd, 0)
        if code is not None:
            try:
                queue = [c.words for c in walk(Shell(code.value, code.line).parse())]
            except Unreadable:
                return None
    for words in queue:
        if not words:
            continue
        head = os.path.basename(words[0].value)
        if head in STOP_INSIDE:
            return "exec-stop", head
        if head == "systemctl":
            for w in words[1:]:
                if w.value in STOP_INSIDE | {"kexec"}:
                    return "exec-stop", "systemctl " + w.value
    return None


# ───────── scanning ─────────
class Scan:
    def __init__(self, names):
        self.names = names
        self.found = {}          # (file, line, kind, what) -> locked

    def add(self, path, line, hit, locked):
        key = (path, line, hit[0], hit[1])
        self.found[key] = self.found.get(key, True) and locked

    def commands(self, path, cmds, locked=False):
        skip = {id(forwards(body, self.names)[1].words[-1]) for _, body in function_bodies(cmds) if forwards(body, self.names)}
        self.run(path, cmds, locked, skip)

    def run(self, path, cmds, locked, skip):
        for c in cmds:
            words = c.words
            forwarding = bool(words) and id(words[-1]) in skip      # the body of a forwarding function: its calls are checked
            held = locked
            inside_instance = len(words)
            for k, w in enumerate(words):
                v = w.value
                if v in LOCKERS or (os.path.basename(v) == "ilock.sh" and k + 1 < len(words) and words[k + 1].value == "run"):
                    held = True
                prefix = None
                if self.names.is_program(w):
                    prefix = []
                elif w.literal and v in self.names.functions:
                    prefix = self.names.functions[v]
                if prefix is not None and not forwarding and k < inside_instance:
                    args = prefix + words[k + 1:]
                    hit = classify(args)
                    if not args and any(x.value == "xargs" for x in words[:k]):
                        hit = "dynamic", "xargs: the subcommand comes from its input"
                    if hit:
                        self.add(path, w.line, hit, held)
                    rest = operands(args)
                    if rest and rest[0].value == "exec":
                        inside_instance = k + 1               # what follows runs inside the instance
                if k >= inside_instance:
                    continue
                code = []
                if v in SHELLS:
                    arg = dash_c(words, k)
                    if arg is not None:
                        code = [arg]
                elif k == 0 and v == "eval":
                    code = words[1:]
                elif k == 0 and v == "trap" and len(words) > 1:
                    code = [words[1]]
                for arg in code:
                    self.text(path, arg.value, arg.line, held)
                m = ASSIGN.match(v)
                if m and m.group(1) in self.names.scripts and w.array is None:
                    self.text(path, m.group(2), w.line, False)
            for w in words:
                for sub in w.subs:                                  # a substitution runs before the command: no lock from it
                    self.run(path, sub, locked, skip)
            self.run(path, c.extra, locked, skip)
            shell = next((k for k, w in enumerate(words) if os.path.basename(w.value) in SHELLS), None)
            if shell is not None and shell < inside_instance and dash_c(words, shell) is None:
                for body, line in c.heredocs:
                    self.text(path, body, line, held)

    def text(self, path, text, line, locked):
        try:
            self.commands(path, Shell(text, line).parse(), locked)
        except Unreadable as e:
            self.add(path, line, ("unreadable", str(e)), False)

    # ── Python ──
    def python(self, path, source):
        try:
            tree = ast.parse(source)
        except SyntaxError as e:
            self.add(path, e.lineno or 1, ("unreadable", "not valid Python"), False)
            return
        functions, variables = python_names(tree)

        def program(node):
            if isinstance(node, ast.Constant):
                return isinstance(node.value, str) and (node.value == "incus" or node.value.endswith("/bin/incus"))
            if isinstance(node, ast.Name):
                return node.id in variables
            if isinstance(node, ast.Call):
                return called(node) in functions
            return "HS_INCUS" in ast.dump(node) and isinstance(node, (ast.BoolOp, ast.IfExp, ast.Subscript))

        def word(node):
            w = Word(node.lineno)
            if isinstance(node, ast.Constant) and isinstance(node.value, str):
                w.value = node.value
            else:
                w.value, w.literal = "<" + (ast.unparse(node)) + ">", False
            return w

        def check(elements):
            for k, e in enumerate(elements):
                if program(e):
                    hit = classify([word(x) for x in elements[k + 1:]])
                    if hit:
                        self.add(path, e.lineno, hit, False)
                    return
            values = [word(x) for x in elements]
            for k, w in enumerate(values):
                if os.path.basename(w.value) in SHELLS:
                    arg = dash_c(values, k)
                    if arg is not None and arg.literal:
                        self.text(path, arg.value, arg.line, False)

        for node in ast.walk(tree):
            if isinstance(node, (ast.List, ast.Tuple)):
                check(node.elts)
            elif isinstance(node, ast.BinOp) and isinstance(node.op, ast.Add) and program(node.left):
                if isinstance(node.right, (ast.List, ast.Tuple)):
                    check([node.left] + node.right.elts)
                else:
                    self.add(path, node.lineno, ("dynamic", ast.unparse(node.right)), False)
            elif isinstance(node, ast.Call):
                name = called(node)
                shell = name == "system" or any(k.arg == "shell" and getattr(k.value, "value", False) is True for k in node.keywords)
                if shell and node.args and isinstance(node.args[0], ast.Constant):
                    self.text(path, str(node.args[0].value), node.lineno, False)
                self.request(path, node, "incus/unix.socket" in source)

    def request(self, path, node, api):
        """A call with an HTTP method and an API path: PUT, PATCH, DELETE on an instance; POST that makes, moves, snapshots or rebuilds one
        (exec, console and files work inside it, like the commands of the same name). A path that is not written out counts only in a file
        that names the Incus socket (`api`)."""
        for k, a in enumerate(node.args[:-1]):
            method = a.value if isinstance(a, ast.Constant) else None
            if method not in METHODS:
                continue
            url = node.args[k + 1]
            while isinstance(url, ast.BinOp):
                url = url.left
            if isinstance(url, ast.JoinedStr):
                text = "".join(p.value if isinstance(p, ast.Constant) else "%s" for p in url.values)
            else:
                text = url.value if isinstance(url, ast.Constant) and isinstance(url.value, str) else None
            if text is None:
                if api:                                              # only a file that names the Incus socket can talk to its API
                    self.add(path, node.lineno, ("socket", method + " " + ast.unparse(node.args[k + 1])), False)
                continue
            parts = text.split("?")[0].strip("/").split("/")
            if parts[:2] != ["1.0", "instances"]:
                continue
            if method != "POST" or len(parts) <= 3 or parts[3] in ("snapshots", "rebuild"):
                self.add(path, node.lineno, ("socket", method + " " + text), False)

    # ── Nix ──
    def nix(self, path, source):
        for body, line in nix_code(source):
            self.text(path, body, line, False)


def called(node):
    f = node.func
    return f.id if isinstance(f, ast.Name) else f.attr if isinstance(f, ast.Attribute) else ""


def python_names(tree):
    """Functions that return the incus program (as a list or a text), and variables that hold it."""
    def is_value(node):
        if isinstance(node, ast.Constant):
            return node.value == "incus"
        d = ast.dump(node)
        if isinstance(node, (ast.BoolOp, ast.IfExp)):
            return "HS_INCUS" in d or "value='incus'" in d
        if isinstance(node, ast.Call):
            return "HS_INCUS" in d
        if isinstance(node, (ast.List, ast.Tuple)):
            return len(node.elts) == 1 and is_value(node.elts[0])
        return False

    functions, variables = set(), set()
    for node in ast.walk(tree):
        if isinstance(node, ast.FunctionDef):
            for r in ast.walk(node):
                if isinstance(r, ast.Return) and r.value is not None and is_value(r.value):
                    functions.add(node.name)
        elif isinstance(node, ast.Assign) and is_value(node.value):
            variables.update(t.id for t in node.targets if isinstance(t, ast.Name))
    return functions, variables


NIX_CODE = re.compile(r"(?:\b(?:script|preStart|postStart|preStop|postStop|reload|Exec[A-Za-z]+|text)\s*=\s*(?:lib\.\w+\s+[\w.]+\s+)?"
                      r"|\bwriteShell(?:Script|ScriptBin)\s+\"[^\"]*\"\s+)(''|\")")


def nix_code(source):
    """(shell text, line) of every unit script, Exec line and written shell script of a Nix file."""
    for m in NIX_CODE.finditer(source):
        quote, j = m.group(1), m.end()
        out = []
        while j < len(source):
            if quote == "''" and source.startswith("''", j):
                nxt = source[j + 2:j + 3]
                if nxt == "$":
                    out.append("$")
                    j += 3
                elif nxt == "'":
                    out.append("''")
                    j += 3
                elif nxt == "\\":
                    out.append(source[j + 3:j + 4])
                    j += 4
                else:
                    break
            elif source.startswith("${", j):                  # an interpolation of Nix, which may hold quotes of its own
                depth, k = 0, j + 1
                while k < len(source):
                    depth += {"{": 1, "}": -1}.get(source[k], 0)
                    if depth == 0:
                        break
                    k += 1
                out.append("${NIX}")
                j = k + 1
            elif quote == '"' and source[j] == "\\":
                out.append(source[j + 1])
                j += 2
            elif quote == '"' and source[j] == '"':
                break
            else:
                out.append(source[j])
                j += 1
        text = "".join(out)
        if m.group(0).startswith("text") and not text.lstrip().startswith("#!"):
            continue
        yield text, source.count("\n", 0, m.end()) + 1


# ───────── files ─────────
def kind_of(path):
    if path.endswith((".sh", ".py", ".nix")):
        return path.rsplit(".", 1)[1]
    if "." not in os.path.basename(path):
        try:
            with open(path, "rb") as f:
                first = f.readline(100)
        except OSError:
            return None
        if first.startswith(b"#!"):
            return "py" if b"python" in first else "sh" if re.search(rb"\b(ba)?sh\b", first) else None
    return None


def files_of(root, paths):
    default = not paths
    for p in paths or ["scripts", "capabilities", "configuration.nix"]:
        full = os.path.join(root, p)
        if not os.path.exists(full):
            if default:
                continue
            sys.exit("instance_lock_scan: no such path: " + full)
        if os.path.isfile(full):
            found = [full]
        else:
            found = sorted(os.path.join(d, f) for d, _, fs in os.walk(full) for f in fs)
        for f in found:
            rel = os.path.relpath(f, root).replace(os.sep, "/")
            if default and (rel.startswith("scripts/dev/") or (rel.startswith("capabilities/") and not rel.endswith(".nix"))):
                continue
            if kind_of(f):
                yield rel, f, kind_of(f)


def scan(root, paths):
    names = Names()
    sources, trees = [], []
    for rel, full, kind in files_of(root, paths):
        with open(full, encoding="utf-8", errors="replace") as f:
            source = f.read().replace("\r\n", "\n")
        tree = None
        if kind == "sh":
            try:
                tree = Shell(source).parse()
                trees.append(tree)
            except (Unreadable, RecursionError) as e:
                tree = e
        sources.append((rel, kind, source, tree))
    collect(trees, names)
    s = Scan(names)
    for rel, kind, source, tree in sources:
        if kind == "sh":
            if isinstance(tree, Exception):
                s.add(rel, 1, ("unreadable", str(tree)), False)
            else:
                s.commands(rel, tree)
        elif kind == "py":
            s.python(rel, source)
        else:
            s.nix(rel, source)
    return s.found, names, len(sources)


def main(argv):
    root = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
    everything, paths = False, []
    args = iter(argv)
    for a in args:
        if a == "--root":
            root = next(args, "")
        elif a == "--all":
            everything = True
        elif a.startswith("-"):
            print(__doc__)
            return 0 if a in ("-h", "--help") else 2
        else:
            paths.append(a)
    found, names, count = scan(root, paths)
    unlocked = 0
    for (path, line, kind, what), locked in sorted(found.items()):
        unlocked += not locked
        if everything or not locked:
            print("%s:%d\t%s\t%s\t%s" % (path, line, kind, " ".join(what.split()), "locked" if locked else "unlocked"))
    print("%d file(s) read, %d change(s), %d not locked; program names: variables %s; functions %s" % (
        count, len(found), unlocked, " ".join(sorted(names.variables)) or "-", " ".join(sorted(names.functions)) or "-"))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
