import test, { after, beforeEach } from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { liveKind } from './fixtures/kind-live.js';
import { main } from '../src/cli.js';
import { run as runProgram } from '../src/exec.js';
import { CAN_CHANGE } from '../src/inventory-access.js';
import { KINDS } from '../src/kinds/index.js';
import { PROJECT_KEY, sessionDir, withProject } from '../src/paths.js';
import { start } from '../src/start.js';
import { makeTerminal } from '../src/terminal.js';
import {
  ASK_PASSPHRASE, LOCKED, LOCKED_NO_TERMINAL, LOCKED_UNREACHABLE, vaultAccess,
} from '../src/vault-access.js';
import {
  alive, cleanupAll, fakeProcess, makeWorld, registerRun, waitFor, withoutOldFields,
} from './start-helpers.js';
import { openingsOf, rowRe } from './start-rows.js';

const WARN = `WARN ${CAN_CHANGE}\n`;

// start, start of several projects and doctor with the four sources of a secret: a variable, a command of the
// inventory, the store and one hidden question. The terminal is a fake one, the keychain programs are the stand-ins,
// and the state folder is a folder of the test.

const STATE_KEY = ['KSPROXY', 'STATE', 'DIR'].join('_');
const CONFIG_KEY = ['KSPROXY', 'CONFIG', 'DIR'].join('_');
const SECURITY_KEY = ['KSPROXY', 'SECURITY'].join('_');
const SECRET_TOOL_KEY = ['KSPROXY', 'SECRET', 'TOOL'].join('_');
const fakeSecurity = fileURLToPath(new URL('./fixtures/fake-security.js', import.meta.url));
const fakeSecretTool = fileURLToPath(new URL('./fixtures/fake-secret-tool.js', import.meta.url));
const fakeSecretCmd = fileURLToPath(new URL('./fixtures/fake-secret-cmd.js', import.meta.url));
const FAST = { N: 1024, r: 8, p: 1 };
const BUS = 'unix:path=/run/user/1000/bus';
const PASS = 'a-made-up-passphrase';
const CF = 'CLOUDFLARE_API_TOKEN';
const JIRA = 'JIRA_TOKEN';
const GOOD = 'good-value';
const ask = (name, about, label = '') => `${label}${name} for ${about} (hidden, Enter to skip): `;
const b64 = (text) => Buffer.from(text).toString('base64');

// A test kind whose open takes only a secret that starts with good-: any other is refused, as a service refuses a
// wrong token. A target whose name starts with warn opens with a WARN in place of UP.
const opens = [];
// A target whose name starts with slow waits in its open until the test calls slow.release.
const slow = { release: null };
const gate = {
  ...liveKind('gate'),
  async open(target, ctx) {
    if (target.name.startsWith('slow')) await new Promise((resolve) => { slow.release = resolve; });
    opens.push(target.name);
    const value = target.tokenEnv === undefined ? 'good-none' : ctx.secrets[target.tokenEnv];
    if (!value.startsWith('good-')) return { ok: false, error: 'the token was refused' };
    const live = { nonce: target.name, serial: 0, say: ctx.say };
    return { ok: true, ...(target.name.startsWith('warn') ? { warn: 'the service answered slowly' } : {}), extras: { live } };
  },
};
KINDS.push(gate);
// A kind whose close waits until the test calls lag.release, at most 5 s: the end of its project takes that long.
const lag = { release: null };
KINDS.push({
  ...liveKind('lag'),
  closeMs: 5000,
  close: () => new Promise((resolve) => { lag.release = resolve; }),
});

after(() => cleanupAll());
beforeEach(() => {
  opens.length = 0;
  slow.release = null;
  lag.release = null;
});

const gateTarget = (name, tokenEnv) => ({ name, allow: ['ping'], ...(tokenEnv === undefined ? {} : { tokenEnv }) });
const command = (more = []) => ({ command: [process.execPath, fakeSecretCmd, ...more] });

// A world with the keychain stand-ins and this default inventory; no session bus, so a store made on Linux asks for
// a passphrase, unless bus is true.
async function world(inventory, { extraEnv = {}, bus = false } = {}) {
  const w = await makeWorld({ extraEnv: { NO_COLOR: '1', ...extraEnv } });
  delete w.env[PROJECT_KEY];
  delete w.env.DBUS_SESSION_BUS_ADDRESS;
  if (bus) w.env.DBUS_SESSION_BUS_ADDRESS = BUS;
  Object.assign(w.env, {
    [SECURITY_KEY]: fakeSecurity,
    [SECRET_TOOL_KEY]: fakeSecretTool,
    FAKE_KEYCHAIN_FILE: path.join(w.base, 'items.json'),
    FAKE_KEYCHAIN_LOG: path.join(w.base, 'keychain.log'),
  });
  fs.writeFileSync(path.join(w.env[CONFIG_KEY], 'inventory.json'), JSON.stringify(inventory));
  return w;
}

function writeProject(w, project, inventory) {
  const dir = path.join(w.env[CONFIG_KEY], 'projects');
  fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
  fs.writeFileSync(path.join(dir, `${project}.json`), JSON.stringify(inventory));
}

// A terminal for a store made by the test itself: it answers the two passphrase questions.
const setupTerminal = () => ({
  canAsk: true, exclusive: (fn) => fn(), ask: async () => ({ value: PASS }), note() {},
});

// The store with these values remembered: a passphrase store, or one whose key the keychain stand-in keeps.
async function remembered(w, items, { keychain = false } = {}) {
  const env = keychain ? { ...w.env, DBUS_SESSION_BUS_ADDRESS: BUS } : w.env;
  const vault = vaultAccess({
    env, terminal: setupTerminal(), platform: 'linux', scrypt: FAST,
  });
  for (const [name, value] of Object.entries(items)) assert.deepEqual(await vault.write('secret', name, value), { ok: true });
}

const vaultOf = (w) => path.join(w.env[STATE_KEY], 'vault');
// The files of remembered values: every file of the store but key.json.
const storedItems = (w) => (fs.existsSync(vaultOf(w)) ? fs.readdirSync(vaultOf(w)).filter((name) => name !== 'key.json') : []);

function filesUnder(dir) {
  if (!fs.existsSync(dir)) return [];
  return fs.readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) return filesUnder(full);
    return entry.isFile() ? [full] : [];
  });
}

// A terminal on stdin: raw mode is recorded, and typing is an emitted data event.
function ttyStdin() {
  const input = new EventEmitter();
  input.isTTY = true;
  input.raw = [];
  input.setRawMode = (on) => { input.raw.push(on); };
  input.resume = () => {};
  input.pause = () => {};
  return input;
}

// Answers each question written to out, a prompt that ends in (hidden...): , with the next answer, typed on stdin a
// moment later; null types Ctrl-C, and { signal } sends that signal to the process in place of an answer. Gives the events in order: asked PROMPT, typed PROMPT, and extra PROMPT for a
// question beyond the answers, which is answered with an empty line.
function answering(proc, answers, out = proc.stderr) {
  const events = [];
  out.onWrite = (text) => {
    if (!/\(hidden(, Enter to skip)?\): $/.test(text)) return;
    events.push(`asked ${text}`);
    const answer = answers.length === 0 ? undefined : answers.shift();
    if (answer === undefined) events.push(`extra ${text}`);
    setTimeout(() => {
      events.push(`typed ${text}`);
      if (answer !== null && typeof answer === 'object') proc.emit(answer.signal);
      else proc.stdin.emit('data', answer === null ? '\u0003' : `${answer ?? ''}\r`);
    }, 30);
  };
  return events;
}
const asked = (events) => events.filter((e) => e.startsWith('asked ')).map((e) => e.slice(6));

function launch(w, host = {}, options = { all: true }) {
  const proc = host.process ?? fakeProcess({ stdin: ttyStdin() });
  const run = { proc, done: start(options, w.env, { limits: { followMs: 50 }, ...host, process: proc }) };
  registerRun(run);
  return run;
}

// A terminal and a store made by the test, given to start: the store asks for a new passphrase on a Linux without a
// session bus, and scrypt is small.
function withStore(w, proc, env = w.env) {
  const terminal = makeTerminal({ input: proc.stdin, output: proc.stderr, signals: proc });
  return { terminal, vault: vaultAccess({ env, terminal, platform: 'linux', scrypt: FAST }) };
}

async function readyThenStop(run, marker = 'Leave this running') {
  await waitFor(() => run.proc.stdout.text.includes(marker), 20000, 'the session to be ready');
  run.proc.emit('SIGINT');
  return run.done;
}

const line = (status, target, text) => new RegExp(`gate +${target} +${status} +${text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}\\n`);
// A row of the table of start.
const row = (status, target, text) => rowRe('gate', status, target, text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'));

test('a typed value is remembered only after its target opened', async () => {
  const w = await world({ gate: [gateTarget('c1', CF)] }, { bus: true });
  // A typing mistake: the target is skipped, nothing is remembered, and no store is made.
  const first = launch(w);
  const firstAsked = answering(first.proc, ['bad-value']);
  assert.equal(await first.done, 1);
  assert.deepEqual(asked(firstAsked), [ask(CF, 'c1')]);
  assert.match(first.proc.stderr.text, row('SKIPPED', 'c1', 'the token was refused'));
  assert.doesNotMatch(first.proc.stderr.text, /remembered/);
  assert.deepEqual(storedItems(w), []);
  assert.deepEqual(first.proc.stdin.raw, [true, false]);

  // The next start asks again; the right value opens the target, and then it is remembered.
  const second = launch(w);
  const secondAsked = answering(second.proc, [GOOD]);
  assert.equal(await readyThenStop(second), 0);
  assert.deepEqual(asked(secondAsked), [ask(CF, 'c1')]);
  assert.match(second.proc.stderr.text, new RegExp(`${rowRe('gate', 'UP', 'c1', '1 rule').source}(.*\\n)?remembered CLOUDFLARE_API_TOKEN\\n`));
  assert.equal(storedItems(w).length, 1);

  // A third start asks nothing and opens with the remembered value.
  const third = launch(w);
  const thirdAsked = answering(third.proc, []);
  assert.equal(await readyThenStop(third), 0);
  assert.deepEqual(thirdAsked, []);
  assert.match(third.proc.stderr.text, rowRe('gate', 'UP', 'c1', '1 rule'));
  assert.doesNotMatch(third.proc.stderr.text, /remembered/);
  assert.deepEqual(opens, ['c1', 'c1', 'c1']);
});

test('a WARN in place of UP still remembers, and a target that is not selected is never asked for', async () => {
  const w = await world({ gate: [gateTarget('warn1', CF), gateTarget('other', JIRA)] });
  const proc = fakeProcess({ stdin: ttyStdin() });
  const events = answering(proc, [GOOD, PASS, PASS]);
  const run = launch(w, { process: proc, ...withStore(w, proc) }, { named: { gate: ['warn1'] } });
  assert.equal(await readyThenStop(run), 0);
  assert.deepEqual(asked(events), [ask(CF, 'warn1'), 'new passphrase for the ksproxy store (hidden): ', 'the same passphrase again (hidden): ']);
  // The store is made after the WARN, with the new passphrase typed twice, then the value is remembered.
  assert.match(run.proc.stderr.text, new RegExp(`${rowRe('gate', 'WARN', 'warn1', 'the service answered slowly').source}(.*\\(hidden\\): \\n){2}remembered CLOUDFLARE_API_TOKEN\\n`));
  assert.equal(storedItems(w).length, 1);
  assert.deepEqual(opens, ['warn1']);
});

test('a command in secrets gives the value; a failing one skips the target with its text and nothing is asked', async () => {
  const inventory = { gate: [gateTarget('c1', CF)], secrets: { [CF]: command() } };
  const w = await world(inventory, { extraEnv: { FAKE_SECRET_OUT: b64(`${GOOD}\n`) } });
  const run = launch(w);
  const events = answering(run.proc, []);
  assert.equal(await readyThenStop(run), 0);
  assert.deepEqual(events, []);
  assert.match(run.proc.stderr.text, rowRe('gate', 'UP', 'c1', '1 rule'));
  assert.doesNotMatch(run.proc.stderr.text, /remembered/);
  assert.deepEqual(storedItems(w), []);

  w.env.FAKE_SECRET_EXIT = '3';
  w.env.FAKE_SECRET_OUT = '';
  const failed = launch(w);
  const none = answering(failed.proc, []);
  assert.equal(await failed.done, 1);
  assert.deepEqual(none, []);
  assert.match(failed.proc.stderr.text, row('SKIPPED', 'c1', `${CF}: the command failed (exit code 3)`));
  assert.ok(!fs.existsSync(vaultOf(w)), 'the store is not touched');
});

test('Ctrl-C while a credential command runs ends start with Ctrl-C, and no target is opened after it', async () => {
  const inventory = {
    gate: [gateTarget('c1', CF), gateTarget('c2', JIRA)],
    secrets: { [CF]: command() },
  };
  const w = await world(inventory, { extraEnv: { FAKE_SECRET_SLEEP_MS: '60000', [JIRA]: 'good-jira' } });
  const pidFile = path.join(w.base, 'cmd.pid');
  w.env.FAKE_SECRET_PID_FILE = pidFile;
  const run = launch(w);
  await waitFor(() => fs.existsSync(pidFile), 20000, 'the command to run');
  const pid = Number(fs.readFileSync(pidFile, 'utf8'));
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  assert.match(run.proc.stderr.text, /CLOSING +Ctrl-C\n/);
  assert.doesNotMatch(run.proc.stderr.text, /SKIPPED/, 'the command that the stop ended gives no SKIPPED line');
  assert.doesNotMatch(run.proc.stderr.text, /gate +c2/);
  assert.deepEqual(opens, []);
  await waitFor(() => !alive(pid), 10000, 'the command to be stopped');
});

test('a locked store skips only the targets that need it', async () => {
  const inventory = {
    gate: [gateTarget('s1', CF), gateTarget('v1', JIRA), gateTarget('k1', 'SHOP_TOKEN')],
    secrets: { SHOP_TOKEN: command() },
  };
  const w = await world(inventory, { extraEnv: { [JIRA]: 'good-jira', FAKE_SECRET_OUT: b64('good-cmd') } });
  await remembered(w, { [CF]: 'good-stored' });

  // Three wrong passphrases.
  const run = launch(w);
  const events = answering(run.proc, ['wrong-1', 'wrong-2', 'wrong-3']);
  assert.equal(await readyThenStop(run), 0);
  assert.deepEqual(asked(events), [ASK_PASSPHRASE, ASK_PASSPHRASE, ASK_PASSPHRASE]);
  assert.match(run.proc.stderr.text, row('SKIPPED', 's1', LOCKED));
  assert.match(run.proc.stderr.text, rowRe('gate', 'UP', 'v1', '1 rule'));
  assert.match(run.proc.stderr.text, rowRe('gate', 'UP', 'k1', '1 rule'));
  assert.deepEqual(opens, ['v1', 'k1']);

  // No terminal: nothing is written as a question.
  const quiet = launch(w, { process: fakeProcess() });
  assert.equal(await readyThenStop(quiet), 0);
  assert.match(quiet.proc.stderr.text, row('SKIPPED', 's1', LOCKED_NO_TERMINAL));
  assert.doesNotMatch(quiet.proc.stderr.text, /hidden/);
  assert.match(quiet.proc.stderr.text, rowRe('gate', 'UP', 'v1', '1 rule'));
  assert.match(quiet.proc.stderr.text, rowRe('gate', 'UP', 'k1', '1 rule'));
});

test('a store whose keychain cannot be reached skips only the targets that need it', async () => {
  const w = await world({ gate: [gateTarget('s1', CF), gateTarget('v1', JIRA)] }, { extraEnv: { [JIRA]: 'good-jira' } });
  await remembered(w, { [CF]: 'good-stored' }, { keychain: true });
  const proc = fakeProcess({ stdin: ttyStdin() });
  const events = answering(proc, []);
  const run = launch(w, {
    process: proc, ...withStore(w, proc, { ...w.env, DBUS_SESSION_BUS_ADDRESS: BUS, FAKE_KEYCHAIN_MODE: 'unreachable' }),
  });
  assert.equal(await readyThenStop(run), 0);
  assert.deepEqual(events, []);
  assert.match(run.proc.stderr.text, row('SKIPPED', 's1', LOCKED_UNREACHABLE));
  assert.match(run.proc.stderr.text, rowRe('gate', 'UP', 'v1', '1 rule'));
});

// An ssh target reviewed by r1, whose key is JIRA_TOKEN; the review service is a stand-in that records what it got
// and the remembered values at that moment.
async function reviewWorld(secrets = {}, extraEnv = {}) {
  const inventory = {
    ssh: [{
      name: 'web1', host: 'web1.example.com', allow: ['uptime'], review: { reviewer: 'r1', policy: 'read only' },
    }],
    reviewers: { r1: { baseUrl: 'http://127.0.0.1:9/v1', model: 'test-model', keyEnv: JIRA } },
    secrets,
  };
  return world(inventory, { extraEnv, bus: true });
}
const reviewStub = (w, seen) => async ({ targets }) => {
  seen.push({ keys: [...targets.values()].map((t) => t.key), stored: storedItems(w).length });
  return { close: async () => {}, ask: async () => ({}) };
};

test('the reviewer key: from a command, a failing command, typed and remembered at once, or not set', async () => {
  const fromCommand = await reviewWorld({ [JIRA]: command() }, { FAKE_SECRET_OUT: b64('jira-from-cmd') });
  const seen = [];
  const one = launch(fromCommand, { startReviewServer: reviewStub(fromCommand, seen) });
  assert.equal(await readyThenStop(one), 0);
  assert.deepEqual(seen, [{ keys: ['jira-from-cmd'], stored: 0 }]);
  assert.match(one.proc.stderr.text, rowRe('ssh', 'REVIEW', 'web1', 'reviewer r1.*'));

  fromCommand.env.FAKE_SECRET_EXIT = '3';
  const two = launch(fromCommand, { startReviewServer: reviewStub(fromCommand, seen) });
  assert.equal(await readyThenStop(two), 0);
  assert.match(two.proc.stderr.text, rowRe('ssh', 'WARN', 'web1', 'review is off: JIRA_TOKEN: the command failed \\(exit code 3\\)'));
  assert.equal(seen.length, 1);

  const typed = await reviewWorld();
  const three = launch(typed, { startReviewServer: reviewStub(typed, seen) });
  const events = answering(three.proc, ['jira-typed-key']);
  assert.equal(await readyThenStop(three), 0);
  assert.deepEqual(asked(events), [ask(JIRA, 'the reviewer r1')]);
  assert.deepEqual(seen[1], { keys: ['jira-typed-key'], stored: 1 }, 'written to the store before the review service starts');
  assert.match(three.proc.stderr.text, /remembered JIRA_TOKEN\n/);

  const unset = await reviewWorld();
  const four = launch(unset, { process: fakeProcess(), startReviewServer: reviewStub(unset, seen) });
  assert.equal(await readyThenStop(four), 0);
  assert.match(four.proc.stderr.text, rowRe('ssh', 'WARN', 'web1', 'review is off: JIRA_TOKEN is not set'));
  assert.equal(seen.length, 2);
});

test('Ctrl-C in the question ends start with Ctrl-C and leaves raw mode', async () => {
  const w = await world({ gate: [gateTarget('c1', CF), gateTarget('c2', JIRA)] }, { extraEnv: { [JIRA]: 'good-jira' } });
  const run = launch(w);
  answering(run.proc, [null]);
  assert.equal(await run.done, 0);
  assert.match(run.proc.stderr.text, /CLOSING +Ctrl-C\n/);
  assert.doesNotMatch(run.proc.stderr.text, /SKIPPED/, 'the answer of the stop is not shown as a reason');
  assert.deepEqual(run.proc.stdin.raw, [true, false]);
  assert.deepEqual(opens, []);

  // At the question of a reviewer key: no session is written, and the review service never starts.
  const r = await reviewWorld();
  const seen = [];
  const second = launch(r, { startReviewServer: reviewStub(r, seen) });
  answering(second.proc, [null]);
  assert.equal(await second.done, 0);
  assert.match(second.proc.stderr.text, /CLOSING +Ctrl-C\n/);
  assert.doesNotMatch(second.proc.stderr.text, /review is off/);
  assert.deepEqual(seen, []);
  assert.doesNotMatch(second.proc.stdout.text, /Leave this running/);
  assert.deepEqual(second.proc.stdin.raw, [true, false]);
});

test('no value in output, log or session', async () => {
  const values = { typed: 'good-typed-1111', command: 'good-cmd-2222', stored: 'good-stored-3333' };
  const inventory = {
    gate: [gateTarget('t1', 'TYPED_TOKEN'), gateTarget('t2', 'CMD_TOKEN'), gateTarget('t3', 'STORED_TOKEN')],
    secrets: { CMD_TOKEN: command() },
  };
  const w = await world(inventory, { extraEnv: { FAKE_SECRET_OUT: b64(values.command) } });
  await remembered(w, { STORED_TOKEN: values.stored });
  const proc = fakeProcess({ stdin: ttyStdin() });
  answering(proc, [PASS, values.typed]);
  const run = launch(w, { process: proc });
  await waitFor(() => proc.stdout.text.includes('Leave this running'), 20000, 'the session to be ready');
  // Every file of the state folder while the session runs: session.json, AGENT.md, the audit log and the store.
  const check = () => {
    const files = filesUnder(w.env[STATE_KEY]);
    for (const value of Object.values(values)) {
      for (const text of [proc.stdout.text, proc.stderr.text]) assert.ok(!text.includes(value), 'a value in the output');
      for (const file of files) assert.ok(!fs.readFileSync(file).includes(Buffer.from(value)), `a value in ${file}`);
    }
    return files;
  };
  const files = check();
  for (const name of ['session.json', 'AGENT.md', 'audit.log']) assert.ok(files.some((file) => path.basename(file) === name), name);
  assert.equal(storedItems(w).length, 2);
  proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  check();
  assert.match(proc.stderr.text, /remembered TYPED_TOKEN\n/);
  for (const name of ['t1', 't2', 't3']) assert.match(proc.stderr.text, rowRe('gate', 'UP', name, '1 rule'));
  assert.ok(!fs.readFileSync(w.auditLog, 'utf8').includes('remembered'), 'remembered is never in the audit log');
});

// startMany through main, the default inventory of the world replaced by projects shop and jira.
function runMany(w, proc, argv = ['start', '--project', 'shop,jira', '--all']) {
  const run = { proc, done: main(argv, w.env, { limits: { followMs: 50 }, process: proc }) };
  registerRun(run);
  return run;
}

test('two projects ask one at a time', async () => {
  const w = await world({}, { bus: true });
  writeProject(w, 'shop', { gate: [gateTarget('s1', CF)] });
  writeProject(w, 'jira', { gate: [gateTarget('j1', JIRA)] });
  const proc = fakeProcess({ stdin: ttyStdin() });
  const writes = [];
  const events = answering(proc, ['good-shop', 'good-jira']);
  const onWrite = proc.stderr.onWrite;
  proc.stderr.onWrite = (text) => {
    writes.push(text);
    onWrite(text);
  };
  const run = runMany(w, proc);
  await waitFor(() => ['shop', 'jira'].every((p) => proc.stdout.text.includes(`[${p}] Leave this running`)), 20000, 'both sessions');
  proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  const prompts = asked(events);
  assert.deepEqual(prompts.slice().sort(), [ask(CF, 's1', '[shop] '), ask(JIRA, 'j1', '[jira] ')].sort());
  // The second question is written only after the first answer was typed.
  assert.deepEqual(events.filter((e) => !e.startsWith('extra')), [
    `asked ${prompts[0]}`, `typed ${prompts[0]}`, `asked ${prompts[1]}`, `typed ${prompts[1]}`,
  ]);
  // Each question reaches the real stderr whole, in one write.
  for (const prompt of prompts) assert.ok(writes.includes(prompt), prompt);
  assert.match(proc.stderr.text, /\[shop\] remembered CLOUDFLARE_API_TOKEN\n/);
  assert.match(proc.stderr.text, /\[jira\] remembered JIRA_TOKEN\n/);
  assert.deepEqual(opens.sort(), ['j1', 's1']);
});

test('startMany gives one terminal and one store to every project: the passphrase is asked once', async () => {
  const w = await world({});
  writeProject(w, 'shop', { gate: [gateTarget('s1', CF)] });
  writeProject(w, 'jira', { gate: [gateTarget('j1', JIRA)] });
  await remembered(w, { [CF]: 'good-shop', [JIRA]: 'good-jira' });
  const proc = fakeProcess({ stdin: ttyStdin() });
  const events = answering(proc, [PASS]);
  const run = runMany(w, proc);
  await waitFor(() => ['shop', 'jira'].every((p) => proc.stdout.text.includes(`[${p}] Leave this running`)), 20000, 'both sessions');
  proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  assert.deepEqual(asked(events), [ASK_PASSPHRASE]);
  assert.deepEqual(opens.sort(), ['j1', 's1']);
});

test('--all-projects: the passphrase is asked once for every project, also when one of them is left out', async () => {
  const w = await world({});
  writeProject(w, 'shop', { gate: [gateTarget('s1', CF)] });
  writeProject(w, 'jira', { gate: [gateTarget('j1', JIRA)] });
  writeProject(w, 'ops', { gate: [gateTarget('o1', 'OPS_TOKEN')] });
  // The remembered value of ops is one that the service refuses.
  await remembered(w, { [CF]: 'good-shop', [JIRA]: 'good-jira', OPS_TOKEN: 'bad-ops' });
  const proc = fakeProcess({ stdin: ttyStdin() });
  const events = answering(proc, [PASS]);
  const run = runMany(w, proc, ['start', '--all-projects', '--all']);
  await waitFor(() => proc.stdout.text.includes('mcp-template claude --all-projects'), 20000, 'every project');
  assert.ok(proc.stderr.text.startsWith(`${WARN}[default] nothing to open: left out\n`), proc.stderr.text);
  assert.match(proc.stderr.text, /^\[ops\] nothing could be opened\n(.*\n)*\[ops\] nothing to open: left out$/m);
  for (const p of ['shop', 'jira']) assert.ok(proc.stdout.text.includes(`[${p}] Leave this running`), p);
  assert.doesNotMatch(proc.stderr.text, /CLOSING/);
  proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  assert.deepEqual(asked(events), [ASK_PASSPHRASE]);
  assert.deepEqual(opens.sort(), ['j1', 'o1', 's1']);
});

test('--all-projects: Ctrl-C at the question of one project ends every project with 0, and none is left out', async () => {
  const w = await world({});
  writeProject(w, 'shop', { gate: [gateTarget('s1')] });
  writeProject(w, 'ops', { gate: [gateTarget('o1', CF)] });
  await remembered(w, { [CF]: 'good-ops' });
  const proc = fakeProcess({ stdin: ttyStdin() });
  const events = answering(proc, [null]);
  const run = runMany(w, proc, ['start', '--all-projects', '--all']);
  assert.equal(await run.done, 0);
  assert.deepEqual(asked(events), [ASK_PASSPHRASE]);
  for (const p of ['shop', 'ops']) assert.match(proc.stderr.text, new RegExp(`^\\d\\d:\\d\\d:\\d\\d  --    ${p} +CLOSING +Ctrl-C$`, 'm'));
  assert.deepEqual(proc.stderr.text.match(/^.*left out$/gm), ['[default] nothing to open: left out']);
  assert.doesNotMatch(proc.stdout.text, /one entry for every project/);
});

// A project that is left out ends by itself, with no stop asked: the terminal that every project shares goes on asking.
// ops has a value that the service refuses, and a target whose name starts with slow holds its project until the test
// lets it go on.
for (const [when, shopTargets, opsTarget] of [
  ['a question of shop that is open while ops is left out', [gateTarget('s1', CF)], 'slow2'],
  ['a question of shop that is asked after ops was left out', [gateTarget('slow1'), gateTarget('s1', CF)], 'o1'],
]) {
  test(`--all-projects: ${when} is answered, and shop opens`, async () => {
    const w = await world({}, { bus: true, extraEnv: { OPS_TOKEN: 'refused-ops' } });
    writeProject(w, 'shop', { gate: shopTargets });
    writeProject(w, 'ops', { gate: [gateTarget(opsTarget, 'OPS_TOKEN')] });
    const proc = fakeProcess({ stdin: ttyStdin() });
    const run = runMany(w, proc, ['start', '--all-projects', '--all']);
    const opsLeftOut = () => /^\[ops\] nothing to open: left out$/m.test(proc.stderr.text);
    const question = ask(CF, 's1', '[shop] ');
    const questionAsked = () => waitFor(() => proc.stderr.text.includes(question), 10000, 'the question of shop');
    if (opsTarget === 'slow2') {
      await questionAsked();
      await waitFor(() => slow.release !== null, 10000, 'ops to wait in its open');
      assert.ok(!opsLeftOut(), 'ops is still opening when the question is asked');
      slow.release();
      await waitFor(opsLeftOut, 10000, 'ops to be left out');
    } else {
      await waitFor(() => opsLeftOut() && slow.release !== null, 10000, 'ops to be left out while shop opens');
      assert.ok(!proc.stderr.text.includes(question), 'nothing was asked yet');
      slow.release();
      await questionAsked();
    }
    proc.stdin.emit('data', 'good-shop\r');
    await waitFor(() => proc.stdout.text.includes('[shop] Leave this running'), 10000, `shop to be ready: ${proc.stderr.text}`);
    assert.match(proc.stderr.text, rowRe('gate', 'UP', 'shop/s1', '1 rule'));
    assert.doesNotMatch(proc.stderr.text, /CLOSING/);
    proc.emit('SIGINT');
    assert.equal(await run.done, 0);
  });
}

test('a command of project shop does not get the credential variables of project jira', async () => {
  const w = await world({}, { extraEnv: { [JIRA]: 'good-jira', FAKE_SECRET_OUT: b64('good-shop') } });
  const envFile = path.join(w.base, 'cmd-env.json');
  w.env.FAKE_SECRET_ENV_FILE = envFile;
  writeProject(w, 'shop', { gate: [gateTarget('s1', CF)], secrets: { [CF]: command() } });
  writeProject(w, 'jira', { gate: [gateTarget('j1', JIRA)] });
  const proc = fakeProcess();
  const run = runMany(w, proc);
  await waitFor(() => ['shop', 'jira'].every((p) => proc.stdout.text.includes(`[${p}] Leave this running`)), 20000, 'both sessions');
  proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  const names = JSON.parse(fs.readFileSync(envFile, 'utf8'));
  assert.ok(names.includes('FAKE_SECRET_OUT'));
  assert.ok(!names.includes(JIRA), 'the credential of jira');
  assert.deepEqual(opens.sort(), ['j1', 's1']);
});

// doctor of the default inventory, through main.
async function runDoctor(w, proc) {
  const code = await main(['doctor'], w.env, { process: proc });
  return { code, out: proc.stdout.text, err: proc.stderr.text };
}

test('doctor: a remembered value is used after the passphrase, a name nobody set is FAIL and nothing is asked', async () => {
  const w = await world({
    gate: [gateTarget('s1', CF), gateTarget('n1', 'NOBODY_TOKEN'), gateTarget('k1', 'SHOP_TOKEN')],
    secrets: { SHOP_TOKEN: command() },
  }, { extraEnv: { FAKE_SECRET_OUT: b64('good-cmd-4444') } });
  await remembered(w, { [CF]: 'good-stored-5555' });
  const proc = fakeProcess({ stdin: ttyStdin() });
  const events = answering(proc, [PASS]);
  const got = await runDoctor(w, proc);
  assert.equal(got.code, 1);
  assert.deepEqual(asked(events), [ASK_PASSPHRASE]);
  assert.match(got.out, /gate +s1 +OK +opened\n/);
  assert.match(got.out, /gate +n1 +FAIL +NOBODY_TOKEN is not set\n/);
  assert.match(got.out, /gate +k1 +OK +opened\n/);
  for (const value of ['good-stored-5555', 'good-cmd-4444']) assert.ok(!(got.out + got.err).includes(value));
  assert.equal(storedItems(w).length, 1, 'doctor remembers nothing');
});

test('doctor: without a terminal a passphrase store is locked, and doctor never makes the store', async () => {
  const w = await world({ gate: [gateTarget('s1', CF)] });
  await remembered(w, { [CF]: 'good-stored' });
  const quiet = await runDoctor(w, fakeProcess());
  assert.equal(quiet.code, 1);
  assert.match(quiet.out, line('FAIL', 's1', LOCKED_NO_TERMINAL));
  assert.doesNotMatch(quiet.err, /hidden/);

  const empty = await world({ gate: [gateTarget('n1', 'NOBODY_TOKEN')] });
  const proc = fakeProcess({ stdin: ttyStdin() });
  const events = answering(proc, []);
  const got = await runDoctor(empty, proc);
  assert.equal(got.code, 1);
  assert.deepEqual(events, []);
  assert.match(got.out, /gate +n1 +FAIL +NOBODY_TOKEN is not set\n/);
  assert.ok(!fs.existsSync(vaultOf(empty)), 'no store is made');
});

const keychainCalls = (w) => (fs.existsSync(w.env.FAKE_KEYCHAIN_LOG) ? fs.readFileSync(w.env.FAKE_KEYCHAIN_LOG, 'utf8').split('\n').filter(Boolean).length : 0);

// A stop while slow1 opens, after its value was typed: the target still opens, but nothing more is asked, no keychain
// program runs, and nothing is remembered or stored.
for (const how of ['no store', 'a keychain store', 'a store already unlocked']) {
  test(`a stop while a target opens remembers nothing: ${how}`, async () => {
    const unlocked = how === 'a store already unlocked';
    const w = await world({ gate: [...(unlocked ? [gateTarget('s1', 'OTHER_TOKEN')] : []), gateTarget('slow1', CF)] });
    if (how !== 'no store') await remembered(w, { OTHER_TOKEN: 'good-other' }, { keychain: how === 'a keychain store' });
    const proc = fakeProcess({ stdin: ttyStdin() });
    const events = answering(proc, unlocked ? [PASS, 'good-typed'] : ['good-typed']);
    const run = launch(w, { process: proc, ...withStore(w, proc, { ...w.env, DBUS_SESSION_BUS_ADDRESS: how === 'a keychain store' ? BUS : '' }) });
    await waitFor(() => slow.release !== null, 20000, 'slow1 to open');
    const calls = keychainCalls(w);
    const items = storedItems(w).length;
    proc.emit('SIGINT');
    slow.release();
    assert.equal(await run.done, 0);
    assert.deepEqual(asked(events), [...(unlocked ? [ASK_PASSPHRASE] : []), ask(CF, 'slow1')]);
    assert.match(proc.stderr.text, /^\d\d:\d\d:\d\d {2}gate {2}slow1 +UP +1 rule$/m);
    assert.match(proc.stderr.text, /CLOSING +Ctrl-C\n/);
    assert.doesNotMatch(proc.stderr.text, /remembered/);
    assert.equal(keychainCalls(w), calls, 'no keychain program after the stop');
    assert.equal(storedItems(w).length, items);
    if (how === 'no store') assert.ok(!fs.existsSync(vaultOf(w)), 'no store is made');
  });
}

for (const [signal, reason] of [['SIGINT', 'Ctrl-C'], ['SIGTERM', 'terminated']]) {
  test(`a ${signal} while a reviewer key's command runs looks up no other reviewer key`, async () => {
    const inventory = {
      ssh: [
        { name: 'web1', host: 'web1.example.com', allow: ['uptime'], review: { reviewer: 'r1', policy: 'read only' } },
        { name: 'web2', host: 'web2.example.com', allow: ['uptime'], review: { reviewer: 'r2', policy: 'read only' } },
      ],
      reviewers: {
        r1: { baseUrl: 'http://127.0.0.1:9/v1', model: 'test-model', keyEnv: 'K1_TOKEN' },
        r2: { baseUrl: 'http://127.0.0.1:9/v1', model: 'test-model', keyEnv: 'K2_TOKEN' },
      },
      secrets: { K1_TOKEN: command() },
    };
    const w = await world(inventory, { extraEnv: { FAKE_SECRET_SLEEP_MS: '60000' } });
    w.env.FAKE_SECRET_PID_FILE = path.join(w.base, 'cmd.pid');
    await remembered(w, { K2_TOKEN: 'k2-stored' });
    const seen = [];
    const proc = fakeProcess({ stdin: ttyStdin() });
    const events = answering(proc, []);
    const run = launch(w, { process: proc, startReviewServer: reviewStub(w, seen) });
    await waitFor(() => fs.existsSync(w.env.FAKE_SECRET_PID_FILE), 20000, 'the command of K1_TOKEN to run');
    proc.emit(signal);
    assert.equal(await run.done, 0);
    assert.deepEqual(events, [], 'no passphrase is asked after the stop');
    assert.match(proc.stderr.text, new RegExp(`CLOSING +${reason}\\n`));
    assert.doesNotMatch(withoutOldFields(proc.stderr.text), /K2_TOKEN/);
    assert.doesNotMatch(proc.stderr.text, /review is off/, 'the command that the stop ended gives no WARN line');
    assert.deepEqual(seen, []);
  });
}

test('several projects: after Ctrl-C the project that waited for the terminal asks nothing and opens nothing', async () => {
  const w = await world({}, { extraEnv: { FAKE_SECRET_SLEEP_MS: '60000' } });
  w.env.FAKE_SECRET_PID_FILE = path.join(w.base, 'cmd.pid');
  writeProject(w, 'shop', { gate: [gateTarget('s1', CF)], secrets: { [CF]: command() } });
  writeProject(w, 'jira', { gate: [gateTarget('j1', JIRA)] });
  await remembered(w, { [JIRA]: 'good-jira' });
  const proc = fakeProcess({ stdin: ttyStdin() });
  const events = answering(proc, []);
  const run = runMany(w, proc);
  await waitFor(() => fs.existsSync(w.env.FAKE_SECRET_PID_FILE), 20000, 'the command of shop to run');
  proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  assert.deepEqual(events, [], 'no passphrase is asked after Ctrl-C');
  assert.doesNotMatch(proc.stderr.text, /UP|SKIPPED/);
  assert.match(proc.stderr.text, /\d\d:\d\d:\d\d {2}-- {4}shop +CLOSING +Ctrl-C\n/);
  assert.match(proc.stderr.text, /\d\d:\d\d:\d\d {2}-- {4}jira +CLOSING +Ctrl-C\n/);
  assert.deepEqual(opens, []);
});

test('a stop while the passphrase is asked ends the question, and nothing more opens', async () => {
  const w = await world({ gate: [gateTarget('s1', CF), gateTarget('v1', JIRA)] }, { extraEnv: { [JIRA]: 'good-jira' } });
  await remembered(w, { [CF]: 'good-stored' });
  const proc = fakeProcess({ stdin: ttyStdin() });
  const events = answering(proc, [{ signal: 'SIGINT' }]);
  const run = launch(w, { process: proc });
  assert.equal(await run.done, 0);
  assert.deepEqual(asked(events), [ASK_PASSPHRASE]);
  // The stop gave the store its answer: no SKIPPED line repeats it as if it were the reason.
  assert.doesNotMatch(proc.stderr.text, /SKIPPED/);
  assert.match(proc.stderr.text, /CLOSING +Ctrl-C\n/);
  assert.deepEqual(proc.stdin.raw, [true, false]);
  assert.deepEqual(opens, []);
});

test('a stop while the store is made for a reviewer key makes no store and remembers nothing', async () => {
  const w = await reviewWorld();
  delete w.env.DBUS_SESSION_BUS_ADDRESS;
  const seen = [];
  const proc = fakeProcess({ stdin: ttyStdin() });
  const events = answering(proc, ['jira-typed-key', { signal: 'SIGINT' }]);
  const run = launch(w, { process: proc, startReviewServer: reviewStub(w, seen), ...withStore(w, proc) });
  assert.equal(await run.done, 0);
  assert.deepEqual(asked(events), [ask(JIRA, 'the reviewer r1'), 'new passphrase for the ksproxy store (hidden): ']);
  assert.match(proc.stderr.text, /CLOSING +Ctrl-C\n/);
  assert.doesNotMatch(proc.stderr.text, /remembered/, 'no line: the only reason was the stop');
  assert.ok(!fs.existsSync(path.join(vaultOf(w), 'key.json')), 'no store is made');
  assert.deepEqual(seen, []);
});

test('a start of one project gives its command none of the credential variables of the other inventories', async () => {
  const w = await world({}, { extraEnv: { [JIRA]: 'good-jira', FAKE_SECRET_OUT: b64('good-shop') } });
  const envFile = path.join(w.base, 'cmd-env.json');
  w.env.FAKE_SECRET_ENV_FILE = envFile;
  writeProject(w, 'shop', { gate: [gateTarget('s1', CF)], secrets: { [CF]: command() } });
  writeProject(w, 'jira', { gate: [gateTarget('j1', JIRA)] });
  // Files that cannot be read, are not JSON or are not a valid inventory name no variable, and the files after them are
  // still read.
  fs.mkdirSync(path.join(w.env[CONFIG_KEY], 'projects', 'aaa.json'));
  fs.writeFileSync(path.join(w.env[CONFIG_KEY], 'projects', 'bbb.json'), '{ not json');
  writeProject(w, 'broken', { ssh: 5 });
  const proc = fakeProcess();
  const run = { proc, done: main(['start', '--project', 'shop', '--all'], w.env, { limits: { followMs: 50 }, process: proc }) };
  registerRun(run);
  assert.equal(await readyThenStop(run), 0);
  const names = JSON.parse(fs.readFileSync(envFile, 'utf8'));
  assert.ok(names.includes('FAKE_SECRET_OUT'));
  assert.ok(!names.includes(JIRA), 'the credential of jira');
  assert.deepEqual(opens, ['s1']);
});

test('a target whose secrets were looked up while the stop came is not opened', async () => {
  // The value comes from a command that waits: the stop arrives while it runs, before its value is given back. (The
  // OPENING row of this kind shows only after its secrets, so it is no sign of this moment.)
  const w = await world({ gate: [gateTarget('v1', JIRA)], secrets: { [JIRA]: command() } }, { extraEnv: { FAKE_SECRET_OUT: b64('good-jira'), FAKE_SECRET_SLEEP_MS: '60000' } });
  w.env.FAKE_SECRET_PID_FILE = path.join(w.base, 'cmd.pid');
  const proc = fakeProcess({ stdin: ttyStdin() });
  const run = launch(w, { process: proc });
  await waitFor(() => fs.existsSync(w.env.FAKE_SECRET_PID_FILE), 20000, 'the command to run');
  assert.deepEqual(openingsOf(w.auditLog, 'v1'), ['a live object']);
  proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  assert.match(proc.stderr.text, /CLOSING +Ctrl-C\n/);
  assert.doesNotMatch(proc.stderr.text, /gate +(UP|SKIPPED|WARN) +v1/);
  assert.deepEqual(opens, []);
});

test('a stop while the keychain program runs to make the store makes no store and remembers nothing', async () => {
  const w = await world({ gate: [gateTarget('c1', CF)] });
  const proc = fakeProcess({ stdin: ttyStdin() });
  answering(proc, ['good-typed']);
  const terminal = makeTerminal({ input: proc.stdin, output: proc.stderr, signals: proc });
  const runner = async (file, args, options) => {
    if (args[0] === 'store') proc.emit('SIGINT');
    return runProgram(file, args, options);
  };
  const vault = vaultAccess({
    env: { ...w.env, DBUS_SESSION_BUS_ADDRESS: BUS }, terminal, platform: 'linux', scrypt: FAST, runner,
  });
  const run = launch(w, { process: proc, terminal, vault });
  assert.equal(await run.done, 0);
  assert.match(proc.stderr.text, rowRe('gate', 'UP', 'c1', '1 rule'));
  assert.match(proc.stderr.text, /CLOSING +Ctrl-C\n/);
  assert.doesNotMatch(proc.stderr.text, /remembered/, 'no line: the only reason was the stop');
  assert.ok(!fs.existsSync(path.join(vaultOf(w), 'key.json')), 'no store is made');
  assert.deepEqual(storedItems(w), []);
});

test('several projects: a project that ends on its own stops the others before anything more of them opens', async () => {
  const w = await world({}, { extraEnv: { 'SHOP_VAR_TOKEN': 'good-var' } });
  writeProject(w, 'shop', { gate: [gateTarget('s1', CF), gateTarget('s2', 'SHOP_VAR_TOKEN')] });
  writeProject(w, 'jira', { gate: [gateTarget('slowj', 'JIRA_VAR_TOKEN')] });
  w.env.JIRA_VAR_TOKEN = 'bad-jira';
  const proc = fakeProcess({ stdin: ttyStdin() });
  const prompts = [];
  // shop waits at its question; then jira's only target is refused, and jira ends on its own.
  proc.stderr.onWrite = (text) => {
    if (!text.endsWith('(hidden, Enter to skip): ')) return;
    prompts.push(text);
    waitFor(() => slow.release !== null, 20000, 'jira to open').then(() => slow.release());
  };
  const run = runMany(w, proc);
  assert.equal(await run.done, 1);
  assert.deepEqual(prompts, [ask(CF, 's1', '[shop] ')]);
  assert.doesNotMatch(proc.stderr.text, /gate +(UP|SKIPPED) +shop\/s1/);
  assert.doesNotMatch(proc.stderr.text, /gate +\w+ +shop\/s2/);
  assert.doesNotMatch(proc.stderr.text, /\[shop\] nothing could be opened/);
  assert.match(proc.stderr.text, /\d\d:\d\d:\d\d {2}-- {4}shop +CLOSING +another project stopped\n/);
  assert.deepEqual(opens, ['slowj']);
});

test('several projects: Ctrl-C typed at a question opens nothing more in any project', async () => {
  const w = await world({}, { extraEnv: { SHOP_VAR_TOKEN: 'good-var' } });
  writeProject(w, 'shop', { gate: [gateTarget('s1', CF), gateTarget('s2', 'SHOP_VAR_TOKEN')] });
  writeProject(w, 'jira', { gate: [gateTarget('j1', JIRA)] });
  await remembered(w, { [JIRA]: 'good-jira' });
  const proc = fakeProcess({ stdin: ttyStdin() });
  const events = answering(proc, [null]);
  const run = runMany(w, proc);
  assert.equal(await run.done, 0);
  assert.equal(asked(events).length, 1, 'one question, then nothing is asked');
  assert.doesNotMatch(proc.stderr.text, /UP|SKIPPED|gate +\w+ +shop\/s2/);
  assert.match(proc.stderr.text, /\d\d:\d\d:\d\d {2}-- {4}shop +CLOSING +Ctrl-C\n/);
  assert.match(proc.stderr.text, /\d\d:\d\d:\d\d {2}-- {4}jira +CLOSING +Ctrl-C\n/);
  assert.deepEqual(opens, []);
});

test('several projects: a project that begins to end on its own stops the others before its clean-up ends', { skip: process.getuid?.() === 0 }, async () => {
  const w = await world({}, { extraEnv: { JIRA_VAR_TOKEN: 'good-j', SHOP_VAR_TOKEN: 'good-var' } });
  writeProject(w, 'shop', { gate: [gateTarget('s1', CF), gateTarget('s2', 'SHOP_VAR_TOKEN')] });
  writeProject(w, 'jira', { lag: [{ name: 'j1', tokenEnv: 'JIRA_VAR_TOKEN', allow: ['ping'] }] });
  const jiraSession = sessionDir(withProject(w.env, 'jira'));
  const proc = fakeProcess({ stdin: ttyStdin() });
  const prompts = [];
  let prompted = false;
  let closing = false;
  let answered = false;
  const type = () => {
    if (!prompted || !closing || answered) return;
    answered = true;
    // shop's question is answered only once jira began to end; its close then waits, at most 1 s, for shop to close.
    setTimeout(() => proc.stdin.emit('data', 'good-typed\r'), 30);
    setTimeout(() => lag.release?.(), 1000);
  };
  proc.stderr.onWrite = (text) => {
    if (/\(hidden(, Enter to skip)?\): $/.test(text)) {
      prompts.push(text);
      prompted = true;
      type();
    }
    if (/lag +UP +jira\/j1/.test(text)) fs.chmodSync(jiraSession, 0o500);
    if (/\d\d:\d\d:\d\d {2}-- {4}jira +CLOSING /.test(text)) {
      closing = true;
      type();
    }
    if (/\d\d:\d\d:\d\d {2}-- {4}shop +CLOSING /.test(text)) lag.release?.();
  };
  const run = runMany(w, proc);
  try {
    assert.equal(await run.done, 1);
  } finally {
    fs.chmodSync(jiraSession, 0o700);
  }
  assert.match(proc.stderr.text, /\d\d:\d\d:\d\d {2}-- {4}jira +CLOSING +error: /);
  assert.deepEqual(prompts, [ask(CF, 's1', '[shop] ')], 'nothing is asked after the question');
  assert.doesNotMatch(proc.stderr.text, /gate +(UP|SKIPPED|WARN) +shop\/s(1|2)/);
  assert.doesNotMatch(proc.stderr.text, /remembered/);
  assert.ok(!fs.existsSync(path.join(vaultOf(w), 'key.json')), 'no store is made');
  assert.match(proc.stderr.text, /\d\d:\d\d:\d\d {2}-- {4}shop +CLOSING +another project stopped\n/);
  assert.deepEqual(opens, []);
});

test('a start of one project gives its command no variable of the valid default inventory when the projects folder cannot be listed', { skip: process.getuid?.() === 0 }, async () => {
  const w = await world({ gate: [gateTarget('d1', 'DEF_TOKEN')] }, { extraEnv: { DEF_TOKEN: 'good-def', FAKE_SECRET_OUT: b64('good-shop') } });
  const envFile = path.join(w.base, 'cmd-env.json');
  w.env.FAKE_SECRET_ENV_FILE = envFile;
  writeProject(w, 'shop', { gate: [gateTarget('s1', CF)], secrets: { [CF]: command() } });
  const projects = path.join(w.env[CONFIG_KEY], 'projects');
  // The projects folder can be entered, so shop's own file is read, but not listed.
  fs.chmodSync(projects, 0o100);
  const proc = fakeProcess();
  const run = { proc, done: main(['start', '--project', 'shop', '--all'], w.env, { limits: { followMs: 50 }, process: proc }) };
  registerRun(run);
  try {
    assert.equal(await readyThenStop(run), 0);
  } finally {
    fs.chmodSync(projects, 0o700);
  }
  const names = JSON.parse(fs.readFileSync(envFile, 'utf8'));
  assert.ok(names.includes('FAKE_SECRET_OUT'));
  assert.ok(!names.includes('DEF_TOKEN'), 'the credential of the default inventory');
});

// The names of the environment of each call of a keychain stand-in, one list per call.
const keychainEnvs = (file) => (fs.existsSync(file)
  ? fs.readFileSync(file, 'utf8').split('\n').filter(Boolean).map((line) => JSON.parse(line)) : []);

// A store whose key the keychain stand-in keeps, made for this platform with a session bus, holding these values.
async function keychainStore(w, items) {
  const vault = vaultAccess({
    env: { ...w.env, DBUS_SESSION_BUS_ADDRESS: BUS }, terminal: setupTerminal(), scrypt: FAST,
  });
  for (const [name, value] of Object.entries(items)) assert.deepEqual(await vault.write('secret', name, value), { ok: true });
}

test('doctor of one project gives its command and its store none of the credential variables of another project', async () => {
  const w = await world({}, { bus: true, extraEnv: { [JIRA]: 'good-jira', FAKE_SECRET_OUT: b64('good-shop') } });
  const envFile = path.join(w.base, 'cmd-env.json');
  const keychainEnvFile = path.join(w.base, 'keychain-env.log');
  w.env.FAKE_SECRET_ENV_FILE = envFile;
  writeProject(w, 'shop', { gate: [gateTarget('s1', CF), gateTarget('s2', 'SHOP_TOKEN')], secrets: { [CF]: command() } });
  writeProject(w, 'jira', { gate: [gateTarget('j1', JIRA)] });
  await keychainStore(w, { SHOP_TOKEN: 'good-stored' });
  w.env.FAKE_KEYCHAIN_ENV_LOG = keychainEnvFile;
  const proc = fakeProcess();
  assert.equal(await main(['doctor', '--project', 'shop'], w.env, { process: proc }), 0);
  assert.match(proc.stdout.text, /gate +s1 +OK +opened\n/);
  assert.match(proc.stdout.text, /gate +s2 +OK +opened\n/);
  const names = JSON.parse(fs.readFileSync(envFile, 'utf8'));
  assert.ok(names.includes('FAKE_SECRET_OUT'));
  assert.ok(!names.includes(JIRA), 'the credential of jira, in the command');
  const calls = keychainEnvs(keychainEnvFile);
  assert.ok(calls.length > 0, 'the store reached the keychain');
  for (const call of calls) {
    assert.ok(call.includes('FAKE_KEYCHAIN_FILE'));
    assert.ok(!call.includes(JIRA), 'the credential of jira, in the keychain program');
  }
});

test('a start of several projects gives its shared store none of the credential variables of a project it does not run', async () => {
  const w = await world({}, { bus: true, extraEnv: { [JIRA]: 'good-jira', OPS_TOKEN: 'good-ops' } });
  const keychainEnvFile = path.join(w.base, 'keychain-env.log');
  writeProject(w, 'shop', { gate: [gateTarget('s1', CF)] });
  writeProject(w, 'jira', { gate: [gateTarget('j1', JIRA)] });
  writeProject(w, 'ops', { gate: [gateTarget('o1', 'OPS_TOKEN')] });
  await keychainStore(w, { [CF]: 'good-stored' });
  w.env.FAKE_KEYCHAIN_ENV_LOG = keychainEnvFile;
  const proc = fakeProcess();
  const run = runMany(w, proc);
  await waitFor(() => ['shop', 'jira'].every((p) => proc.stdout.text.includes(`[${p}] Leave this running`)), 20000, 'both sessions');
  proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  assert.deepEqual(opens.sort(), ['j1', 's1']);
  const calls = keychainEnvs(keychainEnvFile);
  assert.ok(calls.length > 0, 'the store reached the keychain');
  for (const call of calls) {
    assert.ok(call.includes('FAKE_KEYCHAIN_FILE'));
    for (const name of [JIRA, 'OPS_TOKEN']) assert.ok(!call.includes(name), name);
  }
});
