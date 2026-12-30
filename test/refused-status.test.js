import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { main } from '../src/cli/cli.js';
import { callSocketPath } from '../src/inventory/paths.js';
import { REFUSED_REASONS } from '../src/kinds/mcp/index.js';
import { fakeProcess } from './start-helpers.js';
import { tempDir } from './temp.js';

const servers = [];

after(() => {
  for (const server of servers) server.close();
});

async function world(targets, { listen = true } = {}) {
  const base = fs.realpathSync(tempDir('ks-rs-'));
  const env = { ...process.env, KSPROXY_CONFIG_DIR: path.join(base, 'cfg'), KSPROXY_STATE_DIR: path.join(base, 'st') };
  fs.mkdirSync(path.join(base, 'st', 'session'), { recursive: true });
  fs.writeFileSync(path.join(base, 'st', 'session', 'session.json'), JSON.stringify({
    version: 1, pid: process.pid, startedAt: '2026-12-05T00:00:00.000Z', targets,
  }));
  if (listen) {
    fs.mkdirSync(path.dirname(callSocketPath(env)), { recursive: true, mode: 0o700 });
    const server = net.createServer((socket) => socket.end());
    servers.push(server);
    await new Promise((resolve) => server.listen(callSocketPath(env), resolve));
  }
  return env;
}

async function status(env) {
  const proc = fakeProcess();
  const code = await main(['status'], env, { process: proc });
  return { code, lines: proc.stdout.text.split('\n').filter((line) => line.startsWith('  ')) };
}

const mcp = (extra) => ({ kind: 'mcp', name: 'cloudflare', description: '', allow: [], ...extra });

test('status shows the reason and exits 1', { timeout: 20000 }, async () => {
  for (const reason of REFUSED_REASONS) {
    const env = await world([mcp({ state: 'down', reason })]);
    const r = await status(env);
    assert.equal(r.code, 1);
    assert.deepEqual(r.lines, [`  down  mcp   cloudflare: ${reason}`]);
  }
});

test('the reason of an ended login as an older ksproxy wrote it is still shown', { timeout: 20000 }, async () => {
  const env = await world([mcp({ state: 'down', reason: 'the login ended: log in again' })]);
  const r = await status(env);
  assert.equal(r.code, 1);
  assert.deepEqual(r.lines, ['  down  mcp   cloudflare: the login ended: log in again']);
});

test('a reason that is not in the closed list is not shown', { timeout: 20000 }, async () => {
  const listed = REFUSED_REASONS[0];
  const wrong = ['anything', 42, { text: listed }, null, `${listed} x`, `${listed}\u001b[31m`, `${listed}\n  up    mcp   fake`, [listed], `x ${listed}`, ` ${listed}`, `${listed} `, listed.toUpperCase()];
  for (const reason of wrong) {
    const env = await world([mcp({ state: 'down', reason })]);
    const r = await status(env);
    assert.equal(r.code, 1);
    assert.deepEqual(r.lines, ['  down  mcp   cloudflare']);
  }
});

test('an up record with a reason shows no reason and exits 0', { timeout: 20000 }, async () => {
  const env = await world([mcp({ state: 'up', reason: REFUSED_REASONS[0] })]);
  const r = await status(env);
  assert.equal(r.code, 0);
  assert.deepEqual(r.lines, ['  up    mcp   cloudflare']);
});

test('a refused target among others shows its reason; all up exit 0', { timeout: 20000 }, async () => {
  const allUp = await status(await world([mcp({ name: 'a', state: 'up' }), mcp({ name: 'b', state: 'up' })]));
  assert.equal(allUp.code, 0);
  assert.deepEqual(allUp.lines, ['  up    mcp   a', '  up    mcp   b']);
  const env = await world([mcp({ name: 'a', state: 'up' }), mcp({ name: 'b', state: 'down', reason: REFUSED_REASONS[1] })]);
  const r = await status(env);
  assert.equal(r.code, 1);
  assert.deepEqual(r.lines, ['  up    mcp   a', `  down  mcp   b: ${REFUSED_REASONS[1]}`]);
});

test('with the call socket closed the line is down and shows no reason', { timeout: 20000 }, async () => {
  const env = await world([mcp({ state: 'up', reason: REFUSED_REASONS[0] })], { listen: false });
  const r = await status(env);
  assert.equal(r.code, 1);
  assert.deepEqual(r.lines, ['  down  mcp   cloudflare']);
});

test('a down record with a listed reason shows it when the call socket does not accept', { timeout: 20000 }, async () => {
  const env = await world([mcp({ state: 'down', reason: REFUSED_REASONS[0] })], { listen: false });
  const r = await status(env);
  assert.equal(r.code, 1);
  assert.deepEqual(r.lines, [`  down  mcp   cloudflare: ${REFUSED_REASONS[0]}`]);
});
