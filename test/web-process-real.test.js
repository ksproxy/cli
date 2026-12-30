import test from 'node:test';
import assert from 'node:assert/strict';
import childProcess from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { CODE_DIR, REASONS, openPage } from '../src/web/process.js';
import { tempDir } from './temp.js';

// openPage with real child processes and the real permission flags. A child with the permission switch cannot write
// its coverage, so these tests cover behaviour; the lines are covered by test/web-process.test.js and
// test/web-page-process.test.js. A stand-in for start (test/fixtures/web-start.js) runs where start itself must die.

const FAKE_PAGE = fileURLToPath(new URL('./fixtures/web-fake-page.js', import.meta.url));
const FAKE_START = fileURLToPath(new URL('./fixtures/web-start.js', import.meta.url));

// A code folder of its own, whose src/web/main.js is the stand-in page in the given mode.
function codeFolder(mode, base = tempDir('ks-web-code-')) {
  fs.mkdirSync(path.join(base, 'src', 'web'), { recursive: true });
  fs.writeFileSync(path.join(base, 'package.json'), '{"type":"module"}\n');
  fs.copyFileSync(FAKE_PAGE, path.join(base, 'src', 'web', 'main.js'));
  fs.writeFileSync(path.join(base, 'src', 'web', 'mode.txt'), mode);
  return base;
}

// Config and state folders that do not exist yet, in a folder whose name has a space.
function folders() {
  const base = path.join(fs.realpathSync(tempDir('ks-web-dirs-')), 'my folder');
  return {
    base,
    env: {
      HOME: path.join(base, 'home'),
      KSPROXY_CONFIG_DIR: path.join(base, 'config dir'),
      KSPROXY_STATE_DIR: path.join(base, 'state dir'),
      TZ: 'UTC',
      PATH: process.env.PATH,
      SECRET_TOKEN: 'marker-value',
    },
  };
}

// The spawn of openPage, noting the pid of each child.
function spawnNoting() {
  const pids = [];
  const spawn = (...args) => {
    const child = childProcess.spawn(...args);
    pids.push(child.pid);
    return child;
  };
  return { pids, spawn };
}

// A process that runs and is no zombie.
function runs(pid) {
  try {
    process.kill(pid, 0);
  } catch {
    return false;
  }
  try {
    return !childProcess.execFileSync('ps', ['-o', 'stat=', '-p', String(pid)], { encoding: 'utf8' }).trim().startsWith('Z');
  } catch {
    return false;
  }
}

async function gone(pid, ms = 3000) {
  const deadline = Date.now() + ms;
  while (runs(pid)) {
    if (Date.now() > deadline) return false;
    await new Promise((resolve) => { setTimeout(resolve, 20); });
  }
  return true;
}

// The objects that the page writes after its address: take is its onLine, next() waits for the next one.
function pageLines() {
  const seen = [];
  let waiting = null;
  return {
    seen,
    take: (line) => {
      seen.push(line);
      if (waiting) waiting(line);
      waiting = null;
    },
    next: () => new Promise((resolve) => { waiting = resolve; }),
  };
}

// Starts the stand-in for start; gives its child, its lines as they come and a function that waits for a line.
function startStandIn(mode, codeDir, env) {
  const child = childProcess.spawn(process.execPath, [FAKE_START, mode, codeDir], {
    detached: true, stdio: ['ignore', 'pipe', 'pipe'], env,
  });
  const lines = [];
  let rest = '';
  let waiting = null;
  let err = '';
  child.stderr.on('data', (chunk) => { err += chunk; });
  child.stdout.setEncoding('utf8');
  child.stdout.on('data', (chunk) => {
    const parts = (rest + chunk).split('\n');
    rest = parts.pop();
    for (const part of parts) lines.push(JSON.parse(part));
    if (waiting && lines.length >= waiting.count) waiting.resolve();
  });
  const exited = new Promise((resolve) => { child.on('exit', (code, signal) => resolve({ code, signal })); });
  const lineCount = (count) => (lines.length >= count ? Promise.resolve()
    : new Promise((resolve) => { waiting = { count, resolve }; }));
  return {
    child, lines, exited, lineCount, stderr: () => err,
  };
}

test('the real page: its address, its page over HTTP, and close ends it', { timeout: 10000 }, async () => {
  const { env } = folders();
  const { pids, spawn } = spawnNoting();
  const page = await openPage({ env, spawn });
  assert.match(page.address, /^http:\/\/127\.0\.0\.1:\d+\/#k=[0-9a-f]{64}$/);
  const res = await fetch(page.address.split('#')[0]);
  assert.equal(res.status, 200);
  assert.match(res.headers.get('content-security-policy'), /default-src 'none'/);
  page.send({ project: 'shop' });
  page.close();
  assert.ok(await gone(pids[0]));
});

test('a linked code folder works: the code is given by its real path', { timeout: 10000 }, async () => {
  const { env } = folders();
  const link = path.join(tempDir('ks-web-linkcode-'), 'ksproxy');
  fs.symlinkSync(CODE_DIR, link);
  const page = await openPage({ env, codeDir: link });
  assert.ok(page.address, page.failed);
  page.close();
  const fake = path.join(tempDir('ks-web-linkfake-'), 'code');
  fs.symlinkSync(codeFolder('ready'), fake);
  const second = await openPage({ env, codeDir: fake });
  assert.ok(second.address, second.failed);
  second.close();
});

test('lines that are no address, or too long, are ignored; after the address they go to onLine', { timeout: 10000 }, async () => {
  const { env } = folders();
  const lines = pageLines();
  const page = await openPage({ env, codeDir: codeFolder('garbage'), onLine: lines.take });
  assert.equal(page.address, `http://127.0.0.1:1234/#k=${'ab'.repeat(32)}`);
  if (lines.seen.length === 0) await lines.next();
  const echo = lines.next();
  page.send({ echo: 'two' });
  await echo;
  assert.deepEqual(lines.seen, [{ hello: 1 }, { echo: 'two' }]);
  page.close();
});

test('a page that ends at once gives its reason; one that says nothing is killed after the time', { timeout: 10000 }, async () => {
  const { env } = folders();
  assert.deepEqual(await openPage({ env, codeDir: codeFolder('die') }), { failed: REASONS.ended });
  const { pids, spawn } = spawnNoting();
  const t = Date.now();
  assert.deepEqual(await openPage({
    env, spawn, codeDir: codeFolder('silent'), readyMs: 300,
  }), { failed: 'timed out after 1 second with no address' });
  assert.ok(Date.now() - t < 3000);
  assert.ok(await gone(pids[0]));
});

test('the pipe is full: more than 64 KiB wait, the page is ended and no onEnd comes', { timeout: 10000 }, async () => {
  const { env } = folders();
  const { pids, spawn } = spawnNoting();
  let ends = 0;
  const page = await openPage({
    env, spawn, codeDir: codeFolder('deaf'), onEnd: () => { ends += 1; },
  });
  try {
    for (let i = 0; i < 30; i += 1) page.send({ fill: 'x'.repeat(10000) });
    assert.ok(await gone(pids[0]), 'the full pipe did not end the page');
    await new Promise((resolve) => { setTimeout(resolve, 100); });
    assert.equal(ends, 0);
  } finally {
    // Else the writes that wait would hold this test process when the check above fails.
    page.close();
  }
});

test('the page ends by itself after its address: onEnd once', { timeout: 10000 }, async () => {
  const { env } = folders();
  let ended;
  const done = new Promise((resolve) => { ended = resolve; });
  const page = await openPage({ env, codeDir: codeFolder('ready'), onEnd: ended });
  page.send({ exit: true });
  await done;
  page.close();
});

test('a comma or a star in a folder name: no page, its reason, nothing started', { timeout: 10000 }, async () => {
  const { env } = folders();
  for (const name of ['KSPROXY_CONFIG_DIR', 'KSPROXY_STATE_DIR']) {
    for (const sign of [',', '*']) {
      const { pids, spawn } = spawnNoting();
      const failed = await openPage({ env: { ...env, [name]: `${env[name]}a${sign}b` }, spawn });
      assert.deepEqual(failed, { failed: REASONS.unsafeName });
      assert.deepEqual(pids, []);
    }
  }
});

test('why a star is refused: Node takes it as a wildcard anywhere in the path', () => {
  const base = fs.realpathSync(tempDir('ks-web-star-'));
  for (const dir of ['a*b', 'aXXb']) {
    fs.mkdirSync(path.join(base, dir));
    fs.writeFileSync(path.join(base, dir, 'f'), dir);
  }
  const script = "try { console.log(require('fs').readFileSync(process.argv[1], 'utf8')) } catch (e) { console.log(e.code) }";
  const read = (file) => childProcess.execFileSync(process.execPath, ['--permission', `--allow-fs-read=${base}/a*b/*`, '-e', script, file], {
    encoding: 'utf8', cwd: base, stdio: ['ignore', 'pipe', 'ignore'],
  }).trim();
  assert.equal(read(path.join(base, 'a*b', 'f')), 'a*b');
  assert.equal(read(path.join(base, 'aXXb', 'f')), 'aXXb', 'the star widened the grant');
});

test('inside the page: folders made later are read, the store, other files, writes and programs are refused', { timeout: 10000 }, async () => {
  const { env } = folders();
  const lines = pageLines();
  const page = await openPage({ env, codeDir: codeFolder('ready'), onLine: lines.take });
  assert.ok(page.address, page.failed);
  // None of the folders existed when the page started; now they and a project added later do.
  const config = env.KSPROXY_CONFIG_DIR;
  const state = env.KSPROXY_STATE_DIR;
  const made = {};
  for (const file of ['inventory.json', 'projects/shop.json']) made[path.join(config, file)] = 'ok';
  for (const file of ['session/session.json', 'logs/audit.log', 'p/shop/logs/audit.log', 'listen/listen.json']) {
    made[path.join(state, file)] = 'ok';
  }
  const refused = {
    [path.join(state, 'vault', 'key.json')]: 'ERR_ACCESS_DENIED',
    [path.join(config, 'other.json')]: 'ERR_ACCESS_DENIED',
    [path.join(state, 'token.json')]: 'ERR_ACCESS_DENIED',
    '/etc/hostname': 'ERR_ACCESS_DENIED',
  };
  for (const file of [...Object.keys(made), ...Object.keys(refused)].filter((f) => f.startsWith(path.dirname(config)))) {
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, '{}');
  }
  const answer = lines.next();
  page.send({
    probe: {
      read: [...Object.keys(made), ...Object.keys(refused)],
      list: [path.join(config, 'projects'), path.join(state, 'p'), path.join(state, 'vault')],
      write: path.join(state, 'logs', 'written'),
    },
  });
  const { probe } = await answer;
  page.close();
  const want = { ...made, ...refused };
  if (!fs.existsSync('/etc/hostname')) delete want['/etc/hostname'];
  for (const [file, result] of Object.entries(want)) assert.equal(probe.read[file], result, file);
  assert.deepEqual(probe.list, {
    [path.join(config, 'projects')]: 'ok', [path.join(state, 'p')]: 'ok', [path.join(state, 'vault')]: 'ERR_ACCESS_DENIED',
  });
  assert.equal(probe.write, 'ERR_ACCESS_DENIED');
  assert.ok(!fs.existsSync(path.join(state, 'logs', 'written')));
  assert.equal(probe.spawn, 'ERR_ACCESS_DENIED');
  assert.equal(probe.signal, 'ok');
  assert.equal(probe.listen, 'ok');
  // Node gives NODE_V8_COVERAGE to a child by itself while coverage is measured, and macOS adds __CF_USER_TEXT_ENCODING.
  const names = probe.env.filter((name) => name !== 'NODE_V8_COVERAGE' && name !== '__CF_USER_TEXT_ENCODING');
  assert.deepEqual(names, ['HOME', 'KSPROXY_CONFIG_DIR', 'KSPROXY_STATE_DIR', 'TZ']);
});

test('start killed with kill -9: the real page is gone within a second', { timeout: 10000 }, async () => {
  const { env } = folders();
  const start = startStandIn('hold', '', env);
  await start.lineCount(2);
  assert.ok(start.lines[1].address, start.lines[1].failed);
  const pid = start.lines[0].spawned;
  assert.ok(runs(pid));
  process.kill(start.child.pid, 'SIGKILL');
  await start.exited;
  // The page goes within a second; the limit is looser, for a busy machine.
  assert.ok(await gone(pid, 3000), 'the page outlived start');
});

test('Ctrl-C to the whole group of start: the page still runs then, close ends it, no onEnd', { timeout: 10000 }, async () => {
  const { env } = folders();
  const start = startStandIn('sigint', codeFolder('ready'), env);
  await start.lineCount(2);
  const pid = start.lines[0].spawned;
  process.kill(-start.child.pid, 'SIGINT');
  await start.lineCount(3);
  assert.deepEqual(start.lines[2], { before: true, ended: 0, after: false });
  assert.equal((await start.exited).code, 0);
  assert.ok(await gone(pid));
});

test('Ctrl-C during the wait for the address: start ends, and so does the page', { timeout: 10000 }, async () => {
  const { env } = folders();
  const start = startStandIn('wait', codeFolder('silent'), env);
  await start.lineCount(1);
  const pid = start.lines[0].spawned;
  process.kill(-start.child.pid, 'SIGINT');
  assert.equal((await start.exited).signal, 'SIGINT');
  assert.ok(await gone(pid));
});

test('a page under SIGSTOP: close returns at once, and start ends in its usual time', { timeout: 10000 }, async () => {
  const { env } = folders();
  const t = Date.now();
  const start = startStandIn('stop', codeFolder('ready'), env);
  const { code } = await start.exited;
  assert.equal(code, 0, start.stderr());
  assert.ok(Date.now() - t < 3000, `start took ${Date.now() - t} ms`);
  assert.ok(start.lines[1].address);
  assert.ok(start.lines[1].closeMs < 250);
  assert.ok(await gone(start.lines[0].spawned));
});

test('the page dies while start writes 1,000 lines, 50 times: start lives, no uncaught EPIPE', { timeout: 30000 }, async () => {
  const { env } = folders();
  const start = startStandIn('epipe', codeFolder('ready'), env);
  const { code } = await start.exited;
  assert.equal(code, 0, start.stderr());
  assert.equal(start.stderr(), '');
  assert.deepEqual(start.lines.at(-1), { ends: 50 });
  assert.equal(start.lines.filter((line) => line.spawned).length, 50);
});
