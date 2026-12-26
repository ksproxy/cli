import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { shownRef } from '../src/secrets/credentials.js';
import { validateInventory } from '../src/inventory/inventory.js';
import { notSetName } from '../src/secrets/secret-sources.js';
import { serverMoved } from '../src/server/server-change.js';
import { secretVarOf } from '../src/start/screen/index.js';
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
    [`credentials.identityFile: ${NAMED('P')} --from-file PATH`, { name: 'P', env: false, file: true }],
  ]) assert.deepEqual(notSetName(message), { file: false, ...wanted }, message);
  for (const message of ['the host is down', 'a b is not set', 'the server said: HOME is not set', 'secrets P is not set; run ksproxy secrets set Q', 'P is not set\nmore', 'P is not set.']) {
    assert.equal(notSetName(message), null, message);
  }
});

test('secretVarOf: s is offered for a secret of the store, never for a variable of env', () => {
  const skipped = (reason) => ({ status: 'SKIPPED', reason });
  assert.equal(secretVarOf(skipped(`credentials.password: ${NAMED('PW')}`)), 'PW');
  assert.equal(secretVarOf(skipped('PW is not set')), 'PW');
  assert.equal(secretVarOf(skipped('credentials.token: env PW is not set')), null);
  // A whole file cannot be typed on the one line of the screen.
  assert.equal(secretVarOf(skipped(`credentials.identityFile: ${NAMED('PW')} --from-file PATH`)), null);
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
  skip('i', `credentials.identityFile: ${NAMED('IK')} --from-file PATH`);
  assert.deepEqual([...tally.missing.values()], ['AK', 'env BK', 'CK', 'env DK', 'file IK']);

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
      ssh: [{ name: 'web1', host: 'web1.example.com', allow: ['ls'], credentials: { identityFile: { from: 'secret', key: 'WK' } } }],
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
  // A whole file is set from a file, never typed.
  assert.equal(secretCommands(row('WK')).set, 'ksproxy secrets set WK --from-file PATH');
  assert.equal(secretCommands(row('IK')).set, 'ksproxy secrets set IK --from-file PATH');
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

test('a text of start names the key and the source, never a path or a line of bash', () => {
  assert.equal(shownRef('password', 'WEB1_PASSWORD'), 'WEB1_PASSWORD');
  assert.equal(shownRef('password', 'secret WEB1_PASSWORD'), 'credentials.password (secret WEB1_PASSWORD)');
  assert.equal(shownRef('uri', 'env SHOP_URI'), 'credentials.uri (env SHOP_URI)');
  assert.equal(shownRef('password', 'bash (password 2)'), 'credentials.password (bash)');
  assert.equal(serverMoved({ uriEnv: 'secret SHOP_URI' }, 'db1:1', 'db2:1'), 'now connects to another server (credentials.uri (secret SHOP_URI) changed)');
});

test('a key that nothing was written for is named as a key of credentials', () => {
  const orders = (more) => ({ targets: { mongodb: [{ name: 'orders', database: 'shop', allow: ['find orders'], ...more }] } });
  assert.throws(() => validateInventory(orders({})), { message: 'mongodb "orders": credentials.uri is needed: { from, key }' });
  assert.throws(() => validateInventory(orders({ uriEnv: 'a b' })), { message: /^mongodb "orders": uriEnv: must be / });
});

test('the web page lists the files of the tunnels, port forwards and new clusters that come from the store', () => {
  const root = tempDir('ks-texts-');
  const config = path.join(root, 'cfg');
  fs.mkdirSync(config, { mode: 0o700 });
  const secret = (key) => ({ from: 'secret', key });
  fs.writeFileSync(path.join(config, 'inventory.json'), JSON.stringify({
    portforwards: {
      ssh: [{ name: 'pf', host: 'bastion2.example.com', to: 'db2.example.com:5432', localPort: 15432, credentials: { identityFile: secret('PFKEY') } }],
      kubernetes: [{
        name: 'pk', to: 'db.shop.svc:5432', localPort: 15433, credentials: { kubeconfig: secret('PKKUBE') },
        tunnel: { host: 'bastion3.example.com', localPort: 16444, remote: '192.0.2.1:6443', credentials: { identityFile: secret('PKKEY') } },
      }],
    },
    targets: {
      redis: [{ name: 'cache', host: 'db1', allow: ['GET x'], tunnel: { host: 'bastion1.example.com', credentials: { identityFile: secret('TUNKEY') } } }],
    },
  }));
  const { projects } = readProjects({ KSPROXY_CONFIG_DIR: config, KSPROXY_STATE_DIR: path.join(root, 'st') });
  assert.equal(projects[0].error, null);
  const watched = {
    name: null, project: projects[0], items: itemsOf(projects[0]), tally: newTally(),
  };
  const { items } = secretsLineOf(watched, false, undefined);
  assert.deepEqual(items.map((item) => [item.name, item.file]), [['PFKEY', true], ['PKKEY', true], ['PKKUBE', true], ['TUNKEY', true]]);
});
