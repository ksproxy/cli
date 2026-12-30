// Why a secret could not be had, word for word, on every path of every source: test/golden/secret-reasons.json holds
// [case, text] pairs. Every value that a source gives here holds MARK, and no text may hold it.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { secretSources } from '../src/secrets/secret-sources.js';
import { SECRET_COMMAND_MS, runSecretCommand } from '../src/secrets/secret-command.js';
import { KUBECTL_VIEW_MS, checkKubeconfig, fetchPrivate, secretFiles } from '../src/secrets/secret-file.js';
import {
  VaultError, itemFile, readFileOfStore, readItem, seal, unseal, writeItem,
} from '../src/secrets/vault.js';
import { keyAloneText, notNeeded, wayOutOf } from '../src/kinds/ssh/password-login.js';
import { askpassServer, sshPasswordProblem } from '../src/kinds/ssh/askpass.js';
import { socketDir } from '../src/inventory/paths.js';
import { notSetName } from '../src/secrets/secret-sources.js';
import { secretVarOf } from '../src/start/screen/index.js';
import { hideRoute } from '../src/ports/portforward.js';
import { sayText } from '../src/texts/say.js';
import { tempDir } from './temp.js';

const GOLDEN = path.join(path.dirname(fileURLToPath(import.meta.url)), 'golden', 'secret-reasons.json');
const MARK = 'VALUE-7f3a9c';
const BIG = MARK.repeat(6000);
const NUL = `${MARK}\u0000`;

const result = (extra) => ({
  spawnError: null, timedOut: false, truncated: false, signal: null, exitCode: 0, cutOff: false,
  stdoutBuffer: Buffer.from(MARK), stdout: MARK, stderr: MARK, ...extra,
});

// Each way a command of a secret fails.
const COMMANDS = {
  'no start': { spawnError: new Error(MARK) },
  timeout: { timedOut: true },
  'past the limit': { truncated: true, signal: 'SIGKILL' },
  signal: { signal: 'SIGTERM', exitCode: null },
  'exit code': { exitCode: 3 },
  'output not closed': { cutOff: true },
  NUL: { stdoutBuffer: Buffer.from(NUL) },
  'not UTF-8': { stdoutBuffer: Buffer.from([0xff, 0xfe]) },
  nothing: { stdoutBuffer: Buffer.from('\n') },
};

async function sourceCases(say) {
  for (const [name, extra] of Object.entries(COMMANDS)) {
    const got = await runSecretCommand('P', ['get'], { env: {}, runner: async () => result(extra) });
    say(`command: ${name}`, got.error);
  }

  const dir = tempDir('ks-reasons-');
  const file = (name, content, mode = 0o600) => {
    const at = path.join(dir, name);
    fs.writeFileSync(at, content, { mode });
    return at;
  };
  fs.mkdirSync(path.join(dir, 'folder'));
  const files = {
    'not there': path.join(dir, 'none'),
    'a folder': path.join(dir, 'folder'),
    'no permission': file('closed', MARK, 0o000),
    'too large': file('big', BIG),
    empty: file('empty', '\n'),
    NUL: file('nul', NUL),
  };
  const remembered = {
    NUL, 'only a line end': '\n', 'too large': BIG, 'not a text': 7, 'an empty text': '',
  };
  const terminal = (answer) => ({ canAsk: answer !== undefined, exclusive: async (fn) => fn(), ask: async () => ({ value: answer }) });
  const sources = (over = {}) => secretSources({
    held: new Map([['NUL_VAR', NUL], ['BAD_VAR', `${MARK}\uFFFD`], ['BIG_VAR', BIG], ['LINE_VAR', '\n']]),
    commands: {}, commandEnv: {}, vault: { read: async () => ({ missing: true }), write: async () => ({ ok: true }) },
    terminal: terminal(), ask: false, say: () => {}, ...over,
  });
  const read = async (name, source, over, whole) => say(name, (await sources(over).read(source, 'web1', whole)).error);

  for (const [name, at] of Object.entries(files)) await read(`file: ${name}`, { from: 'file', key: at });
  for (const key of ['NO_VAR', 'NUL_VAR', 'BAD_VAR', 'BIG_VAR', 'LINE_VAR']) await read(`env: ${key}`, { from: 'env', key });
  for (const [name, value] of Object.entries(remembered)) {
    const vault = { read: async () => ({ value }) };
    await read(`store: ${name}`, { from: 'secret', key: 'P' }, { vault });
    await read(`store, whole file: ${name}`, { from: 'secret', key: 'P' }, { vault }, true);
    say(`old field, store: ${name}`, (await sources({ vault }).lookup('P', 'web1')).error);
  }
  await read('store: not set', { from: 'secret', key: 'P' });
  await read('store: whole file not set', { from: 'secret', key: 'P' }, {}, true);
  await read('store: cannot be read', { from: 'secret', key: 'P' }, { vault: { read: async () => ({ error: 'the store is locked' }) } });
  say('old field: not set', (await sources().lookup('P', 'web1')).error);
  const failing = { P: { command: ['get'] } };
  say('old field, command: exit code', (await sources({ commands: failing, runner: async () => result({ exitCode: 1 }) }).lookup('P', 'web1')).error);
  const stopped = AbortSignal.abort();
  say('old field, command: stopped', (await sources({ commands: failing, signal: stopped }).lookup('P', 'web1')).error);
  await read('bash: stopped', { from: 'bash', args: `echo ${MARK}` }, { signal: stopped });

  for (const written of [{ ok: true }, { error: 'the store cannot be written' }]) {
    const asked = [];
    const typed = sources({
      terminal: { ...terminal(MARK), ask: async (prompt) => { asked.push(prompt); return { value: MARK }; } },
      ask: true,
      vault: { read: async () => ({ missing: true }), write: async () => written },
      say: (line) => say(`typed: ${written.ok ? 'kept' : 'not kept'}`, line),
    });
    await typed.read({ from: 'secret', key: 'P' }, 'web1');
    await typed.remember([{ from: 'secret', key: 'P' }]);
    say('typed: the question', asked[0]);
    const old = sources({
      terminal: terminal(MARK), ask: true, vault: { read: async () => ({ missing: true }), write: async () => written },
      say: (line) => say(`typed, old field: ${written.ok ? 'kept' : 'not kept'}`, line),
    });
    await old.lookup('P', 'web1');
    await old.remember(['P']);
  }
}

// A kubeconfig that is good but for what change does to it.
const config = (change) => {
  const made = {
    'current-context': 'c',
    contexts: [{ name: 'c', context: { cluster: 'k', user: 'u' } }],
    clusters: [{ name: 'k', cluster: { server: 'https://192.0.2.1' } }],
    users: [{ name: 'u', user: { token: MARK } }],
  };
  change(made);
  return made;
};

const KUBE = {
  'authority path': config((c) => { c.clusters[0].cluster['certificate-authority'] = MARK; }),
  'client certificate path': config((c) => { c.users[0].user['client-certificate'] = MARK; }),
  'client key path': config((c) => { c.users[0].user['client-key'] = MARK; }),
  'token file path': config((c) => { c.users[0].user.tokenFile = MARK; }),
  'provider authority path': config((c) => { c.users[0].user['auth-provider'] = { config: { 'idp-certificate-authority': MARK } }; }),
  'exec command path': config((c) => { c.users[0].user.exec = { command: `./${MARK}` }; }),
  'no current context': config((c) => { delete c['current-context']; }),
  'context not named': config((c) => { c['current-context'] = MARK; }),
  'no cluster': config((c) => { c.clusters = []; }),
  'no server': config((c) => { delete c.clusters[0].cluster.server; }),
  'no user': config((c) => { c.users = []; }),
};

async function fileCases(say) {
  const check = async (name, extra, signal) => say(`kubeconfig: ${name}`, await checkKubeconfig({
    file: 'k', name: 'LAB', env: {}, signal, runner: async () => result(extra),
  }));
  await check('stopped', {}, AbortSignal.abort());
  await check('no start', { spawnError: new Error(MARK) });
  await check('timeout', { timedOut: true });
  await check('exit code', { exitCode: 1 });
  await check('not JSON', { stdout: MARK });
  for (const [name, made] of Object.entries(KUBE)) await check(name, { stdout: JSON.stringify(made) });

  const made = (dir) => secretFiles(dir, { env: {} });
  const one = { target: 'lab', key: 'identityFile', name: 'KEY', value: MARK };
  say('private: empty', made(tempDir('ks-p-')).write({ ...one, value: '' }).error);
  const closed = made(tempDir('ks-p-'));
  closed.close();
  say('private: closed', closed.write(one).error);
  say('private: a folder with %', made(path.join(tempDir('ks-p-'), '%h')).write(one).error);
  const notOwn = tempDir('ks-p-');
  fs.writeFileSync(path.join(notOwn, 'private'), '');
  say('private: not a folder', made(notOwn).write(one).error);
  say('private: a name too long', made(path.join(tempDir('ks-p-'), 'x'.repeat(300))).write(one).error);
  const shut = tempDir('ks-p-');
  const files = made(shut);
  fs.mkdirSync(path.join(shut, 'private', 'lab.identityFile'), { recursive: true, mode: 0o700 });
  say('private: a folder in its place', files.write(one).error);
  const late = made(tempDir('ks-p-'));
  const overtaken = await late.writeKubeconfig({
    target: 'lab', name: 'LAB', value: MARK, env: {},
    runner: async () => { late.remove('lab', 'kubeconfig'); return result({ stdout: JSON.stringify(config(() => {})) }); },
  });
  say('private: removed meanwhile', overtaken.error);
  say('private: not looked up', (await fetchPrivate(undefined, { target: 'lab', key: 'kubeconfig', value: 'secret LAB' })).error);
}

function storeCases(say) {
  const thrown = (name, work) => {
    try {
      work();
    } catch (err) {
      assert.ok(err instanceof VaultError, name);
      say(`vault: ${name}`, err.message);
      return;
    }
    assert.fail(name);
  };
  const key = Buffer.alloc(32, 1);
  const dir = tempDir('ks-v-');
  thrown('a short key', () => seal(Buffer.alloc(3), 'item', Buffer.from(MARK)));
  thrown('an unknown kind of file', () => seal(key, MARK, Buffer.from(MARK)));
  thrown('an unknown type', () => itemFile(key, MARK, 'P'));
  thrown('not sealed', () => unseal(key, MARK));
  thrown('another key', () => unseal(Buffer.alloc(32, 2), seal(key, 'item', Buffer.from(MARK))));
  const at = path.join(dir, itemFile(key, 'secret', 'P'));
  fs.writeFileSync(at, MARK);
  thrown('not JSON', () => readItem(dir, key, 'secret', 'P'));
  fs.writeFileSync(at, JSON.stringify(seal(key, 'item', Buffer.from(MARK))));
  thrown('not an entry', () => readItem(dir, key, 'secret', 'P'));
  fs.writeFileSync(at, Buffer.alloc((1 << 20) + 1));
  thrown('too large', () => readItem(dir, key, 'secret', 'P'));
  fs.chmodSync(at, 0o000);
  thrown('cannot be read', () => readFileOfStore(at));
  thrown('not a regular file', () => readFileOfStore(dir));
  const taken = tempDir('ks-v-');
  const inner = path.join(taken, 'vault');
  fs.mkdirSync(path.join(inner, itemFile(key, 'secret', 'P')), { recursive: true });
  thrown('a folder in its place', () => writeItem(inner, key, { type: 'secret', name: 'P', value: MARK }, new Date(0)));
}

async function loginCases(say) {
  for (const from of ['file', 'bash', 'env', 'command', 'store', 'typed']) say(`way out: ${from}`, wayOutOf('secret P', from));
  say('key alone', keyAloneText('ssh: refused', 'P is not set'));
  say('not needed', notNeeded('P'));
  say('ssh password: two lines', sshPasswordProblem('P', `${MARK}\n${MARK}`));
  say('ssh password: too long', sshPasswordProblem('P', BIG));
  const root = tempDir('ks-a-');
  const env = { ...process.env, KSPROXY_STATE_DIR: root };
  fs.mkdirSync(socketDir(env), { recursive: true, mode: 0o700 });
  const server = await askpassServer({ env, sessionDir: root });
  for (const value of ['', `${MARK}\n${MARK}`]) {
    try {
      server.login({ target: 'web1', password: { name: 'P', value }, other: null });
    } catch (err) {
      say(`ssh login: ${value === '' ? 'no value' : 'two lines'}`, err.message);
    }
  }
  await server.close();
}

async function allCases() {
  const said = [];
  const say = (name, text) => said.push([name, text ?? null]);
  await sourceCases(say);
  await fileCases(say);
  storeCases(say);
  await loginCases(say);
  return said;
}

test('each reason of a secret is said with its own words, and no text holds a value', async () => {
  const said = await allCases();
  if (process.env.REASONS_OUT) fs.writeFileSync(process.env.REASONS_OUT, `[\n${said.map((one) => JSON.stringify(one)).join(',\n')}\n]\n`);
  for (const [name, text] of said) assert.ok(!String(text).includes(MARK), `${name}: ${text}`);
  assert.deepEqual(said, JSON.parse(fs.readFileSync(GOLDEN, 'utf8')));
});

// notSetName reads these entries, in the log too: the web page, the question of the screen and the hidden route of a
// port forward. Each is tied to its reader, on the key of the text and on its words.
const NOT_SET = [
  ['whyNotSet', { name: 'PW' }, 'PW is not set', { env: false, file: false }],
  ['whyVariableNotSet', { name: 'PW' }, 'env PW is not set', { env: true, file: false }],
  ['whyStoreNotSet', { name: 'PW', command: sayText('whySetCommand', { name: 'PW' }) }, 'secrets PW is not set; run ksproxy secrets set PW', { env: false, file: false }],
  ['whyStoreNotSet', { name: 'PW', command: sayText('whySetFileCommand', { name: 'PW' }) }, 'secrets PW is not set; run ksproxy secrets set PW --from-file PATH', { env: false, file: true }],
  ['loginKeyAlone', { error: 'ssh: refused', missing: 'PW is not set' }, 'ssh: refused; the key alone was tried: PW is not set', { env: false, file: false }],
];

test('each text of a secret that is not set is read by notSetName, the screen and the hiding of routes', () => {
  for (const [key, values, words, kind] of NOT_SET) {
    const text = sayText(key, values);
    assert.equal(text, words, key);
    assert.deepEqual(notSetName(text), { name: 'PW', ...kind }, key);
    assert.equal(secretVarOf({ status: 'SKIPPED', reason: text }), kind.env || kind.file ? null : 'PW', key);
    assert.equal(hideRoute(`ssh tunnel: ${text}`), `ssh tunnel: ${text}`, key);
  }
});

// The seconds of a time limit are those of the timer: the limit that run was given.
test('a command and kubectl that time out name the limit that their timer had', async () => {
  for (const [timeoutMs, words] of [[1000, '1 second'], [7000, '7 seconds'], [undefined, null]]) {
    const given = [];
    const runner = async (_program, _args, options) => { given.push(options.timeoutMs); return result({ timedOut: true }); };
    const command = await runSecretCommand('P', ['get'], { env: {}, runner, timeoutMs });
    const kubectl = await checkKubeconfig({ file: 'k', name: 'LAB', env: {}, runner, timeoutMs });
    assert.equal(command.error, `P: the command timed out after ${words ?? `${given[0] / 1000} seconds`}`);
    assert.equal(kubectl, `LAB: kubectl timed out after ${words ?? `${given[1] / 1000} seconds`}, so the kubeconfig was not checked`);
    assert.deepEqual(given, timeoutMs === undefined ? [SECRET_COMMAND_MS, KUBECTL_VIEW_MS] : [timeoutMs, timeoutMs]);
  }
});
