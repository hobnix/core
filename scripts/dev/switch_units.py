#!/usr/bin/env python3
"""No unit that a switch starts or waits for may wait for an instance lock (#1339): update, rebuild and system rollback hold the lock over
all instances while they switch (ADR 0038 JR30), so such a unit would wait for the run that waits for it, fail, and make `hs update` roll
back. A switch starts a service that a target wants (wantedBy, requiredBy). ilock.sh waits only for a timer (HS_CALLER=timer) or with --wait.
Checked for each such service of the .nix files: its own text, and the scripts that text names, have neither.

  switch_units.py [<root>]           one line per problem on stderr, status 1 when there is one
  switch_units.py --names [<root>]   the names of the services a switch starts

Not seen: what those scripts start in turn (an extension's boot step), units of nixpkgs, and a unit that is already running at the switch.
A form it cannot read is a problem too: there is no list of units that are left out."""
import os
import re
import sys

from timer_units import SERVICE, code_of

WANTED = re.compile(r'\b(wantedBy|requiredBy)\b')
IMPORT = re.compile(r'\bimport\s+(\./[\w./-]+\.nix)')
SCRIPT = re.compile(r'(?:scripts\}|\./scripts)/([\w./-]+\.(?:sh|py))')
TIMER_CALLER = re.compile(r'\bHS_CALLER\s*=\s*["\']?timer\b')
WAITS = re.compile(r'\bilock[\w.]*\b.*\s--wait\s+(?!0\b)')


def nix_files(root):
    for folder, dirs, names in os.walk(root):
        dirs[:] = sorted(d for d in dirs if not d.startswith('.') and d not in ('node_modules', 'target'))
        for f in sorted(names):
            if f.endswith('.nix'):
                yield os.path.join(folder, f)


def read(path):
    with open(path, encoding='utf-8') as fh:
        return [code_of(line) for line in fh.read().splitlines()]


def services(root):
    """-> ([(name, place, text)], problems). A service written twice yields two blocks."""
    found, problems = [], []
    for path in nix_files(root):
        service, indent, body, place = None, '', [], ''
        for number, line in enumerate(read(path), 1):
            here = '%s:%d' % (os.path.relpath(path, root).replace(os.sep, '/'), number)
            start = SERVICE.match(line)
            if start and not service:
                indent, service, body, place = start.group(1), start.group(3), [line], here
                if line.rstrip().endswith(';'):   # one line: all of it, or a whole file it imports
                    imported = IMPORT.search(line)
                    if imported:
                        body += read(os.path.join(os.path.dirname(path), imported.group(1)))
                    found.append((service, place, '\n'.join(body)))
                    service = None
                continue
            if service:
                body.append(line)
                if re.match(re.escape(indent) + r'(\}|\'\')[^\s]*;$', line):
                    found.append((service, place, '\n'.join(body)))
                    service = None
            elif re.search(r'\bsystemd\.services\s*=', line):
                problems.append('%s: services in a form this check cannot read: write systemd.services.<name> = ...' % here)
        if service:
            problems.append('%s: the end of the service %s was not found' % (place, service))
    return found, problems


def check(root):
    """-> (names of the services a switch starts, problems)."""
    found, problems = services(root)
    started = [s for s in found if WANTED.search(s[2])]
    for name, place, text in started:
        if TIMER_CALLER.search(text):
            problems.append('%s: a switch starts %s, and it runs as a timer: it would wait for an instance lock' % (place, name))
        for script in sorted(set(SCRIPT.findall(text))):
            path = os.path.join(root, 'scripts', script)
            if not os.path.isfile(path):
                problems.append('%s: %s names the script %s, which is not there' % (place, name, script))
                continue
            for number, line in enumerate(read(path), 1):
                if TIMER_CALLER.search(line) or WAITS.search(line):
                    problems.append('scripts/%s:%d: %s, which a switch starts, runs this script: it may not wait for an instance lock' % (script, number, name))
    return sorted({s[0] for s in started}), problems


def main(argv):
    names = argv[:1] == ['--names']
    rest = argv[1:] if names else argv
    root = rest[0] if rest else os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', '..')
    started, problems = check(root)
    if names:
        print('\n'.join(started))
        return 0
    if not started:
        problems.append('no service that a switch starts was found under %s: the check reads nothing' % root)
    for p in problems:
        print(p, file=sys.stderr)
    return 1 if problems else 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
