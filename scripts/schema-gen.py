#!/usr/bin/env python3
"""The option schema of machine.toml (config/schema.toml; docs/PLAN-modular-core.md, step 1).

  schema-gen.py write      regenerate everything derived from the schema
  schema-gen.py check      same, but change nothing: exit 1 and list what is stale (tests/schema.sh)
  schema-gen.py list       key<TAB>type<TAB>settable<TAB>secret<TAB>section<TAB>store, in file order
  schema-gen.py capabilities   key<TAB>capability, for every option that belongs to a capability (capabilities/<name>/)
  schema-gen.py settings   key<TAB>legacy file in /etc/hs (or empty), for every option with store = "settings"
  schema-gen.py defaults   key<TAB>nix expression, for every option that has a default
  schema-gen.py pages      key<TAB>page, in file order (the settings page each option is shown on, besides Advanced)
  schema-gen.py overlay [write|check|list|keys] [--packages DIR] [--out DIR]
  schema-gen.py overlay retire NAME [--packages DIR] [--out DIR]   remember the option keys of a package that is about to be removed (retired-keys.tsv)
                           the same kind of derived file for the capability packages installed on a machine (docs/PLAN-capabilities-on-machine.md):
                           reads DIR/<name>/capability.toml (default $HS_PACKAGES_DIR or /var/lib/hs/packages/current) and writes
                           capabilities.tsv, schema.overlay.json, config-keys.overlay and layout.overlay.json (the options.toml of kind = "capability"
                           packages; a key of the core or of another package is refused) into OUT (default $HS_STATE_DIR/generated or /var/lib/hs/generated); a package named like a core
                           capability is refused. Never touches the checkout. `list` prints the rows without writing.
  schema-gen.py rule KEY   type<TAB>choices<TAB>min<TAB>pattern<TAB>hint of one option (what hs sys config set checks); exit 1 if unknown

Derived files (never edit them by hand):
  machine.toml.example     the layout `hs config sync|check|list` work from
  scripts/lib/config-keys.sh   CONFIG_SETTABLE / CONFIG_SECRET
  config/defaults.nix          the plain-value defaults, read by the Nix files as `machine = defaults // <machine.toml>`
  scripts/lib/capabilities.tsv the capabilities and the settings that imply them (from capabilities/*/capability.toml)
  config/items.gen.json        every option as `hs sys config list` shows it (section, key, value, doc, flags): what the core reads
  web/src/settings/layout.gen.json  which Settings subpage shows which key, and the capability pages (from `page` and [settings])
  scripts/web-serve.py     the CONFIG_KEYS allowlist (between the two "schema:" marker comments)

The schema is a TOML file with an ordered array of [[item]] tables:
  kind = "header"   text = the opening comment of the example
  kind = "section"  title = name of a section header line
  kind = "include"  capability = "<name>" (optional keys = ["a", "b"]): an anchor. The options of capabilities/<name>/options.toml (the
                    same [[item]] tables as below, each with capability = "<name>") stand at this spot, as if written here. Without
                    `keys` it takes every option that no keyed anchor of that capability took (one such anchor per capability); with
                    `keys` only those, so one capability can have its options in several places. Order and every generated file stay
                    as if the options were written in schema.toml. A missing folder or file is skipped (the keys then come from the
                    runtime overlay, once the capability is a vendored package). Every option must be placed, none may be in schema.toml too.
  kind = "option"   key, type (bool|string|int|float|list|table), required (on in the example),
                    settable (the web interface may change it), secret (value never shown),
                    doc (the comment lines above the option), value (the option line(s), without a leading "# "),
                    default (optional: the Nix expression after `or` in configuration.nix, e.g. '"en"', 'false', 'null',
                    '[ 100 199 ]'; no default = required, or read some other way). tests/schema.sh keeps both in step.
                    capability: the folder in capabilities/ the option belongs to (its manifest capability.toml);
                    store: "machine" (default; machine.toml, Nix reads it, a change needs `hs rebuild`) or "settings"
                    (a file in /var/lib/hs/settings/, scripts read it at run time, no rebuild; scripts/lib/setting.sh);
                    legacy: the /etc/hs/<name> file Nix still writes from machine.toml for it, read as a fallback.
                    Rules for a value (checked by config-change.sh, usable by forms): choices (list), min (number),
                    pattern (regex a string must match) with hint (what to say: "a colour such as #9184d9").
                    page: the Settings subpage that shows the option (also on a section: the default of its options). One of
                    general network storage backups access updates capabilities advanced, or cap:<name> (a capabilities/ folder).
                    Order: option page, else cap:<capability> if it has `capability`, else the section page. Every option is also
                    listed on Advanced; `advanced` alone is only allowed for an option that is not settable.
A capability manifest may carry a table [settings]: icon (a Phosphor name, default puzzle-piece) and entry (true|false: a page in the
tree even without options) and status (the words of a `sys` read from scripts/lib/registry.tsv, e.g. "gateway health": the capability page shows
its rows as a status panel), apply (area and first word of the change, "gateway setup") and [[settings.steps]] (id, title, text, keys, optional question, and
[[settings.steps.options]] id, label, text, set, recommended: the guided setup of the page;
options are one question per screen and need a question). A step may carry options_from = "<words of a sys read>" (one key, a question, no options):
the page reads it and offers its rows as the choices (value, note, detail, current yes|-; current first) and falls back to a free field when the read fails or is empty. A step may carry when = { key = "value" } (shown only while every key has that
value; keys are options, values one of their choices). The same steps can be declared for a core page at the end of config/schema.toml:
[[page]] id (general network storage backups access) and [[page.steps]] like [[settings.steps]]; every step key must be settable on that page.
They reach layout.gen.json as "core" (apply is always "config apply") and "defaults" (the schema default of each key named in a step or when).
Nothing else is supported yet.
`required` false means the example shows the option commented out, i.e. it is off and has a default.
"""
import json
import os
import re
import sys
import tomllib

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), '..'))


def find_schema():
    """HS_SCHEMA, else config/schema.toml next to scripts/, else the one in the checkout beside machine.toml (the scripts
    run from a copy in /nix/store that has no config/ folder, like machine.toml.example)."""
    here = os.path.join(ROOT, 'config', 'schema.toml')
    machine = os.environ.get('HS_MACHINE_FILE') or '/etc/nixos/machine.toml'
    for c in (os.environ.get('HS_SCHEMA'), here, os.path.join(os.path.dirname(machine), 'config', 'schema.toml')):
        if c and os.path.exists(c):
            return c
    return here


SCHEMA = find_schema()
EXAMPLE = os.path.join(ROOT, 'machine.toml.example')
KEYS_SH = os.path.join(ROOT, 'scripts', 'lib', 'config-keys.sh')
CAPS_TSV = os.path.join(ROOT, 'scripts', 'lib', 'capabilities.tsv')
DEFAULTS_NIX = os.path.join(ROOT, 'config', 'defaults.nix')
ITEMS_JSON = os.path.join(ROOT, 'config', 'items.gen.json')
# a default that is a plain Nix value (string, number, true/false/null, list of those) can go into config/defaults.nix;
# one that refers to another binding (siteName: hostName) stays an `or` in configuration.nix
LITERAL = re.compile(r'^("[^"\\$]*"|-?[0-9]+|true|false|null|\[[ 0-9a-z"-]*\])$')
WEB = os.path.join(ROOT, 'scripts', 'web-serve.py')
TYPES = ('bool', 'string', 'int', 'float', 'list', 'table')
LAYOUT_JSON = os.path.join(ROOT, 'web', 'src', 'settings', 'layout.gen.json')
PAGES = ('general', 'network', 'storage', 'backups', 'access', 'updates', 'capabilities', 'advanced')
SETTINGS_KEYS = ('icon', 'entry', 'status', 'apply', 'steps')
REGISTRY = os.path.join(ROOT, 'scripts', 'lib', 'registry.tsv')
SECTION_FILL = 76
WEB_BEGIN = '# schema:begin CONFIG_KEYS (generated by scripts/schema-gen.py; edit config/schema.toml)'
WEB_END = '# schema:end CONFIG_KEYS'


def die(msg):
    print('schema-gen: ' + msg, file=sys.stderr)
    sys.exit(2)


def has_capability(name):
    """capabilities/<name>/ exists. The scripts also run from a copy in /nix/store that has no capabilities/ folder (see find_schema):
    there nothing can be checked, and the checkout has been checked when the schema was generated."""
    cdir = os.path.join(ROOT, 'capabilities')
    return not os.path.isdir(cdir) or os.path.isdir(os.path.join(cdir, name))


def check_page(it, what):
    """`page` of a section or an option: a page id, or cap:<name> where capabilities/<name>/ exists (the settable rule is checked later)"""
    if 'page' not in it:
        return
    pg = it['page']
    if pg in PAGES:
        return
    if isinstance(pg, str) and pg.startswith('cap:') and re.fullmatch(r'[a-z][a-z0-9-]*', pg[4:]) and has_capability(pg[4:]):
        return
    die('%s: page must be one of %s or cap:<name> of a folder in capabilities/ (got %r)' % (what, ' '.join(PAGES), pg))


def capabilities_dir(schema=None):
    """capabilities/ beside the config/ folder of the schema (the checkout), else the one next to scripts/"""
    beside = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(schema or SCHEMA))), 'capabilities')
    return beside if os.path.isdir(beside) else os.path.join(ROOT, 'capabilities')


def expand_includes(items, schema=None):
    """The items with every kind = "include" anchor replaced by the options of capabilities/<name>/options.toml (see the docstring)."""
    cdir = capabilities_dir(schema)
    files, claimed, anchors = {}, {}, {}
    for it in items:
        if it.get('kind') != 'include':
            continue
        cap = it.get('capability')
        if not (isinstance(cap, str) and re.fullmatch(r'[a-z][a-z0-9-]*', cap)):
            die('include: capability must be a name like "tailscale" (got %r)' % (cap,))
        keys = it.get('keys')
        if keys is not None and not (isinstance(keys, list) and keys and all(isinstance(k, str) for k in keys)):
            die('include %s: keys must be a non-empty list of option keys' % cap)
        if cap not in files:
            f = os.path.join(cdir, cap, 'options.toml')
            files[cap] = None
            if os.path.isfile(f):
                try:
                    with open(f, 'rb') as fh:
                        files[cap] = tomllib.load(fh).get('item', [])
                except (tomllib.TOMLDecodeError, OSError) as e:
                    die('%s: %s' % (f, e))
        anchors.setdefault(cap, []).append(keys)
        if keys is not None:
            claimed.setdefault(cap, set()).update(keys)
    out = []
    for it in items:
        if it.get('kind') != 'include':
            out.append(it)
            continue
        cap, keys = it['capability'], it.get('keys')
        found = files[cap]
        if found is None:
            continue
        have = [o.get('key') for o in found]
        for o in found:
            if not isinstance(o, dict) or o.get('kind') != 'option' or o.get('capability') != cap:
                die('capabilities/%s/options.toml: every [[item]] must be kind = "option" with capability = "%s" (%r)' % (cap, cap, o.get('key') if isinstance(o, dict) else o))
        if keys is None:
            if sum(1 for a in anchors[cap] if a is None) > 1:
                die('include %s: only one anchor without keys' % cap)
            out.extend(o for o in found if o['key'] not in claimed.get(cap, ()))
        else:
            for k in keys:
                if k not in have:
                    die('include %s: no option %s in capabilities/%s/options.toml' % (cap, k, cap))
            out.extend(o for o in found if o['key'] in keys)
    for cap, found in files.items():
        if found and None not in anchors[cap]:
            left = [o.get('key') for o in found if o.get('key') not in claimed.get(cap, ())]
            if left:
                die('capabilities/%s/options.toml: not placed by any include in schema.toml: %s' % (cap, ' '.join(left)))
    return out


def load():
    with open(SCHEMA, 'rb') as f:
        data = tomllib.load(f)
    items = data.get('item')
    if not items:
        die('%s has no [[item]]' % SCHEMA)
    items = expand_includes(items)
    seen = set()
    for it in items:
        kind = it.get('kind')
        if kind == 'header' and 'text' in it:
            continue
        if kind == 'section' and 'title' in it:
            check_page(it, it['title'])
            continue
        if kind == 'option':
            key = it.get('key')
            if not key or key in seen:
                die('option key missing or twice: %r' % key)
            seen.add(key)
            if it.get('type') not in TYPES:
                die('%s: type must be one of %s' % (key, '|'.join(TYPES)))
            for f in ('required', 'settable', 'secret'):
                if not isinstance(it.get(f), bool):
                    die('%s: %s must be true or false' % (key, f))
            if not it.get('doc') or not it.get('value'):
                die('%s: doc and value are required' % key)
            if 'default' in it and not (isinstance(it['default'], str) and it['default'].strip()):
                die('%s: default must be a non-empty Nix expression (a string)' % key)
            if 'capability' in it and not (isinstance(it['capability'], str) and re.fullmatch(r'[a-z][a-z0-9-]*', it['capability'])):
                die('%s: capability must be a name like "metrics"' % key)
            check_page(it, key)
            if it.get('store', 'machine') not in ('machine', 'settings'):
                die('%s: store must be machine or settings' % key)
            if 'legacy' in it and it.get('store') != 'settings':
                die('%s: legacy only fits store = "settings"' % key)
            if 'choices' in it and not (isinstance(it['choices'], list) and it['choices']):
                die('%s: choices must be a non-empty list' % key)
            if 'min' in it and it['type'] not in ('int', 'float'):
                die('%s: min only fits a number' % key)
            if 'pattern' in it:
                if it['type'] != 'string' or not it.get('hint'):
                    die('%s: pattern needs type string and a hint' % key)
                try:
                    re.compile(it['pattern'])
                except re.error as e:
                    die('%s: bad pattern: %s' % (key, e))
            if it['settable'] and it['secret']:
                die('%s: a secret option cannot be settable from the web' % key)
            continue
        die('bad item: %r' % (it,))
    return items


def section_line(title):
    return ('# ═══ %s ' % title).ljust(SECTION_FILL, '═')


def render_example(items):
    """Only options with store = "machine" are in the example; a section with none left is dropped too."""
    blocks, section = [], None
    for it in items:
        if it['kind'] == 'header':
            blocks.append(it['text'])
        elif it['kind'] == 'section':
            section = section_line(it['title'])
        elif it.get('store', 'machine') == 'machine':
            if section:
                blocks.append(section)
                section = None
            value = it['value'] if it['required'] else '# ' + it['value']
            blocks.append(it['doc'] + '\n' + value)
    return '\n\n'.join(blocks) + '\n'


def options(items):
    return [it for it in items if it['kind'] == 'option']


def render_keys_sh(items):
    opts = options(items)
    return (
        '# shellcheck shell=bash\n'
        '# GENERATED by scripts/schema-gen.py from config/schema.toml: edit the schema, then run `python3 scripts/schema-gen.py write`.\n'
        '# The options of machine.toml the web interface may change (hs sys config plan|start set), and the ones whose value is\n'
        '# never shown. Read by config-read.sh (settable=yes|no) and config-change.sh; scripts/web-serve.py gets the same names.\n'
        'export CONFIG_SETTABLE="%s"\n'
        'export CONFIG_SECRET="%s"\n' % (' '.join(o['key'] for o in opts if o['settable']),
                                  ' '.join(o['key'] for o in opts if o['secret'])))


def render_web(text, items):
    keys = [o['key'] for o in options(items) if o['settable']]
    lines, cur = [], ''
    for k in keys:
        piece = ('|' if cur else '') + k
        if len(cur) + len(piece) > 100:
            lines.append(cur + '|')
            cur = k
        else:
            cur += piece
    lines.append(cur)
    body = 'CONFIG_KEYS = (' + '\n               '.join('"%s"' % l for l in lines) + ')\n'
    pat = re.compile(re.escape(WEB_BEGIN) + r'\n.*?' + re.escape(WEB_END), re.S)
    if not pat.search(text):
        die('%s has no schema markers around CONFIG_KEYS' % WEB)
    return pat.sub(lambda m: WEB_BEGIN + '\n' + body + WEB_END, text, count=1)


def manifests():
    """name -> manifest of every capabilities/<name>/capability.toml"""
    out = {}
    cdir = os.path.join(ROOT, 'capabilities')
    if os.path.isdir(cdir):
        for name in sorted(os.listdir(cdir)):
            f = os.path.join(cdir, name, 'capability.toml')
            if os.path.isfile(f):
                with open(f, 'rb') as fh:
                    out[name] = tomllib.load(fh)
    return out


def render_caps_tsv(items):
    """scripts/lib/capabilities.tsv for capability.sh and web-serve.py (the scripts run from a copy that has no capabilities/ folder):
    name <TAB> implied_by (comma separated runtime settings) <TAB> title"""
    rows = ['# GENERATED by scripts/schema-gen.py from capabilities/*/capability.toml: edit the manifest, then run `python3 scripts/schema-gen.py write`.',
            '# name<TAB>implied_by (runtime settings that switch it on, comma separated)<TAB>title']
    for name, m in manifests().items():
        if m.get('name') != name:
            die('capabilities/%s/capability.toml: name must be %s' % (name, name))
        rows.append('\t'.join([name, ','.join(m.get('implied_by', [])), m.get('title', name)]))
    return '\n'.join(rows) + '\n'


def overlay_rows(pkgdir):
    """Rows of the installed capability packages for the overlay capabilities.tsv (same columns as the core file). A package whose manifest is
    wrong, or that shares its name with a core capability (the core wins, nothing is shadowed), makes the whole run fail with the reason."""
    core = set(manifests())
    rows, bad = [], overlay_clashes(pkgdir)
    if os.path.isdir(pkgdir):
        for name in sorted(os.listdir(pkgdir)):
            f = os.path.join(pkgdir, name, 'capability.toml')
            if not os.path.isfile(f):
                f = os.path.join(pkgdir, name, 'package.toml')     # a capability package (kind = "capability") has only the one manifest
                if not os.path.isfile(f) or not _is_capability_pkg(f):
                    continue
            try:
                with open(f, 'rb') as fh:
                    m = tomllib.load(fh)
            except (tomllib.TOMLDecodeError, OSError) as e:
                die('%s: %s' % (f, e))
            if m.get('name') != name:
                die('%s: name must be %s' % (f, name))
            if name in core:
                die('%s: %s is a core capability; a package may not shadow it' % (f, name))
            if name in bad:
                continue
            imp = m.get('implied_by', [])
            if not isinstance(imp, list) or not all(isinstance(x, str) and re.fullmatch(r'[A-Za-z][A-Za-z0-9]*', x) for x in imp):
                die('%s: implied_by must be a list of setting names' % f)
            rows.append('\t'.join([name, ','.join(imp), str(m.get('title', name)).replace('\t', ' ')]))
    return rows


def render_overlay_tsv(pkgdir):
    return '\n'.join(['# GENERATED on this machine by `schema-gen.py overlay` from the installed capability packages: never edit.',
                      '# name<TAB>implied_by (runtime settings that switch it on, comma separated)<TAB>title'] + overlay_rows(pkgdir)) + '\n'


OPTION_FIELDS = ('key', 'type', 'store', 'default', 'description', 'settable', 'secret', 'choices', 'min', 'pattern', 'hint', 'page', 'legacy')
KEY_RE = re.compile(r'[a-z][A-Za-z0-9]*')


def _is_capability_pkg(path):
    try:
        with open(path, 'rb') as fh:
            return tomllib.load(fh).get('kind') == 'capability'
    except (tomllib.TOMLDecodeError, OSError):
        return False


def overlay_clashes(pkgdir):
    """{package: reason} for every package whose option key is a key of the core schema or of another package. The core always wins; two packages
    that share a key are both refused, so the result does not depend on the order. A refused package brings none of its options (fail closed)."""
    core = {o['key'] for o in options(load())}
    owners, bad = {}, {}
    for name, items in _overlay_items(pkgdir).items():
        for it in items:
            owners.setdefault(it['key'], []).append(name)
    for key, names in owners.items():
        for n in names:
            other = 'core' if key in core else next((q for q in names if q != n), None)
            if other and n not in bad:
                bad[n] = 'option %s is also defined by %s' % (key, other)
    return bad


def overlay_options(pkgdir):
    """Options of the installed capability packages (options.toml named by package.toml): a list of normalised dicts, sorted by package name and
    file order, without the packages that overlay_clashes refuses. Every [[item]] carries capability = <package>; any other mistake makes the whole
    run fail with the reason (install then leaves the package inactive and the previous overlay in place)."""
    bad = overlay_clashes(pkgdir)
    return [o for n, items in _overlay_items(pkgdir).items() if n not in bad for o in items]


def _overlay_items(pkgdir):
    """{package: normalised options} of every capability package that names an options.toml, sorted by package name; clashes are not looked at"""
    out = {}
    if not os.path.isdir(pkgdir):
        return out
    for name in sorted(os.listdir(pkgdir)):
        f = os.path.join(pkgdir, name, 'package.toml')
        if not os.path.isfile(f):
            continue
        try:
            with open(f, 'rb') as fh:
                m = tomllib.load(fh)
        except (tomllib.TOMLDecodeError, OSError) as e:
            die('%s: %s' % (f, e))
        if m.get('kind') != 'capability' or not m.get('options'):
            continue
        of = os.path.join(pkgdir, name, str(m['options']))
        try:
            with open(of, 'rb') as fh:
                items = tomllib.load(fh).get('item', [])
        except (tomllib.TOMLDecodeError, OSError) as e:
            die('%s: %s' % (of, e))
        for it in items:
            key = it.get('key') if isinstance(it, dict) else None
            where = '%s: %s' % (name, key)
            if not isinstance(key, str) or not KEY_RE.fullmatch(key):
                die('%s: option key must look like gatewayPort (got %r)' % (name, key))
            if it.get('capability') != name:
                die('%s: capability must be "%s"' % (where, name))
            if it.get('type') not in TYPES:
                die('%s: type must be one of %s' % (where, '|'.join(TYPES)))
            if it.get('store', 'machine') not in ('machine', 'settings'):
                die('%s: store must be machine or settings' % where)
            for b in ('settable', 'secret'):
                if b in it and not isinstance(it[b], bool):
                    die('%s: %s must be true or false' % (where, b))
            if it.get('settable') and it.get('secret'):
                die('%s: a secret option cannot be settable from the web' % where)
            if 'choices' in it and not (isinstance(it['choices'], list) and it['choices']):
                die('%s: choices must be a non-empty list' % where)
            if 'pattern' in it:
                if it['type'] != 'string' or not it.get('hint'):
                    die('%s: pattern needs type string and a hint' % where)
                try:
                    re.compile(it['pattern'])
                except re.error as e:
                    die('%s: bad pattern: %s' % (where, e))
            row = {k: it[k] for k in OPTION_FIELDS if k in it}
            row.setdefault('store', 'machine')
            row.setdefault('settable', False)
            row.setdefault('secret', False)
            row['capability'] = name
            out.setdefault(name, []).append(row)
    return out


def render_overlay_schema(pkgdir):
    """schema.overlay.json: the same inputs give the same bytes (sorted keys, fixed separators, no time stamp)"""
    return json.dumps({'items': overlay_options(pkgdir)}, sort_keys=True, separators=(',', ':'), ensure_ascii=False) + '\n'


def render_overlay_keys(pkgdir):
    """config-keys.overlay: key<TAB>settable|-<TAB>secret|-<TAB>store<TAB>capability, one line per option"""
    rows = ['# GENERATED on this machine by `schema-gen.py overlay` from the options.toml of the installed capability packages: never edit.',
            '# key<TAB>settable (yes|-)<TAB>secret (yes|-)<TAB>store<TAB>capability']
    for o in overlay_options(pkgdir):
        rows.append('\t'.join([o['key'], 'yes' if o['settable'] else '-', 'yes' if o['secret'] else '-', o['store'], o['capability']]))
    return '\n'.join(rows) + '\n'


def toml_value(v):
    """a TOML literal for a default of an option of a package (scalars and lists of scalars)"""
    if isinstance(v, bool):
        return 'true' if v else 'false'
    if isinstance(v, (int, float)) or isinstance(v, str):
        return json.dumps(v, ensure_ascii=False)
    if isinstance(v, list) and all(isinstance(x, (str, int, float, bool)) for x in v):
        return '[' + ', '.join(toml_value(x) for x in v) + ']'
    die('a default must be a string, a number, a boolean or a list of them (got %r)' % (v,))


def render_overlay_example(pkgdir, core_example):
    """The layout `hs config sync|check|list` work from on this machine: the core machine.toml.example, unchanged, followed by one section per
    package with the options that live in machine.toml (store = "machine"; every one off, with its default). Empty string when there is none."""
    mine = [o for o in overlay_options(pkgdir) if o['store'] == 'machine']
    if not mine:
        return ''
    blocks, last = [], None
    for o in mine:
        if 'default' not in o:
            die('%s: %s: an option in machine.toml needs a default (the module reads hs.machine.%s or <default>)' % (o['capability'], o['key'], o['key']))
        if o['capability'] != last:
            blocks.append(section_line('Package ' + o['capability']))
            last = o['capability']
        doc = ' '.join(str(o.get('description', o['key'])).split())
        blocks.append('# %s\n# %s = %s' % (doc, o['key'], toml_value(o['default'])))
    return core_example.rstrip('\n') + '\n\n' + '\n\n'.join(blocks) + '\n'


def generated_options():
    """the options of the installed capability packages, as `overlay write` left them (schema.overlay.json); [] when there is none"""
    path = os.path.join(os.environ.get('HS_GENERATED_DIR') or os.path.join(os.environ.get('HS_STATE_DIR') or '/var/lib/hs', 'generated'),
                        'schema.overlay.json')
    try:
        with open(path, encoding='utf-8') as f:
            return json.load(f).get('items', [])
    except (OSError, ValueError):
        return []


RETIRED_HEAD = ['# GENERATED on this machine by `hs pkg remove`: the options of capability packages that were removed. `hs config check` says',
                '# "unused, capability X removed" for such a key in machine.toml instead of "unknown option". Never an error.',
                '# key<TAB>capability<TAB>version']


def read_retired(out):
    path = os.path.join(out, 'retired-keys.tsv')
    rows = {}
    if os.path.isfile(path):
        for line in read(path).splitlines():
            f = line.split('\t')
            if line and not line.startswith('#') and len(f) == 3:
                rows[f[0]] = f
    return rows


def write_retired(out, rows):
    path = os.path.join(out, 'retired-keys.tsv')
    if not rows:
        if os.path.exists(path):
            os.remove(path)
        return
    text = '\n'.join(RETIRED_HEAD + ['\t'.join(rows[k]) for k in sorted(rows)]) + '\n'
    if os.path.isfile(path) and read(path) == text:
        return
    os.makedirs(out, exist_ok=True)
    with open(path + '.tmp', 'w', encoding='utf-8', newline='\n') as f:
        f.write(text)
    os.replace(path + '.tmp', path)


def retire_package(pkgdir, name, out):
    """Before `hs pkg remove <name>` deletes the folder: remember the keys of its options.toml (key, capability, version) in retired-keys.tsv.
    A key that is an option of the core or of an installed package is not retired. Returns the keys."""
    try:
        with open(os.path.join(pkgdir, name, 'package.toml'), 'rb') as f:
            m = tomllib.load(f)
        if m.get('kind') != 'capability' or not m.get('options'):
            return []
        with open(os.path.join(pkgdir, name, str(m['options'])), 'rb') as f:
            keys = [it['key'] for it in tomllib.load(f).get('item', []) if isinstance(it.get('key'), str)]
    except (OSError, tomllib.TOMLDecodeError):
        return []
    rows = read_retired(out)
    for k in keys:
        rows[k] = [k, name, str(m.get('version', '-')).replace('\t', ' ')]
    write_retired(out, rows)
    return keys


def render_overlay_layout(pkgdir):
    """layout.overlay.json: the Settings page of every option of an installed capability package (`cap:<name>`) and the package's page entry
    (title, icon, entry), the same shape as keys and caps of web/src/settings/layout.gen.json. [settings] icon / entry of package.toml are optional.
    The same inputs give the same bytes."""
    opts = overlay_options(pkgdir)
    keys = {o['key']: 'cap:' + o['capability'] for o in opts}
    caps = {}
    for name in sorted({o['capability'] for o in opts}):
        with open(os.path.join(pkgdir, name, 'package.toml'), 'rb') as fh:
            m = tomllib.load(fh)
        st = m.get('settings', {})
        if not isinstance(st, dict):
            die('%s: [settings] must be a table' % name)
        icon = st.get('icon', 'puzzle-piece')
        if not (isinstance(icon, str) and re.fullmatch(r'[a-z][a-z0-9-]*', icon)):
            die('%s: [settings] icon must be a Phosphor name' % name)
        if 'entry' in st and not isinstance(st['entry'], bool):
            die('%s: [settings] entry must be true or false' % name)
        caps[name] = {'title': str(m.get('title', name)), 'icon': icon, 'entry': bool(st.get('entry', True))}
    return json.dumps({'keys': keys, 'caps': caps}, sort_keys=True, separators=(',', ':'), ensure_ascii=False) + '\n'


def overlay_main(rest):
    def opt(flag, default):
        return rest[rest.index(flag) + 1] if flag in rest and rest.index(flag) + 1 < len(rest) else default
    pkgdir = opt('--packages', os.environ.get('HS_PACKAGES_DIR') or '/var/lib/hs/packages/current')
    out = opt('--out', os.path.join(os.environ.get('HS_STATE_DIR') or '/var/lib/hs', 'generated'))
    mode = rest[0] if rest and not rest[0].startswith('--') else 'write'
    if mode == 'retire':
        if len(rest) < 2 or rest[1].startswith('--'):
            print('overlay retire <name> [--packages DIR] [--out DIR]', file=sys.stderr)
            return 2
        for k in retire_package(pkgdir, rest[1], out):
            print('retired ' + k)
        return 0
    refused = overlay_clashes(pkgdir)
    for n, why in sorted(refused.items()):
        print('%s: %s' % (n, why), file=sys.stderr)
    files = [('capabilities.tsv', render_overlay_tsv(pkgdir)), ('schema.overlay.json', render_overlay_schema(pkgdir)),
             ('config-keys.overlay', render_overlay_keys(pkgdir)), ('layout.overlay.json', render_overlay_layout(pkgdir))]
    core_example = opt('--example', os.path.join(ROOT, 'machine.toml.example'))
    merged = render_overlay_example(pkgdir, read(core_example)) if os.path.isfile(core_example) else ''
    if merged:
        files.append(('machine.toml.example', merged))
    if mode == 'list':
        print(''.join(l for l in files[0][1].splitlines(True) if not l.startswith('#')), end='')
        return 0
    if mode == 'keys':
        print(''.join(l for l in files[2][1].splitlines(True) if not l.startswith('#')), end='')
        return 0
    stale = [(n, w) for n, w in files if not os.path.exists(os.path.join(out, n)) or read(os.path.join(out, n)) != w]
    gone = os.path.join(out, 'machine.toml.example')     # left over from a package that is no longer installed
    gone = gone if not merged and os.path.isfile(gone) and os.path.isfile(core_example) else ''
    if mode == 'check':
        if stale or gone:
            print('stale (run: python3 scripts/schema-gen.py overlay write):\n  ' + '\n  '.join([os.path.join(out, n) for n, _ in stale] + ([gone] if gone else [])))
        return 1 if stale or gone or refused else 0
    if mode != 'write':
        print('overlay: write, check, list or keys', file=sys.stderr)
        return 2
    live = {o['key'] for o in overlay_options(pkgdir)}
    rows = read_retired(out)
    if any(k in live for k in rows):
        write_retired(out, {k: v for k, v in rows.items() if k not in live})
    if gone:
        os.remove(gone)
        print('removed ' + gone)
    if stale:
        os.makedirs(out, exist_ok=True)
    for n, w in stale:
        path = os.path.join(out, n)
        tmp = path + '.tmp'
        with open(tmp, 'w', encoding='utf-8', newline='\n') as f:
            f.write(w)
        os.replace(tmp, path)
        print('wrote ' + path)
    return 1 if refused else 0     # the clean packages are written; the refused ones are named on stderr


def read(path):
    with open(path, 'rb') as f:
        return f.read().decode('utf-8').replace('\r\n', '\n')


def render_defaults_nix(items):
    """config/defaults.nix: the default of every option whose default is a plain value. configuration.nix, install.nix and the
    capability modules read `machine = defaults // <machine.toml>`, so a default is written down once, in the schema."""
    rows = ['# GENERATED by scripts/schema-gen.py from config/schema.toml: edit the schema, then run `python3 scripts/schema-gen.py write`.',
            '# The defaults of the options of machine.toml (the ones that are a plain value). configuration.nix reads',
            '# `machine = defaults // (machine.toml)`. A default that refers to another setting stays an `or` in configuration.nix.',
            '{']
    for it in options(items):
        if 'default' in it and LITERAL.match(it['default']):
            rows.append('  %s = %s;' % (it['key'], it['default']))
    rows.append('}')
    return '\n'.join(rows) + '\n'


def page_rows(items):
    """[(key, page)] in file order: option page > cap:<capability> > section page; an option without any dies"""
    rows, sect = [], None
    for it in items:
        if it['kind'] == 'section':
            sect = it
        elif it['kind'] == 'option':
            pg = it.get('page') or ('cap:' + it['capability'] if 'capability' in it else None) or (sect or {}).get('page')
            if not pg:
                die('%s: no settings page (set `page` on the option or on its section, or give it a `capability`)' % it['key'])
            if pg == 'advanced' and it['settable']:
                die('%s: page advanced is only for options that are not settable' % it['key'])
            if pg.startswith('cap:') and not has_capability(pg[4:]):
                die('%s: page %s names no folder in capabilities/' % (it['key'], pg))
            rows.append((it['key'], pg))
    return rows


def sys_rows():
    """the names (`sys gateway health`) of the sys rows of scripts/lib/registry.tsv"""
    with open(REGISTRY, encoding='utf-8') as f:
        return {ln.split('	')[1] for ln in f.read().splitlines() if ln.startswith('sys	') and ln.count('	') >= 2}


def check_steps(where, st, option_keys, choices):
    """apply and steps (+ options) of one manifest or core page, validated; returns the list for the layout.
    where: the message prefix; choices: {option key: [str(choice)]} of the options that have a choices list"""
    if 'apply' in st:
        if not (isinstance(st['apply'], str) and re.fullmatch(r'[a-z][a-z0-9-]*( [a-z0-9][a-z0-9-]*)*', st['apply'])):
            die('%s apply must be the area and first word of a change (e.g. "gateway setup")' % where)
        if not st.get('steps'):
            die('%s apply needs steps' % where)
    raw = st.get('steps', [])
    if not isinstance(raw, list) or not all(isinstance(s, dict) for s in raw):
        die('%s steps must be an array of tables ([[settings.steps]])' % where)
    if raw and 'apply' not in st:
        die('%s steps need apply' % where)
    out, ids = [], set()
    for s in raw:
        for k in s:
            if k not in ('id', 'title', 'text', 'keys', 'question', 'options', 'when', 'options_from'):
                die('%s steps: %s is not supported' % (where, k))
        sid = s.get('id')
        if not (isinstance(sid, str) and re.fullmatch(r'[a-z][a-z0-9-]*', sid)) or sid in ids:
            die('%s step id missing, malformed or twice: %r' % (where, sid))
        ids.add(sid)
        for f in ('title', 'text'):
            if not (isinstance(s.get(f), str) and s[f].strip()):
                die('%s step %s: %s must be a non-empty string' % (where, sid, f))
        keys = s.get('keys', [])
        if not (isinstance(keys, list) and all(isinstance(k, str) for k in keys)):
            die('%s step %s: keys must be a list of option names' % (where, sid))
        for k in keys:
            if k not in option_keys:
                die('%s step %s: key %s is no option in config/schema.toml' % (where, sid, k))
        if 'question' in s and not (isinstance(s['question'], str) and s['question'].strip()):
            die('%s step %s: question must be a non-empty string' % (where, sid))
        when = s.get('when')
        if 'when' in s:
            if not (isinstance(when, dict) and when):
                die('%s step %s: when must be a non-empty table of option = value' % (where, sid))
            for k, v in when.items():
                if k not in option_keys:
                    die('%s step %s: when key %s is no option in config/schema.toml' % (where, sid, k))
                if not isinstance(v, str):
                    die('%s step %s: the when value of %s must be a string' % (where, sid, k))
                if k in choices and v not in choices[k]:
                    die('%s step %s: when value %s is not one of the choices of %s' % (where, sid, v, k))
        of = s.get('options_from')
        if 'options_from' in s:
            if not (isinstance(of, str) and re.fullmatch(r'[a-z][a-z0-9-]*( [a-z0-9][a-z0-9-]*)*', of)) or 'sys ' + of not in sys_rows():
                die('%s step %s: options_from must be the words of a sys read in scripts/lib/registry.tsv' % (where, sid))
            if 'question' not in s or len(keys) != 1 or 'options' in s:
                die('%s step %s: options_from needs a question, exactly one key and no options' % (where, sid))
        raw_opts = s.get('options', [])
        if 'options' in s and not (isinstance(raw_opts, list) and raw_opts):
            die('%s step %s: options must be a non-empty array of tables' % (where, sid))
        if raw_opts and 'question' not in s:
            die('%s step %s: options need a question' % (where, sid))
        options, oids, rec = [], set(), 0
        for o in raw_opts:
            oid = o.get('id') if isinstance(o, dict) else None
            if not (isinstance(oid, str) and re.fullmatch(r'[a-z][a-z0-9-]*', oid)) or oid in oids:
                die('%s step %s: option id missing, malformed or twice: %r' % (where, sid, oid))
            oids.add(oid)
            for k in o:
                if k not in ('id', 'label', 'text', 'set', 'recommended'):
                    die('%s step %s option %s: %s is not supported' % (where, sid, oid, k))
            for f in ('label', 'text'):
                if not (isinstance(o.get(f), str) and o[f].strip()):
                    die('%s step %s option %s: %s must be a non-empty string' % (where, sid, oid, f))
            if 'recommended' in o and not isinstance(o['recommended'], bool):
                die('%s step %s option %s: recommended must be true or false' % (where, sid, oid))
            rec += 1 if o.get('recommended') else 0
            sets = o.get('set')
            if not (isinstance(sets, dict) and sets):
                die('%s step %s option %s: set must be a non-empty table' % (where, sid, oid))
            for k, v in sets.items():
                if k not in keys:
                    die('%s step %s option %s: %s is not one of the step keys' % (where, sid, oid, k))
                if not isinstance(v, str):
                    die('%s step %s option %s: the value of %s must be a string' % (where, sid, oid, k))
                if k in choices and v not in choices[k]:
                    die('%s step %s option %s: %s is not one of the choices of %s' % (where, sid, oid, v, k))
            options.append({'id': oid, 'label': o['label'], 'text': o['text'], 'set': sets, 'recommended': bool(o.get('recommended'))})
        if rec > 1:
            die('%s step %s: at most one option may be recommended' % (where, sid))
        step = {'id': sid, 'title': s['title'], 'text': s['text'], 'keys': keys}
        if 'question' in s:
            step['question'] = s['question']
        if when:
            step['when'] = when
        if of:
            step['options_from'] = of
        if options:
            step['options'] = options
        out.append(step)
    return out


CORE_PAGES = ('general', 'network', 'storage', 'backups', 'access')


def check_pages(pages, items, option_keys, choices):
    """[[page]] of config/schema.toml (guided setup of a core Settings page); returns ({page: {apply, steps}}, keys named in steps or when)"""
    rows = dict(page_rows(items))
    settable = {it['key'] for it in items if it.get('kind') == 'option' and it['settable']}
    core, used = {}, set()
    if not isinstance(pages, list) or not all(isinstance(p, dict) for p in pages):
        die('config/schema.toml: [[page]] must be an array of tables')
    for p in pages:
        for k in p:
            if k not in ('id', 'steps'):
                die('config/schema.toml: [[page]] %s is not supported' % k)
        pid = p.get('id')
        if pid not in CORE_PAGES or pid in core:
            die('config/schema.toml: [[page]] id must be one of %s, once each (got %r)' % (' '.join(CORE_PAGES), pid))
        if not p.get('steps'):
            die('config/schema.toml: [[page]] %s needs steps' % pid)
        where = 'config/schema.toml: [[page]] %s' % pid
        for s in p['steps'] if isinstance(p['steps'], list) else []:
            for k in (s.get('keys', []) if isinstance(s, dict) else []):
                if k in option_keys and (k not in settable or rows.get(k) != pid):
                    die('%s: key %s is not settable on page %s' % (where, k, pid))
        steps = check_steps(where, {'apply': 'config apply', 'steps': p['steps']}, option_keys, choices)
        for s in steps:
            used.update(s['keys'])
            used.update(s.get('when', {}))
        core[pid] = {'apply': 'config apply', 'steps': steps}
    return core, used


def render_settings_layout(items, pages):
    """web/src/settings/layout.gen.json: the page of every key, the capability pages (title, icon, entry) and the core wizards for the Settings tree"""
    keys = dict(page_rows(items))
    option_keys = {it['key'] for it in items if it.get('kind') == 'option'}
    choices = {it['key']: [str(c) for c in it['choices']] for it in items if it.get('kind') == 'option' and it.get('choices')}
    with_opts = {pg[4:] for pg in keys.values() if pg.startswith('cap:')}
    caps = {}
    for name, m in manifests().items():
        st = m.get('settings', {})
        if not isinstance(st, dict):
            die('capabilities/%s/capability.toml: [settings] must be a table' % name)
        for k in st:
            if k not in SETTINGS_KEYS:
                die('capabilities/%s/capability.toml: [settings] %s is not supported yet' % (name, k))
        if 'entry' in st and not isinstance(st['entry'], bool):
            die('capabilities/%s/capability.toml: [settings] entry must be true or false' % name)
        if 'icon' in st and not (isinstance(st['icon'], str) and re.fullmatch(r'[a-z][a-z0-9-]*', st['icon'])):
            die('capabilities/%s/capability.toml: [settings] icon must be a Phosphor name' % name)
        caps[name] = {'title': m.get('title', name), 'icon': st.get('icon', 'puzzle-piece'), 'entry': bool(st.get('entry', name in with_opts))}
        if 'status' in st:
            if not (isinstance(st['status'], str) and re.fullmatch(r'[a-z][a-z0-9-]*( [a-z0-9][a-z0-9-]*)*', st['status'])):
                die('capabilities/%s/capability.toml: [settings] status must be the words of a sys read' % name)
            if 'sys ' + st['status'] not in sys_rows():
                die('capabilities/%s/capability.toml: [settings] status "%s" names no sys row in scripts/lib/registry.tsv' % (name, st['status']))
            caps[name]['status'] = st['status']
        steps = check_steps('capabilities/%s/capability.toml: [settings]' % name, st, option_keys, choices)
        if 'apply' in st:
            caps[name]['apply'] = st['apply']
        if steps:
            caps[name]['steps'] = steps
    core, used = check_pages(pages, items, option_keys, choices)
    for c in caps.values():
        for s in c.get('steps', []):
            used.update(s['keys'])
            used.update(s.get('when', {}))
    defaults = {}
    for it in items:
        if it.get('kind') == 'option' and it['key'] in used and 'default' in it and LITERAL.match(it['default']):
            d = it['default']
            defaults[it['key']] = '' if d == 'null' else (d[1:-1] if d.startswith('"') else d)
    doc = {'pages': list(PAGES), 'keys': keys, 'caps': caps, 'core': core, 'defaults': defaults}
    return json.dumps(doc, indent=1, ensure_ascii=False) + '\n'


def render_items_json(items):
    """config/items.gen.json: the options in file order after the includes, each with the section it stands in. `hs sys config list` of the core
    reads it, so the core does not repeat expand_includes. `value` and `doc` stay the text of the schema: the core formats them. `choices`, `min`,
    `pattern` and `hint` are there when the option has them: the rule `hs config set` checks a value against."""
    rows, section = [], ''
    for it in items:
        if it.get('kind') == 'section':
            section = it['title']
        elif it.get('kind') == 'option':
            row = {'section': section, 'key': it['key'], 'value': it['value'], 'doc': it['doc'], 'settable': it['settable'],
                   'secret': it['secret'], 'store': it.get('store', 'machine'), 'legacy': it.get('legacy', '')}
            for rule in ('choices', 'min', 'pattern', 'hint'):   # what `hs config set` checks a value against (`rule` below)
                if rule in it:
                    row[rule] = it[rule]
            rows.append(row)
    return json.dumps({'items': rows}, indent=1, ensure_ascii=False) + '\n'


def targets(items):
    with open(SCHEMA, 'rb') as f:
        pages = tomllib.load(f).get('page', [])
    return [
        (EXAMPLE, render_example(items)),
        (KEYS_SH, render_keys_sh(items)),
        (CAPS_TSV, render_caps_tsv(items)),
        (LAYOUT_JSON, render_settings_layout(items, pages)),
        (DEFAULTS_NIX, render_defaults_nix(items)),
        (ITEMS_JSON, render_items_json(items)),
        (WEB, render_web(read(WEB), items)),
    ]


def main(argv):
    if hasattr(sys.stdout, 'reconfigure'):
        sys.stdout.reconfigure(newline='\n', encoding='utf-8')   # lines for scripts, also on Windows
    cmd = argv[1] if len(argv) > 1 else ''
    if cmd == 'overlay':
        return overlay_main(argv[2:])
    items = load()
    if cmd in ('write', 'check'):
        stale = []
        for path, want in targets(items):
            if not os.path.exists(path) or read(path) != want:
                stale.append(os.path.relpath(path, ROOT).replace(os.sep, '/'))
                if cmd == 'write':
                    with open(path, 'w', encoding='utf-8', newline='\n') as f:
                        f.write(want)
        if stale and cmd == 'check':
            print('stale (run: python3 scripts/schema-gen.py write):\n  ' + '\n  '.join(stale))
            return 1
        for s in stale:
            print('wrote ' + s)
        return 0
    if cmd == 'list':
        sect = ''
        for it in items:
            if it['kind'] == 'section':
                sect = it['title']
            elif it['kind'] == 'option':
                print('\t'.join([it['key'], it['type'], 'yes' if it['settable'] else 'no',
                                 'yes' if it['secret'] else 'no', sect, it.get('store', 'machine')]))
        return 0
    if cmd == 'pages':
        for k, pg in page_rows(items):
            print('%s	%s' % (k, pg))
        return 0
    if cmd == 'capabilities':
        for it in options(items):
            if 'capability' in it:
                print('%s	%s' % (it['key'], it['capability']))
        return 0
    if cmd == 'settings':
        for it in generated_options():
            if it.get('store') == 'settings':
                print('%s	%s' % (it['key'], it.get('legacy', '')))
        for it in options(items):
            if it.get('store') == 'settings':
                print('%s	%s' % (it['key'], it.get('legacy', '')))
        return 0
    if cmd == 'rule':
        for it in options(items) + generated_options():
            if it['key'] == (argv[2] if len(argv) > 2 else ''):
                print('	'.join([it['type'], ' '.join(str(c) for c in it.get('choices', [])), str(it.get('min', '')),
                                 it.get('pattern', ''), it.get('hint', '')]))
                return 0
        return 1
    if cmd == 'defaults':
        for it in options(items):
            if 'default' in it:
                print('%s	%s' % (it['key'], it['default']))
        return 0
    print(__doc__.strip().split('\n\n')[0], file=sys.stderr)
    return 2


if __name__ == '__main__':
    sys.exit(main(sys.argv))
