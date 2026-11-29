#!/usr/bin/env python3
"""Finds every command that changes an Incus instance and is not run through `ilock` (#1339). Developer tool, not an `hs` command.

  instance_lock_scan.py [--root DIR] [--all] [PATH...]

Without PATH it reads the code of DIR (default: this repository) that runs on a server: scripts/ without scripts/dev,
capabilities/**/*.nix, configuration.nix, and every file of scripts/dev that this code names as a path to run or look for (followed on
through those files). With PATH (files or folders, relative to DIR or absolute) it reads those instead (other repositories, the self-test).
Output, one line per finding: <file>:<line> TAB <kind> TAB <what> TAB <locked|unlocked>. Only unlocked ones unless --all.
Kinds: change (a change word), dynamic (the subcommand is not written out), socket (a changing request to the API), exec-stop (a command
inside an instance that stops or reboots it), unreadable (it cannot be decided what runs: a command or shell code handed into an instance,
a command or request of Python, or a file that could not be read to its end).
This version only reports: the exit status is 0 whatever it finds (2: wrong call). There is no allow list and no ignore comment (ADR 0035):
what counts as a change is the definition below.

How it reads: a small shell reader splits the code into commands and words, so printed text ("incus restart x" in one quoted word) is data.
Code inside `$(...)`, backticks, `bash|sh|su -c STRING`, `eval`, `trap`, a here document fed to a shell and a variable later run with
`bash -c "$name"` is read as code. The program names are not listed here: a first pass over all files collects every variable that holds the
incus program and every function that hands its own arguments on to it (after `local` and `shift` only; the shift and the `local x=$1`
values are applied to each call). Of an `exec`, what the host hands into the instance is read: the command, the text of `-c`, a here
document or here string; a variable is looked up in the code read.

A shell inside an instance that takes its code from a pipe (`curl ... | sh`) or from a file of the host is unreadable.

What it cannot see: a program name built at run time or taken from a parameter, code built as text for a shell of the host (`... | bash`,
`bash -c "$text"` whose text is computed), a script file an instance runs from its own disk, daemons that act through `systemctl`
(incus.service starts instances), a dev file named only in pieces, `hs` and other scripts (the called script is read itself), compiled
code (Rust), requests that do not go through a call with the method and the URL, and files outside the paths read.
"""
import ast
import os
import re
import sys

# ───────── the definition of "a change" ─────────
TOP = {"start", "stop", "restart", "pause", "resume", "freeze", "unfreeze", "init", "launch", "create", "copy", "cp", "move", "mv",
       "rename", "delete", "rm", "rebuild", "publish", "import", "restore"}
DEVICE_CHANGES = {"add", "remove", "rm", "set", "unset", "override"}
GROUPS = {                      # None: this word is a change; a set: the next word decides; a dict: one more level
    "snapshot": {"create", "delete", "rm", "restore", "rename"},
    "config": {"set": None, "unset": None, "edit": None, "device": DEVICE_CHANGES},
    # a profile is part of every instance that uses it: changing it changes them
    "profile": {"assign": None, "apply": None, "add": None, "remove": None, "set": None, "unset": None, "edit": None,
                "device": DEVICE_CHANGES},
    "storage": {"volume": {"attach", "detach"}},
    "network": {"attach", "detach"},
    "admin": {"recover": None, "shutdown": None},
}
METHODS = {"POST", "PUT", "PATCH", "DELETE"}
VALUE_OPTIONS = {"--project"}                                        # global options of the client that take the next word
EXEC_VALUE_OPTIONS = VALUE_OPTIONS | {"--env", "--user", "--group", "--cwd", "--mode"}
STOP_INSIDE = {"reboot", "poweroff", "halt", "shutdown"}             # run inside an instance, these change the instance itself
WRAPPERS = {"env", "nohup", "sudo", "exec", "setsid", "command", "timeout"}      # they run the command that follows them
LOCKERS = {"ilock", "ilock_all"}                                     # scripts/lib/ilock.sh: runs another command under the lock
SHELLS = {"bash", "sh", "su", "runuser", "$BASH", "${BASH}"}


# ───────── the shell reader ─────────
class Word:
    def __init__(self, line, value="", literal=True):
        self.line = line
        self.value = value       # quotes removed, expansions kept as written
        self.literal = literal   # nothing in it is expanded at run time
        self.subs = []           # command lists of $(...) and backticks
        self.array = None        # for name=( ... ): its elements, as one command
        self.opaque = False      # a Python expression whose value is not known


class Cmd:
    def __init__(self):
        self.words = []
        self.heredocs = []       # (text, line), also here strings
        self.extra = []          # the substitutions inside its here documents
        self.func = None         # the name, on the marker of a function definition
        self.piped = False       # its input is a pipe
        self.stdin_file = False  # its input is redirected from something else than /dev/null


class Unreadable(Exception):
    pass


class Level:
    """The commands of one level of code (the text, or one substitution) while they are being read."""

    def __init__(self):
        self.cmds = []
        self.cmd = Cmd()
        self.word = None
        self.depth = 0           # open subshells
        self.case = 0            # open `case`: their patterns end in ")"
        self.pipe_next = False

    def start_word(self, line):
        if self.word is None:
            self.word = Word(line)
        return self.word

    def end_word(self):
        word, self.word = self.word, None
        if word is None:
            return
        if not self.cmd.words:
            self.cmd.piped, self.pipe_next = self.pipe_next, False
            if word.literal and word.value in ("case", "esac"):
                self.case += 1 if word.value == "case" else -1
        self.cmd.words.append(word)

    def end_command(self):
        self.end_word()
        if self.cmd.words or self.cmd.heredocs:
            self.cmds.append(self.cmd)
            self.cmd = Cmd()


class Shell:
    def __init__(self, text, line=1):
        self.s = text
        self.i = 0
        self.n = len(text)
        self.line = line
        self.pending = []        # here documents waiting for the end of the line
        self.last_quoted = False

    def peek(self, k=0):
        return self.s[self.i + k] if self.i + k < self.n else ""

    def take(self, k=1):
        t = self.s[self.i:self.i + k]
        self.line += t.count("\n")
        self.i += k
        return t

    def parse(self, end=""):
        """Commands up to `end` (")" for a substitution; "" = end of text). Nested ( ) and case patterns do not end it."""
        level = Level()
        while True:
            c = self.peek()
            if c == "":
                if end:
                    raise Unreadable("a substitution is not closed")
                level.end_command()
                return level.cmds
            if c == "\\":
                self.escape(level)
            elif c in " \t\r":
                level.end_word()
                self.take()
            elif c == "\n":
                level.end_word()
                self.take()
                self.read_heredocs()
                level.end_command()
            elif c == "#" and level.word is None:
                while self.peek() not in ("", "\n"):
                    self.take()
            elif c in ";|&":
                self.separator(level)
            elif c in "<>":
                self.redirection(level)
            elif c == "(":
                self.open_paren(level)
            elif c == ")":
                level.end_command()
                self.take()
                if level.depth > 0:
                    level.depth -= 1
                elif level.case <= 0 and end == ")":
                    return level.cmds
            else:
                self.word_part(level.start_word(self.line))

    def escape(self, level):
        if self.peek(1) == "\n":                             # a continuation line
            self.take(2)
            return
        self.take()
        level.start_word(self.line).value += self.take()

    def separator(self, level):
        if self.s.startswith("&>", self.i):
            level.end_word()
            self.take()
            return
        level.end_command()
        if self.s.startswith("||", self.i):
            self.take(2)
        elif self.take() == "|":
            level.pipe_next = True
            if self.peek() == "&":
                self.take()

    def redirection(self, level):
        if level.word is not None and level.word.value.isdigit():
            level.word = None
        level.end_word()
        if self.peek(1) == "(":                              # process substitution
            self.take(2)
            word = level.start_word(self.line)
            word.literal = False
            word.subs.append(self.parse(")"))
        elif self.s.startswith("<<<", self.i):
            self.take(3)
            self.skip_blank()
            word = self.read_word()
            level.cmd.heredocs.append((word.value, word.line))
            for sub in word.subs:
                level.cmds.extend(sub)
        elif self.s.startswith("<<", self.i):
            self.take(2)
            dash = self.peek() == "-"
            if dash:
                self.take()
            self.skip_blank()
            word = self.read_word()
            self.pending.append((word.value, dash, self.last_quoted, level.cmd))
        else:
            operator = self.take()
            while self.peek() and self.peek() in "<>&|":
                operator += self.take()
            self.skip_blank()
            target = self.read_word()                        # the target of a redirection is not an argument
            if operator == "<" and target.value != "/dev/null":
                level.cmd.stdin_file = True
            for sub in target.subs:
                level.cmds.extend(sub)

    def open_paren(self, level):
        word = level.word
        if self.peek(1) == "(" and word is None:             # (( arithmetic ))
            self.skip_balanced()
        elif word is not None and word.value.endswith("="):  # name=( ... )
            self.take()
            array = Cmd()
            array.words = [w for x in self.parse(")") for w in x.words]
            word.literal = False
            word.array = array
            word.subs.append([array] if array.words else [])  # the elements are read like a command
            level.end_word()
        elif not self.function_definition(level):
            level.end_command()
            self.take()
            level.depth += 1

    def function_definition(self, level):
        """`name()` or `function name()`: a marker command with the name."""
        words = level.cmd.words
        if level.word is None and not (len(words) == 1 or (len(words) == 2 and words[0].value == "function")):
            return False
        save, saveline = self.i, self.line
        self.take()
        self.skip_blank()
        if self.peek() != ")":
            self.i, self.line = save, saveline
            return False
        self.take()
        level.end_word()
        marker = Cmd()
        marker.func = level.cmd.words[-1].value
        level.cmds.append(marker)
        level.cmd = Cmd()
        return True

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
            self.quoted(w)
        elif c == "$":
            self.dollar(w, False)
        elif c == "`":
            self.backtick(w)
        else:
            w.value += self.take()

    def quoted(self, w):
        while True:
            c = self.peek()
            if c == "":
                raise Unreadable('a " is not closed')
            if c == '"':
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
            self.ansi_quoted(w)
        elif nxt == "(":
            w.literal = False
            start = self.i
            if self.peek(2) == "(":
                self.take()
                self.skip_balanced()
                w.value += self.s[start:self.i]
                return
            self.take(2)
            w.subs.append(self.parse(")"))
            w.value += self.s[start:self.i]
        elif nxt == "{":
            self.braced(w, in_quotes)
        else:
            w.value += self.take()
            if re.match(r"[A-Za-z0-9_@*#?!$-]", self.peek() or " "):
                w.literal = False

    def ansi_quoted(self, w):
        self.take(2)
        while self.peek() != "'":
            if self.peek() == "":
                raise Unreadable("a $' is not closed")
            if self.peek() == "\\":
                w.value += self.take()
            w.value += self.take()
        self.take()

    def braced(self, w, in_quotes):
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
                self.quoted(w)
                w.value += '"'
            elif c == "$" and self.peek(1) in "({":
                self.dollar(w, in_quotes)
            elif c == "`":
                self.backtick(w)
            else:
                depth += {"{": 1, "}": -1}.get(c, 0)
                w.value += self.take()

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
            if not quoted:
                cmd.extra.extend(substitutions(text, line))


def substitutions(text, line):
    """The `$(...)` and backticks in the body of an unquoted here document: they run where the document is written."""
    done = 0
    for m in re.finditer(r"(?<!\\)(\$\((?!\()|`)", text):
        if m.start() < done:
            continue
        reader = Shell(text[m.start():], line + text[:m.start()].count("\n"))
        word = Word(reader.line)
        if m.group(1) == "`":
            if "`" not in text[m.end():]:
                continue
            reader.backtick(word)
        else:
            reader.dollar(word, True)
        done = m.start() + reader.i
        command = Cmd()
        command.words = [word]
        yield command


def parse(text, line=1):
    return Shell(text, line).parse()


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
    for k, marker in enumerate(cmds):
        if marker.func is None:
            continue
        body, depth, started = [], 0, False
        for d in cmds[k + 1:]:
            if d.func is not None and not started:
                break
            kept = []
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
                kept.append(w)
            if kept:
                body.append((kept, d))
            if depth <= 0:
                break
        yield marker.func, body


# ───────── program names ─────────
ASSIGN = re.compile(r"^([A-Za-z_]\w*)\+?=(.*)$", re.S)
LONE = re.compile(r"\$([A-Za-z_]\w*|[@*#]|\d)|\$\{([A-Za-z_]\w*|[@*]|\d+)(\[[^]]*\])?(:?[-+=?][^}]*)?\}")
PROGRAM_VALUE = re.compile(r"incus|\$\{HS_\w*INCUS(:?-[^}]*)?\}|\$\{\w+:?-(\S*/)?incus\}|\$\(command -v incus\)|\S*/bin/incus")


def lone(value):
    """The name when the word is one expansion and nothing else, else None."""
    m = LONE.fullmatch(value)
    return (m.group(1) or m.group(2)) if m else None


def many_words(w):
    """An expansion that may stand for any number of words."""
    return not w.literal and (w.value in ("$@", "$*") or re.fullmatch(r"\$\{(@|\*|\w+\[[@*]\])[^}]*\}", w.value) is not None)


class Forward:
    """A function whose body is `local ...; shift [n]; program [words] "$@"`."""

    def __init__(self, target, prefix, shifted, params, command):
        self.target = target     # the word of the program, or of the function it hands on to
        self.prefix = prefix     # the words before "$@"
        self.shifted = shifted   # arguments of the caller that "$@" no longer holds
        self.params = params     # local name -> index of the caller's argument it holds
        self.command = command

    def expand(self, args):
        """(the words after the program for a call with `args`, None) or (None, why it cannot be told)."""
        taken = max([self.shifted] + [k + 1 for k in self.params.values()])
        if any(many_words(w) for w in args[:taken]):
            return None, "the call passes several words where the function takes one"
        return [self.substitute(w, args) for w in self.prefix] + args[self.shifted:], None

    def substitute(self, word, args):
        value, literal = word.value, word.literal
        for name, k in self.params.items():
            pattern = r"\$(%s(?!\w)|\{%s\})" % (name, name)
            if re.search(pattern, value):
                given = args[k] if k < len(args) else Word(word.line)
                value = re.sub(pattern, lambda _, g=given: g.value, value)
                literal = given.literal
        out = Word(word.line, value, literal)
        out.opaque = word.opaque
        return out


def forwards(body, names):
    """The Forward of a function body ([(words, command)]), else None."""
    shifted, params = 0, {}
    for words, _ in body[:-1]:
        head = words[0].value
        if head == "local":
            for w in words[1:]:
                m = ASSIGN.match(w.value)
                position = re.fullmatch(r"\$\{?([1-9])\}?", m.group(2)) if m else None
                if position:
                    params[m.group(1)] = shifted + int(position.group(1)) - 1
        elif head == "shift" and len(words) == 1:
            shifted += 1
        elif head == "shift" and len(words) == 2 and words[1].value.isdigit():
            shifted += int(words[1].value)
        else:
            return None
    if not body:
        return None
    words, command = body[-1]
    if words[-1].value != "$@":
        return None
    for k, w in enumerate(words[:-1]):
        if names.is_program(w) or w.value in names.functions:
            return Forward(w, words[k + 1:-1], shifted, params, command)
    return None


class Names:
    def __init__(self):
        self.variables = set()   # variables whose value is the incus program
        self.functions = {}      # name -> Forward
        self.scripts = set()     # variables a shell of the host later runs with -c "$name"
        self.values = {}         # name -> {file -> [text assigned]}

    def is_program(self, w):
        v = w.value
        if v == "incus" or v.endswith("/bin/incus"):
            return True
        if re.fullmatch(r"\$\{HS_\w*INCUS(:?-[^}]*)?\}", v) or re.fullmatch(r"\$\{\w+:?-(\S*/)?incus\}", v):
            return True
        m = re.fullmatch(r"\$(\w+)|\$\{(\w+)(:?-[^}]*)?\}|\$\{(\w+)\[@\]\}", v)
        if not m:
            return False
        name = m.group(1) or m.group(2)
        return name in self.variables if name else m.group(4) + "[]" in self.variables

    def call(self, w, args):
        """When `w` names the program or a function that hands on to it: (the words after the program, why they cannot be told)."""
        if self.is_program(w):
            return args, None
        if not (w.literal and w.value in self.functions):
            return None
        seen = set()
        while w.value in self.functions and not self.is_program(w) and w.value not in seen:
            seen.add(w.value)
            forward = self.functions[w.value]
            args, why = forward.expand(args)
            if why:
                return None, why
            w = forward.target
        return args, None

    def host_words(self, words):
        """The words that belong to this host: all up to the `exec` of the program."""
        for k, w in enumerate(words):
            called = self.call(w, words[k + 1:])
            if called and called[0] and operands(called[0]) and operands(called[0])[0].value == "exec":
                return words[:k + 1]
        return words

    def assigned(self, name, path):
        """The texts assigned to `name` in this file, else in any file."""
        files = self.values.get(name, {})
        return files.get(path) or [v for texts in files.values() for v in texts]

    def collect(self, trees):
        """First pass over all shell files [(path, commands)], until nothing new is found."""
        for path, cmds in trees:
            for c in walk(cmds):
                for w in c.words:
                    m = ASSIGN.match(w.value)
                    if m and w.array is None:
                        self.values.setdefault(m.group(1), {}).setdefault(path, []).append(m.group(2))
                for name in set_at_run_time(c.words):
                    self.values.setdefault(name, {}).setdefault(path, []).append(None)
        before = None
        while before != (len(self.variables), len(self.functions), len(self.scripts)):
            before = (len(self.variables), len(self.functions), len(self.scripts))
            for _, cmds in trees:
                for c in walk(cmds):
                    self.collect_variables(c)
                    self.collect_scripts(c)
                for name, body in function_bodies(cmds):
                    forward = forwards(body, self)
                    if forward is not None:
                        self.functions[name] = forward

    def collect_variables(self, c):
        for w in c.words:
            m = ASSIGN.match(w.value)
            if not m:
                continue
            if w.array is not None:
                if len(w.array.words) == 1 and self.is_program(w.array.words[0]):
                    self.variables.add(m.group(1) + "[]")
            elif PROGRAM_VALUE.fullmatch(m.group(2)) or (lone(m.group(2)) and self.is_program(Word(w.line, m.group(2)))):
                self.variables.add(m.group(1))

    def collect_scripts(self, c):
        words = self.host_words(c.words)
        for k, w in enumerate(words):
            if w.value in SHELLS:
                code = dash_c(words, k)
                if code is not None and lone(code.value):
                    self.scripts.add(lone(code.value))


def set_at_run_time(words):
    """The variables a command fills with something that is not in the code: read, mapfile, printf -v, for."""
    for k, w in enumerate(words):
        if w.value in ("read", "mapfile", "readarray"):
            return [x.value for x in words[k + 1:] if re.fullmatch(r"[A-Za-z_]\w*", x.value)]
        if w.value == "printf" and k + 2 < len(words) and words[k + 1].value == "-v":
            return [words[k + 2].value]
    if len(words) > 1 and words[0].value == "for":
        return [words[1].value]
    return []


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
def operands(words, with_value=frozenset(VALUE_OPTIONS)):
    """The words from the next operand on, options skipped."""
    k = 0
    while k < len(words) and words[k].value.startswith("-") and words[k].value != "--":
        k += 2 if words[k].value in with_value else 1
    return words[k:]


def classify(args):
    """(kind, text) for the words after the program, or None when they change nothing. `exec` is judged by inside the instance."""
    rest = operands(args)
    if not rest:
        return None
    if not rest[0].literal:
        return "dynamic", rest[0].value
    verb = rest[0].value
    if verb in TOP:
        return "change", verb
    if verb == "query":
        return classify_query(rest)
    if verb in GROUPS:
        return classify_group(rest, GROUPS[verb])
    return None


def classify_query(rest):
    for k, w in enumerate(rest[1:], 1):
        m = re.fullmatch(r"(?:-X|--request)(?:=?(.+))?", w.value)
        if m:
            method = m.group(1) or (rest[k + 1].value if k + 1 < len(rest) else "")
            if method.upper() in METHODS:
                return "change", "query -X " + method
            if method.upper() != "GET":
                return "dynamic", "query -X " + method
    return None


def classify_group(rest, node):
    path = [rest[0].value]
    while node is not None:
        rest = operands(rest[1:])
        if not rest:
            return None
        verb = rest[0].value
        path.append(verb)
        if not rest[0].literal:
            return "dynamic", " ".join(path)
        if verb not in node:
            return None
        node = None if isinstance(node, set) else node[verb]
    if path[0] == "config" and path[-1] in ("set", "unset"):
        # an instance name has no dot: `config set core.https_address ...` is a setting of the server
        target = operands(rest[1:])
        if target and target[0].literal and "." in target[0].value.split("=")[0]:
            return None
    return "change", " ".join(path)


def inside_command(args):
    """The command of the words after `exec`: what follows `--`, else what follows the instance."""
    for k, w in enumerate(args):
        if w.value == "--":
            return args[k + 1:]
    rest = operands(args, EXEC_VALUE_OPTIONS)
    return operands(rest[1:], EXEC_VALUE_OPTIONS)


def unwrapped(words):
    """The command without the words that only run another one (`timeout 5`, `env A=1`, `nohup`, `A=1`)."""
    while words:
        if ASSIGN.match(words[0].value):
            words = words[1:]
        elif os.path.basename(words[0].value) in WRAPPERS:
            skip_duration = os.path.basename(words[0].value) == "timeout"
            words = operands(words[1:])
            words = words[1:] if skip_duration else words
        else:
            break
    return words


def stops(words):
    """The text when this command, run inside an instance, stops or reboots it."""
    head = os.path.basename(words[0].value)
    if head in STOP_INSIDE:
        return head
    if head == "systemctl":
        for w in words[1:]:
            if w.value in STOP_INSIDE | {"kexec"}:
                return "systemctl " + w.value
    return None


# ───────── scanning ─────────
class Scan:
    def __init__(self, names):
        self.names = names
        self.found = {}          # (file, line, kind, what) -> locked
        self.path = ""

    def add(self, line, kind, what, locked=False):
        key = (self.path, line, kind, what)
        self.found[key] = self.found.get(key, True) and locked

    # ── commands of the host ──
    def commands(self, cmds, locked=False):
        forwarding = set()       # the commands of forwarding functions: their calls are judged instead
        for _, body in function_bodies(cmds):
            forward = forwards(body, self.names)
            if forward is not None:
                forwarding.add(id(forward.command))
        self.run(cmds, locked, forwarding)

    def run(self, cmds, locked, forwarding):
        for c in cmds:
            self.command(c, locked, id(c) in forwarding)
            for w in c.words:
                for sub in w.subs:                           # a substitution runs before the command: no lock from it
                    self.run(sub, locked, forwarding)
            self.run(c.extra, locked, forwarding)

    def command(self, c, locked, is_forwarding):
        words, held = c.words, locked
        host_end = len(words)
        for k, w in enumerate(words[:]):
            if k >= host_end:
                break
            if w.value in LOCKERS or (os.path.basename(w.value) == "ilock.sh" and k + 1 < len(words) and words[k + 1].value == "run"):
                held = True
            if not is_forwarding and self.program_word(c, k, held):
                host_end = k + 1                             # what follows runs inside the instance
            self.host_code(words, k, held)
        shell = next((k for k, w in enumerate(words[:host_end]) if os.path.basename(w.value) in SHELLS), None)
        if shell is not None and host_end == len(words) and dash_c(words, shell) is None:
            for body, line in c.heredocs:
                self.text(body, line, held)

    def program_word(self, c, k, held):
        """Judges words[k] when it calls the program; True when it is an `exec`."""
        word = c.words[k]
        called = self.names.call(word, c.words[k + 1:])
        if called is None:
            return False
        args, why = called
        if why:
            self.add(word.line, "unreadable", why, held)
            return False
        if not args and any(x.value == "xargs" for x in c.words[:k]):
            self.add(word.line, "dynamic", "xargs: the subcommand comes from its input", held)
        hit = classify(args)
        if hit:
            self.add(word.line, *hit, held)
        rest = operands(args)
        if rest and rest[0].value == "exec":
            self.inside(inside_command(rest[1:]), word.line, c, held)
            return True
        return False

    def host_code(self, words, k, held):
        """Text that words[k] makes a shell of the host run."""
        v = words[k].value
        code = []
        if v in SHELLS:
            arg = dash_c(words, k)
            code = [arg] if arg is not None else []
        elif k == 0 and v == "eval":
            code = words[1:]
        elif k == 0 and v == "trap" and len(words) > 1:
            code = [words[1]]
        for arg in code:
            self.text(arg.value, arg.line, held)
        m = ASSIGN.match(v)
        if m and m.group(1) in self.names.scripts and words[k].array is None:
            self.text(m.group(2), words[k].line, False)

    def text(self, text, line, locked):
        try:
            self.commands(parse(text, line), locked)
        except Unreadable as e:
            self.add(line, "unreadable", str(e))

    # ── what the host hands into an instance ──
    def inside(self, words, line, cmd, locked, seen=frozenset()):
        """A command run inside an instance. `cmd` is the host's command (or the one inside the snippet) that feeds its input."""
        words = unwrapped(words)
        if not words:
            return
        head = words[0]
        if head.opaque or (not head.literal and lone(head.value)):
            self.spliced(head, line, cmd, locked, seen)
            return
        what = stops(words)
        if what:
            self.add(line, "exec-stop", what, locked)
        elif os.path.basename(head.value) in SHELLS:
            self.inside_shell(words, line, cmd, locked, seen)

    def inside_shell(self, words, line, cmd, locked, seen):
        code = dash_c(words, 0)
        if code is not None:
            if code.opaque:
                self.add(line, "unreadable", "the code of a shell inside an instance: " + code.value, locked)
            else:
                self.inside_text(code.value, line, locked, seen)
        elif cmd is not None and cmd.heredocs:
            for body, at in cmd.heredocs:
                self.inside_text(body, at, locked, seen)
        elif cmd is not None and (cmd.piped or cmd.stdin_file):
            script = [w for w in words[1:] if not w.value.startswith("-")]
            if os.path.basename(words[0].value) in ("su", "runuser") or not script or "-s" in [w.value for w in words]:
                self.add(line, "unreadable", "a shell inside an instance takes its code from a pipe or a file", locked)

    def inside_text(self, text, line, locked, seen, local=None):
        """Shell code run inside an instance."""
        if lone(text.strip()):
            self.variable(lone(text.strip()), line, locked, seen, local or {})
            return
        try:
            cmds = parse(text, line)
        except Unreadable as e:
            self.add(line, "unreadable", "the code of a shell inside an instance: %s" % e, locked)
            return
        own = {}
        for c in walk(cmds):
            for w in c.words:
                m = ASSIGN.match(w.value)
                if m:
                    own.setdefault(m.group(1), []).append(m.group(2))
        for c in walk(cmds):
            words = unwrapped(c.words)
            if len(words) == 1 and not words[0].literal and lone(words[0].value):
                self.variable(lone(words[0].value), line, locked, seen, own)     # code put in by name
            elif words and not lone(words[0].value):
                self.inside(words, words[0].line, c, locked, seen)

    def spliced(self, head, line, cmd, locked, seen):
        """A command inside an instance whose first word is not written out."""
        if head.opaque:
            self.add(line, "unreadable", "a command inside an instance: " + head.value, locked)
        else:
            self.variable(lone(head.value), line, locked, seen, {})

    def variable(self, name, line, locked, seen, local):
        """Code or a command taken from a variable: every text assigned to it is read."""
        if name in seen:
            return
        texts = local.get(name) or self.names.assigned(name, self.path)
        if name in ("@", "*", "#") or name.isdigit() or not texts:
            self.add(line, "unreadable", "a command inside an instance from $" + name, locked)
            return
        for text in texts:
            if text is None or text.startswith("$("):
                self.add(line, "unreadable", "a command inside an instance from $" + name, locked)
            elif text.strip():
                self.inside_text(text, line, locked, seen | {name}, local)

    # ── Nix ──
    def nix(self, source):
        for body, line in nix_code(source):
            self.text(body, line, False)


# ───────── Python ─────────
SHELL_CALLS = {"system", "popen", "getoutput", "getstatusoutput"}
COPIES = {"list", "tuple", "split", "copy"}


def called_name(node):
    f = node.func
    return f.id if isinstance(f, ast.Name) else f.attr if isinstance(f, ast.Attribute) else ""


def target_name(node):
    return node.id if isinstance(node, ast.Name) else node.attr if isinstance(node, ast.Attribute) else None


class Python:
    """One Python file: which expressions are the program, and the commands and requests made with them."""

    def __init__(self, scan, tree, source):
        self.scan = scan
        self.tree = tree
        self.talks_to_incus = "incus/unix.socket" in source
        self.functions = set()   # functions that return the program
        self.variables = {}      # variable or attribute -> the words after the program it holds
        self.strings = self.constants()
        self.collect()

    def constants(self):
        out = {}
        for node in ast.walk(self.tree):
            if isinstance(node, ast.Assign) and isinstance(node.value, ast.Constant) and isinstance(node.value.value, str):
                for t in node.targets:
                    if target_name(t):
                        out[target_name(t)] = node.value.value
        return out

    def word(self, node):
        text = None
        if isinstance(node, ast.Constant) and isinstance(node.value, str):
            text = node.value
        elif isinstance(node, ast.Name) and node.id in self.strings:
            text = self.strings[node.id]
        if text is not None:
            return Word(node.lineno, text)
        w = Word(node.lineno, "<%s>" % ast.unparse(node), False)
        w.opaque = True
        return w

    def words(self, node):
        if isinstance(node, (ast.List, ast.Tuple)):
            return [self.word(e) for e in node.elts]
        return [self.word(node)]

    def program(self, node):
        """The words after the program that an expression starts with, or None when it does not start with the program."""
        if isinstance(node, ast.Constant):
            v = node.value
            return [] if isinstance(v, str) and (v == "incus" or v.endswith("/bin/incus")) else None
        if isinstance(node, (ast.Name, ast.Attribute)):
            return self.variables.get(target_name(node))
        if isinstance(node, ast.Starred):
            return self.program(node.value)
        if isinstance(node, (ast.List, ast.Tuple)):
            head = self.program(node.elts[0]) if node.elts else None
            return None if head is None else head + [self.word(e) for e in node.elts[1:]]
        if isinstance(node, ast.BinOp) and isinstance(node.op, ast.Add):
            left = self.program(node.left)
            return None if left is None else left + self.words(node.right)
        if isinstance(node, ast.Call):
            if called_name(node) in self.functions or "HS_INCUS" in ast.dump(node):
                return []
            if called_name(node) in COPIES:
                inner = node.args[:1] or ([node.func.value] if isinstance(node.func, ast.Attribute) else [])
                return self.program(inner[0]) if inner else None
            return None
        if isinstance(node, (ast.BoolOp, ast.IfExp, ast.Subscript)) and "HS_INCUS" in ast.dump(node):
            return []
        return None

    def assignments(self):
        """(name, value) of every assignment and every default of a parameter."""
        for node in ast.walk(self.tree):
            if isinstance(node, (ast.Assign, ast.AnnAssign)) and node.value is not None:
                for t in node.targets if isinstance(node, ast.Assign) else [node.target]:
                    if target_name(t):
                        yield target_name(t), node.value
            elif isinstance(node, ast.arguments):
                positional = node.posonlyargs + node.args
                yield from ((a.arg, d) for a, d in zip(positional[len(positional) - len(node.defaults):], node.defaults))
                yield from ((a.arg, d) for a, d in zip(node.kwonlyargs, node.kw_defaults) if d is not None)

    def collect(self):
        before = None
        while before != (len(self.functions), len(self.variables)):
            before = (len(self.functions), len(self.variables))
            for node in ast.walk(self.tree):
                if isinstance(node, ast.FunctionDef):
                    if any(isinstance(r, ast.Return) and r.value is not None and self.program(r.value) == []
                           for r in ast.walk(node)):
                        self.functions.add(node.name)
            for name, value in self.assignments():
                words = self.program(value)
                if words is not None and name not in self.variables:
                    self.variables[name] = words

    def command(self, args, line):
        """Judges the words after the program."""
        hit = classify(args)
        if hit:
            self.scan.add(line, *hit)
        rest = operands(args)
        if rest and rest[0].value == "exec":
            self.scan.inside(inside_command(rest[1:]), line, None, False)

    def check(self):
        formatted = {id(n.right) for n in ast.walk(self.tree) if isinstance(n, ast.BinOp) and isinstance(n.op, ast.Mod)}
        for node in ast.walk(self.tree):
            if isinstance(node, (ast.List, ast.Tuple)) and id(node) not in formatted:      # the values of "..." % (a, b) are no command
                self.check_list(node)
            elif isinstance(node, ast.BinOp) and isinstance(node.op, ast.Add):
                if not isinstance(node.left, (ast.List, ast.Tuple)) and self.program(node.left) is not None:
                    self.command(self.program(node), node.lineno)
            elif isinstance(node, ast.AugAssign) and isinstance(node.op, ast.Add):
                self.extension(node.target, self.words(node.value), node.lineno)
            elif isinstance(node, ast.Call):
                self.check_call(node)

    def check_list(self, node):
        words = self.program(node)
        if words is not None:
            self.command(words, node.lineno)
            return
        values = [self.word(e) for e in node.elts]
        for k, w in enumerate(values):
            if os.path.basename(w.value) in SHELLS:
                code = dash_c(values, k)
                if code is not None and not code.opaque:
                    self.scan.text(code.value, code.line, False)

    def extension(self, target, added, line):
        """`cmd += [...]`, `cmd.extend(...)`, `cmd.append(...)` on a list that starts with the program."""
        base = self.variables.get(target_name(target))
        if base is not None and added:
            self.command(base + added, line)

    def check_call(self, node):
        name = called_name(node)
        if name in ("append", "extend") and isinstance(node.func, ast.Attribute) and node.args:
            added = self.words(node.args[0]) if name == "extend" else [self.word(node.args[0])]
            self.extension(node.func.value, added, node.lineno)
        shell = any(k.arg == "shell" and getattr(k.value, "value", False) is True for k in node.keywords)
        if shell or name in SHELL_CALLS:
            self.shell_call(node)
        self.request(node)

    def render(self, node):
        """The text of an expression, with $... where a part is not known; None when nothing of its shape is known."""
        if node is None:
            return None
        if self.program(node) == []:
            return "incus"
        if isinstance(node, ast.Constant):
            return node.value if isinstance(node.value, str) else None
        if isinstance(node, ast.Name):
            return self.strings.get(node.id)
        if isinstance(node, ast.JoinedStr):
            return "".join(self.render(p.value) or "$value" if isinstance(p, ast.FormattedValue) else p.value for p in node.values)
        if isinstance(node, ast.BinOp) and isinstance(node.op, ast.Add):
            left, right = self.render(node.left), self.render(node.right)
            return None if left is None and right is None else (left or "$value") + (right or "$value")
        if isinstance(node, ast.BinOp) and isinstance(node.op, ast.Mod):
            left = self.render(node.left)
            return None if left is None else re.sub(r"%[sdr]", "$value", left)
        if isinstance(node, ast.Call) and called_name(node) == "format" and isinstance(node.func, ast.Attribute):
            left = self.render(node.func.value)
            return None if left is None else re.sub(r"\{[^}]*\}", "$value", left)
        return None

    def shell_call(self, node):
        command = node.args[0] if node.args else next((k.value for k in node.keywords if k.arg in ("args", "cmd", "command")), None)
        if command is None:
            return
        text = self.render(command)
        if text is None:
            self.scan.add(node.lineno, "unreadable", "a command for a shell: " + ast.unparse(command))
        else:
            self.scan.text(text, node.lineno, False)

    def request(self, node):
        """A call with an HTTP method and a URL of the API: PUT, PATCH, DELETE on an instance; POST that makes, moves, snapshots or
        rebuilds one (exec, console and files work inside it, like the commands of the same name). A URL or method that is not written
        out counts in a file that names the Incus socket."""
        keywords = {k.arg: k.value for k in node.keywords}
        url = keywords.get("url") or keywords.get("path")
        method = keywords.get("method")
        if method is None:
            at = next((k for k, a in enumerate(node.args[:-1]) if isinstance(a, ast.Constant) and a.value in METHODS), None)
            if at is None:
                return
            method, url = node.args[at], node.args[at + 1]
        elif url is None:
            url = next((a for a in node.args if "/" in (self.render(a) or "")), node.args[0] if node.args else None)
        verb = self.render(method)
        if url is None or (verb is not None and verb.upper() not in METHODS):
            return
        self.judge_request(node.lineno, verb, url)

    def judge_request(self, line, verb, url):
        text = self.render(url)
        if text is None or "/1.0" not in text:
            unknown = text is None or text.startswith("$value")
            if unknown and self.talks_to_incus:
                self.scan.add(line, "unreadable", "a request to the API: %s %s" % (verb or "?", ast.unparse(url)))
            return
        parts = text[text.index("/1.0"):].split("?")[0].strip("/").split("/")
        if parts[:2] != ["1.0", "instances"]:
            return
        if verb is None:
            self.scan.add(line, "unreadable", "a request to the API with a method that is not written out: " + text)
        elif verb.upper() != "POST" or len(parts) <= 3 or parts[3] in ("snapshots", "rebuild"):
            self.scan.add(line, "socket", verb.upper() + " " + text.replace("$value", "%s"))


# ───────── Nix ─────────
NIX_CODE = re.compile(r"(?:\b(?:script|preStart|postStart|preStop|postStop|reload|Exec[A-Za-z]+|text)\s*=\s*(?:lib\.\w+\s+[\w.]+\s+)?"
                      r"|\bwriteShell(?:Script|ScriptBin)\s+\"[^\"]*\"\s+)(''|\")")


def nix_string(source, j, quote):
    """The text of the Nix string that starts at j; an interpolation becomes ${NIX}."""
    out = []
    while j < len(source):
        if source.startswith("${", j):                       # it may hold quotes of its own
            depth, k = 0, j + 1
            while k < len(source):
                depth += {"{": 1, "}": -1}.get(source[k], 0)
                if depth == 0:
                    break
                k += 1
            out.append("${NIX}")
            j = k + 1
        elif quote == "''" and source.startswith("''", j):
            nxt = source[j + 2:j + 3]
            if nxt not in ("$", "'", "\\"):
                break
            out.append({"$": "$", "'": "''"}.get(nxt, source[j + 3:j + 4]))
            j += 4 if nxt == "\\" else 3
        elif quote == '"' and source[j] == "\\":
            out.append(source[j + 1])
            j += 2
        elif quote == '"' and source[j] == '"':
            break
        else:
            out.append(source[j])
            j += 1
    return "".join(out)


def nix_code(source):
    """(shell text, line) of every unit script, Exec line and written shell script of a Nix file."""
    for m in NIX_CODE.finditer(source):
        text = nix_string(source, m.end(), m.group(1))
        if m.group(0).startswith("text") and not text.lstrip().startswith("#!"):
            continue
        yield text, source.count("\n", 0, m.end()) + 1


# ───────── files ─────────
class Source:
    """One file: its text, and its commands (shell) or syntax tree (Python); `error` when it could not be read to its end."""

    def __init__(self, rel, full, kind):
        self.rel, self.kind = rel, kind
        with open(full, encoding="utf-8", errors="replace") as f:
            self.text = f.read().replace("\r\n", "\n")
        self.tree, self.error = None, None
        try:
            if kind == "sh":
                self.tree = parse(self.text)
            elif kind == "py":
                self.tree = ast.parse(self.text)
        except (Unreadable, RecursionError) as e:
            self.error = (1, str(e))
        except SyntaxError as e:
            self.error = (e.lineno or 1, "not valid Python")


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


def files_under(root, path):
    full = os.path.join(root, path)
    if os.path.isfile(full):
        found = [full]
    else:
        found = sorted(os.path.join(d, f) for d, _, fs in os.walk(full) for f in fs)
    for f in found:
        if kind_of(f):
            yield os.path.relpath(f, root).replace(os.sep, "/"), f


DEV_PATH = re.compile(r"(?:^|[=/}])(scripts/dev/[\w.-]+)$")


def dev_named(source):
    """The files of scripts/dev a file names as a path (a word or a Python text that ends in it; text with blanks is prose),
    and for a file of scripts/dev the modules beside it that it imports."""
    texts, modules = [], []
    if source.error is None and source.kind == "sh":
        texts = [w.value for c in walk(source.tree) for w in c.words]
    elif source.error is None and source.kind == "py":
        for node in ast.walk(source.tree):
            if isinstance(node, ast.Constant) and isinstance(node.value, str):
                texts.append(node.value)
            elif isinstance(node, ast.Import):
                modules += [a.name for a in node.names]
            elif isinstance(node, ast.ImportFrom) and node.module:
                modules.append(node.module)
    elif source.kind == "nix":
        for body, line in nix_code(source.text):
            try:
                texts += [w.value for c in walk(parse(body, line)) for w in c.words]
            except Unreadable:
                pass                                         # reported when the file is scanned
    for text in texts:
        m = DEV_PATH.search(text)
        if m and not re.search(r"\s", text):
            yield m.group(1)
    if source.rel.startswith("scripts/dev/"):
        yield from ("scripts/dev/%s.py" % m for m in modules)


def server_code(root):
    """The code that runs on a server."""
    sources = {}
    for top in ("scripts", "capabilities", "configuration.nix"):
        for rel, full in files_under(root, top):
            if rel.startswith("scripts/dev/") or (rel.startswith("capabilities/") and not rel.endswith(".nix")):
                continue
            sources[rel] = Source(rel, full, kind_of(full))
    queue = list(sources.values())
    while queue:
        for rel in dev_named(queue.pop()):
            full = os.path.join(root, rel)
            if rel not in sources and os.path.isfile(full) and kind_of(full):
                sources[rel] = Source(rel, full, kind_of(full))
                queue.append(sources[rel])
    return [sources[rel] for rel in sorted(sources)]


def given_code(root, paths):
    sources = []
    for path in paths:
        if not os.path.exists(os.path.join(root, path)):
            sys.exit("instance_lock_scan: no such path: " + os.path.join(root, path))
        sources += [Source(rel, full, kind_of(full)) for rel, full in files_under(root, path)]
    return sources


def scan(root, paths):
    sources = given_code(root, paths) if paths else server_code(root)
    names = Names()
    names.collect([(s.rel, s.tree) for s in sources if s.kind == "sh" and s.error is None])
    result = Scan(names)
    for s in sources:
        result.path = s.rel
        if s.error is not None:
            result.add(s.error[0], "unreadable", "the file: " + s.error[1])
        elif s.kind == "sh":
            result.commands(s.tree)
        elif s.kind == "py":
            Python(result, s.tree, s.text).check()
        else:
            result.nix(s.text)
    return result.found, names, sources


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
    found, names, sources = scan(root, paths)
    unlocked = 0
    for (path, line, kind, what), locked in sorted(found.items()):
        unlocked += not locked
        if everything or not locked:
            print("%s:%d\t%s\t%s\t%s" % (path, line, kind, " ".join(what.split()), "locked" if locked else "unlocked"))
    dev = [s.rel for s in sources if s.rel.startswith("scripts/dev/")] if not paths else []
    print("%d file(s) read%s, %d finding(s), %d not locked; program names: variables %s; functions %s" % (
        len(sources), " (of scripts/dev: %s)" % " ".join(dev) if dev else "", len(found), unlocked,
        " ".join(sorted(names.variables)) or "-", " ".join(sorted(names.functions)) or "-"))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
