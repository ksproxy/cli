import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  MAX_JUMP_CONNECTIONS, MAX_TARGET_JUMP_CONNECTIONS, RUN_FAILED, TUNNEL_DESTINATION, quieted, runArgs, sharedMasters, streamArgs,
} from '../src/kinds/engines/tunnel.js';
import { run as exec } from '../src/exec.js';
import { ensureDir, socketDir } from '../src/paths.js';
import { HOLD_WORDS, RUN_WORDS, echoed } from './fixtures/kind-tunnelled.js';
import { tempDir } from './temp.js';

// A client on a server: runArgs builds the ssh arguments of one run, and the runner of sharedMasters runs it over the
// shared connection of a route, with the fake ssh in run mode. The fake runs the fake client in place of the first word.

const fakeSsh = fileURLToPath(new URL('./fixtures/fake-ssh.js', import.meta.url));
const fakeClient = fileURLToPath(new URL('./fixtures/fake-client.js', import.meta.url));
// The names of the fake's settings, built from parts.
const key = (name) => ['KSPROXY', name].join('_');
const SSH_KEY = key('SSH');
const STATE_KEY = key('STATE_DIR');
const LOG_KEY = key('FAKE_SSH_LOG');
const PID_KEY = key('FAKE_SSH_PID_LOG');
const PROGRAM_KEY = key('FAKE_SSH_RUN_PROGRAM');
const WORDS_KEY = key('FAKE_SSH_RUN_WORDS');
const RUN_FAIL_KEY = key('FAKE_SSH_RUN_FAIL');
const STALL_KEY = key('FAKE_SSH_RUN_STALL');
const HOST_FAIL_KEY = key('FAKE_SSH_FAIL_HOST');
const PORT_KEY = key('FAKE_SSH_STREAM_PORT');

const SOCKET = '/state/s/tnl-0a1b2c3d';
// The options of the design, written out here so that a change in the code shows as a failure.
const L = [
  '-F', '/dev/null',
  '-o', `ControlPath=${SOCKET}`,
  '-o', 'ControlMaster=no',
  '-o', 'HostName=ksproxy.invalid',
  '-o', 'ProxyCommand=/usr/bin/false',
  '-o', 'BatchMode=yes',
  '-o', 'UserKnownHostsFile=/dev/null',
  '-o', 'IdentityAgent=none',
  '-o', 'IdentitiesOnly=yes',
  '-o', 'IdentityFile=/dev/null',
  '-o', 'PubkeyAuthentication=no',
  '-o', 'PasswordAuthentication=no',
  '-o', 'KbdInteractiveAuthentication=no',
];
// The same for a run, with LogLevel=ERROR right after BatchMode=yes: ssh keeps the first value given for an option.
const LR = [
  '-F', '/dev/null',
  '-o', `ControlPath=${SOCKET}`,
  '-o', 'ControlMaster=no',
  '-o', 'HostName=ksproxy.invalid',
  '-o', 'ProxyCommand=/usr/bin/false',
  '-o', 'BatchMode=yes',
  '-o', 'LogLevel=ERROR',
  '-o', 'UserKnownHostsFile=/dev/null',
  '-o', 'IdentityAgent=none',
  '-o', 'IdentitiesOnly=yes',
  '-o', 'IdentityFile=/dev/null',
  '-o', 'PubkeyAuthentication=no',
  '-o', 'PasswordAuthentication=no',
  '-o', 'KbdInteractiveAuthentication=no',
];
const SQLITE = ['sqlite3', '-init', '/dev/null', '-safe', '-bail', '-batch', '-readonly', '/srv/shop/shop.db'];
const JUMP1 = 'ssh -i .ssh/app_key opsuser@192.0.2.10';
const JUMP2 = 'ssh -i .ssh/key2 -p 2222 user2@192.0.2.20';
const NOT_PLAIN = 'every word of a command on a server must be plain: letters, digits and _ . / : @ % + = , -';
const NO_WORDS = 'a command on a server needs at least one word';
const ZSH_WORD = 'a word of a command on a server may not start with "=" or contain "==" or ":="';
const NO_PROXY_JUMP = 'a jump of a run cannot use -J or ProxyJump; list each server in jumps instead';
const NOT_OPEN = 'the shared connection is not open';
const TARGET_CAP = 'at most 6 runs may be open at once for one target';
const SHARED_CAP = 'at most 8 runs and connections with jumps may be open at once over one shared connection';

async function until(check, what, ms = 10000) {
  const end = Date.now() + ms;
  while (!(await check())) {
    if (Date.now() > end) throw new Error(`timed out waiting for ${what}`);
    await new Promise((resolve) => {
      setTimeout(resolve, 10);
    });
  }
}

const alive = (pid) => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
};

test('without jumps the shared connection runs the words: -T -e none, the token --, the fixed name, then each word', () => {
  assert.equal(TUNNEL_DESTINATION, 'ksproxy-tunnel');
  assert.deepEqual(runArgs({ socket: SOCKET, jumps: [], words: SQLITE }), [
    ...LR, '-T', '-e', 'none', '--', 'ksproxy-tunnel',
    'sqlite3', '-init', '/dev/null', '-safe', '-bail', '-batch', '-readonly', '/srv/shop/shop.db',
  ]);
  assert.deepEqual(runArgs({ socket: SOCKET, jumps: [], words: ['sqlite3', '--version'] }), [
    ...LR, '-T', '-e', 'none', '--', 'ksproxy-tunnel', 'sqlite3', '--version',
  ]);
  // The isolation options of a stream, with LogLevel=ERROR as the only change.
  assert.deepEqual(LR.filter((word, i) => word !== 'LogLevel=ERROR' && LR[i + 1] !== 'LogLevel=ERROR'), L);
});

test('with one jump the first server runs one ssh, its server, the token --, then the words', () => {
  assert.deepEqual(runArgs({ socket: SOCKET, jumps: [JUMP1], words: SQLITE }), [
    ...LR, '-T', '-e', 'none', '--', 'ksproxy-tunnel',
    'ssh -T -e none -o BatchMode=yes -o LogLevel=ERROR -i .ssh/app_key -o ConnectTimeout=10 opsuser@192.0.2.10 -- sqlite3 -init /dev/null -safe -bail -batch -readonly /srv/shop/shop.db',
  ]);
  // A LogLevel of the owner's jump comes after the fixed one, so it does not count.
  assert.equal(
    runArgs({ socket: SOCKET, jumps: ['ssh -o LogLevel=INFO opsuser@192.0.2.10'], words: ['sqlite3'] }).at(-1),
    'ssh -T -e none -o BatchMode=yes -o LogLevel=ERROR -o LogLevel=INFO -o ConnectTimeout=10 opsuser@192.0.2.10 -- sqlite3',
  );
});

test('with two jumps each one is nested after the -- of the one before it, and the words come last', () => {
  assert.deepEqual(runArgs({ socket: SOCKET, jumps: [JUMP1, JUMP2], words: SQLITE }), [
    ...LR, '-T', '-e', 'none', '--', 'ksproxy-tunnel',
    'ssh -T -e none -o BatchMode=yes -o LogLevel=ERROR -i .ssh/app_key -o ConnectTimeout=10 opsuser@192.0.2.10 -- ssh -T -e none -o BatchMode=yes -o LogLevel=ERROR -i .ssh/key2 -p 2222 -o ConnectTimeout=10 user2@192.0.2.20 -- sqlite3 -init /dev/null -safe -bail -batch -readonly /srv/shop/shop.db',
  ]);
  const five = Array.from({ length: 5 }, (_, i) => `ssh u${i}@192.0.2.${i + 1}`);
  const command = runArgs({ socket: SOCKET, jumps: five, words: ['sqlite3', '--version'] }).at(-1);
  assert.equal(command.split(' -- ').length, 6);
  assert.equal(command.split(' -o BatchMode=yes -o LogLevel=ERROR ').length, 6);
  assert.ok(command.endsWith('-o ConnectTimeout=10 u4@192.0.2.5 -- sqlite3 --version'));
  for (const word of command.split(' ')) assert.match(word, /^[A-Za-z0-9_./:@%+=,-]+$/);
});

test('a word that a shell could read in another way is refused, and the word is never in the message', () => {
  for (const jumps of [[], [JUMP1]]) {
    for (const bad of [' ', "'", '"', ';', '$', '`', '\n', '\t', '|', '&', '>', '<', '(', ')', '*', '?', '[', '~', '\\', '#', '!', '{', '\r', '\0', 'é']) {
      const word = `/srv/shop${bad}x`;
      assert.throws(() => runArgs({ socket: SOCKET, jumps, words: ['sqlite3', word] }), (err) => {
        assert.equal(err.message, NOT_PLAIN, JSON.stringify(bad));
        assert.ok(!err.message.includes(word));
        return true;
      });
    }
    for (const word of ['', 5, null, undefined, ['a'], { a: 1 }]) {
      assert.throws(() => runArgs({ socket: SOCKET, jumps, words: ['sqlite3', word] }), { message: NOT_PLAIN }, String(word));
    }
    for (const word of ['=sqlite3', 'a==b', 'a:=b']) {
      assert.throws(() => runArgs({ socket: SOCKET, jumps, words: ['sqlite3', word] }), { message: ZSH_WORD }, word);
    }
    // Without a word, ssh would start a login shell that reads its standard input: the agent's text.
    for (const words of [[], undefined, null, 'sqlite3 --version', { 0: 'sqlite3' }]) {
      assert.throws(() => runArgs({ socket: SOCKET, jumps, words }), { message: NO_WORDS }, String(words));
    }
  }
  // A leading - is allowed for the fixed flags of a kind, and every plain character in any place.
  assert.doesNotThrow(() => runArgs({ socket: SOCKET, jumps: [], words: ['-x', '--version', 'a_b.c/d:e@f%g+h=i,j-k', 'A0'] }));
});

test('a jump of a run that uses -J or ProxyJump, in any written form, is refused before anything starts, with 1 and 2 jumps', () => {
  // OpenSSH starts one more ssh for -J or ProxyJump, and gives it no LogLevel: its notes could name that server.
  const forms = [
    'ssh -J bastion9 opsuser@192.0.2.10',
    'ssh -Jbastion9 opsuser@192.0.2.10',
    'ssh -o ProxyJump=bastion9 opsuser@192.0.2.10',
    'ssh -oProxyJump=bastion9 opsuser@192.0.2.10',
    'ssh -o ProxyJump bastion9 opsuser@192.0.2.10',
    'ssh -o proxyjump=bastion9 opsuser@192.0.2.10',
    'ssh -o PROXYJUMP=bastion9 opsuser@192.0.2.10',
    'ssh -i .ssh/app_key -o Port=2222 -o ProxyJump=ops@bastion9:2222 opsuser@192.0.2.10',
  ];
  for (const form of forms) {
    for (const jumps of [[form], [JUMP1, form], [form, JUMP2]]) {
      assert.throws(() => runArgs({ socket: SOCKET, jumps, words: SQLITE }), (err) => {
        assert.equal(err.message, NO_PROXY_JUMP, form);
        assert.ok(!err.message.includes('bastion9'));
        return true;
      });
    }
  }
  // A path or a value that only holds the letters is not a ProxyJump.
  assert.doesNotThrow(() => runArgs({ socket: SOCKET, jumps: ['ssh -i .ssh/proxyjump_key -l jumper opsuser@192.0.2.10'], words: SQLITE }));
  // Service streams keep taking -J and ProxyJump, as before.
  assert.doesNotThrow(() => streamArgs({ socket: SOCKET, jumps: ['ssh -J bastion9 opsuser@192.0.2.10'], to: '192.0.2.30:5432' }));
  assert.doesNotThrow(() => streamArgs({ socket: SOCKET, jumps: ['ssh -o ProxyJump=bastion9 opsuser@192.0.2.10'], to: '192.0.2.30:5432' }));
});

test('quieted puts LogLevel=ERROR right after BatchMode=yes, and throws for words without it', () => {
  assert.deepEqual(quieted(['ssh', '-o', 'BatchMode=yes', '-i', 'k', 'h']), ['ssh', '-o', 'BatchMode=yes', '-o', 'LogLevel=ERROR', '-i', 'k', 'h']);
  assert.throws(() => quieted(['ssh', '-i', 'k', 'h']), { message: 'an ssh of a run has no BatchMode=yes to put LogLevel=ERROR after' });
  assert.throws(() => quieted([]), { message: 'an ssh of a run has no BatchMode=yes to put LogLevel=ERROR after' });
});

test('jumps that are not a list of at most five, or a jump that breaks the grammar, are refused', () => {
  for (const jumps of [undefined, null, 'ssh h', Array.from({ length: 6 }, () => 'ssh h')]) {
    assert.throws(() => runArgs({ socket: SOCKET, jumps, words: SQLITE }), { message: 'jumps must be a list of 0 to 5 ssh commands' });
  }
  assert.throws(() => runArgs({ socket: SOCKET, jumps: ['ssh h;id'], words: SQLITE }), /is not allowed/);
  assert.throws(() => runArgs({ socket: SOCKET, jumps: ['scp h'], words: SQLITE }), { message: 'must start with "ssh"' });
  // The words are checked before the jumps.
  assert.throws(() => runArgs({ socket: SOCKET, jumps: ['scp h'], words: ['a b'] }), { message: NOT_PLAIN });
});

// A folder for the state of one runner, the env of the fake ssh, and shared connections opened by the fake.
function setup(extra = {}) {
  const dir = tempDir('ksproxy-tnlr-');
  const env = {
    ...process.env,
    [SSH_KEY]: fakeSsh,
    [STATE_KEY]: dir,
    [PROGRAM_KEY]: fakeClient,
    [LOG_KEY]: path.join(dir, 'ssh.log'),
    [PID_KEY]: path.join(dir, 'pids'),
    ...extra,
  };
  ensureDir(socketDir(env));
  return { dir, env, masters: sharedMasters(env) };
}

const logged = (env) => (fs.existsSync(env[LOG_KEY]) ? fs.readFileSync(env[LOG_KEY], 'utf8').trim().split('\n').map((l) => JSON.parse(l)) : []);
const runLines = (env) => logged(env).filter((argv) => argv[0] === '-F' && argv[1] === '/dev/null');
const pids = (env) => (fs.existsSync(env[PID_KEY]) ? fs.readFileSync(env[PID_KEY], 'utf8').trim().split('\n').filter(Boolean).map(Number) : []);
const LIMITS = { timeoutMs: 10000, maxBytes: 65536 };

test('a run gives the result of the client on the server, the statement on its standard input and on no command line', async () => {
  const s = setup();
  assert.deepEqual(await s.masters.open('bastion1'), { ok: true });
  const statement = "select 'a; $(id) `id` \"b\"' from t\n.shell id\n";
  for (const jumps of [[], [JUMP1], [JUMP1, JUMP2]]) {
    const run = s.masters.runner({ host: 'bastion1', jumps });
    const { result, reason } = await run(RUN_WORDS, { ...LIMITS, input: statement });
    assert.equal(reason, null);
    assert.equal(result.exitCode, 0, result.stderr);
    assert.equal(result.stderr, '');
    assert.equal(result.timedOut, false);
    assert.equal(result.truncated, false);
    const seen = JSON.parse(result.stdout);
    assert.deepEqual(seen.argv, RUN_WORDS.slice(1));
    assert.equal(seen.stdin, statement);
    assert.equal(seen.stdinKind, 'pipe');
    assert.deepEqual(runLines(s.env).at(-1), runArgs({ socket: s.masters.socketFor('bastion1'), jumps, words: RUN_WORDS }));
  }
  // The statement is on no command line, of any ssh.
  const lines = JSON.stringify(logged(s.env));
  for (const part of ['select', 'shell', '$(id)', 'from t']) assert.ok(!lines.includes(part), part);
  // Without input, the client reads end of file at once.
  const { result } = await s.masters.runner({ host: 'bastion1', jumps: [] })(RUN_WORDS, LIMITS);
  assert.equal(JSON.parse(result.stdout).stdinKind, 'character device');
  assert.equal(JSON.parse(result.stdout).stdin, '');
  await s.masters.closeAll();
});

test('the fake checks the exact words, and the run gets the env of a stream ssh', async () => {
  const s = setup({ [WORDS_KEY]: JSON.stringify(RUN_WORDS) });
  assert.deepEqual(await s.masters.open('bastion1'), { ok: true });
  const run = s.masters.runner({ host: 'bastion1', jumps: [JUMP1] });
  assert.equal((await run(RUN_WORDS, LIMITS)).result.exitCode, 0);
  // Other words than the expected ones: the fake refuses them, with its own code.
  const other = await run(['client', 'stdin'], LIMITS);
  assert.equal(other.result.exitCode, 64);
  assert.match(other.result.stderr, /fake-ssh: not the expected words/);
  // The default words of the fake client print its environment: the minimal one, with the settings of ksproxy.
  const plain = setup();
  assert.deepEqual(await plain.masters.open('bastion1'), { ok: true });
  const { result } = await plain.masters.runner({ host: 'bastion1', jumps: [] })(['client'], LIMITS);
  // Node passes NODE_V8_COVERAGE on to every child while the suite measures coverage.
  const names = Object.keys(JSON.parse(result.stdout).env)
    .filter((name) => !['PWD', 'SHLVL', '_', 'OLDPWD', '__CF_USER_TEXT_ENCODING', 'NODE_V8_COVERAGE'].includes(name));
  const want = ['PATH', 'HOME', 'LANG', 'LC_ALL', 'TMPDIR'].filter((name) => process.env[name] !== undefined);
  assert.deepEqual(names.filter((name) => !name.startsWith('KSPROXY_')).sort(), want.sort());
  assert.ok(names.includes(PROGRAM_KEY));
  await s.masters.closeAll();
  await plain.masters.closeAll();
});

test('a word that is not plain is refused before any process starts', async () => {
  const s = setup();
  assert.deepEqual(await s.masters.open('bastion1'), { ok: true });
  const run = s.masters.runner({ host: 'bastion1', jumps: [JUMP1] });
  const before = logged(s.env).length;
  assert.throws(() => run(['client', 'a b'], LIMITS), { message: NOT_PLAIN });
  assert.throws(() => run(['client', 'x;id'], LIMITS), { message: NOT_PLAIN });
  assert.throws(() => run([], LIMITS), { message: NO_WORDS });
  assert.equal(logged(s.env).length, before);
  await s.masters.closeAll();
});

test('a gone shared connection refuses the run with the fixed text: a failed server, a failed check, closeAll', async () => {
  const s = setup({ [HOST_FAIL_KEY]: 'badhost' });
  assert.deepEqual(await s.masters.open('badhost'), { ok: false, error: 'ssh exited with code 255' });
  assert.throws(() => s.masters.runner({ host: 'badhost', jumps: [] })(RUN_WORDS, LIMITS), { message: NOT_OPEN });
  assert.deepEqual(await s.masters.open('bastion1'), { ok: true });
  const run = s.masters.runner({ host: 'bastion1', jumps: [JUMP1] });
  assert.equal((await run(RUN_WORDS, LIMITS)).result.exitCode, 0);
  fs.rmSync(s.masters.socketFor('bastion1'));
  assert.equal(await s.masters.check('bastion1'), false);
  const before = runLines(s.env).length;
  assert.throws(() => run(RUN_WORDS, LIMITS), { message: NOT_OPEN });
  assert.equal(runLines(s.env).length, before);
  // A runner made for a host that was never opened refuses too.
  assert.throws(() => s.masters.runner({ host: 'never', jumps: [] })(RUN_WORDS, LIMITS), { message: NOT_OPEN });
  const other = setup();
  assert.deepEqual(await other.masters.open('bastion1'), { ok: true });
  const live = other.masters.runner({ host: 'bastion1', jumps: [] });
  await other.masters.closeAll();
  assert.throws(() => live(RUN_WORDS, LIMITS), { message: NOT_OPEN });
  await s.masters.closeAll();
});

// Starts a run that never ends by itself, and gives { stop, done }: done is fulfilled with what the run gave once stop
// was called.
function holding(run) {
  const controller = new AbortController();
  const done = run(HOLD_WORDS, { ...LIMITS, signal: controller.signal });
  return { stop: () => controller.abort(), done };
}

test('one target holds at most 6 runs at once, also without jumps, and a run that ended gives its place back', async () => {
  const s = setup();
  assert.deepEqual(await s.masters.open('bastion1'), { ok: true });
  assert.equal(MAX_TARGET_JUMP_CONNECTIONS, 6);
  const runX = s.masters.runner({ host: 'bastion1', jumps: [] });
  const runY = s.masters.runner({ host: 'bastion1', jumps: [] });
  const xs = Array.from({ length: 6 }, () => holding(runX));
  assert.throws(() => runX(RUN_WORDS, LIMITS), { message: TARGET_CAP });
  const y = holding(runY);
  await until(() => pids(s.env).length === 7, 'seven runs');
  xs[0].stop();
  const first = await xs[0].done;
  assert.equal(first.result.timedOut, true);
  assert.equal(first.reason, null);
  xs.push(holding(runX));
  assert.throws(() => runX(RUN_WORDS, LIMITS), { message: TARGET_CAP });
  for (const h of [...xs.slice(1), y]) h.stop();
  await Promise.all([...xs, y].map((h) => h.done));
  await until(() => pids(s.env).every((pid) => !alive(pid)), 'every run to end');
  assert.equal((await runX(RUN_WORDS, LIMITS)).result.exitCode, 0);
  await s.masters.closeAll();
});

// A loopback service that never answers, for streams that stay open.
async function quiet() {
  const sockets = new Set();
  const server = net.createServer({ allowHalfOpen: true }, (socket) => {
    sockets.add(socket);
    socket.on('close', () => sockets.delete(socket));
    socket.on('error', () => {});
    socket.resume();
  });
  await new Promise((resolve) => {
    server.listen(0, '127.0.0.1', resolve);
  });
  return {
    port: server.address().port,
    sockets,
    close: () => {
      for (const socket of sockets) socket.destroy();
      server.close();
    },
  };
}

const closed = (stream) => new Promise((resolve) => {
  if (stream.closed) resolve();
  else stream.once('close', resolve);
});

test('runs and streams with jumps share the 8 places of one shared connection; a stream without jumps is not counted', async () => {
  const service = await quiet();
  const s = setup({ [PORT_KEY]: String(service.port) });
  assert.deepEqual(await s.masters.open('bastion1'), { ok: true });
  assert.equal(MAX_JUMP_CONNECTIONS, 8);
  const runA = s.masters.runner({ host: 'bastion1', jumps: [] });
  const runB = s.masters.runner({ host: 'bastion1', jumps: [JUMP1] });
  const connect = s.masters.connector({ host: 'bastion1', jumps: [JUMP1] }, '192.0.2.30:5432');
  const plain = s.masters.connector({ host: 'bastion1', jumps: [] }, '192.0.2.31:5432');
  const runs = [...Array.from({ length: 3 }, () => holding(runA)), ...Array.from({ length: 3 }, () => holding(runB))];
  const streams = [connect(), connect()];
  assert.throws(() => runA(RUN_WORDS, LIMITS), { message: SHARED_CAP });
  assert.throws(() => runB(RUN_WORDS, LIMITS), { message: SHARED_CAP });
  assert.throws(() => connect(), { message: 'at most 8 connections with jumps may be open at once over one shared connection' });
  streams.push(plain());
  await until(() => service.sockets.size === 3, 'three streams');
  // Six runs and three streams, each fake ssh running.
  await until(() => pids(s.env).length === 9, 'nine ssh children');
  // A stream with jumps that ends gives its place to a run.
  streams[0].destroy();
  await closed(streams[0]);
  runs.push(holding(runA));
  assert.throws(() => runB(RUN_WORDS, LIMITS), { message: SHARED_CAP });
  await until(() => pids(s.env).length === 10, 'the new run');
  // A run that ends gives its place to a stream.
  runs[0].stop();
  await runs[0].done;
  streams.push(connect());
  assert.throws(() => connect(), /at most 8 connections with jumps/);
  for (const h of runs) h.stop();
  for (const stream of streams) stream.destroy();
  await Promise.all([...runs.map((h) => h.done), ...streams.map(closed)]);
  await s.masters.closeAll();
  service.close();
});

test('a run whose working folder cannot be made fails, and gives its place back', async () => {
  const s = setup();
  assert.deepEqual(await s.masters.open('bastion1'), { ok: true });
  const run = s.masters.runner({ host: 'bastion1', jumps: [] });
  fs.writeFileSync(path.join(s.dir, 'run'), 'not a folder');
  for (let i = 0; i < 7; i += 1) await assert.rejects(run(RUN_WORDS, LIMITS));
  fs.rmSync(path.join(s.dir, 'run'));
  const many = Array.from({ length: 6 }, () => holding(run));
  await until(() => pids(s.env).length === 6, 'six runs');
  for (const h of many) h.stop();
  await Promise.all(many.map((h) => h.done));
  await s.masters.closeAll();
});

test('an ssh that fails on the route: the text of ssh is the reason, never the stderr of the result', async () => {
  const text = 'ssh: connect to host 192.0.2.10 port 22: Connection refused';
  const s = setup({ [RUN_FAIL_KEY]: text });
  assert.deepEqual(await s.masters.open('bastion1'), { ok: true });
  const run = s.masters.runner({ host: 'bastion1', jumps: [JUMP1] });
  const { result, reason } = await run(RUN_WORDS, { ...LIMITS, input: 'select 1' });
  assert.equal(reason, text);
  assert.deepEqual(
    { exitCode: result.exitCode, stdout: result.stdout, stderr: result.stderr },
    { exitCode: 255, stdout: '', stderr: RUN_FAILED },
  );
  assert.equal(RUN_FAILED, 'the route to the server failed, or the program there ended with code 255');
  for (const part of ['192.0.2.10', 'opsuser', 'app_key', 'bastion1']) assert.ok(!RUN_FAILED.includes(part));
  // An ssh that fails without a word.
  const silent = setup({ [RUN_FAIL_KEY]: '' });
  assert.deepEqual(await silent.masters.open('bastion1'), { ok: true });
  const quietly = await silent.masters.runner({ host: 'bastion1', jumps: [] })(RUN_WORDS, LIMITS);
  assert.equal(quietly.reason, 'ssh exited with code 255');
  assert.equal(quietly.result.stderr, RUN_FAILED);
  // A socket that is gone without a check: the ssh of the run fails as ssh does.
  const gone = setup();
  assert.deepEqual(await gone.masters.open('bastion1'), { ok: true });
  fs.rmSync(gone.masters.socketFor('bastion1'));
  const lost = await gone.masters.runner({ host: 'bastion1', jumps: [] })(RUN_WORDS, LIMITS);
  assert.match(lost.reason, /^Control socket connect\(.*\): No such file or directory\nkex_exchange_identification/);
  assert.equal(lost.result.stderr, RUN_FAILED);
  await s.masters.closeAll();
  await silent.masters.closeAll();
  await gone.masters.closeAll();
});

test('every ssh of a run notes nothing below ERROR, so a run that works never names a server of the route', async () => {
  const s = setup();
  assert.deepEqual(await s.masters.open('bastion1'), { ok: true });
  // The owner's jump asks for INFO: the fixed LogLevel=ERROR comes first, and ssh keeps the first value.
  const loud = 'ssh -o LogLevel=INFO -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -i .ssh/app_key opsuser@192.0.2.10';
  for (const jumps of [[JUMP1], [loud], [loud, JUMP2]]) {
    const { result, reason } = await s.masters.runner({ host: 'bastion1', jumps })(RUN_WORDS, { ...LIMITS, input: 'select 1' });
    assert.equal(reason, null);
    assert.equal(result.exitCode, 0);
    assert.equal(echoed(result), 'select 1');
    for (const part of ['192.0.2.10', '192.0.2.20', 'Permanently']) {
      assert.ok(!result.stdout.includes(part) && !result.stderr.includes(part), `${part} in ${JSON.stringify(result)}`);
    }
  }
  // The fake honours the option: the same run without it notes the server of the hop, with exit code 0.
  const args = runArgs({ socket: s.masters.socketFor('bastion1'), jumps: [JUMP1], words: RUN_WORDS });
  const nested = args.at(-1).replace(' -o LogLevel=ERROR', '');
  assert.notEqual(nested, args.at(-1));
  const noted = await exec(fakeSsh, [...args.slice(0, -1), nested], { env: s.env, timeoutMs: 10000, input: '' });
  assert.equal(noted.exitCode, 0, noted.stderr);
  assert.equal(noted.stderr, "Warning: Permanently added '192.0.2.10' (ED25519) to the list of known hosts.\n");
  // Without LogLevel=ERROR on its own ssh, the fake refuses the run.
  const own = args.filter((word, i) => word !== 'LogLevel=ERROR' && args[i + 1] !== 'LogLevel=ERROR');
  const refused = await exec(fakeSsh, own, { env: s.env, timeoutMs: 10000 });
  assert.equal(refused.exitCode, 64);
  assert.match(refused.stderr, /a run without LogLevel=ERROR right after BatchMode=yes/);
  await s.masters.closeAll();
});

test('a run stopped by its time limit whose ssh ended with 255 gives the fixed text and no reason', async () => {
  const text = 'ssh: connect to host 192.0.2.10 port 22: Operation timed out';
  const s = setup({ [STALL_KEY]: text });
  assert.deepEqual(await s.masters.open('bastion1'), { ok: true });
  const { result, reason } = await s.masters.runner({ host: 'bastion1', jumps: [JUMP1] })(RUN_WORDS, { ...LIMITS, timeoutMs: 3000 });
  // The fake ssh was waiting, its text printed, when the time limit ended it.
  assert.equal(pids(s.env).length, 1);
  assert.equal(result.timedOut, true);
  assert.equal(result.exitCode, 255);
  assert.equal(result.stderr, RUN_FAILED);
  assert.equal(reason, null);
  await until(() => pids(s.env).every((pid) => !alive(pid)), 'the run to end');
  await s.masters.closeAll();
});

test('a run stopped by its signal, killed without an exit code, gives the fixed text and no reason', async () => {
  const text = 'ssh: connect to host 192.0.2.10 port 22: Operation timed out';
  const s = setup({ [STALL_KEY]: text });
  assert.deepEqual(await s.masters.open('bastion1'), { ok: true });
  const stop = new AbortController();
  const running = s.masters.runner({ host: 'bastion1', jumps: [JUMP1] })(RUN_WORDS, { ...LIMITS, signal: stop.signal });
  // The fake ssh has printed its text and waits.
  await until(() => pids(s.env).length === 1, 'the run to wait');
  stop.abort();
  const { result, reason } = await running;
  assert.equal(result.exitCode, null);
  assert.equal(result.timedOut, true);
  assert.equal(result.stderr, RUN_FAILED);
  assert.equal(reason, null);
  await until(() => pids(s.env).every((pid) => !alive(pid)), 'the run to end');
  await s.masters.closeAll();
});

test('a program that is missing on the server, a client that fails, a time limit and the output limit', async () => {
  const s = setup();
  assert.deepEqual(await s.masters.open('bastion1'), { ok: true });
  const run = s.masters.runner({ host: 'bastion1', jumps: [JUMP1] });
  const missing = setup({ [PROGRAM_KEY]: undefined });
  delete missing.env[PROGRAM_KEY];
  const bare = sharedMasters(missing.env);
  assert.deepEqual(await bare.open('bastion1'), { ok: true });
  const none = await bare.runner({ host: 'bastion1', jumps: [JUMP1] })(['sqlite3', '--version'], LIMITS);
  assert.equal(none.reason, null);
  assert.deepEqual(
    { exitCode: none.result.exitCode, stderr: none.result.stderr },
    { exitCode: 127, stderr: 'bash: line 1: sqlite3: command not found\n' },
  );
  const failed = await run(['client', 'fail'], LIMITS);
  assert.equal(failed.reason, null);
  assert.deepEqual({ exitCode: failed.result.exitCode, stderr: failed.result.stderr }, { exitCode: 3, stderr: 'it failed\n' });
  const late = await run(HOLD_WORDS, { ...LIMITS, timeoutMs: 300 });
  assert.equal(late.result.timedOut, true);
  assert.equal(late.reason, null);
  const flood = await run(['client', 'flood'], { ...LIMITS, maxBytes: 1000 });
  assert.equal(flood.result.truncated, true);
  assert.equal(flood.result.stdout.length, 1000);
  assert.equal(flood.reason, null);
  await until(() => pids(s.env).every((pid) => !alive(pid)), 'every run to end');
  await s.masters.closeAll();
  await bare.closeAll();
});
