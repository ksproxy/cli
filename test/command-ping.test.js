import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import commandKind from '../src/kinds/command/index.js';
import { InventoryError, validateInventory } from '../src/inventory/inventory.js';
import { fieldsOf, jsonOf } from '../src/web/fields.js';
import { askControl } from '../src/server/control.js';
import { controlSocketPath } from '../src/inventory/paths.js';
import { main } from '../src/cli/cli.js';
import {
  alive, cleanupAll, fakeProcess, launch, makeWorld, ready, stopWith, waitFor,
} from './start-helpers.js';
import { tempDir } from './temp.js';

const SECRET = 'ping-S3CR3T-4c81aa-unmistakable';
const SECRET_VAR = 'CMD_PING_TEST_SECRET';
// Time of one second of pingEvery in these tests, in milliseconds.
const FAST = { limits: { pingSecondMs: 20 } };

after(cleanupAll);

// A stand-in for the CLI: it writes what it got to runs, one JSON line for each run, and does what mode says:
// { code, stdout, stderr, sleep, echo }. echo prints the value of SHOP_TOKEN on standard error.
function standIn(dir) {
  const file = path.join(dir, 'shopctl');
  fs.writeFileSync(file, `#!${process.execPath}
const fs = require('node:fs');
const path = require('node:path');
const at = (name) => path.join(__dirname, name);
let mode = {};
try { mode = JSON.parse(fs.readFileSync(at('mode'), 'utf8')); } catch {}
fs.appendFileSync(at('runs'), JSON.stringify({ pid: process.pid, argv: process.argv.slice(2), env: process.env, cwd: process.cwd() }) + '\\n');
if (mode.stdout) process.stdout.write(mode.stdout);
if (mode.stderr) process.stderr.write(mode.stderr);
if (mode.echo) process.stderr.write('refused token ' + process.env.SHOP_TOKEN + ' here\\n');
if (mode.kill) process.kill(process.pid, 'SIGKILL');
// flood prints without end. late ends with 0 at once and leaves a child of its group that goes on printing.
if (mode.flood) {
  const more = () => { while (process.stdout.write('y'.repeat(65536))); process.stdout.once('drain', more); };
  more();
} else if (mode.late) require('node:child_process').spawn('sh', ['-c', 'sleep 0.05; exec yes'], { stdio: ['ignore', 'inherit', 'inherit'] }).unref();
else if (mode.sleep) setTimeout(() => {}, 60000);
else process.exitCode = mode.code || 0;
`, { mode: 0o755 });
  const api = {
    file,
    mode: (mode) => {
      fs.writeFileSync(path.join(dir, 'mode.part'), JSON.stringify(mode));
      fs.renameSync(path.join(dir, 'mode.part'), path.join(dir, 'mode'));
    },
    runs: () => {
      try {
        return fs.readFileSync(path.join(dir, 'runs'), 'utf8').trim().split('\n').map((line) => JSON.parse(line));
      } catch {
        return [];
      }
    },
    clear: () => fs.rmSync(path.join(dir, 'runs'), { force: true }),
  };
  return api;
}

async function world(entry = {}) {
  const cli = standIn(tempDir('ks-ping-'));
  const w = await makeWorld({ extraEnv: { [SECRET_VAR]: SECRET } });
  const file = path.join(w.env.KSPROXY_CONFIG_DIR, 'inventory.json');
  const inventory = JSON.parse(fs.readFileSync(file, 'utf8'));
  inventory.command = [{
    name: 'shop',
    program: cli.file,
    args: ['--region', 'eu'],
    env: { SHOP_TOKEN: { from: 'env', key: SECRET_VAR }, SHOP_MODE: 'plain' },
    allow: ['usage *'],
    ping: 'status --quick',
    pingEvery: 5,
    ...entry,
  }];
  fs.writeFileSync(file, JSON.stringify(inventory));
  return { ...w, cli };
}

const one = (entry) => validateInventory({ command: [{ name: 'r', program: '/bin/x', ...entry }] }).command[0];
const fails = (entry, message) => assert.throws(() => one(entry), (err) => {
  assert.ok(err instanceof InventoryError, err.message);
  assert.equal(err.message, message);
  return true;
});

async function cliRun(args, env) {
  const proc = fakeProcess();
  const code = await main(args, env, { process: proc });
  return { code, stdout: proc.stdout.text, stderr: proc.stderr.text };
}

const audit = (w) => fs.readFileSync(w.auditLog, 'utf8').trim().split('\n').map((line) => JSON.parse(line));
const counted = (text, part) => text.split(part).length - 1;

test('ping and pingEvery are validated; without ping the target has neither', () => {
  const target = one({ ping: 'status  --quick', pingEvery: 60 });
  assert.equal(target.ping, 'status  --quick');
  assert.equal(target.pingEvery, 60);
  assert.equal(one({ ping: 'status' }).pingEvery, 30);
  assert.equal(one({ ping: 'status', pingEvery: 5 }).pingEvery, 5);
  assert.equal(one({ ping: 'status', pingEvery: 3600 }).pingEvery, 3600);
  assert.ok(!Object.hasOwn(one({}), 'ping'));
  assert.ok(!Object.hasOwn(one({}), 'pingEvery'));
  const ping = 'command "r": ping: must be the words of a command: a text of at most 4096 bytes, not empty, without control characters';
  for (const value of [5, null, ['status'], '', '   ', 'a\nb', 'a\u0007', 'a\u007f', 'x'.repeat(4097)]) fails({ ping: value }, ping);
  const every = 'command "r": pingEvery: must be an integer from 5 to 3600';
  for (const value of [4, 3601, 5.5, '30', null]) fails({ ping: 'status', pingEvery: value }, every);
  fails({ pingEvery: 30 }, 'command "r": pingEvery: needs "ping"');
});

test('the web page shows ping and pingEvery beside the other fields; the default 30 is left out', () => {
  const item = (entry) => ({ kind: 'command', name: 'r', target: one(entry) });
  assert.deepEqual(fieldsOf(item({ ping: 'status --quick', pingEvery: 60 })), [
    { name: 'ping', value: 'status --quick' }, { name: 'pingEvery', value: '60' },
  ]);
  assert.deepEqual(fieldsOf(item({ ping: 'status' })), [{ name: 'ping', value: 'status' }]);
  const written = { name: 'r', program: '/bin/x', ping: 'status', pingEvery: 60 };
  assert.deepEqual(jsonOf(item(written), written), {
    name: 'r', program: '[hidden]', ping: 'status', pingEvery: 60,
  });
});

test('open runs the ping once with the fixed arguments, the secrets and plain values, in a private folder; no call is audited', async () => {
  const w = await world();
  const run = launch(w, { command: ['shop'] }, FAST);
  await ready(run);
  const [first] = w.cli.runs();
  assert.deepEqual(first.argv, ['--region', 'eu', 'status', '--quick']);
  assert.equal(first.env.SHOP_TOKEN, SECRET);
  assert.equal(first.env.SHOP_MODE, 'plain');
  assert.equal(first.env[SECRET_VAR], undefined);
  assert.equal(path.dirname(first.cwd), fs.realpathSync(path.join(w.env.KSPROXY_STATE_DIR, 'run')));
  assert.match(run.proc.stdout.text + run.proc.stderr.text, /cmd +UP +shop/);
  assert.equal(await stopWith(run), 0);
  assert.ok(!audit(w).some((e) => e.event === 'call'));
});

test('a ping that fails skips the target with the first line of standard error, else of standard output, secrets hidden', async () => {
  const cases = [
    [{ code: 2, stderr: '\nnot logged in\nsecond\n', stdout: 'other\n' }, 'not logged in'],
    [{ code: 2, stdout: 'no session\nmore\n' }, 'no session'],
    [{ code: 2, stderr: '\u001b[31mred\u0007 line\n' }, 'red  line'],
    [{ code: 2, echo: true }, 'refused token [hidden] here'],
    [{ code: 3 }, 'the ping exited with code 3'],
  ];
  for (const [mode, line] of cases) {
    const w = await world();
    w.cli.mode(mode);
    const run = launch(w, { command: ['shop'] }, FAST);
    await run.done;
    const text = run.proc.stdout.text + run.proc.stderr.text;
    const found = text.split('\n').find((l) => / SKIPPED /.test(l));
    assert.ok(found?.endsWith(line), `${JSON.stringify(mode)}: ${text}`);
    assert.ok(!text.includes(SECRET), text);
  }
});

test('open gives the line of a failed ping cut at 300, as the doctor text of this kind is', async () => {
  const cli = standIn(tempDir('ks-ping-'));
  cli.mode({ code: 2, stderr: `${'z'.repeat(400)}\n` });
  const env = { PATH: process.env.PATH, KSPROXY_STATE_DIR: tempDir('ks-ping-state-') };
  const opened = await commandKind.open({ ...one({ ping: 'status' }), program: cli.file }, { env, secrets: {}, signal: new AbortController().signal });
  assert.deepEqual(opened, { ok: false, error: `${'z'.repeat(299)}…` });
});

test('a ping whose program cannot start skips the target', async () => {
  const w = await world();
  fs.writeFileSync(w.cli.file, '#!/no/such/interpreter\n');
  const run = launch(w, { command: ['shop'] }, FAST);
  await run.done;
  assert.match(run.proc.stdout.text + run.proc.stderr.text, /SKIPPED +shop +could not start the program: /);
});

test('a ping on the timer logs DOWN once, then UP once, with the secret hidden', async () => {
  const w = await world();
  const run = launch(w, { command: ['shop'], verbose: true }, FAST);
  await ready(run);
  w.cli.mode({ code: 1, echo: true });
  await waitFor(() => /shop +DOWN +refused token \[hidden\] here/.test(run.proc.stderr.text), 10000, 'the DOWN line');
  const seen = w.cli.runs().length;
  await waitFor(() => w.cli.runs().length >= seen + 2, 10000, 'two more pings');
  w.cli.mode({});
  await waitFor(() => /shop +UP +the ping passed/.test(run.proc.stderr.text), 10000, 'the UP line');
  assert.equal(counted(run.proc.stderr.text, ' DOWN '), 1);
  assert.equal(await stopWith(run), 0);
  assert.ok(!(run.proc.stdout.text + run.proc.stderr.text + fs.readFileSync(w.auditLog, 'utf8')).includes(SECRET));
  assert.ok(!audit(w).some((e) => e.event === 'call'));
});

test('a ping that prints "up" and fails is still DOWN', async () => {
  const w = await world();
  const run = launch(w, { command: ['shop'], verbose: true }, FAST);
  await ready(run);
  w.cli.mode({ code: 1, stdout: 'up\n' });
  await waitFor(() => /shop +DOWN +up/.test(run.proc.stderr.text), 10000, 'the DOWN line');
});

test('one ping of a target runs at a time, and a stop ends the ping that runs', async () => {
  const w = await world();
  const run = launch(w, { command: ['shop'] }, FAST);
  await ready(run);
  w.cli.mode({ sleep: true });
  w.cli.clear();
  await waitFor(() => w.cli.runs().length === 1, 10000, 'a ping that hangs');
  await new Promise((resolve) => { setTimeout(resolve, 500); });
  assert.equal(w.cli.runs().length, 1);
  assert.equal(await stopWith(run), 0);
  await waitFor(() => !alive(w.cli.runs()[0].pid), 5000, 'the ping to be gone');
});

test('reconnect runs the ping again, and the timer goes on for the new entry', async () => {
  const w = await world();
  const run = launch(w, { command: ['shop'], verbose: true }, FAST);
  await ready(run);
  w.cli.mode({ code: 1, stderr: 'gone\n' });
  const messages = [];
  const failed = await askControl(controlSocketPath(w.env), 'shop', (m) => messages.push(m));
  assert.deepEqual([failed, messages.at(-1)], [{ end: 1 }, { line: 'cmd shop SKIPPED gone' }]);
  w.cli.mode({});
  messages.length = 0;
  w.cli.clear();
  const opened = await askControl(controlSocketPath(w.env), 'shop', (m) => messages.push(m));
  assert.deepEqual([opened, messages], [{ end: 0 }, [{ line: 'cmd shop UP' }]]);
  await waitFor(() => w.cli.runs().length >= 2, 10000, 'a ping of the timer');
  w.cli.mode({ code: 1, stderr: 'away\n' });
  await waitFor(() => /shop +DOWN +away/.test(run.proc.stderr.text), 10000, 'the DOWN line');
});

test('doctor runs the ping once: OK, or FAIL with the line', async () => {
  const w = await world();
  const good = await cliRun(['doctor', '--command', 'shop'], w.env);
  assert.equal(good.code, 0, good.stdout);
  assert.match(good.stdout, /cmd +shop +OK +ping passed/);
  assert.equal(w.cli.runs().length, 1);
  w.cli.clear();
  w.cli.mode({ code: 4, echo: true });
  const bad = await cliRun(['doctor', '--command', 'shop'], w.env);
  assert.equal(bad.code, 1, bad.stdout);
  assert.match(bad.stdout, /cmd +shop +FAIL +refused token \[hidden\] here/);
  assert.ok(!bad.stdout.includes(SECRET));
  assert.equal(w.cli.runs().length, 1);
});

test('the ping has a time limit, stops with the signal, and keeps to the output limit', async () => {
  const cli = standIn(tempDir('ks-ping-'));
  const state = tempDir('ks-ping-state-');
  const env = { PATH: process.env.PATH, KSPROXY_STATE_DIR: state };
  const target = { ...one({ ping: 'status' }), program: cli.file };
  const opened = { target, program: cli.file };
  const check = (timeoutMs, signal) => commandKind.doctor(opened, {
    env, secrets: {}, timeoutMs, signal: signal ?? new AbortController().signal,
  });
  cli.mode({ sleep: true });
  assert.deepEqual(await check(300), { ok: false, detail: 'the ping did not finish within 0.27 seconds' });
  cli.mode({ sleep: true, stderr: 'waiting for the server\n' });
  assert.deepEqual(await check(2000), { ok: false, detail: 'waiting for the server' });
  const stop = new AbortController();
  stop.abort();
  assert.equal((await check(30000, stop.signal)).ok, false);
  cli.mode({ flood: true });
  const flooded = await check(30000);
  assert.deepEqual(flooded, { ok: false, detail: 'the ping printed more than the output limit' });
  cli.mode({ sleep: false, code: 0 });
  assert.deepEqual(await check(30000), { ok: true, detail: 'ping passed' });
});

test('a target without ping runs nothing at open, at doctor or on the timer', async () => {
  const w = await world({ ping: undefined, pingEvery: undefined });
  const run = launch(w, { command: ['shop'] }, FAST);
  await ready(run);
  await new Promise((resolve) => { setTimeout(resolve, 500); });
  assert.equal(await stopWith(run), 0);
  const doctor = await cliRun(['doctor', '--command', 'shop'], w.env);
  assert.match(doctor.stdout, /cmd +shop +OK +program found/);
  assert.deepEqual(w.cli.runs(), []);
});

test('two pings of one target never run side by side', async () => {
  const cli = standIn(tempDir('ks-ping-'));
  cli.mode({ sleep: true });
  const env = { PATH: process.env.PATH, KSPROXY_STATE_DIR: tempDir('ks-ping-state-') };
  const opened = { target: { ...one({ ping: 'status' }), program: cli.file }, program: cli.file };
  const check = () => commandKind.doctor(opened, {
    env, secrets: {}, timeoutMs: 800, signal: new AbortController().signal,
  });
  const both = [check(), check()];
  await waitFor(() => cli.runs().length === 1, 5000, 'the first ping');
  await new Promise((resolve) => { setTimeout(resolve, 300); });
  assert.equal(cli.runs().length, 1);
  assert.deepEqual((await Promise.all(both)).map((r) => r.ok), [false, false]);
  assert.equal(cli.runs().length, 2);
});

test('the ping of a target is asked at pingEvery, not at the health round', async () => {
  const w = await world({ pingEvery: 5 });
  const run = launch(w, { command: ['shop'] }, { limits: { pingSecondMs: 400 } });
  await ready(run);
  // The health round of this world is 200 ms; the ping is due after 2 s.
  await new Promise((resolve) => { setTimeout(resolve, 1000); });
  assert.equal(w.cli.runs().length, 1);
  await waitFor(() => w.cli.runs().length >= 2, 10000, 'the ping of the timer');
  assert.equal(await stopWith(run), 0);
});

test('a stop while the ping of open runs ends it, with no SKIPPED line', async () => {
  const w = await world();
  w.cli.mode({ sleep: true });
  const run = launch(w, { command: ['shop'] }, FAST);
  await waitFor(() => w.cli.runs().length === 1, 10000, 'the ping of open');
  await stopWith(run);
  assert.doesNotMatch(run.proc.stdout.text + run.proc.stderr.text, /SKIPPED/);
  await waitFor(() => !alive(w.cli.runs()[0].pid), 5000, 'the ping to be gone');
});

test('a ping that did not end on its own never shows an unfinished last line, which may hold a part of a secret', async () => {
  const cli = standIn(tempDir('ks-ping-'));
  const env = { PATH: process.env.PATH, KSPROXY_STATE_DIR: tempDir('ks-ping-state-') };
  const opened = { target: { ...one({ ping: 'status' }), program: cli.file }, program: cli.file };
  const check = () => commandKind.doctor(opened, {
    env, secrets: { TOKEN: SECRET }, timeoutMs: 1500, signal: new AbortController().signal,
  });
  cli.mode({ sleep: true, stderr: `token ${SECRET.slice(0, 12)}` });
  assert.deepEqual(await check(), { ok: false, detail: 'the ping did not finish within 1.35 seconds' });
  cli.mode({ sleep: true, stderr: `waiting\ntoken ${SECRET.slice(0, 12)}` });
  assert.deepEqual(await check(), { ok: false, detail: 'waiting' });
  cli.mode({ code: 2, stderr: 'no newline at the end' });
  assert.deepEqual(await check(), { ok: false, detail: 'no newline at the end' });
});

test('a ping that a signal ends says so', async () => {
  const cli = standIn(tempDir('ks-ping-'));
  cli.mode({ kill: true });
  const env = { PATH: process.env.PATH, KSPROXY_STATE_DIR: tempDir('ks-ping-state-') };
  const opened = { target: { ...one({ ping: 'status' }), program: cli.file }, program: cli.file };
  assert.deepEqual(await commandKind.doctor(opened, { env, secrets: {}, signal: new AbortController().signal }), {
    ok: false, detail: 'the ping ended without an exit code',
  });
});

test('a ping that printed more than the output limit fails, also when the program ended with 0', async () => {
  const cli = standIn(tempDir('ks-ping-'));
  cli.mode({ late: true });
  const env = { PATH: process.env.PATH, KSPROXY_STATE_DIR: tempDir('ks-ping-state-') };
  const opened = { target: { ...one({ ping: 'status' }), program: cli.file }, program: cli.file };
  const result = await commandKind.doctor(opened, { env, secrets: {}, signal: new AbortController().signal });
  assert.equal(result.ok, false);
});

async function reconnectWithHungPing() {
  const w = await world();
  const run = launch(w, { command: ['shop'] }, FAST);
  await ready(run);
  w.cli.mode({ sleep: true });
  w.cli.clear();
  await waitFor(() => w.cli.runs().length === 1, 10000, 'a ping that hangs');
  w.cli.mode({});
  const messages = [];
  const began = Date.now();
  assert.deepEqual(await askControl(controlSocketPath(w.env), 'shop', (m) => messages.push(m)), { end: 0 });
  return {
    w, run, messages, took: Date.now() - began,
  };
}

test('a reconnect ends the ping of the old entry that still runs, so it is quick', async () => {
  const { w, run, took } = await reconnectWithHungPing();
  assert.ok(took < 10000, `the reconnect took ${took} ms`);
  await waitFor(() => !alive(w.cli.runs()[0].pid), 5000, 'the old ping to be gone');
  assert.equal(await stopWith(run), 0);
});

test('a stop soon after a reconnect with a hung ping is quick', async () => {
  const w = await world();
  const run = launch(w, { command: ['shop'] }, FAST);
  await ready(run);
  w.cli.mode({ sleep: true });
  w.cli.clear();
  await waitFor(() => w.cli.runs().length === 1, 10000, 'a ping that hangs');
  w.cli.mode({});
  const asked = askControl(controlSocketPath(w.env), 'shop', () => {}).catch(() => {});
  await new Promise((resolve) => { setTimeout(resolve, 700); });
  const began = Date.now();
  assert.equal(await stopWith(run), 0);
  assert.ok(Date.now() - began < 10000, `the stop took ${Date.now() - began} ms`);
  await asked;
});

test('after three reconnects one timer pings the target', async () => {
  const w = await world();
  const run = launch(w, { command: ['shop'] }, { limits: { pingSecondMs: 100 } });
  await ready(run);
  for (let i = 0; i < 3; i += 1) assert.deepEqual(await askControl(controlSocketPath(w.env), 'shop', () => {}), { end: 0 });
  w.cli.clear();
  // One timer of 500 ms gives at most 5 pings in 2.4 seconds; four timers would give about 16.
  await new Promise((resolve) => { setTimeout(resolve, 2400); });
  const count = w.cli.runs().length;
  assert.ok(count >= 1 && count <= 6, `${count} pings`);
  assert.equal(await stopWith(run), 0);
});

test('doctor itself shows the line of a ping that hangs, before its own time limit', async () => {
  const w = await world();
  w.cli.mode({ sleep: true, stderr: 'waiting for the login\n' });
  const proc = fakeProcess();
  const code = await main(['doctor', '--command', 'shop'], w.env, { process: proc, limits: { checkMs: 3000 } });
  assert.equal(code, 1, proc.stdout.text);
  assert.match(proc.stdout.text, /cmd +shop +FAIL +waiting for the login/);
});

test('a ping that cannot run at all skips the target at open, and logs DOWN on the timer', async () => {
  const state = tempDir('ks-ping-state-');
  fs.writeFileSync(path.join(state, 'run'), '');
  const cli = standIn(tempDir('ks-ping-'));
  const env = { PATH: process.env.PATH, KSPROXY_STATE_DIR: state };
  const opened = await commandKind.open({ ...one({ ping: 'status' }), program: cli.file }, { env, secrets: {}, signal: new AbortController().signal });
  assert.deepEqual(opened, { ok: false, error: 'the ping could not run' });
  const w = await world();
  const run = launch(w, { command: ['shop'], verbose: true }, FAST);
  await ready(run);
  const folder = path.join(w.env.KSPROXY_STATE_DIR, 'run');
  // The folder can be made again by a ping between the two steps, so both are tried until the file stands.
  await waitFor(() => {
    try {
      fs.rmSync(folder, { recursive: true, force: true });
      fs.writeFileSync(folder, '');
      return true;
    } catch {
      return false;
    }
  }, 5000, 'the file in place of the folder');
  await waitFor(() => /shop +DOWN +the ping could not run/.test(run.proc.stderr.text), 10000, 'the DOWN line');
  assert.equal(await stopWith(run), 0);
});

test('the UP line after a failed ping says that the ping passed', async () => {
  const w = await world();
  const run = launch(w, { command: ['shop'], verbose: true }, FAST);
  await ready(run);
  w.cli.mode({ code: 1, stderr: 'gone\n' });
  await waitFor(() => /shop +DOWN +gone/.test(run.proc.stderr.text), 10000, 'the DOWN line');
  w.cli.mode({});
  await waitFor(() => /shop +UP +the ping passed/.test(run.proc.stderr.text), 10000, 'the UP line');
  assert.doesNotMatch(run.proc.stderr.text, /the call service is back/);
  assert.equal(await stopWith(run), 0);
});

test('the line: colour codes taken out whole, the next line when the first is empty, secrets hidden once more', async () => {
  const cli = standIn(tempDir('ks-ping-'));
  const env = { PATH: process.env.PATH, KSPROXY_STATE_DIR: tempDir('ks-ping-state-') };
  const opened = { target: { ...one({ ping: 'status' }), program: cli.file }, program: cli.file };
  const line = async (mode, secrets = {}) => {
    cli.mode({ code: 2, ...mode });
    return (await commandKind.doctor(opened, { env, secrets, signal: new AbortController().signal })).detail;
  };
  const esc = '\u001b';
  assert.equal(await line({ stderr: `${esc}[1;31mnot logged in${esc}[0m\n` }), 'not logged in');
  assert.equal(await line({ stderr: `${esc}[0m\n\u0007\nsecond line\n` }), 'second line');
  assert.equal(await line({ stderr: `${esc}[0m\n`, stdout: 'on standard output\n' }), 'on standard output');
  assert.equal(await line({ stderr: 'token pass\tword here\n' }, { TOKEN: 'pass word' }), 'token [hidden] here');
  assert.equal(await line({ stderr: 'not logged in\r\nsecond line\r\nthird\r\n' }), 'not logged in');
  assert.equal(await line({ stderr: 'reason\t\nsecond\n' }), 'reason');
  assert.equal(await line({ stderr: `token pass${esc}[31mword here\n` }, { TOKEN: 'password' }), 'token [hidden] here');
});

test('the ping example of the page of the kind loads, and its ping passes and fails as the page says', async () => {
  const page = fs.readFileSync(fileURLToPath(new URL('../docs/kinds/command.md', import.meta.url)), 'utf8');
  const entry = JSON.parse(/```json\n([\s\S]*?)\n```/.exec(page.slice(page.indexOf('\n## Ping')))[1]);
  const cli = standIn(tempDir('ks-ping-'));
  const [target] = validateInventory({ command: [{ ...entry, program: cli.file }] }).command;
  const env = { PATH: process.env.PATH, KSPROXY_STATE_DIR: tempDir('ks-ping-state-') };
  const secrets = { [target.env.SHOP_TOKEN]: SECRET };
  const open = () => commandKind.open(target, { env, secrets, signal: new AbortController().signal });
  assert.equal((await open()).ok, true);
  assert.deepEqual(cli.runs()[0].argv, ['--region', 'eu', 'status', '--quick']);
  cli.mode({ code: 1, stderr: 'not logged in\n' });
  assert.deepEqual(await open(), { ok: false, error: 'not logged in' });
  assert.equal(commandKind.probeEvery({ target }), 60);
  assert.equal(commandKind.upMessage({ target }), 'the ping passed');
  assert.equal(commandKind.upMessage({ target: one({}) }), null);
});
