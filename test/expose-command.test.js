import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import https from 'node:https';
import net from 'node:net';
import path from 'node:path';
import { main } from '../src/cli/cli.js';
import { listenPath } from '../src/server/listen.js';
import { readListener } from '../src/server/listen-status.js';
import { FOLDER_HOLDS_PROTECTED as HOLDS } from '../src/kinds/local/folder.js';
import { PROJECT_KEY } from '../src/inventory/paths.js';
import {
  newToken, revokeToken, tokenPath, tokenState,
} from '../src/server/token.js';
import { KINDS } from '../src/kinds/index.js';
import { handleMessage } from '../src/server/mcp.js';
import { answerCall, callTool } from '../src/server/tools.js';
import { listenerLine } from '../src/web/lines.js';
import { selfSigned } from './fixtures/self-signed.js';
import {
  cleanupAll, fakeProcess, freePorts, listenerTotal, makeWorld, stillRuns, waitFor,
} from './start-helpers.js';

const CONFIG_KEY = ['KSPROXY', 'CONFIG', 'DIR'].join('_');
const STATE_KEY = ['KSPROXY', 'STATE', 'DIR'].join('_');
const SSH_PID_KEY = ['KSPROXY', 'FAKE', 'SSH', 'PID', 'LOG'].join('_');

const active = new Set();
const servers = [];
// A kind that runs inside start, for a call as start answers it.
const probeKind = {
  key: 'probekey', word: 'probe', label: 'prb', noun: 'probe', brokered: true,
  tool: { name: 'probe_exec', nameKey: 'probe', detailKey: 'command', schema: {} },
  decide: () => ({ allowed: true, rule: 'x' }),
};
after(async () => {
  for (const run of active) run.proc.emit('SIGINT');
  await Promise.allSettled([...active].map((run) => run.done));
  for (const server of servers) await new Promise((resolve) => { server.close(resolve); });
  cleanupAll();
});

function writeInventory(w, project, inventory) {
  const dir = path.join(w.env[CONFIG_KEY], 'projects');
  fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
  fs.writeFileSync(path.join(dir, `${project}.json`), JSON.stringify(inventory));
}

const sshTarget = (name) => ({
  name, host: `${name}.example.com`, description: 'a box', allow: ['uptime', 'slow', 'cat *'],
});

// The default inventory with ssh web1 and db1 and the local folder infra, and staging with ssh web1.
async function world({ extraEnv = {} } = {}) {
  const w = await makeWorld({
    ssh: [sshTarget('web1'), sshTarget('db1')], local: [{ allow: ['cat *'] }], extraEnv: { NO_COLOR: '1', ...extraEnv },
  });
  delete w.env[PROJECT_KEY];
  writeInventory(w, 'staging', { ssh: [sshTarget('web1')] });
  [w.port] = await freePorts(1);
  return w;
}

function ttyProcess(extra = {}) {
  const proc = fakeProcess(extra);
  proc.stdout.isTTY = true;
  proc.stdout.columns = 240;
  proc.exit = () => {};
  return proc;
}

function run(args, w, { proc = ttyProcess(), ...host } = {}) {
  proc.exit ??= () => {};
  const started = { proc, done: main(args, w.env, { limits: { followMs: 50 }, ...host, process: proc }) };
  active.add(started);
  started.done.then(() => active.delete(started), () => active.delete(started));
  return started;
}

const stop = (started, signal = 'SIGINT') => {
  started.proc.emit(signal);
  return started.done;
};

async function startOf(w, args = ['--all']) {
  const started = run(['start', ...args], w, { proc: fakeProcess() });
  await waitFor(() => started.proc.stdout.text.includes('Leave this running'), 20000, 'the session to be ready');
  return started;
}

async function exposeOf(w, words, options = {}) {
  const started = run(['expose', ...words, '--listen', `127.0.0.1:${w.port}`], w, options);
  await waitFor(() => {
    assert.equal(started.proc.stderr.text, '');
    return /^\[listen\] (?:token from .*\n.*|a new token was made; it is shown only now\nclaude)/m.test(started.proc.stdout.text);
  }, 20000, 'the listener lines');
  started.token = /Bearer (ksp_[A-Za-z0-9_-]{43})"/.exec(started.proc.stdout.text)?.[1];
  return started;
}

function send(port, {
  target = '/mcp', headers = {}, body, tls,
} = {}) {
  return new Promise((resolve, reject) => {
    const lib = tls === undefined ? http : https;
    const req = lib.request({
      host: '127.0.0.1', port, method: 'POST', path: target, headers, agent: false, ...tls,
    }, (res) => {
      let text = '';
      res.setEncoding('utf8');
      res.on('data', (chunk) => { text += chunk; });
      res.on('end', () => resolve({ status: res.statusCode, body: text }));
    });
    req.on('error', reject);
    req.end(body);
  });
}

const rpc = (port, token, message, { target = '/mcp', tls } = {}) => send(port, {
  target, tls, headers: { authorization: `Bearer ${token}`, 'content-type': 'application/json' }, body: JSON.stringify(message),
});

async function call(port, token, name, args, options) {
  const answer = await rpc(port, token, {
    jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: args },
  }, options);
  assert.equal(answer.status, 200, answer.body);
  return JSON.parse(answer.body).result.content[0].text;
}

const logOf = (w, project) => path.join(w.env[STATE_KEY], ...(project === null ? [] : ['p', project]), 'logs', 'audit.log');
const entriesOf = (w, project) => fs.readFileSync(logOf(w, project), 'utf8').trim().split('\n').map((line) => JSON.parse(line));
const entriesExist = (w, project) => fs.existsSync(logOf(w, project));
const exposure = (w, project) => entriesOf(w, project).filter((e) => e.event.startsWith('session_') && e.event.includes('expose'));

async function refusedRun(w, args, proc = ttyProcess()) {
  const code = await main(args, w.env, { process: proc });
  return { code, out: proc.stdout.text, err: proc.stderr.text };
}

test('expose: what it needs, and each word that cannot be read, before anything listens', async () => {
  const w = await world();
  const listen = ['--listen', '127.0.0.1:1'];
  const plain = async (args) => {
    const { code, out, err } = await refusedRun(w, ['expose', ...args]);
    assert.equal(out, '');
    return { code, line: err.split('\n')[0], usage: err.includes('Usage: ksproxy') };
  };
  assert.deepEqual(await plain([]), { code: 1, line: 'expose needs --listen HOST:PORT', usage: false });
  assert.deepEqual(await plain(listen), { code: 1, line: 'expose needs --all, a flag such as --ssh dev, or a list such as default/ssh/dev', usage: false });
  assert.deepEqual(await plain(['--all', 'staging', ...listen]), { code: 2, line: 'a list and --all cannot be given together', usage: true });
  assert.deepEqual(await plain(['staging/dns', ...listen]), { code: 2, line: 'staging/dns: unknown kind: "dns"', usage: true });
  assert.deepEqual(await plain(['--view', ...listen]), { code: 2, line: 'unknown option for expose: "--view"', usage: true });
  assert.deepEqual(await plain(['--all', '--listen']), { code: 2, line: '--listen needs HOST:PORT', usage: true });
  assert.deepEqual(await plain(['--all', '--listen=', '--new-token']), { code: 2, line: '--listen needs HOST:PORT', usage: true });
  assert.deepEqual(await plain(['--all', ...listen, '--tls-cert', 'c']), { code: 2, line: '--tls-cert and --tls-key go together', usage: true });
  assert.deepEqual(await plain(['--all', ...listen, '--tls-key=a', '--tls-key=b']), { code: 2, line: '--tls-key given twice', usage: true });
  assert.deepEqual(await plain(['nope', ...listen]), { code: 1, line: 'nope: project "nope" not found', usage: false });
  assert.deepEqual(await plain(['staging/local', ...listen]), { code: 1, line: 'staging/local: project "staging" has no local target', usage: false });
  assert.deepEqual(await plain(['--all', '--listen=web1:1']), {
    code: 1, line: '--listen: HOST must be an IP address, IPv6 in brackets; a name is not accepted', usage: false,
  });
  assert.equal((await plain(['staging/ssh/\u001b[31m', ...listen])).line, 'staging/ssh/\\u001b[31m: write PROJECT, PROJECT/KIND or PROJECT/KIND/NAME');
  assert.equal(fs.existsSync(listenPath(w.env)), false);
});

test('expose: an inventory that does not load, no inventory at all, nothing to serve, an old project named default', async () => {
  const w = await world();
  const listen = ['--listen', '127.0.0.1:1'];
  writeInventory(w, 'broken', { ssh: 5 });
  for (const words of [['--all-projects', '--all'], ['--project', 'broken', '--all'], ['--project', 'broken', '--ssh', 'web1'], ['broken']]) {
    const { code, err } = await refusedRun(w, ['expose', ...words, ...listen]);
    assert.equal(code, 1);
    assert.match(err, /^\[broken\] /);
  }
  fs.rmSync(path.join(w.env[CONFIG_KEY], 'projects'), { recursive: true });
  fs.writeFileSync(path.join(w.env[CONFIG_KEY], 'inventory.json'), '{}');
  assert.deepEqual(await refusedRun(w, ['expose', '--all-projects', '--all', ...listen]), { code: 1, out: '', err: 'no project has anything to open\n' });
  assert.deepEqual(await refusedRun(w, ['expose', '--all', ...listen]), { code: 1, out: '', err: 'default: project "default" has no target\n' });
  writeInventory(w, 'default', { ssh: [sshTarget('web1')] });
  for (const words of [['--all-projects', '--all'], ['--project', 'default', '--all'], ['--project=default', '--ssh', 'web1'], ['default/ssh']]) {
    const { code, err } = await refusedRun(w, ['expose', ...words, ...listen]);
    assert.equal(code, 2);
    assert.match(err, /an old project named "default" is still here/);
  }
  fs.chmodSync(path.join(w.env[CONFIG_KEY], 'projects'), 0o000);
  for (const words of [['--all'], ['--all-projects', '--all']]) {
    assert.match((await refusedRun(w, ['expose', ...words, ...listen])).err, /^could not read the folder ".*projects": /);
  }
  fs.chmodSync(path.join(w.env[CONFIG_KEY], 'projects'), 0o700);
  fs.rmSync(path.join(w.env[CONFIG_KEY], 'projects'), { recursive: true });
  const sample = path.join(w.env[CONFIG_KEY], 'inventory.json');
  const good = fs.readFileSync(sample);
  fs.writeFileSync(sample, 'no json');
  assert.match((await refusedRun(w, ['expose', 'default', ...listen])).err, /^\[default\] /);
  fs.writeFileSync(sample, good);
  fs.rmSync(path.join(w.env[CONFIG_KEY], 'inventory.json'));
  assert.deepEqual(await refusedRun(w, ['expose', '--all-projects', '--all', ...listen]), { code: 1, out: '', err: 'no inventory; run ksproxy init to write one\n' });
  assert.deepEqual(await refusedRun(w, ['expose', '--all', ...listen]), { code: 1, out: '', err: `inventory not found: "${sample}"; run ksproxy init to write one\n` });
});

test('a list: the lines of the preview, the counts, the log rows, calls through the running start, and Ctrl-C', async () => {
  const w = await world();
  const session = await startOf(w);
  const served = await exposeOf(w, ['default/local,default/ssh/db1', 'staging']);
  const lines = served.proc.stdout.text.split('\n');
  assert.deepEqual(lines.slice(0, 5), [
    `[listen] listening on 127.0.0.1:${w.port} (http)`,
    '[listen] default: 2 of 3 targets: local/infra, ssh/db1',
    '[listen] staging: all 1 target',
    '[listen] staging is not running: its calls are refused until you start it',
    '[listen] a new token was made; it is shown only now',
  ]);
  assert.equal(lines[5], `claude mcp add --transport http ksproxy-default http://127.0.0.1:${w.port}/mcp --header "Authorization: Bearer ${served.token}"`);
  assert.equal(lines[6], `claude mcp add --transport http ksproxy-staging http://127.0.0.1:${w.port}/p/staging/mcp --header "Authorization: Bearer ${served.token}"`);

  assert.deepEqual(readListener(w.env).counts, [
    { project: 'default', targets: '2 of 3 targets: local/infra, ssh/db1' }, { project: 'staging', targets: 'all 1 target' },
  ]);
  assert.deepEqual(exposure(w, null).map((e) => [e.event, e.message]), [['session_exposed', `2 of 3 targets on 127.0.0.1:${w.port}`]]);
  assert.deepEqual(exposure(w, 'staging').map((e) => [e.event, e.message]), [['session_exposed', `all 1 target on 127.0.0.1:${w.port}`]]);
  await waitFor(() => /--\s+session +EXPOSED +2 of 3 targets on 127/.test(session.proc.stdout.text), 5000, 'the row in the terminal of start');

  assert.match(await call(w.port, served.token, 'local_exec', { target: 'infra', command: 'cat a.txt' }), /hello a/);
  assert.match(await call(w.port, served.token, 'ssh_exec', { server: 'db1', command: 'uptime' }), /ran db1\.example\.com uptime|ran db1 uptime/);
  assert.match(await call(w.port, served.token, 'ssh_exec', { server: 'web1', command: 'uptime' }, { target: '/p/staging/mcp' }), /ksproxy start --project staging/);
  await waitFor(() => /^\[listen\] 127\.0\.0\.1 \S.* connected$/m.test(served.proc.stdout.text), 5000, 'the connected line');

  assert.equal(await stop(served), 0);
  assert.deepEqual(exposure(w, null).map((e) => [e.event, e.message]).slice(1), [['session_unexposed', `no longer exposed on 127.0.0.1:${w.port}`]]);
  assert.equal(exposure(w, 'staging').length, 2);
  await waitFor(() => /--\s+session +CLOSED +no longer exposed on 127/.test(session.proc.stdout.text), 5000, 'the end row in the terminal of start');
  assert.equal(fs.existsSync(listenPath(w.env)), false);
  assert.equal(listenerTotal(served.proc), 0);
  assert.equal(await stop(session), 0);
});

test('--all-projects --all: every project with a target; a project without one is not served, and a start that begins later is', async () => {
  const w = await world();
  writeInventory(w, 'empty', {});
  const served = await exposeOf(w, ['--all-projects', '--all']);
  assert.deepEqual(served.proc.stdout.text.split('\n').slice(1, 5), [
    '[listen] default: all 3 targets',
    '[listen] staging: all 1 target',
    '[listen] default is not running: its calls are refused until you start it',
    '[listen] staging is not running: its calls are refused until you start it',
  ]);
  assert.equal((await rpc(w.port, served.token, { jsonrpc: '2.0', id: 1, method: 'ping' }, { target: '/p/empty/mcp' })).status, 404);
  const cat = { target: 'infra', command: 'cat a.txt' };
  assert.match(await call(w.port, served.token, 'local_exec', cat), /no active session|ksproxy start/);
  const session = await startOf(w);
  assert.match(await call(w.port, served.token, 'local_exec', cat), /hello a/);
  assert.equal(await stop(session), 0);
  assert.match(await call(w.port, served.token, 'local_exec', cat), /ksproxy start/);
  assert.equal(await stop(served, 'SIGTERM'), 0);
});

test('a token that is there: its dates and the addresses; --new-token and a typed new-token; without a terminal no token', async () => {
  const w = await world();
  const piped = () => {
    const proc = fakeProcess();
    proc.exit = () => {};
    return proc;
  };
  assert.match((await refusedRun(w, ['expose', '--all', '--listen', `127.0.0.1:${w.port}`], piped())).err,
    /^a new token is shown only on a terminal; run this expose once with its output on a terminal\n$/);
  const first = await exposeOf(w, ['staging']);
  assert.equal(await stop(first), 0);

  const again = await exposeOf(w, ['staging'], { proc: piped() });
  assert.match(again.proc.stdout.text, /^\[listen\] token from \d{4}-\d\d-\d\d, expires \d{4}-\d\d-\d\d\n\[listen\] staging: http:\/\/127\.0\.0\.1:\d+\/p\/staging\/mcp\n/m);
  assert.equal(await stop(again, 'SIGHUP'), 0);

  const { PassThrough } = await import('node:stream');
  const stdin = new PassThrough();
  stdin.isTTY = true;
  const typed = await exposeOf(w, ['staging', '--new-token'], { proc: ttyProcess({ stdin }) });
  assert.notEqual(typed.token, first.token);
  stdin.write('new-token\n');
  await waitFor(() => typed.proc.stdout.text.split('a new token was made').length === 3, 5000, 'the second token');
  assert.equal(await stop(typed), 0);

  // The token is revoked between the check before it listens and the token lines: none is made without a terminal.
  let calls = 0;
  const now = () => {
    calls += 1;
    if (calls === 2) revokeToken(w.env);
    return new Date();
  };
  const proc = piped();
  assert.equal(await main(['expose', 'staging', '--listen', `127.0.0.1:${w.port}`], w.env, { process: proc, now }), 1);
  assert.equal(proc.stderr.text, '[listen] a new token is shown only on a terminal\n');
  assert.equal(fs.existsSync(listenPath(w.env)), false);
  assert.equal(listenerTotal(proc), 0);
});

test('a port that is taken, a second expose, and a log that cannot be written', async () => {
  const w = await world();
  const taken = net.createServer();
  servers.push(taken);
  await new Promise((resolve) => { taken.listen(w.port, '127.0.0.1', resolve); });
  const failed = await refusedRun(w, ['expose', 'staging', '--listen', `127.0.0.1:${w.port}`]);
  assert.equal(failed.code, 1);
  assert.match(failed.err, /^\[listen\] could not listen: .*EADDRINUSE/);

  [w.port] = await freePorts(1);
  fs.mkdirSync(logOf(w, 'staging'), { recursive: true });
  const proc = ttyProcess();
  const served = run(['expose', 'staging', '--listen', `127.0.0.1:${w.port}`], w, { proc });
  await waitFor(() => proc.stdout.text.includes('claude mcp add'), 10000, 'the listener lines');
  assert.match(proc.stderr.text, /^ksproxy: could not write audit log: /);
  const [other] = await freePorts(1);
  const second = await refusedRun(w, ['expose', 'staging', '--listen', `127.0.0.1:${other}`]);
  assert.equal(second.err, `another ksproxy expose is listening (pid ${process.pid})\n`);
  assert.equal(await stop(served), 0);
});

test('a closed output and a crash end it with 1, and the program of a call that runs does not stay', async () => {
  const w = await world();
  const pids = path.join(w.base, 'pids.log');
  // The stand-in ssh reads it from the environment of this process, which its programs inherit.
  process.env[SSH_PID_KEY] = pids;
  w.env[SSH_PID_KEY] = pids;
  const session = await startOf(w);
  const ends = [
    ['error', (proc) => proc.stdout.emit('error', new Error('gone')), ''],
    ['crash', (proc) => proc.emit('uncaughtException', new Error('boom')), '[listen] error: boom\n'],
    ['rejection', (proc) => proc.emit('unhandledRejection', 'nope'), '[listen] error: nope\n'],
  ];
  for (const [, end, said] of ends) {
    const served = await exposeOf(w, ['default/ssh']);
    end(served.proc);
    assert.equal(await served.done, 1);
    assert.equal(served.proc.stderr.text, said);
    assert.equal(listenerTotal(served.proc), 0);
    assert.equal(fs.existsSync(listenPath(w.env)), false);
    [w.port] = await freePorts(1);
  }
  const broken = await exposeOf(w, ['default/ssh', '--new-token']);
  broken.proc.stdout.write = () => { throw new Error('closed'); };
  await rpc(w.port, broken.token, { jsonrpc: '2.0', id: 1, method: 'ping' });
  await rpc(w.port, broken.token, {
    jsonrpc: '2.0', id: 2, method: 'tools/call', params: { name: 'ssh_exec', arguments: { server: 'web1', command: 'uptime' } },
  }).catch(() => {});
  assert.equal(await broken.done, 1);

  [w.port] = await freePorts(1);
  const served = await exposeOf(w, ['default/ssh', '--new-token']);
  fs.rmSync(pids, { force: true });
  const slow = call(w.port, served.token, 'ssh_exec', { server: 'web1', command: 'slow' }).catch(() => 'cut');
  await waitFor(() => fs.existsSync(pids) && fs.readFileSync(pids, 'utf8').trim() !== '', 10000, 'the program of the call');
  const pid = Number(fs.readFileSync(pids, 'utf8').trim().split('\n')[0].split(' ')[0]);
  assert.equal(await stop(served), 0);
  await waitFor(() => !stillRuns(pid), 5000, 'the program to end');
  await slow;
  delete process.env[SSH_PID_KEY];
  assert.equal(await stop(session), 0);
});

test('TLS: https, and the key file of expose refused to every local target while it runs, a local agent too', async () => {
  const w = await world();
  const pair = selfSigned('localhost');
  const crt = path.join(w.base, 'server.crt');
  const key = path.join(w.proj, 'server.txt');
  fs.writeFileSync(crt, pair.cert);
  fs.writeFileSync(key, pair.key);
  const session = await startOf(w);
  const cat = { target: 'infra', command: 'cat a.txt' };
  const local = async () => (await callTool('local_exec', cat, w.env)).text;
  assert.match(await local(), /hello a/);
  const served = await exposeOf(w, ['default/local', '--tls-cert', crt, '--tls-key', key]);
  assert.match(served.proc.stdout.text, /^\[listen\] listening on 127\.0\.0\.1:\d+ \(https\)$/m);
  const tls = { ca: pair.cert, servername: 'localhost', checkServerIdentity: () => undefined };
  const refused = `REFUSED (local infra): ${HOLDS}`;
  assert.equal(await call(w.port, served.token, 'local_exec', cat, { tls }), refused);
  assert.equal(await local(), refused);
  assert.deepEqual(entriesOf(w, null).filter((e) => e.event === 'call').slice(-2).map((e) => [e.decision, e.short, e.from !== undefined]), [
    ['refused', 'folder refused', true], ['refused', 'folder refused', false],
  ]);
  // listen.json names the file; status, the web page and the answers do not.
  assert.equal(JSON.parse(fs.readFileSync(listenPath(w.env), 'utf8')).keyFile, key);
  const status = ttyProcess();
  await main(['status'], w.env, { process: status });
  assert.doesNotMatch(status.stdout.text, /server\.txt/);
  assert.doesNotMatch(JSON.stringify(listenerLine({ record: readListener(w.env), token: tokenState(w.env) })), /server\.txt/);
  assert.equal(await stop(served), 0);
  assert.match(await local(), /hello a/);

  // A key outside the folder of the target changes nothing for its calls.
  fs.renameSync(key, path.join(w.base, 'server.txt'));
  [w.port] = await freePorts(1);
  const outside = await exposeOf(w, ['default/local', '--tls-cert', crt, '--tls-key', path.join(w.base, 'server.txt')]);
  assert.match(await call(w.port, served.token, 'local_exec', cat, { tls }), /hello a/);
  assert.match(await local(), /hello a/);
  assert.equal(await stop(outside), 0);
  assert.equal(await stop(session), 0);
});

test('a brokered call inside start keeps the key file of a listener that runs, and no longer once it is gone', async () => {
  const w = await world();
  const key = path.join(w.base, 'key.pem');
  const file = listenPath(w.env);
  fs.mkdirSync(path.dirname(file), { recursive: true, mode: 0o700 });
  const record = {
    version: 1, pid: process.pid, addresses: ['127.0.0.1:1'], tls: true, keyFile: key, clients: [],
  };
  const seen = [];
  const calls = new Map([['probekey:p1', { target: { name: 'p1', protected: ['/x'] }, secrets: {} }]]);
  KINDS.push({
    ...probeKind, perform: async (target) => { seen.push(target.protected); return { exitCode: 0, stdout: '', stderr: '' }; },
  });
  const request = {
    kind: 'probekey', name: 'p1', input: 'x', timeoutSeconds: 5,
  };
  const call1 = () => answerCall(request, {
    calls, session: { targets: [] }, env: w.env, signal: new AbortController().signal, review: async () => null, stderr: process.stderr,
  });
  try {
    fs.writeFileSync(file, JSON.stringify(record));
    assert.equal((await call1()).isError, false);
    fs.writeFileSync(file, JSON.stringify({ ...record, pid: 2 ** 30 }));
    assert.equal((await call1()).isError, false);
    assert.deepEqual(seen, [['/x', key], ['/x']]);
  } finally {
    KINDS.pop();
  }
});

test('--all-projects --all: tools/list is that of ksproxy mcp, whatever the inventory file says by now', async () => {
  const w = await world();
  const session = await startOf(w);
  const served = await exposeOf(w, ['--all-projects', '--all']);
  const tools = async () => JSON.parse((await rpc(w.port, served.token, { jsonrpc: '2.0', id: 1, method: 'tools/list' })).body)
    .result.tools.map((tool) => tool.name);
  const all = await tools();
  assert.ok(all.includes('ssh_exec') && all.includes('local_exec'));
  const file = path.join(w.env[CONFIG_KEY], 'inventory.json');
  // The session still has its ssh targets when they are taken out of the file.
  fs.writeFileSync(file, JSON.stringify({ ...JSON.parse(fs.readFileSync(file, 'utf8')), ssh: [] }));
  assert.deepEqual(await tools(), all);
  // A file that cannot be read: every tool is listed, as for a local agent.
  fs.writeFileSync(file, 'no json');
  const unreadable = await tools();
  const local = await handleMessage({ jsonrpc: '2.0', id: 1, method: 'tools/list' }, w.env);
  assert.deepEqual(unreadable, local.result.tools.map((tool) => tool.name));
  assert.equal(await stop(served), 0);
  assert.equal(await stop(session), 0);
});

test('each check before it listens: the first failure is printed, exit 1, and the running token stays as it is', async () => {
  const w = await world();
  const at = `127.0.0.1:${w.port}`;
  newToken(w.env);
  const tokenText = fs.readFileSync(tokenPath(w.env), 'utf8');
  const cert = path.join(w.base, 'cert.pem');
  fs.writeFileSync(cert, 'not checked here');
  const check = async (args, message, proc) => {
    const { code, out, err } = await refusedRun(w, ['expose', '--all', ...args], proc);
    assert.equal(code, 1, args.join(' '));
    if (message instanceof RegExp) assert.match(err, message);
    else assert.equal(err, `${message}\n`);
    assert.equal(out, '');
  };
  const listen = ['--listen', at];
  await check([...listen, '--listen', '192.0.2.10:7443'], '--listen: "192.0.2.10" is not a loopback or private address of this machine');
  await check([...listen, '--tls-cert', `${cert}x`, '--tls-key', cert], `--tls-cert: could not read "${cert}x"`);
  await check([...listen, '--tls-cert', cert, '--tls-key', `${cert}y`], `--tls-key: could not read "${cert}y"`);
  await check([...listen, '--tls-cert', cert, '--tls-key', cert], /^--tls-cert and --tls-key cannot be used together: .*\n$/);
  // Another live listener: refused also with --new-token, so its token stays as it is.
  fs.writeFileSync(listenPath(w.env), JSON.stringify({ version: 1, pid: process.ppid }));
  for (const extra of [[], ['--new-token']]) {
    await check([...listen, ...extra], `another ksproxy expose is listening (pid ${process.ppid})`);
  }
  fs.rmSync(listenPath(w.env));
  assert.equal(fs.readFileSync(tokenPath(w.env), 'utf8'), tokenText);
  fs.writeFileSync(tokenPath(w.env), 'not a token file');
  await check(listen, `could not read "${tokenPath(w.env)}"; run expose with --new-token to replace it`);
  const piped = () => Object.assign(fakeProcess(), { exit: () => {} });
  await check([...listen, '--new-token'], 'a new token is shown only on a terminal; run this expose once with its output on a terminal', piped());
  // An unreadable token is replaced with --new-token.
  const served = await exposeOf(w, ['staging', '--new-token']);
  assert.ok(served.token);
  assert.equal(await stop(served), 0);
});

test('a token that cannot be made once it listens: the listener is closed again, exit 1', async () => {
  const w = await world();
  // A folder where token.json goes: listen.json can still be claimed, so the listener starts.
  fs.mkdirSync(tokenPath(w.env), { recursive: true });
  const proc = ttyProcess();
  assert.equal(await main(['expose', 'staging', '--listen', `127.0.0.1:${w.port}`, '--new-token'], w.env, { process: proc }), 1);
  assert.match(proc.stdout.text, /^\[listen\] listening on /);
  assert.match(proc.stderr.text, /^\[listen\] could not listen: /);
  assert.equal(fs.existsSync(listenPath(w.env)), false);
  assert.equal(listenerTotal(proc), 0);
  assert.equal(entriesExist(w, 'staging'), false, 'no row says that anything was exposed');
});

test('the expiry warning: at the start and on each tick of host.limits.warnMs', async () => {
  const w = await world();
  const day = 24 * 60 * 60 * 1000;
  newToken(w.env, new Date(Date.now() - 350 * day));
  const served = await exposeOf(w, ['staging'], { limits: { warnMs: 20 } });
  const warning = /^\[listen\] the token expires on \d{4}-\d\d-\d\d; type new-token to replace the token$/gm;
  await waitFor(() => (served.proc.stdout.text.match(warning) ?? []).length >= 3, 5000, 'three warnings');
  assert.equal(await stop(served), 0);
});

const LISTEN_AT = ['--listen', '127.0.0.1:1'];
// The exit code and the first line of a refused expose, and whether the usage followed.
async function refusal(w, args) {
  const { code, out, err } = await refusedRun(w, ['expose', ...args, ...LISTEN_AT]);
  assert.equal(out, '');
  return [code, err.split('\n')[0], err.includes('Usage: ksproxy')];
}

test('expose: the flags of start that are not enough, or that do not go together', async () => {
  const w = await world();
  const needs = [1, 'expose needs --all, a flag such as --ssh dev, or a list such as default/ssh/dev', false];
  assert.deepEqual(await refusal(w, ['--project', 'staging']), needs);
  assert.deepEqual(await refusal(w, ['--project=default,staging']), needs);
  assert.deepEqual(await refusal(w, ['--all-projects']), needs);
  const beside = [
    [['staging', '--all'], '--all'], [['--all-projects', '--all', 'staging'], '--all-projects'], [['staging', '--all-projects'], '--all-projects'],
    [['--project', 'staging', 'default'], '--project'], [['--project=staging', 'default', '--all'], '--project'],
    [['--ssh', 'web1', 'staging'], '--ssh'], [['staging', '--local=infra', '--all'], '--local'], [['staging', '--ssh=', '--all'], '--ssh'],
  ];
  for (const [args, flag] of beside) assert.deepEqual(await refusal(w, args), [2, `a list and ${flag} cannot be given together`, true], args.join(' '));
  const one = (flag) => [2, `--${flag} names targets of one project; use it with a single --project`, true];
  assert.deepEqual(await refusal(w, ['--project', 'default,staging', '--ssh', 'web1']), one('ssh'));
  assert.deepEqual(await refusal(w, ['--all-projects', '--ssh', 'web1', '--all']), one('ssh'));
  assert.deepEqual(await refusal(w, ['--local', 'infra', '--all-projects']), one('local'));
  const usage = [
    [['--project', 'staging', '--all-projects'], '--all-projects and --project cannot be given together'],
    [['--all-projects', '--all-projects'], '--all-projects given twice'],
    [['--project', 'staging', '--project=staging'], '--project given twice'],
    [['--project', 'staging,staging', '--all'], '--project names "staging" twice'],
    [['--project', 'Shop', '--all'], '--project: a project name must be 1 to 24 characters: lower-case letters, digits, "-" and "_", starting with a letter or a digit'],
    [['--all', '--project='], '--project needs a project name'],
  ];
  for (const [args, line] of usage) assert.deepEqual(await refusal(w, args), [2, line, true], args.join(' '));
  const last = await refusedRun(w, ['expose', ...LISTEN_AT, '--ssh']);
  assert.deepEqual([last.code, last.err.split('\n')[0]], [2, '--ssh needs a comma-separated list of names']);
  for (const flag of ['--portforward', '--extra-ca-file', '-i', '--view', '-v', '--log-format', '--interactive', '--verbose', '--sqlite', '--mcp']) {
    assert.deepEqual(await refusal(w, ['--all', flag]), [2, `unknown option for expose: "${flag}"`, true], flag);
  }
  assert.equal(fs.existsSync(listenPath(w.env)), false);
});

test('expose: a target or a project that does not exist is said as start says it', async () => {
  const w = await world();
  const said = async (args) => {
    const { code, out, err } = await refusedRun(w, args);
    assert.equal(out, '', args.join(' '));
    return [code, err];
  };
  const both = async (args) => {
    const started = await said(['start', ...args]);
    assert.deepEqual(await said(['expose', ...args, ...LISTEN_AT]), started, args.join(' '));
    return started;
  };
  assert.deepEqual(await both(['--ssh', 'nope']), [1, 'unknown ssh target "nope"; known ssh targets: web1, db1\n']);
  assert.deepEqual(await both(['--local', 'infra', '--ssh', 'web1,nope']), [1, 'unknown ssh target "nope"; known ssh targets: web1, db1\n']);
  assert.deepEqual(await both(['--project', 'staging', '--local', 'infra']), [1, 'unknown local target "infra"; known local targets: none\n']);
  assert.deepEqual(await both(['--ssh=']), [1, 'nothing chosen\n']);
  const missing = path.join(w.env[CONFIG_KEY], 'projects', 'nope.json');
  const gone = [1, `inventory not found: "${missing}"; run ksproxy init --project nope to write one\n`];
  assert.deepEqual(await both(['--project', 'nope', '--all']), gone);
  assert.deepEqual(await both(['--project', 'nope', '--ssh', 'web1']), gone);
  assert.deepEqual(await both(['--project', 'staging,nope', '--all']), gone);
  writeInventory(w, 'empty', {});
  assert.deepEqual(await said(['expose', '--project', 'empty', '--all', ...LISTEN_AT]), [1, 'empty: project "empty" has no target\n']);
  assert.equal(fs.existsSync(listenPath(w.env)), false);
});

// The lines of the counts, and what a caller of the network gets of the target that each project has and that may be hidden.
test('expose with the flags of start: what each line serves, and nothing of the rest', async () => {
  const w = await world();
  writeInventory(w, 'other', { ssh: [sshTarget('web1')] });
  const session = await startOf(w);
  const PATHS = ['/mcp', '/p/staging/mcp', '/p/other/mcp'];
  const ping = { jsonrpc: '2.0', id: 1, method: 'ping' };
  const ways = [
    [['--all'], ['default: all 3 targets'], [200, 404, 404]],
    [['--all-projects', '--all'], ['default: all 3 targets', 'other: all 1 target', 'staging: all 1 target'], [200, 200, 200]],
    [['--project', 'default,staging', '--all'], ['default: all 3 targets', 'staging: all 1 target'], [200, 200, 404]],
    [['--ssh', 'db1', '--local', 'infra'], ['default: 2 of 3 targets: local/infra, ssh/db1'], [200, 404, 404]],
    [['--ssh=db1, web1', '--ssh', 'db1'], ['default: 2 of 3 targets: ssh/db1, ssh/web1'], [200, 404, 404]],
    [['--project', 'staging', '--ssh', 'web1'], ['staging: all 1 target'], [404, 200, 404]],
    [['--ssh', 'db1', '--all'], ['default: all 3 targets'], [200, 404, 404]],
    [['--project', 'default', '--ssh', 'db1'], ['default: 1 of 3 targets: ssh/db1'], [200, 404, 404]],
  ];
  for (const [args, counts, statuses] of ways) {
    const served = await exposeOf(w, [...args, '--new-token']);
    const lines = served.proc.stdout.text.split('\n').filter((line) => / targets?\b/.test(line));
    assert.deepEqual(lines, counts.map((count) => `[listen] ${count}`), args.join(' '));
    const got = [];
    for (const target of PATHS) got.push((await rpc(w.port, served.token, ping, { target })).status);
    assert.deepEqual(got, statuses, args.join(' '));
    assert.equal(await stop(served), 0);
    [w.port] = await freePorts(1);
  }
  const served = await exposeOf(w, ['--ssh', 'db1', '--new-token']);
  assert.match(await call(w.port, served.token, 'ssh_exec', { server: 'db1', command: 'uptime' }), /ran db1/);
  // A target that is not exposed is answered as one that does not exist.
  const hidden = await call(w.port, served.token, 'ssh_exec', { server: 'web1', command: 'uptime' });
  const unknown = await call(w.port, served.token, 'ssh_exec', { server: 'nope', command: 'uptime' });
  assert.equal(hidden, unknown.replaceAll('nope', 'web1'));
  assert.doesNotMatch(unknown, /web1/);
  assert.equal(await stop(served), 0);
  assert.equal(await stop(session), 0);
});

// An old project named default changes nothing for a line that does not say default: it means inventory.json, as for start.
test('expose --all and a kind flag without --project serve inventory.json beside an old project named default', async () => {
  const w = await world();
  writeInventory(w, 'default', { ssh: [sshTarget('old1')] });
  const ways = [[['--all'], 'all 3 targets'], [['--ssh', 'db1'], '1 of 3 targets: ssh/db1']];
  for (const [args, count] of ways) {
    const served = await exposeOf(w, [...args, '--new-token']);
    assert.match(served.proc.stdout.text, new RegExp(`^\\[listen\\] default: ${count}$`, 'm'));
    assert.equal(await stop(served), 0);
    [w.port] = await freePorts(1);
  }
});

// A project with only ports of the owner has no target: start opens it with the others, and the line that names it must serve.
test('expose --project a,b --all leaves out the projects without a target, and says so only when none is left', async () => {
  const w = await world();
  const ports = { portforwards: { ssh: [{ name: 'db', host: 'bastion1.example.com', to: '192.0.2.20:5432', localPort: 15432 }], kubernetes: [] } };
  writeInventory(w, 'ports', ports);
  writeInventory(w, 'empty', {});
  const refused = await refusedRun(w, ['expose', '--project', 'ports,empty', '--all', ...LISTEN_AT]);
  assert.deepEqual([refused.code, refused.err], [1, 'ports: project "ports" has no target\n']);
  const served = await exposeOf(w, ['--project', 'default,ports,empty,staging', '--all', '--new-token']);
  assert.deepEqual(served.proc.stdout.text.split('\n').filter((line) => / targets?\b|ports|empty/.test(line)), [
    '[listen] default: all 3 targets', '[listen] staging: all 1 target',
  ]);
  assert.equal(served.proc.stderr.text, '');
  assert.equal(entriesExist(w, 'ports'), false);
  assert.equal((await rpc(w.port, served.token, { jsonrpc: '2.0', id: 1, method: 'ping' }, { target: '/p/ports/mcp' })).status, 404);
  assert.equal(await stop(served), 0);
});
