import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { notSetName } from '../src/secret-sources.js';
import { secretVarOf } from '../src/start-screen/index.js';
import { readProjects } from '../src/web/data.js';
import { jsonOf } from '../src/web/fields.js';
import { itemsOf, secretsLineOf } from '../src/web/project-lines.js';
import { feedTally, newTally } from '../src/web/tally.js';
import { secretCommands, secretRows } from '../src/web/page/views.js';
import { tempDir } from './temp.js';

// The texts of a missing secret of the new form, on the screen of start -i and on the web page.

const NAMED = (name) => `secrets ${name} is not set; run ksproxy secrets set ${name}`;

test('notSetName reads every text of a missing secret or variable, and no other text', () => {
  for (const [message, wanted] of [
    ['P is not set', { name: 'P', env: false }],
    [NAMED('P'), { name: 'P', env: false }],
    ['env P is not set', { name: 'P', env: true }],
    [`credentials.password: ${NAMED('P')}`, { name: 'P', env: false }],
    ['tunnel.credentials.password: env P is not set', { name: 'P', env: true }],
    [`env["TOKEN"]: ${NAMED('P')}`, { name: 'P', env: false }],
    [`credentials.headers[#1]: ${NAMED('P')}`, { name: 'P', env: false }],
    [`ssh: refused; the key alone was tried: credentials.password: ${NAMED('P')}`, { name: 'P', env: false }],
    ['ssh: refused; the key alone was tried: P is not set', { name: 'P', env: false }],
  ]) assert.deepEqual(notSetName(message), wanted, message);
  for (const message of ['the host is down', 'a b is not set', 'the server said: HOME is not set', 'secrets P is not set; run ksproxy secrets set Q', 'P is not set\nmore', 'P is not set.']) {
    assert.equal(notSetName(message), null, message);
  }
});

test('secretVarOf: s is offered for a secret of the store, never for a variable of env', () => {
  const skipped = (reason) => ({ status: 'SKIPPED', reason });
  assert.equal(secretVarOf(skipped(`credentials.password: ${NAMED('PW')}`)), 'PW');
  assert.equal(secretVarOf(skipped('PW is not set')), 'PW');
  assert.equal(secretVarOf(skipped('credentials.token: env PW is not set')), null);
});

test('the web page: a missing secret of each new text, and a variable of env has nothing to set in the store', () => {
  const tally = newTally();
  const skip = (target, message) => feedTally(tally, {
    event: 'target_skipped', kind: 'http', target, message,
  }, 'http');
  skip('a', `credentials.token: ${NAMED('AK')}`);
  skip('b', 'credentials.token: env BK is not set');
  feedTally(tally, {
    event: 'target_warn', kind: 'http', target: 'c', message: `review is off: credentials.apiKey: ${NAMED('CK')}`,
  }, 'http');
  feedTally(tally, {
    event: 'target_warn', kind: 'http', target: 'd', message: 'review is off: env DK is not set',
  }, 'http');
  assert.deepEqual([...tally.missing.values()], ['AK', 'env BK', 'CK', 'env DK']);

  const root = tempDir('ks-texts-');
  const config = path.join(root, 'cfg');
  fs.mkdirSync(config, { mode: 0o700 });
  const http = (name, token) => ({ name, baseUrl: `https://${name}.example.com/`, credentials: { token }, allow: ['GET /x'] });
  fs.writeFileSync(path.join(config, 'inventory.json'), JSON.stringify({
    targets: {
      http: [
        http('a', { from: 'secret', key: 'AK' }), http('b', { from: 'env', key: 'BK' }),
        http('e', { from: 'env', key: 'EK' }), http('f', { from: 'secret', key: 'EK' }),
        http('g', { from: 'bash', args: 'echo ARGS-MARK' }),
      ],
    },
  }));
  const { projects } = readProjects({ KSPROXY_CONFIG_DIR: config, KSPROXY_STATE_DIR: path.join(root, 'st') });
  const watched = {
    name: null, project: projects[0], items: itemsOf(projects[0]), tally,
  };
  const { items } = secretsLineOf(watched, true, []);
  const byName = Object.fromEntries(items.map((item) => [item.name, item]));
  assert.equal(byName.AK.env, undefined);
  assert.equal(byName.BK.env, true);
  assert.equal(byName.DK.env, true);
  // A name that a secret and a variable both use can still be set in the store.
  assert.equal(byName.EK.env, undefined);

  const rows = secretRows({ names: ['default'], data: null, secrets: new Map([['default', { known: true, items }]]), remembered: null });
  const row = (name) => rows.find((one) => one.name === name);
  assert.deepEqual(secretCommands(row('BK')), { set: null, reconnect: 'ksproxy reconnect b', forget: null });
  assert.equal(secretCommands(row('AK')).set, 'ksproxy secrets set AK');
  assert.equal(row('BK').source, 'env');
  assert.equal(JSON.stringify(items).includes('ARGS-MARK'), false);
});

test('the JSON view names secret and env sources, and never the path of a file or the args of bash', () => {
  const root = tempDir('ks-texts-');
  const config = path.join(root, 'cfg');
  fs.mkdirSync(config, { mode: 0o700 });
  const raw = {
    name: 'r',
    program: 'echo',
    allow: ['a'],
    env: {
      A: { from: 'secret', key: 'AK' }, B: { from: 'env', key: 'BK' }, C: { from: 'bash', args: 'echo ARGS-MARK' }, D: { from: 'file', key: '/PATH-MARK' }, E: 'plain-text',
    },
  };
  const http = {
    name: 'h',
    baseUrl: 'https://h.example.com/',
    allow: ['GET /x'],
    credentials: { user: 'USER-MARK', password: { from: 'bash', args: 'echo ARGS-MARK' }, headers: { 'X-Key': { from: 'file', key: '/PATH-MARK' } } },
  };
  const mcp = {
    name: 'm', command: ['server'], allow: ['a'], env: { A: { from: 'secret', key: 'AK' }, E: 'plain-MARK' },
  };
  fs.writeFileSync(path.join(config, 'inventory.json'), JSON.stringify({ targets: { command: [raw], http: [http], mcp: [mcp] } }));
  const { projects } = readProjects({ KSPROXY_CONFIG_DIR: config, KSPROXY_STATE_DIR: path.join(root, 'st') });
  const items = [...itemsOf(projects[0]).values()];
  const command = jsonOf(items.find((item) => item.name === 'r'), raw);
  assert.deepEqual(command.env, {
    A: { from: 'secret', key: 'AK' }, B: { from: 'env', key: 'BK' }, C: { from: 'bash', args: '[hidden]' }, D: { from: 'file', key: '[hidden]' }, E: 'plain-text',
  });
  const web = jsonOf(items.find((item) => item.name === 'h'), http);
  assert.deepEqual(web.credentials, {
    user: '[hidden]', password: { from: 'bash', args: '[hidden]' }, headers: { 'X-Key': { from: 'file', key: '[hidden]' } },
  });
  const server = jsonOf(items.find((item) => item.name === 'm'), mcp);
  assert.deepEqual(server.env, { A: { from: 'secret', key: 'AK' }, E: '[hidden]' });
  assert.equal(JSON.stringify([command, web, server]).includes('MARK'), false);
});
