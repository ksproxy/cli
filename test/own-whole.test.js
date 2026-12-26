// The whole way of a kind of the owner, with a valid inventory file and a real program: validate, start, ksproxy mcp,
// ksproxy expose, the log, reconnect, the rule test, the page, and two projects that define the kind with other texts.
// The parts of each step have tests of their own (test/own-*.test.js).
import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import readline from 'node:readline';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { newToken } from '../src/server/token.js';
import { makeState } from '../src/web/state.js';
import {
  cleanupAll, freePorts, launch, makeWorld, ready, stopWith, waitFor,
} from './start-helpers.js';

const BIN = fileURLToPath(new URL('../bin/ksproxy.js', import.meta.url));
const SECRET_VAR = 'OWN_WHOLE_TEST_TOKEN';
const SECRET = 'whole-S3CR3T-9d1ab7-unmistakable';
const LIMIT = { timeout: 120000 };

const children = new Set();
after(() => {
  for (const child of children) child.kill('SIGKILL');
  cleanupAll();
});

// A stand-in for the CLI of the owner: it keeps each run, answers status, else says its words and its token.
function standIn(dir) {
  const file = path.join(dir, 'shopctl');
  fs.writeFileSync(file, `#!/bin/sh
echo "$*" >> "${dir}/runs"
case "$*" in *status*) exit 0;; esac
echo "args: $*"
echo "token: $SHOP_TOKEN"
`, { mode: 0o755 });
  return { file, runs: () => fs.readFileSync(path.join(dir, 'runs'), 'utf8').trim().split('\n') };
}

const definition = (program, description, region) => ({
  label: 'sh', description, program, args: ['--region', region], ping: 'status', pingEvery: 60,
});
const shopTarget = {
  name: 'shop-eu', description: 'the shop in Europe', env: { SHOP_TOKEN: { from: 'env', key: SECRET_VAR } }, allow: ['orders list', 'orders show *'],
};

async function world(projects = {}) {
  const w = await makeWorld({ extraEnv: { [SECRET_VAR]: SECRET } });
  const bin = path.join(w.base, 'bin');
  fs.mkdirSync(bin);
  w.cli = standIn(bin);
  const config = w.env.KSPROXY_CONFIG_DIR;
  const write = (file, raw) => fs.writeFileSync(path.join(config, file), JSON.stringify(raw), { mode: 0o600 });
  const inventory = JSON.parse(fs.readFileSync(path.join(config, 'inventory.json'), 'utf8'));
  write('inventory.json', { kinds: { shop: definition(w.cli.file, 'Read the orders.', 'eu') }, targets: { ...inventory, shop: [shopTarget] } });
  fs.mkdirSync(path.join(config, 'projects'), { mode: 0o700 });
  for (const [name, [description, region]] of Object.entries(projects)) {
    write(path.join('projects', `${name}.json`), { kinds: { shop: definition(w.cli.file, description, region) }, targets: { shop: [shopTarget] } });
  }
  delete w.env.KSPROXY_PROJECT;
  w.env.NO_COLOR = '1';
  [w.port] = await freePorts(1);
  w.token = newToken(w.env);
  return w;
}

function ksproxy(args, env) {
  const child = spawn(process.execPath, [BIN, ...args], { env, stdio: ['pipe', 'pipe', 'pipe'] });
  children.add(child);
  child.said = '';
  for (const stream of [child.stdout, child.stderr]) stream.on('data', (chunk) => { child.said += chunk; });
  child.done = new Promise((resolve) => {
    child.on('close', (code) => {
      children.delete(child);
      resolve(code);
    });
  });
  return child;
}
const until = (child, part, what) => waitFor(() => child.said.includes(part), 30000, `${what}: ${child.said}`);
const stop = (child) => {
  child.kill('SIGINT');
  return child.done;
};
async function run(w, args) {
  const child = ksproxy(args, w.env);
  child.stdin.end();
  const code = await child.done;
  return { code, said: child.said };
}

function agent(w, args = ['mcp']) {
  const child = ksproxy(args, w.env);
  const lines = readline.createInterface({ input: child.stdout });
  const waiting = [];
  lines.on('line', (line) => {
    const message = JSON.parse(line);
    if (message.id !== undefined) waiting.shift()(message.result);
  });
  const ask = (method, params) => new Promise((resolve) => {
    waiting.push(resolve);
    child.stdin.write(`${JSON.stringify({
      jsonrpc: '2.0', id: 1, method, params,
    })}\n`);
  });
  return {
    ask,
    end: () => {
      child.stdin.end();
      return child.done;
    },
  };
}

// A caller of the network.
const network = (w) => ({
  ask: (method, params) => new Promise((resolve, reject) => {
    const req = http.request({
      host: '127.0.0.1', port: w.port, method: 'POST', path: '/mcp', agent: false,
      headers: { authorization: `Bearer ${w.token}`, 'content-type': 'application/json' },
    }, (res) => {
      let text = '';
      res.setEncoding('utf8');
      res.on('data', (chunk) => { text += chunk; });
      res.on('end', () => resolve(JSON.parse(text).result));
    });
    req.on('error', reject);
    req.end(JSON.stringify({
      jsonrpc: '2.0', id: 1, method, params,
    }));
  }),
});

const call = async (caller, args) => (await caller.ask('tools/call', { name: 'shop_exec', arguments: args })).content[0].text;
const toolsOf = async (caller) => (await caller.ask('tools/list')).tools;
const listed = async (caller) => JSON.parse((await caller.ask('tools/call', { name: 'list_targets', arguments: {} })).content[0].text).targets;
const order = (target) => ({ target, command: 'orders list' });
const everyFile = (folder) => fs.readdirSync(folder, { recursive: true, withFileTypes: true })
  .filter((one) => one.isFile()).map((one) => path.join(one.parentPath, one.name));

test('a kind of the owner from the inventory to the agent, the network, the log and a reconnect', LIMIT, async () => {
  const w = await world();
  const validated = await run(w, ['validate']);
  assert.equal(validated.code, 0, validated.said);
  assert.match(validated.said, /shop-eu/);
  assert.match((await run(w, ['check', 'shop', 'shop-eu', 'orders', 'list'])).said, /^ALLOWED by rule: orders list/);

  const session = ksproxy(['start', '--all'], w.env);
  await until(session, 'Leave this running', 'the session');
  assert.deepEqual(w.cli.runs(), ['--region eu status']);
  const local = agent(w);
  const tool = (await toolsOf(local)).find(({ name }) => name === 'shop_exec');
  assert.equal(tool.description, 'Read the orders.');
  const target = (await listed(local)).find(({ name }) => name === 'shop-eu');
  assert.deepEqual([target.kind, target.state], ['shop', 'up']);
  assert.equal(await call(local, order('shop-eu')), 'exit code: 0\n--- stdout ---\nargs: --region eu orders list\ntoken: [hidden]');
  assert.match(await call(local, { target: 'shop-eu', command: 'orders delete 7' }), /^REFUSED \(shop shop-eu\): not on the allowlist/);

  const served = ksproxy(['expose', 'default/shop', '--listen', `127.0.0.1:${w.port}`], w.env);
  await until(served, '[listen] default: http://', 'the listener');
  const outside = network(w);
  assert.deepEqual((await toolsOf(outside)).map(({ name }) => name), ['list_targets', 'shop_exec']);
  assert.deepEqual((await listed(outside)).map(({ name }) => name), ['shop-eu']);
  assert.match(await call(outside, order('shop-eu')), /token: \[hidden\]$/);
  assert.equal(await stop(served), 0);
  const unknown = await run(w, ['expose', 'default/dns', '--listen', `127.0.0.1:${w.port}`]);
  assert.equal(unknown.code, 2);
  assert.match(unknown.said, /default\/dns: dns is no kind of target/);

  const reconnected = await run(w, ['reconnect', 'shop-eu']);
  assert.equal(reconnected.code, 0, reconnected.said);
  assert.match(reconnected.said, /sh shop-eu UP/);
  assert.match(await call(local, order('shop-eu')), /args: --region eu orders list/);

  const log = await run(w, ['log']);
  assert.match(log.said, /sh +shop-eu +ok +[0-9.]+s +orders list/);
  assert.match(log.said, /sh +shop-eu +DENIED +orders delete 7 {2}\[not on allowlist\]/);
  assert.match((await run(w, ['status'])).said, /up {4}sh {4}shop-eu/);

  const state = makeState(w.env);
  state.open(() => {});
  try {
    await waitFor(() => state.picture().some((line) => line.t === 'target' && line.kind === 'sh' && line.state === 'up'), 20000, 'the page');
    const picture = state.picture();
    const line = picture.find((one) => one.t === 'target' && one.kind === 'sh');
    assert.deepEqual([line.like, line.name, line.rules.allow], ['cmd', 'shop-eu', ['orders list', 'orders show *']]);
    assert.ok(!JSON.stringify(picture).includes(SECRET));
    assert.ok(!JSON.stringify(picture).includes('shopctl'), 'the program is not shown');
  } finally {
    state.close();
  }

  // Before the session ends: session.json, AGENT.md, the log and the rest of the state folder hold no secret.
  const files = everyFile(w.env.KSPROXY_STATE_DIR);
  assert.ok(files.some((file) => file.endsWith('session.json')) && files.some((file) => file.endsWith('AGENT.md')));
  for (const file of files) assert.ok(!fs.readFileSync(file, 'utf8').includes(SECRET), file);
  assert.match(fs.readFileSync(path.join(w.sessionDir, 'AGENT.md'), 'utf8'), /- `shop_exec \{ target, command, timeout_seconds\? \}` - Read the orders\./);
  assert.ok(!session.said.includes(SECRET));

  await local.end();
  assert.equal(await stop(session), 0);
});

test('the rule test of start decides a call of an own target as the call is decided', LIMIT, async () => {
  const w = await world();
  let tester;
  const webPage = {
    send() {},
    register(project, given) {
      tester = given;
      return () => {};
    },
  };
  const session = launch(w, { all: true, web: true }, { webPage });
  await ready(session);
  await waitFor(() => tester !== undefined, 10000, 'the tester');
  const ask = (mode, input) => tester({
    id: 1, mode, project: 'default', kind: 'shop', name: 'shop-eu', input, logged: null,
  });
  assert.deepEqual([ask('try', 'orders list').verdict, ask('try', 'orders delete').verdict], ['allowed', 'refused']);
  assert.deepEqual(ask('examples', null).examples.allowed.map((one) => one.input), ['orders list', 'orders show x']);
  assert.equal(await stopWith(session), 0);
});

test('two projects with other texts for one name: one tool with both, and each call goes to its own project', LIMIT, async () => {
  const w = await world({ ops: ['Read the orders of ops.', 'us'] });
  const everywhere = () => agent(w, ['mcp', '--all-projects']);
  const before = everywhere();
  const both = 'default: Read the orders. ops: Read the orders of ops.';
  assert.equal((await toolsOf(before)).find(({ name }) => name === 'shop_exec').description, both);
  await before.end();

  const session = ksproxy(['start', '--all-projects', '--all'], w.env);
  await until(session, 'Leave this running', 'the session');
  const local = everywhere();
  const tools = (await toolsOf(local)).filter(({ name }) => name === 'shop_exec');
  assert.equal(tools.length, 1);
  assert.equal(tools[0].description, both);
  assert.match(await call(local, order('default/shop-eu')), /args: --region eu orders list/);
  assert.match(await call(local, order('ops/shop-eu')), /args: --region us orders list/);
  assert.deepEqual((await listed(local)).filter(({ kind }) => kind === 'shop').map(({ name }) => name), ['default/shop-eu', 'ops/shop-eu']);
  await local.end();
  assert.equal(await stop(session), 0);
});
