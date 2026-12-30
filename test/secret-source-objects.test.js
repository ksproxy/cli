import test from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { InventoryError } from '../src/inventory/checks.js';
import {
  endPrograms, programsBelow, run, signalEach,
} from '../src/server/exec.js';
import { SECRET_COMMAND_MS, SECRET_MAX_BYTES, UNUSABLE_VALUE, valueOf } from '../src/secrets/secret-command.js';
import { checkSource, secretSources } from '../src/secrets/secret-sources.js';
import { tempDir } from './temp.js';

// The source objects of the inventory, { from, key } and { from, args }: their form (checkSource), and their values
// (read of secretSources), beside the old fields (lookup).

const NAME = 'SHOP_DB_PASSWORD';
const AT = 'postgres "shop-db": credentials.password';
const VALUE = 'made-up-value-4711';
const NOT_SET = `secrets ${NAME} is not set; run ksproxy secrets set ${NAME}`;
const secret = { from: 'secret', key: NAME };
const env = { from: 'env', key: NAME };
const WHOLE = 'x'.repeat(SECRET_MAX_BYTES);

const refusal = (raw, ...more) => {
  try {
    checkSource(raw, AT, ...more);
  } catch (err) {
    assert.ok(err instanceof InventoryError);
    return err.message;
  }
  return null;
};

// One project: items are those of the store; answers are typed in order, null being a cancel. lock(fn) stands for the
// terminal lock and counts its uses.
function setup({
  held = {}, commands = {}, items = {}, answers = [], canAsk = true, ask = true, signal, runner, commandEnv = { PATH: process.env.PATH },
  readResult, writeResult = { ok: true }, commandsOnTerminal, beforeStore,
} = {}) {
  const seen = {
    asked: [], reads: [], writes: [], said: [], locks: 0,
  };
  const terminal = {
    canAsk,
    async exclusive(fn) {
      seen.locks += 1;
      return fn();
    },
    async ask(prompt) {
      seen.asked.push(prompt);
      const answer = answers.shift();
      return answer === null ? { cancelled: true } : { value: answer };
    },
  };
  const vault = {
    async read(type, name) {
      seen.reads.push([type, name]);
      if (readResult) return readResult;
      return Object.hasOwn(items, name) ? { value: items[name], written: '2026-12-01' } : { missing: true };
    },
    async write(type, name, value) {
      seen.writes.push([type, name, value]);
      return writeResult;
    },
  };
  const sources = secretSources({
    held: new Map(Object.entries(held)),
    commands,
    commandEnv,
    vault,
    terminal,
    ask,
    signal,
    say: (text) => seen.said.push(text),
    runner,
    commandsOnTerminal,
    beforeStore,
    now: () => new Date('2026-12-22T00:00:00.000Z'),
  });
  return { sources, seen };
}

// A bash source run without the terminal, by the real bash.
const bash = (args, options = {}) => setup({ commandsOnTerminal: false, ...options }).sources.read(checkSource({ from: 'bash', args }, AT), 'shop-db');
const file = (key) => setup().sources.read(checkSource({ from: 'file', key }, AT), 'shop-db');

test('checkSource gives a frozen copy of each form', () => {
  for (const raw of [secret, env, { from: 'file', key: '/srv/shop/key' }, { from: 'bash', args: 'pass show shop/db | head -1' }]) {
    const got = checkSource(raw, AT);
    assert.deepEqual(got, raw);
    assert.notEqual(got, raw);
    assert.ok(Object.isFrozen(got));
  }
  assert.deepEqual(checkSource({ key: '~/shop/key', from: 'file' }, AT), { from: 'file', key: path.join(os.homedir(), 'shop/key') });
  assert.equal(checkSource({ from: 'secret', key: 'A'.repeat(64) }, AT).key.length, 64);
});

test('checkSource refuses anything that is no object, and never repeats it', () => {
  for (const raw of ['hunter2', 4711, null, undefined, ['hunter2'], true]) {
    assert.equal(refusal(raw), `${AT}: must be { from, key }, never the value itself`);
    assert.equal(refusal(raw, 'password'), `${AT}: must be { from, key }, never the password itself`);
  }
});

test('checkSource refuses an unknown from and any other set of keys, and never repeats them', () => {
  const from = `${AT}: from: must be "secret", "env", "file" or "bash"`;
  for (const raw of [{}, { key: NAME }, { from: 'hunter2', key: NAME }, { from: ['env'], key: NAME }, { from: 'constructor', key: NAME }, { from: null }]) {
    assert.equal(refusal(raw), from);
  }
  const keys = (word, field) => `${AT}: with "from": "${word}", the fields must be exactly "from" and "${field}"`;
  assert.equal(refusal({ from: 'env' }), keys('env', 'key'));
  assert.equal(refusal({ from: 'secret', args: NAME }), keys('secret', 'key'));
  assert.equal(refusal({ from: 'secret', key: NAME, hunter2: 'x' }), keys('secret', 'key'));
  assert.equal(refusal({ from: 'file', args: '/srv/key' }), keys('file', 'key'));
  assert.equal(refusal({ from: 'bash', key: 'echo a' }), keys('bash', 'args'));
  assert.equal(refusal(JSON.parse(`{ "from": "bash", "args": "echo a", "__proto__": "hunter2" }`)), keys('bash', 'args'));
});

test('checkSource: the name of secret and env has the rule of tokenEnv, and is never repeated', () => {
  for (const from of ['secret', 'env']) {
    for (const key of ['hunter2', '', '1ABC', 'KSPROXY_TOKEN', 'PATH', 'SSH_HUNTER2', 'NPM_HUNTER2', 'A'.repeat(65), [NAME], 7, null, `${NAME}\n`]) {
      assert.equal(refusal({ from, key }), `${AT}: key: must be a name of capitals, digits and "_", at most 64, that does not start with a digit or KSPROXY_ and is not a variable the session needs, such as PATH`);
    }
  }
});

test('checkSource: the path of file is absolute or after ~/, the args of bash one line; neither is repeated', () => {
  assert.equal(refusal({ from: 'file', key: 'hunter2' }), `${AT}: key: must be an absolute path or start with "~/"`);
  for (const key of ['', 7]) assert.equal(refusal({ from: 'file', key }), `${AT}: key: must be a non-empty path`);
  for (const key of ['/hunter2\n', '/hunter2\u0000', '~/hunter2\u001b', '/hunter2\u007f']) {
    assert.equal(refusal({ from: 'file', key }), `${AT}: key: must not contain a control character`);
  }
  for (const args of ['', ' \t', 'echo hunter2\necho b', 'echo hunter2\r', 'echo hunter2\u0000', ['echo', 'hunter2'], 7]) {
    assert.equal(refusal({ from: 'bash', args }), `${AT}: args: must be one line that is not empty`);
  }
});

test('valueOf: one line end off, 1 byte to 64 KiB of UTF-8 without NUL', () => {
  const of = (text) => valueOf(Buffer.from(text));
  assert.deepEqual(of('a\r\n'), { value: 'a' });
  assert.deepEqual(of('a\n\n'), { value: 'a\n' });
  assert.deepEqual(of('\uFEFFa'), { value: '\uFEFFa' });
  assert.deepEqual(of(`${WHOLE}\r\n`), { value: WHOLE });
  for (const text of ['', '\n', '\r\n']) assert.deepEqual(of(text), { empty: true });
  for (const text of [`${WHOLE}x`, `${WHOLE}\n\n`, 'a\u0000b']) assert.deepEqual(of(text), { unusable: true });
  assert.deepEqual(valueOf(Buffer.from([0x61, 0xff])), { unusable: true });
});

test('secret: the store alone, never the variable or the command of the same name', async () => {
  const s = setup({ held: { [NAME]: 'from-env' }, commands: { [NAME]: { command: ['op'] } }, items: { [NAME]: `${VALUE}\n` } });
  assert.deepEqual(await s.sources.read(secret, 'shop-db'), { value: VALUE, from: 'store' });
  assert.deepEqual(await s.sources.read({ ...secret }, 'other-db'), { value: VALUE, from: 'store' });
  assert.deepEqual(s.seen.reads, [['secret', NAME]]);
  assert.deepEqual(s.seen.asked, []);
  assert.deepEqual(s.sources.origins(), [{ name: NAME, source: 'store', since: '2026-12-01' }]);
});

test('secret: not remembered, it is asked once in a terminal and remembered once', async () => {
  const s = setup({ answers: [VALUE] });
  const got = await Promise.all([s.sources.read(secret, 'shop-db'), s.sources.read(secret, 'other-db')]);
  assert.deepEqual(got, [{ value: VALUE, from: 'typed' }, { value: VALUE, from: 'typed' }]);
  assert.deepEqual(s.seen.asked, [`${NAME} for shop-db (hidden, Enter to skip): `]);
  assert.deepEqual(s.seen.writes, []);
  await s.sources.remember([secret]);
  await s.sources.remember([secret]);
  assert.deepEqual(s.seen.writes, [['secret', NAME, VALUE]]);
  assert.deepEqual(s.seen.said, [`remembered ${NAME}`]);
  assert.deepEqual(s.sources.origins(), [{ name: NAME, source: 'typed', since: '2026-12-22T00:00:00.000Z' }]);
});

test('secret: no answer, or nothing that could ask, names the command that sets it', async () => {
  for (const answer of ['', null]) {
    const s = setup({ answers: [answer] });
    assert.deepEqual(await s.sources.read(secret, 'shop-db'), { error: NOT_SET });
    assert.deepEqual(s.sources.origins(), []);
  }
  for (const options of [{ ask: false }, { canAsk: false }]) {
    const s = setup(options);
    assert.deepEqual(await s.sources.read(secret, 'shop-db'), { error: NOT_SET, unasked: true });
    assert.deepEqual(s.seen.asked, []);
  }
});

test('secret: a locked store and a value that cannot be used give a text without the value', async () => {
  const again = `; replace it with ksproxy secrets set ${NAME}`;
  const of = (options) => setup(options).sources.read(secret, 'shop-db');
  assert.deepEqual(await of({ readResult: { error: 'the store is locked' } }), { error: 'the store is locked' });
  assert.deepEqual(await of({ items: { [NAME]: 7 } }), { error: `${NAME}: could not read the remembered value${again}` });
  assert.deepEqual(await of({ items: { [NAME]: '\n' } }), { error: `secrets ${NAME} is empty${again}` });
  assert.deepEqual(await of({ items: { [NAME]: `${VALUE}\u0000` } }), { error: `secrets ${NAME} holds ${UNUSABLE_VALUE}${again}` });
});

test('secret: a typed value that cannot be used is not remembered', async () => {
  const s = setup({ answers: [`${VALUE}\u0000`] });
  assert.deepEqual(await s.sources.read(secret, 'shop-db'), { error: `secrets ${NAME} holds ${UNUSABLE_VALUE}` });
  await s.sources.remember([secret]);
  assert.deepEqual(s.seen.writes, []);
});

test('secret: an old field and a source of one name share the store, the question and the write', async () => {
  const s = setup({ answers: [VALUE] });
  assert.deepEqual(await s.sources.lookup(NAME, 'old-db'), { value: VALUE, from: 'typed' });
  assert.deepEqual(await s.sources.read(secret, 'shop-db'), { value: VALUE, from: 'typed' });
  assert.equal(s.seen.asked.length, 1);
  assert.equal(s.seen.reads.length, 1);
  await s.sources.remember([NAME, secret]);
  assert.equal(s.seen.writes.length, 1);
  assert.deepEqual(s.sources.origins(), [{ name: NAME, source: 'typed', since: '2026-12-22T00:00:00.000Z' }]);
  s.sources.clear();
  assert.deepEqual(s.sources.origins(), []);
  // Each has its own text for no value.
  const none = setup({ answers: [''] });
  assert.deepEqual(await none.sources.lookup(NAME, 'old-db'), { error: `${NAME} is not set` });
  assert.deepEqual(await none.sources.read(secret, 'shop-db'), { error: NOT_SET });
  assert.equal(none.seen.asked.length, 1);
});

test('secret: a target that opened with the variable of an old field does not remember what was typed for a source', async () => {
  const s = setup({ held: { [NAME]: 'from-env' }, answers: [VALUE] });
  assert.deepEqual(await s.sources.lookup(NAME, 'old-db'), { value: 'from-env', from: 'env' });
  assert.deepEqual(await s.sources.read(secret, 'shop-db'), { value: VALUE, from: 'typed' });
  await s.sources.remember([NAME]);
  assert.deepEqual(s.seen.writes, []);
  assert.deepEqual(s.sources.origins(), [{ name: NAME, source: 'env', since: null }, { name: NAME, source: 'typed', since: null }]);
});

test('after a stop, secret reads no store and asks nothing, and bash runs nothing', async () => {
  const calls = [];
  const s = setup({ signal: AbortSignal.abort(), runner: async (...args) => calls.push(args) });
  assert.deepEqual(await s.sources.read(secret, 'shop-db'), { error: NOT_SET });
  assert.deepEqual(await s.sources.read({ from: 'bash', args: 'echo a' }, 'shop-db'), { error: 'bash: stopped' });
  assert.deepEqual([s.seen.reads, s.seen.asked, calls], [[], [], []]);
});

test('beforeStore is told once for the old fields and the sources together, and never for the other sources', async () => {
  let told = 0;
  const s = setup({ held: { OTHER: 'x' }, items: { [NAME]: VALUE }, beforeStore: () => { told += 1; } });
  await s.sources.read({ from: 'env', key: 'OTHER' }, 'shop-db');
  await s.sources.read({ from: 'file', key: '/no/such/file' }, 'shop-db');
  assert.equal(told, 0);
  await s.sources.read(secret, 'shop-db');
  await s.sources.lookup('JIRA_TOKEN', 'jira');
  assert.equal(told, 1);
});

test('env: that variable and nothing else, not the command, the store or a question', async () => {
  const of = (value) => setup({
    held: { [NAME]: value }, commands: { [NAME]: { command: ['op'] } }, items: { [NAME]: 'from-store' }, answers: ['typed'],
  });
  const s = of(`${VALUE}\n`);
  assert.deepEqual(await s.sources.read(env, 'shop-db'), { value: VALUE, from: 'env' });
  assert.deepEqual(s.sources.origins(), [{ name: NAME, source: 'env', since: null }]);
  for (const value of [undefined, '']) {
    const none = of(value);
    assert.deepEqual(await none.sources.read(env, 'shop-db'), { error: `env ${NAME} is not set` });
    assert.deepEqual([none.seen.reads, none.seen.asked], [[], []]);
  }
  assert.deepEqual(await of('\n').sources.read(env, 'shop-db'), { error: `env ${NAME} is empty` });
  // A byte that is not UTF-8, as Node gives it.
  assert.deepEqual(await of('made\uFFFDup').sources.read(env, 'shop-db'), { error: `env ${NAME} holds ${UNUSABLE_VALUE}` });
  assert.deepEqual(await of(`${WHOLE}x`).sources.read(env, 'shop-db'), { error: `env ${NAME} holds ${UNUSABLE_VALUE}` });
});

test('file: its content, also through a link, with one line end off', async () => {
  const dir = tempDir('ksp-source-');
  const place = path.join(dir, 'key');
  fs.writeFileSync(place, 'line one\nline two\n');
  fs.symlinkSync(place, path.join(dir, 'link'));
  assert.deepEqual(await file(place), { value: 'line one\nline two', from: 'file' });
  assert.deepEqual(await file(path.join(dir, 'link')), { value: 'line one\nline two', from: 'file' });
});

test('file: a failure names no path and no content', { timeout: 20000 }, async () => {
  const dir = tempDir('ksp-source-');
  const write = (name, bytes) => {
    fs.writeFileSync(path.join(dir, name), bytes);
    return path.join(dir, name);
  };
  assert.deepEqual(await file(path.join(dir, 'gone')), { error: 'could not read the file (ENOENT)' });
  assert.deepEqual(await file(dir), { error: 'the file is not a regular file' });
  execFileSync('mkfifo', [path.join(dir, 'pipe')]);
  assert.deepEqual(await file(path.join(dir, 'pipe')), { error: 'the file is not a regular file' });
  assert.deepEqual(await file(write('empty', '\n')), { error: 'the file is empty' });
  assert.deepEqual(await file(write('large', `${WHOLE}x`)), { error: `the file holds ${UNUSABLE_VALUE}` });
  assert.deepEqual(await file(write('larger', `${WHOLE}xyz`)), { error: 'the file is larger than 64 KiB' });
  assert.deepEqual(await file(write('nul', `${VALUE}\u0000`)), { error: `the file holds ${UNUSABLE_VALUE}` });
});

test('file and bash have no name, so origins leaves them out', async () => {
  const place = path.join(tempDir('ksp-source-'), 'key');
  fs.writeFileSync(place, VALUE);
  const s = setup({ commandsOnTerminal: false });
  assert.equal((await s.sources.read({ from: 'file', key: place }, 'shop-db')).value, VALUE);
  assert.equal((await s.sources.read({ from: 'bash', args: `echo ${VALUE}` }, 'shop-db')).value, VALUE);
  assert.deepEqual(s.sources.origins(), []);
  await s.sources.remember([{ from: 'file', key: place }, { from: 'bash', args: `echo ${VALUE}` }, secret]);
  assert.deepEqual(s.seen.writes, []);
});

test('bash: the output of one line of shell, pipes included', { timeout: 20000 }, async () => {
  assert.deepEqual(await bash('printf "a b\\nc\\n" | tail -n 1'), { value: 'c', from: 'bash' });
  assert.deepEqual(await bash('x=made-up; echo "$x"; echo'), { value: 'made-up\n', from: 'bash' });
});

test('bash: a failure gives today\'s texts, never the output, the args or the standard error', { timeout: 20000 }, async () => {
  assert.deepEqual(await bash(`echo ${VALUE}; echo ${VALUE} >&2; exit 3`), { error: 'bash: the command failed (exit code 3)' });
  assert.deepEqual(await bash(`no-such-program-${VALUE}`), { error: 'bash: the command failed (exit code 127)' });
  assert.deepEqual(await bash('echo "'), { error: 'bash: the command failed (exit code 2)' });
  assert.deepEqual(await bash('true'), { error: 'bash: the command printed nothing' });
  assert.deepEqual(await bash(`printf '${VALUE}\\0'`), { error: `bash: the command printed ${UNUSABLE_VALUE}` });
  assert.deepEqual(await bash('kill -9 $$'), { error: 'bash: the command failed (signal SIGKILL)' });
  assert.deepEqual(await bash('echo a', { commandEnv: { PATH: '/no/such/folder' } }), { error: 'bash: the command failed (it could not start)' });
});

test('bash: its environment is commandEnv alone, and its input /dev/null without the terminal', { timeout: 20000 }, async () => {
  const got = await bash(`echo "[$${NAME}][$SHOP]"; cat`, { held: { [NAME]: VALUE }, commandEnv: { PATH: process.env.PATH, SHOP: 'lab' } });
  assert.deepEqual(got, { value: '[][lab]', from: 'bash' });
});

test('bash: the variables that change what bash runs or prints do not reach it', { timeout: 20000 }, async () => {
  const first = path.join(tempDir('ksp-source-'), 'first.sh');
  fs.writeFileSync(first, 'echo from-bash-env\n');
  const commandEnv = {
    PATH: process.env.PATH, BASH_ENV: first, ENV: first, SHELLOPTS: 'xtrace', BASHOPTS: 'extdebug', BASH_XTRACEFD: '1', SHOP: 'lab',
  };
  assert.deepEqual(await bash('echo "$SHOP[$BASH_ENV$ENV$BASH_XTRACEFD]"', { commandEnv }), { value: 'lab[]', from: 'bash' });
  // A command of the inventory's secrets gets the environment as before.
  const s = setup({ commandsOnTerminal: false, commandEnv, commands: { [NAME]: { command: ['printenv', 'BASH_ENV'] } } });
  assert.deepEqual(await s.sources.lookup(NAME, 'shop-db'), { value: first, from: 'command' });
});

const alive = (pid) => {
  try {
    process.kill(pid, 0);
    // A program that ended and waits for its parent is not alive.
    return !execFileSync('ps', ['-o', 'stat=', '-p', String(pid)], { encoding: 'utf8' }).startsWith('Z');
  } catch {
    return false;
  }
};
const until = async (check) => {
  const end = Date.now() + 10000;
  while (!check()) {
    assert.ok(Date.now() < end, 'timed out waiting');
    await new Promise((resolve) => { setTimeout(resolve, 20); });
  }
};

// On the terminal, a pipeline of a program that ends at SIGTERM and one that does not, each writing its pid: how it is
// stopped, and that nothing of it is left to read the terminal once read gave its result.
for (const [how, text] of [['the time limit', 'the command timed out after 120 seconds'], ['a stop', 'the command failed (signal SIGKILL)']]) {
  test(`bash on the terminal: ${how} ends every program of the line before the result`, { timeout: 30000 }, async () => {
    const dir = tempDir('ksp-source-');
    const pids = () => ['a', 'b'].map((name) => path.join(dir, name)).filter((place) => fs.existsSync(place) && fs.readFileSync(place, 'utf8') !== '')
      .map((place) => Number(fs.readFileSync(place, 'utf8')));
    const line = `sh -c 'echo $$ > ${dir}/a; exec sleep 300' | sh -c 'trap "" TERM; echo $$ > ${dir}/b; exec sleep 300'`;
    const controller = new AbortController();
    const runner = (program, args, options) => run(program, args, how === 'a stop' ? options : { ...options, timeoutMs: 1000 });
    const s = setup({ runner, signal: controller.signal });
    const pending = s.sources.read({ from: 'bash', args: line }, 'shop-db');
    await until(() => pids().length === 2);
    const both = pids();
    if (how === 'a stop') controller.abort();
    assert.deepEqual(await pending, { error: `bash: ${text}` });
    assert.equal(s.seen.locks, 1);
    await until(() => !both.some(alive));
  });
}

test('bash on the terminal: a program that the line starts after the first signal ends too', { timeout: 30000 }, async () => {
  const place = path.join(tempDir('ksp-source-'), 'pids');
  const runner = (program, args, options) => run(program, args, { ...options, timeoutMs: 1000 });
  const pid = `sh -c 'echo $$ >> ${place}; exec sleep 300'`;
  const got = await setup({ runner }).sources.read({ from: 'bash', args: `bash -c 'trap : TERM; while :; do sleep 0.1; ${pid.replaceAll("'", '"').replace('$$', '\\$\\$')}; done' | sh -c 'trap "" TERM; exec cat'` }, 'shop-db');
  assert.deepEqual(got, { error: 'bash: the command timed out after 120 seconds' });
  const pids = fs.readFileSync(place, 'utf8').trim().split('\n').map(Number);
  assert.ok(pids.length >= 2 && pids.every((one) => one > 1));
  await until(() => !pids.some(alive));
});

test('programsBelow: every program below a root, no other program with its number, none when ps cannot run', { timeout: 20000 }, async () => {
  const child = spawn('sh', ['-c', 'sh -c "sleep 300; true" & wait'], { stdio: 'ignore' });
  const root = new Map([[child.pid, NaN]]);
  try {
    await until(() => programsBelow(root).size === 3);
    const all = programsBelow(root);
    assert.deepEqual(programsBelow(all), all);
    assert.deepEqual(programsBelow(new Map([[child.pid, all.get(child.pid) - 5000]])), new Map());
    assert.deepEqual(programsBelow(root, '/no/such/ps'), null);
  } finally {
    for (const pid of programsBelow(root).keys()) process.kill(pid, 'SIGKILL');
  }
});

// Runs fn with a ps of its own first on PATH: a shell script, which finds the real one as $REAL.
const withPs = async (script, fn) => {
  const dir = tempDir('ksp-source-');
  const before = process.env.PATH;
  const real = execFileSync('sh', ['-c', 'command -v ps'], { encoding: 'utf8' }).trim();
  fs.writeFileSync(path.join(dir, 'ps'), `#!/bin/sh\nDIR=${dir}\nREAL=${real}\n${script}\n`, { mode: 0o755 });
  process.env.PATH = `${dir}${path.delimiter}${before}`;
  try {
    await fn();
  } finally {
    process.env.PATH = before;
  }
};

test('programsBelow: a ps without lstart is asked again without it, and any start fits', { timeout: 20000 }, async () => {
  const child = spawn('sleep', ['300'], { stdio: 'ignore' });
  try {
    await withPs('case "$*" in *lstart*) exit 1;; esac\nexec "$REAL" "$@"', async () => {
      assert.deepEqual(programsBelow(new Map([[child.pid, 7]])), new Map([[child.pid, NaN]]));
    });
    // A list without this process: no start can be compared.
    await withPs(`"$REAL" "$@" | sed "/^ *${process.pid} /d"`, async () => {
      assert.deepEqual(programsBelow(new Map([[child.pid, 7]])), new Map([[child.pid, NaN]]));
    });
    await withPs('exit 1', async () => assert.equal(programsBelow(new Map([[child.pid, 7]])), null));
  } finally {
    child.kill('SIGKILL');
  }
});

test('programsBelow: ps runs in UTC whatever TZ is, as the start of a process is read', { timeout: 20000 }, async () => {
  const child = spawn('sleep', ['300'], { stdio: 'ignore' });
  const before = process.env.TZ;
  try {
    process.env.TZ = 'Etc/GMT-14';
    await withPs('[ "$TZ" = UTC0 ] || exit 1\nexec "$REAL" "$@"', async () => {
      const start = programsBelow(new Map([[child.pid, NaN]])).get(child.pid);
      // In milliseconds after the start of this process; ps gives whole seconds.
      assert.ok(start >= -2000 && start <= process.uptime() * 1000 + 2000, `${start}`);
    });
  } finally {
    if (before === undefined) delete process.env.TZ;
    else process.env.TZ = before;
    child.kill('SIGKILL');
  }
});

// The second program ignores SIGTERM. ps works for the first list only, or gives every later start an hour on.
for (const [how, later] of [['fails', 'exit 1'], ['sees another clock', '"$REAL" "$@" | sed "s/ \\([0-9][0-9]*\\)\\(:[0-9][0-9]:\\)/ 23\\2/"']]) {
  test(`bash on the terminal: a listed program ends also when ps ${how} later`, { timeout: 30000 }, async () => {
    const place = path.join(tempDir('ksp-source-'), 'pid');
    const env = { PATH: process.env.PATH };
    await withPs(`if [ -e "$DIR/used" ]; then ${later}; else : > "$DIR/used"; exec "$REAL" "$@"; fi`, async () => {
      const runner = (program, args, options) => run(program, args, { ...options, timeoutMs: 1000 });
      const line = `sh -c 'trap "" TERM; echo $$ > ${place}; exec sleep 300' | cat`;
      const got = await setup({ runner, commandEnv: env }).sources.read({ from: 'bash', args: line }, 'shop-db');
      assert.deepEqual(got, { error: 'bash: the command timed out after 120 seconds' });
    });
    await until(() => !alive(Number(fs.readFileSync(place, 'utf8'))));
  });
}

test('bash on the terminal: with a ps that fails at once, the line itself is still stopped', { timeout: 30000 }, async () => {
  const env = { PATH: process.env.PATH };
  await withPs('exit 1', async () => {
    const runner = (program, args, options) => run(program, args, { ...options, timeoutMs: 300 });
    const got = await setup({ runner, commandEnv: env }).sources.read({ from: 'bash', args: 'exec sleep 300' }, 'shop-db');
    assert.deepEqual(got, { error: 'bash: the command timed out after 120 seconds' });
  });
});

test('endPrograms: a program that keeps starting others ends with all of them', { timeout: 30000 }, async () => {
  const place = path.join(tempDir('ksp-source-'), 'pids');
  const child = spawn('sh', ['-c', `while :; do sh -c 'echo $$ >> ${place}; exec sleep 0.02'; done`], { stdio: 'ignore' });
  await until(() => fs.existsSync(place) && fs.readFileSync(place, 'utf8').split('\n').length > 3);
  assert.ok(endPrograms(new Map([[child.pid, NaN]])).has(child.pid));
  await until(() => !alive(child.pid));
  const last = fs.readFileSync(place, 'utf8');
  await new Promise((resolve) => { setTimeout(resolve, 200); });
  assert.equal(fs.readFileSync(place, 'utf8'), last);
});

test('signalEach passes over a program that ended', async () => {
  const child = spawn('sleep', ['300'], { stdio: 'ignore' });
  const ended = new Promise((resolve) => { child.on('exit', (code, signal) => resolve(signal)); });
  signalEach([2 ** 30, child.pid], 'SIGTERM');
  assert.equal(await ended, 'SIGTERM');
});

test('bash: run once for each text, on the terminal inside its lock, with 120 seconds; at a reconnect without both', async () => {
  for (const commandsOnTerminal of [true, false]) {
    const calls = [];
    const runner = async (program, args, options) => {
      calls.push({ program, args, options });
      return run('/bin/echo', [VALUE], { ...options, terminal: false, keepStdout: true });
    };
    const s = setup({ runner, commandsOnTerminal });
    const source = { from: 'bash', args: 'pass show shop/db' };
    await Promise.all([s.sources.read(source, 'shop-db'), s.sources.read({ ...source }, 'other-db')]);
    assert.equal(calls.length, 1);
    assert.deepEqual([calls[0].program, calls[0].args], ['bash', ['-c', 'pass show shop/db']]);
    assert.equal(calls[0].options.timeoutMs, SECRET_COMMAND_MS);
    assert.equal(calls[0].options.terminal, commandsOnTerminal);
    assert.equal(calls[0].options.tree, commandsOnTerminal ? true : undefined);
    assert.equal(s.seen.locks, commandsOnTerminal ? 1 : 0);
  }
});

test('a whole file: the store alone, never a question, and the text names secrets set --from-file', async () => {
  const set = `ksproxy secrets set ${NAME} --from-file PATH`;
  const refs = new Map([[`secret ${NAME}`, {
    source: secret, whole: true, field: 'credentials.identityFile', fields: new Map(),
  }]]);
  const look = (options) => {
    const s = setup({ answers: [VALUE], ...options });
    const sources = secretSources({
      held: new Map(), commands: {}, commandEnv: {}, vault: { read: async () => options.read ?? { missing: true } }, terminal: { canAsk: true, ask: () => assert.fail('asked') }, ask: true, say: () => {}, refs,
    });
    return { sources, s };
  };
  assert.deepEqual(await look({}).sources.lookup(`secret ${NAME}`, 'web1'), {
    error: `credentials.identityFile: secrets ${NAME} is not set; run ${set}`,
  });
  assert.deepEqual(await look({ read: { value: '\n' } }).sources.lookup(`secret ${NAME}`, 'web1'), {
    error: `credentials.identityFile: secrets ${NAME} is empty; replace it with ${set}`,
  });
  // The same name as a password of another entry is still asked.
  const s = setup({ answers: [VALUE] });
  assert.deepEqual(await s.sources.read(secret, 'web1', true), { error: `secrets ${NAME} is not set; run ${set}` });
  assert.deepEqual(await s.sources.read(secret, 'shop-db'), { value: VALUE, from: 'typed' });
});
