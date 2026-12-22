import test from 'node:test';
import assert from 'node:assert/strict';
import path from 'node:path';
import { sharedMasters } from '../src/kinds/engines/tunnel.js';
import kafkaKind from '../src/kinds/kafka/index.js';
import { openForwardProxy } from '../src/kinds/kubernetes/forward.js';
import { clusterForwards } from '../src/kinds/kubernetes/routes.js';
import sshKind from '../src/kinds/ssh/index.js';
import { secretFiles } from '../src/secret-file.js';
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

test('a kafka client file from a source: an empty value is refused; a password of a JAAS line is hidden alone', () => {
  const files = secretFiles(tempDir('ks-pf-'));
  const target = {
    name: 'logs', clientConfig: 'env C', binDir: null, allow: ['topics --list'],
  };
  const bin = tempDir('ks-pf-');
  const got = kafkaKind.open({ ...target, binDir: bin }, { env: {}, secrets: {}, privateFiles: files });
  assert.equal(got.ok, false);
  const jaas = 'sasl.jaas.config=org.example.Login required username="report" password="made-up-pw-1";';
  const forms = kafkaKind.hiddenForms(target, { 'env C': `${jaas}\nssl.key.password: made-up-pw-2\n` });
  assert.ok(forms.includes('made-up-pw-1'), forms.join(' | '));
  assert.ok(forms.includes('made-up-pw-2'), forms.join(' | '));
  assert.ok(path.isAbsolute(files.folder));
});

test('a kafka open that cannot write its private file gives that error', async () => {
  const fs = await import('node:fs');
  const bin = tempDir('ks-pf-');
  fs.writeFileSync(path.join(bin, 'kafka-topics'), '#!/bin/sh\n', { mode: 0o755 });
  const got = kafkaKind.open({
    name: 'logs', clientConfig: 'env C', binDir: bin, allow: ['topics --list'],
  }, { env: {}, secrets: {}, privateFiles: secretFiles(tempDir('ks-pf-')) });
  assert.deepEqual(got, { ok: false, error: 'C is empty' });
});

test('an ssh open without private files gives its problem with the path as written', async () => {
  const got = await sshKind.open({ name: 'web1', host: 'web1', identityFile: '/no/such/key' }, { env: env(), prepared: '/no/socket' });
  assert.deepEqual(got, { ok: false, error: 'identity file not found: /no/such/key' });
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
