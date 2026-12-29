// An inventory error is cleaned for the terminal before it is printed.
import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { main } from '../src/cli/cli.js';
import { cleanupAll, fakeProcess, makeWorld } from './start-helpers.js';

after(cleanupAll);

// A key with an escape sequence, as JSON writes it, and as the terminal may see it.
const KEY = '\\u001b[31m';
const SHOWN = '\\u001b[31m';
const FILES = [
  ['an unknown field', `{"ssh": [], "${KEY}": 1}`],
  ['an unknown field of a target', `{"ssh": [{"name": "web1", "host": "web1.example.com", "${KEY}": 1}]}`],
  ['a key written twice', `{"ssh": [{"${KEY}": 1,\n"${KEY}": 2}]}`],
];
const COMMANDS = [['list'], ['check', 'ssh', 'web1', 'uptime'], ['start', '--all'], ['expose', '--all', '--listen', '127.0.0.1:1']];

test('An inventory error is cleaned for the terminal before it is printed', async () => {
  const world = await makeWorld({ local: [{}] });
  const run = async (argv) => {
    const proc = fakeProcess({ exit: () => {} });
    await main(argv, world.env, { process: proc });
    return `${proc.stdout.text}${proc.stderr.text}`;
  };
  const config = world.env.KSPROXY_CONFIG_DIR;
  const own = path.join(config, 'inventory.json');
  const good = fs.readFileSync(own, 'utf8');
  for (const [what, text] of FILES) {
    fs.writeFileSync(own, text);
    for (const argv of COMMANDS) {
      const said = await run(argv);
      assert.ok(said.includes(SHOWN), `${what}, ${argv[0]}: ${JSON.stringify(said)}`);
      assert.ok(!said.includes('\u001b'), `${what}, ${argv[0]}: ${JSON.stringify(said)}`);
    }
  }
  // The file of another project, which the error of a local target names.
  fs.writeFileSync(own, good);
  fs.mkdirSync(path.join(config, 'projects'), { mode: 0o700 });
  fs.writeFileSync(path.join(config, 'projects', 'ops.json'), FILES[2][1], { mode: 0o600 });
  const said = await run(['check', 'local', 'infra', 'cat', 'a.txt']);
  assert.ok(said.includes(SHOWN) && !said.includes('\u001b'), JSON.stringify(said));
});
