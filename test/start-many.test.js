import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import https from 'node:https';
import net from 'node:net';
import path from 'node:path';
import { PassThrough } from 'node:stream';
import { spawn, spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import vault from './fixtures/kind-brokered.js';
import { selfSigned } from './fixtures/self-signed.js';
import { importOf, inBash } from './substitution.js';
import { KINDS } from '../src/kinds/index.js';
import { CAN_CHANGE } from '../src/inventory-access.js';
import { validateInventory } from '../src/inventory.js';
import { main, takeProject } from '../src/cli.js';
import { listenPath } from '../src/listen.js';
import {
  PROJECT_KEY, PROJECT_RULE, listenDir, withProject,
} from '../src/paths.js';
import { writeSession } from '../src/session.js';
import {
  LineStream, servedEnvs, startMany, wrapProcess,
} from '../src/start-many.js';
import { projectUrl } from '../src/listener-lines.js';
import {
  newToken, revokeToken, tokenPath, tokenState,
} from '../src/token.js';
import { callTool } from '../src/tools.js';
import { FOLDER_HOLDS_PROTECTED as HOLDS } from '../src/kinds/local/folder.js';
import {
  alive, cleanupAll, escaped, fakeProcess, freePorts, listenerTotal, makeStream, makeWorld, waitFor,
} from './start-helpers.js';
import { NO_LATE_OPENING, openingsOf, rowRe } from './start-rows.js';

KINDS.push(vault);

const BIN = fileURLToPath(new URL('../bin/ksproxy.js', import.meta.url));
// The line of a start that opened more than one project.
// The line of a start that the user can change the inventory of: one for the whole start, on stderr, with no prefix.
const WARN_LINE = `WARN ${CAN_CHANGE}`;
const ADD_EVERY = 'Connect your agent (once): ksproxy mcp-template claude --all-projects';
const STATE_KEY = ['KSPROXY', 'STATE', 'DIR'].join('_');
const CONFIG_KEY = ['KSPROXY', 'CONFIG', 'DIR'].join('_');
const HEALTH_KEY = ['KSPROXY', 'HEALTH', 'MS'].join('_');
const VAULT_VAR = 'VAULT_SHOP_TOKEN';
const VAULT_VALUE = 'Qshop-S3CR3T-many-test-value';
const REVIEW_VAR = 'OPS_REVIEW_KEY';
const DAY_MS = 24 * 60 * 60 * 1000;
const INIT = {
  jsonrpc: '2.0', id: 1, method: 'initialize', params: { protocolVersion: '2025-06-18', clientInfo: { name: 'test-agent', version: '1.0' } },
};
const PING = { jsonrpc: '2.0', id: 1, method: 'ping' };

const active = new Set();
const children = new Set();
const servers = [];
after(async () => {
  for (const run of active) run.proc.emit('SIGINT');
  await Promise.allSettled([...active].map((run) => run.done));
  for (const child of children) child.kill('SIGKILL');
  for (const server of servers) await new Promise((resolve) => { server.close(resolve); });
  cleanupAll();
});

function writeInventory(w, project, inventory) {
  const dir = path.join(w.env[CONFIG_KEY], 'projects');
  fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
  fs.writeFileSync(path.join(dir, `${project}.json`), JSON.stringify(inventory));
}

// An ssh server and a local folder in shop and ops, named alike, and a vault target in shop only.
function inventoryOf(w, who, withVault) {
  const cwd = path.join(w.base, `proj-${who}`);
  fs.mkdirSync(cwd, { recursive: true });
  fs.writeFileSync(path.join(cwd, 'who.txt'), `${who} files\n`);
  return {
    ssh: [{
      name: 'web1', host: `web1.${who}.example`, description: `${who} web box`, allow: ['uptime', 'cat *'],
    }],
    local: [{
      name: 'infra', cwd, description: `${who} repo`, allow: ['cat *'],
    }],
    ...(who === 'shop' && withVault ? {
      vault: [{
        name: 'v1', tokenEnv: VAULT_VAR, description: 'shop vault', allow: ['read *'],
      }],
    } : {}),
  };
}

// The world of the projects tests: the default inventory of makeWorld, and shop and ops, in one config folder.
async function world({ withVault = true } = {}) {
  // NO_COLOR: a stdout that is a terminal prints the lines of the sessions as they are printed elsewhere.
  const w = await makeWorld({ extraEnv: { [HEALTH_KEY]: '60000', [VAULT_VAR]: VAULT_VALUE, NO_COLOR: '1' } });
  delete w.env[PROJECT_KEY];
  w.root = w.env[STATE_KEY];
  for (const who of ['shop', 'ops']) writeInventory(w, who, inventoryOf(w, who, withVault));
  return w;
}

// A stand-in process whose stdout is a terminal: a new token is shown only there.
function ttyProcess(extra = {}) {
  const proc = fakeProcess(extra);
  proc.stdout.isTTY = true;
  proc.stdout.columns = 240;
  return proc;
}

const stateOf = (w, project) => (project === null ? w.root : path.join(w.root, 'p', project));
const sessionFileOf = (w, project) => path.join(stateOf(w, project), 'session', 'session.json');

// ksproxy start with the words given, in this process, through main.
function startRun(args, w, host = {}) {
  const proc = host.process ?? fakeProcess();
  const run = {
    proc,
    done: main(['start', ...args], w.env, { limits: { followMs: 50 }, ...host, process: proc }),
  };
  active.add(run);
  run.done.then(() => active.delete(run), () => active.delete(run));
  return run;
}

const tag = (name) => (name === '' ? '' : `[${name}] `);

async function allReady(run, names) {
  await waitFor(() => names.every((name) => run.proc.stdout.text.includes(`${tag(name)}Leave this running`)), 20000, 'every session to be ready');
}

async function listening(run) {
  await waitFor(() => {
    // says at once why, where a listener that was refused would only time out
    assert.doesNotMatch(run.proc.stderr.text, /^\[listen\] cannot listen/m);
    return /^\[listen\] (?:token from|a new token)/m.test(run.proc.stdout.text);
  }, 20000, 'the listener lines');
  await waitFor(() => !run.proc.stdout.text.endsWith('[listen] a new token was made; it is shown only now\n'), 5000, 'the client lines');
}

const linesOf = (text) => text.split('\n').filter((line) => line !== '');
// A log line of a session: the time, then two spaces, as the default format writes it. It has no prefix: it names its
// project in its name column.
// On a terminal the row starts with its id column, 8 wide: the id of a call, else blank.
const LOG_LINE = /^(?:(?:[0-9a-f]{8}| {8}) {2})?\d\d:\d\d:\d\d {2}\S/;
const logLines = (text) => linesOf(text).filter((line) => LOG_LINE.test(line));
// A log line of the default format with several projects: the kind, the name column, its status, then the rest.
const logLine = (kind, name, status, rest = '') => new RegExp(`^(?:(?:[0-9a-f]{8}| {8})  )?\\d\\d:\\d\\d:\\d\\d  ${escaped(kind.padEnd(4))}  ${escaped(name)} +${status}${rest}$`, 'm');
// The lines startMany prints itself: those of no session, neither with the prefix of a project nor a log line.
// The opening part of start is one table on stderr, with no time and no prefix: a line of it is its header, a row
// (kind, status, name) or its summary.
const TABLE_LINE = /^(?:KIND {2}STATUS |\d+ targets?: |\w+ +(?:OPENING|UP|SKIPPED|WARN|REVIEW) +\S)/;
const ownLines = (text) => linesOf(text).filter((line) => !/^\[(?:default|shop|ops)\] /.test(line) && !LOG_LINE.test(line) && !TABLE_LINE.test(line));
// The audit log of a project: it keeps the connection of each target, which the screen does not show.
const auditOf = (w, project) => path.join(stateOf(w, project), 'logs', 'audit.log');
const tokensIn = (text) => [...text.matchAll(/Bearer (ksp_[A-Za-z0-9_-]{43})"/g)].map((m) => m[1]);
const count = (text, part) => text.split(part).length - 1;

// One HTTP request with no connection reuse: the status and the body as text.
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

function rpc(port, token, message, { target = '/mcp', tls } = {}) {
  return send(port, {
    target, headers: { authorization: `Bearer ${token}`, 'content-type': 'application/json' }, body: JSON.stringify(message), tls,
  });
}

async function callText(port, token, project, name, args, tls) {
  const answer = await rpc(port, token, {
    jsonrpc: '2.0', id: 7, method: 'tools/call', params: { name, arguments: args },
  }, { target: `/p/${project}/mcp`, tls });
  assert.equal(answer.status, 200, answer.body);
  return JSON.parse(answer.body).result.content[0].text;
}

async function portFree(port) {
  const server = net.createServer();
  await new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(port, '127.0.0.1', resolve);
  });
  await new Promise((resolve) => { server.close(resolve); });
}

test('LineStream: whole lines with the prefix, a partial line waits, flush ends it, the columns of the real stream, errors passed on', () => {
  const real = makeStream();
  const stream = new LineStream(real, '[shop] ');
  assert.equal(stream.write('one\ntw'), true);
  assert.equal(real.text, '[shop] one\n');
  stream.write('o');
  assert.equal(real.text, '[shop] one\n');
  stream.write('\nthree\n\n');
  assert.equal(real.text, '[shop] one\n[shop] two\n[shop] three\n[shop] \n');
  stream.flush();
  assert.equal(real.text, '[shop] one\n[shop] two\n[shop] three\n[shop] \n', 'nothing waits');
  stream.write('last');
  stream.flush();
  assert.equal(real.text.endsWith('[shop] last\n'), true);

  // A log line goes to the real stream whole, in one write, without the prefix; a piece that waits keeps waiting.
  const writes = [];
  real.onWrite = (text) => writes.push(text);
  stream.write('half');
  assert.equal(stream.writeWhole('19:00:59  ssh   shop/web1   UP\n'), true);
  assert.deepEqual(writes, ['19:00:59  ssh   shop/web1   UP\n']);
  stream.write(' and the rest\n');
  assert.deepEqual(writes, ['19:00:59  ssh   shop/web1   UP\n', '[shop] half and the rest\n']);
  real.onWrite = () => { throw new Error('closed'); };
  assert.throws(() => stream.writeWhole('a line\n'), { message: 'closed' });
  real.onWrite = null;

  // isTTY and columns are those of the real stream, read at each call: only a log line is cut, and it has no prefix.
  assert.equal(stream.isTTY, false);
  assert.equal(stream.columns, undefined);
  real.isTTY = true;
  real.columns = 100;
  assert.equal(stream.isTTY, true);
  assert.equal(stream.columns, 100);
  real.columns = 61;
  assert.equal(stream.columns, 61);
  assert.equal(new LineStream(real, '').columns, 61);

  // An error with no listener left is dropped; a listener gets it.
  stream.fail(new Error('gone'));
  const seen = [];
  stream.on('error', (err) => seen.push(err.message));
  stream.fail(new Error('gone'));
  assert.deepEqual(seen, ['gone']);
});

test('wrapProcess: its own events, the two prefixed streams and the real stdin, pid and execPath', () => {
  const real = fakeProcess({ pid: 4242, execPath: '/usr/bin/node-x' });
  const proc = wrapProcess(real, '[ops] ');
  let signals = 0;
  proc.on('SIGINT', () => { signals += 1; });
  real.emit('SIGINT');
  assert.equal(signals, 0, 'a signal of the real process reaches it only through startMany');
  proc.emit('SIGINT');
  assert.equal(signals, 1);
  proc.stderr.write('hello\n');
  assert.equal(real.stderr.text, '[ops] hello\n');
  assert.equal(proc.stdin, real.stdin);
  assert.equal(proc.pid, 4242);
  assert.equal(proc.execPath, '/usr/bin/node-x');
});

test('projectUrl: /mcp for the default, /p/NAME/mcp for a project, on the first address without a zone, else with %25', () => {
  assert.equal(projectUrl('http', ['192.168.1.20:7443'], 'shop'), 'http://192.168.1.20:7443/p/shop/mcp');
  assert.equal(projectUrl('https', ['192.168.1.20:7443', '127.0.0.1:7443'], null), 'https://192.168.1.20:7443/mcp');
  assert.equal(projectUrl('http', ['[fe80::1%en0]:7443', '[fd00::5]:7443'], 'ops'), 'http://[fd00::5]:7443/p/ops/mcp');
  assert.equal(projectUrl('http', ['[fe80::1%en0]:7443', '[fe80::2%en1]:7443'], 'ops'), 'http://[fe80::1%25en0]:7443/p/ops/mcp');
});

test('servedEnvs: each project with the env less every credential variable of every listed project', () => {
  const env = {
    PATH: '/bin', [VAULT_VAR]: 'a', [REVIEW_VAR]: 'b', OTHER: 'kept', [PROJECT_KEY]: 'old',
  };
  // Inventories that validateInventory gave, as loadProject gives them: credentialVariables reads their routes.
  const shop = validateInventory({
    vault: [{
      name: 'v1', tokenEnv: VAULT_VAR, description: 'shop vault', allow: ['read *'],
    }],
  });
  const ops = validateInventory({ reviewers: { r1: { baseUrl: 'https://review.ops.example/v1', model: 'test-model', keyEnv: REVIEW_VAR } } });
  const served = servedEnvs(['shop', null, 'ops'], [shop, validateInventory({}), ops], env);
  assert.deepEqual([...served.keys()], ['shop', null, 'ops']);
  assert.deepEqual(served.get('shop'), { PATH: '/bin', OTHER: 'kept', [PROJECT_KEY]: 'shop' });
  assert.deepEqual(served.get(null), { PATH: '/bin', OTHER: 'kept' });
  assert.deepEqual(served.get('ops'), { PATH: '/bin', OTHER: 'kept', [PROJECT_KEY]: 'ops' });
  assert.equal(env[VAULT_VAR], 'a', 'the env of start is left as it is');
});

test('takeProject: a list only for start, default as no project, a name twice refused', () => {
  assert.deepEqual(takeProject(['--project', 'shop,default,ops', '--all'], { list: true }), {
    project: 'shop', projects: ['shop', null, 'ops'], rest: ['--all'],
  });
  assert.deepEqual(takeProject([], { list: true }), { project: null, projects: [null], rest: [] });
  assert.deepEqual(takeProject(['--project=shop'], { list: true }), { project: 'shop', projects: ['shop'], rest: [] });
  assert.deepEqual(takeProject(['--project', 'shop,ops']), { error: 'a list of projects works only with start' });
  assert.deepEqual(takeProject(['--project', 'shop,shop'], { list: true }), { error: '--project names shop twice' });
  assert.deepEqual(takeProject(['--project', 'default,ops,default'], { list: true }), { error: '--project names default twice' });
  assert.deepEqual(takeProject(['--project', 'shop,'], { list: true }), { error: PROJECT_RULE });
  assert.deepEqual(takeProject(['--project', 'shop,Ops'], { list: true }), { error: PROJECT_RULE });
});

test('the command line: lists, the listen options and the kind flags of several projects, each a usage error', async () => {
  const cases = [
    [['start', '--project', 'shop,shop'], '--project names shop twice'],
    [['start', '--project=default,default', '--all'], '--project names default twice'],
    [['start', '--project', 'shop,'], PROJECT_RULE],
    [['status', '--project', 'shop,ops'], 'a list of projects works only with start'],
    [['log', '--project=shop,ops'], 'a list of projects works only with start'],
    [['init', '--project', 'shop,ops'], 'a list of projects works only with start'],
    [['mcp', '--project', 'shop,ops'], 'a list of projects works only with start'],
    [['check', '--project', 'shop,ops', 'ssh', 'web1', 'uptime'], 'a list of projects works only with start'],
    [['start', '--project', 'shop,ops', '--ssh', 'web1'], '--ssh names targets of one project; use it with a single --project'],
    [['start', '--project', 'shop,ops', '--all', '--vault='], '--vault names targets of one project; use it with a single --project'],
    [['start', '--new-token'], '--new-token, --tls-cert and --tls-key work only with --listen'],
    [['start', '--tls-cert', 'c.pem', '--tls-key', 'k.pem'], '--new-token, --tls-cert and --tls-key work only with --listen'],
    [['start', '--listen', '127.0.0.1:7443', '--tls-cert', 'c.pem'], '--tls-cert and --tls-key go together'],
    [['start', '--listen=127.0.0.1:7443', '--tls-key=k.pem'], '--tls-cert and --tls-key go together'],
    [['start', '--listen'], '--listen needs HOST:PORT'],
    [['start', '--listen='], '--listen needs HOST:PORT'],
    [['start', '--listen', '127.0.0.1:7443', '--tls-cert'], '--tls-cert needs a file'],
    [['start', '--listen', '127.0.0.1:7443', '--tls-key='], '--tls-key needs a file'],
    [['start', '--listen', '127.0.0.1:7443', '--tls-cert', 'a', '--tls-cert=b'], '--tls-cert given twice'],
  ];
  for (const [argv, message] of cases) {
    const proc = fakeProcess();
    assert.equal(await main(argv, {}, { process: proc }), 2, argv.join(' '));
    assert.ok(proc.stderr.text.startsWith(`${message}\nUsage: ksproxy <command>`), proc.stderr.text);
    assert.equal(proc.stdout.text, '');
  }
});

const FIELD_LIST = 'the fields are {id}, {time}, {date}, {kind}, {project}, {target}, {name}, {status}, {duration} and {command}';

test('--log-format: without a value, given twice, a pattern it cannot read, or on doctor, each a usage error before anything opens', async () => {
  const w = await world();
  const cases = [
    [['start', '--all', '--log-format'], '--log-format needs a pattern or json'],
    [['start', '--all', '--log-format='], '--log-format needs a pattern or json'],
    [['start', '--all', '--log-format', 'json', '--log-format={time}'], '--log-format given twice'],
    [['start', '--all', '--log-format', '{time}', '--log-format', '{time}'], '--log-format given twice'],
    [['start', '--project', 'shop,ops', '--all', '--log-format', '{nope}'], `--log-format: unknown field {nope}; ${FIELD_LIST}`],
    [['start', '--project', 'ops', '--all', '--log-format={time'], '--log-format: the { at character 1 has no }; write {{ for a brace'],
    [['start', '--all-projects', '--all', '--log-format', 'plain'], `--log-format: the pattern has no field; ${FIELD_LIST}`],
    [['start', '--project', 'shop,ops', '--all', '--listen', '127.0.0.1:7443', '--log-format', '{time}\u001b[2J'],
      '--log-format: the pattern holds a sign that a terminal does not show as it is: \\u001b'],
    [['doctor', '--log-format', 'json'], 'unknown option for doctor: --log-format'],
    [['doctor', '--project', 'shop,ops', '--log-format={time}'], 'unknown option for doctor: --log-format={time}'],
    [['doctor', '--log-format'], 'unknown option for doctor: --log-format'],
  ];
  for (const [argv, message] of cases) {
    const proc = fakeProcess();
    assert.equal(await main(argv, w.env, { process: proc }), 2, argv.join(' '));
    assert.ok(proc.stderr.text.startsWith(`${message}\nUsage: ksproxy <command>`), proc.stderr.text);
    assert.equal(proc.stdout.text, '');
    // Nothing opened: no state folder of any project, no socket and no listener.
    assert.equal(fs.existsSync(w.root), false, argv.join(' '));
    assert.equal(listenerTotal(proc), 0);
  }
});

test('the usage names the forms of start with a list of projects, with every project, with the listener and with a log format', async () => {
  const proc = fakeProcess();
  assert.equal(await main(['--help'], {}, { process: proc }), 0);
  assert.ok(proc.stdout.text.includes([
    'pick targets, open them, stay in the foreground',
    '  start ... --project a,b                   run several projects in one start',
    '  start ... --all-projects                  run every project in one start',
    '  start ... --listen HOST:PORT [--new-token] [--tls-cert FILE --tls-key FILE]',
    `${' '.repeat(44)}serve its projects over HTTP on the local network`,
    `  start ... --log-format FORMAT             the log lines as a pattern of fields, such as '{time} {status} {name} {command}', or json`,
    '  doctor ... [NAME...]',
  ].join('\n')), proc.stdout.text);
});

test('three projects with --all: every line carries its project, each session reaches only its own targets, Ctrl-C stops all with 0', async () => {
  const w = await world();
  const run = startRun(['--project', 'default,shop,ops', '--all'], w);
  await allReady(run, ['default', 'shop', 'ops']);
  const expected = {
    default: ['ssh:web1:web box'],
    shop: ['ssh:web1:shop web box', 'local:infra:shop repo', 'vault:v1:shop vault'],
    ops: ['ssh:web1:ops web box', 'local:infra:ops repo'],
  };
  for (const [name, targets] of Object.entries(expected)) {
    const project = name === 'default' ? null : name;
    const listed = await callTool('list_targets', {}, withProject(w.env, project));
    assert.deepEqual(JSON.parse(listed.text).targets.map((t) => `${t.kind}:${t.name}:${t.description}`), targets);
    assert.equal(JSON.parse(fs.readFileSync(sessionFileOf(w, project), 'utf8')).pid, process.pid);
  }
  const local = await callTool('local_exec', { target: 'infra', command: 'cat who.txt' }, withProject(w.env, 'ops'));
  assert.equal(local.text, 'exit code: 0\n--- stdout ---\nops files');
  await waitFor(() => logLine('loc', 'ops/infra', 'ok', ' +\\d+\\.\\ds  cat who\\.txt').test(run.proc.stdout.text), 10000, 'the call line of ops');
  assert.deepEqual(ownLines(run.proc.stdout.text), [ADD_EVERY], 'no listener without --listen');
  assert.deepEqual(ownLines(run.proc.stderr.text), [WARN_LINE]);

  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  for (const name of ['default', 'shop', 'ops']) {
    assert.match(run.proc.stderr.text, logLine('--', name, 'CLOSING', ' +Ctrl-C'));
    assert.match(run.proc.stderr.text, logLine('--', name, 'CLOSED', ' +\\d+ calls: .*'));
    assert.equal(fs.existsSync(sessionFileOf(w, name === 'default' ? null : name)), false);
  }
  assert.equal(listenerTotal(run.proc), 0);
});

test('two projects with names of different lengths: every log line on both streams has its columns in the same places, and no prefix', async () => {
  const w = await world();
  writeInventory(w, 'ops', { ...inventoryOf(w, 'ops', false), ssh: [{ name: 'web-prod', host: 'web1.ops.example', allow: ['cat *'] }] });
  const run = startRun(['--project', 'shop,ops', '--all'], w);
  await allReady(run, ['shop', 'ops']);
  assert.equal((await callTool('ssh_exec', { server: 'web-prod', command: 'cat ops' }, withProject(w.env, 'ops'))).isError, false);
  assert.equal((await callTool('vault_read', { target: 'v1', command: 'read a' }, withProject(w.env, 'shop'))).isError, false);
  await waitFor(() => logLines(run.proc.stdout.text).length === 4, 10000, 'the two call lines');
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  const { stdout, stderr } = run.proc;
  // ops/web-prod is the longest chosen name: the name column is 12 wide on both streams, so every status starts at
  // character 31 and every duration ends at character 46.
  const shown = [...logLines(stdout.text), ...logLines(stderr.text)];
  assert.ok(shown.length >= 8, shown.join('\n'));
  for (const line of shown) {
    assert.match(line.slice(0, 16), /^\d\d:\d\d:\d\d {2}(?:ssh|loc|vlt|--) +$/, line);
    assert.match(line.slice(16, 28), /^(?:shop|ops)(?:\/(?:web1|infra|v1|web-prod))? *$/, line);
    assert.match(line.slice(28, 38), /^ {2}[A-Za-z]+ *$/, line);
    if (line.length > 38) assert.match(line.slice(38, 48), /^ {2}(?: *\d+\.\ds| {6}) {2}$/, line);
  }
  assert.match(stdout.text, logLine('--', 'shop', 'READY', ' {13}3 targets, pid \\d+'));
  assert.match(stdout.text, logLine('--', 'ops', 'READY', ' {13}2 targets, pid \\d+'));
  assert.match(stdout.text, logLine('ssh', 'ops/web-prod', 'ok', ' +\\d+\\.\\ds  cat ops'));
  assert.match(stdout.text, logLine('vlt', 'shop/v1', 'ok', ' +\\d+\\.\\ds  read a'));
  // The opening part is one table: the same name column in each row, the descriptions and the counts, no connection.
  assert.match(stderr.text, rowRe('ssh', 'OPENING', 'ops/web-prod'));
  assert.match(stderr.text, rowRe('ssh', 'OPENING', 'shop/web1', 'shop web box'));
  assert.deepEqual(openingsOf(auditOf(w, 'ops'), 'web-prod'), ['web1.ops.example']);
  assert.deepEqual(openingsOf(auditOf(w, 'shop'), 'web1'), ['web1.shop.example']);
  assert.ok(!/web1\.(?:shop|ops)\.example/.test(stderr.text));
  for (const [kind, name, rest] of [
    ['ssh', 'shop/web1', 'shop web box +2 rules'], ['loc', 'shop/infra', 'shop repo +1 rule'], ['vlt', 'shop/v1', 'shop vault +1 rule'],
    ['ssh', 'ops/web-prod', '1 rule'], ['loc', 'ops/infra', 'ops repo +1 rule'],
  ]) {
    assert.match(stderr.text, rowRe(kind, 'UP', name, rest));
  }
  assert.match(stderr.text, /(?:^|\n)5 targets: 5 up\n/);
  assert.match(stderr.text, logLine('--', 'shop', 'CLOSING', ' {11}Ctrl-C'));
  assert.match(stderr.text, logLine('--', 'ops', 'CLOSED', ' {12}1 calls: 1 ok, 0 failed, 0 denied'));
  // No log line has the prefix of its project; every other line keeps it.
  for (const line of linesOf(`${stdout.text}${stderr.text}`)) {
    assert.doesNotMatch(line, /^\[(?:shop|ops)\] \d\d:\d\d:\d\d/);
    assert.ok(LOG_LINE.test(line) || TABLE_LINE.test(line) || /^\[(?:shop|ops)\] /.test(line) || line === ADD_EVERY || line === WARN_LINE, line);
  }
  assert.equal(count(stderr.text, WARN_LINE), 1, 'the WARN line is said once, on stderr');
  assert.equal(count(stdout.text, WARN_LINE), 0);
  assert.ok(stdout.text.includes('[shop] Session folder: '));
});

test('each log line is cut at the width of the stream it goes to and coloured as it allows, read again for each line: a terminal that is resized, and a file', async () => {
  const w = await world();
  delete w.env.NO_COLOR;
  w.env.TERM = 'xterm';
  const proc = fakeProcess();
  // stderr is a terminal of 60 columns; stdout is a file, so its lines are never coloured and are cut at 240.
  proc.stderr.isTTY = true;
  proc.stderr.columns = 60;
  const run = startRun(['--project', 'shop,ops', '--all'], w, { process: proc });
  await allReady(run, ['shop', 'ops']);
  const long = `cat ${'x'.repeat(170)}`;
  assert.equal((await callTool('ssh_exec', { server: 'web1', command: long }, withProject(w.env, 'ops'))).isError, false);
  await waitFor(() => proc.stdout.text.includes(long), 10000, 'the call line');
  // The terminal is resized to 200 columns once the first CLOSED line is written: the lines from then on are cut there.
  proc.stderr.onWrite = (text) => {
    if (/ CLOSED /.test(text)) proc.stderr.columns = 200;
  };
  proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  const plain = (line) => line.replace(/\u001b\[(?:3[123]|0)m/g, '');
  // The table is cut at 60 too, and its status is coloured.
  const table = linesOf(proc.stderr.text).filter((line) => TABLE_LINE.test(plain(line)));
  assert.ok(table.length >= 8, table.join('\n'));
  for (const line of table) assert.ok([...plain(line)].length <= 60, line);
  assert.ok(table.some((line) => /^ssh {3}\u001b\[32mUP\u001b\[0m {7}ops\/web1 /.test(line)), table.join('\n'));
  // The name column is 10 wide, shop/infra: the numbers of the CLOSED line start at character 47, so 14 characters are left.
  const logs = logLines(proc.stderr.text);
  const closed = logs.filter((line) => line.includes('CLOSED'));
  assert.equal(closed.length, 2, logs.join('\n'));
  // Either project closes first: its line is cut at 60, the other is whole. stderr is a terminal, so each row has its id.
  assert.match(closed[0], /^ {10}\d\d:\d\d:\d\d {2}-- {4}(?:ops {9}|shop {8})CLOSED {12}\d[^\n]*…$/);
  assert.equal([...plain(closed[0])].length, 60, closed[0]);
  assert.match(closed[1], /^ {10}\d\d:\d\d:\d\d {2}-- {4}(?:ops {9}|shop {8})CLOSED {12}\d calls: \d ok, 0 failed, 0 denied$/);
  // The file: no colour, and the call line whole, 220 characters.
  assert.ok(!proc.stdout.text.includes('\u001b'), proc.stdout.text);
  assert.match(proc.stdout.text, new RegExp(`^\\d\\d:\\d\\d:\\d\\d  ssh   ops/web1    ok +\\d+\\.\\ds  ${long}$`, 'm'));
  assert.match(proc.stdout.text, /^\d\d:\d\d:\d\d {2}-- {4}shop {8}READY {13}3 targets, pid \d+$/m);
});

test('--log-format json with two projects: each log line is one JSON object, its project first, and every other line keeps its prefix', async () => {
  const w = await world();
  const run = startRun(['--project', 'shop,ops', '--all', '--log-format', 'json'], w, { limits: { followMs: 50, ...NO_LATE_OPENING } });
  await allReady(run, ['shop', 'ops']);
  assert.equal((await callTool('ssh_exec', { server: 'web1', command: 'cat ops' }, withProject(w.env, 'ops'))).isError, false);
  await waitFor(() => run.proc.stdout.text.includes('"command":"cat ops"'), 10000, 'the call line');
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  const objects = {};
  for (const name of ['stdout', 'stderr']) {
    objects[name] = [];
    for (const line of linesOf(run.proc[name].text)) {
      if (!line.startsWith('{')) {
        assert.ok(/^\[(?:shop|ops)\] /.test(line) || line === ADD_EVERY || (name === 'stderr' && line === WARN_LINE), line);
        continue;
      }
      const entry = JSON.parse(line);
      assert.deepEqual(Object.keys(entry).slice(0, 2), ['project', 'ts'], line);
      objects[name].push(entry);
    }
  }
  assert.equal(count(run.proc.stderr.text, WARN_LINE), 1, 'the WARN line is said once, on stderr');
  assert.equal(count(run.proc.stdout.text, WARN_LINE), 0);
  const brief = (entry) => [entry.project, entry.event ?? 'call', entry.target ?? ''].join(' ').trim();
  assert.deepEqual(objects.stdout.map(brief).sort(), ['ops call web1', 'ops session_start', 'shop session_start']);
  assert.equal(objects.stdout.find((entry) => entry.event === undefined || entry.event === 'call').command, 'cat ops');
  const lifecycle = objects.stderr.map(brief);
  for (const [project, targets] of [['shop', ['web1', 'infra', 'v1']], ['ops', ['web1', 'infra']]]) {
    for (const target of targets) {
      // Only an ssh target shows its OPENING at once; the others only when their open is slow.
      assert.equal(lifecycle.includes(`${project} target_opening ${target}`), target === 'web1', `${project} ${target}`);
      assert.ok(lifecycle.includes(`${project} target_up ${target}`), `${project} ${target}`);
    }
    assert.ok(lifecycle.includes(`${project} session_closing`) && lifecycle.includes(`${project} session_end`), project);
  }
});

test('--log-format with a pattern and two projects: every log line in the pattern, the name column as wide as the longest chosen name', async () => {
  const w = await world();
  const run = startRun(['--project', 'shop,ops', '--all', '--log-format={name} {status}'], w, { limits: { followMs: 50, ...NO_LATE_OPENING } });
  await allReady(run, ['shop', 'ops']);
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  const own = linesOf(`${run.proc.stdout.text}${run.proc.stderr.text}`).filter((line) => !/^\[(?:shop|ops)\] /.test(line) && line !== ADD_EVERY);
  assert.equal(own.filter((line) => line === WARN_LINE).length, 1, 'the WARN line is said once');
  own.splice(own.indexOf(WARN_LINE), 1);
  // shop/infra is the longest chosen name: 10 wide, then one space, then the status, the last field, not padded.
  assert.ok(own.length >= 13, own.join('\n'));
  for (const line of own) {
    assert.match(line.slice(0, 10), /^(?:shop|ops)(?:\/(?:web1|infra|v1))? *$/, line);
    assert.match(line.slice(10), /^ [A-Z]+$/, line);
  }
  assert.ok(own.includes('shop/web1  UP') && own.includes('shop/infra UP') && own.includes('ops/web1   OPENING'), own.join('\n'));
  // A local target shows no OPENING: its open is not slow.
  assert.ok(!own.includes('ops/infra  OPENING'), own.join('\n'));
  assert.ok(own.includes('shop       READY') && own.includes('ops        CLOSED'), own.join('\n'));
});

test('--log-format with one project: the default, a pattern and json, each for every log line, the other lines as before', async () => {
  const w = await world();
  const lines = async (format) => {
    const run = startRun(['--project', 'ops', '--all', ...(format === undefined ? [] : ['--log-format', format])], w, { limits: { followMs: 50, ...NO_LATE_OPENING } });
    await allReady(run, ['']);
    run.proc.emit('SIGINT');
    assert.equal(await run.done, 0);
    assert.ok(run.proc.stdout.text.startsWith('Session folder: '), run.proc.stdout.text);
    return { out: run.proc.stdout.text, err: run.proc.stderr.text };
  };
  const plain = await lines();
  assert.match(plain.err, rowRe('ssh', 'UP', 'web1', 'ops web box +2 rules'));
  assert.match(plain.err, rowRe('loc', 'UP', 'infra', 'ops repo +1 rule'));
  assert.ok(!/infra +\S*\s*OPENING|OPENING +infra/.test(plain.err), 'a local target shows no OPENING');
  assert.match(plain.out, /^\d\d:\d\d:\d\d {2}-- {4}session {5}READY {13}2 targets, pid \d+$/m);
  const pattern = await lines('{time} {kind} {target} {status}');
  // The target column is 7 wide, as session, the longest name of a line that has no target; infra is the longest chosen one.
  assert.match(pattern.err, /^\d\d:\d\d:\d\d ssh {2}web1 {4}UP$/m);
  assert.match(pattern.err, /^\d\d:\d\d:\d\d ssh {2}web1 {4}OPENING$/m);
  assert.match(pattern.err, /^\d\d:\d\d:\d\d loc {2}infra {3}UP$/m);
  assert.ok(!/loc {2}infra {3}OPENING/.test(pattern.err), 'a local target shows no OPENING');
  assert.match(pattern.err, /^\d\d:\d\d:\d\d -- {3}session CLOSING$/m);
  assert.match(pattern.out, /^\d\d:\d\d:\d\d -- {3}session READY$/m);
  const json = await lines('json');
  const objects = linesOf(`${json.out}\n${json.err}`).filter((line) => line.startsWith('{"project"')).map((line) => JSON.parse(line));
  assert.ok(objects.length >= 6, json.err);
  assert.ok(objects.every((entry) => entry.project === 'ops'));
  assert.deepEqual(objects.filter((entry) => entry.event === 'session_start').map((entry) => entry.targets.length), [2]);
});

test('a session that cannot open stops the others before the listener starts: exit 1', async () => {
  const w = await world();
  writeInventory(w, 'ops', { local: [{ name: 'gone', cwd: path.join(w.base, 'missing'), allow: ['cat *'] }] });
  const [port] = await freePorts(1);
  const run = startRun(['--project', 'shop,ops', '--all', '--listen', `127.0.0.1:${port}`], w, { process: ttyProcess() });
  assert.equal(await run.done, 1);
  assert.match(run.proc.stderr.text, /^\[ops\] nothing could be opened$/m);
  assert.match(run.proc.stderr.text, logLine('--', 'shop', 'CLOSING', ' +another project stopped'));
  assert.deepEqual(ownLines(run.proc.stdout.text), []);
  assert.equal(fs.existsSync(listenPath(w.env)), false);
  assert.equal(fs.existsSync(tokenPath(w.env)), false, 'no token is made');
  assert.equal(fs.existsSync(sessionFileOf(w, 'shop')), false);
  assert.equal(listenerTotal(run.proc), 0);
});

test('--listen with --portforward of one project: the ports come by the flag, and a cluster that is not picked opens for them only', async () => {
  const w = await world();
  const [proxyPort, localPort] = await freePorts(2);
  writeInventory(w, 'kube', {
    kubernetes: [{ name: 'k8s-dev', kubeconfig: w.kubeconfig, proxyPort, allow: ['get pods'] }],
    portforwards: { kubernetes: [{ name: 'cache-ui', to: 'cache.billing.svc:6379', target: 'k8s-dev', localPort }] },
  });
  const [port] = await freePorts(1);
  const run = startRun(['--project', 'kube', '--portforward', 'cache-ui', '--listen', `127.0.0.1:${port}`], w, { process: ttyProcess() });
  await waitFor(() => run.proc.stdout.text.includes('[listen] listening on'), 20000, 'the listener');
  assert.match(run.proc.stderr.text, rowRe('fwd', 'UP', 'cache-ui', `127\\.0\\.0\\.1:${localPort}`));
  assert.doesNotMatch(run.proc.stderr.text, /not picked|kube +[A-Z]+ +k8s-dev/);
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});

test('one token serves both projects: the lines, calls through each URL, the events, and Ctrl-C closes the listener before the sessions', async () => {
  const w = await world();
  const [port] = await freePorts(1);
  const at = `127.0.0.1:${port}`;
  const proc = ttyProcess();
  const listenFileAtClosing = [];
  proc.stderr.onWrite = (text) => {
    if (text.includes('CLOSING')) listenFileAtClosing.push(fs.existsSync(listenPath(w.env)));
  };
  const run = startRun(['--project', 'shop,ops', '--all', '--listen', at], w, { process: proc });
  await listening(run);
  const [token] = tokensIn(proc.stdout.text);
  assert.deepEqual(ownLines(proc.stdout.text), [
    ADD_EVERY,
    `[listen] listening on ${at} (http)`,
    '[listen] a new token was made; it is shown only now',
    `claude mcp add --transport http ksproxy-shop http://${at}/p/shop/mcp --header "Authorization: Bearer ${token}"`,
    `claude mcp add --transport http ksproxy-ops http://${at}/p/ops/mcp --header "Authorization: Bearer ${token}"`,
  ]);
  assert.equal(tokenState(w.env).state, 'ok');
  assert.ok(fs.existsSync(listenPath(w.env)));

  assert.equal((await rpc(port, token, INIT, { target: '/p/shop/mcp' })).status, 200);
  await waitFor(() => proc.stdout.text.includes('[listen] 127.0.0.1 test-agent 1.0 connected\n'), 5000, 'the connected line');
  assert.equal(await callText(port, token, 'shop', 'ssh_exec', { server: 'web1', command: 'cat shop' }), 'exit code: 0\n--- stdout ---\nran web1 cat shop');
  assert.equal(await callText(port, token, 'ops', 'ssh_exec', { server: 'web1', command: 'cat ops' }), 'exit code: 0\n--- stdout ---\nran web1 cat ops');
  assert.equal(await callText(port, token, 'ops', 'local_exec', { target: 'infra', command: 'cat who.txt' }), 'exit code: 0\n--- stdout ---\nops files');
  assert.equal(
    await callText(port, token, 'shop', 'vault_read', { target: 'v1', command: 'read a' }),
    `exit code: 0\n--- stdout ---\nvault v1: read a with a token of ${VAULT_VALUE.length} characters`,
  );
  assert.equal(await callText(port, token, 'ops', 'vault_read', { target: 'v1', command: 'read a' }), 'unknown vault target "v1". Open targets: none');
  assert.equal((await rpc(port, token, PING)).status, 404, 'the default is not served by this start');
  const wrong = `${token.slice(0, -1)}${token.endsWith('A') ? 'B' : 'A'}`;
  assert.equal((await rpc(port, wrong, PING, { target: '/p/ops/mcp' })).status, 401);
  await waitFor(() => proc.stdout.text.includes('[listen] refused 1 wrong token from 127.0.0.1\n'), 5000, 'the refused line');
  // On a terminal the result takes the place of its STARTED row: it follows the cursor codes of the rewriting, with its id.
  await waitFor(() => /(?:^|\n|\u001b\[2K)[0-9a-f]{8} {2}\d\d:\d\d:\d\d {2}vlt {3}shop\/v1 +ok +.*read a/.test(proc.stdout.text), 10000, 'the brokered call line of shop');

  proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  assert.deepEqual(listenFileAtClosing, [false, false], 'the listener is closed before any session closes');
  assert.equal(fs.existsSync(listenPath(w.env)), false);
  await portFree(port);
  assert.equal(listenerTotal(proc), 0);

  // A later start shows the dates of the same token and the URLs; with --new-token the old token stops at once.
  const later = startRun(['--project', 'shop,ops', '--all', '--listen', at], w);
  await listening(later);
  const { record } = tokenState(w.env);
  assert.deepEqual(ownLines(later.proc.stdout.text), [
    ADD_EVERY,
    `[listen] listening on ${at} (http)`,
    `[listen] token from ${record.created.slice(0, 10)}, expires ${record.expires.slice(0, 10)}`,
    `[listen] shop: http://${at}/p/shop/mcp`,
    `[listen] ops: http://${at}/p/ops/mcp`,
  ]);
  assert.equal((await rpc(port, token, PING, { target: '/p/ops/mcp' })).status, 200);
  later.proc.emit('SIGTERM');
  assert.equal(await later.done, 0);
  assert.match(later.proc.stderr.text, logLine('--', 'ops', 'CLOSING', ' +terminated'));

  const renewed = startRun(['--project', 'shop,ops', '--all', '--listen', at, '--new-token'], w, { process: ttyProcess() });
  await listening(renewed);
  const [fresh] = tokensIn(renewed.proc.stdout.text);
  assert.notEqual(fresh, token);
  assert.equal((await rpc(port, token, PING, { target: '/p/ops/mcp' })).status, 401);
  assert.equal((await rpc(port, fresh, PING, { target: '/p/ops/mcp' })).status, 200);
  renewed.proc.emit('SIGHUP');
  assert.equal(await renewed.done, 0);
});

test('a session that stops on its own while the listener runs: the listener closes first, then the others stop', async () => {
  const w = await world();
  const [port] = await freePorts(1);
  const proc = ttyProcess();
  const listenFileAtShopClosing = [];
  proc.stdout.onWrite = (text) => {
    if (logLine('ssh', 'ops/web1', '\\S+', '.*cat boom').test(text)) throw new Error('the terminal is gone');
  };
  proc.stderr.onWrite = (text) => {
    if (logLine('--', 'shop', 'CLOSING', ' .*').test(text)) listenFileAtShopClosing.push(fs.existsSync(listenPath(w.env)));
  };
  const run = startRun(['--project', 'shop,ops', '--all', '--listen', `127.0.0.1:${port}`], w, { process: proc });
  await listening(run);
  assert.ok(fs.existsSync(listenPath(w.env)));
  await callTool('ssh_exec', { server: 'web1', command: 'cat boom' }, withProject(w.env, 'ops'));
  assert.equal(await run.done, 1);
  assert.match(proc.stderr.text, logLine('--', 'ops', 'CLOSING', ' +output closed'));
  assert.match(proc.stderr.text, logLine('--', 'shop', 'CLOSING', ' +another project stopped'));
  assert.deepEqual(listenFileAtShopClosing, [false]);
  await portFree(port);
});

test('typed lines: the picker on the terminal, a hint, empty lines, new-token replaces the token, and a token that cannot be made', async () => {
  const w = await world();
  writeInventory(w, 'solo', {
    ssh: [{
      name: 'web1', host: 'web1.solo.example', description: 'solo box', allow: ['uptime'],
    }],
  });
  const [port] = await freePorts(1);
  const stdin = new PassThrough();
  stdin.isTTY = true;
  stdin.setRawMode = () => {};
  const proc = ttyProcess({ stdin });
  const run = startRun(['--project', 'solo', '--listen', `127.0.0.1:${port}`], w, { process: proc });
  await waitFor(() => proc.stderr.text.includes('Which ssh targets?'), 10000, 'the picker');
  stdin.write('a\r');
  await listening(run);
  assert.ok(proc.stdout.text.startsWith('Session folder: '), 'one project: no prefix');
  const [first] = tokensIn(proc.stdout.text);
  assert.ok(proc.stdout.text.includes(`ksproxy-solo http://127.0.0.1:${port}/p/solo/mcp --header`));

  stdin.write('hello\n\n   \n');
  await waitFor(() => proc.stdout.text.includes('[listen] type new-token to replace the token\n'), 5000, 'the hint');
  stdin.write(' new-token \n');
  await waitFor(() => tokensIn(proc.stdout.text).length === 2, 5000, 'the new token');
  const [, second] = tokensIn(proc.stdout.text);
  assert.notEqual(second, first);
  assert.equal(count(proc.stdout.text, '[listen] type new-token to replace the token'), 1, 'empty lines print nothing');
  assert.equal(count(proc.stdout.text, '[listen] a new token was made; it is shown only now'), 2);
  assert.equal((await rpc(port, first, PING, { target: '/p/solo/mcp' })).status, 401);
  assert.equal((await rpc(port, second, PING, { target: '/p/solo/mcp' })).status, 200);

  const folder = listenDir(w.env);
  fs.renameSync(folder, `${folder}-moved`);
  fs.writeFileSync(folder, '');
  stdin.write('new-token\n');
  await waitFor(() => proc.stderr.text.includes('[listen] cannot make a new token: EEXIST'), 5000, 'the failure');
  assert.ok(!proc.stdout.text.includes('cannot make a new token'), 'the failure is on stderr only');
  assert.equal(tokensIn(proc.stdout.text).length, 2);

  proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  assert.equal(listenerTotal(proc), 0);
  assert.equal(stdin.listenerCount('data'), 0, 'the typed lines are no longer read');
});

test('the expiry warning at start and on each tick, with an injected clock, and none once the token is gone', async () => {
  const w = await world();
  const [port] = await freePorts(1);
  const clock = Date.parse('2027-06-01T12:00:00.000Z');
  newToken(w.env, new Date(clock - 340 * DAY_MS));
  let ticks = 0;
  const now = () => {
    ticks += 1;
    return new Date(clock);
  };
  const run = startRun(['--project', 'ops', '--all', '--listen', `127.0.0.1:${port}`], w, { now, limits: { followMs: 50, warnMs: 20 } });
  const { record } = tokenState(w.env, new Date(clock));
  const expires = record.expires.slice(0, 10);
  const warning = `[listen] the token expires on ${expires}; type new-token to replace it`;
  await waitFor(() => count(run.proc.stdout.text, warning) >= 3, 10000, 'the warnings');
  assert.deepEqual(linesOf(run.proc.stdout.text).filter((line) => line.startsWith('[listen]')).slice(0, 4), [
    `[listen] listening on 127.0.0.1:${port} (http)`,
    `[listen] token from ${record.created.slice(0, 10)}, expires ${expires}`,
    `[listen] ops: http://127.0.0.1:${port}/p/ops/mcp`,
    warning,
  ]);
  fs.rmSync(tokenPath(w.env));
  const seen = count(run.proc.stdout.text, warning);
  const from = ticks;
  await waitFor(() => ticks >= from + 3, 10000, 'more ticks');
  assert.equal(count(run.proc.stdout.text, warning), seen);
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});

// A script for inBash that reads its two arguments as --tls-cert and --tls-key with readTls and prints the error, or ok
// with the size of each file read.
const READ_TLS = [
  importOf(['readTls'], 'listener-lines.js'),
  'const read = readTls({ cert: process.argv[1], key: process.argv[2] });',
  'console.log(read.error ?? `ok ${read.tls.cert.length} ${read.tls.key.length}`);',
].join('\n');

test('--tls-cert and --tls-key may come from a process substitution, <(...); a named pipe, a device or a file over 4 MiB is refused at once', async () => {
  const w = await world();
  const pair = selfSigned('localhost');
  const env = { CERT: pair.cert, KEY: pair.key };
  assert.equal(inBash(READ_TLS, '<(printf %s "$CERT") <(printf %s "$KEY")', { env }), `ok ${pair.cert.length} ${pair.key.length}`);
  const cert = path.join(w.base, 'cert.pem');
  const key = path.join(w.base, 'key.pem');
  fs.writeFileSync(cert, pair.cert);
  fs.writeFileSync(key, pair.key);
  // Each of the two from a pipe, the other a regular file.
  Object.assign(env, { CERT_FILE: cert, KEY_FILE: key });
  assert.equal(inBash(READ_TLS, '<(printf %s "$CERT") "$KEY_FILE"', { env }), `ok ${pair.cert.length} ${pair.key.length}`);
  assert.equal(inBash(READ_TLS, '"$CERT_FILE" <(printf %s "$KEY")', { env }), `ok ${pair.cert.length} ${pair.key.length}`);
  // A named pipe that no program writes: opening it to read would wait for a writer, and Ctrl-C could not stop start.
  const fifo = path.join(w.base, 'pipe.pem');
  assert.equal(spawnSync('mkfifo', [fifo]).status, 0);
  const over = path.join(w.base, 'over.pem');
  fs.writeFileSync(over, '');
  fs.truncateSync(over, 4 * 1024 * 1024 + 1);
  Object.assign(env, { FIFO: fifo, OVER: over });
  assert.equal(inBash(READ_TLS, '"$FIFO" "$KEY_FILE"', { env }), `--tls-cert: cannot read ${fifo}: is not a regular file`);
  assert.equal(inBash(READ_TLS, '"$CERT_FILE" "$FIFO"', { env }), `--tls-key: cannot read ${fifo}: is not a regular file`);
  assert.equal(inBash(READ_TLS, '/dev/zero "$KEY_FILE"', { env }), '--tls-cert: cannot read /dev/zero: is not a regular file');
  assert.equal(inBash(READ_TLS, '"$CERT_FILE" "$OVER"', { env }), `--tls-key: cannot read ${over}: is larger than 4 MiB`);
  assert.equal(inBash(READ_TLS, '"$CERT_FILE" "$KEY_FILE"x', { env }), `--tls-key: cannot read ${key}x`);
});

test('each pre-check in order: the first failure is printed, exit 1, and nothing opens', async () => {
  const w = await world();
  const [port] = await freePorts(1);
  const at = `127.0.0.1:${port}`;
  newToken(w.env);
  const tokenText = fs.readFileSync(tokenPath(w.env), 'utf8');
  const sessionDir = path.join(stateOf(w, 'ops'), 'session');
  const cert = path.join(w.base, 'cert.pem');
  fs.writeFileSync(cert, 'not checked here');
  const check = async (args, message, host = {}) => {
    const run = startRun(args, w, host);
    assert.equal(await run.done, 1, args.join(' '));
    // Each of these is refused after the check of the inventory: the WARN line comes first, once, then the refusal.
    const said = run.proc.stderr.text;
    assert.equal(count(said, WARN_LINE), 1, said);
    assert.ok(said.startsWith(`${WARN_LINE}\n`), said);
    const rest = said.slice(`${WARN_LINE}\n`.length);
    if (message instanceof RegExp) assert.match(rest, message);
    else assert.equal(rest, `${message}\n`);
    assert.equal(run.proc.stdout.text, '');
    // Nothing opened: no socket folder of any project, and no listener.
    for (const project of ['shop', 'ops']) assert.equal(fs.existsSync(path.join(stateOf(w, project), 's')), false, project);
    assert.equal(listenerTotal(run.proc), 0);
  };
  const missing = path.join(w.env[CONFIG_KEY], 'projects', 'nope.json');
  await check(['--project', 'shop,nope', '--all', '--listen', '192.0.2.10:7443'], `inventory not found: ${missing}; run: ksproxy init --project nope`);

  fs.mkdirSync(sessionDir, { recursive: true });
  writeSession(sessionDir, { version: 1, pid: process.pid, targets: [] });
  const running = `a session is already running (pid ${process.pid}); stop it with Ctrl-C in its terminal`;
  await check(['--project', 'shop,ops', '--all', '--listen', '192.0.2.10:7443'], `[ops] ${running}`);
  await check(['--project', 'ops', '--all', '--listen', at], running);
  fs.rmSync(path.join(sessionDir, 'session.json'));

  await check(['--project', 'shop,ops', '--all', '--listen', at, '--listen', '192.0.2.10:7443'], '--listen: 192.0.2.10 is not a loopback or private address of this machine');
  await check(['--project', 'shop', '--all', '--listen', at, '--tls-cert', `${cert}x`, '--tls-key', cert], `--tls-cert: cannot read ${cert}x`);
  await check(['--project', 'shop', '--all', '--listen', at, '--tls-cert', cert, '--tls-key', `${cert}y`], `--tls-key: cannot read ${cert}y`);
  // The two files must make a TLS context together: text that is not PEM, or a key of another certificate.
  const together = (detail) => new RegExp(`^--tls-cert and --tls-key cannot be used together: ${detail}\n$`);
  await check(['--project', 'shop', '--all', '--listen', at, '--tls-cert', cert, '--tls-key', cert], together('.*'));
  const pairCert = path.join(w.base, 'pair-cert.pem');
  const otherKey = path.join(w.base, 'other-key.pem');
  fs.writeFileSync(pairCert, selfSigned('localhost').cert);
  fs.writeFileSync(otherKey, selfSigned('localhost').key);
  await check(['--project', 'shop', '--all', '--listen', at, '--tls-cert', pairCert, '--tls-key', otherKey], together('.*key values mismatch'));

  // Another live listener: refused before anything opens, also with --new-token, so its token stays as it is.
  fs.mkdirSync(listenDir(w.env), { recursive: true });
  fs.writeFileSync(listenPath(w.env), JSON.stringify({ version: 1, pid: process.ppid }));
  for (const extra of [[], ['--new-token']]) {
    await check(['--project', 'shop,ops', '--all', '--listen', at, ...extra], `another ksproxy expose is listening (pid ${process.ppid})`);
    assert.equal(fs.readFileSync(tokenPath(w.env), 'utf8'), tokenText, 'the token of the running listener is unchanged');
  }
  fs.rmSync(listenPath(w.env));
  assert.equal(fs.readFileSync(tokenPath(w.env), 'utf8'), tokenText);

  fs.writeFileSync(tokenPath(w.env), 'not a token file');
  await check(['--project', 'shop,ops', '--all', '--listen', at], `cannot read ${tokenPath(w.env)}: run expose with --new-token to replace it`);
  fs.writeFileSync(tokenPath(w.env), tokenText);

  // A new token would be made while stdout is not a terminal: refused before the picker, and the token stays.
  const noTerminal = 'a new token is shown only on a terminal: run this expose once with its output on a terminal';
  await check(['--project', 'shop,ops', '--listen', at, '--new-token'], noTerminal);
  await check(['--project', 'ops', '--all', '--listen', at, '--new-token'], noTerminal);
  assert.equal(fs.readFileSync(tokenPath(w.env), 'utf8'), tokenText);
  fs.writeFileSync(tokenPath(w.env), 'not a token file');
  await check(['--project', 'ops', '--all', '--listen', at, '--new-token'], noTerminal);
  newToken(w.env, new Date(Date.now() - 400 * DAY_MS));
  await check(['--project', 'ops', '--all', '--listen', at], noTerminal);
  assert.equal(revokeToken(w.env), 'revoked');
  await check(['--project', 'ops', '--all', '--listen', at], noTerminal);
  fs.rmSync(tokenPath(w.env));
  await check(['--project', 'ops', '--all', '--listen', at], noTerminal);
  assert.equal(fs.existsSync(tokenPath(w.env)), false, 'no token is made');
  fs.writeFileSync(tokenPath(w.env), tokenText);

  await check(['--project', 'shop,ops'], 'several projects need --all when not running in a terminal');
  await check(['--project', 'ops', '--listen', at], /^no targets selected: use --ssh, .* or --all when not running in a terminal\n$/);

  // The picker runs once per project, its titles with the project; a project with nothing picked stops here.
  const asked = [];
  const stdin = { isTTY: true };
  const answers = [[0], [0], null];
  await check(['--project', 'shop,ops'], '[ops] nothing selected', {
    process: fakeProcess({ stdin }),
    checkbox: async (request) => {
      asked.push(request.title);
      return answers.shift();
    },
  });
  assert.deepEqual(asked, ['[shop] Which kinds of proxy?', '[shop] Which ssh targets?', '[ops] Which kinds of proxy?']);
});

test('the picker once per project: each session opens what was picked for it, as kind flags', async () => {
  const w = await world();
  const asked = [];
  const answers = [[0], [0], [1], [0]];
  const run = startRun(['--project', 'shop,ops'], w, {
    process: fakeProcess({ stdin: { isTTY: true } }),
    checkbox: async (request) => {
      asked.push([request.title, request.items.map((item) => item.label)]);
      return answers.shift();
    },
  });
  await allReady(run, ['shop', 'ops']);
  assert.deepEqual(asked, [
    ['[shop] Which kinds of proxy?', ['ssh', 'local', 'vault']],
    ['[shop] Which ssh targets?', ['web1']],
    ['[ops] Which kinds of proxy?', ['ssh', 'local']],
    ['[ops] Which local targets?', ['infra']],
  ]);
  const names = (project) => JSON.parse(fs.readFileSync(sessionFileOf(w, project), 'utf8')).targets.map((t) => `${t.kind}:${t.name}`);
  assert.deepEqual(names('shop'), ['ssh:web1']);
  assert.deepEqual(names('ops'), ['local:infra']);
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});

test('one project with --listen: kind flags work as before, and an unknown name stops it before the listener', async () => {
  const w = await world();
  const [port] = await freePorts(1);
  const run = startRun(['--project', 'ops', '--ssh', 'nope', '--listen', `127.0.0.1:${port}`], w, { process: ttyProcess() });
  assert.equal(await run.done, 1);
  assert.equal(run.proc.stderr.text, `${WARN_LINE}\nunknown ssh target "nope"; known ssh targets: web1\n`);
  assert.equal(run.proc.stdout.text, '');
  assert.equal(fs.existsSync(tokenPath(w.env)), false);
});

test('TLS: https lines and calls, an unreadable token replaced with --new-token, and the key file refused to a local target', async () => {
  const w = await world();
  const [port] = await freePorts(1);
  const { cert, key } = selfSigned('localhost');
  const certFile = path.join(w.base, 'cert.pem');
  const keyFile = path.join(w.base, 'proj-shop', 'listen-key.pem');
  fs.writeFileSync(certFile, cert);
  fs.writeFileSync(keyFile, key, { mode: 0o600 });
  fs.mkdirSync(listenDir(w.env), { recursive: true });
  fs.writeFileSync(tokenPath(w.env), 'not a token file');
  const run = startRun([
    '--project', 'shop', '--all', '--listen', `127.0.0.1:${port}`, '--tls-cert', certFile, '--tls-key', keyFile, '--new-token',
  ], w, { process: ttyProcess() });
  await listening(run);
  const [token] = tokensIn(run.proc.stdout.text);
  assert.deepEqual(ownLines(run.proc.stdout.text).filter((line) => line.startsWith('[listen]') || line.startsWith('claude mcp add --transport')), [
    `[listen] listening on 127.0.0.1:${port} (https)`,
    '[listen] a new token was made; it is shown only now',
    `claude mcp add --transport http ksproxy-shop https://127.0.0.1:${port}/p/shop/mcp --header "Authorization: Bearer ${token}"`,
  ]);
  assert.match(run.proc.stderr.text, rowRe('loc', 'SKIPPED', 'infra', `shop repo +${escaped(HOLDS)}`));
  const tls = { ca: cert, servername: 'localhost' };
  assert.equal(await callText(port, token, 'shop', 'ssh_exec', { server: 'web1', command: 'uptime' }, tls), 'exit code: 0\n--- stdout ---\nran web1 uptime');
  const recorded = JSON.parse(fs.readFileSync(sessionFileOf(w, 'shop'), 'utf8'));
  assert.deepEqual(recorded.targets.map((t) => t.name), ['web1', 'v1']);
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});

test('a listener that cannot start: its reason, every session stops, exit 1, and the running token stays as it is', async () => {
  const w = await world();
  const [port] = await freePorts(1);
  const blocker = net.createServer();
  await new Promise((resolve) => { blocker.listen(port, '127.0.0.1', resolve); });
  servers.push(blocker);
  newToken(w.env);
  const before = fs.readFileSync(tokenPath(w.env), 'utf8');
  const run = startRun(['--project', 'shop,ops', '--all', '--listen', `127.0.0.1:${port}`, '--new-token'], w, { process: ttyProcess() });
  assert.equal(await run.done, 1);
  assert.match(run.proc.stderr.text, new RegExp(`^\\[listen\\] cannot listen: listen EADDRINUSE: address already in use 127\\.0\\.0\\.1:${port}$`, 'm'));
  assert.ok(!run.proc.stdout.text.includes('cannot listen'), 'the failure is on stderr only');
  assert.match(run.proc.stderr.text, logLine('--', 'shop', 'CLOSING', ' +the listener could not start'));
  assert.match(run.proc.stderr.text, logLine('--', 'ops', 'CLOSING', ' +the listener could not start'));
  assert.equal(fs.readFileSync(tokenPath(w.env), 'utf8'), before);
  assert.equal(listenerTotal(run.proc), 0);
});

test('a token that cannot be made once the listener runs: the listener is closed again, exit 1', async () => {
  const w = await world();
  const [port] = await freePorts(1);
  // A folder where token.json goes: listen.json can still be claimed in listenDir, so the listener starts, and only
  // the token cannot be written.
  fs.mkdirSync(tokenPath(w.env), { recursive: true });
  const run = startRun(['--project', 'ops', '--all', '--listen', `127.0.0.1:${port}`, '--new-token'], w, { process: ttyProcess() });
  assert.equal(await run.done, 1);
  assert.match(run.proc.stdout.text, /^\[listen\] listening on .*\n/m);
  assert.match(run.proc.stderr.text, /^\[listen\] cannot listen: /m);
  assert.ok(!fs.existsSync(listenPath(w.env)));
  assert.match(run.proc.stderr.text, /CLOSING +the listener could not start$/m);
  await portFree(port);
});

test('a session whose start rejects: its error with its project, the others stop, exit 1', async () => {
  const w = await world();
  fs.mkdirSync(path.join(w.root, 'p'), { recursive: true });
  fs.writeFileSync(stateOf(w, 'ops'), '');
  const run = startRun(['--project', 'shop,ops', '--all'], w);
  assert.equal(await run.done, 1);
  assert.match(run.proc.stderr.text, /^\[ops\] ksproxy: ENOTDIR/m);
  assert.match(run.proc.stderr.text, logLine('--', 'shop', 'CLOSING', ' +another project stopped'));
  assert.equal(listenerTotal(run.proc), 0);
});

test('a project name that breaks the rule rejects before anything opens', async () => {
  const w = await world();
  const proc = fakeProcess();
  await assert.rejects(startMany({
    projects: ['Shop'], options: { all: true }, listen: [], newToken: false, tls: null,
  }, w.env, { process: proc }), { message: PROJECT_RULE });
  assert.equal(listenerTotal(proc), 0);
});

test('a stop that arrives as the last session gets ready: the listener never starts', async () => {
  const w = await world();
  const [port] = await freePorts(1);
  const proc = ttyProcess();
  proc.stdout.onWrite = (text) => {
    if (/ READY /.test(text)) proc.emit('SIGINT');
  };
  const run = startRun(['--project', 'ops', '--all', '--listen', `127.0.0.1:${port}`], w, { process: proc });
  assert.equal(await run.done, 0);
  assert.match(proc.stderr.text, /CLOSING +Ctrl-C$/m);
  assert.deepEqual(ownLines(proc.stdout.text).filter((line) => line.startsWith('[listen]')), []);
  assert.equal(fs.existsSync(tokenPath(w.env)), false);
  assert.equal(fs.existsSync(listenPath(w.env)), false);
});

test('stdout not a terminal: a token revoked while the sessions open stops the start, and a typed new-token changes nothing', async () => {
  const w = await world();
  const [port] = await freePorts(1);
  const notShown = '[listen] a new token is shown only on a terminal\n';
  newToken(w.env);
  // The token is revoked as the last session gets ready, after the pre-checks: the listener starts, needs a new token,
  // makes none, and is closed again.
  const proc = fakeProcess();
  proc.stdout.onWrite = (text) => {
    if (/ READY /.test(text)) revokeToken(w.env);
  };
  const run = startRun(['--project', 'ops', '--all', '--listen', `127.0.0.1:${port}`], w, { process: proc });
  assert.equal(await run.done, 1);
  assert.ok(proc.stderr.text.includes(notShown), proc.stderr.text);
  assert.match(proc.stderr.text, /CLOSING +the listener could not start$/m);
  assert.equal(tokenState(w.env).state, 'revoked', 'no new token was made');
  assert.ok(!proc.stdout.text.includes('Bearer') && !proc.stdout.text.includes('shown only'), proc.stdout.text);
  assert.equal(fs.existsSync(listenPath(w.env)), false);
  await portFree(port);
  assert.equal(listenerTotal(proc), 0);

  // stdin is a terminal and stdout is not: a typed new-token says so on stderr, and the token stays.
  const token = newToken(w.env);
  const before = fs.readFileSync(tokenPath(w.env), 'utf8');
  const stdin = new PassThrough();
  stdin.isTTY = true;
  const typed = startRun(['--project', 'ops', '--all', '--listen', `127.0.0.1:${port}`], w, { process: fakeProcess({ stdin }) });
  await listening(typed);
  stdin.write('new-token\n');
  await waitFor(() => typed.proc.stderr.text.includes(notShown), 5000, 'the refusal');
  assert.equal(fs.readFileSync(tokenPath(w.env), 'utf8'), before);
  assert.ok(!typed.proc.stdout.text.includes('Bearer'));
  assert.equal((await rpc(port, token, PING, { target: '/p/ops/mcp' })).status, 200);
  typed.proc.emit('SIGINT');
  assert.equal(await typed.done, 0);
});

test('an error of the real output reaches every session, and so does a fatal error', async () => {
  const w = await world();
  const run = startRun(['--project', 'shop,ops', '--all'], w);
  await allReady(run, ['shop', 'ops']);
  run.proc.stdout.emit('error', new Error('EPIPE'));
  assert.equal(await run.done, 1);
  assert.match(run.proc.stderr.text, logLine('--', 'shop', 'CLOSING', ' +output closed'));
  assert.match(run.proc.stderr.text, logLine('--', 'ops', 'CLOSING', ' +output closed'));

  const fatal = startRun(['--project', 'shop,ops', '--all'], w);
  await allReady(fatal, ['shop', 'ops']);
  fatal.proc.emit('uncaughtException', new Error('boom'));
  assert.equal(await fatal.done, 1);
  assert.match(fatal.proc.stderr.text, logLine('--', 'shop', 'CLOSING', ' +error: boom'));
  assert.match(fatal.proc.stderr.text, logLine('--', 'ops', 'CLOSING', ' +error: boom'));
  assert.equal(listenerTotal(fatal.proc), 0);
});

test('the real program: two projects and the listener in one process, a call over HTTP, SIGINT stops all with 0', async () => {
  const w = await world({ withVault: false });
  const [port] = await freePorts(1);
  // Its output is a pipe, not a terminal: it shows no new token, so the token is made before.
  const token = newToken(w.env);
  const child = spawn(process.execPath, [BIN, 'start', '--project', 'shop,ops', '--all', '--listen', `127.0.0.1:${port}`], {
    env: w.env, stdio: ['ignore', 'pipe', 'pipe'],
  });
  children.add(child);
  const out = { stdout: '', stderr: '' };
  child.stdout.on('data', (chunk) => { out.stdout += chunk; });
  child.stderr.on('data', (chunk) => { out.stderr += chunk; });
  const exited = new Promise((resolve) => { child.on('close', (code) => resolve(code)); });
  await waitFor(() => out.stdout.includes(`[listen] ops: http://127.0.0.1:${port}/p/ops/mcp`), 20000, 'the listener lines');
  assert.equal(await callText(port, token, 'ops', 'ssh_exec', { server: 'web1', command: 'cat ops' }), 'exit code: 0\n--- stdout ---\nran web1 cat ops');
  child.kill('SIGINT');
  assert.equal(await exited, 0);
  children.delete(child);
  // Every line of stderr belongs to a project: a log line names it, and every other line has its prefix.
  // The table of the opening part has no time and no prefix: its rows name the project in the name column.
  // The one WARN line of the start has neither: it is said once.
  assert.equal(count(out.stderr, WARN_LINE), 1, 'the WARN line is said once');
  assert.equal(count(out.stdout, WARN_LINE), 0);
  for (const line of linesOf(out.stderr).filter((l) => l !== WARN_LINE)) assert.match(line, /^(?:\[(?:shop|ops)\] |\d\d:\d\d:\d\d {2}\S+ +(?:shop|ops)(?:\/\S+)? |KIND {2}STATUS |\d+ targets?: |\w+ +(?:OPENING|UP|SKIPPED|WARN|REVIEW) +(?:shop|ops)\/\S+)/);
  assert.match(out.stderr, logLine('--', 'shop', 'CLOSING', ' +Ctrl-C'));
  assert.equal(fs.existsSync(listenPath(w.env)), false);
});

// --all-projects: the default inventory, when there is one, and every project of the folder projects/.

const SSH_FAIL_KEY = ['KSPROXY', 'FAKE', 'SSH', 'FAIL', 'HOST'].join('_');
const SSH_WAIT_KEY = ['KSPROXY', 'FAKE', 'SSH', 'MASTER', 'WAIT'].join('_');
const SSH_PID_KEY = ['KSPROXY', 'FAKE', 'SSH', 'PID', 'LOG'].join('_');
const SSH_ENV_LOG_KEY = ['KSPROXY', 'FAKE', 'SSH', 'ENV', 'LOG'].join('_');
const NOTHING = 'no project has anything to open';
const EVERY_RUNNING = 'every project is already running';
const leftOut = (name) => `[${name}] nothing to open: left out`;
const skipped = (name) => `[${name}] already running (pid ${process.pid}): skipped`;
const defaultFile = (w) => path.join(w.env[CONFIG_KEY], 'inventory.json');
// The lines of a project on stderr: those with its prefix, and its log lines, whose name column names it.
const linesWith = (run, name) => linesOf(run.proc.stderr.text)
  .filter((line) => line.startsWith(tag(name)) || new RegExp(`^\\d\\d:\\d\\d:\\d\\d  \\S+ +${name}(?:/\\S+)? `).test(line));

// A world where the only target of ops is an ssh server that cannot be reached.
async function worldWithoutOps() {
  const w = await world({ withVault: false });
  w.env[SSH_FAIL_KEY] = 'web1.ops.example';
  writeInventory(w, 'ops', { ssh: [{ name: 'web1', host: 'web1.ops.example', allow: ['uptime'] }] });
  return w;
}

// The session file of a project, as another ksproxy start that is running has written it.
function runningElsewhere(w, project) {
  const file = sessionFileOf(w, project);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  writeSession(path.dirname(file), { version: 1, pid: process.pid, targets: [] });
  return file;
}

const filesIn = (w, project, folder) => {
  const dir = path.join(stateOf(w, project), folder);
  return fs.existsSync(dir) ? fs.readdirSync(dir) : [];
};
// A project that was left out: its session folder and its socket folder are empty.
const assertNothingLeft = (w, project) => assert.deepEqual([filesIn(w, project, 'session'), filesIn(w, project, 's')], [[], []]);
// A project that was ready and stopped: no session file and no socket. The files for its agent stay until the next start.
const assertStopped = (w, project) => {
  assert.ok(!filesIn(w, project, 'session').includes('session.json'));
  assert.deepEqual(filesIn(w, project, 's'), []);
};

const entryLine = (run) => waitFor(() => run.proc.stdout.text.includes(`${ADD_EVERY}\n`), 20000, 'the line of the one entry');

test('--all-projects opens the default and every project by name, whatever project the environment names, and says the one entry once', async () => {
  const w = await world();
  w.env[PROJECT_KEY] = 'ops';
  const run = startRun(['--all-projects', '--all'], w);
  await entryLine(run);
  for (const project of [null, 'shop', 'ops']) {
    assert.equal(JSON.parse(fs.readFileSync(sessionFileOf(w, project), 'utf8')).project, project ?? undefined);
  }
  assert.deepEqual(ownLines(run.proc.stdout.text), [ADD_EVERY]);
  assert.deepEqual(ownLines(run.proc.stderr.text), [WARN_LINE]);
  // The sessions of the projects print no hint of their own.
  assert.equal(run.proc.stdout.text.split('mcp-template').length, 2);
  // It comes after the lines of every project.
  const lines = linesOf(run.proc.stdout.text);
  for (const name of ['default', 'shop', 'ops']) {
    const last = lines.findLastIndex((line) => (line.startsWith(tag(name)) && line.includes('Leave this running'))
      || logLine('--', name, 'READY', ' .*').test(line));
    assert.ok(last !== -1 && last < lines.indexOf(ADD_EVERY), name);
  }
  // The files of a session name their own project only.
  for (const name of ['mcp.json', 'AGENT.md']) {
    assert.ok(!fs.readFileSync(path.join(stateOf(w, 'shop'), 'session', name), 'utf8').includes('--all-projects'), name);
  }
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  for (const project of [null, 'shop', 'ops']) assertStopped(w, project);
  assert.equal(listenerTotal(run.proc), 0);
});

test('--all-projects with one project: its prefix is shown, its name in the log lines, and the hint for every project is said once', async () => {
  const w = await world({ withVault: false });
  fs.rmSync(defaultFile(w));
  fs.rmSync(path.join(w.env[CONFIG_KEY], 'projects', 'ops.json'));
  // projects/default.json is no project, and a file whose name breaks the rule is none either.
  writeInventory(w, 'default', inventoryOf(w, 'old', false));
  writeInventory(w, '-old', inventoryOf(w, 'old', false));
  const run = startRun(['--all-projects', '--all'], w);
  await allReady(run, ['shop']);
  run.proc.emit('SIGTERM');
  assert.equal(await run.done, 0);
  const lines = linesOf(run.proc.stdout.text + run.proc.stderr.text);
  assert.equal(count(run.proc.stderr.text, WARN_LINE), 1, 'the WARN line is said once, on stderr');
  for (const line of lines.filter((l) => l !== WARN_LINE)) assert.match(line, /^(?:\[shop\] |\d\d:\d\d:\d\d {2}\S+ +shop(?:\/\S+)? |Connect your agent \(once\): |KIND {2}STATUS |\d+ targets?: |\w+ +(?:OPENING|UP|SKIPPED|WARN|REVIEW) +shop\/\S+)/);
  assert.ok(lines.some((line) => logLine('--', 'shop', 'READY', ' .*').test(line)) && lines.some((line) => line.startsWith('[shop] Leave this running')));
  // The hint of --all-projects is given also when only one project opened (the others may come back).
  assert.equal(run.proc.stdout.text.split('--all-projects').length, 2);
});

test('a list of projects says the one entry too, once, and one project does not', async () => {
  const w = await world({ withVault: false });
  const run = startRun(['--project', 'shop,ops', '--all'], w);
  await entryLine(run);
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  assert.deepEqual(ownLines(run.proc.stdout.text), [ADD_EVERY]);

  const [port] = await freePorts(1);
  newToken(w.env);
  const one = startRun(['--project', 'shop', '--all', '--listen', `127.0.0.1:${port}`], w);
  await listening(one);
  one.proc.emit('SIGINT');
  assert.equal(await one.done, 0);
  assert.ok(!one.proc.stdout.text.includes('--all-projects'));
});

test('--all-projects skips a project that runs, with its line, loads nothing of it, and opens and serves the others', async () => {
  const w = await world({ withVault: false });
  // The inventory of a project that runs is not loaded: one that is JSON but not valid changes nothing for the others.
  writeInventory(w, 'ops', { ssh: [{ name: 'web1' }] });
  const file = runningElsewhere(w, 'ops');
  const before = fs.readFileSync(file, 'utf8');
  const [port] = await freePorts(1);
  const at = `127.0.0.1:${port}`;
  const run = startRun(['--all-projects', '--all', '--listen', at], w, { process: ttyProcess() });
  await listening(run);
  const [token] = tokensIn(run.proc.stdout.text);
  assert.ok(run.proc.stderr.text.startsWith(`${WARN_LINE}\n${skipped('ops')}\n`), run.proc.stderr.text);
  assert.equal(count(run.proc.stderr.text, WARN_LINE), 1);
  assert.deepEqual(linesWith(run, 'ops'), [skipped('ops')]);
  assert.deepEqual(ownLines(run.proc.stdout.text), [
    ADD_EVERY,
    `[listen] listening on ${at} (http)`,
    '[listen] a new token was made; it is shown only now',
    `claude mcp add --transport http ksproxy-default http://${at}/mcp --header "Authorization: Bearer ${token}"`,
    `claude mcp add --transport http ksproxy-shop http://${at}/p/shop/mcp --header "Authorization: Bearer ${token}"`,
  ]);
  assert.equal((await rpc(port, token, PING, { target: '/p/shop/mcp' })).status, 200);
  assert.equal((await rpc(port, token, PING)).status, 200, 'the default');
  assert.equal((await rpc(port, token, PING, { target: '/p/ops/mcp' })).status, 404, 'a project that another start runs');
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0, 'a project that was skipped does not change the exit code');
  assert.equal(fs.readFileSync(file, 'utf8'), before, 'the session of ops is not touched');
});

test('--all-projects: an inventory of a running project that is not JSON stops nobody, but no local target and no target with a port of the others opens', async () => {
  const w = await world({ withVault: false });
  const file = path.join(w.env[CONFIG_KEY], 'projects', 'ops.json');
  fs.writeFileSync(file, '{ not JSON');
  runningElsewhere(w, 'ops');
  const [proxyPort] = await freePorts(1);
  writeInventory(w, 'shop', {
    ...inventoryOf(w, 'shop', false),
    kubernetes: [{
      name: 'lab', kubeconfig: w.kubeconfig, proxyPort, allow: ['get ...'],
    }],
  });
  // What start skips of shop, from the lines of its log: the last run only, as the log goes on from run to run.
  const skippedOf = () => linesOf(fs.readFileSync(path.join(stateOf(w, 'shop'), 'logs', 'audit.log'), 'utf8')).map((line) => JSON.parse(line))
    .filter((entry) => entry.event === 'target_skipped').map((entry) => `${entry.target} ${entry.message}`).slice(-2);
  const names = () => JSON.parse(fs.readFileSync(sessionFileOf(w, 'shop'), 'utf8')).targets.map((t) => t.name);
  const protects = [`lab cannot read ${file} to check its ports`, `infra cannot read ${file} to protect the files it names`];
  const run = startRun(['--all-projects', '--all'], w);
  await entryLine(run);
  assert.deepEqual(linesWith(run, 'ops'), [skipped('ops')]);
  assert.deepEqual(skippedOf(), protects);
  assert.deepEqual(names(), ['web1'], 'the ssh target opens');
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);

  // The same protection as in a list that does not name ops.
  const list = startRun(['--project', 'default,shop', '--all'], w);
  await entryLine(list);
  assert.deepEqual(skippedOf(), protects);
  assert.deepEqual(names(), ['web1']);
  list.proc.emit('SIGINT');
  assert.equal(await list.done, 0);
});

test('--all-projects with every project running: a line for each, one that says so, exit 1, and nothing opens', async () => {
  const w = await world({ withVault: false });
  for (const project of [null, 'shop', 'ops']) runningElsewhere(w, project);
  const [port] = await freePorts(1);
  const run = startRun(['--all-projects', '--all', '--listen', `127.0.0.1:${port}`, '--new-token'], w, { process: ttyProcess() });
  assert.equal(await run.done, 1);
  assert.deepEqual(linesOf(run.proc.stderr.text), [WARN_LINE, skipped('default'), skipped('ops'), skipped('shop'), EVERY_RUNNING]);
  assert.equal(run.proc.stdout.text, '');
  for (const project of [null, 'shop', 'ops']) assert.equal(fs.existsSync(path.join(stateOf(w, project), 's')), false);
  assert.equal(fs.existsSync(tokenPath(w.env)), false);
  assert.equal(listenerTotal(run.proc), 0);
});

test('--all-projects: a wrong inventory of a project that does not run stops the start before anything opens, with the name of the project', async () => {
  const w = await world({ withVault: false });
  runningElsewhere(w, 'shop');
  writeInventory(w, 'ops', { ssh: [{ name: 'web1' }] });
  // The text of the same inventory in a list, which names no project.
  const list = startRun(['--project', 'default,ops', '--all'], w);
  assert.equal(await list.done, 1);
  const [warn, wrong, ...more] = linesOf(list.proc.stderr.text);
  assert.equal(warn, WARN_LINE);
  assert.match(wrong, /ssh.*host/);
  assert.deepEqual(more, []);
  const run = startRun(['--all-projects', '--all'], w);
  assert.equal(await run.done, 1);
  assert.deepEqual(linesOf(run.proc.stderr.text), [WARN_LINE, skipped('shop'), `[ops] ${wrong}`]);
  assert.equal(run.proc.stdout.text, '');
  for (const project of [null, 'ops']) assert.equal(fs.existsSync(path.join(stateOf(w, project), 's')), false);
  // The default inventory has its name too, and is the first that is looked at.
  fs.writeFileSync(defaultFile(w), JSON.stringify({ ssh: [{ name: 'web1' }] }));
  const first = startRun(['--all-projects', '--all'], w);
  assert.equal(await first.done, 1);
  assert.deepEqual(linesOf(first.proc.stderr.text), [WARN_LINE, skipped('shop'), `[default] ${wrong}`]);
});

test('--all-projects needs --all without a terminal, also when one project is left', async () => {
  const w = await world({ withVault: false });
  const needs = 'several projects need --all when not running in a terminal';
  const both = startRun(['--all-projects'], w);
  assert.equal(await both.done, 1);
  assert.deepEqual(linesOf(both.proc.stderr.text), [WARN_LINE, needs]);
  for (const project of [null, 'shop']) runningElsewhere(w, project);
  const one = startRun(['--all-projects'], w);
  assert.equal(await one.done, 1);
  assert.deepEqual(linesOf(one.proc.stderr.text), [WARN_LINE, skipped('default'), skipped('shop'), needs]);
});

test('--all-projects leaves out a project without any target before anything opens, its extra CA files too, and serves the others', async () => {
  const w = await world({ withVault: false });
  writeInventory(w, 'ops', { ssh: [], extraCaFiles: [path.join(w.base, 'gone.pem')] });
  const [port] = await freePorts(1);
  const token = newToken(w.env);
  const run = startRun(['--all-projects', '--all', '--listen', `127.0.0.1:${port}`], w);
  await listening(run);
  await waitFor(() => run.proc.stdout.text.includes('/p/shop/mcp\n'), 5000, 'the addresses');
  assert.ok(run.proc.stderr.text.startsWith(`${WARN_LINE}\n${leftOut('ops')}\n`), run.proc.stderr.text);
  assert.deepEqual(linesWith(run, 'ops'), [leftOut('ops')]);
  assert.equal(fs.existsSync(stateOf(w, 'ops')), false, 'nothing is made for ops');
  assert.deepEqual(ownLines(run.proc.stdout.text).filter((line) => /^\[listen\] [a-z]+: /.test(line)), [
    `[listen] default: http://127.0.0.1:${port}/mcp`, `[listen] shop: http://127.0.0.1:${port}/p/shop/mcp`,
  ]);
  assert.equal((await rpc(port, token, PING, { target: '/p/ops/mcp' })).status, 404);
  assert.equal((await rpc(port, token, PING, { target: '/p/shop/mcp' })).status, 200);
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);

  // With a list the same project stops the start, as before.
  writeInventory(w, 'ops', { ssh: [] });
  const list = startRun(['--project', 'shop,ops', '--all'], w);
  assert.equal(await list.done, 1);
  assert.deepEqual(linesWith(list, 'ops'), ['[ops] nothing selected']);
  assert.match(list.proc.stderr.text, logLine('--', 'shop', 'CLOSING', ' +another project stopped'));
  assert.ok(!list.proc.stdout.text.includes('--all-projects'));
});

test('--all-projects leaves out a project whose only target cannot open: the others are up, stay up and are served', async () => {
  const w = await worldWithoutOps();
  const [port] = await freePorts(1);
  const run = startRun(['--all-projects', '--all', '--listen', `127.0.0.1:${port}`], w, { process: ttyProcess() });
  await listening(run);
  const [token] = tokensIn(run.proc.stdout.text);
  const own = linesWith(run, 'ops');
  assert.match(run.proc.stderr.text, rowRe('ssh', 'OPENING', 'ops/web1'));
  assert.match(run.proc.stderr.text, rowRe('ssh', 'SKIPPED', 'ops/web1', 'ssh exited with code 255'));
  assert.deepEqual(openingsOf(auditOf(w, 'ops'), 'web1'), ['web1.ops.example']);
  assert.deepEqual(own, ['[ops] nothing could be opened', leftOut('ops')]);
  assertNothingLeft(w, 'ops');
  // The line of the one entry, the listener and the token name the projects that opened.
  assert.deepEqual(ownLines(run.proc.stdout.text), [
    ADD_EVERY,
    `[listen] listening on 127.0.0.1:${port} (http)`,
    '[listen] a new token was made; it is shown only now',
    `claude mcp add --transport http ksproxy-default http://127.0.0.1:${port}/mcp --header "Authorization: Bearer ${token}"`,
    `claude mcp add --transport http ksproxy-shop http://127.0.0.1:${port}/p/shop/mcp --header "Authorization: Bearer ${token}"`,
  ]);
  assert.equal((await rpc(port, token, PING, { target: '/p/ops/mcp' })).status, 404);
  assert.equal(await callText(port, token, 'shop', 'ssh_exec', { server: 'web1', command: 'cat shop' }), 'exit code: 0\n--- stdout ---\nran web1 cat shop');

  // ops can be started by itself while this start runs.
  delete w.env[SSH_FAIL_KEY];
  const alone = startRun(['--project', 'ops', '--all'], w);
  await allReady(alone, ['']);
  alone.proc.emit('SIGINT');
  assert.equal(await alone.done, 0);

  assert.ok(!run.proc.stderr.text.includes('CLOSING'), 'the others stayed up');
  assert.equal((await rpc(port, token, PING, { target: '/p/shop/mcp' })).status, 200);
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0, 'a project that was left out does not change the exit code');
  assert.equal(listenerTotal(run.proc), 0);
});

test('--all-projects with a token that exists: no address is printed for a project that was left out after its open failed', async () => {
  const w = await worldWithoutOps();
  const [port] = await freePorts(1);
  newToken(w.env);
  const run = startRun(['--all-projects', '--all', '--listen', `127.0.0.1:${port}`], w);
  await waitFor(() => run.proc.stdout.text.includes('/p/shop/mcp\n'), 20000, 'the addresses');
  assert.ok(run.proc.stderr.text.includes(`[ops] nothing could be opened\n${leftOut('ops')}\n`), run.proc.stderr.text);
  const { record } = tokenState(w.env);
  assert.deepEqual(ownLines(run.proc.stdout.text), [
    ADD_EVERY,
    `[listen] listening on 127.0.0.1:${port} (http)`,
    `[listen] token from ${record.created.slice(0, 10)}, expires ${record.expires.slice(0, 10)}`,
    `[listen] default: http://127.0.0.1:${port}/mcp`,
    `[listen] shop: http://127.0.0.1:${port}/p/shop/mcp`,
  ]);
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});

test('--all-projects: the environment that the listener serves with has no credential variable of a project without any target either', async () => {
  const w = await world();
  const log = path.join(w.base, 'ssh-env.log');
  Object.assign(w.env, { [SSH_ENV_LOG_KEY]: log, [REVIEW_VAR]: 'a-made-up-review-key' });
  writeInventory(w, 'ops', { ssh: [], reviewers: { r1: { baseUrl: 'https://review.ops.example/v1', model: 'test-model', keyEnv: REVIEW_VAR } } });
  const [port] = await freePorts(1);
  const token = newToken(w.env);
  const run = startRun(['--all-projects', '--all', '--listen', `127.0.0.1:${port}`], w);
  await listening(run);
  assert.deepEqual(linesWith(run, 'ops'), [leftOut('ops')]);
  // From here on only the listener starts an ssh, the health check of start comes once a minute: list_targets asks the
  // shared connection of web1 whether it is up, with the environment that the listener serves shop with.
  fs.rmSync(log);
  const listed = JSON.parse(await callText(port, token, 'shop', 'list_targets', {}));
  assert.deepEqual(listed.targets.map((t) => [t.name, t.state]), [['web1', 'up'], ['infra', 'up'], ['v1', 'up']]);
  const seen = linesOf(fs.readFileSync(log, 'utf8')).map((line) => JSON.parse(line));
  assert.ok(seen.length > 0 && seen.every(({ argv }) => argv.includes('check')), JSON.stringify(seen.map(({ argv }) => argv)));
  for (const { env } of seen) {
    assert.equal(env[SSH_ENV_LOG_KEY], log, 'the variables that hold no credential are there');
    assert.deepEqual([VAULT_VAR, REVIEW_VAR].filter((name) => Object.hasOwn(env, name)), []);
  }
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});

test('--all-projects with nothing to open anywhere: a line for each project, one that says so, exit 1, no listener and no token', async () => {
  const w = await worldWithoutOps();
  fs.rmSync(defaultFile(w));
  const [port] = await freePorts(1);
  const none = async () => {
    const run = startRun(['--all-projects', '--all', '--listen', `127.0.0.1:${port}`], w, { process: ttyProcess() });
    assert.equal(await run.done, 1);
    assert.equal(run.proc.stdout.text, '');
    assert.equal(fs.existsSync(tokenPath(w.env)), false);
    assert.equal(fs.existsSync(listenPath(w.env)), false);
    assert.equal(listenerTotal(run.proc), 0);
    await portFree(port);
    return linesOf(run.proc.stderr.text);
  };
  // No inventory has a target.
  for (const who of ['shop', 'ops']) writeInventory(w, who, {});
  assert.deepEqual(await none(), [WARN_LINE, leftOut('ops'), leftOut('shop'), NOTHING]);
  assert.equal(fs.existsSync(path.join(w.root, 'p')), false, 'nothing was made');

  // No target of any project opens.
  for (const who of ['shop', 'ops']) writeInventory(w, who, { ssh: [{ name: 'web1', host: 'web1.ops.example', allow: ['uptime'] }] });
  const lines = await none();
  assert.equal(lines.at(-1), NOTHING);
  assert.equal(lines[0], WARN_LINE);
  assert.equal(count(lines.join('\n'), WARN_LINE), 1);
  for (const who of ['shop', 'ops']) {
    assert.equal(lines.filter((line) => line === leftOut(who)).length, 1);
    assertNothingLeft(w, who);
  }
});

test('--all-projects: once every project that is left is ready, one that ends stops all', async () => {
  const w = await worldWithoutOps();
  const proc = fakeProcess();
  proc.stdout.onWrite = (text) => {
    if (logLine('ssh', 'shop/web1', '\\S+', '.*cat boom').test(text)) throw new Error('the terminal is gone');
  };
  const run = startRun(['--all-projects', '--all'], w, { process: proc });
  await entryLine(run);
  assert.ok(proc.stderr.text.includes(leftOut('ops')));
  await callTool('ssh_exec', { server: 'web1', command: 'cat boom' }, withProject(w.env, 'shop'));
  assert.equal(await run.done, 1);
  assert.match(proc.stderr.text, logLine('--', 'shop', 'CLOSING', ' +output closed'));
  assert.match(proc.stderr.text, logLine('--', 'default', 'CLOSING', ' +another project stopped'));
});

test('--all-projects: a project that fails after a target opened and before it is ready stops all, as with a list', async () => {
  const w = await world({ withVault: false });
  const proc = fakeProcess();
  // A folder that is not empty where mcp.json goes: the targets open, then the session folder cannot be written.
  proc.stderr.onWrite = (text) => {
    if (/^\w+ +UP +ops\/\S+/m.test(text)) fs.mkdirSync(path.join(stateOf(w, 'ops'), 'session', 'mcp.json', 'x'), { recursive: true });
  };
  const run = startRun(['--all-projects', '--all'], w, { process: proc });
  assert.equal(await run.done, 1);
  assert.match(proc.stderr.text, logLine('--', 'ops', 'CLOSING', ' +error: E.*'));
  assert.match(proc.stderr.text, logLine('--', 'shop', 'CLOSING', ' +another project stopped'));
  assert.ok(!proc.stderr.text.includes('left out'), proc.stderr.text);
  assert.ok(!proc.stdout.text.includes(ADD_EVERY));
});

test('--all-projects: a start that rejects before any target opened is left out after its error, the others go on', async () => {
  const w = await world({ withVault: false });
  fs.mkdirSync(path.join(w.root, 'p'), { recursive: true });
  fs.writeFileSync(stateOf(w, 'ops'), '');
  const run = startRun(['--all-projects', '--all'], w);
  await entryLine(run);
  const own = linesWith(run, 'ops');
  assert.match(own[0], /^\[ops\] ksproxy: ENOTDIR/);
  assert.deepEqual(own.slice(1), [leftOut('ops')]);
  assert.ok(!run.proc.stderr.text.includes('CLOSING'));
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});

// A stand-in terminal and the picker that gives these answers, one after the other, and notes what it was asked.
function picking(answers) {
  const asked = [];
  return {
    asked,
    process: fakeProcess({ stdin: { isTTY: true } }),
    checkbox: async (request) => {
      asked.push(request.title);
      return answers.shift();
    },
  };
}

test('--all-projects: the picker once per project, one with nothing picked is left out, and a cancelled picker stops the start', async () => {
  const w = await world({ withVault: false });
  // default has one kind, so one question: nothing. ops: ssh, then nothing. shop: local, then infra.
  const one = picking([[], [0], [], [1], [0]]);
  const run = startRun(['--all-projects'], w, one);
  await allReady(run, ['shop']);
  assert.deepEqual(one.asked, [
    '[default] Which ssh targets?', '[ops] Which kinds of proxy?', '[ops] Which ssh targets?', '[shop] Which kinds of proxy?',
    '[shop] Which local targets?',
  ]);
  assert.ok(run.proc.stderr.text.startsWith(`${WARN_LINE}\n${leftOut('default')}\n${leftOut('ops')}\n`), run.proc.stderr.text);
  assert.deepEqual(JSON.parse(fs.readFileSync(sessionFileOf(w, 'shop'), 'utf8')).targets.map((t) => t.name), ['infra']);
  assert.equal(fs.existsSync(stateOf(w, 'ops')), false);
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  // The hint for every project is said once a project opened, also when it is the only one left.
  assert.equal(run.proc.stdout.text.split('--all-projects').length, 2, 'one project opened');

  const none = startRun(['--all-projects'], w, picking([[], [], []]));
  assert.equal(await none.done, 1);
  assert.deepEqual(linesOf(none.proc.stderr.text), [WARN_LINE, leftOut('default'), leftOut('ops'), leftOut('shop'), NOTHING]);

  // q, Esc, Ctrl-C, a signal or the end of the input cancel the picker: no other project is asked about.
  const cancelled = picking([[0], null]);
  const stopped = startRun(['--all-projects'], w, cancelled);
  assert.equal(await stopped.done, 1);
  assert.deepEqual(linesOf(stopped.proc.stderr.text), [WARN_LINE, '[ops] nothing selected']);
  assert.deepEqual(cancelled.asked, ['[default] Which ssh targets?', '[ops] Which kinds of proxy?']);
  // In a list nothing picked stops the start too, as before.
  const list = startRun(['--project', 'shop,ops'], w, picking([[0], [0], []]));
  assert.equal(await list.done, 1);
  assert.deepEqual(linesOf(list.proc.stderr.text), [WARN_LINE, '[ops] nothing selected']);
  assert.equal(fs.existsSync(path.join(w.root, 's')), false, 'nothing opened');
});

test('--all-projects: a project that another start opened meanwhile is left out, and its session is not touched', async () => {
  const w = await world({ withVault: false });
  let file;
  const run = startRun(['--all-projects'], w, {
    process: fakeProcess({ stdin: { isTTY: true } }),
    // The questions about shop come last: ops was picked already, and runs elsewhere from then on.
    checkbox: async ({ title }) => {
      if (title.startsWith('[shop]')) file ??= runningElsewhere(w, 'ops');
      return [0];
    },
  });
  await entryLine(run);
  assert.deepEqual(linesWith(run, 'ops'), [
    `[ops] a session is already running (pid ${process.pid}); stop it with Ctrl-C in its terminal`, leftOut('ops'),
  ]);
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  assert.ok(fs.existsSync(file), 'the session of the other start is left');
});

test('--all-projects: Ctrl-C while one project still opens ends every project with 0, and none is left out', async () => {
  const w = await world({ withVault: false });
  fs.rmSync(defaultFile(w));
  const wait = path.join(w.base, 'ssh-waits');
  fs.writeFileSync(wait, '');
  Object.assign(w.env, { [SSH_WAIT_KEY]: wait, [SSH_PID_KEY]: path.join(w.base, 'pids') });
  writeInventory(w, 'shop', { local: inventoryOf(w, 'shop', false).local });
  writeInventory(w, 'ops', { ssh: [{ name: 'web1', host: 'web1.ops.example', allow: ['uptime'] }] });
  const [port] = await freePorts(1);
  const run = startRun(['--all-projects', '--all', '--listen', `127.0.0.1:${port}`], w, { process: ttyProcess() });
  // shop opened its target and has its session; its last lines wait until ops has opened too.
  await waitFor(() => fs.existsSync(sessionFileOf(w, 'shop')), 20000, 'the session of shop');
  await waitFor(() => fs.existsSync(w.env[SSH_PID_KEY]), 10000, 'the ssh of ops to wait');
  const [pid] = linesOf(fs.readFileSync(w.env[SSH_PID_KEY], 'utf8')).map(Number);
  assert.ok(alive(pid), 'ops is still opening');
  run.proc.emit('SIGINT');
  fs.rmSync(wait);
  assert.equal(await run.done, 0);
  for (const name of ['shop', 'ops']) assert.match(run.proc.stderr.text, logLine('--', name, 'CLOSING', ' +Ctrl-C'));
  assert.ok(!run.proc.stderr.text.includes('left out'), run.proc.stderr.text);
  assert.deepEqual(ownLines(run.proc.stdout.text), [], 'no line for one entry and no listener');
  assert.equal(fs.existsSync(tokenPath(w.env)), false);
  assertStopped(w, 'shop');
  assertNothingLeft(w, 'ops');
  await waitFor(() => !alive(pid), 10000, 'the ssh of ops to end');
  assert.equal(listenerTotal(run.proc), 0);
});

test('the name column is as wide as the longest chosen target of the projects that start, not of one that runs, is left out or is not chosen', async () => {
  const w = await world({ withVault: false });
  // Each project has a local target with a name of 20 characters beside web1 and infra.
  const long = 'a-name-of-20-letters';
  for (const who of ['shop', 'ops']) {
    const { ssh, local } = inventoryOf(w, who, false);
    writeInventory(w, who, { ssh, local: [...local, { ...local[0], name: long }] });
  }
  // The width that every log line of a run has, from the place of the status: 18 characters stand beside the name.
  const widthOf = async (args, host) => {
    const run = startRun(args, w, host);
    await waitFor(() => / READY /.test(run.proc.stdout.text), 20000, 'the READY line');
    run.proc.emit('SIGINT');
    assert.equal(await run.done, 0);
    const lines = logLines(run.proc.stdout.text + run.proc.stderr.text);
    assert.ok(lines.length >= 3, lines.join('\n'));
    const widths = new Set(lines.map((line) => line.search(/ (?:OPENING|UP|WARN|READY|CLOSING|CLOSED)(?: |$)/) + 1 - 18));
    // The NAME column of the table of the opening part is as wide.
    const header = run.proc.stderr.text.match(/^KIND {2}STATUS {3}(NAME +)(?:DESCRIPTION|ALLOWED)/m);
    assert.ok(header !== null, run.proc.stderr.text);
    const tableWidth = header[1].length - 2;
    assert.equal(widths.size, 1, `${[...widths]}\n${lines.join('\n')}`);
    const [width] = widths;
    // A log line has at least 10 characters for the name; the table is as wide as its longest name, and never wider.
    if (width > 10) assert.equal(tableWidth, width, run.proc.stderr.text);
    else assert.ok(tableWidth <= 10, run.proc.stderr.text);
    return width;
  };
  const [port] = await freePorts(1);
  newToken(w.env);
  const listen = ['--listen', `127.0.0.1:${port}`];
  assert.equal(await widthOf(['--project', 'shop,ops', '--all']), `shop/${long}`.length);
  // One project with --listen: kind flags choose the names, without the project.
  assert.equal(await widthOf(['--project', 'ops', '--local', long, ...listen]), long.length);
  assert.equal(await widthOf(['--project', 'ops', '--ssh', 'web1', ...listen]), 10);
  // One project without it: start sets the names itself.
  assert.equal(await widthOf(['--project', 'ops', '--local', long]), long.length);
  assert.equal(await widthOf(['--project', 'ops', '--ssh', 'web1']), 10);
  // The picker: default/web1 is left out as nothing is picked, and web1 alone is picked of ops and of shop.
  assert.equal(await widthOf(['--all-projects'], picking([[], [0], [0], [0], [0]])), 10);
  assert.equal(await widthOf(['--all-projects'], picking([[], [1], [1], [1], [0]])), `ops/${long}`.length);
  // A project that runs already does not count, with --all: only default/web1 is left.
  for (const who of ['shop', 'ops']) runningElsewhere(w, who);
  assert.equal(await widthOf(['--all-projects', '--all']), 'default/web1'.length);
});

test('a line of startMany itself that cannot be written stops every session: output closed, exit 1', async () => {
  const w = await world({ withVault: false });
  const [port] = await freePorts(1);
  const proc = ttyProcess();
  proc.stdout.onWrite = (text) => {
    if (text.includes('mcp-template')) throw new Error('the terminal is gone');
  };
  const run = startRun(['--project', 'shop,ops', '--all', '--listen', `127.0.0.1:${port}`], w, { process: proc });
  assert.equal(await run.done, 1);
  for (const name of ['shop', 'ops']) assert.match(proc.stderr.text, logLine('--', name, 'CLOSING', ' +output closed'));
  assert.equal(fs.existsSync(tokenPath(w.env)), false, 'the listener never started');
  assert.equal(listenerTotal(proc), 0);
});

test('the real program with --all-projects: one project runs elsewhere, one cannot open, the others are up until SIGINT', async () => {
  const w = await worldWithoutOps();
  writeInventory(w, 'jira', inventoryOf(w, 'jira', false));
  runningElsewhere(w, 'shop');
  const child = spawn(process.execPath, [BIN, 'start', '--all-projects', '--all'], { env: w.env, stdio: ['ignore', 'pipe', 'pipe'] });
  children.add(child);
  const out = { stdout: '', stderr: '' };
  child.stdout.on('data', (chunk) => { out.stdout += chunk; });
  child.stderr.on('data', (chunk) => { out.stderr += chunk; });
  const exited = new Promise((resolve) => { child.on('close', (code) => resolve(code)); });
  await waitFor(() => out.stdout.includes(`${ADD_EVERY}\n`) && out.stderr.includes(`${leftOut('ops')}\n`), 20000, 'the line of the one entry');
  assert.ok(out.stderr.startsWith(`${WARN_LINE}\n${skipped('shop')}\n`), out.stderr);
  const answer = await callTool('ssh_exec', { server: 'web1', command: 'cat jira' }, withProject(w.env, 'jira'));
  assert.equal(answer.text, 'exit code: 0\n--- stdout ---\nran web1 cat jira');
  child.kill('SIGINT');
  assert.equal(await exited, 0);
  children.delete(child);
});

test('a screen that cannot open stops every project and ends the start with an error, nothing left running', async () => {
  const world = await makeWorld();
  const proc = fakeProcess();
  proc.stdout.isTTY = true;
  const screen = {
    targets() {}, register() {}, connect() {}, close() {}, open() { throw new Error('no terminal here'); },
  };
  const done = main(['start', '--all', '--listen', `127.0.0.1:${(await freePorts(1))[0]}`], world.env, { process: proc, screen });
  assert.equal(await done, 1);
  assert.ok(proc.stderr.text.includes('no terminal here'), proc.stderr.text);
});
