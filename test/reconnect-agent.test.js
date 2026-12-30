import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import http from 'node:http';
import { main } from '../src/cli/cli.js';
import { startListener } from '../src/server/listen.js';
import { callSocketPath } from '../src/inventory/paths.js';
import { processStartTime, writeSession } from '../src/server/session.js';
import { CONNECTING_WHY, callTool } from '../src/server/tools.js';
import { newToken } from '../src/server/token.js';
import {
  fakeProcess, fakeSsh, freePorts,
} from './start-helpers.js';
import { tempDir } from './temp.js';

const STATE_KEY = ['KSPROXY', 'STATE', 'DIR'].join('_');
const CONFIG_KEY = ['KSPROXY', 'CONFIG', 'DIR'].join('_');
const SSH_KEY = ['KSPROXY', 'SSH'].join('_');
const SSH_LOG_KEY = ['KSPROXY', 'FAKE', 'SSH', 'LOG'].join('_');

const WHY = 'this target is being connected again by the user; try again in a moment';
const closers = [];

// Closes a server and ends every connection it still holds, so that a call a broken rule let through cannot keep the
// test file waiting.
function closeWithConnections(server) {
  const sockets = new Set();
  server.on('connection', (socket) => {
    sockets.add(socket);
    socket.on('close', () => sockets.delete(socket));
  });
  closers.push(() => new Promise((resolve) => {
    server.close(resolve);
    for (const socket of sockets) socket.destroy();
  }));
}
after(async () => {
  for (const close of closers) await close();
});

// A state and config folder of their own, a live session of this process with these targets, the call socket of a start
// that counts the connections it gets, and a fake ssh whose runs are recorded.
async function world({ targets, selected }) {
  const base = fs.realpathSync(tempDir('ks-ragent-'));
  const env = {
    ...process.env,
    [STATE_KEY]: path.join(base, 'st'),
    [CONFIG_KEY]: path.join(base, 'cfg'),
    [SSH_KEY]: fakeSsh,
    [SSH_LOG_KEY]: path.join(base, 'ssh.log'),
  };
  delete env.KSPROXY_PROJECT;
  const dir = path.join(base, 'st', 'session');
  fs.mkdirSync(dir, { recursive: true });
  fs.mkdirSync(path.join(base, 'st', 's'), { recursive: true });
  fs.mkdirSync(path.join(base, 'st', 'logs'), { recursive: true });
  for (const target of targets) if (target.socket) fs.writeFileSync(target.socket, '');
  writeSession(dir, {
    version: 1,
    pid: process.pid,
    processStartedAt: processStartTime(process.pid),
    startedAt: '2026-12-05T00:00:00.000Z',
    callGo: true,
    targets,
    ...(selected === undefined ? {} : { selected }),
  });
  const seen = { connections: 0 };
  fs.mkdirSync(path.dirname(callSocketPath(env)), { recursive: true, mode: 0o700 });
  const server = net.createServer((socket) => {
    seen.connections += 1;
    socket.destroy();
  });
  await new Promise((resolve) => server.listen(callSocketPath(env), resolve));
  closeWithConnections(server);
  const audit = () => {
    const file = path.join(base, 'st', 'logs', 'audit.log');
    if (!fs.existsSync(file)) return [];
    return fs.readFileSync(file, 'utf8').trim().split('\n').filter(Boolean).map((line) => JSON.parse(line));
  };
  const sshRuns = () => (fs.existsSync(env[SSH_LOG_KEY]) ? fs.readFileSync(env[SSH_LOG_KEY], 'utf8') : '');
  return {
    base, env, dir, seen, audit, sshRuns,
  };
}

const ssh = (tmp, state = 'up') => ({
  kind: 'ssh', name: 'web1', description: 'web box', allow: ['uptime'], host: 'web1.example.com', socket: path.join(tmp, 'sock'), state,
});
const local = (folder, state = 'up') => ({
  kind: 'local', name: 'tools', description: 'tools', allow: ['ls'], cwd: folder, state,
});
const kube = (port, state = 'up') => ({
  kind: 'kubernetes', name: 'lab', description: 'lab', allow: ['get ...'], proxyPort: port, manifestRoots: [], tunnel: null, state,
});
const mcp = (state = 'up', extra = {}) => ({
  kind: 'mcp', name: 'cloudflare', description: 'dns', allow: ['get_zone'], state, ...extra,
});

async function listeningPort() {
  const server = net.createServer();
  await new Promise((resolve) => { server.listen(0, '127.0.0.1', resolve); });
  closeWithConnections(server);
  return server.address().port;
}

async function statusOf(env) {
  const proc = fakeProcess();
  const code = await main(['status'], env, { process: proc });
  return { code, lines: proc.stdout.text.split('\n').filter((line) => line.startsWith('  ') || line.startsWith('session')) };
}

const toolsFile = (env, tools) => fs.writeFileSync(path.join(path.join(env[STATE_KEY], 'session'), 'mcp-tools.json'), `${JSON.stringify({
  version: 1, pid: process.pid, processStartedAt: processStartTime(process.pid), tools,
})}\n`);

test('CONNECTING_WHY is the fixed text', { timeout: 20000 }, () => {
  assert.equal(CONNECTING_WHY, WHY);
});

test('an ssh call is refused while its target is connecting, and nothing is run or asked', { timeout: 20000 }, async () => {
  const folder = fs.realpathSync(tempDir('ks-ragent-local-'));
  const port = await listeningPort();
  const tmp = fs.realpathSync(tempDir('ks-ragent-t-'));
  const w = await world({
    targets: [
      ssh(tmp, 'connecting'),
      kube(port, 'connecting'),
      local(folder, 'connecting'),
      mcp('connecting'),
    ],
  });
  const review = () => { throw new Error('the reviewer must not be asked'); };
  const call = (name, args) => callTool(name, args, w.env, { review });
  const cases = [
    ['ssh_exec', { server: 'web1', command: 'df -h' }, 'ssh web1', 'ssh_exec'],
    ['kubectl', { cluster: 'lab', args: ['get', 'pods'] }, 'kube lab', 'kubectl'],
    ['local_exec', { target: 'tools', command: 'ls' }, 'local tools', 'local_exec'],
    ['mcp_call', { target: 'cloudflare', request: { tool: 'get_zone', arguments: {} } }, 'mcp cloudflare', 'mcp_call'],
  ];
  for (const [name, args, who, tool] of cases) {
    const answer = await call(name, args);
    assert.deepEqual(answer, { text: `REFUSED (${who}): ${WHY}`, isError: true }, name);
    const entry = w.audit().filter((e) => e.event === 'call' && e.tool === tool).pop();
    assert.equal(entry.decision, 'refused');
    assert.equal(entry.short, 'target reconnecting');
    assert.equal(entry.reason, WHY);
  }
  assert.equal(w.audit().some((e) => e.event === 'call_start'), false);
  assert.equal(w.sshRuns(), '');
  assert.equal(w.seen.connections, 0);
});

test('a tool TARGET__TOOL of mcp-tools.json is refused likewise, without a connection to the call socket', { timeout: 20000 }, async () => {
  const w = await world({ targets: [mcp('connecting')] });
  toolsFile(w.env, [{
    target: 'cloudflare',
    tool: 'get_zone',
    timeoutSeconds: 60,
    definition: { name: 'cloudflare__get_zone', description: 'a tool', inputSchema: { type: 'object', properties: {} } },
  }]);
  const answer = await callTool('cloudflare__get_zone', {}, w.env);
  assert.deepEqual(answer, { text: `REFUSED (mcp cloudflare): ${WHY}`, isError: true });
  assert.equal(w.audit().find((e) => e.event === 'call').short, 'target reconnecting');
  assert.equal(w.seen.connections, 0);
});

test('a record that is up is untouched: the call runs as it does today', { timeout: 20000 }, async () => {
  const tmp = fs.realpathSync(tempDir('ks-ragent-up-'));
  const w = await world({ targets: [ssh(tmp)] });
  const answer = await callTool('ssh_exec', { server: 'web1', command: 'uptime' }, w.env);
  assert.equal(answer.isError, false);
  assert.match(answer.text, /ran web1 uptime/);
  assert.notEqual(w.sshRuns(), '');
});

test('the listener of expose gives the same refusal', { timeout: 20000 }, async () => {
  const folder = fs.realpathSync(tempDir('ks-ragent-listen-'));
  const w = await world({ targets: [local(folder, 'connecting')] });
  const token = newToken(w.env);
  const listener = await startListener({
    addresses: [{ host: '127.0.0.1', port: 0, family: 4 }], tls: null, projects: new Map([[null, { env: w.env }]]), env: w.env, onEvent: () => {},
  });
  closers.push(() => listener.close());
  const port = Number(listener.bound[0].slice(listener.bound[0].lastIndexOf(':') + 1));
  const post = (message) => new Promise((resolve, reject) => {
    const req = http.request({
      host: '127.0.0.1',
      port,
      method: 'POST',
      path: '/mcp',
      agent: false,
      headers: { authorization: `Bearer ${token}`, 'content-type': 'application/json' },
    }, (res) => {
      let text = '';
      res.setEncoding('utf8');
      res.on('data', (chunk) => { text += chunk; });
      res.on('end', () => resolve(JSON.parse(text)));
    });
    req.on('error', reject);
    req.end(JSON.stringify(message));
  });
  const answer = await post({
    jsonrpc: '2.0', id: 3, method: 'tools/call', params: { name: 'local_exec', arguments: { target: 'tools', command: 'ls' } },
  });
  assert.equal(answer.result.isError, true);
  assert.equal(answer.result.content[0].text, `REFUSED (local tools): ${WHY}`);
});

test('list_targets and status show connecting, and status exits 1', { timeout: 20000 }, async () => {
  const folder = fs.realpathSync(tempDir('ks-ragent-list-'));
  const tmp = fs.realpathSync(tempDir('ks-ragent-list2-'));
  const w = await world({ targets: [ssh(tmp, 'connecting'), local(folder)] });
  const listed = JSON.parse((await callTool('list_targets', {}, w.env)).text).targets;
  assert.deepEqual(listed.map((t) => [t.name, t.state]), [['web1', 'connecting'], ['tools', 'up']]);
  // the kind is not asked for a connecting record: for ssh that would be a check of the connection
  assert.equal(w.sshRuns(), '');
  const { code, lines } = await statusOf(w.env);
  assert.equal(code, 1);
  assert.deepEqual(lines.slice(1), ['  connecting ssh   web1', '  up    loc   tools']);
});

test('a target of a kind whose state is asked from its own connection is shown connecting before the kind is asked', { timeout: 20000 }, async () => {
  const folder = fs.realpathSync(tempDir('ks-ragent-kind-'));
  const [closed] = await freePorts(1);
  const w = await world({ targets: [kube(closed, 'connecting'), local(folder)] });
  const listed = JSON.parse((await callTool('list_targets', {}, w.env)).text).targets;
  assert.deepEqual(listed.map((t) => [t.name, t.state]), [['lab', 'connecting'], ['tools', 'up']]);
});

test('a brokered record that says connecting is connecting also when no call service listens', { timeout: 20000 }, async () => {
  const folder = fs.realpathSync(tempDir('ks-ragent-nocall-'));
  const w = await world({ targets: [mcp('connecting'), mcp('up', { name: 'dns2' }), local(folder)] });
  // No call service: an up brokered record is down, and a connecting one stays connecting.
  fs.rmSync(callSocketPath(w.env));
  const listed = JSON.parse((await callTool('list_targets', {}, w.env)).text).targets;
  assert.deepEqual(listed.map((t) => [t.name, t.state]), [['cloudflare', 'connecting'], ['dns2', 'down'], ['tools', 'up']]);
  const { code, lines } = await statusOf(w.env);
  assert.equal(code, 1);
  assert.deepEqual(lines.slice(1), ['  connecting mcp   cloudflare', '  down  mcp   dns2', '  up    loc   tools']);
});

test('status lists a selected target that is not open, in the order of the selection', { timeout: 20000 }, async () => {
  const folder = fs.realpathSync(tempDir('ks-ragent-sel-'));
  const port = await listeningPort();
  const selected = [
    { kind: 'local', name: 'tools' }, { kind: 'mcp', name: 'cloudflare' }, { kind: 'kubernetes', name: 'lab' },
  ];
  const up = await world({ targets: [local(folder), kube(port)], selected });
  let shown = await statusOf(up.env);
  assert.equal(shown.code, 0);
  assert.deepEqual(shown.lines.slice(1), ['  up    loc   tools', '  skipped mcp   cloudflare', '  up    kube  lab']);
  const [closed] = await freePorts(1);
  const down = await world({ targets: [local(folder), kube(closed)], selected });
  shown = await statusOf(down.env);
  assert.equal(shown.code, 1);
  assert.deepEqual(shown.lines.slice(1), ['  up    loc   tools', '  skipped mcp   cloudflare', '  down  kube  lab']);
});

test('a selected target that has no record is skipped, also when it is being connected', { timeout: 20000 }, async () => {
  const folder = fs.realpathSync(tempDir('ks-ragent-skip-'));
  const w = await world({ targets: [local(folder)], selected: [{ kind: 'mcp', name: 'cloudflare' }, { kind: 'local', name: 'tools' }] });
  const { code, lines } = await statusOf(w.env);
  assert.equal(code, 0);
  assert.deepEqual(lines.slice(1), ['  skipped mcp   cloudflare', '  up    loc   tools']);
});

test('a repeated kind and name in selected prints one line, the first', { timeout: 20000 }, async () => {
  const folder = fs.realpathSync(tempDir('ks-ragent-dup-'));
  const w = await world({
    targets: [local(folder)],
    selected: [{ kind: 'local', name: 'tools' }, { kind: 'mcp', name: 'cloudflare' }, { kind: 'local', name: 'tools' }, { kind: 'mcp', name: 'cloudflare' }],
  });
  const { lines } = await statusOf(w.env);
  assert.deepEqual(lines.slice(1), ['  up    loc   tools', '  skipped mcp   cloudflare']);
});

test('two records of one kind and name: the first has the place of the selection, the other comes last', { timeout: 20000 }, async () => {
  const folder = fs.realpathSync(tempDir('ks-ragent-twice-'));
  // The two records differ in their state, so the lines tell which one has the place of the selection.
  const second = { ...local(folder, 'connecting'), description: 'again' };
  const w = await world({ targets: [local(folder), second], selected: [{ kind: 'local', name: 'tools' }] });
  const { lines } = await statusOf(w.env);
  assert.deepEqual(lines.slice(1), ['  up    loc   tools', '  connecting loc   tools']);
});

test('a long selection is read at once', { timeout: 20000 }, async () => {
  const folder = fs.realpathSync(tempDir('ks-ragent-long-'));
  const names = Array.from({ length: 300 }, (_, i) => `t${i}`);
  const w = await world({
    targets: names.map((name) => ({ ...local(folder), name })),
    selected: names.map((name) => ({ kind: 'local', name })),
  });
  const { code, lines } = await statusOf(w.env);
  assert.equal(code, 0);
  assert.deepEqual(lines.slice(1), names.map((name) => `  up    loc   ${name}`));
});

test('a record that selected does not name is listed after the ones that it names', { timeout: 20000 }, async () => {
  const folder = fs.realpathSync(tempDir('ks-ragent-extra-'));
  const w = await world({ targets: [local(folder)], selected: [{ kind: 'mcp', name: 'cloudflare' }] });
  const { lines } = await statusOf(w.env);
  assert.deepEqual(lines.slice(1), ['  skipped mcp   cloudflare', '  up    loc   tools']);
});

test('a session without a usable selected prints the lines of today', { timeout: 20000 }, async () => {
  const folder = fs.realpathSync(tempDir('ks-ragent-bad-'));
  const bad = [
    undefined,
    [{ kind: 'nope', name: 'x' }],
    'x',
    ['x'],
    [null],
    [{ kind: 'ssh', name: 'a b' }],
    [{ kind: 'ssh', name: 7 }],
    [{ kind: 'local', name: 'tools' }, { kind: 'ssh', name: 'A' }],
    { kind: 'local', name: 'tools' },
  ];
  for (const selected of bad) {
    const w = await world({ targets: [local(folder)], selected });
    const { code, lines } = await statusOf(w.env);
    assert.equal(code, 0, JSON.stringify(selected));
    assert.deepEqual(lines.slice(1), ['  up    loc   tools'], JSON.stringify(selected));
  }
});

test('list_targets of ksproxy mcp never shows a skipped target', { timeout: 20000 }, async () => {
  const folder = fs.realpathSync(tempDir('ks-ragent-skl-'));
  const w = await world({ targets: [local(folder)], selected: [{ kind: 'mcp', name: 'cloudflare' }, { kind: 'local', name: 'tools' }] });
  const listed = JSON.parse((await callTool('list_targets', {}, w.env)).text).targets;
  assert.deepEqual(listed.map((t) => t.name), ['tools']);
  assert.equal((await callTool('mcp_call', { target: 'cloudflare', request: { tool: 'get_zone' } }, w.env)).text, 'unknown MCP server: "cloudflare"; targets that are open: none');
});
