import test, { after, afterEach } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { askControl } from '../src/server/control.js';
import {
  alive, cleanupAll, launch, makeWorld, ready, waitFor,
} from './start-helpers.js';

after(() => cleanupAll());

// ksproxy reconnect of an ssh target with passwordEnv, through test/fixtures/fake-ssh.js, which asks through
// SSH_ASKPASS as OpenSSH does. The value is looked up again for the new login, the password question gets it once,
// and every other question ends the login: a reconnect has no terminal question.

const key = (...parts) => ['KSPROXY', ...parts].join('_');
const NAME = 'WEB1_PASSWORD';
const VALUE = 'correct horse 42';
const WRONG = 'wrong horse 17';
const LIMIT = { timeout: 60000 };
const entry = (more = {}) => ({
  name: 'web1', host: 'web1.example.com', passwordEnv: NAME, allow: ['uptime'], ...more,
});

const runs = new Set();
afterEach(async () => {
  for (const run of runs) {
    run.proc.emit('SIGINT');
    await run.done.catch(() => {});
  }
  runs.clear();
});

// A store that holds one value for NAME, which a test may change while start runs, or none (null).
function storeVault(value) {
  const store = { value, written: [] };
  return {
    store,
    read: async (type, name) => (store.value === null || name !== NAME ? { missing: true } : { value: store.value }),
    write: async (type, name) => {
      store.written.push(`${type} ${name}`);
      return { ok: true };
    },
    needsPassphrase: () => false,
    forgetLock() {},
  };
}

// A terminal that answers each question with the next answer and records every question.
function fakeTerminal(answers) {
  const asked = [];
  return {
    asked,
    canAsk: true,
    stop() {},
    exclusive: (fn) => fn(),
    ctrlCCancels: (fn) => fn(),
    async ask(prompt) {
      asked.push(prompt);
      const answer = answers.shift();
      return answer === undefined ? { cancelled: true } : { value: answer };
    },
  };
}

// A world with these ssh entries and a local target, so that start runs on when no ssh target opens. The steps of the
// fake ssh are in a file that a test changes before a reconnect.
async function world(ssh, { steps = 'password', extraEnv = {} } = {}) {
  const w = await makeWorld({ ssh, local: [{}] });
  delete w.env[key('PROJECT')];
  w.logs = {
    argv: path.join(w.base, 'argv.log'), env: path.join(w.base, 'env.log'), ask: path.join(w.base, 'ask.log'), steps: path.join(w.base, 'steps'),
  };
  Object.assign(w.env, {
    [key('FAKE', 'SSH', 'LOG')]: w.logs.argv,
    [key('FAKE', 'SSH', 'ENV', 'LOG')]: w.logs.env,
    [key('FAKE', 'SSH', 'ASK', 'LOG')]: w.logs.ask,
    [key('FAKE', 'SSH', 'ASK', 'FILE')]: w.logs.steps,
    [key('FAKE', 'SSH', 'ASK', 'PASSWORD')]: VALUE,
    NO_COLOR: '1',
    ...extraEnv,
  });
  w.steps = (text) => {
    if (text === null) fs.rmSync(w.logs.steps, { force: true });
    else fs.writeFileSync(w.logs.steps, text);
  };
  w.steps(steps);
  w.controlSocket = path.join(w.socketDir, 'ctl-sock');
  return w;
}

const lines = (file) => (fs.existsSync(file) ? fs.readFileSync(file, 'utf8').trim().split('\n').map((one) => JSON.parse(one)) : []);
const masters = (w) => lines(w.logs.argv).filter((argv) => argv.includes('-M'));
const masterEnvs = (w) => lines(w.logs.env).filter((one) => one.argv.includes('-M')).map((one) => one.env);

async function begin(w, host) {
  const run = launch(w, { all: true }, { limits: { followMs: 50 }, ...host });
  runs.add(run);
  await ready(run);
  await waitFor(() => fs.existsSync(w.controlSocket), 20000, 'the control socket');
  return run;
}

async function reconnect(w, name) {
  const messages = [];
  const result = await askControl(w.controlSocket, name, (message) => messages.push(message));
  return { messages, result };
}

// Nothing of the value in the screen, the logged words or the names of the logged environment.
function assertNoValue(w, run) {
  const texts = [run.proc.stderr.text, run.proc.stdout.text, fs.existsSync(w.logs.argv) ? fs.readFileSync(w.logs.argv, 'utf8') : ''];
  for (const one of lines(w.logs.env)) texts.push(JSON.stringify(Object.keys(one.env)));
  for (const text of texts) for (const value of [VALUE, WRONG]) assert.equal(text.includes(value), false);
}

test('reconnect: the saved value opens the server again through the helper, looked up again, without BatchMode=yes', LIMIT, async () => {
  const w = await world([entry()]);
  const vault = storeVault(VALUE);
  const terminal = fakeTerminal([]);
  const run = await begin(w, { vault, terminal });
  assert.match(run.proc.stderr.text, /ssh +UP +web1/);
  assert.deepEqual(await reconnect(w, 'web1'), { messages: [{ line: 'ssh web1 UP' }], result: { end: 0 } });
  const second = masters(w)[1].join(' ');
  assert.match(second, /-o BatchMode=no -o NumberOfPasswordPrompts=1 -o ControlPath=/);
  assert.doesNotMatch(second, /BatchMode=yes/);
  const env = masterEnvs(w)[1];
  assert.match(env.SSH_ASKPASS, /ssh-askpass$/);
  assert.equal(env.SSH_ASKPASS_REQUIRE, 'force');
  assert.equal(lines(w.logs.ask).length, 2);
  assert.ok(lines(w.logs.ask).every((one) => one.right));
  assert.deepEqual(terminal.asked, []);
  assert.deepEqual(vault.store.written, []);
  assertNoValue(w, run);
});

test('reconnect: a changed password ends with after it got NAME and the way out; the next reconnect may try again', LIMIT, async () => {
  const w = await world([entry(), entry({ name: 'web1b' })]);
  const vault = storeVault(WRONG);
  const run = await begin(w, { vault, terminal: fakeTerminal([]) });
  // At start the second target to the same server is not tried.
  assert.match(run.proc.stderr.text, /SKIPPED +web1b +not tried: an earlier login of web1 failed/);
  const after = `ssh exited with code 255 after it got ${NAME}; if the server refused it, replace it`;
  const before = run.proc.stderr.text.length;
  assert.deepEqual(await reconnect(w, 'web1'), { messages: [{ line: `ssh web1 SKIPPED ${after}` }], result: { end: 1 } });
  const said = run.proc.stderr.text.slice(before);
  assert.ok(said.indexOf(`to replace ${NAME}, run: ksproxy secrets set ${NAME}`) !== -1, said);
  assert.ok(said.indexOf('ksproxy secrets set') < said.indexOf('SKIPPED'), 'the way out comes before SKIPPED');
  assert.equal(lines(w.logs.ask).length, 2);
  // The owner replaced the value: a reconnect looks it up again and tries, also the target that start did not try.
  vault.store.value = VALUE;
  assert.deepEqual(await reconnect(w, 'web1b'), { messages: [{ line: 'ssh web1b UP' }], result: { end: 0 } });
  assert.deepEqual(await reconnect(w, 'web1'), { messages: [{ line: 'ssh web1 UP' }], result: { end: 0 } });
  assert.equal(lines(w.logs.ask).length, 4);
  assertNoValue(w, run);
});

test('reconnect: a one-time code, or a host key, ends the login with its text and the terminal is never asked', LIMIT, async () => {
  const w = await world([entry()]);
  const terminal = fakeTerminal(['123456', 'yes']);
  const run = await begin(w, { vault: storeVault(VALUE), terminal });
  for (const steps of ['password,code', 'hostkey,password']) {
    w.steps(steps);
    assert.deepEqual(await reconnect(w, 'web1'), {
      messages: [{ line: 'ssh web1 SKIPPED ssh asked a question that a reconnect cannot answer' }], result: { end: 1 },
    }, steps);
  }
  assert.deepEqual(terminal.asked, []);
  assert.doesNotMatch(run.proc.stderr.text, /ksproxy secrets set|after it got/);
  assertNoValue(w, run);
});

test('reconnect: a stop during the login leaves no ssh behind', LIMIT, async () => {
  const w = await world([entry()]);
  const run = await begin(w, { vault: storeVault(VALUE), terminal: fakeTerminal([]) });
  w.steps('password,hang');
  const going = reconnect(w, 'web1').catch(() => null);
  await waitFor(() => lines(w.logs.ask).length === 2, 20000, 'the question of the reconnect');
  const { pid } = lines(w.logs.ask)[1];
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  runs.delete(run);
  await going;
  await waitFor(() => !alive(pid), 5000, 'the ssh of the reconnect to end');
  assert.doesNotMatch(run.proc.stderr.text, /after it got|ksproxy secrets set/);
  assertNoValue(w, run);
});

test('reconnect: an entry without the field opens as before: BatchMode=yes, no helper', LIMIT, async () => {
  const w = await world([entry(), { name: 'web3', host: 'web3.example.com', allow: ['uptime'] }], { steps: 'password' });
  // The fake asks the password of every -M: web3, which has no helper, fails at start, and opens once it asks nothing.
  const run = await begin(w, { vault: storeVault(VALUE), terminal: fakeTerminal([]) });
  w.steps(null);
  assert.deepEqual(await reconnect(w, 'web3'), { messages: [{ line: 'ssh web3 UP' }], result: { end: 0 } });
  const words = masters(w).at(-1);
  assert.equal(words.at(-1), 'web3.example.com');
  assert.ok(words.includes('BatchMode=yes'));
  assert.equal(words.includes('BatchMode=no') || words.includes('NumberOfPasswordPrompts=1'), false);
  const env = masterEnvs(w).at(-1);
  assert.equal(env.SSH_ASKPASS, '/usr/bin/false');
  assert.equal('KSPROXY_ASK_TOKEN' in env, false);
  assertNoValue(w, run);
});

test('reconnect: with an identityFile and no value, the key alone opens as before; a key that fails says why', LIMIT, async () => {
  const w = await world([entry({ identityFile: '/placeholder-key' })], { steps: null });
  const keyFile = path.join(w.base, 'id_web1');
  fs.writeFileSync(keyFile, 'not a key\n');
  const file = path.join(w.env[key('CONFIG', 'DIR')], 'inventory.json');
  fs.writeFileSync(file, fs.readFileSync(file, 'utf8').replace('/placeholder-key', keyFile));
  // At start the typed value was not needed: it is not remembered, so the reconnect finds none.
  const vault = storeVault(null);
  const terminal = fakeTerminal([VALUE]);
  const run = await begin(w, { vault, terminal });
  assert.match(run.proc.stderr.text, new RegExp(`WARN +web1 +${NAME} was not needed`));
  assert.deepEqual(vault.store.written, []);
  assert.deepEqual(await reconnect(w, 'web1'), { messages: [{ line: 'ssh web1 UP' }], result: { end: 0 } });
  const words = masters(w)[1];
  assert.ok(words.includes('BatchMode=yes'));
  assert.equal(words.includes('BatchMode=no'), false);
  assert.equal(masterEnvs(w)[1].SSH_ASKPASS, '/usr/bin/false');
  // The server now wants the password: the key alone fails, nothing is asked, and the text says why.
  w.steps('password');
  assert.deepEqual(await reconnect(w, 'web1'), {
    messages: [{ line: `ssh web1 SKIPPED ssh exited with code 255; the key alone was tried: ${NAME} is not set` }], result: { end: 1 },
  });
  assert.equal(lines(w.logs.ask).length, 0);
  assert.equal(terminal.asked.length, 1);
  // With the value in the store, the reconnect uses the helper again.
  vault.store.value = VALUE;
  assert.deepEqual(await reconnect(w, 'web1'), { messages: [{ line: 'ssh web1 UP' }], result: { end: 0 } });
  assert.ok(masters(w).at(-1).includes('BatchMode=no'));
  assert.equal(lines(w.logs.ask).length, 1);
  assertNoValue(w, run);
});

test('reconnect: without an identityFile a missing value skips the target, and no ssh starts', LIMIT, async () => {
  const w = await world([entry()]);
  const vault = storeVault(VALUE);
  const run = await begin(w, { vault, terminal: fakeTerminal([]) });
  vault.store.value = null;
  assert.deepEqual(await reconnect(w, 'web1'), { messages: [{ line: `ssh web1 SKIPPED ${NAME} is not set` }], result: { end: 1 } });
  assert.equal(masters(w).length, 1);
  assertNoValue(w, run);
});

test('reconnect: an ssh older than 8.4 skips the target, as at start', LIMIT, async () => {
  const w = await world([entry()], { extraEnv: { [key('FAKE', 'SSH', 'VERSION')]: 'OpenSSH_8.3p1\n' } });
  const run = await begin(w, { vault: storeVault(VALUE), terminal: fakeTerminal([]) });
  assert.match(run.proc.stderr.text, /SKIPPED +web1 +a saved password needs OpenSSH 8.4/);
  assert.deepEqual(await reconnect(w, 'web1'), {
    messages: [{ line: 'ssh web1 SKIPPED a saved password needs OpenSSH 8.4 or later on this machine' }], result: { end: 1 },
  });
  assert.equal(masters(w).length, 0);
});
