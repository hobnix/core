#!/usr/bin/env python3
"""Every timer the .nix files declare (startAt or systemd.timers.<name>) must start a service with HS_CALLER = "timer" (ADR 0038 JR14, N6:
only then does a scheduled job wait for a lock instead of being refused like a person). Reads the text, so it sees every timer whatever
condition it is behind; scripts/dev/nix-matrix.sh checks the same on the evaluated configuration.

  timer_units.py [<root>]           one line per problem on stderr, status 1 when there is one
  timer_units.py --names [<root>]   the names of the declared timers

A form it cannot read is a problem too: there is no list of units that are left out."""
import os
import re
import sys

SERVICE = re.compile(r'^(\s*)systemd\.services\.("?)([\w@-]+)\2\s*=(.*)$')
TIMER = re.compile(r'^\s*systemd\.timers\.("?)([\w@-]+)\1\s*=')
CALLER = re.compile(r'^\s*(?:environment\.)?HS_CALLER\s*=\s*"timer"\s*;|\benvironment\s*=\s*\{[^}]*\bHS_CALLER\s*=\s*"timer"\s*;')


def code_of(line):
    """The line without a comment (a # at the start or after a blank)."""
    return re.sub(r'(^|\s)#.*$', '', line.rstrip())


def scan(root):
    """-> (timers {name: place}, services with the caller {name}, problems)."""
    timers, named, problems = {}, set(), []
    for folder, dirs, names in os.walk(root):
        dirs[:] = sorted(d for d in dirs if not d.startswith('.') and d not in ('node_modules', 'target'))
        for f in sorted(names):
            if not f.endswith('.nix'):
                continue
            path = os.path.join(folder, f)
            with open(path, encoding='utf-8') as fh:
                lines = [code_of(line) for line in fh.read().splitlines()]
            service, indent = None, ''
            for number, line in enumerate(lines, 1):
                place = '%s:%d' % (os.path.relpath(path, root).replace(os.sep, '/'), number)
                start = SERVICE.match(line)
                if start:
                    indent, service = start.group(1), start.group(3)
                    if start.group(4).rstrip().endswith(';'):
                        service = None
                    continue
                if service and re.match(re.escape(indent) + r'(\}|\'\')[^\s]*;$', line):
                    service = None
                    continue
                if service and CALLER.search(line):
                    named.add(service)
                timer = TIMER.match(line)
                if timer:
                    timers[timer.group(2)] = place
                elif re.search(r'\btimers\b\s*(\.|=)', line) and 'wantedBy' not in line:
                    problems.append('%s: a timer in a form this check cannot read: write systemd.timers.<name> = ...' % place)
                if re.search(r'\bstartAt\b', line):
                    if service:
                        timers[service] = place
                    else:
                        problems.append('%s: startAt outside a systemd.services.<name> block: this check cannot name its service' % place)
    return timers, named, problems


def main(argv):
    names = argv[:1] == ['--names']
    rest = argv[1:] if names else argv
    root = rest[0] if rest else os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', '..')
    timers, named, problems = scan(root)
    if names:
        print('\n'.join(sorted(timers)))
        return 0
    problems += ['%s: the timer %s starts a service without environment.HS_CALLER = "timer"' % (timers[n], n) for n in sorted(set(timers) - named)]
    if not timers:
        problems.append('no timer found under %s: the check reads nothing' % root)
    for p in problems:
        print(p, file=sys.stderr)
    return 1 if problems else 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
