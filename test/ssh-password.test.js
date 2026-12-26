import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { InventoryError } from '../src/inventory/checks.js';
import { validateInventory } from '../src/inventory/inventory.js';
import ssh from '../src/kinds/ssh/index.js';
import { askpassServer } from '../src/kinds/ssh/askpass.js';
import { socketDir } from '../src/inventory/paths.js';
import { loginMemory } from '../src/start/start.js';
import { tempDir } from './temp.js';

// The field passwordEnv of an ssh target: its checks, secrets(), what record and the agent text leave out, and the open
// of the kind with and without the helper, against the fake ssh.

const key = (...parts) => ['KSPROXY', ...parts].join('_');
const fakeSsh = fileURLToPath(new URL('./fixtures/fake-ssh.js', import.meta.url));
const NAME = 'WEB1_PASSWORD';
const VALUE = 'correct horse 42';
const base = { name: 'web1', host: 'web1.example.com', allow: ['uptime'] };
const check = (entry) => validateInventory({ targets: { ssh: [entry] } }).ssh[0];
const refused = (entry, pattern) => assert.throws(() => check(entry), (err) => err instanceof InventoryError && pattern.test(err.message));

test('passwordEnv is kept on the target, and an entry without it has no such key', () => {
  assert.equal(check({ ...base, passwordEnv: NAME }).passwordEnv, NAME);
  assert.equal('passwordEnv' in check(base), false);
});

test('passwordEnv follows the rule of the password of a database target', () => {
  for (const value of ['web1_password', 'KSPROXY_PASSWORD', 'PATH', '', 7, null, 'A B']) {
    refused({ ...base, passwordEnv: value }, /ssh "?web1"?.*passwordEnv|passwordEnv/);
  }
});

test('with passwordEnv, StrictHostKeyChecking may only be yes, true or ask, in any letter case, or be left out', () => {
  for (const value of ['yes', 'true', 'ask', 'YES', 'True', 'Ask']) {
    assert.deepEqual(check({ ...base, passwordEnv: NAME, options: [`StrictHostKeyChecking=${value}`] }).options, [`StrictHostKeyChecking=${value}`]);
  }
  assert.deepEqual(check({ ...base, passwordEnv: NAME, options: ['Port=2200'] }).options, ['Port=2200']);
  for (const value of ['no', 'false', 'off', 'accept-new', 'NO', 'Accept-New']) {
    refused({ ...base, passwordEnv: NAME, options: ['Port=2200', `stricthostkeychecking=${value}`] }, /passwordEnv: options may set StrictHostKeyChecking only to yes, true or ask/);
    // Without passwordEnv the setting stays as it was.
    assert.deepEqual(check({ ...base, options: [`StrictHostKeyChecking=${value}`] }).options, [`StrictHostKeyChecking=${value}`]);
  }
});

test('secrets gives the variable, or nothing without the field; with an identityFile a reconnect may go without it', () => {
  assert.deepEqual(ssh.secrets(check({ ...base, passwordEnv: NAME })), { env: [NAME], files: [] });
  assert.deepEqual(ssh.secrets(check(base)), { env: [], files: [] });
  assert.deepEqual(ssh.secrets(check({ ...base, passwordEnv: NAME, identityFile: '/keys/id_web1' })), { env: [NAME], files: [], optionalAtReconnect: [NAME] });
  assert.deepEqual(ssh.secrets(check({ ...base, identityFile: '/keys/id_web1' })), { env: [], files: [] });
});

test('record, the agent section and the opening text never name the variable', () => {
  const target = check({ ...base, passwordEnv: NAME, description: 'web box' });
  const opened = { target, socket: '/tmp/x', pid: 1 };
  const texts = [
    JSON.stringify(ssh.record(opened, { reviewed: false })),
    ssh.agentSection(target),
    ssh.openingMessage(target),
    JSON.stringify(ssh.sessionFiles([opened])),
  ];
  for (const text of texts) assert.equal(text.includes(NAME) || text.includes('passwordEnv'), false, text);
  assert.deepEqual(Object.keys(ssh.record(opened, { reviewed: false })).sort(), ['allow', 'description', 'host', 'kind', 'name', 'socket', 'state']);
});

// The open of the kind against the fake ssh.
async function world(t, { steps = 'password' } = {}) {
  const root = tempDir('ksp-pw-');
  const env = {
    ...process.env,
    KSPROXY_STATE_DIR: root,
    [key('SSH')]: fakeSsh,
    [key('FAKE', 'SSH', 'LOG')]: path.join(root, 'argv.log'),
    [key('FAKE', 'SSH', 'ENV', 'LOG')]: path.join(root, 'env.log'),
    [key('FAKE', 'SSH', 'ASK', 'LOG')]: path.join(root, 'ask.log'),
    [key('FAKE', 'SSH', 'ASK', 'PASSWORD')]: VALUE,
    ...(steps === null ? {} : { [key('FAKE', 'SSH', 'ASK')]: steps }),
  };
  fs.mkdirSync(socketDir(env), { recursive: true, mode: 0o700 });
  const sessionDir = path.join(root, 'session');
  fs.mkdirSync(sessionDir, { mode: 0o700 });
  const server = await askpassServer({ env, sessionDir });
  t.after(() => server.close());
  const memory = loginMemory();
  const master = () => (fs.existsSync(path.join(root, 'argv.log'))
    ? fs.readFileSync(path.join(root, 'argv.log'), 'utf8').trim().split('\n').map((one) => JSON.parse(one)).filter((argv) => argv.includes('-M'))
    : []);
  return {
    root,
    env,
    server,
    memory,
    master,
    ctx: (more = {}) => ({
      env,
      prepared: path.join(socketDir(env), 'ssh-web1'),
      signal: new AbortController().signal,
      secrets: { [NAME]: VALUE },
      askpass: { login: server.login, other: async () => null, memory },
      ...more,
    }),
    asked: () => (fs.existsSync(path.join(root, 'ask.log')) ? fs.readFileSync(path.join(root, 'ask.log'), 'utf8').trim().split('\n').length : 0),
  };
}
const target = () => check({ ...base, passwordEnv: NAME });

test('open: a login that asked for the password and got it opens, and the server is known to work', async (t) => {
  const w = await world(t);
  const r = await ssh.open(target(), w.ctx());
  assert.equal(r.ok, true);
  assert.equal('warn' in r || 'unusedSecrets' in r, false);
  assert.deepEqual(Object.keys(r.extras).sort(), ['pid', 'socket']);
  // It worked, so a later refusal of the same value does not mark the server.
  w.memory.failed(target());
  assert.equal(w.memory.problem(target()), null);
});

test('open: a login that never asked for the password opens with a WARN and says the value was not used', async (t) => {
  const w = await world(t, { steps: null });
  const r = await ssh.open(target(), w.ctx());
  assert.equal(r.ok, true);
  assert.equal(r.warn, `${NAME} was not needed: ssh logged in without it`);
  assert.deepEqual(r.unusedSecrets, [NAME]);
});

test('open: a value that ssh refused fails with the secret named, and marks the server', async (t) => {
  const w = await world(t);
  const r = await ssh.open(target(), w.ctx({ secrets: { [NAME]: 'wrong horse 17' } }));
  assert.deepEqual(r, { ok: false, error: `ssh exited with code 255 after it got ${NAME}; if the server refused it, replace it`, gaveSecret: NAME });
  assert.equal(w.memory.problem(target()), `not tried: an earlier login of web1 failed after it got ${NAME}`);
});

test('open: a question that was not answered fails without a secret named, and does not mark the server', async (t) => {
  const w = await world(t, { steps: 'hostkey,password' });
  const r = await ssh.open(target(), w.ctx());
  assert.deepEqual(r, { ok: false, error: 'the question of ssh was not answered', password: { asked: false, given: false } });
  assert.equal(w.memory.problem(target()), null);
});

test('open: a stop after the value was given ends as stopped, with no secret named and no mark', async (t) => {
  const w = await world(t, { steps: 'password,hang' });
  const stop = new AbortController();
  const opening = ssh.open(target(), w.ctx({ signal: stop.signal }));
  for (let i = 0; i < 500 && w.asked() === 0; i += 1) await new Promise((resolve) => { setTimeout(resolve, 20); });
  stop.abort();
  const r = await opening;
  assert.equal(r.ok, false);
  assert.equal(r.error, 'stopped');
  assert.equal('gaveSecret' in r, false);
  assert.equal(w.memory.problem(target()), null);
});

test('open: a value that is not one line is refused before ssh starts, with no value in the text', async (t) => {
  const w = await world(t);
  const bad = 'x'.repeat(1100);
  const r = await ssh.open(target(), w.ctx({ secrets: { [NAME]: bad } }));
  assert.deepEqual(r, { ok: false, error: `${NAME} cannot be an ssh password: it has a line end or is longer than 1023 bytes` });
  assert.deepEqual(w.master(), []);
});

test('open: without the helper the words and the environment are those of before', async (t) => {
  const w = await world(t, { steps: null });
  const noHelper = await ssh.open(target(), w.ctx({ askpass: undefined }));
  assert.equal(noHelper.ok, true);
  const [first] = w.master();
  assert.equal(first.includes('BatchMode=no') || first.includes('BatchMode=yes'), false);
  assert.equal(w.asked(), 0);
});

// The environment that the fake ssh logged for each -M, in order.
const masterEnvs = (w) => fs.readFileSync(path.join(w.root, 'env.log'), 'utf8').trim().split('\n').map((one) => JSON.parse(one))
  .filter((one) => one.argv.includes('-M')).map((one) => one.env);

test('open at a reconnect: an entry without the field opens as before, with BatchMode=yes and no question', async (t) => {
  const w = await world(t, { steps: null });
  const r = await ssh.open(check(base), w.ctx({ reconnect: true }));
  assert.equal(r.ok, true);
  const [words] = w.master();
  assert.ok(words.includes('BatchMode=yes'));
  assert.equal(words.includes('BatchMode=no') || words.includes('NumberOfPasswordPrompts=1'), false);
  const [env] = masterEnvs(w);
  assert.equal(env.SSH_ASKPASS, '/usr/bin/false');
  assert.equal('KSPROXY_ASK_TOKEN' in env, false);
});

test('open at a reconnect: the saved value logs in through the helper, without BatchMode=yes', async (t) => {
  const w = await world(t);
  let others = 0;
  const r = await ssh.open(target(), w.ctx({
    reconnect: true,
    askpass: {
      login: w.server.login,
      other: async () => {
        others += 1;
        return 'yes';
      },
      memory: w.memory,
    },
  }));
  assert.equal(r.ok, true);
  assert.equal('warn' in r, false);
  const [words] = w.master();
  assert.match(words.join(' '), /-o BatchMode=no -o NumberOfPasswordPrompts=1 -o ControlPath=/);
  assert.equal(words.includes('BatchMode=yes'), false);
  const [env] = masterEnvs(w);
  assert.match(env.SSH_ASKPASS, /ssh-askpass$/);
  assert.equal(env.SSH_ASKPASS_REQUIRE, 'force');
  assert.equal(w.asked(), 1);
  assert.equal(others, 0);
});

test('open at a reconnect: every other question ends the login, the terminal is never asked', async (t) => {
  for (const steps of ['hostkey,password', 'password,code', 'jump,password']) {
    const w = await world(t, { steps });
    let others = 0;
    const r = await ssh.open(target(), w.ctx({
      reconnect: true,
      askpass: {
        login: w.server.login,
        other: async () => {
          others += 1;
          return 'yes';
        },
        memory: w.memory,
      },
    }));
    assert.equal(r.ok, false, steps);
    assert.equal(r.error, 'ssh asked a question that a reconnect cannot answer', steps);
    assert.equal('gaveSecret' in r, false, steps);
    assert.equal(others, 0, steps);
  }
});

test('open at a reconnect: a value the server refused fails with the text after it got NAME and the secret named', async (t) => {
  const w = await world(t);
  const r = await ssh.open(target(), w.ctx({ reconnect: true, secrets: { [NAME]: 'wrong horse 17' } }));
  assert.deepEqual(r, { ok: false, error: `ssh exited with code 255 after it got ${NAME}; if the server refused it, replace it`, gaveSecret: NAME });
  assert.equal(w.asked(), 1);
});

test('open at a reconnect: a stop during the login ends as stopped and leaves no ssh behind', async (t) => {
  const w = await world(t, { steps: 'password,hang' });
  const stop = new AbortController();
  const opening = ssh.open(target(), w.ctx({ reconnect: true, signal: stop.signal }));
  for (let i = 0; i < 500 && w.asked() === 0; i += 1) await new Promise((resolve) => { setTimeout(resolve, 20); });
  const { pid } = JSON.parse(fs.readFileSync(path.join(w.root, 'ask.log'), 'utf8').trim().split('\n')[0]);
  stop.abort();
  const r = await opening;
  assert.equal(r.ok, false);
  assert.equal(r.error, 'stopped');
  assert.equal('gaveSecret' in r, false);
  let gone = false;
  for (let i = 0; i < 100 && !gone; i += 1) {
    try {
      process.kill(pid, 0);
      await new Promise((resolve) => { setTimeout(resolve, 20); });
    } catch {
      gone = true;
    }
  }
  assert.equal(gone, true);
});

test('open at a reconnect: with an identityFile and no value, the key alone is tried as before, with BatchMode=yes', async (t) => {
  const w = await world(t, { steps: null });
  const keyFile = path.join(w.root, 'id_web1');
  fs.writeFileSync(keyFile, 'not a key\n');
  const withKey = check({ ...base, passwordEnv: NAME, identityFile: keyFile });
  const missing = { [NAME]: `${NAME} is not set` };
  const r = await ssh.open(withKey, w.ctx({ reconnect: true, secrets: {}, missingSecrets: missing }));
  assert.equal(r.ok, true);
  assert.equal('warn' in r, false);
  const [words] = w.master();
  assert.ok(words.includes('BatchMode=yes'));
  assert.equal(words.includes('BatchMode=no'), false);
  const [env] = masterEnvs(w);
  assert.equal(env.SSH_ASKPASS, '/usr/bin/false');
  assert.equal('KSPROXY_ASK_TOKEN' in env, false);

  // A key that is no longer enough: ssh cannot ask for the password, and the text says why it was not given.
  const v = await world(t, { steps: 'password' });
  const failed = await ssh.open(withKey, v.ctx({ reconnect: true, secrets: {}, missingSecrets: missing }));
  assert.deepEqual(failed, { ok: false, error: `ssh exited with code 255; the key alone was tried: ${NAME} is not set` });
  assert.equal(v.asked(), 0);
});

test('open at a start that could not ask: with an identityFile and no value, the key alone is tried with BatchMode=yes, no helper and no value', async (t) => {
  const w = await world(t, { steps: null });
  const keyFile = path.join(w.root, 'id_web1');
  fs.writeFileSync(keyFile, 'not a key\n');
  const withKey = check({ ...base, passwordEnv: NAME, identityFile: keyFile });
  const missing = { [NAME]: `${NAME} is not set` };
  const r = await ssh.open(withKey, w.ctx({ secrets: {}, missingSecrets: missing }));
  assert.equal(r.ok, true);
  assert.equal('warn' in r, false);
  assert.equal('unusedSecrets' in r, false);
  const [words] = w.master();
  assert.ok(words.includes('BatchMode=yes'));
  assert.equal(words.includes('BatchMode=no') || words.includes('NumberOfPasswordPrompts=1'), false);
  const [env] = masterEnvs(w);
  assert.equal(env.SSH_ASKPASS, '/usr/bin/false');
  assert.equal('KSPROXY_ASK_TOKEN' in env, false);
  const v = await world(t, { steps: 'password' });
  const failed = await ssh.open(withKey, v.ctx({ secrets: {}, missingSecrets: missing }));
  assert.deepEqual(failed, { ok: false, error: `ssh exited with code 255; the key alone was tried: ${NAME} is not set` });
  assert.equal(v.asked(), 0);
});

test('open at a reconnect: with an identityFile and the value, the helper is used and the key comes first', async (t) => {
  const w = await world(t);
  const keyFile = path.join(w.root, 'id_web1');
  fs.writeFileSync(keyFile, 'not a key\n');
  const r = await ssh.open(check({ ...base, passwordEnv: NAME, identityFile: keyFile }), w.ctx({ reconnect: true }));
  assert.equal(r.ok, true);
  const [words] = w.master();
  assert.ok(words.includes('BatchMode=no'));
  assert.equal(words.some((word) => word.startsWith('PreferredAuthentications')), false);
  assert.equal(w.asked(), 1);
});

test('open: a closed helper is a failed open with its own text', async (t) => {
  const w = await world(t);
  await w.server.close();
  const r = await ssh.open(target(), w.ctx());
  assert.deepEqual(r, { ok: false, error: 'the ssh helper is closed' });
});

test('open: a question that was not answered after the value was given names no secret and marks no server', async (t) => {
  const w = await world(t, { steps: 'password,hostkey' });
  const r = await ssh.open(target(), w.ctx());
  assert.equal(r.ok, false);
  assert.equal(r.error, 'the question of ssh was not answered');
  assert.equal('gaveSecret' in r, false);
  assert.equal(w.memory.problem(target()), null);
});

test('open: the second password question ends the login as refused, names the secret and marks the server', async (t) => {
  const w = await world(t, { steps: 'password,kbdint' });
  const r = await ssh.open(target(), w.ctx({ secrets: { [NAME]: 'wrong horse 17' } }));
  assert.deepEqual(r, { ok: false, error: `the server refused ${NAME}`, gaveSecret: NAME });
  assert.match(w.memory.problem(target()), /^not tried: an earlier login of web1 failed/);
});
