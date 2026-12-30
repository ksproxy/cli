import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { sharedMasters } from '../src/kinds/engines/tunnel.js';
import kafkaKind from '../src/kinds/kafka/index.js';
import { openForwardProxy } from '../src/kinds/kubernetes/forward.js';
import { clusterForwards } from '../src/kinds/kubernetes/routes.js';
import sshKind from '../src/kinds/ssh/index.js';
import { secretFiles } from '../src/secrets/secret-file.js';
import { tempDir } from './temp.js';
import './guard.js';

// The ways a key, a kubeconfig or a client file from a source can fail, and a run without its private files.

const env = () => ({ ...process.env, KSPROXY_STATE_DIR: tempDir('ks-pf-') });
const NOT_LOOKED_UP = 'K was not looked up for this connection';

test('a shared connection with a key from a source opens nothing without a lookup, or when the lookup fails', async () => {
  const setting = { identityFile: 'secret K' };
  const bare = sharedMasters(env());
  assert.deepEqual(await bare.open('bastion1', setting), { ok: false, error: NOT_LOOKED_UP });
  assert.deepEqual(await bare.openAgain('bastion2', setting), { ok: false, error: NOT_LOOKED_UP });
  await bare.closeAll();
  const dir = tempDir('ks-pf-');
  const masters = sharedMasters(env(), { privateFiles: secretFiles(dir), lookup: async () => ({ error: 'K is not set' }) });
  assert.deepEqual(await masters.open('bastion1', setting), { ok: false, error: 'K is not set' });
  await masters.closeAll();
});

test('the proxy of the forwards with a kubeconfig from a source does not start without its private files', async () => {
  const cluster = { name: 'lab', kubeconfig: 'secret K', tunnel: null };
  const got = await openForwardProxy(cluster, [], { sessionDir: tempDir('ks-pf-') }, env());
  assert.deepEqual(got, { ok: false, error: NOT_LOOKED_UP });
});

test('an open again of the forwards without a lookup gives the proxy none', async () => {
  const seen = [];
  const forwards = clusterForwards({
    env: env(),
    sessionDir: '/nowhere',
    cluster: () => ({ target: { name: 'lab' }, open: true }),
    places: () => [{ namespace: 'shop' }],
    passwords: { privateFiles: secretFiles(tempDir('ks-pf-')) },
    io: {
      open: async (target, places, options) => {
        seen.push(options.keys);
        return { ok: false, error: 'no proxy' };
      },
      close: async () => {},
    },
  });
  await forwards.openAgain('lab');
  assert.equal(seen.length, 1);
  assert.equal(seen[0].lookup, undefined);
  await forwards.closeAll();
});

test('a kafka client file from a source: an empty value is refused', () => {
  const bin = tempDir('ks-pf-');
  const got = kafkaKind.open({
    name: 'logs', clientConfig: 'env C', binDir: bin, allow: ['topics --list'],
  }, { env: {}, secrets: {}, privateFiles: secretFiles(tempDir('ks-pf-')) });
  assert.equal(got.ok, false);
});

test('the password values of a kafka client file are hidden whatever its source', () => {
  const file = path.join(tempDir('ks-pf-'), 'client.properties');
  const jaas = 'sasl.jaas.config=org.example.Login required username="report" password="made-up-pw-1";';
  fs.writeFileSync(file, `security.protocol=SASL_SSL\n${jaas}\nssl.key.password: made-up-pw-2\n`);
  const now = (clientConfig) => kafkaKind.hiddenNow({ target: { clientConfig } });
  assert.ok(now(file).includes('made-up-pw-1'), now(file).join(' | '));
  assert.ok(now(file).includes('made-up-pw-2'), now(file).join(' | '));
  assert.ok(!now(file).includes('SASL_SSL'));
  assert.deepEqual(now(null), []);
  assert.deepEqual(now('/no/such/file'), []);
  assert.deepEqual(kafkaKind.hiddenNow(undefined), []);
});

test('a kafka open that cannot write its private file gives that error', () => {
  const bin = tempDir('ks-pf-');
  fs.writeFileSync(path.join(bin, 'kafka-topics'), '#!/bin/sh\n', { mode: 0o755 });
  const got = kafkaKind.open({
    name: 'logs', clientConfig: 'env C', binDir: bin, allow: ['topics --list'],
  }, { env: {}, secrets: {}, privateFiles: secretFiles(tempDir('ks-pf-')) });
  assert.deepEqual(got, { ok: false, error: 'C is empty' });
});

test('an ssh open without private files gives its problem with the path as written', async () => {
  const got = await sshKind.open({ name: 'web1', host: 'web1', identityFile: '/no/such/key' }, { env: env(), prepared: '/no/socket' });
  assert.deepEqual(got, { ok: false, error: 'identity file not found: "/no/such/key"' });
});

test('a close during the lookup of a key opens nothing', async () => {
  const masters = sharedMasters(env(), {
    privateFiles: secretFiles(tempDir('ks-pf-')),
    lookup: async () => {
      masters.closeAll();
      return { value: 'made-up' };
    },
  });
  assert.deepEqual(await masters.open('bastion1', { identityFile: 'secret K' }), { ok: false, error: 'the shared connections are closed' });
});

test('an ssh target with an empty key from a source does not open', async () => {
  const got = await sshKind.open(
    { name: 'web1', host: 'web1', identityFile: 'secret K' },
    { env: env(), prepared: '/no/socket', privateFiles: secretFiles(tempDir('ks-pf-')), secrets: {} },
  );
  assert.deepEqual(got, { ok: false, error: 'K is empty' });
});

test('the password values of a .properties file are read as Java reads them', () => {
  const file = path.join(tempDir('ks-pf-'), 'client.properties');
  fs.writeFileSync(file, [
    '# sasl.password=made-up-comment',
    '! ssl.key.password=made-up-comment-2',
    'sasl.password made-up-space',
    '\tssl.key.password\t=\tmade\\:up-escape',
    'ssl.keystore.password:made-\\',
    '    up-continued',
    'oauth.client.secret = made\\u002dup-unicode',
    'oauth\\ token=made\\tup-tab',
    'ssl.truststore.password=made-up-slash\\\\',
    'sasl.jaas.config=org.example.Login required username="report" \\',
    '  password="made\\\\"up-jaas";',
    'proxy.password',
    'client.id=not-a-password',
  ].join('\r\n'));
  const values = kafkaKind.hiddenNow({ target: { clientConfig: file } });
  for (const value of ['made-up-space', 'made:up-escape', 'made\\:up-escape', 'made-up-continued', 'made-up-unicode', 'made\tup-tab', 'made-up-slash\\', 'made"up-jaas']) {
    assert.ok(values.includes(value), `${JSON.stringify(value)} in ${JSON.stringify(values)}`);
  }
  assert.ok(!values.some((value) => value === '' || value.includes('comment') || value.includes('not-a-password')), JSON.stringify(values));
});

test('a .properties file that ends in a continued line', () => {
  const file = path.join(tempDir('ks-pf-'), 'client.properties');
  fs.writeFileSync(file, 'sasl.password=made-up-last\\');
  assert.deepEqual(kafkaKind.hiddenNow({ target: { clientConfig: file } }), ['made-up-last']);
});
