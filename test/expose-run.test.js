import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import readline from 'node:readline';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { newToken } from '../src/server/token.js';
import {
  cleanupAll, freePorts, makeWorld, waitFor,
} from './start-helpers.js';

// A whole run with real processes: ksproxy start in one, ksproxy expose in another, a caller of the network and a local
// agent through ksproxy mcp at once.

const BIN = fileURLToPath(new URL('../bin/ksproxy.js', import.meta.url));
const SSH_ENV_LOG_KEY = ['KSPROXY', 'FAKE', 'SSH', 'ENV', 'LOG'].join('_');
const REVIEW_VAR = 'SHOP_REVIEW_KEY';
// A credential of the project ops, which no list here names.
const OTHER_VAR = 'OPS_REVIEW_KEY';

const children = new Set();
after(() => {
  for (const child of children) child.kill('SIGKILL');
  cleanupAll();
});

// The default inventory: the ssh server web1 and the local folders work and notes.
async function world() {
  const w = await makeWorld({
    ssh: [{
      name: 'web1', host: 'web1.example.com', description: 'web box', allow: ['uptime', 'slow'],
    }],
  });
  const file = path.join(w.env.KSPROXY_CONFIG_DIR, 'inventory.json');
  const inventory = JSON.parse(fs.readFileSync(file, 'utf8'));
  inventory.local = ['work', 'notes'].map((name) => {
    const cwd = path.join(w.base, name);
    fs.mkdirSync(cwd);
    fs.writeFileSync(path.join(cwd, 'a.txt'), `hello from ${name}\n`);
    return {
      name, cwd, description: `the ${name} folder`, allow: ['cat *'],
    };
  });
  // A reviewer that no target uses: its key variable is a credential of the inventory.
  inventory.reviewers = { r1: { baseUrl: 'https://review.example.com/v1', model: 'test-model', keyEnv: REVIEW_VAR } };
  fs.writeFileSync(file, JSON.stringify(inventory));
  const projects = path.join(w.env.KSPROXY_CONFIG_DIR, 'projects');
  fs.mkdirSync(projects, { mode: 0o700 });
  fs.writeFileSync(path.join(projects, 'ops.json'), JSON.stringify({ reviewers: { r1: { ...inventory.reviewers.r1, keyEnv: OTHER_VAR } } }));
  delete w.env.KSPROXY_PROJECT;
  w.env.NO_COLOR = '1';
  [w.port] = await freePorts(1);
  w.token = newToken(w.env);
  return w;
}

// ksproxy in a process of its own; said is what it wrote to both streams.
function ksproxy(args, env) {
  const child = spawn(process.execPath, [BIN, ...args], { env, stdio: ['pipe', 'pipe', 'pipe'] });
  children.add(child);
  child.said = '';
  for (const stream of [child.stdout, child.stderr]) stream.on('data', (chunk) => { child.said += chunk; });
  child.done = new Promise((resolve) => {
    child.on('exit', (code) => {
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

async function startOf(w) {
  const child = ksproxy(['start', '--all'], w.env);
  await until(child, 'Leave this running', 'the session');
  return child;
}

async function exposeOf(w, list, extra = {}) {
  const child = ksproxy(['expose', list, '--listen', `127.0.0.1:${w.port}`], { ...w.env, ...extra });
  await until(child, '[listen] default: http://', 'the listener');
  return child;
}

// One JSON-RPC request of a caller of the network.
function ask(w, method, params) {
  const body = JSON.stringify({
    jsonrpc: '2.0', id: 1, method, params,
  });
  return new Promise((resolve, reject) => {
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
    req.end(body);
  });
}

// ksproxy mcp, as a local agent runs it: ask sends one request and gives its result.
function agent(w) {
  const child = ksproxy(['mcp'], w.env);
  const lines = readline.createInterface({ input: child.stdout });
  const waiting = [];
  lines.on('line', (line) => waiting.shift()(JSON.parse(line).result));
  return {
    ask: (method, params) => new Promise((resolve) => {
      waiting.push(resolve);
      child.stdin.write(`${JSON.stringify({
        jsonrpc: '2.0', id: 1, method, params,
      })}\n`);
    }),
    end: () => {
      child.stdin.end();
      return child.done;
    },
  };
}

const call = async (caller, name, args) => (await caller.ask('tools/call', { name, arguments: args })).content[0].text;
const listed = async (caller) => JSON.parse(await call(caller, 'list_targets', {})).targets.map((target) => target.name);
const toolsOf = async (caller) => (await caller.ask('tools/list')).tools.map((tool) => tool.name);
const cat = (target) => ({ target, command: 'cat a.txt' });

test('one target of a project exposed: the network sees and calls it alone, a local agent all of them', async () => {
  const w = await world();
  const session = await startOf(w);
  const served = await exposeOf(w, 'default/local/work');
  const network = { ask: (method, params) => ask(w, method, params) };
  const local = agent(w);

  assert.deepEqual(await listed(network), ['work']);
  assert.deepEqual(await toolsOf(network), ['list_targets', 'local_exec']);
  assert.match(await call(network, 'local_exec', cat('work')), /hello from work/);
  assert.equal(await call(network, 'local_exec', cat('notes')), 'unknown local target: "notes"; targets that are open: work');
  const rows = fs.readFileSync(w.auditLog, 'utf8').trim().split('\n').map((line) => JSON.parse(line));
  assert.deepEqual(rows.filter((row) => row.event === 'call' && row.target === 'notes').map((row) => [row.decision, row.short]), [['refused', 'not exposed']]);

  assert.deepEqual(await listed(local), ['web1', 'work', 'notes']);
  assert.ok((await toolsOf(local)).includes('ssh_exec'));
  assert.match(await call(local, 'local_exec', cat('notes')), /hello from notes/);

  await local.end();
  assert.equal(await stop(served), 0);
  assert.equal(await stop(session), 0);
});

test('two of three targets: start ends and begins again while expose stays, a running call ends with its session', async () => {
  const w = await world();
  const envLog = path.join(w.base, 'ssh-env.log');
  let session = await startOf(w);
  // The variables of expose alone: what its own ssh sees, and a credential that no call of the network may get.
  const served = await exposeOf(w, 'default/local/work,default/ssh/web1', {
    [SSH_ENV_LOG_KEY]: envLog, [REVIEW_VAR]: 'a-made-up-review-key', [OTHER_VAR]: 'another-made-up-key',
  });
  const network = { ask: (method, params) => ask(w, method, params) };
  const local = agent(w);
  const [both, all] = await Promise.all([listed(network), listed(local)]);
  assert.deepEqual(both, ['web1', 'work']);
  assert.deepEqual(all, ['web1', 'work', 'notes']);
  const seen = fs.readFileSync(envLog, 'utf8').trim().split('\n').map((line) => JSON.parse(line).env);
  assert.ok(seen.length > 0 && seen.every((env) => env[SSH_ENV_LOG_KEY] === envLog && !Object.hasOwn(env, REVIEW_VAR) && !Object.hasOwn(env, OTHER_VAR)));

  // The call runs a program in expose; the end of start ends it, long before its ten seconds.
  const from = Date.now();
  const slow = call(network, 'ssh_exec', { server: 'web1', command: 'slow' });
  await waitFor(() => fs.readFileSync(w.auditLog, 'utf8').includes('"call_start"'), 10000, 'the call to run');
  assert.equal(await stop(session), 0);
  assert.match(await slow, /^REFUSED \(ssh web1\): /);
  assert.ok(Date.now() - from < 9000, `the call ended after ${Date.now() - from} ms`);
  assert.match(await call(network, 'local_exec', cat('work')), /ksproxy start/);

  session = await startOf(w);
  assert.match(await call(network, 'local_exec', cat('work')), /hello from work/);
  assert.deepEqual(await listed(network), ['web1', 'work']);
  assert.equal(served.exitCode, null, 'expose stayed');

  await local.end();
  assert.equal(await stop(served), 0);
  assert.equal(await stop(session), 0);
});
