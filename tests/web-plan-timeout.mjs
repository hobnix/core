// A plan or start the server never answers ends with a message instead of waiting for ever (web/src/api.js CHANGE_WAIT_MS), and a task whose job
// record cannot be read ends with a toast (web/src/ui.svelte.js POLL_MAX_ERRORS).
let ok = 0, bad = 0;
const check = (name, cond) => { if (cond) { ok++; console.log(`  ok    ${name}`); } else { bad++; console.log(`  FAIL  ${name}`); } };

globalThis.fetch = (url, init) => new Promise((resolve, reject) => {
  const s = init.signal;
  if (url === '/api/session') return resolve({ ok: true, headers: new Headers(), json: async () => ({ csrf: 'x' }) });
  s?.addEventListener('abort', () => { const e = new Error('aborted'); e.name = 'AbortError'; reject(e); });   // never answers by itself
});
const api = await import('../web/src/api.js');
check('the wait is a little more than the 60 s the server gives a script', api.CHANGE_WAIT_MS > 60000 && api.CHANGE_WAIT_MS <= 120000);

// shrink the wait through a fake timer: setTimeout fires at once for the long waits
const realSet = globalThis.setTimeout;
globalThis.setTimeout = (f, ms, ...a) => realSet(f, ms >= api.CHANGE_WAIT_MS ? 5 : ms, ...a);
for (const [name, run] of [['start', () => api.start('apps', ['x'])], ['plan', () => api.plan('apps', ['x'], 'secret')]]) {
  let err = null;
  try { await run(); } catch (e) { err = e; }
  check(`${name} that is never answered rejects with a reason`, err && err.timeout === true && /did not answer/.test(err.message) && /Jobs/.test(err.message));
}
// a caller that aborts keeps its AbortError (the create dialog's older question)
const ctl = new AbortController();
const pr = api.plan('apps', ['y'], 'secret', undefined, ctl.signal);
ctl.abort();
let e2 = null; try { await pr; } catch (e) { e2 = e; }
check('an abort by the caller is still an AbortError, not a timeout', e2 && e2.name === 'AbortError' && !e2.timeout);
globalThis.setTimeout = realSet;

// every start carries one request id in the header Idempotency-Key (ADR 0039 rule 13): 16 to 64 of A-Z a-z 0-9 - _, a new one per call,
// a given one kept, never in the body
const sent = [];
globalThis.fetch = async (url, init) => { sent.push(init); return { ok: true, headers: new Headers(), json: async () => ({ status: 'started' }) }; };
await api.start('apps', ['x']);
await api.start('apps', ['x']);
await api.start('apps', ['x'], '', undefined, undefined, undefined, 'click-0123456789ab');
const key = (i) => sent[i].headers['Idempotency-Key'];
check('a start sends an Idempotency-Key of 16 to 64 letters, digits, - and _', /^[A-Za-z0-9_-]{16,64}$/.test(key(0)));
check('two starts send two keys', key(0) !== key(1));
check('a key the caller gives is sent as it is', key(2) === 'click-0123456789ab');
check('the body of a start has no request id', !('request_id' in JSON.parse(sent[0].body)));

console.log(`  -> ${ok} ok, ${bad} failed`);
process.exit(bad ? 1 : 0);
