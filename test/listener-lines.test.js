import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import {
  LISTEN, WARN_MS, checkListen, projectUrl, terminalLines,
} from '../src/listener-lines.js';
import { PROJECT_KEY } from '../src/paths.js';
import { newToken, revokeToken, tokenPath } from '../src/token.js';
import { tempDir } from './temp.js';

const STATE_KEY = ['KSPROXY', 'STATE', 'DIR'].join('_');
const T0 = new Date('2026-11-22T10:00:00.000Z');

function world() {
  const env = { ...process.env, [STATE_KEY]: path.join(fs.realpathSync(tempDir('ks-lines-')), 'st') };
  delete env[PROJECT_KEY];
  return env;
}

function lines(env, extra = {}) {
  const shown = [];
  const complained = [];
  const made = terminalLines({
    env,
    now: () => T0,
    terminal: true,
    scheme: 'http',
    projects: [null, 'shop'],
    show: (text) => shown.push(text),
    complain: (text) => complained.push(text),
    ...extra,
  });
  return { made, shown, complained };
}

const BOUND = ['127.0.0.1:7443'];
const ADD = /^claude mcp add --transport http ksproxy-(default|shop) http:\/\/127\.0\.0\.1:7443\/(p\/shop\/)?mcp --header "Authorization: Bearer ksp_[^"]+"$/;

test('projectUrl: the default and a project on the first address without a zone', () => {
  assert.equal(projectUrl('http', ['[fe80::1%en0]:1', '127.0.0.1:2'], null), 'http://127.0.0.1:2/mcp');
  assert.equal(projectUrl('https', ['[fe80::1%en0]:1'], 'shop'), 'https://[fe80::1%25en0]:1/p/shop/mcp');
});

test('the lines of a listener: what it listens on, a new token once, then its dates and addresses', () => {
  const env = world();
  const first = lines(env);
  first.made.listening(['127.0.0.1:7443', '[::1]:7443']);
  assert.deepEqual(first.shown, [`${LISTEN}listening on 127.0.0.1:7443, [::1]:7443 (http)`]);

  first.shown.length = 0;
  assert.equal(first.made.token(BOUND, false), true);
  assert.equal(first.shown[0], '[listen] a new token was made; it is shown only now');
  assert.equal(first.shown.length, 3);
  for (const line of first.shown.slice(1)) assert.match(line, ADD);

  const again = lines(env);
  assert.equal(again.made.token(BOUND, false), true);
  assert.deepEqual(again.shown, [
    '[listen] token from 2026-11-22, expires 2027-11-22',
    '[listen] default: http://127.0.0.1:7443/mcp',
    '[listen] shop: http://127.0.0.1:7443/p/shop/mcp',
  ]);

  const renewed = lines(env);
  assert.equal(renewed.made.token(BOUND, true), true);
  assert.equal(renewed.shown.length, 3);
});

test('a new token is not made without a terminal, and make may keep the text of it', () => {
  const env = world();
  const none = lines(env, { terminal: false });
  assert.equal(none.made.token(BOUND, false), false);
  assert.deepEqual(none.shown, []);

  const kept = [];
  const own = lines(env, { make: () => { kept.push('x'); return 'ksp_kept'; } });
  own.made.token(BOUND, false);
  assert.equal(kept.length, 1);
  assert.match(own.shown[1], /Bearer ksp_kept"$/);
});

test('a typed line: empty, another word, new-token, without a terminal, and a token that cannot be made', () => {
  const env = world();
  const { made, shown, complained } = lines(env);
  const typed = made.typed(BOUND);
  typed('  ');
  assert.deepEqual(shown, []);
  typed('hello');
  assert.deepEqual(shown, ['[listen] type new-token to replace the token']);
  shown.length = 0;
  typed(' new-token ');
  assert.equal(shown[0], '[listen] a new token was made; it is shown only now');

  const piped = lines(env, { terminal: false });
  piped.made.typed(BOUND)('new-token');
  assert.deepEqual(piped.complained, ['[listen] a new token is shown only on a terminal']);

  const broken = lines(env, { make: () => { throw new Error('no room'); } });
  broken.made.typed(BOUND)('new-token');
  assert.deepEqual(broken.complained, ['[listen] cannot make a new token: no room']);
  assert.deepEqual(complained, []);
});

test('the events of the listener', () => {
  const { made, shown } = lines(world());
  made.onEvent({ type: 'connected', from: '192.0.2.31', client: 'claude-code 2.1' });
  made.onEvent({ type: 'refused', from: '192.0.2.31', count: 1 });
  made.onEvent({ type: 'refused', from: '192.0.2.31', count: 3 });
  assert.deepEqual(shown, [
    '[listen] 192.0.2.31 claude-code 2.1 connected',
    '[listen] refused 1 wrong token from 192.0.2.31',
    '[listen] refused 3 wrong tokens from 192.0.2.31',
  ]);
});

test('the expiry warning: at the start and on each tick, with the words of how, none without a token', async () => {
  assert.equal(WARN_MS, 24 * 60 * 60 * 1000);
  const env = world();
  const none = lines(env);
  clearInterval(none.made.watchExpiry(10000));
  assert.deepEqual(none.shown, []);

  newToken(env, new Date(T0.getTime() - 363 * WARN_MS));
  const { made, shown } = lines(env);
  const timer = made.watchExpiry(5);
  await new Promise((resolve) => { setTimeout(resolve, 40); });
  clearInterval(timer);
  assert.ok(shown.length >= 2);
  assert.equal(shown[0], '[listen] the token expires on 2026-11-24; type new-token to replace it');

  const other = lines(env, { how: 'press c, then n,' });
  clearInterval(other.made.watchExpiry(10000));
  assert.equal(other.shown[0], '[listen] the token expires on 2026-11-24; press c, then n, to replace it');
});

test('checkListen: the address, the TLS files, the other listener and the token, in this order', () => {
  const env = world();
  const plan = { listen: ['127.0.0.1:7443'], tls: null, newToken: false };
  assert.deepEqual(checkListen(plan, env, () => T0, true), {
    addresses: [{ host: '127.0.0.1', port: 7443, family: 4 }], tls: null,
  });
  assert.match(checkListen({ ...plan, listen: ['web1:1'] }, env, () => T0, true).error, /HOST must be an IP address/);
  assert.match(checkListen({ ...plan, tls: { cert: '/nonexistent/c', key: '/nonexistent/k' } }, env, () => T0, true).error, /^--tls-cert: cannot read/);
  assert.match(checkListen(plan, env, () => T0, false).error, /^a new token is shown only on a terminal/);
  newToken(env, T0);
  assert.equal(checkListen(plan, env, () => T0, false).error, undefined);
  revokeToken(env, T0);
  assert.match(checkListen(plan, env, () => T0, false).error, /^a new token is shown only on a terminal/);
  fs.writeFileSync(tokenPath(env), 'not json');
  assert.equal(checkListen(plan, env, () => T0, true).error, `cannot read ${tokenPath(env)}: run expose with --new-token to replace it`);
});
