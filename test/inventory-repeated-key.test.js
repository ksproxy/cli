// The inventory refuses a key that is written twice in any object of the file.
import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { InventoryError, loadInventory } from '../src/inventory/inventory.js';
import { otherInventories } from '../src/inventory/projects.js';
import { main } from '../src/cli/cli.js';
import { cleanupAll, fakeProcess, makeWorld } from './start-helpers.js';
import { tempDir } from './temp.js';

after(cleanupAll);

const keep = (key, line, column) => `"${key}" is written twice, again at line ${line}, column ${column}; keep one`;
const ssh = '"name": "web1", "host": "web1.example.com"';

// The text of a file, one line break before the second of the two keys, and what is said of it.
const CASES = [
  ['two "allow" lists of a target', `{"ssh": [{${ssh}, "allow": ["uptime"],\n"allow": "any"}]}`, keep('allow', 2, 1)],
  ['two "env" of a target', `{"targets": {"command": [{"name": "c", "program": "x", "env": {},\n  "env": {}}]}}`, keep('env', 2, 3)],
  ['two equal names inside "env"', `{"command": [{"name": "c", "program": "x", "env": {"A": "1",\n"A": "2"}}]}`, keep('A', 2, 1)],
  ['a key twice in an entry of "kinds"', `{"kinds": {"shop": {"program": "a",\n"program": "b"}}}`, keep('program', 2, 1)],
  ['a reviewer twice', `{"reviewers": {"r1": {},\n"r1": {}}}`, keep('r1', 2, 1)],
  ['a field of a reviewer twice', `{"reviewers": {"r1": {"model": "m",\n"model": "n"}}}`, keep('model', 2, 1)],
  ['a field of a port forward twice', `{"portforwards": {"ssh": [{"name": "p", "to": "192.0.2.1:1",\n"to": "192.0.2.2:2"}]}}`, keep('to', 2, 1)],
  ['a key twice far down', `{"a": [[{"b": [{"c": 1,\n"\\u0063": 2}]}]]}`, keep('c', 2, 1)],
  ['a long key, which is cut', `{"ssh": [{"${'k'.repeat(100)}": 1,\n"${'k'.repeat(100)}": 2}]}`, keep(`${'k'.repeat(63)}…`, 2, 1)],
];

test('a key written twice in any object of the file is refused with the key and the place of the second', () => {
  const file = path.join(tempDir('ks-twice-'), 'inventory.json');
  for (const [what, text, problem] of CASES) {
    assert.doesNotThrow(() => JSON.parse(text), what);
    fs.writeFileSync(file, text, { mode: 0o600 });
    assert.throws(() => loadInventory(file), (err) => err instanceof InventoryError && err.message === `inventory "${file}": ${problem}`, what);
  }
});

test('the same key in two objects, and in a list of objects, is no key written twice', () => {
  const file = path.join(tempDir('ks-twice-'), 'inventory.json');
  fs.writeFileSync(file, JSON.stringify({
    ssh: [{ name: 'web1', host: 'web1.example.com', allow: ['uptime'] }, { name: 'web2', host: 'web2.example.com', allow: ['uptime'] }],
  }), { mode: 0o600 });
  assert.equal(loadInventory(file).ssh.length, 2);
});

test('the commands say so, for the file of their project and for that of another one', async () => {
  const world = await makeWorld({ local: [{}] });
  const run = async (argv) => {
    const proc = fakeProcess();
    const code = await main(argv, world.env, { process: proc });
    return { code, out: proc.stdout.text, err: proc.stderr.text };
  };
  const config = world.env.KSPROXY_CONFIG_DIR;
  const own = path.join(config, 'inventory.json');
  const [, text, problem] = CASES[0];
  fs.mkdirSync(path.join(config, 'projects'), { mode: 0o700 });
  const other = path.join(config, 'projects', 'ops.json');
  fs.writeFileSync(other, text, { mode: 0o600 });
  assert.deepEqual(otherInventories(world.env), { others: [], unreadable: other, reason: problem });
  const local = await run(['check', 'local', 'infra', 'cat', 'a.txt']);
  assert.equal(local.out, `DENIED: could not read "${other}" to protect the files it names: ${problem}\n`);
  fs.writeFileSync(own, text);
  for (const argv of [['list'], ['check', 'ssh', 'web1', 'uptime'], ['start', '--all'], ['doctor']]) {
    const said = await run(argv);
    assert.notEqual(said.code, 0, argv.join(' '));
    assert.ok(`${said.out}${said.err}`.includes(problem), `${argv.join(' ')}: ${said.out}${said.err}`);
  }
});
