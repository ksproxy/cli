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

// One name, web1, under two kinds.
const TWICE = JSON.stringify({
  ssh: [{ name: 'web1', host: 'web1.example.com', allow: ['uptime'] }],
  local: [{ name: 'web1', cwd: '/srv/web1', allow: ['git status'] }],
});
const FINE = JSON.stringify({ ssh: [{ name: 'web1', host: 'web1.example.com', allow: ['uptime'] }] });
const TEXT = 'local "web1": name: duplicate name: "ssh" already has a target of this name';

function world() {
  const base = fs.realpathSync(tempDir('ks-un-'));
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

test('ksproxy check shows the duplicate name and exits 2', async () => {
  const w = world();
  fs.writeFileSync(w.inventory, TWICE);
  const r = await cli(['check', 'ssh', 'web1', 'uptime'], w.env);
  assert.equal(r.code, 2);
  assert.equal(r.err, `${TEXT}\n`);
});

test('ksproxy start shows the duplicate name and exits 1', async () => {
  const stand = await makeWorld();
  fs.writeFileSync(path.join(stand.env.KSPROXY_CONFIG_DIR, 'inventory.json'), TWICE);
  const run = launch(stand, { all: true });
  assert.equal(await run.done, 1);
  assert.ok(run.proc.stderr.text.split('\n').includes(TEXT), run.proc.stderr.text);
});

test('ksproxy list shows the project that has the duplicate name and still lists the others', async () => {
  const w = world();
  fs.writeFileSync(w.inventory, FINE);
  fs.writeFileSync(w.project, TWICE);
  const r = await cli(['list'], w.env);
  assert.equal(r.code, 1);
  assert.equal(r.err, `project shop: ${TEXT}\n`);
  assert.equal(r.out, 'project default\n  ssh\n    web1\n');
});

test('ksproxy doctor shows the duplicate name', async () => {
  const w = world();
  fs.writeFileSync(w.inventory, TWICE);
  const r = await cli(['doctor', 'web1'], w.env);
  assert.notEqual(r.code, 0);
  assert.ok(`${r.out}${r.err}`.includes(TEXT), `${r.out}${r.err}`);
});
