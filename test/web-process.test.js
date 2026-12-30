import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { EventEmitter } from 'node:events';
import { PassThrough, Writable } from 'node:stream';
import {
  CODE_DIR, MAX_LINE, MAX_WAITING, PAGE_ENV, READY_MS, REASONS,
  lineSplitter, nodeFlags, nodeOptions, openPage, pageEnv, parseLine, permissionFlags, spawnOptions,
} from '../src/web/process.js';
import { tempDir } from './temp.js';

// openPage with a stand-in child process, and the pure parts of src/web/process.js. The real child processes are in
// test/web-process-real.test.js.

const KEY = 'ab'.repeat(32);
const NODE24 = new Set(['--permission', '--max-old-space-size']);
const ALL = new Set([...NODE24, '--allow-net']);
const REAL_CODE = fs.realpathSync(CODE_DIR);

function fakeChild({ pid = 4242, deaf = false } = {}) {
  const child = new EventEmitter();
  child.pid = pid;
  child.exitCode = null;
  child.signalCode = null;
  child.unrefs = 0;
  child.unref = () => { child.unrefs += 1; };
  // A deaf page never takes a write, so what is written waits.
  child.stdin = deaf ? new Writable({ write() {} }) : new PassThrough();
  child.stdin.unref = () => { child.unrefs += 1; };
  child.stdin.lines = [];
  if (!deaf) child.stdin.on('data', (chunk) => child.stdin.lines.push(String(chunk)));
  child.stdout = new PassThrough();
  child.stdout.unref = () => { child.unrefs += 1; };
  child.say = (value) => child.stdout.write(typeof value === 'string' ? value : `${JSON.stringify(value)}\n`);
  child.end = (code = 0) => {
    child.exitCode = code;
    child.emit('exit', code, null);
  };
  return child;
}

// openPage with a fake spawn; gives the promise and what the fakes saw.
function open(options = {}, child = fakeChild()) {
  const seen = {
    spawns: [], kills: [], priorities: [], lines: [], ends: 0,
  };
  const promise = openPage({
    env: { KSPROXY_CONFIG_DIR: '/cfg', KSPROXY_STATE_DIR: '/st', OTHER: 'x' },
    spawn: (...args) => { seen.spawns.push(args); return child; },
    kill: (pid, signal) => { seen.kills.push([pid, signal]); },
    setPriority: (pid, value) => { seen.priorities.push([pid, value]); },
    onLine: (line) => seen.lines.push(line),
    onEnd: () => { seen.ends += 1; },
    allowed: NODE24,
    ...options,
  });
  return { promise, seen, child };
}

const tick = () => new Promise((resolve) => { setImmediate(resolve); });

test('the defaults: five seconds, 64 KiB, five names', () => {
  assert.equal(READY_MS, 5000);
  assert.equal(MAX_WAITING, 65536);
  assert.equal(MAX_LINE, 65536);
  assert.deepEqual(PAGE_ENV, ['HOME', 'KSPROXY_CONFIG_DIR', 'XDG_CONFIG_HOME', 'KSPROXY_STATE_DIR', 'TZ']);
  assert.ok(fs.existsSync(path.join(CODE_DIR, 'src', 'web', 'main.js')));
});

test('ready, then the address; the program, its flags and its options', async () => {
  const { promise, seen, child } = open();
  child.say({ ready: { port: 52144, key: KEY } });
  const page = await promise;
  assert.equal(page.address, `http://127.0.0.1:52144/#k=${KEY}`);
  assert.equal(typeof page.send, 'function');
  assert.equal(typeof page.close, 'function');
  const [[program, args, options]] = seen.spawns;
  assert.equal(program, process.execPath);
  assert.deepEqual(args.slice(0, 3), ['--disable-sigusr1', '--max-old-space-size=64', '--permission']);
  assert.equal(args.at(-1), path.join(REAL_CODE, 'src', 'web', 'main.js'));
  assert.ok(args.includes(`--allow-fs-read=${path.join(REAL_CODE, 'src')}/*`));
  assert.deepEqual(options, { detached: true, stdio: ['pipe', 'pipe', 'ignore'], env: { KSPROXY_CONFIG_DIR: '/cfg', KSPROXY_STATE_DIR: '/st' } });
  assert.deepEqual(seen.priorities, [[4242, 10]]);
  assert.equal(child.unrefs, 3);
  page.close();
  assert.deepEqual(seen.kills, [[4242, 'SIGKILL']]);
});

test('a Node that lists --allow-net: it is added', async () => {
  const { promise, seen, child } = open({ allowed: ALL });
  child.say({ ready: { port: 1, key: KEY } });
  (await promise).close();
  assert.ok(seen.spawns[0][1].includes('--allow-net'));
});

test('a spawn that throws, or that emits error, gives a failure and no signal', async () => {
  const thrown = await openPage({ spawn: () => { throw new Error('/secret/path'); }, allowed: NODE24 });
  assert.deepEqual(thrown, { failed: REASONS.noStart });
  const { promise, seen, child } = open({}, fakeChild({ pid: null }));
  child.emit('error', new Error('ENOENT /x'));
  assert.deepEqual(await promise, { failed: REASONS.noStart });
  assert.deepEqual(seen.kills, []);
  assert.deepEqual(seen.priorities, []);
  child.emit('error', new Error('again'));
});

test('a process that ends before its address', async () => {
  const { promise, seen, child } = open();
  child.end(3);
  assert.deepEqual(await promise, { failed: REASONS.ended });
  assert.deepEqual(seen.kills, [], 'a process that ended is not signalled');
  assert.equal(seen.ends, 0);
});

test('no address within the time: the page is killed', async () => {
  const { promise, seen, child } = open({ readyMs: 30 });
  assert.deepEqual(await promise, { failed: 'timed out after 1 second with no address' });
  assert.deepEqual(seen.kills, [[4242, 'SIGKILL']]);
  assert.ok(child.stdin.destroyed && child.stdout.destroyed);
  child.signalCode = 'SIGKILL';
  child.emit('exit', null, 'SIGKILL');
  assert.equal(seen.ends, 0);
});

test('an abort of the wait: no more waiting, the timer cleared, the page killed, a later abort or a late line changes nothing', async () => {
  const control = new AbortController();
  const { promise, seen, child } = open({ readyMs: 60000, signal: control.signal });
  control.abort();
  assert.deepEqual(await promise, { failed: REASONS.stopped });
  assert.deepEqual(seen.kills, [[4242, 'SIGKILL']]);
  assert.ok(child.stdin.destroyed && child.stdout.destroyed);
  // Already aborted before the call: the same, at once.
  const early = open({ readyMs: 60000, signal: AbortSignal.abort() });
  assert.deepEqual(await early.promise, { failed: REASONS.stopped });
  assert.deepEqual(early.seen.kills, [[4242, 'SIGKILL']]);
  // After the address an abort does nothing.
  const late = new AbortController();
  const ok = open({ signal: late.signal });
  ok.child.say({ ready: { port: 5, key: KEY } });
  const page = await ok.promise;
  late.abort();
  assert.deepEqual(ok.seen.kills, []);
  page.close();
});

test('without readyMs the default limit applies', async () => {
  const { promise, child } = open({ readyMs: undefined });
  child.end(1);
  assert.deepEqual(await promise, { failed: REASONS.ended });
});

test('setPriority that throws, and a kill that throws, are no failure', async () => {
  const { promise, child } = open({
    setPriority: () => { throw new Error('EACCES'); },
    kill: () => { throw new Error('ESRCH'); },
  });
  child.say({ ready: { port: 9, key: KEY } });
  const page = await promise;
  assert.ok(page.address);
  page.close();
});

test('only a well-formed ready line counts; other lines before it are ignored', async () => {
  const { promise, seen, child } = open();
  for (const ready of [null, 'x', { port: 1.5, key: KEY }, { port: 0, key: KEY }, { port: 65536, key: KEY },
    { port: 80, key: 7 }, { port: 80, key: KEY.toUpperCase() }]) child.say({ ready });
  child.say('not json\n[1]\n');
  child.say({ other: 1 });
  await tick();
  child.say(`{"ready":{"port":65535,"key":"${KEY}"}}\n{"after":1}\nbad\n`);
  const page = await promise;
  assert.equal(page.address, `http://127.0.0.1:65535/#k=${KEY}`);
  await tick();
  assert.deepEqual(seen.lines, [{ after: 1 }]);
  page.close();
});

test('lines after the address go to onLine, until close; a close inside onLine drops the rest', async () => {
  let page = null;
  const { promise, seen, child } = open({ onLine: (line) => { seen.lines.push(line); if (line.stop) page.close(); } });
  child.say({ ready: { port: 9, key: KEY } });
  page = await promise;
  await tick();
  child.say('{"a":1}\n{"stop":true}\n{"b":2}\n');
  await tick();
  assert.deepEqual(seen.lines, [{ a: 1 }, { stop: true }]);
});

test('the page ends by itself: onEnd once; after close() no onEnd', async () => {
  const one = open();
  one.child.say({ ready: { port: 9, key: KEY } });
  const page = await one.promise;
  one.child.end(0);
  one.child.emit('exit', 0, null);
  await tick();
  assert.equal(one.seen.ends, 1);
  page.close();
  assert.deepEqual(one.seen.kills, [], 'an ended process is not signalled');
  page.send({ project: 'shop' });

  // Without onEnd, and with errors of the pipes: nothing happens in start.
  const bare = open({ onEnd: undefined, onLine: undefined });
  bare.child.say({ ready: { port: 9, key: KEY } });
  await bare.promise;
  bare.child.say({ unheard: 1 });
  bare.child.stdout.emit('error', new Error('EPIPE'));
  bare.child.stdin.emit('error', new Error('EPIPE'));
  await tick();
  bare.child.end(0);
  assert.equal(bare.seen.ends, 0);

  const two = open();
  two.child.say({ ready: { port: 9, key: KEY } });
  const second = await two.promise;
  second.close();
  second.close();
  two.child.signalCode = 'SIGKILL';
  two.child.emit('exit', null, 'SIGKILL');
  assert.equal(two.seen.ends, 0);
  assert.equal(two.seen.kills.length, 1, 'close is idempotent');
});

test('send writes one JSON line and never waits; what is not JSON or too long is dropped', async () => {
  const { promise, child, seen } = open();
  child.say({ ready: { port: 9, key: KEY } });
  const page = await promise;
  page.send({ project: 'shop' });
  page.send({ big: 1n });
  page.send(undefined);
  page.send({ long: 'x'.repeat(MAX_LINE) });
  page.send({ stopping: true });
  await tick();
  assert.equal(child.stdin.lines.join(''), '{"project":"shop"}\n{"stopping":true}\n');
  assert.deepEqual(seen.kills, []);
  page.close();
});

test('more than 64 KiB waiting on standard input: the page is closed', async () => {
  const child = fakeChild({ deaf: true });
  const { promise, seen } = open({}, child);
  child.say({ ready: { port: 9, key: KEY } });
  const page = await promise;
  for (let i = 0; i < 20 && seen.kills.length === 0; i += 1) page.send({ fill: 'x'.repeat(10000) });
  assert.deepEqual(seen.kills, [[4242, 'SIGKILL']]);
  assert.ok(child.stdin.destroyed);
  page.send({ after: true });
});

test('a code folder that cannot be read, or a permission that fails, gives a failure before any spawn', async () => {
  let spawned = 0;
  const spawn = () => { spawned += 1; };
  assert.deepEqual(await openPage({ codeDir: '/nowhere/ksproxy', spawn, allowed: NODE24 }), { failed: REASONS.noCode });
  assert.deepEqual(await openPage({ spawn, allowed: new Set() }), { failed: REASONS.noSwitch });
  assert.equal(spawned, 0);
});

test('nodeFlags: the flags this Node lists, --allow-net only when it lists it, whatever its version', () => {
  assert.ok(nodeFlags().has('--permission'));
  const flags = new Set(['--permission']);
  assert.ok(!nodeFlags({ allowedNodeEnvironmentFlags: flags, versions: { node: '26.0.0' } }).has('--allow-net'));
  assert.ok(!nodeFlags({ allowedNodeEnvironmentFlags: flags, versions: { node: '24.9.1' } }).has('--allow-net'));
  assert.ok(nodeFlags({ allowedNodeEnvironmentFlags: new Set(['--allow-net']), versions: { node: '25.0.0' } }).has('--allow-net'));
  assert.ok(nodeFlags({ allowedNodeEnvironmentFlags: new Set(['--allow-net']), versions: { node: '24.0.0' } }).has('--allow-net'));
});

test('pageEnv and spawnOptions keep only the five names that are set', () => {
  const env = {
    HOME: '/h', KSPROXY_CONFIG_DIR: '/c', XDG_CONFIG_HOME: '/x', KSPROXY_STATE_DIR: '/s', TZ: 'UTC', PATH: '/bin', SECRET: 'v',
  };
  assert.deepEqual(pageEnv(env), {
    HOME: '/h', KSPROXY_CONFIG_DIR: '/c', XDG_CONFIG_HOME: '/x', KSPROXY_STATE_DIR: '/s', TZ: 'UTC',
  });
  assert.deepEqual(pageEnv({ PATH: '/bin' }), {});
  assert.deepEqual(spawnOptions({ TZ: 'UTC' }), { detached: true, stdio: ['pipe', 'pipe', 'ignore'], env: { TZ: 'UTC' } });
});

test('permissionFlags: each folder as DIR/*, the two files alone, --allow-net only when allowed', () => {
  const env = { KSPROXY_CONFIG_DIR: '/cfg dir', KSPROXY_STATE_DIR: '/st' };
  const want = ['--permission', '--allow-fs-read=/code/src/*', '--allow-fs-read=/cfg dir/projects/*',
    '--allow-fs-read=/st/session/*', '--allow-fs-read=/st/logs/*', '--allow-fs-read=/st/p/*', '--allow-fs-read=/st/listen/*',
    '--allow-fs-read=/code/package.json', '--allow-fs-read=/cfg dir/inventory.json'];
  assert.deepEqual(permissionFlags({ env, codeDir: '/code', allowed: NODE24 }), { flags: want });
  assert.deepEqual(permissionFlags({ env, codeDir: '/code', allowed: ALL }), { flags: [...want, '--allow-net'] });
  const xdg = permissionFlags({ env: { XDG_CONFIG_HOME: '/x', KSPROXY_STATE_DIR: '/st' }, codeDir: '/code', allowed: NODE24 });
  assert.ok(xdg.flags.includes('--allow-fs-read=/x/ksproxy/projects/*'));
  assert.ok(!xdg.flags.some((flag) => flag.includes('vault')));
  assert.deepEqual(permissionFlags({ env, codeDir: '/code', allowed: new Set(['--allow-net']) }), { error: REASONS.noSwitch });
});

test('permissionFlags: a comma or a star in any folder name refuses the page', () => {
  for (const env of [{ KSPROXY_CONFIG_DIR: '/a,b', KSPROXY_STATE_DIR: '/st' }, { KSPROXY_CONFIG_DIR: '/c', KSPROXY_STATE_DIR: '/s*' }]) {
    assert.deepEqual(permissionFlags({ env, codeDir: '/code', allowed: NODE24 }), { error: REASONS.unsafeName });
  }
  const env = { KSPROXY_CONFIG_DIR: '/c', KSPROXY_STATE_DIR: '/s' };
  assert.deepEqual(permissionFlags({ env, codeDir: '/my,code', allowed: NODE24 }), { error: REASONS.unsafeName });
});

test('permissionFlags: the store never lies inside a folder the page reads, nor such a folder in the store', () => {
  const refused = (env, codeDir = '/code') => permissionFlags({ env, codeDir, allowed: NODE24 }).error;
  assert.equal(refused({ KSPROXY_CONFIG_DIR: '/c', KSPROXY_STATE_DIR: '/c/projects/s' }), REASONS.store);
  assert.equal(refused({ KSPROXY_CONFIG_DIR: '/c', KSPROXY_STATE_DIR: '/code/src/s' }), REASONS.store);
  assert.equal(refused({ KSPROXY_CONFIG_DIR: '/s/vault/c', KSPROXY_STATE_DIR: '/s' }), REASONS.store);
  assert.equal(refused({ KSPROXY_CONFIG_DIR: '/c', KSPROXY_STATE_DIR: '/s' }, '/s/vault'), REASONS.store);
  assert.equal(refused({ KSPROXY_CONFIG_DIR: '/c', KSPROXY_STATE_DIR: '/s' }), undefined);
  // A neighbour whose name only starts the same is no problem.
  assert.equal(refused({ KSPROXY_CONFIG_DIR: '/c', KSPROXY_STATE_DIR: '/c/projectsX' }), undefined);
});

test('permissionFlags: a linked folder that leads into the store is refused too', () => {
  const base = fs.realpathSync(tempDir('ks-web-link-'));
  const state = path.join(base, 'state');
  const config = path.join(base, 'config');
  fs.mkdirSync(path.join(state, 'vault'), { recursive: true });
  fs.mkdirSync(config);
  fs.symlinkSync(state, path.join(config, 'projects'));
  const env = { KSPROXY_CONFIG_DIR: config, KSPROXY_STATE_DIR: state };
  assert.deepEqual(permissionFlags({ env, codeDir: '/code', allowed: NODE24 }), { error: REASONS.store });
});

test('lineSplitter: whole lines across chunks; a line longer than the limit is dropped whole', () => {
  const lines = [];
  const take = lineSplitter((line) => lines.push(line), 5);
  take('ab');
  take('c\n12345\n');
  take('toolong');
  take('stillpart\nok\n123456\nend');
  take('\n');
  assert.deepEqual(lines, ['abc', '12345', 'ok', 'end']);
  const big = [];
  lineSplitter((line) => big.push(line))('x\n');
  assert.deepEqual(big, ['x']);
});

test('parseLine: a plain object or null', () => {
  assert.deepEqual(parseLine('{"a":1}'), { a: 1 });
  for (const text of ['', 'x', '[1]', 'null', '3', '"s"']) assert.equal(parseLine(text), null);
});

const timeouts = () => process.getActiveResourcesInfo().filter((name) => name === 'Timeout').length;

test('lines in the same chunk as the address wait until the promise is resolved, so onLine can use the page', async () => {
  let page = null;
  const used = [];
  const { promise, child, seen } = open({
    onLine: (line) => {
      if (line.boom) throw new Error('boom');
      used.push(page !== null);
      page.send({ got: line.a });
    },
    onEnd: () => { seen.ends += 1; throw new Error('boom'); },
  });
  child.say(`{"ready":{"port":9,"key":"${KEY}"}}\n{"a":1}\n{"boom":true}\n{"a":2}\n`);
  page = await promise;
  await tick();
  await tick();
  assert.deepEqual(used, [true, true]);
  assert.equal(child.stdin.lines.join(''), '{"got":1}\n{"got":2}\n');
  child.end(0);
  assert.equal(seen.ends, 1, 'a throw of onEnd is ignored');
});

test('an end right after the address waits for the lines before it; a close right after the await drops both', async () => {
  const early = open();
  early.child.say(`{"ready":{"port":9,"key":"${KEY}"}}\n{"a":1}\n`);
  await early.promise;
  early.child.end(0);
  assert.equal(early.seen.ends, 0);
  await tick();
  await tick();
  assert.deepEqual(early.seen.lines, [{ a: 1 }]);
  assert.equal(early.seen.ends, 1);

  const { promise, child, seen } = open();
  child.say(`{"ready":{"port":9,"key":"${KEY}"}}\n{"a":1}\n`);
  const page = await promise;
  child.end(0);
  page.close();
  await tick();
  await tick();
  assert.deepEqual(seen.lines, []);
  assert.equal(seen.ends, 0);
});

test('a throw after the spawn: the child is killed, a failure, no rejection', async () => {
  const child = fakeChild();
  child.stdout.setEncoding = () => { throw new Error('/x/y'); };
  const { promise, seen } = open({}, child);
  assert.deepEqual(await promise, { failed: REASONS.noStart });
  assert.deepEqual(seen.kills, [[4242, 'SIGKILL']]);
  const broken = fakeChild();
  broken.unref = () => { throw new Error('no unref'); };
  broken.stdin.destroy = () => { throw new Error('no destroy'); };
  const second = open({}, broken);
  assert.deepEqual(await second.promise, { failed: REASONS.noStart });
  assert.deepEqual(second.seen.kills, [[4242, 'SIGKILL']]);
});

test('the timer of the wait is cleared at the address, so start can end at once', async () => {
  const before = timeouts();
  const { promise, child } = open();
  assert.equal(timeouts(), before + 1);
  child.say({ ready: { port: 9, key: KEY } });
  const page = await promise;
  assert.equal(timeouts(), before);
  page.close();
});

test('send after close() writes nothing', async () => {
  const { promise, child } = open();
  child.say({ ready: { port: 9, key: KEY } });
  const page = await promise;
  let writes = 0;
  child.stdin.write = () => { writes += 1; return true; };
  page.send({ a: 1 });
  assert.equal(writes, 1);
  page.close();
  page.send({ b: 2 });
  assert.equal(writes, 1);
});

test('nodeOptions: each flag in double quotes, so that Node reads back every sign of a folder name', () => {
  assert.equal(nodeOptions(['--a', '--b=/x y']), '"--a" "--b=/x y"');
  assert.equal(nodeOptions(['--b=a"b\\c']), '"--b=a\\"b\\\\c"');
  const dir = '/tmp/a b/"c\\d';
  const code = `process.stdout.write(JSON.stringify([process.permission.has('fs.read', ${JSON.stringify(`${dir}/x`)}), process.permission.has('fs.read', '/etc/passwd')]))`;
  const r = spawnSync(process.execPath, ['-e', code], { encoding: 'utf8', env: { NODE_OPTIONS: nodeOptions(['--permission', `--allow-fs-read=${dir}/*`]) } });
  assert.equal(r.stdout, '[true,false]', r.stderr);
});

test('inside a program file: the program starts itself without words, the part and the flags of Node in its environment', async () => {
  const { promise, seen, child } = open({ inProgram: true, codeDir: '/nowhere/ksproxy', allowed: ALL });
  child.say({ ready: { port: 52144, key: KEY } });
  (await promise).close();
  const [[program, args, options]] = seen.spawns;
  assert.equal(program, process.execPath);
  assert.deepEqual(args, []);
  const { NODE_OPTIONS, ...env } = options.env;
  assert.deepEqual(env, { KSPROXY_CONFIG_DIR: '/cfg', KSPROXY_STATE_DIR: '/st', KSPROXY_PART: 'page' });
  assert.ok(NODE_OPTIONS.startsWith('"--max-old-space-size=64" "--permission" '), NODE_OPTIONS);
  assert.ok(NODE_OPTIONS.includes('"--allow-fs-read=/cfg/projects/*"'));
  assert.ok(NODE_OPTIONS.includes('"--allow-fs-read=/cfg/inventory.json"'));
  assert.ok(NODE_OPTIONS.endsWith('"--allow-net"'));
  assert.ok(!NODE_OPTIONS.includes('nowhere'));
  assert.ok(!NODE_OPTIONS.includes('package.json'));
});

test('permissionFlags without a code folder: only the folders of ksproxy', () => {
  const { flags } = permissionFlags({ env: { KSPROXY_CONFIG_DIR: '/cfg', KSPROXY_STATE_DIR: '/st' }, codeDir: null, allowed: NODE24 });
  assert.deepEqual(flags, ['--permission', '--allow-fs-read=/cfg/projects/*', '--allow-fs-read=/st/session/*',
    '--allow-fs-read=/st/logs/*', '--allow-fs-read=/st/p/*', '--allow-fs-read=/st/listen/*', '--allow-fs-read=/cfg/inventory.json']);
});

test('the reasons that the page cannot start, as start prints them', () => {
  assert.equal(REASONS.ended, 'the page process stopped');
  assert.equal(REASONS.noSwitch, 'this Node has no permission switch');
  assert.equal(REASONS.store, 'the store would be readable');
  assert.equal(REASONS.noCode, 'the code folder could not be read');
});
