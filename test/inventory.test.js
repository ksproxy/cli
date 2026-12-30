import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { InventoryError, sampleInventory, validateInventory, loadInventory } from '../src/inventory/inventory.js';
import { tempDir } from './temp.js';

const SAMPLE_INVENTORY = sampleInventory();

// The sample in the older form, its kinds at the top level.
const clone = () => structuredClone(SAMPLE_INVENTORY.targets);

function bad(mutate, pattern) {
  const inv = clone();
  mutate(inv);
  assert.throws(
    () => validateInventory(inv),
    (err) => err instanceof InventoryError && pattern.test(err.message),
    pattern.toString(),
  );
}

function kubeEntry(name, proxyPort, extra = {}) {
  return { name, kubeconfig: '/k.yaml', proxyPort, ...extra };
}

test('sample inventory is valid and normalised', () => {
  const inv = validateInventory(SAMPLE_INVENTORY);
  assert.equal(inv.ssh.length, 1);
  assert.equal(inv.kubernetes.length, 1);
  assert.deepEqual(inv.ssh[0], {
    kind: 'ssh',
    name: 'web1',
    host: 'web1.example.com',
    description: 'production web box',
    allow: ['systemctl status *', 'journalctl -u myapp ...', 'df -h'],
    block: [],
  });
  const kube = inv.kubernetes[0];
  assert.equal(kube.kind, 'kubernetes');
  assert.equal(kube.kubeconfig, path.join(os.homedir(), '.kube/lab-agent.yaml'));
  assert.deepEqual(kube.manifestRoots, [path.join(os.homedir(), 'projects/lab/manifests')]);
  assert.deepEqual(kube.tunnel, { host: 'bastion.example.com', localPort: 16443, remote: '127.0.0.1:6443' });
  assert.equal(kube.proxyPort, 8001);
});

test('defaults: allow, description, manifestRoots, tunnel', () => {
  const inv = validateInventory({
    ssh: [{ name: 'a', host: 'h' }],
    kubernetes: [kubeEntry('k', 9000)],
  });
  assert.deepEqual(inv.ssh[0].allow, []);
  assert.equal(inv.ssh[0].description, '');
  assert.deepEqual(inv.kubernetes[0].allow, []);
  assert.deepEqual(inv.kubernetes[0].manifestRoots, []);
  assert.equal(inv.kubernetes[0].tunnel, null);
});

test('allow "any" is preserved', () => {
  const inv = validateInventory({ ssh: [{ name: 'a', host: 'h', allow: 'any' }] });
  assert.equal(inv.ssh[0].allow, 'any');
});

test('empty and ssh-only inventories', () => {
  assert.deepEqual(validateInventory({}), {
    ssh: [], kubernetes: [], local: [], http: [], command: [], elasticsearch: [], rabbitmq: [], redis: [], postgres: [], mysql: [], sqlite: [], oracle: [], mongodb: [], kafka: [], cassandra: [], mcp: [], mssql: [], reviewers: {}, extraCaFiles: [], secrets: {},
  });
  const inv = validateInventory({ ssh: [{ name: 'a', host: 'h' }] });
  assert.deepEqual(inv.kubernetes, []);
});

test('top level must be an object', () => {
  assert.throws(() => validateInventory([]), InventoryError);
});

test('unknown keys are errors', () => {
  bad((inv) => { inv.extra = 1; }, /extra/);
  bad((inv) => { inv.ssh[0].alow = []; }, /alow/);
  bad((inv) => { inv.kubernetes[0].tunnel.bogus = 1; }, /bogus/);
});

test('name rules', () => {
  bad((inv) => { inv.ssh[0].name = 'Web1'; }, /name/);
  bad((inv) => { inv.ssh[0].name = '-x'; }, /name/);
  bad((inv) => { inv.ssh[0].name = 'a'.repeat(32); }, /name/);
  bad((inv) => { inv.ssh.push({ ...inv.ssh[0] }); }, /duplicate/);
});

test('the same name under two kinds is refused, and two different names are accepted', () => {
  assert.equal(
    THROWS({ ssh: [{ name: 'x', host: 'h' }], kubernetes: [kubeEntry('x', 9000)] }),
    'kubernetes "x": name: duplicate name: "ssh" already has a target of this name',
  );
  assert.doesNotThrow(() => validateInventory({
    ssh: [{ name: 'x', host: 'h' }],
    kubernetes: [kubeEntry('y', 9000)],
  }));
});

test('host rules', () => {
  bad((inv) => { inv.ssh[0].host = '-oProxyCommand=x'; }, /host/);
  bad((inv) => { delete inv.ssh[0].host; }, /host/);
  bad((inv) => { inv.kubernetes[0].tunnel.host = '-bad'; }, /tunnel\.host/);
});

test('port rules', () => {
  bad((inv) => { inv.kubernetes[0].proxyPort = 80; }, /proxyPort/);
  bad((inv) => { inv.kubernetes[0].proxyPort = 70000; }, /proxyPort/);
  bad((inv) => { inv.kubernetes[0].proxyPort = '8001'; }, /proxyPort/);
  bad((inv) => { inv.kubernetes.push(kubeEntry('k2', 8001)); }, /proxyPort/);
  bad((inv) => { inv.kubernetes.push(kubeEntry('k2', 16443)); }, /proxyPort/);
  bad((inv) => { inv.kubernetes.push(kubeEntry('k2', 9000, { tunnel: { host: 'h', localPort: 8001, remote: 'a:1' } })); }, /localPort/);
});

test('tunnel.remote rule', () => {
  bad((inv) => { inv.kubernetes[0].tunnel.remote = 'nohost'; }, /tunnel\.remote/);
});

test('allow rules', () => {
  bad((inv) => { inv.ssh[0].allow = 'all'; }, /allow/);
  bad((inv) => { inv.ssh[0].allow = ['']; }, /allow\[0\]/);
  bad((inv) => { inv.ssh[0].allow = ['df -h', 'get ... pods']; }, /allow\[1\].*"\.\.\." must be the last word of the rule/);
  bad((inv) => { inv.kubernetes[0].allow = ['get ... pods']; }, /allow\[0\]/);
});

test('kubeconfig must be absolute', () => {
  bad((inv) => { inv.kubernetes[0].kubeconfig = 'kube.yaml'; }, /kubeconfig/);
  bad((inv) => { inv.kubernetes[0].manifestRoots = ['rel/dir']; }, /manifestRoots\[0\]/);
});

test('errors name the kind and entry', () => {
  bad((inv) => { inv.ssh[0].host = '-x'; }, /ssh "web1": host/);
  bad((inv) => { inv.kubernetes[0].proxyPort = 80; }, /kubernetes "lab": proxyPort/);
});

test('loadInventory', () => {
  const dir = tempDir('ks-inv-');
  const file = path.join(dir, 'inventory.json');
  assert.throws(
    () => loadInventory(file),
    (err) => err instanceof InventoryError && err.message.includes('ksproxy init'),
  );
  fs.writeFileSync(file, '{ not json');
  assert.throws(
    () => loadInventory(file),
    (err) => err instanceof InventoryError && err.message.includes('not valid JSON'),
  );
  fs.writeFileSync(file, JSON.stringify(SAMPLE_INVENTORY));
  assert.equal(loadInventory(file).ssh[0].name, 'web1');
  fs.writeFileSync(file, JSON.stringify({ nope: 1 }));
  assert.throws(() => loadInventory(file), InventoryError);
});

test('tunnel.remote port must be 1 to 65535', () => {
  bad((inv) => { inv.kubernetes[0].tunnel.remote = 'h:0'; }, /tunnel\.remote/);
  bad((inv) => { inv.kubernetes[0].tunnel.remote = 'h:70000'; }, /tunnel\.remote/);
  bad((inv) => { inv.kubernetes[0].tunnel.remote = 'h:65536'; }, /tunnel\.remote/);
  const inv = clone();
  inv.kubernetes[0].tunnel.remote = 'h:65535';
  assert.doesNotThrow(() => validateInventory(inv));
});

function brokenFile(text) {
  const dir = fs.realpathSync(tempDir('ks-inv-'));
  const file = path.join(dir, 'inventory.json');
  fs.writeFileSync(file, text);
  return { dir, file };
}

const BACKSLASH_HINT = '; in the inventory file a backslash is written twice: \\\\*';

test('loadInventory says the line and column of the mistake, and nothing else, when the place is known', () => {
  const { dir, file } = brokenFile('{\n  "ssh": [\n    { "name": "web1" },\n  ]\n}');
  try {
    assert.throws(() => loadInventory(file), (err) => {
      assert.ok(err instanceof InventoryError);
      assert.equal(err.message, `inventory "${file}" is not valid JSON at line 4, column 3`);
      return true;
    });
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('loadInventory says no place when the scan finds none', () => {
  const { dir, file } = brokenFile('{}');
  const real = JSON.parse;
  try {
    JSON.parse = () => { throw new SyntaxError('stand-in'); };
    assert.throws(() => loadInventory(file), (err) => {
      assert.equal(err.message, `inventory "${file}" is not valid JSON`);
      return true;
    });
  } finally {
    JSON.parse = real;
    fs.rmSync(dir, { recursive: true, force: true });
  }
  // The hint comes after the place; a lone backslash before a star always breaks the scan, so no place never has the hint.
  const second = brokenFile('{"a": "\\*"}');
  try {
    assert.throws(() => loadInventory(second.file), (err) => {
      assert.equal(err.message, `inventory "${second.file}" is not valid JSON at line 1, column 9${BACKSLASH_HINT}`);
      return true;
    });
  } finally {
    fs.rmSync(second.dir, { recursive: true, force: true });
  }
});

test('loadInventory never shows text of the file next to the mistake, not even 3 characters of a secret', () => {
  const secret = 's3cr3tVALUE';
  const head = '{"mcp": [{"name": "m", "env": {"TOKEN": ';
  const cases = [
    [`${head}${secret}, "OTHER": "x"}}]}`, 41],
    [`${head}"${secret}" "OTHER": "x"}}]}`, 55],
    [`${head}"${secret}",}}]}`, 55],
    [`${head}"${secret}"`, 54],
    [`${head}"${secret}\\q"}}]}`, 54],
    [`${head}${secret.slice(2)}}}]}`, 41],
  ];
  for (const [text, column] of cases) {
    const { dir, file } = brokenFile(text);
    try {
      assert.throws(() => loadInventory(file), (err) => {
        assert.equal(err.message, `inventory "${file}" is not valid JSON at line 1, column ${column}`);
        // The path is the only other text; its random folder name can hold 3 characters of the secret by chance.
        const rest = err.message.replace(file, '');
        for (let i = 0; i + 3 <= secret.length; i += 1) assert.ok(!rest.includes(secret.slice(i, i + 3)), rest);
        return true;
      });
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  }
});

// A target name is used once in one inventory file, whatever the kind.
const THROWS = (raw) => {
  try {
    validateInventory(raw);
  } catch (err) {
    assert.ok(err instanceof InventoryError);
    return err.message;
  }
  return assert.fail('the inventory was accepted');
};
const SSH_WEB1 = { name: 'web1', host: 'web1.example.com', allow: ['uptime'] };
const LOCAL_WEB1 = { name: 'web1', cwd: '/srv/web1', allow: ['git status'] };
const SQLITE_WEB1 = { name: 'web1', file: '/srv/web1.db' };

test('one name under two kinds that have a flag is refused, and the first holder is named', () => {
  assert.equal(
    THROWS({ ssh: [SSH_WEB1], local: [LOCAL_WEB1] }),
    'local "web1": name: duplicate name: "ssh" already has a target of this name',
  );
  assert.equal(
    THROWS({ ssh: [SSH_WEB1], postgres: [{ name: 'web1' }] }),
    'postgres "web1": name: duplicate name: "ssh" already has a target of this name',
  );
});

test('one name under two kinds, one of them a kind that has no flag, is refused', () => {
  assert.equal(
    THROWS({ ssh: [SSH_WEB1], sqlite: [SQLITE_WEB1] }),
    'sqlite "web1": name: duplicate name: "ssh" already has a target of this name',
  );
  assert.equal(
    THROWS({ sqlite: [SQLITE_WEB1], mcp: [{ name: 'web1' }] }),
    'mcp "web1": name: duplicate name: "sqlite" already has a target of this name',
  );
});

test('one name under three kinds names the first holder, in the order of the kinds', () => {
  assert.equal(
    THROWS({ mcp: [{ name: 'web1' }], sqlite: [SQLITE_WEB1], ssh: [SSH_WEB1] }),
    'sqlite "web1": name: duplicate name: "ssh" already has a target of this name',
  );
  assert.equal(
    THROWS({ ssh: [SSH_WEB1], local: [{ name: 'other', cwd: '/srv/o' }, LOCAL_WEB1], mcp: [{ name: 'web1' }] }),
    'local "web1": name: duplicate name: "ssh" already has a target of this name',
  );
});

test('two targets of one kind with one name give the text without a holder', () => {
  assert.equal(THROWS({ ssh: [SSH_WEB1, { ...SSH_WEB1, host: 'other.example.com' }] }), 'ssh "web1": name: duplicate name');
});

test('different names under different kinds are accepted, and so is a reviewer name that is a target name', () => {
  const inv = validateInventory({ ssh: [SSH_WEB1], local: [{ ...LOCAL_WEB1, name: 'web2' }] });
  assert.equal(inv.ssh[0].name, 'web1');
  assert.equal(inv.local[0].name, 'web2');
  const withReviewer = validateInventory({ reviewers: { web1: { baseUrl: 'https://review.example.com/v1', model: 'm' } }, ssh: [SSH_WEB1] });
  assert.equal(withReviewer.ssh[0].name, 'web1');
});

test('the same name in the default inventory and in a project file, and in two project files, loads', () => {
  const dir = tempDir('ks-inv-');
  const files = ['inventory.json', 'shop.json', 'ops.json'].map((name) => path.join(dir, name));
  for (const file of files) fs.writeFileSync(file, JSON.stringify({ ssh: [SSH_WEB1] }));
  for (const file of files) assert.equal(loadInventory(file).ssh[0].name, 'web1');
});
