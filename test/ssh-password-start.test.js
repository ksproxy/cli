import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { main } from '../src/cli.js';
import { CAN_CHANGE } from '../src/inventory-access.js';
import {
  loginMemory, openAskpass, openTarget, readSecrets, sshTooOld, wayOutOf,
} from '../src/start.js';
import {
  cleanupAll, fakeProcess, launch, makeWorld, ready, stopWith, withoutOldFields,
} from './start-helpers.js';

after(() => cleanupAll());

// start and doctor of an ssh target with passwordEnv, through test/fixtures/fake-ssh.js, which asks through
// SSH_ASKPASS as OpenSSH does: the password goes to the ssh that logs in and nowhere else.

const key = (...parts) => ['KSPROXY', ...parts].join('_');
const NAME = 'WEB1_PASSWORD';
const VALUE = 'correct horse 42';
const WRONG = 'wrong horse 17';
const SKIP = 'SKIPPED';
const entry = (more = {}) => ({
  name: 'web1', host: 'web1.example.com', passwordEnv: NAME, allow: ['uptime'], ...more,
});

// A world with these ssh entries, the fake ssh asking for a password and logging its words, its environment and its
// questions. The value is in the variable unless value is null.
async function world(ssh, { value = VALUE, extraEnv = {}, steps = 'password' } = {}) {
  const w = await makeWorld({ ssh });
  delete w.env[key('PROJECT')];
  w.logs = {
    argv: path.join(w.base, 'argv.log'), env: path.join(w.base, 'env.log'), ask: path.join(w.base, 'ask.log'),
  };
  Object.assign(w.env, {
    [key('FAKE', 'SSH', 'LOG')]: w.logs.argv,
    [key('FAKE', 'SSH', 'ENV', 'LOG')]: w.logs.env,
    [key('FAKE', 'SSH', 'ASK', 'LOG')]: w.logs.ask,
    [key('FAKE', 'SSH', 'ASK', 'PASSWORD')]: VALUE,
    NO_COLOR: '1',
    ...(steps === null ? {} : { [key('FAKE', 'SSH', 'ASK')]: steps }),
    ...extraEnv,
  });
  if (value !== null) w.env[NAME] = value;
  return w;
}

const lines = (file) => (fs.existsSync(file) ? fs.readFileSync(file, 'utf8').trim().split('\n').map((one) => JSON.parse(one)) : []);
const masters = (w) => lines(w.logs.argv).filter((argv) => argv.includes('-M'));
const versions = (w) => lines(w.logs.argv).filter((argv) => argv.length === 1 && argv[0] === '-V');

// A terminal that answers each question with the next answer (null: cancelled), and a store that remembers nothing.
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
      return answer === undefined || answer === null ? { cancelled: true } : { value: answer };
    },
  };
}
function fakeVault() {
  const written = [];
  return {
    written,
    read: async () => ({ missing: true }),
    write: async (type, name) => {
      written.push(`${type} ${name}`);
      return { ok: true };
    },
    needsPassphrase: () => false,
    forgetLock() {},
  };
}

// Every text a person or an agent could read after a run: the files of the state folder, the arguments and the
// environment the fake ssh logged, and the screen. The value is in none of them.
function everyText(w, run) {
  const found = [];
  const walk = (dir) => {
    for (const item of fs.existsSync(dir) ? fs.readdirSync(dir, { withFileTypes: true }) : []) {
      const full = path.join(dir, item.name);
      if (item.isDirectory()) walk(full);
      else if (item.isFile()) found.push(fs.readFileSync(full, 'utf8'));
    }
  };
  walk(path.join(w.base, 'st'));
  found.push(fs.existsSync(w.logs.argv) ? fs.readFileSync(w.logs.argv, 'utf8') : '');
  for (const one of lines(w.logs.env)) found.push(JSON.stringify(one.argv), JSON.stringify(Object.keys(one.env)));
  found.push(run.proc.stderr.text, run.proc.stdout.text);
  return found;
}
function assertNoValue(w, run, values = [VALUE, WRONG]) {
  for (const text of everyText(w, run)) for (const value of values) assert.equal(text.includes(value), false, `${value} in ${text.slice(0, 300)}`);
}

async function startWith(w, host = {}, options = { all: true }) {
  const run = launch(w, options, { limits: { followMs: 50 }, ...host });
  await ready(run);
  return run;
}

test('start: a password from the variable logs in without a question, and nowhere else is it', async () => {
  const w = await world([entry()]);
  const run = await startWith(w);
  const [one] = masters(w);
  const args = one.join(' ');
  assert.match(args, /-o BatchMode=no -o NumberOfPasswordPrompts=1 -o ControlPath=/);
  assert.match(args, /-o PreferredAuthentications=keyboard-interactive,password/);
  assert.match(run.proc.stderr.text, /ssh +UP +web1/);
  // The one WARN line is the inventory check; no other line warns.
  assert.ok(run.proc.stderr.text.startsWith(`WARN ${CAN_CHANGE}\n`), run.proc.stderr.text);
  assert.doesNotMatch(withoutOldFields(run.proc.stderr.text.slice(`WARN ${CAN_CHANGE}\n`.length)), /WARN/);
  const [asked] = lines(w.logs.ask);
  assert.equal(asked.prompt, "alice@web1.example.com's password: ");
  assert.equal(asked.right, true);
  // The login's environment names the program, the socket and a token, never the value.
  const env = lines(w.logs.env).find((one2) => one2.argv.includes('-M')).env;
  assert.equal(env.SSH_ASKPASS_REQUIRE, 'force');
  assert.match(env.SSH_ASKPASS, /ssh-askpass$/);
  // The fake's own setting holds the right value so that it can judge an answer; the login's environment never does.
  const { [key('FAKE', 'SSH', 'ASK', 'PASSWORD')]: own, ...rest } = env;
  assert.equal(own, VALUE);
  assert.equal(Object.values(rest).includes(VALUE), false);
  assert.equal(NAME in env, false);
  assert.ok(fs.existsSync(env.SSH_ASKPASS));
  assert.ok(fs.existsSync(env.KSPROXY_ASK_SOCKET));
  assert.equal(await stopWith(run), 0);
  // The program file and the socket go with the end of start.
  assert.equal(fs.existsSync(env.SSH_ASKPASS), false);
  assert.equal(fs.existsSync(env.KSPROXY_ASK_SOCKET), false);
  assertNoValue(w, run);
});

test('start: the session, the agent file and list_targets hold nothing of the password', async () => {
  const w = await world([entry()]);
  const run = await startWith(w);
  const session = JSON.parse(fs.readFileSync(path.join(w.sessionDir, 'session.json'), 'utf8'));
  assert.deepEqual(Object.keys(session.targets[0]).sort(), ['allow', 'description', 'host', 'kind', 'name', 'socket', 'state']);
  for (const item of fs.readdirSync(w.sessionDir)) {
    const full = path.join(w.sessionDir, item);
    if (fs.statSync(full).isFile() && item !== 'ssh-askpass') {
      const text = fs.readFileSync(full, 'utf8');
      assert.equal(text.includes(NAME), false, item);
      assert.equal(text.includes('passwordEnv'), false, item);
    }
  }
  assert.equal(await stopWith(run), 0);
});

test('start: a typed password is asked once, hidden, and remembered after the target opened', async () => {
  const w = await world([entry()], { value: null });
  const terminal = fakeTerminal([VALUE]);
  const vault = fakeVault();
  const run = await startWith(w, { terminal, vault });
  assert.deepEqual(terminal.asked, [`${NAME} for web1 (hidden, Enter to skip): `]);
  assert.deepEqual(vault.written, [`secret ${NAME}`]);
  assert.match(run.proc.stderr.text, new RegExp(`remembered ${NAME}\\n`));
  assert.equal(await stopWith(run), 0);
  assertNoValue(w, run);
});

test('start: a wrong typed password skips the target with a way out, and is not remembered', async () => {
  const w = await world([entry()], { value: null });
  const terminal = fakeTerminal([WRONG]);
  const vault = fakeVault();
  const run = launch(w, { all: true }, { terminal, vault });
  assert.equal(await run.done, 1);
  const text = run.proc.stderr.text;
  assert.match(text, new RegExp(`ssh exited with code 255 after it got ${NAME}; if the server refused it, replace it`));
  assert.ok(text.indexOf(`to replace ${NAME}, run: ksproxy secrets set ${NAME}`) !== -1);
  assert.ok(text.indexOf('ksproxy secrets set') < text.indexOf(SKIP), 'the way out comes before SKIPPED');
  assert.deepEqual(vault.written, []);
  assertNoValue(w, run);
});

test('start: a wrong password from the variable says to change the variable', async () => {
  const w = await world([entry()], { value: WRONG });
  const run = launch(w, { all: true });
  assert.equal(await run.done, 1);
  assert.match(run.proc.stderr.text, new RegExp(`${NAME} came from the variable ${NAME}: change it and start again`));
  assertNoValue(w, run);
});

test('start: the second target to the same server is not tried after a refused password, another server is', async () => {
  const w = await world([
    entry({ name: 'web1' }),
    entry({ name: 'web1b' }),
    entry({ name: 'web1c', options: ['User=bob'] }),
    entry({ name: 'web1d', options: ['Port=2200'] }),
    entry({ name: 'web2', host: 'web2.example.com' }),
    { name: 'web3', host: 'web1.example.com', allow: ['uptime'] },
  ], { value: WRONG });
  const run = launch(w, { all: true });
  assert.equal(await run.done, 1);
  const text = run.proc.stderr.text;
  const notTried = `not tried: an earlier login of web1 failed after it got ${NAME}`;
  assert.equal(text.split(notTried).length - 1, 1, text);
  assert.match(text, new RegExp(`${SKIP} +web1b +${notTried}`));
  // A User, a Port, another host and no passwordEnv are other logins.
  assert.equal(masters(w).length, 5);
  assertNoValue(w, run);
});

test('start: ssh older than 8.4 skips the target before any question, and is looked at once', async () => {
  const w = await world([entry(), entry({ name: 'web2', host: 'web2.example.com' })], {
    value: null, extraEnv: { [key('FAKE', 'SSH', 'VERSION')]: 'OpenSSH_8.3p1 Ubuntu-1, OpenSSL 1.1.1f  31 Mar 2020\n' },
  });
  const terminal = fakeTerminal([VALUE]);
  const run = launch(w, { all: true }, { terminal, vault: fakeVault() });
  assert.equal(await run.done, 1);
  const text = run.proc.stderr.text;
  assert.match(text, new RegExp(`${SKIP} +web1 +a saved password needs OpenSSH 8.4 or later on this machine`));
  assert.match(text, new RegExp(`${SKIP} +web2 +a saved password needs OpenSSH 8.4 or later on this machine`));
  assert.deepEqual(terminal.asked, []);
  assert.equal(masters(w).length, 0);
  assert.equal(versions(w).length, 1);
});

test('start: ssh 8.4 and newer, and an unreadable version, open the target; no ssh -V without the field', async () => {
  for (const [version, tried] of [['OpenSSH_8.4p1, OpenSSL\n', true], ['OpenSSH_10.0p2\n', true], ['not a version\n', true], ['', true], ['OpenSSH_7.9\n', false]]) {
    const w = await world([entry()], { extraEnv: { [key('FAKE', 'SSH', 'VERSION')]: version } });
    const run = launch(w, { all: true });
    if (tried) {
      await ready(run);
      assert.equal(masters(w).length, 1, version);
      assert.equal(await stopWith(run), 0);
    } else {
      assert.equal(await run.done, 1);
      assert.equal(masters(w).length, 0);
    }
    assert.equal(versions(w).length, 1);
  }
  const plain = await world([{ name: 'web3', host: 'web3.example.com', allow: ['uptime'] }], { steps: null });
  const run = await startWith(plain);
  assert.equal(versions(plain).length, 0);
  assert.equal(masters(plain).length, 1);
  assert.equal(await stopWith(run), 0);
});

test('start: a value that is not one line of at most 1023 bytes is refused before ssh starts', async () => {
  for (const value of [`${VALUE}\nsecond`, 'x'.repeat(1024)]) {
    const w = await world([entry()], { value });
    const run = launch(w, { all: true });
    assert.equal(await run.done, 1);
    assert.match(run.proc.stderr.text, new RegExp(`${NAME} cannot be an ssh password: it has a line end or is longer than 1023 bytes`));
    assert.equal(masters(w).length, 0);
    assertNoValue(w, run, [value, value.split('\n')[0]].filter((one) => one.length > 3));
  }
});

test('start: with a key that was enough, the typed value is not used, not remembered, and a WARN says so', async () => {
  const keyFile = (w) => path.join(w.base, 'id_web1');
  const w = await world([entry({ identityFile: '/placeholder-key' })], { value: null, steps: null });
  fs.writeFileSync(keyFile(w), 'not a key\n');
  const file = path.join(w.env[key('CONFIG', 'DIR')], 'inventory.json');
  fs.writeFileSync(file, fs.readFileSync(file, 'utf8').replace('/placeholder-key', keyFile(w)));
  const terminal = fakeTerminal([VALUE]);
  const vault = fakeVault();
  const run = await startWith(w, { terminal, vault });
  const text = run.proc.stderr.text;
  assert.match(text, new RegExp(`WARN +web1 +${NAME} was not needed: ssh logged in without it`));
  assert.doesNotMatch(text, /remembered/);
  assert.deepEqual(vault.written, []);
  // With an identity file, ssh does not get PreferredAuthentications.
  assert.equal(masters(w)[0].some((word) => word.startsWith('PreferredAuthentications')), false);
  assert.equal(await stopWith(run), 0);
  assertNoValue(w, run);
});

// A world with one ssh entry with an identityFile (a file that ssh never reads: the fake does not), and the value in no
// source unless value is given.
async function keyedWorld(more = {}, options = {}) {
  const w = await world([entry({ identityFile: '/placeholder-key', ...more })], { value: null, ...options });
  const keyFile = path.join(w.base, 'id_web1');
  fs.writeFileSync(keyFile, 'not a key\n');
  const file = path.join(w.env[key('CONFIG', 'DIR')], 'inventory.json');
  fs.writeFileSync(file, fs.readFileSync(file, 'utf8').replace('/placeholder-key', keyFile));
  return w;
}

test('start: with an identityFile and no value, and no terminal to ask in, the key alone opens the target, in batch, with no helper', async () => {
  const w = await keyedWorld({}, { steps: null });
  const run = await startWith(w);
  assert.match(run.proc.stderr.text, /ssh +UP +web1/);
  assert.ok(run.proc.stderr.text.startsWith(`WARN ${CAN_CHANGE}\n`), run.proc.stderr.text);
  assert.doesNotMatch(withoutOldFields(run.proc.stderr.text.slice(`WARN ${CAN_CHANGE}\n`.length)), /WARN|SKIPPED|is not set/);
  assert.equal(masters(w).length, 1);
  const words = masters(w)[0];
  assert.ok(words.includes('BatchMode=yes'));
  assert.equal(words.includes('BatchMode=no') || words.includes('NumberOfPasswordPrompts=1'), false);
  assert.equal(words.some((word) => word.startsWith('PreferredAuthentications')), false);
  const env = lines(w.logs.env).find((one) => one.argv.includes('-M')).env;
  assert.equal(env.SSH_ASKPASS, '/usr/bin/false');
  assert.equal('KSPROXY_ASK_TOKEN' in env, false);
  assert.equal('KSPROXY_ASK_SOCKET' in env, false);
  assert.equal(lines(w.logs.ask).length, 0);
  assert.equal(await stopWith(run), 0);
  assertNoValue(w, run);
});

test('start: with an identityFile and no value, and no terminal, a key that is refused fails with the target, the variable and no value', async () => {
  const w = await keyedWorld();
  const run = launch(w, { all: true });
  assert.equal(await run.done, 1);
  assert.match(run.proc.stderr.text, new RegExp(`${SKIP} +web1 +ssh exited with code 255; the key alone was tried: ${NAME} is not set\\n`));
  assert.ok(masters(w)[0].includes('BatchMode=yes'));
  assert.equal(lines(w.logs.ask).length, 0);
  assertNoValue(w, run);
});

test('start: with a terminal that can ask, an identityFile and no value still ask; Enter skips the target as before', async () => {
  const w = await keyedWorld({}, { steps: null });
  const terminal = fakeTerminal([]);
  const run = launch(w, { all: true }, { terminal, vault: fakeVault() });
  assert.equal(await run.done, 1);
  assert.deepEqual(terminal.asked, [`${NAME} for web1 (hidden, Enter to skip): `]);
  assert.match(run.proc.stderr.text, new RegExp(`${SKIP} +web1 +${NAME} is not set\\n`));
  assert.equal(masters(w).length, 0);
});

test('start: without an identityFile and no value, and no terminal, the target is skipped and no ssh starts', async () => {
  const w = await world([entry()], { value: null });
  const run = launch(w, { all: true });
  assert.equal(await run.done, 1);
  assert.match(run.proc.stderr.text, new RegExp(`${SKIP} +web1 +${NAME} is not set\\n`));
  assert.equal(masters(w).length, 0);
});

test('doctor: with an identityFile and no value, the key alone is tried in batch: OK when it works, FAIL with the variable when it is refused', async () => {
  const ok = await keyedWorld({}, { steps: null });
  const proc = fakeProcess();
  assert.equal(await main(['doctor'], ok.env, { process: proc }), 0, proc.stdout.text);
  assert.match(proc.stdout.text, /ssh +web1 +OK +connected/);
  assert.ok(masters(ok)[0].includes('BatchMode=yes'));
  assert.equal(lines(ok.logs.ask).length, 0);
  const refused = await keyedWorld();
  const second = fakeProcess();
  assert.equal(await main(['doctor'], refused.env, { process: second }), 1);
  assert.match(second.stdout.text, new RegExp(`ssh +web1 +FAIL +ssh exited with code 255; the key alone was tried: ${NAME} is not set`));
  assert.equal(lines(refused.logs.ask).length, 0);
  const bare = await world([entry()], { value: null });
  const third = fakeProcess();
  assert.equal(await main(['doctor'], bare.env, { process: third }), 1);
  assert.match(third.stdout.text, new RegExp(`ssh +web1 +FAIL +${NAME} is not set`));
  assert.equal(masters(bare).length, 0);
});

test('start: no short-secret warning for a password that ssh alone gets', async () => {
  const w = await world([entry()], { value: 'pw', extraEnv: { [key('FAKE', 'SSH', 'ASK', 'PASSWORD')]: 'pw' } });
  const run = await startWith(w);
  assert.doesNotMatch(run.proc.stderr.text, /hiding it in output/);
  assert.match(run.proc.stderr.text, /ssh +UP +web1/);
  assert.equal(await stopWith(run), 0);
});

test('start: another question of ssh goes to the terminal, hidden, and is never remembered', async () => {
  const w = await world([entry()], { steps: 'hostkey,password' });
  const terminal = fakeTerminal(['yes']);
  const run = await startWith(w, { terminal, vault: fakeVault() });
  assert.equal(terminal.asked.length, 1);
  assert.match(terminal.asked[0], /^ssh of web1: The authenticity of host/);
  assert.match(terminal.asked[0], /\(hidden\) $/);
  assert.equal(await stopWith(run), 0);
});

test('start: an Enter alone at a question that is not a password question is an answer, an empty line', async () => {
  const w = await world([entry()], { steps: 'hostkey,password' });
  const terminal = fakeTerminal(['']);
  const run = launch(w, { all: true }, { terminal, vault: fakeVault() });
  assert.equal(await run.done, 1);
  // The fake ssh got an empty line, so it ended at the host key: not the text of a question that was not answered.
  assert.match(run.proc.stderr.text, /ssh +SKIPPED +web1 +ssh exited with code 255\n/);
  assert.equal(lines(w.logs.ask)[0].right, false);
});

test('start: a question of ssh without a terminal ends the login with a text', async () => {
  const w = await world([entry()], { steps: 'hostkey,password' });
  const run = launch(w, { all: true });
  assert.equal(await run.done, 1);
  assert.match(run.proc.stderr.text, /ssh asked a question, and ksproxy start has no terminal/);
  assertNoValue(w, run);
});

test('start: a stop during the login ends the ssh and says nothing of the value', async () => {
  const w = await world([entry()], { steps: 'password,hang' });
  const run = launch(w, { all: true });
  await new Promise((resolve) => {
    const timer = setInterval(() => {
      if (lines(w.logs.ask).length > 0) {
        clearInterval(timer);
        resolve();
      }
    }, 20);
  });
  assert.equal(await stopWith(run), 0);
  assert.doesNotMatch(run.proc.stderr.text, /ksproxy secrets set/);
  assert.doesNotMatch(run.proc.stderr.text, /after it got/);
  assertNoValue(w, run);
});

test('start: an entry without the field opens as before: no helper, no ssh -V, the same words', async () => {
  const w = await world([{ name: 'web3', host: 'web3.example.com', allow: ['uptime'] }], { steps: null });
  const run = await startWith(w);
  const args = masters(w)[0];
  assert.equal(args.includes('BatchMode=no') || args.includes('NumberOfPasswordPrompts=1'), false);
  const env = lines(w.logs.env).find((one) => one.argv.includes('-M')).env;
  assert.equal('KSPROXY_ASK_TOKEN' in env, false);
  assert.deepEqual(fs.readdirSync(w.sessionDir).filter((item) => item === 'ssh-askpass'), []);
  assert.equal(versions(w).length, 0);
  assert.equal(await stopWith(run), 0);
});

test('doctor: a password from the variable is used once and the check says OK; no value says it is not set', async () => {
  const w = await world([entry()]);
  const proc = fakeProcess();
  assert.equal(await main(['doctor'], w.env, { process: proc }), 0, proc.stdout.text);
  assert.match(proc.stdout.text, /ssh +web1 +OK +connected/);
  assert.equal(lines(w.logs.ask).length, 1);
  for (const text of [proc.stdout.text, proc.stderr.text]) assert.equal(text.includes(VALUE), false);

  const bare = await world([entry()], { value: null });
  const second = fakeProcess();
  assert.equal(await main(['doctor'], bare.env, { process: second }), 1);
  assert.match(second.stdout.text, new RegExp(`ssh +web1 +FAIL +${NAME} is not set`));
  assert.equal(masters(bare).length, 0);
});

test('doctor: a refused password shows the way out, and a later target to that server is not tried', async () => {
  const w = await world([entry(), entry({ name: 'web1b' })], { value: WRONG });
  const proc = fakeProcess();
  assert.equal(await main(['doctor'], w.env, { process: proc }), 1);
  assert.match(proc.stdout.text, new RegExp(`ksproxy: ${NAME} came from the variable|${NAME} came from the variable`));
  assert.match(proc.stdout.text, /not tried: an earlier login of web1 failed/);
  assert.equal(masters(w).length, 1);
  assert.equal(proc.stdout.text.includes(WRONG), false);
});

test('doctor: ssh older than 8.4 fails the target with the reason', async () => {
  const w = await world([entry()], { extraEnv: { [key('FAKE', 'SSH', 'VERSION')]: 'OpenSSH_7.4p1\n' } });
  const proc = fakeProcess();
  assert.equal(await main(['doctor'], w.env, { process: proc }), 1);
  assert.match(proc.stdout.text, /a saved password needs OpenSSH 8.4 or later on this machine/);
});

// The functions of the helper of start, on their own.

test('wayOutOf: one line by where the value came from, never a value', () => {
  assert.equal(wayOutOf(NAME, 'env'), `${NAME} came from the variable ${NAME}: change it and start again`);
  assert.equal(wayOutOf(NAME, 'command'), `${NAME} came from its command in "secrets": change what the command gives and start again`);
  for (const from of ['store', 'typed', undefined]) assert.equal(wayOutOf(NAME, from), `to replace ${NAME}, run: ksproxy secrets set ${NAME}`);
});

test('readSecrets passes on where each value came from', async () => {
  const kind = { secrets: () => ({ env: ['A_ONE', 'A_TWO'], files: [] }) };
  const got = await readSecrets(kind, {}, async (name) => ({ value: `value of ${name}`, from: name === 'A_ONE' ? 'env' : 'typed' }));
  assert.deepEqual(got.from, { A_ONE: 'env', A_TWO: 'typed' });
  assert.deepEqual((await readSecrets({}, {}, null)).from, {});
});

test('sshTooOld: below 8.4 only; nothing readable, or no program, counts as new enough', async () => {
  const w = await world([entry()]);
  const at = async (text) => sshTooOld({ ...w.env, [key('FAKE', 'SSH', 'VERSION')]: text });
  assert.equal(await at('OpenSSH_7.9p1\n'), true);
  assert.equal(await at('OpenSSH_8.3p1\n'), true);
  assert.equal(await at('OpenSSH_8.4p1\n'), false);
  assert.equal(await at('OpenSSH_8.9p1\n'), false);
  assert.equal(await at('OpenSSH_9.0p1\n'), false);
  assert.equal(await at('OpenSSH_10.0p2\n'), false);
  assert.equal(await at(''), false);
  assert.equal(await sshTooOld({ ...w.env, [key('SSH')]: path.join(w.base, 'no-such-ssh') }), false);
});

test('loginMemory: a server is skipped after a login that failed with the value, never after one that worked', () => {
  const memory = loginMemory();
  const web1 = entry();
  assert.equal(memory.problem(web1), null);
  assert.equal(memory.problem({ name: 'x', host: 'web1.example.com' }), null);
  memory.failed(web1);
  assert.equal(memory.problem(entry({ name: 'other' })), `not tried: an earlier login of web1 failed after it got ${NAME}`);
  assert.equal(memory.problem(entry({ options: ['user=bob'] })), null);
  assert.equal(memory.problem(entry({ options: ['PORT=2200'] })), null);
  assert.equal(memory.problem(entry({ passwordEnv: 'OTHER_PASSWORD' })), null);
  assert.equal(memory.problem(entry({ host: 'web2.example.com' })), null);
  assert.equal(memory.problem({ name: 'x', host: 'web1.example.com' }), null);
  memory.failed(entry({ name: 'later' }));
  assert.equal(memory.problem(web1), `not tried: an earlier login of web1 failed after it got ${NAME}`);
  memory.worked(entry({ host: 'web2.example.com' }));
  memory.failed(entry({ host: 'web2.example.com' }));
  assert.equal(memory.problem(entry({ host: 'web2.example.com' })), null);
  assert.equal(loginMemory({ tooOld: true }).problem(web1), 'a saved password needs OpenSSH 8.4 or later on this machine');
  assert.equal(loginMemory({ tooOld: true }).problem({ name: 'x', host: 'h' }), null);
});

test('openAskpass: null without a target with the field, else one server per project that close removes', async () => {
  const w = await world([entry()]);
  const env = { ...w.env, KSPROXY_STATE_DIR: path.join(w.base, 'own') };
  const sessionDir = path.join(w.base, 'own', 'session');
  fs.mkdirSync(path.join(w.base, 'own', 's'), { recursive: true });
  fs.mkdirSync(sessionDir, { recursive: true });
  assert.equal(await openAskpass({
    env, sessionDir, terminal: null, selection: { ssh: [{ name: 'web3', host: 'web3.example.com' }] },
  }), null);
  const run = await openAskpass({
    env, sessionDir, terminal: null, selection: { ssh: [entry()] },
  });
  assert.deepEqual(Object.keys(run.askpass).sort(), ['login', 'memory', 'other']);
  assert.ok(fs.existsSync(path.join(sessionDir, 'ssh-askpass')));
  await run.close();
  assert.equal(fs.existsSync(path.join(sessionDir, 'ssh-askpass')), false);
});

test('openTarget: a reconnect is never skipped by the memory of the logins; a login that gave its value says its way out', async () => {
  const logged = [];
  const said = [];
  const base = {
    lookup: async () => ({ value: VALUE, from: 'store' }),
    ports: new Map(),
    lifecycle: (one) => logged.push(`${one.event} ${one.message}`),
    onOpened() {},
    tunnel: undefined,
  };
  const kind = {
    key: 'ssh',
    label: 'ssh',
    secrets: () => ({ env: [NAME], files: [] }),
    passwordWay: (t) => t,
    openingMessage: () => 'web1.example.com',
    async open() {
      return { ok: false, error: 'ssh exited with code 255 after it got WEB1_PASSWORD', gaveSecret: NAME };
    },
  };
  const memory = loginMemory();
  memory.failed(entry({ name: 'web0' }));
  const context = (more) => ({
    env: {}, signal: new AbortController().signal, say: (text) => said.push(text), ...more,
  });
  const open = (call) => call();
  const skipped = await openTarget(kind, entry(), {
    ...base, context: context({ askpass: { memory } }), open,
  });
  assert.deepEqual(skipped, { skipped: `not tried: an earlier login of web0 failed after it got ${NAME}` });
  assert.deepEqual(said, []);
  const reconnect = await openTarget(kind, entry(), {
    ...base, context: context({ askpass: { memory }, reconnect: true }), open,
  });
  assert.equal(reconnect.skipped, 'ssh exited with code 255 after it got WEB1_PASSWORD');
  assert.deepEqual(said, [`to replace ${NAME}, run: ksproxy secrets set ${NAME}`]);
});

test('openTarget: at a reconnect an ssh older than 8.4 still skips the target before any lookup', async () => {
  let looked = 0;
  const logged = [];
  const got = await openTarget({
    key: 'ssh', label: 'ssh', openingMessage: () => 'h', passwordWay: (t) => t,
  }, entry(), {
    lookup: async () => {
      looked += 1;
      return { value: VALUE };
    },
    ports: new Map(),
    lifecycle: (one) => logged.push(`${one.event} ${one.message}`),
    onOpened() {},
    open: (call) => call(),
    context: {
      env: {}, signal: new AbortController().signal, say() {}, askpass: { memory: loginMemory({ tooOld: true }) }, reconnect: true,
    },
  });
  assert.deepEqual(got, { skipped: 'a saved password needs OpenSSH 8.4 or later on this machine' });
  assert.equal(looked, 0);
});

test('openTarget: a secret that may be missing reaches open as missingSecrets at a reconnect, and at a start only when it could not be asked', async () => {
  const kind = {
    key: 'ssh',
    label: 'ssh',
    secrets: () => ({ env: [NAME], files: [], optionalAtReconnect: [NAME] }),
    openingMessage: () => 'web1.example.com',
    async open(t, ctx) {
      seen.push(ctx);
      return { ok: true, extras: {} };
    },
  };
  const seen = [];
  const parts = (reconnect, lookup) => ({
    lookup,
    ports: new Map(),
    lifecycle() {},
    onOpened() {},
    open: (call) => call(),
    context: {
      env: {}, signal: new AbortController().signal, say() {}, ...(reconnect ? { reconnect: true } : {}),
    },
  });
  const notSet = async () => ({ error: `${NAME} is not set` });
  const opened = await openTarget(kind, entry({ identityFile: '/keys/id_web1' }), parts(true, notSet));
  assert.ok(opened.opened);
  assert.deepEqual(seen[0].secrets, {});
  assert.deepEqual(seen[0].missingSecrets, { [NAME]: `${NAME} is not set` });
  const atStart = await openTarget(kind, entry({ identityFile: '/keys/id_web1' }), parts(false, notSet));
  assert.deepEqual(atStart, { skipped: `${NAME} is not set` });
  assert.equal(seen.length, 1);
  // A start that could not ask goes on with the key alone; one that asked and got no answer, or a name that is not optional, does not.
  const unasked = async () => ({ error: `${NAME} is not set`, unasked: true });
  assert.ok((await openTarget(kind, entry({ identityFile: '/keys/id_web1' }), parts(false, unasked))).opened);
  assert.deepEqual(seen[1].secrets, {});
  assert.deepEqual(seen[1].missingSecrets, { [NAME]: `${NAME} is not set` });
  assert.equal(seen[1].reconnect, undefined);
  seen.length = 1;
  await openTarget(kind, entry(), parts(true, async () => ({ value: VALUE, from: 'store' })));
  assert.equal('missingSecrets' in seen[1], false);
  assert.deepEqual(seen[1].secrets, { [NAME]: VALUE });
});

test('readSecrets: at a reconnect only a name of optionalAtReconnect may be missing, with its error kept', async () => {
  const kind = { secrets: () => ({ env: ['A_ONE', 'A_TWO'], files: [], optionalAtReconnect: ['A_ONE'] }) };
  const lookup = async (name) => (name === 'A_ONE' ? { error: 'A_ONE is not set' } : { value: 'value of A_TWO', from: 'env' });
  const again = await readSecrets(kind, {}, lookup, { reconnect: true });
  assert.deepEqual(again.secrets, { A_TWO: 'value of A_TWO' });
  assert.deepEqual(again.missing, { A_ONE: 'A_ONE is not set' });
  assert.deepEqual(again.from, { A_TWO: 'env' });
  assert.deepEqual(await readSecrets(kind, {}, lookup), { error: 'A_ONE is not set' });
  // At a start the name may be missing only when it could not be asked for.
  const unasked = async (name) => (name === 'A_ONE' ? { error: 'A_ONE is not set', unasked: true } : { value: 'value of A_TWO', from: 'env' });
  const noAsk = await readSecrets(kind, {}, unasked);
  assert.deepEqual(noAsk.secrets, { A_TWO: 'value of A_TWO' });
  assert.deepEqual(noAsk.missing, { A_ONE: 'A_ONE is not set' });
  const both = { secrets: () => ({ env: ['A_ONE', 'A_TWO'], files: [], optionalAtReconnect: ['A_TWO'] }) };
  assert.deepEqual(await readSecrets(both, {}, unasked), { error: 'A_ONE is not set' });
  const strict = { secrets: () => ({ env: ['A_ONE'], files: [] }) };
  assert.deepEqual(await readSecrets(strict, {}, lookup, { reconnect: true }), { error: 'A_ONE is not set' });
  assert.deepEqual((await readSecrets({}, {}, null)).missing, {});
  assert.deepEqual((await readSecrets(kind, {}, async (name) => ({ value: `v ${name}`, from: 'env' }), { reconnect: true })).missing, {});
});

test('loginMemory: at a reconnect only an ssh older than 8.4 is a problem, never an earlier login that failed', () => {
  const memory = loginMemory();
  memory.failed(entry());
  assert.match(memory.problem(entry()), /^not tried/);
  assert.equal(memory.problem(entry(), { reconnect: true }), null);
  assert.equal(loginMemory({ tooOld: true }).problem(entry(), { reconnect: true }), 'a saved password needs OpenSSH 8.4 or later on this machine');
  assert.equal(loginMemory({ tooOld: true }).problem({ name: 'x', host: 'h' }, { reconnect: true }), null);
});

test('openTarget: the memory of the ssh logins never skips a kind without passwordWay, whatever its passwordEnv', async () => {
  const memory = loginMemory({ tooOld: true });
  for (const key of ['postgres', 'redis', 'mysql']) {
    const kind = {
      key,
      label: key,
      secrets: () => ({ env: [NAME], files: [] }),
      openingMessage: () => 'db1.example.com',
      open: async () => ({ ok: true, extras: {} }),
    };
    const got = await openTarget(kind, { name: 'db1', passwordEnv: NAME, allow: ['ping'] }, {
      lookup: async () => ({ value: VALUE }),
      ports: new Map(),
      lifecycle() {},
      onOpened() {},
      open: (call) => call(),
      context: { env: {}, signal: new AbortController().signal, say() {}, askpass: { memory } },
    });
    assert.equal(got.skipped, undefined, key);
    assert.deepEqual(got.unusedSecrets, []);
  }
  // The same memory skips an ssh target, whose kind gives the way of its login.
  const ssh = {
    key: 'ssh', label: 'ssh', openingMessage: () => 'h', passwordWay: (t) => t,
  };
  const skipped = await openTarget(ssh, entry(), {
    lookup: async () => ({ value: VALUE }),
    ports: new Map(),
    lifecycle() {},
    onOpened() {},
    open: (call) => call(),
    context: { env: {}, signal: new AbortController().signal, say() {}, askpass: { memory } },
  });
  assert.equal(skipped.skipped, 'a saved password needs OpenSSH 8.4 or later on this machine');
});

test('start: a question that was not answered after the value was given has no way out line and marks no server', async () => {
  const w = await world([entry(), entry({ name: 'web1b' })], { steps: 'password,hostkey' });
  const run = launch(w, { all: true });
  assert.equal(await run.done, 1);
  const text = run.proc.stderr.text;
  assert.match(text, /ssh asked a question, and ksproxy start has no terminal/);
  assert.doesNotMatch(text, /ksproxy secrets set|came from the variable|not tried/);
  assert.equal(masters(w).length, 2);
  assertNoValue(w, run);
});

test('start: a helper that cannot start ends the run with an error; one that arrives after the stop is closed', async () => {
  const w = await world([entry()]);
  const broken = launch(w, { all: true }, { openAskpass: async () => { throw new Error('no helper today'); } });
  assert.equal(await broken.done, 1);
  assert.match(broken.proc.stderr.text, /no helper today/);

  let closed = 0;
  let arrive;
  const late = new Promise((resolve) => { arrive = resolve; });
  const run = launch(w, { all: true }, { openAskpass: () => late });
  await new Promise((resolve) => { setTimeout(resolve, 100); });
  run.proc.emit('SIGINT');
  await new Promise((resolve) => { setTimeout(resolve, 100); });
  arrive({ askpass: { login() { throw new Error('closed'); }, other: null, memory: loginMemory() }, close: async () => { closed += 1; } });
  assert.equal(await run.done, 0);
  assert.equal(closed, 1);
});

test('doctor: a helper that cannot start is a FAIL line of that project, not the end of the run', async () => {
  const w = await world([entry()]);
  const proc = fakeProcess();
  const code = await main(['doctor'], w.env, { process: proc, openAskpass: async () => { throw new Error('no helper today'); } });
  assert.equal(code, 1);
  assert.match(proc.stdout.text, /FAIL +the ssh helper could not start: no helper today/);
  assert.equal(masters(w).length, 0);
});
