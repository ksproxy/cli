import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { main } from '../src/cli/cli.js';
import {
  cleanupAll, fakeProcess, launch, makeWorld,
} from './start-helpers.js';
import { tempDir } from './temp.js';

const dirs = [];

after(() => {
  cleanupAll();
  for (const dir of dirs) fs.rmSync(dir, { recursive: true, force: true });
});

const SECRET = 's3cr3tVALUE';
// Broken on line 2, column 20: the secret value is not in quotes.
const BROKEN = `{\n  "mcp": [{ "env": ${SECRET}}]\n}`;

function world() {
  const base = fs.realpathSync(tempDir('ks-jp-'));
  dirs.push(base);
  const config = path.join(base, 'cfg');
  fs.mkdirSync(path.join(config, 'projects'), { recursive: true });
  const env = { KSPROXY_CONFIG_DIR: config, KSPROXY_STATE_DIR: path.join(base, 'st') };
  return {
    env,
    inventory: path.join(config, 'inventory.json'),
    project: path.join(config, 'projects', 'shop.json'),
  };
}

async function cli(args, env) {
  const proc = fakeProcess();
  const code = await main(args, env, { process: proc });
  return { code, out: proc.stdout.text, err: proc.stderr.text };
}

const MESSAGE = (file) => `inventory "${file}" is not valid JSON at line 2, column 20`;

// No 3 characters of the secret, and no word of the parser, anywhere in the text. The paths of the files are taken out
// first: the random name of a temporary folder can hold 3 characters of the secret by chance.
function assertPlaceOnly(text, ...files) {
  const rest = files.reduce((left, file) => left.split(file).join(''), text);
  for (let i = 0; i + 3 <= SECRET.length; i += 1) assert.ok(!rest.includes(SECRET.slice(i, i + 3)), rest);
  assert.ok(!rest.includes('Unexpected'), rest);
}

test('ksproxy list shows the place of the mistake, with and without --project, and no text of the file', async () => {
  const w = world();
  fs.writeFileSync(w.inventory, BROKEN);
  fs.writeFileSync(w.project, BROKEN);
  const all = await cli(['list'], w.env);
  assert.equal(all.code, 1);
  assert.equal(all.err, `project default: ${MESSAGE(w.inventory)}\nproject shop: ${MESSAGE(w.project)}\n`);
  assertPlaceOnly(all.err, w.inventory, w.project);
  const one = await cli(['list', '--project', 'shop'], w.env);
  assert.equal(one.code, 1);
  assert.equal(one.err, `${MESSAGE(w.project)}\n`);
});

test('ksproxy check shows the place of the mistake and no text of the file', async () => {
  const w = world();
  fs.writeFileSync(w.inventory, BROKEN);
  const r = await cli(['check', 'ssh', 'web1', 'uptime'], w.env);
  assert.equal(r.code, 2);
  assert.equal(r.err, `${MESSAGE(w.inventory)}\n`);
});

test('ksproxy start shows the place of the mistake and no text of the file', async () => {
  const stand = await makeWorld();
  fs.writeFileSync(path.join(stand.env.KSPROXY_CONFIG_DIR, 'inventory.json'), BROKEN);
  const run = launch(stand, { all: true });
  assert.equal(await run.done, 1);
  const text = run.proc.stderr.text;
  const file = path.join(stand.env.KSPROXY_CONFIG_DIR, 'inventory.json');
  assert.ok(text.split('\n').includes(MESSAGE(file)), text);
  assertPlaceOnly(text, file);
});
