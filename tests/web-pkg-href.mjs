// A table column of a package page with `href` (web/src/shell/generic.js): which values become a link.
import { readFileSync } from 'node:fs';
import { safeHref, cellHref } from '../web/src/shell/generic.js';

let ok = 0, bad = 0;
const check = (name, cond) => { if (cond) { ok++; console.log(`  ok    ${name}`); } else { bad++; console.log(`  FAIL  ${name}`); } };

const col = { key: 'issue', href: '{url}' };
const link = (url) => cellHref(col, { issue: '#1', url });

check('https:// is a link', link('https://example.org/issues/1') === 'https://example.org/issues/1');
check('a path of this server is a link', link('/apps/demo?tab=a#b') === '/apps/demo?tab=a#b');
for (const url of ['//host/x', 'javascript:alert(1)', 'JavaScript:alert(1)', ' javascript:alert(1)', 'data:text/html,x', 'http://example.org', 'https:', 'https:///x',
  'apps/demo', '/\\host', '\\\\host', '/\t/host', '/\n/host', ' https://example.org', '']) {
  check(`plain text: ${JSON.stringify(url)}`, link(url) === '');
}
check('no value at all: plain text', link(undefined) === '' && safeHref(null) === '');
check('the template is filled from the row, {col|u} URL-encoded', cellHref({ key: 'n', href: 'https://example.org/{repo}?q={n|u}' }, { n: 'a b', repo: 'core' }) === 'https://example.org/core?q=a%20b');
check('the address is checked after the values are in', cellHref({ key: 'n', href: '/{n}' }, { n: '/host' }) === '');
check('an empty cell is no link', cellHref({ key: 'n', href: '/issues/{n}' }, { n: '' }) === '');
check('a column without href is no link', cellHref({ key: 'n' }, { n: '/x' }) === '');

const block = readFileSync(new URL('../web/src/shell/GenBlock.svelte', import.meta.url), 'utf8');
check('the table draws the link from cellHref, in a new tab without opener', /cellHref\(c, r\)/.test(block) && /<a \{href\} target="_blank" rel="noopener noreferrer"/.test(block));

console.log(`${ok} ok, ${bad} failed`);
process.exit(bad ? 1 : 0);
