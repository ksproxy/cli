// The page of kinds of the owner, docs/kinds/own.md: every inventory on it passes the real validation, every sample
// call gets the decision the page says from ksproxy check, and each refusal text it shows is what the code says.
import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { main } from '../src/cli/cli.js';
import { validateInventory } from '../src/inventory/inventory.js';
import { listedTools } from '../src/server/mcp.js';
import { callTool } from '../src/server/tools.js';
import {
  cleanupAll, fakeProcess, launch, makeWorld, ready, stopWith,
} from './start-helpers.js';
import { shellWords } from './shell-words.js';
import { tempDir } from './temp.js';

const PAGE = fs.readFileSync(fileURLToPath(new URL('../docs/kinds/own.md', import.meta.url)), 'utf8');
const blocks = [...PAGE.matchAll(/^ *```json\n([\s\S]*?)\n *```/gm)].map((match) => JSON.parse(match[1]));
// Each sample line of the page, with the last inventory written before it.
const samples = [];
for (const part of PAGE.split(/^\*\*(?:Read-only|Read and write):\*\*/m).slice(1)) {
  const inventory = JSON.parse(/```json\n([\s\S]*?)\n```/.exec(part)[1]);
  for (const [, verdict, line] of part.matchAll(/^- \*\*(Allowed|Refused):\*\* `([^`]+)`/gm)) samples.push({ inventory, verdict, line });
}

async function check(inventory, line) {
  const base = fs.realpathSync(tempDir('ks-own-doc-'));
  const bin = path.join(base, 'bin');
  fs.mkdirSync(bin);
  fs.mkdirSync(path.join(base, 'cfg'));
  fs.writeFileSync(path.join(bin, 'shopctl'), '#!/bin/sh\nexit 1\n', { mode: 0o755 });
  fs.writeFileSync(path.join(base, 'cfg', 'inventory.json'), JSON.stringify(inventory), { mode: 0o600 });
  const words = shellWords(line);
  assert.deepEqual(words.slice(0, 2), ['ksproxy', 'check'], line);
  const proc = fakeProcess();
  const code = await main(words.slice(1), { PATH: bin, KSPROXY_CONFIG_DIR: path.join(base, 'cfg'), KSPROXY_STATE_DIR: path.join(base, 'st') }, { process: proc });
  return { code, out: proc.stdout.text };
}

test('every inventory of the page passes the validation', () => {
  assert.equal(blocks.length, 3);
  for (const inventory of blocks) assert.doesNotThrow(() => validateInventory(inventory));
});

test('every sample call of the page is decided as the page says', async () => {
  assert.equal(samples.length, 4);
  for (const { inventory, verdict, line } of samples) {
    const { code, out } = await check(inventory, line);
    assert.equal(code, verdict === 'Allowed' ? 0 : 1, `${line}\n${out}`);
  }
  assert.equal((await check(blocks[0], 'ksproxy check shop shop-eu orders list')).out, 'ALLOWED by rule: orders list\n');
  assert.ok(PAGE.includes('```text\nALLOWED by rule: orders list\n```'));
});

test('each refusal text of the page is what the code says', () => {
  const cases = [['ssh', {}], ['secrets', {}], ['httpie', {}], ['Shop', {}], ['shop', { label: 'Sh' }]];
  for (const [name, more] of cases) {
    assert.throws(() => validateInventory({ kinds: { [name]: { program: 'shopctl', ...more } } }), (err) => PAGE.includes(`\`${err.message}\``), name);
  }
  assert.throws(() => validateInventory({ kinds: { shop: {} } }), (err) => err.message.startsWith('inventory: kinds: shop: program: '));
});

after(cleanupAll);

test('the tool list follows the file at once; the targets and rules count from the next start', async () => {
  assert.ok(PAGE.includes('The tool list follows the file at once; the targets and rules count from the next start.'));
  const world = await makeWorld();
  const program = path.join(world.base, 'shopctl');
  fs.writeFileSync(program, '#!/bin/sh\nexit 0\n', { mode: 0o755 });
  const file = path.join(world.env.KSPROXY_CONFIG_DIR, 'inventory.json');
  const write = (description, allow) => fs.writeFileSync(file, JSON.stringify({
    ...(description === null ? {} : { kinds: { shop: { program, description } } }),
    targets: description === null ? {} : { shop: [{ name: 'shop-eu', allow }] },
  }), { mode: 0o600 });
  const tool = () => listedTools(world.env).find(({ name }) => name === 'shop_exec')?.description;
  write('Old text.', ['orders list']);
  const session = launch(world, { all: true });
  await ready(session);
  const call = (command) => callTool('shop_exec', { target: 'shop-eu', command }, world.env);
  write('New text.', ['orders show']);
  assert.equal(tool(), 'New text.');
  assert.equal((await call('orders list')).isError, false);
  assert.equal((await call('orders show')).isError, true);
  write(null);
  assert.equal(tool(), undefined);
  assert.equal((await call('orders list')).isError, false);
  assert.equal(await stopWith(session), 0);
});
