#!/usr/bin/env python3
"""Lists the commands that change an Incus instance and are not run through `ilock` (#1339), as far as the text of the code shows them (see
"cannot see" below). Developer tool, not an `hs` command.

  instance_lock_scan.py [--root DIR] [--all] [PATH...]

Without PATH it reads the code of DIR (default: this repository) that runs on a server: scripts/ without scripts/dev,
capabilities/**/*.nix, configuration.nix, and every file of scripts/dev that this code names as a path to run or look for (followed on
through those files; a name that cannot be told, like "$here/dev/$x", is unreadable). With PATH (files or folders, relative to DIR or
absolute) it reads those instead (other repositories, the self-test).
The rule (owner, hobnix/core#1339): the lock covers the changes made from outside an instance. A command run inside an instance is no
change, except a reboot or shutdown written out in Hobnix's own code.
Output, one line per finding: <file>:<line> TAB <kind> TAB <what> TAB <locked|unlocked>. Only unlocked ones unless --all.
Kinds: change (a change word), dynamic (the subcommand is not written out), socket (a changing request to the API), exec-stop (a written-out
reboot or shutdown inside an instance), unreadable ("cannot be read, rewrite it": a form the scanner does not follow that could run the
program or hide a stop; also a file that could not be read to its end).
What an instance is handed and cannot be read is no finding. With --all it is listed after them as <file>:<line> TAB outside-rule TAB
<what> TAB -, and the last line counts it.
This version only reports: the exit status is 0 whatever it finds (2: wrong call). There is no allow list and no ignore comment (ADR 0035):
what counts as a change is the definition below.

How it reads: a small shell reader splits the code into commands and words, so printed text ("incus restart x" in one quoted word) is data.
It does not follow unusual forms. It refuses them, so that the code is rewritten.
Followed: `$(...)`, backticks, `bash|sh|su -c STRING` and a variable later run with `bash -c "$name"`. The program names are not listed
here: a first pass collects every variable that holds the incus program and every function whose whole body hands "$@" on to it (or to such
a function), with words before "$@". Inside an instance: the command, the text of `-c`, and a here document or here string.
A checked program (see checked()) is a function that runs the program only after `ilock_require "$@"` (`ict`): it and its calls are no
finding (--all lists them as locked), except for a stop in what an instance reads from its input, which that check cannot see.
The parts of the check (CHECK_PARTS) live in their library files: a definition, alias or `unset -f` of one anywhere else is refused.
`systemctl` that starts, stops or restarts incus.service, incus.socket or incus-startup.service is a change. Seen: a unit written out, as
a pattern, or in what the code assigns to the variables, arrays and `for` items it names (in Python: a list that starts with systemctl,
with written-out units). Not seen: a unit read from a file or taken from a parameter. So `hs unlock`'s loop over /etc/hs/unlock-units,
which holds incus.service, gives no finding at that line.
Of `storage volume`, an instance's own disk (container/<name>, virtual-machine/<name>) counts; a volume word whose type is not written
out is `dynamic`, also for a share's volume: through `ict`, which sees the expanded word, it is locked like every call of it.
Refused when it mentions the program: `eval`, `trap` (also through variables that are their whole code) and a here document fed to a shell
of the host. Refused wherever it stands: an assignment whose value begins with the program and goes on (`x="incus stop"`). A function that hands its arguments on in another form (more than one command, `shift`, `local`, "${@:N}") is not followed:
where they can be the subcommand it shows as `dynamic` at its definition.
Python: refused are a command built with `+` or extended later, a program list handed to a shell and every `shell=True` or os.system call
whose text is not a constant free of the program, and a URL of the API that is not a constant, f-string or % format.
A stop inside an instance may also be written where the command is not: a variable, an array, a default, a pipe, or the arguments of a
function that passes its own into an instance. None of this is followed. It is refused when one of the words reboot, poweroff, halt,
shutdown or kexec stands in the command's own words, in what is assigned to the variables they name, or in the call of such a function.

What it cannot see: a program name built at run time or taken from a parameter; code built as text at run time that does not name the
program, run by `eval`, `trap`, `... | bash` or `bash -c "$text"` (`eval "$(build)"`: no scan of the text can see it); a command kept in a
variable that does not begin with the program (`x="timeout 5 incus stop"`, then `$x`) or is put there by `read` or `printf -v`; a stop word
that is built from parts, comes from a file or stands in an array of another file; a script file an instance runs from its own disk,
what a unit or rebuild restarts without a `systemctl` in the code, a function named like a builtin the check uses (`exit`), a part of
the check defined by text built at run time, a dev file named only in
pieces, `hs` and other scripts (the called script is read itself), compiled code (Rust), requests that do not go through a call with the
method and the URL (of the socket, only /1.0/instances counts, not a storage volume), and files outside the paths read.
"""
import ast
import fnmatch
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
    "storage": {"volume": {"attach", "detach", "attach-profile", "detach-profile"}},
    "network": {"attach", "detach"},
    "admin": {"recover": None, "shutdown": None},
}
# `storage volume <verb> <pool> <volume>`: a change of an instance when the volume is its own disk (owner, 2026-11-29). The CLI writes
# that as container/<name> or virtual-machine/<name>[/<snapshot>]; any other volume word is a custom volume (a share's)
VOLUME_CHANGES = {"create", "add", "delete", "rm", "remove", "rename", "set", "unset", "edit", "rebuild", "restore"}
SNAPSHOT_CHANGES = {"create", "add", "delete", "rm", "remove", "rename", "restore"}
OWN_VOLUME = ("container/", "virtual-machine/")
VOLUME_COPIES = {"copy", "cp", "move", "mv"}      # <pool>/<volume>[/<snapshot>], custom only: p/container/a only looks like an instance
# the daemon starts and stops instances, so doing that to its units changes them
INCUS_UNITS = ("incus.service", "incus.socket", "incus-startup.service")
UNIT_CHANGES = {"start", "stop", "restart", "try-restart", "reload-or-restart", "try-reload-or-restart", "reload-or-try-restart",
                "force-reload", "condrestart", "kill"}
UNIT_NOW_CHANGES = {"enable", "disable", "reenable", "mask"}     # with --now they start or stop the unit
SYSTEMCTL = re.compile(r"(\S*/)?systemctl|\$\{(HS_)?SYSTEMCTL:?-(\S*/)?systemctl\}")
METHODS = {"POST", "PUT", "PATCH", "DELETE"}
VALUE_OPTIONS = {"--project"}                                        # global options of the client that take the next word
EXEC_VALUE_OPTIONS = VALUE_OPTIONS | {"--env", "--user", "--group", "--cwd", "--mode"}
VOLUME_VALUE_OPTIONS = VALUE_OPTIONS | {"--target", "--type", "-t", "--description", "--expiry", "--mode", "--destination-target",
                                        "--target-project"}
UNIT_VALUE_OPTIONS = {"-t", "--type", "-H", "--host", "-M", "--machine", "-s", "--signal", "-n", "--lines", "-o", "--output", "-p",
                      "--property", "--job-mode", "--kill-whom", "--kill-who", "--state", "--root"}
STOP_INSIDE = {"reboot", "poweroff", "halt", "shutdown"}             # run inside an instance, these change the instance itself
WRAPPERS = {"env", "nohup", "sudo", "exec", "setsid", "command", "timeout"}      # they run the command that follows them
LOCKERS = {"ilock", "ilock_all"}                                     # scripts/lib/ilock.sh: runs another command under the lock
# the functions a lock and the check before a change consist of, and the files that own them
CHECK_PARTS = ((r"ilock(_\w+)?", ("scripts/lib/ilock.sh", "scripts/lib/incus-targets.sh")),
               (r"refuse_code", ("scripts/lib/refuse-code.sh",)),
               (r"lock_fd_mode", ("scripts/lib/bulklock.sh",)))
SHELLS = {"bash", "sh", "su", "runuser", "$BASH", "${BASH}"}
STOP_WORD = re.compile(r"(?<![A-Za-z0-9_])(reboot|poweroff|halt|shutdown|kexec)(?![\w-])")   # also after "-" as in ${x:-halt}
REFUSED = "cannot be read, rewrite it: "


# ───────── the shell reader ─────────
class Word:
    def __init__(self, line, value="", literal=True):
        self.line = line
        self.value = value       # quotes removed, expansions kept as written
        self.literal = literal   # nothing in it is expanded at run time
        self.subs = []           # command lists of $(...) and backticks
        self.bare = False        # holds a $@ outside quotes
        self.array = None        # for name=( ... ): its elements, as one command
        self.opaque = False      # a Python expression whose value is not known


class Cmd:
    def __init__(self):
        self.words = []
        self.heredocs = []       # (text, line), also here strings
        self.extra = []          # the substitutions inside its here documents
        self.func = None         # the name, on the marker of a function definition
        self.line = 0            # of that marker
        self.synthetic = False   # holds a substitution of a here document: no command of its own
        self.piped = False       # its input is a pipe
        self.stdin_file = False  # its input is redirected from something else than /dev/null
        self.joined = False      # ends in |, ||, && or &, or stands in a ( subshell ): it may fail or end without the next one noticing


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
            self.cmd.joined = self.cmd.joined or self.depth > 0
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
        if self.peek() != ";" and (level.cmd.words or level.word):
            level.cmd.joined = True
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
        marker.line = self.line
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
            w.bare = w.bare or (nxt == "@" and not in_quotes)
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
        command.synthetic = True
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


def command_readable(w):
    """The name of the command can be told from the word: it is written out, or it is `$dir/` before a written-out tail."""
    if w.opaque:
        return False
    return w.literal or re.fullmatch(r"(\$\w+|\$\{\w+\})/([\w.-]+/)*[\w.-]+", w.value) is not None


def many_words(w):
    """An expansion that may stand for any number of words."""
    return not w.literal and (w.value in ("$@", "$*") or re.fullmatch(r"\$\{(@|\*|\w+\[[@*]\])[^}]*\}", w.value) is not None)


def forwards(body, names):
    """(program word, the words before "$@", the command) of a function whose whole body is `program [words] "$@"`, else None. The
    program word may name such a function itself."""
    if len(body) != 1 or body[0][0][-1].value != "$@":
        return None
    words, command = body[0]
    for k, w in enumerate(words[:-1]):
        if names.is_program(w) or w.value in names.functions:
            return w, words[k + 1:-1], command
    return None


def checked(body, names):
    """(program word, the command) of a checked program, else None. Its whole body is `ilock_require "$@"`, ending in `;` or a new line,
    then `[NAME=value ...] program "$@"`: nothing can reach the program without the check, or with other words than the checked ones.
    ilock_require ends the shell when it refuses (scripts/lib/ilock.sh)."""
    if len(body) != 2:
        return None
    (check, first), (run, second) = body
    if [w.value for w in check] != ["ilock_require", "$@"] or first.joined or second.piped or len(run) < 2:
        return None
    program, handed = run[-2:]
    if handed.value != "$@" or check[1].bare or handed.bare or not all(ASSIGN.match(w.value) for w in run[:-2]):
        return None
    return (program, second) if names.is_program(program) else None


POSITIONAL = r"\$\{?[@*1-9]"


class Names:
    def __init__(self):
        self.variables = set()   # variables whose value is the incus program
        self.functions = {}      # name -> (program word, the words before "$@")
        self.scripts = set()     # variables a shell of the host later runs with -c "$name"
        self.values = {}         # name -> {file -> [text assigned]}
        self.arrays = {}         # (file, name) -> [the words of each name=( ... ) or name+=( ... )]
        self.passers = set()     # other functions that hand something of their arguments into an instance
        self.checked = set()     # functions that are the checked program
        self.plain = set()       # forwarding functions without the check: a name that is both counts as this one
        self.loops = {}          # (file, name) -> the items of each `for name in ...`

    def is_checked(self, w):
        """A call of `w` goes through the check: it names a checked program or a function that hands on to one."""
        seen = set()
        while w.value in self.functions and not self.is_program(w) and w.value not in seen:
            if w.value in self.checked - self.plain:
                return True
            seen.add(w.value)
            w = self.functions[w.value][0]
        return False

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
        """The words after the program when `w` names it or a function that hands on to it, else None."""
        if self.is_program(w):
            return args
        if not (w.literal and w.value in self.functions):
            return None
        seen = set()
        while w.value in self.functions and not self.is_program(w) and w.value not in seen:
            seen.add(w.value)
            w, prefix = self.functions[w.value]
            args = prefix + args
        return args

    def host_words(self, words):
        """The words that belong to this host: all up to the `exec` of the program."""
        for k, w in enumerate(words):
            if self.executed(w, words[k + 1:]) is not None:
                return words[:k + 1]
        return words

    def executed(self, w, args):
        """The command run inside an instance when `w` and `args` are an `exec` of the program, else None."""
        called = self.call(w, args)
        rest = operands(called) if called else []
        return inside_command(rest[1:]) if rest and rest[0].value == "exec" else None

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
                    elif m:
                        self.arrays.setdefault((path, m.group(1)), []).append(w.array.words)
                for name in set_at_run_time(c.words):
                    self.values.setdefault(name, {}).setdefault(path, []).append(None)
                if len(c.words) > 3 and c.words[0].value == "for" and c.words[2].value == "in":
                    self.loops.setdefault((path, c.words[1].value), []).extend(w.value for w in c.words[3:])
        before = None
        while before != (len(self.variables), len(self.functions), len(self.scripts), len(self.passers)):
            before = (len(self.variables), len(self.functions), len(self.scripts), len(self.passers))
            for _, cmds in trees:
                for c in walk(cmds):
                    self.collect_variables(c)
                    self.collect_scripts(c)
                for name, body in function_bodies(cmds):
                    forward = forwards(body, self)
                    check = checked(body, self)
                    if forward is not None:
                        self.functions[name] = forward[:2]
                        self.plain.add(name)
                    elif check is not None:
                        self.checked.add(name)
                        if name not in self.plain:
                            self.functions[name] = (check[0], [])
                    elif self.passes_inside(body):
                        self.passers.add(name)

    def passes_inside(self, body):
        """A command of the function hands an argument of the function, or a local that holds one, into an instance."""
        own = [m.group(1) for words, _ in body for w in words for m in [ASSIGN.match(w.value)] if m and re.search(POSITIONAL, m.group(2))]
        taken = re.compile("|".join([POSITIONAL] + [r"\$\{?%s(?!\w)" % name for name in own]))
        for words, _ in body:
            for k, w in enumerate(words):
                handed = words[k + 1:] if w.value in self.passers else self.executed(w, words[k + 1:])
                if handed and any(not x.literal and taken.search(x.value) for x in handed):
                    return True
        return False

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
    if not rest:                                 # an option may have taken "$@" as its value: the subcommand is in it
        return next((("dynamic", w.value) for w in args if many_words(w)), None)
    if not rest[0].literal:
        return "dynamic", rest[0].value
    verb = rest[0].value
    if verb in TOP:
        return "change", verb
    if verb == "query":
        return classify_query(rest)
    if verb == "storage":
        group = operands(rest[1:])
        hit = classify_volume(operands(group[1:])) if group and group[0].value == "volume" else None
        if hit:
            return hit
    if verb in GROUPS:
        return classify_group(rest, GROUPS[verb])
    return None


def classify_volume(rest):
    """(kind, text) of the words from the verb of `storage volume` on, when they change the own disk of an instance or may do so."""
    if not rest:
        return None
    path, verbs = ["storage volume"], VOLUME_CHANGES | VOLUME_COPIES
    if rest[0].value == "snapshot":
        path, verbs, rest = path + ["snapshot"], SNAPSHOT_CHANGES, operands(rest[1:])
    if not rest or rest[0].value not in verbs:
        return None
    what = " ".join(path + [rest[0].value])
    ops, words = [], iter(rest[1:])
    for w in words:
        if not w.value.startswith("-"):
            ops.append(w)
        elif w.value in VOLUME_VALUE_OPTIONS:
            next(words, None)
    if rest[0].value in VOLUME_COPIES:
        return ("change", what) if any(re.match(r"[^/]*/(container|virtual-machine)/", w.value) for w in ops) else None
    many = next((w for w in ops[:2] if many_words(w)), None)
    if many:
        return "dynamic", "%s %s" % (what, many.value)
    if len(ops) < 2:
        return None
    volume = ops[1]
    if not volume.opaque and volume.value.startswith(OWN_VOLUME):
        return "change", what
    # what is written out before the first expansion tells the type unless an instance's prefix could still follow from it
    head = "" if volume.opaque else re.split(r"[$`]", volume.value)[0]
    if not volume.literal and any(p.startswith(head) for p in OWN_VOLUME):
        return "dynamic", "%s %s" % (what, volume.value)
    return None


def classify_query(rest):
    if any(many_words(w) for w in rest[1:]):
        return "dynamic", "query " + next(w.value for w in rest[1:] if many_words(w))    # it may hold -X and the method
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
    if rest and many_words(rest[0]):
        return rest                      # it may hold the instance and the command: nothing of it can be told
    return operands(rest[1:], EXEC_VALUE_OPTIONS)


ELEMENT = re.compile(r"^[A-Za-z_]\w*\[[^]]*\]\+?=")                 # name[key]=value


def unwrapped(words):
    """The command without the words that only run another one (`timeout 5`, `env A=1`, `nohup`, `A=1`)."""
    while words:
        if ASSIGN.match(words[0].value) or ELEMENT.match(words[0].value):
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
        self.outside = set()     # (file, line, what): handed into an instance and not read; no finding
        self.writers = []        # the words of the pipeline that the current command of the host ends
        self.path = ""

    def add(self, line, kind, what, locked=False):
        key = (self.path, line, kind, what)
        self.found[key] = self.found.get(key, True) and locked

    # ── commands of the host ──
    def commands(self, cmds, locked=False):
        forwarding = set()       # the commands of forwarding functions and checked programs: their calls are judged instead
        for _, body in function_bodies(cmds):
            forward = forwards(body, self.names)
            check = checked(body, self.names)
            if forward is not None:
                forwarding.add(id(forward[2]))
            elif check is not None:
                forwarding.add(id(check[1]))
        self.run(cmds, locked, forwarding)

    def refuse(self, line, why, locked=False):
        self.add(line, "unreadable", REFUSED + why, locked)

    def mentions(self, text):
        """The text may run the program: it names it, a variable that holds it or a function that hands on to it."""
        names = {v.rstrip("[]") for v in self.names.variables} | set(self.names.functions)
        return "incus" in text.lower() or any(re.search(r"(?<![\w-])%s(?![\w-])" % re.escape(n), text) for n in names)

    def behind(self, texts):
        """The texts, and everything assigned to the variables and arrays they name, and so on."""
        queue, seen = list(texts), set()
        while queue:
            text = queue.pop()
            yield text
            for name in re.findall(r"\$\{?[!#]?([A-Za-z_]\w*)", text):
                if name not in seen:
                    seen.add(name)
                    queue += [t for t in self.names.assigned(name, self.path) if t]
                    queue += [w.value for words in self.names.arrays.get((self.path, name), []) for w in words]

    def written(self, text):
        """Like behind(), for the name of a unit: only what this file assigns, also as items of `for`. The same variable name in
        another file says nothing about the unit."""
        queue, seen = [text], set()
        while queue:
            text = queue.pop()
            yield text
            for name in re.findall(r"\$\{?[!#]?([A-Za-z_]\w*)", text):
                if name not in seen:
                    seen.add(name)
                    queue += [t for t in self.names.values.get(name, {}).get(self.path, []) if t]
                    queue += [w.value for words in self.names.arrays.get((self.path, name), []) for w in words]
                    queue += self.names.loops.get((self.path, name), [])

    def as_code(self, text):
        """The text; when it is nothing but variables, what they hold is the code."""
        return self.behind([text]) if re.fullmatch(r"(\s*\$(\w+|\{[^}]*\}))+\s*", text) else [text]

    def stop_behind(self, texts):
        return any(STOP_WORD.search(re.sub(r"\\[nrt]", " ", t)) for t in self.behind(texts))   # printf "true\nhalt\n"

    def run(self, cmds, locked, forwarding):
        pipeline = []            # the words and here documents of the pipeline up to this command
        for c in cmds:
            pipeline = (pipeline if c.piped else []) + [w.value for w in c.words] + [body for body, _ in c.heredocs]
            self.writers = pipeline
            self.owned(c)
            self.command(c, locked, id(c) in forwarding)
            for w in c.words:
                for sub in w.subs:                           # a substitution runs before the command: no lock from it
                    self.run(sub, locked, forwarding)
            self.run(c.extra, locked, forwarding)

    def owned(self, c):
        """Refuses a definition, alias or `unset -f` of a part of the check outside its library file: it could stop refusing."""
        values = [w.value for w in c.words]
        if c.func is not None:
            named = [(c.func, c.line)]
        elif values[:1] == ["function"]:
            named = [(w.value, w.line) for w in c.words[1:2]]
        elif values[:1] == ["alias"]:
            named = [(w.value.split("=")[0], w.line) for w in c.words[1:] if "=" in w.value]
        elif values[:1] == ["unset"] and "-f" in values:
            named = [(w.value, w.line) for w in c.words[1:]]
        else:
            return
        for name, line in named:
            for pattern, owners in CHECK_PARTS:
                if re.fullmatch(pattern, name) and self.path not in owners:
                    self.refuse(line, "%s is defined or removed outside %s, so a check may not refuse" % (name, " or ".join(owners)))

    def command(self, c, locked, is_forwarding):
        words, held = c.words, locked
        host_end = len(words)
        for k, w in enumerate(words[:]):
            if k >= host_end:
                break
            if w.value in LOCKERS or (os.path.basename(w.value) == "ilock.sh" and k + 1 < len(words) and words[k + 1].value == "run"):
                held = True
            if SYSTEMCTL.fullmatch(w.value) or (lone(w.value) and any(
                    t and SYSTEMCTL.fullmatch(t) for t in self.names.assigned(lone(w.value), self.path))):
                self.systemctl(words[k + 1:], w.line, held)
            if not is_forwarding and self.program_word(c, k, held):
                host_end = k + 1                             # what follows runs inside the instance
            self.host_code(words, k, held)
        shell = next((k for k, w in enumerate(words[:host_end]) if os.path.basename(w.value) in SHELLS), None)
        if shell is not None and host_end == len(words) and dash_c(words, shell) is None:
            for body, line in c.heredocs:
                if self.mentions(body):
                    self.refuse(line, "a here document for a shell of the host mentions the program", held)

    def program_word(self, c, k, held):
        """Judges words[k] when it calls the program; True when it is an `exec`."""
        word = c.words[k]
        if word.literal and word.value in self.names.passers and self.stop_behind(w.value for w in c.words[k + 1:]):
            self.refuse(word.line, "a stop word reaches %s, which hands its arguments into an instance" % word.value, held)
        args = self.names.call(word, c.words[k + 1:])
        if args is None:
            return False
        if not args and any(x.value == "xargs" for x in c.words[:k]):
            self.add(word.line, "dynamic", "xargs: the subcommand comes from its input", held)
        checks = self.names.is_checked(word)             # the check refuses at run time unless the lock is held
        hit = classify(args)
        if hit:
            self.add(word.line, *hit, held or checks)
        rest = operands(args)
        if rest and rest[0].value == "exec":
            host = [w.value for w in c.words] + [body for body, _ in c.heredocs]
            # it sees the arguments only, not what the instance reads from its input
            checks = checks and not (c.heredocs or c.piped or c.stdin_file)
            self.inside(inside_command(rest[1:]), word.line, c, held or checks, host)
            return True
        return False

    def systemctl(self, args, line, locked=False):
        """Judges the words after systemctl. A unit counts when it is written out, also as a pattern, or in what is assigned to the
        variables and arrays it names; a unit from a file or a parameter cannot be seen."""
        ops, now, words = [], False, iter(args)
        for w in words:
            if not w.value.startswith("-"):
                ops.append(w)
            elif w.value in UNIT_VALUE_OPTIONS:
                next(words, None)
            now = now or w.value == "--now"
        if len(ops) < 2:
            return
        verb = ops[0]
        if verb.literal and not (verb.value in UNIT_CHANGES or (now and verb.value in UNIT_NOW_CHANGES)):
            return
        units = []
        for w in ops[1:]:
            for text in [w.value] if w.literal else self.written(w.value):
                for name in text.split():
                    name = name.strip("\"'")
                    name = name if re.search(r"\.[a-z]+$", name) else name + ".service"
                    units += [u for u in INCUS_UNITS if (fnmatch.fnmatchcase(u, name) if "*" in name else u == name)]
        for unit in sorted(set(units)):
            self.add(line, "change" if verb.literal else "dynamic", "systemctl %s %s" % (verb.value, unit), locked)

    def host_code(self, words, k, held):
        """Text that words[k] makes a shell of the host run."""
        v = words[k].value
        if v in SHELLS:
            code = dash_c(words, k)
            if code is not None:
                self.text(code.value, code.line, held)
        elif k == 0 and v in ("eval", "trap"):
            code = words[1:] if v == "eval" else words[1:2]
            if any(self.mentions(t) for w in code for t in self.as_code(w.value)):
                self.refuse(words[0].line, v + " may run the program", held)
        m = ASSIGN.match(v)
        if m and words[k].array is None and self.begins_command(m.group(2)):
            self.refuse(words[k].line, "a variable is assigned the program with more words: " + m.group(1), held)
        if m and m.group(1) in self.names.scripts and words[k].array is None:
            self.text(m.group(2), words[k].line, False)

    def begins_command(self, value):
        """The text is the program followed by more words: whatever runs the variable would run a command that is not read."""
        parts = value.split(None, 1)
        if len(parts) < 2:
            return False
        first = parts[0].strip("\"'")
        return (self.names.is_program(Word(0, first)) or first in self.names.functions
                or re.match(r"\s*(?:%s)\s+\S" % PROGRAM_VALUE.pattern, value) is not None)

    def text(self, text, line, locked):
        try:
            self.commands(parse(text, line), locked)
        except Unreadable as e:
            self.refuse(line, str(e))

    # ── what the host hands into an instance ──
    def inside(self, words, line, cmd, locked, host):
        """A command run inside an instance. `cmd` is the command (of the host, or of the code inside) that feeds its input;
        `host` holds every text the host wrote for this `exec`."""
        words = unwrapped(words)
        if not words:
            return
        if not command_readable(words[0]):
            self.not_followed(line, "a command inside an instance: " + words[0].value, locked, host)
            return
        what = stops(words)
        if what:
            self.add(line, "exec-stop", what, locked)
            return
        name = os.path.basename(words[0].value)
        if name in SHELLS:
            self.inside_shell(words, line, cmd, locked, host)
        elif name == "systemctl":
            verb = operands(words[1:])
            if verb and not verb[0].literal:
                self.not_followed(line, "a systemctl verb inside an instance: " + verb[0].value, locked, host)

    def not_followed(self, line, what, locked, host):
        """What an instance is handed and is not read: no change, but refused where a stop word could be behind it."""
        if self.stop_behind(host):
            self.refuse(line, "a stop word may reach an instance through " + what, locked)
        else:
            self.outside.add((self.path, line, what))

    def inside_shell(self, words, line, cmd, locked, host):
        code = dash_c(words, 0)
        if code is not None:
            if code.opaque:
                self.not_followed(line, "the code of a shell inside an instance: " + code.value, locked, host)
            else:
                self.inside_text(code.value, line, locked, host)
        elif cmd is not None and cmd.heredocs:
            for body, at in cmd.heredocs:
                self.inside_text(body, at, locked, host)
        elif cmd is not None and (cmd.piped or cmd.stdin_file):
            script = [w for w in words[1:] if not w.value.startswith("-")]
            if os.path.basename(words[0].value) in ("su", "runuser") or not script or "-s" in [w.value for w in words]:
                self.not_followed(line, "a shell inside an instance takes its code from a pipe or a file", locked, host + self.writers)

    def inside_text(self, text, line, locked, host):
        """Shell code run inside an instance."""
        try:
            cmds = parse(text, line)
        except Unreadable as e:                              # written out, and a stop could hide in it: a finding
            self.refuse(line, "the code of a shell inside an instance: %s" % e, locked)
            return
        for c in walk(cmds):
            if c.words and not c.synthetic:
                self.inside(c.words, c.words[0].line, c, locked, host)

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
            self.scan.inside(inside_command(rest[1:]), line, None, False, [w.value for w in args])

    def check(self):
        formatted = {id(n.right) for n in ast.walk(self.tree) if isinstance(n, ast.BinOp) and isinstance(n.op, ast.Mod)}
        for node in ast.walk(self.tree):
            if isinstance(node, (ast.List, ast.Tuple)) and id(node) not in formatted:      # the values of "..." % (a, b) are no command
                self.check_list(node)
            elif isinstance(node, ast.BinOp) and isinstance(node.op, ast.Add) and self.program(node.left) is not None:
                self.scan.refuse(node.lineno, "a command is built with +")
            elif isinstance(node, ast.AugAssign) and isinstance(node.op, ast.Add):
                self.extension(node.target, node.lineno)
            elif isinstance(node, ast.Call):
                self.check_call(node)

    def check_list(self, node):
        words = self.program(node)
        if words is not None:
            self.command(words, node.lineno)
            return
        values = [self.word(e) for e in node.elts]
        if node.elts and "'systemctl'" in ast.dump(node.elts[0]):
            self.scan.systemctl(values[1:], node.lineno)
        for k, w in enumerate(values):
            code = dash_c(values, k) if os.path.basename(w.value) in SHELLS else None
            if code is not None and not code.opaque and self.scan.mentions(code.value):
                self.scan.refuse(code.line, "code for a shell mentions the program")

    def extension(self, target, line):
        """`cmd += ...`, `cmd.extend(...)`, `cmd.append(...)` on a list that starts with the program."""
        if self.variables.get(target_name(target)) is not None:
            self.scan.refuse(line, "a command is extended after it is built: " + target_name(target))

    def check_call(self, node):
        name = called_name(node)
        if name in ("append", "extend") and isinstance(node.func, ast.Attribute):
            self.extension(node.func.value, node.lineno)
        shell = any(k.arg == "shell" and getattr(k.value, "value", False) is True for k in node.keywords)
        if shell or name in SHELL_CALLS:
            self.shell_call(node)
        self.request(node)

    def shell_call(self, node):
        command = node.args[0] if node.args else next((k.value for k in node.keywords if k.arg in ("args", "cmd", "command")), None)
        if command is None:
            return
        constant = isinstance(command, ast.Constant) and isinstance(command.value, str)
        if not constant or self.scan.mentions(command.value):
            self.scan.refuse(node.lineno, "a command for a shell: " + ast.unparse(command))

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
        if isinstance(node, ast.BinOp) and isinstance(node.op, ast.Mod):
            left = self.render(node.left)
            return None if left is None else re.sub(r"%[sdr]", "$value", left)
        return None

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
            written = any(isinstance(n, ast.Constant) and "/1.0" in str(n.value) for n in ast.walk(url))
            if unknown and (self.talks_to_incus or (text is None and written)):
                self.scan.refuse(line, "a request to the API: %s %s" % (verb or "?", ast.unparse(url)))
            return
        parts = text[text.index("/1.0"):].split("?")[0].strip("/").split("/")
        if parts[:2] != ["1.0", "instances"]:
            return
        if verb is None:
            self.scan.refuse(line, "a request to the API with a method that is not written out: " + text)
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


DEV_PATH = re.compile(r"(?:^|[=/}])dev/([\w.-]+)$")
DEV_UNNAMED = re.compile(r"(?:scripts|\$\{?\w+\}?|\$X)/dev/?$|(?:scripts|\$\{?\w+\}?|\$X)/dev/[^/]*[$`]|(?:^|=)scripts/dev/?$")
SIBLING = re.compile(r"^(?:\w+=)?(?:\$X|\$\{?\w+\}?)/([\w.-]+)$")


def python_texts(tree):
    """(line, text) of the constants of a Python file, and of os.path.join(..., "dev", name) as a path."""
    for node in ast.walk(tree):
        if isinstance(node, ast.Constant) and isinstance(node.value, str):
            yield node.lineno, node.value
        elif isinstance(node, ast.Call) and called_name(node) == "join":
            parts = [a.value if isinstance(a, ast.Constant) else None for a in node.args]
            if "dev" in parts[:-1]:
                name = parts[parts.index("dev") + 1]
                yield node.lineno, "$X/dev/" + (name if isinstance(name, str) else "$name")


def texts_of(source):
    """(line, text) of the words or constants of a file, in which it may name another one."""
    if source.error is not None:
        return
    if source.kind == "sh":
        yield from ((w.line, w.value) for c in walk(source.tree) for w in c.words)
    elif source.kind == "py":
        yield from python_texts(source.tree)
    elif source.kind == "nix":
        for body, line in nix_code(source.text):
            try:
                cmds = parse(body, line)
            except Unreadable:
                continue                                     # reported when the file is scanned
            yield from ((w.line, w.value) for c in walk(cmds) for w in c.words)


def imported(source):
    if source.error is None and source.kind == "py":
        for node in ast.walk(source.tree):
            if isinstance(node, ast.Import):
                yield from (a.name for a in node.names)
            elif isinstance(node, ast.ImportFrom) and node.module:
                yield node.module


def dev_named(root, source):
    """(file of scripts/dev, None) for every one a file names as a path, also as `$dir/dev/name` (text with blanks is prose); for a
    file of scripts/dev also its neighbours it names or imports. (None, (line, text)) where the name cannot be told."""
    inside_dev = source.rel.startswith("scripts/dev/")
    for line, text in texts_of(source):
        text = re.sub(r"\$\([^()]*(\([^()]*\))?[^()]*\)", "$X", text)
        if re.search(r"\s", text):
            continue
        m = DEV_PATH.search(text) or (SIBLING.match(text) if inside_dev else None)
        if m and os.path.isfile(os.path.join(root, "scripts", "dev", m.group(1))):
            yield "scripts/dev/" + m.group(1), None
        elif DEV_UNNAMED.search(text):
            yield None, (line, text)
    if inside_dev:
        for module in imported(source):
            if os.path.isfile(os.path.join(root, "scripts", "dev", module + ".py")):
                yield "scripts/dev/%s.py" % module, None


def server_code(root):
    """(the code that runs on a server, [(file, line, text)] where it names a file of scripts/dev that cannot be told)."""
    sources, unnamed = {}, []
    for top in ("scripts", "capabilities", "configuration.nix"):
        for rel, full in files_under(root, top):
            if rel.startswith("scripts/dev/") or (rel.startswith("capabilities/") and not rel.endswith(".nix")):
                continue
            sources[rel] = Source(rel, full, kind_of(full))
    queue = list(sources.values())
    while queue:
        source = queue.pop()
        for rel, unknown in dev_named(root, source):
            if unknown:
                unnamed.append((source.rel,) + unknown)
                continue
            full = os.path.join(root, rel)
            if rel not in sources and kind_of(full):
                sources[rel] = Source(rel, full, kind_of(full))
                queue.append(sources[rel])
    return [sources[rel] for rel in sorted(sources)], unnamed


def given_code(root, paths):
    sources = []
    for path in paths:
        if not os.path.exists(os.path.join(root, path)):
            sys.exit("instance_lock_scan: no such path: " + os.path.join(root, path))
        sources += [Source(rel, full, kind_of(full)) for rel, full in files_under(root, path)]
    return sources


def scan(root, paths):
    sources, unnamed = (given_code(root, paths), []) if paths else server_code(root)
    names = Names()
    names.collect([(s.rel, s.tree) for s in sources if s.kind == "sh" and s.error is None])
    result = Scan(names)
    for s in sources:
        result.path = s.rel
        if s.error is not None:
            result.refuse(s.error[0], "the file: " + s.error[1])
        elif s.kind == "sh":
            result.commands(s.tree)
        elif s.kind == "py":
            Python(result, s.tree, s.text).check()
        else:
            result.nix(s.text)
    for result.path, line, text in unnamed:
        result.refuse(line, "a file of scripts/dev named in pieces: " + text)
    return result.found, sorted(result.outside), names, sources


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
    found, outside, names, sources = scan(root, paths)
    unlocked = 0
    for (path, line, kind, what), locked in sorted(found.items()):
        unlocked += not locked
        if everything or not locked:
            print("%s:%d\t%s\t%s\t%s" % (path, line, kind, " ".join(what.split()), "locked" if locked else "unlocked"))
    if everything:
        for path, line, what in outside:
            print("%s:%d\toutside-rule\t%s\t-" % (path, line, " ".join(what.split())))
    dev = [s.rel for s in sources if s.rel.startswith("scripts/dev/")] if not paths else []
    print("%d file(s) read%s, %d finding(s), %d not locked; %d not read inside an instance (outside the rule); program names: variables %s; functions %s" % (
        len(sources), " (of scripts/dev: %s)" % " ".join(dev) if dev else "", len(found), unlocked, len(outside),
        " ".join(sorted(names.variables)) or "-", " ".join(sorted(names.functions)) or "-"))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
