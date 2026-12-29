import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { InventoryError, loadInventory, validateInventory } from '../src/inventory/inventory.js';
import { spawnSync } from 'node:child_process';
import { importOf, inBash } from './substitution.js';
import { tempDir } from './temp.js';

const KUBE = { name: 'lab', kubeconfig: '/tmp/k.yaml', proxyPort: 18001 };

function rejects(raw, pattern) {
  assert.throws(() => validateInventory(raw), (err) => {
    assert.ok(err instanceof InventoryError);
    assert.match(err.message, pattern);
    return true;
  });
}

test('an ssh or kubernetes section that is not an array is rejected by name', () => {
  rejects({ ssh: 'web1' }, /^inventory: ssh: must be an array$/);
  rejects({ kubernetes: {} }, /^inventory: kubernetes: must be an array$/);
});

test('an entry that is not an object is rejected with its position', () => {
  rejects({ ssh: [5] }, /^ssh #0: must be an object$/);
  rejects({ kubernetes: [KUBE, null] }, /^kubernetes #1: must be an object$/);
});

test('a description that is not a string is rejected', () => {
  rejects({ ssh: [{ name: 'a', host: 'h', description: 7 }] }, /^ssh "a": description: must be a string$/);
});

test('a kubeconfig that is missing, empty or not a string is rejected', () => {
  for (const kubeconfig of [undefined, '', 12]) {
    rejects({ kubernetes: [{ ...KUBE, kubeconfig }] }, /kubeconfig: must be a non-empty path|needs credentials\.kubeconfig/);
  }
});

test('a tunnel that is not an object is rejected', () => {
  rejects({ kubernetes: [{ ...KUBE, tunnel: 'bastion' }] }, /tunnel: must be an object/);
  rejects({ kubernetes: [{ ...KUBE, tunnel: [] }] }, /tunnel: must be an object/);
});

test('a tunnel remote that is missing or not a string is rejected as host:port', () => {
  const tunnel = { host: 'bastion', localPort: 18002 };
  rejects({ kubernetes: [{ ...KUBE, tunnel }] }, /tunnel\.remote: must be host:port/);
  rejects({ kubernetes: [{ ...KUBE, tunnel: { ...tunnel, remote: 6443 } }] }, /tunnel\.remote: must be host:port/);
  rejects({ kubernetes: [{ ...KUBE, tunnel: { ...tunnel, remote: 'h:0' } }] }, /tunnel\.remote: must be host:port/);
  rejects({ kubernetes: [{ ...KUBE, tunnel: { ...tunnel, remote: 'h:70000' } }] }, /tunnel\.remote: must be host:port/);
});

test('manifestRoots must be an array of absolute paths', () => {
  rejects({ kubernetes: [{ ...KUBE, manifestRoots: '/srv' }] }, /manifestRoots: must be an array/);
  rejects({ kubernetes: [{ ...KUBE, manifestRoots: ['relative/dir'] }] }, /manifestRoots\[0\]: must be an absolute path/);
});

// A script for inBash that loads each of its arguments as the inventory and prints the names of its ssh targets or the
// error message of each, as a JSON list.
const LOAD_EACH = [
  importOf(['loadInventory'], 'inventory/inventory.js'),
  'const out = [];',
  'for (const file of process.argv.slice(1)) { try { out.push(loadInventory(file).ssh.map((t) => t.name)); } catch (err) { out.push(err.message); } }',
  'console.log(JSON.stringify(out));',
].join('\n');

test('loadInventory reads only a regular file of at most 4 MiB: a named pipe, the pipe of a process substitution or a device is refused at once', () => {
  const dir = tempDir('ks-ivx-');
  try {
    const fifo = path.join(dir, 'pipe.json');
    // A named pipe that no program writes: opening it to read would wait for a writer, and Ctrl-C could not stop start.
    assert.equal(spawnSync('mkfifo', [fifo]).status, 0);
    const over = path.join(dir, 'over.json');
    fs.writeFileSync(over, '');
    fs.truncateSync(over, 4 * 1024 * 1024 + 1);
    const plain = path.join(dir, 'inventory.json');
    const inventory = JSON.stringify({ ssh: [{ name: 'web1', host: 'web1.example.com' }] });
    fs.writeFileSync(plain, inventory);
    // The path of an inventory is always inventory.json or projects/NAME.json, never /dev/fd/N: a pipe there is refused
    // as any other pipe.
    const env = { FIFO: fifo, OVER: over, PLAIN: plain, INVENTORY: inventory };
    // The number of the descriptor that bash gives is not part of the test.
    const answers = JSON.parse(inBash(LOAD_EACH, '"$PLAIN" <(printf %s "$INVENTORY") "$FIFO" /dev/zero "$OVER"', { env }));
    assert.deepEqual(answers.map((answer) => (typeof answer === 'string' ? answer.replace(/\/dev\/fd\/\d+/, '/dev/fd/N') : answer)), [
      ['web1'],
      'could not read inventory "/dev/fd/N": is not a regular file',
      `could not read inventory "${fifo}": is not a regular file`,
      'could not read inventory "/dev/zero": is not a regular file',
      `could not read inventory "${over}": is larger than 4 MiB`,
    ]);
    assert.throws(() => loadInventory(dir), (err) => err instanceof InventoryError && err.message === `could not read inventory "${dir}": is not a regular file`);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('a valid tunnel and manifest roots are kept', () => {
  const result = validateInventory({
    kubernetes: [{
      ...KUBE,
      tunnel: { host: 'bastion', localPort: 18002, remote: '127.0.0.1:6443' },
      manifestRoots: ['/srv/manifests'],
    }],
  });
  assert.deepEqual(result.kubernetes[0].tunnel, { host: 'bastion', localPort: 18002, remote: '127.0.0.1:6443' });
  assert.deepEqual(result.kubernetes[0].manifestRoots, ['/srv/manifests']);
});

test('loadInventory reports a path that exists but cannot be read as a file', () => {
  const dir = tempDir('ks-ivx-');
  try {
    assert.throws(() => loadInventory(dir), (err) => {
      assert.ok(err instanceof InventoryError);
      assert.ok(err.message.startsWith(`could not read inventory "${dir}": `), err.message);
      return true;
    });
    assert.throws(() => loadInventory(path.join(dir, 'none.json')), /inventory not found: ".*none\.json"; run ksproxy init to write one/);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
