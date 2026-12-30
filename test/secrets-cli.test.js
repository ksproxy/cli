import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { EventEmitter } from 'node:events';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { main } from '../src/cli/cli.js';
import { makeTerminal } from '../src/cli/terminal.js';
import { vaultAccess } from '../src/secrets/vault-access.js';
import { tempDir } from './temp.js';
import { fakeProcess } from './start-helpers.js';
import { HINT_MIN, hintOf, secretsCommand } from '../src/secrets/secrets-cli.js';
import { loopbackFetch, startAuthStandIn } from './fixtures/mcp-server.js';

const STATE_KEY = ['KSPROXY', 'STATE', 'DIR'].join('_');
const CONFIG_KEY = ['KSPROXY', 'CONFIG', 'DIR'].join('_');
const SECURITY_KEY = ['KSPROXY', 'SECURITY'].join('_');
const SECRET_TOOL_KEY = ['KSPROXY', 'SECRET', 'TOOL'].join('_');
const fakeSecurity = fileURLToPath(new URL('./fixtures/fake-security.js', import.meta.url));
const fakeSecretTool = fileURLToPath(new URL('./fixtures/fake-secret-tool.js', import.meta.url));
const FAST = { N: 1024, r: 8, p: 1 };
const NOW = new Date('2026-12-04T10:00:00Z');
// The day of NOW in the local time of this machine, as ksproxy secrets prints it: 2026-12-04 in most zones.
const two = (n) => String(n).padStart(2, '0');
const DAY = `${NOW.getFullYear()}-${two(NOW.getMonth() + 1)}-${two(NOW.getDate())}`;
const CF = 'CLOUDFLARE_API_TOKEN';
const JIRA = 'JIRA_TOKEN';
const PROMPT = (name) => `${name} (hidden, Enter to skip): `;

function setup(more = {}) {
  const dir = tempDir('ksp-vault-');
  return {
    PATH: process.env.PATH,
    [STATE_KEY]: path.join(dir, 'state'),
    // A folder of the test for the inventory files, which ksproxy secrets reads for the names of the credentials.
    [CONFIG_KEY]: path.join(dir, 'config'),
    [SECURITY_KEY]: fakeSecurity,
    [SECRET_TOOL_KEY]: fakeSecretTool,
    FAKE_KEYCHAIN_FILE: path.join(dir, 'items.json'),
    FAKE_KEYCHAIN_LOG: path.join(dir, 'log'),
    ...more,
  };
}
const logOf = (env) => (fs.existsSync(env.FAKE_KEYCHAIN_LOG) ? fs.readFileSync(env.FAKE_KEYCHAIN_LOG, 'utf8') : '');
const vaultFolder = (env) => path.join(env[STATE_KEY], 'vault');
const filesOf = (env) => (fs.existsSync(vaultFolder(env)) ? fs.readdirSync(vaultFolder(env)).sort() : []);

function fakeTerminal(answers = [], canAsk = true) {
  const t = {
    canAsk,
    asked: [],
    notes: [],
    exclusive: (fn) => fn(),
    async ask(prompt) {
      t.asked.push(prompt);
      if (answers.length === 0) throw new Error(`no answer left for ${prompt}`);
      const answer = answers.shift();
      return answer === null ? { cancelled: true } : { value: answer };
    },
    note(text) { t.notes.push(text); },
  };
  return t;
}

// A vault with the passphrase pw, on linux without a session bus.
const makeVault = (env, terminal) => vaultAccess({
  env, terminal, platform: 'linux', now: () => NOW, scrypt: FAST,
});

// A store holding the given secrets, made with the passphrase pw.
async function storeWith(names) {
  const env = setup();
  const vault = makeVault(env, fakeTerminal(['pw', 'pw']));
  for (const name of names) assert.deepEqual(await vault.write('secret', name, `value-of-${name}`), { ok: true });
  return env;
}

// tty says whether stdout is a terminal, as main sees it: the list shows its hints only then.
async function cli(args, env, host = {}, tty = true) {
  const proc = fakeProcess();
  proc.stdout.isTTY = tty;
  const code = await main(['secrets', ...args], env, { process: proc, ...host });
  return { code, stdout: proc.stdout.text, stderr: proc.stderr.text };
}

test('secrets with no store says so and calls no keychain', async () => {
  const env = setup({ DBUS_SESSION_BUS_ADDRESS: 'unix:path=/run/user/1000/bus' });
  const r = await cli([], env);
  assert.deepEqual(r, { code: 0, stdout: 'nothing is remembered\n', stderr: '' });
  assert.equal(logOf(env), '');
  assert.deepEqual(filesOf(env), []);
});

test('secrets lists the names sorted, with a hint and the date, and never a whole value', async () => {
  const env = await storeWith([JIRA, CF]);
  const vault = makeVault(env, fakeTerminal(['pw']));
  const r = await cli([], env, { vault, terminal: fakeTerminal() });
  assert.equal(r.code, 0);
  assert.equal(r.stdout, `secret ${CF}, va***N, remembered ${DAY}\nsecret ${JIRA}, va***N, remembered ${DAY}\n`);
  assert.equal(r.stderr, '');
  assert.ok(!r.stdout.includes('value-of'));
});

test('secrets shows a damaged entry on stderr after the list and ends with 1', async () => {
  const env = await storeWith([CF]);
  fs.writeFileSync(path.join(vaultFolder(env), `${'a'.repeat(64)}.json`), 'not a sealed file');
  const vault = makeVault(env, fakeTerminal(['pw']));
  const r = await cli([], env, { vault });
  assert.equal(r.code, 1);
  assert.equal(r.stdout, `secret ${CF}, va***N, remembered ${DAY}\n`);
  assert.match(r.stderr, /^a damaged file of the store: "vault\/[0-9a-f]{64}\.json"\n$/);
});

test('secrets with only a damaged entry lists nothing but the damage', async () => {
  const env = await storeWith([CF]);
  const vault = makeVault(env, fakeTerminal(['pw']));
  await vault.remove('secret', CF);
  fs.writeFileSync(path.join(vaultFolder(env), `${'b'.repeat(64)}.json`), 'x');
  const r = await cli([], env, { vault });
  assert.equal(r.code, 1);
  assert.equal(r.stdout, 'nothing is remembered\n');
  assert.equal(r.stderr, `a damaged file of the store: "vault/${'b'.repeat(64)}.json"\n`);
});

test('secrets set remembers a typed value, hidden, and makes the store', async () => {
  const env = setup();
  const terminal = fakeTerminal(['new-value']);
  const vault = makeVault(env, fakeTerminal(['pw', 'pw']));
  const r = await cli(['set', CF], env, { terminal, vault });
  assert.deepEqual(terminal.asked, [PROMPT(CF)]);
  assert.deepEqual(r, { code: 0, stdout: '', stderr: `remembered ${CF}, ***\n` });
  assert.deepEqual(await makeVault(env, fakeTerminal(['pw'])).read('secret', CF).then((x) => x.value), 'new-value');
  const all = Object.values(r).join('') + fs.readdirSync(vaultFolder(env)).join('');
  assert.ok(!all.includes('new-value'));
});

test('secrets set replaces an older value, for a name no inventory names', async () => {
  const env = await storeWith([CF]);
  const terminal = fakeTerminal(['newer']);
  const vault = makeVault(env, fakeTerminal(['pw']));
  const r = await cli(['set', CF], env, { terminal, vault });
  assert.equal(r.code, 0);
  assert.equal((await vault.read('secret', CF)).value, 'newer');
  const other = await cli(['set', 'SHOP_API_KEY'], env, { terminal: fakeTerminal(['k']), vault });
  assert.equal(other.stderr, 'remembered SHOP_API_KEY, ***\n');
});

test('secrets set with an empty answer changes nothing and makes no store', async () => {
  const env = setup();
  const r = await cli(['set', CF], env, { terminal: fakeTerminal(['']), vault: makeVault(env, fakeTerminal()) });
  assert.deepEqual(r, { code: 0, stdout: '', stderr: 'nothing changed\n' });
  assert.deepEqual(filesOf(env), []);
});

test('secrets set with Ctrl-C ends with 1 and changes nothing', async () => {
  const env = await storeWith([CF]);
  const vault = makeVault(env, fakeTerminal(['pw']));
  const r = await cli(['set', CF], env, { terminal: fakeTerminal([null]), vault });
  assert.deepEqual(r, { code: 1, stdout: '', stderr: '' });
  assert.equal((await vault.read('secret', CF)).value, `value-of-${CF}`);
});

test('secrets set without a terminal ends with 1 and makes no store', async () => {
  const env = setup();
  const terminal = fakeTerminal([], false);
  const r = await cli(['set', CF], env, { terminal, vault: makeVault(env, terminal) });
  assert.deepEqual(r, { code: 1, stdout: '', stderr: 'ksproxy secrets set needs a terminal\n' });
  assert.deepEqual(terminal.asked, []);
  assert.deepEqual(filesOf(env), []);
});

test('secrets set takes its terminal from the process when none is given', async () => {
  const env = setup();
  const r = await cli(['set', CF], env);
  assert.equal(r.code, 1);
  assert.match(r.stderr, /^ksproxy secrets set needs a terminal/);
});

test('secrets set refuses a malformed name with the rule text and the usage', async () => {
  for (const bad of ['lower', ['KSPROXY', 'X'].join('_'), 'PATH']) {
    const env = setup();
    const terminal = fakeTerminal([]);
    const r = await cli(['set', bad], env, { terminal });
    assert.equal(r.code, 2);
    assert.ok(r.stderr.startsWith('NAME: '), r.stderr);
    assert.ok(!r.stderr.slice(0, r.stderr.indexOf('\n')).includes(bad) || bad === 'PATH');
    assert.match(r.stderr, /\nUsage: ksproxy <command>\n/);
    assert.deepEqual(terminal.asked, []);
  }
  const r = await cli(['set', 'lower'], setup());
  assert.match(r.stderr, /^NAME: must be the name of an environment variable/);
});

test('secrets set shows the error text of a store that cannot take the value', async () => {
  const env = setup();
  const vault = { exists: () => false, write: async () => ({ error: 'the file is not a regular file' }) };
  const r = await cli(['set', CF], env, { terminal: fakeTerminal(['v']), vault });
  assert.deepEqual(r, { code: 1, stdout: '', stderr: 'the file is not a regular file\n' });
});

test('secrets forget removes the value, and says so when it is not there', async () => {
  const env = await storeWith([CF, JIRA]);
  const vault = makeVault(env, fakeTerminal(['pw']));
  const before = filesOf(env).length;
  const r = await cli(['forget', CF], env, { vault });
  assert.deepEqual(r, { code: 0, stdout: `forgot ${CF}\n`, stderr: '' });
  assert.equal(filesOf(env).length, before - 1);
  const again = await cli(['forget', CF], env, { vault });
  assert.deepEqual(again, { code: 1, stdout: '', stderr: `${CF} is not remembered\n` });
});

test('secrets forget with no store says so and makes none', async () => {
  const env = setup();
  const r = await cli(['forget', CF], env);
  assert.deepEqual(r, { code: 1, stdout: '', stderr: `${CF} is not remembered\n` });
  assert.deepEqual(filesOf(env), []);
});

test('secrets forget shows the error text of a store that cannot be opened', async () => {
  const env = await storeWith([CF]);
  const vault = { remove: async () => ({ error: 'the store is locked' }) };
  const r = await cli(['forget', CF], env, { vault });
  assert.deepEqual(r, { code: 1, stdout: '', stderr: 'the store is locked\n' });
});

test('a store that cannot be opened ends every form with its text and exit 1', async () => {
  const env = await storeWith([CF]);
  // Three wrong passphrases.
  for (const args of [[], ['set', CF], ['forget', CF]]) {
    const vault = makeVault(env, fakeTerminal(['x', 'y', 'z']));
    const r = await cli(args, env, { vault, terminal: fakeTerminal(['v']) });
    assert.equal(r.code, 1, args.join(' '));
    assert.equal(r.stdout, '');
    assert.match(r.stderr, /the store is locked\n$/);
  }
  // No terminal for the passphrase.
  const noTerminal = makeVault(env, fakeTerminal([], false));
  const r2 = await cli([], env, { vault: noTerminal });
  assert.deepEqual(r2, { code: 1, stdout: '', stderr: 'the store is locked: no terminal to ask for the passphrase\n' });
  // The keychain of a keychain store cannot be reached.
  const kenv = setup({ DBUS_SESSION_BUS_ADDRESS: 'unix:path=/run/user/1000/bus' });
  assert.deepEqual(await makeVault(kenv, fakeTerminal()).write('secret', CF, 'v'), { ok: true });
  const lost = vaultAccess({
    env: { ...kenv, DBUS_SESSION_BUS_ADDRESS: '' }, terminal: fakeTerminal(), platform: 'linux', scrypt: FAST,
  });
  const r3 = await cli([], kenv, { vault: lost });
  assert.deepEqual(r3, { code: 1, stdout: '', stderr: 'the store is locked: the keychain cannot be reached here\n' });
});

test('every other form is a usage error of the store without a project', async () => {
  const forms = [['--project', 'shop'], ['set'], ['set', 'A', 'B', 'C'], ['forget'], ['other'], ['forget', 'A', 'B'], ['--project', 'shop', 'set', CF]];
  for (const args of forms) {
    const r = await cli(args, setup());
    assert.equal(r.code, 2, args.join(' '));
    assert.equal(r.stdout, '');
    assert.ok(r.stderr.startsWith('usage: ksproxy secrets [set NAME [VALUE | --from-file PATH] | forget NAME]; the store serves every project, so it takes no --project\nUsage: ksproxy <command>\n'), r.stderr);
  }
});

test('secrets forget refuses a word that is not a variable name, shows it nowhere and opens no store', async () => {
  const words = ['\x1b[2J', 'sk-live-abc123', '--project', '', 'PATH', ['KSPROXY', 'X'].join('_')];
  for (const withStore of [false, true]) {
    for (const word of words) {
      const env = withStore ? await storeWith([CF]) : setup({ DBUS_SESSION_BUS_ADDRESS: 'unix:path=/run/user/1000/bus' });
      const terminal = fakeTerminal([]);
      const calls = [];
      const vault = new Proxy({}, { get: (_, method) => async () => { calls.push(method); return {}; } });
      const r = await cli(['forget', word], env, { terminal, vault });
      assert.equal(r.code, 2, JSON.stringify(word));
      assert.equal(r.stdout, '');
      assert.ok(r.stderr.startsWith(word === 'PATH' ? 'NAME: PATH is a variable the session needs' : 'NAME: must be the name of an environment variable'), r.stderr);
      assert.match(r.stderr, /\nUsage: ksproxy <command>\n/);
      assert.ok(!r.stderr.includes('\x1b'));
      if (word !== '' && word !== 'PATH') assert.ok(!r.stderr.split('\n')[0].includes(word));
      assert.deepEqual(calls, []);
      assert.deepEqual(terminal.asked, []);
      assert.equal(logOf(env), '');
    }
  }
});

test('secrets set opens an existing store before it asks for the value', async () => {
  const env = await storeWith([CF]);
  // Three wrong passphrases: the value is never asked.
  const lockedTerminal = fakeTerminal(['x', 'y', 'z']);
  const locked = await cli(['set', JIRA], env, { terminal: lockedTerminal, vault: makeVault(env, lockedTerminal) });
  assert.deepEqual(locked, { code: 1, stdout: '', stderr: 'the store is locked\n' });
  assert.ok(!lockedTerminal.asked.includes(PROMPT(JIRA)));
  // The right passphrase: the passphrase first, then the value.
  const terminal = fakeTerminal(['pw', 'typed']);
  const ok = await cli(['set', JIRA], env, { terminal, vault: makeVault(env, terminal) });
  assert.equal(ok.code, 0);
  assert.equal(terminal.asked.length, 2);
  assert.match(terminal.asked[0], /passphrase of the ksproxy store/);
  assert.equal(terminal.asked[1], PROMPT(JIRA));
});

test('secrets set with no store asks for the value first, then for the new passphrase twice', async () => {
  const env = setup();
  const terminal = fakeTerminal(['typed', 'pw', 'pw']);
  const r = await cli(['set', CF], env, { terminal, vault: makeVault(env, terminal) });
  assert.equal(r.code, 0);
  assert.equal(terminal.asked[0], PROMPT(CF));
  assert.match(terminal.asked[1], /new passphrase/);
  assert.match(terminal.asked[2], /again/);
});

test('secrets set without a terminal does not open an existing store', async () => {
  const env = await storeWith([CF]);
  const terminal = fakeTerminal([], false);
  const calls = [];
  const vault = new Proxy({}, { get: (_, method) => async () => { calls.push(method); return {}; } });
  const r = await cli(['set', CF], env, { terminal, vault });
  assert.equal(r.code, 1);
  assert.deepEqual(calls, []);
});

test('secrets, set and forget give the keychain program no credential variable of any inventory file', async () => {
  const env = setup({
    DBUS_SESSION_BUS_ADDRESS: 'unix:path=/run/user/1000/bus', [CF]: 'exported-cf', [JIRA]: 'exported-jira', OPS_TOKEN: 'exported-ops',
  });
  env.FAKE_KEYCHAIN_ENV_LOG = path.join(path.dirname(env.FAKE_KEYCHAIN_LOG), 'env-log');
  const http = (name, variable) => ({
    name, baseUrl: 'https://api.example.com/', auth: { bearerEnv: variable }, allow: ['GET /status'],
  });
  fs.mkdirSync(path.join(env[CONFIG_KEY], 'projects'), { recursive: true });
  fs.writeFileSync(path.join(env[CONFIG_KEY], 'inventory.json'), JSON.stringify({ http: [http('edge', CF)] }));
  fs.writeFileSync(path.join(env[CONFIG_KEY], 'projects', 'jira.json'), JSON.stringify({ http: [http('jira', JIRA)] }));
  // A file that is not a valid inventory names no variable: OPS_TOKEN is only a word in it.
  fs.writeFileSync(path.join(env[CONFIG_KEY], 'projects', 'ops.json'), JSON.stringify({ http: [{ name: 'ops', auth: 'OPS_TOKEN' }] }));
  assert.equal((await cli(['set', 'SHOP_API_KEY'], env, { terminal: fakeTerminal(['typed']) })).code, 0);
  assert.match((await cli([], env)).stdout, /^secret SHOP_API_KEY, \*\*\*, remembered \d{4}-\d\d-\d\d\n$/);
  assert.equal((await cli(['forget', 'SHOP_API_KEY'], env)).code, 0);
  const calls = fs.readFileSync(env.FAKE_KEYCHAIN_ENV_LOG, 'utf8').split('\n').filter(Boolean).map((line) => JSON.parse(line));
  // The store is made (save, then load) and opened by the list and by forget.
  assert.ok(calls.length >= 4, String(calls.length));
  for (const call of calls) {
    assert.ok(call.includes('FAKE_KEYCHAIN_FILE'));
    assert.ok(call.includes('OPS_TOKEN'), 'a variable that no valid inventory file names is kept');
    for (const name of [CF, JIRA]) assert.ok(!call.includes(name), name);
  }
});

test('secrets prints the local day a value was remembered, in a zone far east and far west of UTC', async () => {
  const env = setup({ DBUS_SESSION_BUS_ADDRESS: 'unix:path=/run/user/1000/bus' });
  // 10:30 UTC is 00:30 of the next day at UTC+14 and 22:30 of the day before at UTC-12.
  const vault = vaultAccess({ env, terminal: fakeTerminal(), now: () => new Date('2026-12-04T10:30:00Z') });
  assert.deepEqual(await vault.write('secret', CF, 'v'), { ok: true });
  const bin = fileURLToPath(new URL('../bin/ksproxy.js', import.meta.url));
  for (const [zone, day] of [['Etc/GMT-14', '2026-12-05'], ['Etc/GMT+12', '2026-12-03'], ['UTC', '2026-12-04']]) {
    const got = spawnSync(process.execPath, [bin, 'secrets'], { env: { ...env, TZ: zone }, encoding: 'utf8', timeout: 20000 });
    assert.deepEqual([got.status, got.stdout, got.stderr], [0, `secret ${CF}, remembered ${day}\n`, ''], zone);
  }
});

// A terminal of makeTerminal on a fake input: each time PROMPT(name) is written, the next text is typed, then Enter.
function typingTerminal(name, texts) {
  const input = new EventEmitter();
  Object.assign(input, {
    isTTY: true, setRawMode() {}, resume() {}, pause() {},
  });
  const output = {
    write(text) {
      if (text === PROMPT(name)) setImmediate(() => input.emit('data', `${texts.shift()}\r`));
      return true;
    },
  };
  return makeTerminal({ input, output, signals: new EventEmitter() });
}

test('secrets set with a typed value longer than 64 KiB says so, ends with 1 and makes no store', async () => {
  const env = setup();
  const long = await cli(['set', CF], env, { terminal: typingTerminal(CF, ['a'.repeat(65537)]), vault: makeVault(env, fakeTerminal()) });
  assert.deepEqual(long, { code: 1, stdout: '', stderr: 'the value is longer than 64 KiB; nothing changed\n' });
  assert.deepEqual(filesOf(env), []);
  const full = await cli(['set', CF], env, { terminal: typingTerminal(CF, ['a'.repeat(65536)]), vault: makeVault(env, fakeTerminal(['pw', 'pw'])) });
  assert.deepEqual(full, { code: 0, stdout: '', stderr: `remembered ${CF}, aa***a\n` });
});

// ---- secrets set NAME VALUE: the value given on the command line ----

const filesUnder = (dir) => (fs.existsSync(dir) ? fs.readdirSync(dir, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? filesUnder(path.join(dir, e.name)) : [path.join(dir, e.name)])) : []);
const stateText = (env) => filesUnder(env[STATE_KEY]).map((f) => fs.readFileSync(f).toString('latin1')).join('\n');

test('secrets set with a value remembers it without asking, makes the store, and shows it nowhere', async () => {
  const env = setup();
  const terminal = fakeTerminal([]);
  const vault = makeVault(env, fakeTerminal(['pw', 'pw']));
  const r = await cli(['set', CF, 'given-value-1'], env, { terminal, vault });
  assert.deepEqual(r, { code: 0, stdout: '', stderr: `remembered ${CF}, gi***1\n` });
  assert.deepEqual(terminal.asked, []);
  assert.deepEqual(terminal.notes, []);
  assert.equal((await makeVault(env, fakeTerminal(['pw'])).read('secret', CF)).value, 'given-value-1');
  assert.ok(!stateText(env).includes('given-value-1'));
});

test('secrets set with a value replaces an older value', async () => {
  const env = await storeWith([CF]);
  const vault = makeVault(env, fakeTerminal(['pw']));
  const r = await cli(['set', CF, 'newer-value'], env, { terminal: fakeTerminal([]), vault });
  assert.deepEqual(r, { code: 0, stdout: '', stderr: `remembered ${CF}, ***\n` });
  assert.equal((await vault.read('secret', CF)).value, 'newer-value');
});

test('secrets set with a value keeps it exactly: dashes, --project, spaces, a line end, edge spaces', async () => {
  const values = ['-x', '-x9', '--project', '-', '--helper', '-hx', ' a  b\nc\t ', 'with $HOME and "quotes"'];
  const env = setup();
  const vault = makeVault(env, fakeTerminal(['pw', 'pw']));
  for (const value of values) {
    const r = await cli(['set', CF, value], env, { terminal: fakeTerminal([]), vault });
    assert.deepEqual(r, { code: 0, stdout: '', stderr: `remembered ${CF}, ${value.length < 12 ? '***' : 'wi***"'}\n` }, JSON.stringify(value));
    assert.equal((await vault.read('secret', CF)).value, value);
  }
});

test('secrets set with an empty value says so, ends with 1 and does not touch the store', async () => {
  const env = await storeWith([CF]);
  const calls = [];
  const vault = new Proxy({}, { get: (_, method) => async () => { calls.push(method); return {}; } });
  const r = await cli(['set', CF, ''], env, { terminal: fakeTerminal([]), vault });
  assert.deepEqual(r, { code: 1, stdout: '', stderr: 'the value is empty; nothing changed\n' });
  assert.deepEqual(calls, []);
  const fresh = setup();
  const none = await cli(['set', CF, ''], fresh, { terminal: fakeTerminal([]), vault: makeVault(fresh, fakeTerminal()) });
  assert.equal(none.code, 1);
  assert.deepEqual(filesOf(fresh), []);
});

test('secrets set with a value of 64 KiB is kept and one byte more is refused, counted in bytes', async () => {
  const env = setup();
  const vault = makeVault(env, fakeTerminal(['pw', 'pw']));
  const long = await cli(['set', CF, 'a'.repeat(65537)], env, { terminal: fakeTerminal([]), vault });
  assert.deepEqual(long, { code: 1, stdout: '', stderr: 'the value is longer than 64 KiB; nothing changed\n' });
  const wide = await cli(['set', CF, 'é'.repeat(32769)], env, { terminal: fakeTerminal([]), vault });
  assert.equal(wide.code, 1);
  assert.equal(wide.stderr, 'the value is longer than 64 KiB; nothing changed\n');
  assert.deepEqual(filesOf(env), []);
  const full = await cli(['set', CF, 'a'.repeat(65536)], env, { terminal: fakeTerminal([]), vault });
  assert.deepEqual(full, { code: 0, stdout: '', stderr: `remembered ${CF}, aa***a\n` });
  assert.equal((await vault.read('secret', CF)).value.length, 65536);
});

test('secrets set with a value and a word more is the usage error and stores nothing', async () => {
  const env = setup();
  const terminal = fakeTerminal([]);
  const r = await cli(['set', CF, 'two-part', 'tail-part'], env, { terminal, vault: makeVault(env, terminal) });
  assert.equal(r.code, 2);
  assert.ok(r.stderr.startsWith('usage: ksproxy secrets [set NAME [VALUE | --from-file PATH] | forget NAME]; the store serves every project, so it takes no --project\nUsage: ksproxy <command>\n'));
  assert.ok(!r.stderr.includes('two-part') && !r.stderr.includes('tail-part'));
  assert.deepEqual(filesOf(env), []);
  const forget = await cli(['forget', CF, 'secret-value'], env, {});
  assert.equal(forget.code, 2);
  assert.ok(!forget.stderr.includes('secret-value'));
});

test('secrets set NAME --help or -h is the usage error: it stores nothing, asks nothing and opens no store or keychain', async () => {
  const env = await storeWith([CF]);
  const before = (await makeVault(env, fakeTerminal([])).read('secret', CF)).value;
  const usage = 'usage: ksproxy secrets [set NAME [VALUE | --from-file PATH] | forget NAME]; the store serves every project, so it takes no --project\nUsage: ksproxy <command>\n';
  for (const word of ['--help', '-h']) {
    const terminal = fakeTerminal([]);
    const calls = [];
    const vault = new Proxy({}, { get: (_, method) => async () => { calls.push(method); return {}; } });
    const r = await cli(['set', CF, word], env, { terminal, vault });
    assert.equal(r.code, 2, word);
    assert.ok(r.stderr.startsWith(usage), r.stderr);
    assert.equal(r.stdout, '');
    assert.deepEqual(calls, [], word);
    assert.deepEqual(terminal.asked, [], word);
    // The store and the keychain of the process are not opened either.
    fs.rmSync(env.FAKE_KEYCHAIN_LOG, { force: true });
    const own = await cli(['set', CF, word], env, {});
    assert.equal(own.code, 2, word);
    assert.equal(logOf(env), '', word);
    // forget NAME --help was the usage error already.
    const forget = await cli(['forget', CF, word], env, {});
    assert.equal(forget.code, 2, word);
    assert.ok(forget.stderr.startsWith(usage), forget.stderr);
  }
  assert.equal((await makeVault(env, fakeTerminal([])).read('secret', CF)).value, before);
  // With a keychain that would answer and no store: no keychain call and no store made.
  const fresh = setup({ DBUS_SESSION_BUS_ADDRESS: 'unix:path=/run/user/1000/bus' });
  for (const word of ['--help', '-h']) {
    const r = await cli(['set', CF, word], fresh, {});
    assert.equal(r.code, 2, word);
    assert.equal(logOf(fresh), '', word);
    assert.deepEqual(filesOf(fresh), [], word);
  }
  // A value that really is --help is typed at the question.
  const typed = setup();
  const vault = makeVault(typed, fakeTerminal(['pw', 'pw']));
  const r = await cli(['set', CF], typed, { terminal: fakeTerminal(['--help']), vault });
  assert.equal(r.code, 0, r.stderr);
  assert.equal((await vault.read('secret', CF)).value, '--help');
});

test('secrets set with a value and no terminal ends with 1 and does not touch the store', async () => {
  const env = await storeWith([CF]);
  const terminal = fakeTerminal([], false);
  const calls = [];
  const vault = new Proxy({}, { get: (_, method) => async () => { calls.push(method); return {}; } });
  for (const value of ['v-secret', '']) {
    const r = await cli(['set', CF, value], env, { terminal, vault });
    assert.deepEqual(r, { code: 1, stdout: '', stderr: 'ksproxy secrets set needs a terminal\n' });
  }
  assert.deepEqual(calls, []);
  assert.deepEqual(terminal.asked, []);
});

test('secrets set with a value into a locked store shows the store\'s text and stores nothing', async () => {
  const env = await storeWith([CF]);
  const before = filesOf(env);
  const lockedTerminal = fakeTerminal(['x', 'y', 'z']);
  const locked = await cli(['set', JIRA, 'v-secret'], env, { terminal: fakeTerminal([]), vault: makeVault(env, lockedTerminal) });
  assert.deepEqual(locked, { code: 1, stdout: '', stderr: 'the store is locked\n' });
  assert.deepEqual(filesOf(env), before);
  assert.ok(!stateText(env).includes('v-secret'));
});

test('secrets set with a value into an existing store remembers it', async () => {
  const env = await storeWith([CF]);
  const vault = makeVault(env, fakeTerminal(['pw']));
  const ok = await cli(['set', JIRA, 'v-secret'], env, { terminal: fakeTerminal([]), vault });
  assert.equal(ok.code, 0);
  assert.equal(filesOf(env).length, 3);
  assert.equal((await vault.read('secret', JIRA)).value, 'v-secret');
});

test('secrets set with a value gives it to no keychain program, in its arguments, its input or its environment', async () => {
  const value = 'sk-live-never-given';
  const env = setup({ DBUS_SESSION_BUS_ADDRESS: 'unix:path=/run/user/1000/bus' });
  env.FAKE_KEYCHAIN_ENV_LOG = path.join(path.dirname(env.FAKE_KEYCHAIN_LOG), 'env-log');
  const r = await cli(['set', CF, value], env, { terminal: fakeTerminal([]) });
  assert.deepEqual(r, { code: 0, stdout: '', stderr: `remembered ${CF}, sk***n\n` });
  // The store is made: the key is saved, then loaded.
  assert.ok(logOf(env).split('\n').filter(Boolean).length >= 2);
  assert.ok(!logOf(env).includes(value));
  // macOS adds __CF_USER_TEXT_ENCODING itself, and the test runner adds NODE_V8_COVERAGE when coverage is on.
  const own = ['__CF_USER_TEXT_ENCODING', 'NODE_V8_COVERAGE'];
  const names = fs.readFileSync(env.FAKE_KEYCHAIN_ENV_LOG, 'utf8').split('\n').filter(Boolean).flatMap((line) => JSON.parse(line));
  assert.deepEqual([...new Set(names)].filter((name) => !Object.hasOwn(env, name) && !own.includes(name)), []);
  assert.ok(!stateText(env).includes(value));
});

test('secrets set with a value shows the error text of a store that cannot take it', async () => {
  const env = setup();
  const vault = { exists: () => false, write: async () => ({ error: 'the file is not a regular file' }) };
  const r = await cli(['set', CF, 'v-secret'], env, { terminal: fakeTerminal([]), vault });
  assert.deepEqual(r, { code: 1, stdout: '', stderr: 'the file is not a regular file\n' });
});

test('secrets set with a value never shows it for a bad name, swapped words when the value is no variable name, or a name such as PATH', async () => {
  const value = 'sk-live-never-shown';
  const forms = [['set', 'lower', value], ['set', ['KSPROXY', 'X'].join('_'), value], ['set', 'PATH', value], ['set', value, CF], ['set', value, 'lower'], ['set', 'lower', value, 'more'], ['set', CF, value, value]];
  for (const args of forms) {
    const env = setup();
    const terminal = fakeTerminal([]);
    const r = await cli(args, env, { terminal, vault: makeVault(env, terminal) });
    assert.equal(r.code, 2, args.join(' '));
    assert.ok(!(r.stdout + r.stderr).includes(value), args.join(' '));
    assert.deepEqual(terminal.asked, []);
    assert.deepEqual(terminal.notes, []);
    assert.deepEqual(filesOf(env), []);
  }
});

test('secrets set NAME, with and without a value, gives the keychain program no variable of that name, even when no inventory names it', async () => {
  const dir = tempDir('ksp-home-');
  const env = setup({ DBUS_SESSION_BUS_ADDRESS: 'unix:path=/run/user/1000/bus', HOME: dir });
  env.FAKE_KEYCHAIN_ENV_LOG = path.join(path.dirname(env.FAKE_KEYCHAIN_LOG), 'env-log');
  const lines = () => (fs.existsSync(env.FAKE_KEYCHAIN_ENV_LOG) ? fs.readFileSync(env.FAKE_KEYCHAIN_ENV_LOG, 'utf8').split('\n').filter(Boolean).map((line) => JSON.parse(line)) : []);
  // Each command has its own variable exported, as a shell does for set NAME "$NAME".
  const runs = [['SHOP_API_KEY', ['set', 'SHOP_API_KEY', 'given'], []], ['SHOP_API_KEY', ['set', 'SHOP_API_KEY'], ['typed']], ['OTHER_KEY', ['set', 'OTHER_KEY', 'given'], []]];
  for (const [name, args, answers] of runs) {
    const seen = lines().length;
    assert.equal((await cli(args, { ...env, [name]: 'exported-value' }, { terminal: fakeTerminal(answers) })).code, 0);
    const calls = lines().slice(seen);
    assert.ok(calls.length >= 1, args.join(' '));
    for (const call of calls) {
      assert.ok(!call.includes(name), args.join(' '));
      assert.ok(call.includes('FAKE_KEYCHAIN_FILE') && call.includes('HOME'));
    }
  }
});

test('secrets set of a name that is no secret name ends with the usage error and makes nothing', async () => {
  const dir = tempDir('ksp-home-');
  for (const word of ['HOME', 'PATH', 'lower', ['KSPROXY', 'X'].join('_'), STATE_KEY]) {
    for (const value of [['x'], []]) {
      const env = setup({ DBUS_SESSION_BUS_ADDRESS: 'unix:path=/run/user/1000/bus', HOME: dir });
      const r = await cli(['set', word, ...value], env, { terminal: fakeTerminal(['typed']) });
      assert.equal(r.code, 2, word);
      assert.ok(r.stderr.startsWith('NAME: must be the name of an environment variable') || r.stderr.startsWith(`NAME: ${word} is a variable the session needs`), r.stderr);
      assert.ok(r.stderr.includes('Usage: ksproxy <command>'));
      assert.ok(!/\n\s+at /.test(r.stderr), r.stderr);
      assert.deepEqual(filesOf(env), []);
      assert.equal(fs.existsSync(env[STATE_KEY]), false);
      assert.equal(logOf(env), '');
      assert.deepEqual(fs.readdirSync(dir), []);
    }
  }
});

// ---- The hint: the first two characters, ***, and the last one ----

test('hintOf shows two characters and the last one from 12 characters on, and only *** below', () => {
  assert.equal(HINT_MIN, 12);
  assert.equal(hintOf('abcdefghijkl'), 'ab***l');
  assert.equal(hintOf('abcdefghijk'), '***');
  assert.equal(hintOf(''), '***');
  assert.equal(hintOf('sk-live-0123456789abcdefghijklmnopqrstuvwxyz'), 'sk***z');
  assert.equal(hintOf('abXXXXXXXXXXz'), hintOf('abYYYYYYYYYYYYYYYYYYYYYYYYYYYYYYYYYYYYYYYYYYYYYYYYz'));
  assert.equal(hintOf('abXXXXXXXXXXz'), 'ab***z');
  assert.equal(hintOf({ not: 'a text' }), '***');
});

test('hintOf shows a character that is not a visible one as a question mark', () => {
  assert.equal(hintOf('abcdefghijk\n'), 'ab***?');
  assert.equal(hintOf('a bcdefghijkl'), 'a?***l');
  assert.equal(hintOf('\u001bbcdefghijkl'), '?b***l');
  assert.equal(hintOf('\u202ebcdefghijkl'), '?b***l');
  assert.equal(hintOf('a\u0301cdefghijkl'), 'a?***l');
  assert.equal(hintOf('abcdefghijk\u00a0'), 'ab***?');
});

test('hintOf shows a sign that is drawn as nothing as a question mark', () => {
  const signs = ['\u115f', '\u1160', '\u3164', '\uffa0', '\u2800', '\ufe0f', '\u200d', '\ud800', '\u{e0041}'];
  for (const sign of signs) assert.equal(hintOf(`${sign}bcdefghijkl`), '?b***l', sign.codePointAt(0).toString(16));
});

test('the list shows no hint when stdout is no terminal, and the line of 0.15.0 is kept', async () => {
  const env = await storeWith([CF]);
  const plain = await cli([], env, { vault: makeVault(env, fakeTerminal(['pw'])) }, false);
  assert.deepEqual(plain, { code: 0, stdout: `secret ${CF}, remembered ${DAY}\n`, stderr: '' });
  const shown = await cli([], env, { vault: makeVault(env, fakeTerminal(['pw'])) }, true);
  assert.equal(shown.stdout, `secret ${CF}, va***N, remembered ${DAY}\n`);
  const item = { type: 'secret', name: CF, value: 'abcdefghijklmnop', written: NOW.toISOString() };
  const list = { list: async () => ({ items: [item], damaged: [] }) };
  assert.deepEqual((await direct([], list, loopbackFetch, false)).lines, [['out', `secret ${CF}, remembered ${DAY}`]]);
  assert.deepEqual((await direct([], list)).lines, [['out', `secret ${CF}, ab***p, remembered ${DAY}`]]);
});

test('hintOf counts code points: an emoji outside the basic plane is one character and is shown whole', () => {
  assert.equal(hintOf('\u{1F600}\u{1F601}cdefghijkl\u{1F602}'), '\u{1F600}\u{1F601}***\u{1F602}');
  assert.equal(hintOf('\u{1F600}'.repeat(11)), '***');
  assert.equal(hintOf('\u{1F600}'.repeat(12)), '\u{1F600}\u{1F600}***\u{1F600}');
  assert.equal(hintOf('\u{1F600}bcdefghijkl'), '\u{1F600}b***l');
});

test('secrets lists a long value, a short one, one written by the vault as start does, and one of an older version, each with its hint', async () => {
  const env = setup();
  const vault = makeVault(env, fakeTerminal(['pw', 'pw']));
  await vault.write('secret', 'AAA_LONG', 'sk-live-MIDDLEPART-xyz');
  await vault.write('secret', 'BBB_SHORT', 'tiny');
  await vault.write('secret', 'CCC_START', 'tok-0000-MIDDLEPART-9');
  const r = await cli([], env, { vault: makeVault(env, fakeTerminal(['pw'])) });
  assert.deepEqual(r, {
    code: 0,
    stdout: `secret AAA_LONG, sk***z, remembered ${DAY}\nsecret BBB_SHORT, ***, remembered ${DAY}\nsecret CCC_START, to***9, remembered ${DAY}\n`,
    stderr: '',
  });
  assert.ok(!r.stdout.includes('MIDDLEPART'));
  await vault.write('secret', 'AAA_LONG', 'zq-replaced-MIDDLEPART-new');
  assert.match((await cli([], env, { vault: makeVault(env, fakeTerminal(['pw'])) })).stdout, /^secret AAA_LONG, zq\*\*\*w, remembered /);
  const old = { type: 'secret', name: CF, value: 'abcdefghijklmnop', written: NOW.toISOString() };
  const direct0 = await direct([], { list: async () => ({ items: [old, { ...old, name: JIRA, value: 7 }], damaged: [] }) });
  assert.deepEqual(direct0.lines, [['out', `secret ${CF}, ab***p, remembered ${DAY}`], ['out', `secret ${JIRA}, ***, remembered ${DAY}`]]);
});

test('secrets set, typed and with a value, tells the hint, also for a short value, and keeps the rest of the value out of every output and file', async () => {
  const env = setup();
  const vault = makeVault(env, fakeTerminal(['pw', 'pw']));
  const typed = await cli(['set', CF], env, { terminal: fakeTerminal(['ty-HIDDENMIDDLE-end']), vault });
  assert.deepEqual(typed, { code: 0, stdout: '', stderr: `remembered ${CF}, ty***d\n` });
  const given = await cli(['set', JIRA, 'gv-HIDDENMIDDLE-end'], env, { terminal: fakeTerminal([]), vault });
  assert.deepEqual(given, { code: 0, stdout: '', stderr: `remembered ${JIRA}, gv***d\n` });
  const short = await cli(['set', 'SHOP_API_KEY', 'short-one'], env, { terminal: fakeTerminal([]), vault });
  assert.deepEqual(short, { code: 0, stdout: '', stderr: 'remembered SHOP_API_KEY, ***\n' });
  const listed = await cli([], env, { vault });
  const all = [typed, given, short, listed].map((r) => r.stdout + r.stderr).join('') + stateText(env) + logOf(env);
  assert.ok(!all.includes('HIDDENMIDDLE'));
  assert.ok(!all.includes('short-one'));
});

// ---- Logins: the list and forget PROJECT/TARGET ----

const MCP_URL = 'https://mcp.example.com/mcp';
const NAME = 'shop/cloudflare';
const KEEP = 'the server was not told that the login is over';

// The stored value of a login (as src/kinds/mcp/login.js writes it); more replaces fields.
const loginValue = (more = {}) => ({
  version: 1,
  url: MCP_URL,
  issuer: 'https://auth.example.com',
  clientId: 'client-1',
  scopes: ['dns.read'],
  accessToken: 'ACCESS1',
  refreshToken: 'REFRESH1',
  expiresAt: null,
  revocationAddress: null,
  ...more,
});

// secretsCommand called directly, since main cannot pass a fetch: its lines, in order, with the code.
async function direct(args, vault, fetchImpl = loopbackFetch, hints = true) {
  const lines = [];
  const code = await secretsCommand(args, {
    out: (text) => lines.push(['out', text]),
    err: (text) => lines.push(['err', text]),
    usage: (message) => { lines.push(['usage', message]); return 2; },
  }, {
    terminal: fakeTerminal(), vault, fetchImpl, hints,
  });
  return { code, lines };
}

// A store with a login (and the stand-in's revocation address unless given), made with the passphrase pw.
async function loginStore(more = {}, name = NAME) {
  const env = setup();
  const vault = makeVault(env, fakeTerminal(['pw', 'pw']));
  assert.deepEqual(await vault.write('login', name, loginValue(more)), { ok: true });
  return { env, vault: makeVault(env, fakeTerminal(['pw'])) };
}

// A stand-in authorization server on loopback, closed at the end of fn, and a store whose login revokes there.
async function withServer(options, more, fn) {
  const server = await startAuthStandIn(options);
  try {
    const store = await loginStore({ revocationAddress: `${server.base}/revoke`, ...more });
    return await fn(server, store);
  } finally {
    await server.close();
  }
}

test('secrets lists a login before the secrets, with its address and day, and no token', { timeout: 60000 }, async () => {
  const env = await storeWith([CF]);
  const vault = makeVault(env, fakeTerminal(['pw']));
  await vault.write('login', NAME, loginValue({ url: `${MCP_URL}?key=Q1` }));
  await vault.write('login', 'default/other', loginValue({ url: 'https://other.example.com/mcp' }));
  const r = await cli([], env, { vault });
  assert.equal(r.code, 0);
  assert.equal(r.stdout, `login default/other, https://other.example.com/mcp, remembered ${DAY}\n`
    + `login ${NAME}, ${MCP_URL}, remembered ${DAY}\nsecret ${CF}, va***N, remembered ${DAY}\n`);
  assert.equal(r.stderr, '');
  for (const word of ['ACCESS1', 'REFRESH1', 'Q1', 'client-1']) assert.ok(!r.stdout.includes(word), word);
});

test('secrets lists a login whose stored value cannot give an address without the address', async () => {
  const env = setup();
  const vault = makeVault(env, fakeTerminal(['pw', 'pw']));
  await vault.write('login', 'shop/a', 'not an object');
  await vault.write('login', 'shop/b', loginValue({ url: 5 }));
  await vault.write('login', 'shop/c', loginValue({ url: 'ftp://mcp.example.com/\x1b[2J' }));
  const r = await direct([], makeVault(env, fakeTerminal(['pw'])));
  assert.deepEqual(r, {
    code: 0,
    lines: ['a', 'b', 'c'].map((x) => ['out', `login shop/${x}, remembered ${DAY}`]),
  });
});

test('secrets with only a login does not say that nothing is remembered', async () => {
  const { vault } = await loginStore();
  assert.deepEqual(await direct([], vault), { code: 0, lines: [['out', `login ${NAME}, ${MCP_URL}, remembered ${DAY}`]] });
});

test('secrets forget of a login tells the server with the refresh token, then forgets it', { timeout: 60000 }, async () => {
  await withServer({}, {}, async (server, { env, vault }) => {
    const before = filesOf(env).length;
    const r = await direct(['forget', NAME], vault);
    assert.deepEqual(r, { code: 0, lines: [['out', `forgot ${NAME}`]] });
    const sent = server.log.filter((entry) => entry.path === '/revoke');
    assert.equal(sent.length, 1);
    assert.equal(sent[0].method, 'POST');
    assert.deepEqual({ ...sent[0].form }, { token: 'REFRESH1', token_type_hint: 'refresh_token', client_id: 'client-1' });
    assert.equal(server.log.length, 1);
    assert.equal(filesOf(env).length, before - 1);
    assert.deepEqual(await vault.read('login', NAME), { missing: true });
  });
});

test('secrets forget of a login without a refresh token sends the access token', { timeout: 60000 }, async () => {
  await withServer({}, { refreshToken: null }, async (server, { vault }) => {
    assert.deepEqual(await direct(['forget', NAME], vault), { code: 0, lines: [['out', `forgot ${NAME}`]] });
    assert.deepEqual({ ...server.log[0].form }, { token: 'ACCESS1', token_type_hint: 'access_token', client_id: 'client-1' });
  });
});

test('secrets forget of a login of no project, and a login that sends no client id', { timeout: 60000 }, async () => {
  const server = await startAuthStandIn();
  try {
    const { vault } = await loginStore({ revocationAddress: `${server.base}/revoke`, clientId: undefined }, 'default/cloudflare');
    assert.deepEqual(await direct(['forget', 'default/cloudflare'], vault), { code: 0, lines: [['out', 'forgot default/cloudflare']] });
    assert.deepEqual({ ...server.log[0].form }, { token: 'REFRESH1', token_type_hint: 'refresh_token' });
  } finally {
    await server.close();
  }
});

test('secrets forget removes the login whatever the revocation gave, and says why on stderr', { timeout: 60000 }, async () => {
  const cases = [
    [{ revokeStatus: 500 }, 'a server of the login gave an answer that cannot be used'],
    [{ revokeStatus: 400 }, 'a server of the login gave an answer that cannot be used'],
  ];
  for (const [options, reason] of cases) {
    await withServer(options, {}, async (server, { vault }) => {
      const r = await direct(['forget', NAME], vault);
      assert.deepEqual(r, { code: 0, lines: [['err', `${KEEP}: ${reason}`], ['out', `forgot ${NAME}`]] });
      assert.equal(server.log.length, 1);
      assert.deepEqual(await vault.read('login', NAME), { missing: true });
    });
  }
});

test('secrets forget does not follow a redirect and still forgets', { timeout: 60000 }, async () => {
  const seen = [];
  const redirecting = async (url, init) => {
    seen.push([String(url), init.redirect]);
    return new Response(null, { status: 302, headers: { location: '/elsewhere' } });
  };
  const { vault } = await loginStore({ revocationAddress: 'http://127.0.0.1:9/revoke' });
  const r = await direct(['forget', NAME], vault, redirecting);
  assert.deepEqual(r, {
    code: 0,
    lines: [['err', `${KEEP}: a server of the login answered with a redirect, which is not followed`], ['out', `forgot ${NAME}`]],
  });
  assert.deepEqual(seen, [['http://127.0.0.1:9/revoke', 'manual']]);
});

test('secrets forget of an unreachable server still forgets', { timeout: 60000 }, async () => {
  const asked = [];
  const unreachable = async (url) => { asked.push(String(url)); throw new TypeError('fetch failed'); };
  const { vault } = await loginStore({ revocationAddress: 'http://127.0.0.1:9/revoke' });
  const r = await direct(['forget', NAME], vault, unreachable);
  assert.deepEqual(r, { code: 0, lines: [['err', `${KEEP}: a server of the login could not be reached`], ['out', `forgot ${NAME}`]] });
  assert.deepEqual(asked, ['http://127.0.0.1:9/revoke']);
  assert.deepEqual(await vault.read('login', NAME), { missing: true });
});

test('secrets forget sends nothing to an address that is not http or https, or to none', { timeout: 60000 }, async () => {
  const sent = [];
  const never = async (url) => { sent.push(String(url)); throw new Error('must not be called'); };
  for (const address of ['ftp://auth.example.com/revoke', 'http://user:pw@127.0.0.1:9/revoke', 'http://127.0.0.1:9/re voke', 5, '']) {
    const { vault } = await loginStore({ revocationAddress: address });
    const r = await direct(['forget', NAME], vault, never);
    assert.deepEqual(r, {
      code: 0,
      lines: [['err', `${KEEP}: an address of the login is not an http or https address`], ['out', `forgot ${NAME}`]],
    }, String(address));
    assert.deepEqual(await vault.read('login', NAME), { missing: true });
  }
  for (const more of [{ revocationAddress: null }, { revocationAddress: undefined }]) {
    const { vault } = await loginStore(more);
    const r = await direct(['forget', NAME], vault, never);
    assert.deepEqual(r, { code: 0, lines: [['err', `${KEEP}: it offers no revocation address`], ['out', `forgot ${NAME}`]] });
  }
  assert.deepEqual(sent, []);
});

test('secrets forget of a damaged login or one of a wrong shape removes it and sends nothing', { timeout: 60000 }, async () => {
  const sent = [];
  const never = async (url) => { sent.push(String(url)); throw new Error('must not be called'); };
  const reason = `${KEEP}: the remembered login could not be read`;
  const line = [['err', reason], ['out', `forgot ${NAME}`]];
  // A file that is sealed but holds no usable entry for this name: the store says damaged.
  const damaged = await loginStore();
  const file = (await damaged.vault.itemPath('login', NAME)).path;
  fs.writeFileSync(file, 'not a sealed file');
  assert.deepEqual(await direct(['forget', NAME], damaged.vault, never), { code: 0, lines: line });
  assert.ok(!fs.existsSync(file));
  // Values the store reads well but a login never has.
  for (const value of ['text', null, loginValue({ accessToken: 5, refreshToken: null }), loginValue({ refreshToken: 5 }), loginValue({ clientId: 5 })]) {
    const env = setup();
    const vault = makeVault(env, fakeTerminal(['pw', 'pw']));
    await vault.write('login', NAME, value);
    assert.deepEqual(await direct(['forget', NAME], makeVault(env, fakeTerminal(['pw'])), never), { code: 0, lines: line }, JSON.stringify(value));
  }
  assert.deepEqual(sent, []);
});

test('secrets forget of a login that is not there, and of one that is there for another name', async () => {
  const { vault } = await loginStore();
  assert.deepEqual(await direct(['forget', 'shop/other'], vault), { code: 1, lines: [['err', 'shop/other is not remembered']] });
  assert.deepEqual(await direct(['forget', 'default/cloudflare'], vault), { code: 1, lines: [['err', 'default/cloudflare is not remembered']] });
  assert.equal((await vault.read('login', NAME)).value.accessToken, 'ACCESS1');
  const env = setup();
  const none = await cli(['forget', NAME], env);
  assert.deepEqual(none, { code: 1, stdout: '', stderr: `${NAME} is not remembered\n` });
  assert.deepEqual(filesOf(env), []);
});

test('secrets forget of a word with a slash that is no login name says so, and a variable name keeps its text', async () => {
  const calls = [];
  const vault = new Proxy({}, { get: (_, method) => async () => { calls.push(method); return {}; } });
  const rule = 'NAME: must be the name of a login, PROJECT/TARGET, as ksproxy secrets lists it';
  for (const bad of ['Shop/cloudflare', 'shop/Cloud Flare', 'shop/', '/cloudflare', 'shop/a/b', '-x/cloudflare', 'shop/-x', `${'a'.repeat(25)}/x`, 'shop/\x1b[2J', '/']) {
    const r = await direct(['forget', bad], vault);
    assert.deepEqual(r, { code: 2, lines: [['usage', rule]] }, bad);
  }
  // Without a slash, and for set, today's text of a variable name.
  for (const args of [['forget', 'lower'], ['set', 'a/b']]) {
    const r = await direct(args, vault);
    assert.equal(r.code, 2);
    assert.ok(r.lines[0][1].startsWith('NAME: must be the name of an environment variable'), r.lines[0][1]);
  }
  assert.deepEqual(calls, []);
  // Through main the same text, in the same form as any usage error.
  const r = await cli(['forget', 'shop/Cloud Flare'], setup());
  assert.equal(r.code, 2);
  assert.ok(r.stderr.startsWith(`${rule}\nUsage: ksproxy <command>\n`), r.stderr);
});

test('secrets forget of a login shows the error of a store that cannot be opened, and sends nothing', async () => {
  const never = async () => { throw new Error('must not be called'); };
  const locked = { read: async () => ({ error: 'the store is locked' }) };
  assert.deepEqual(await direct(['forget', NAME], locked, never), { code: 1, lines: [['err', 'the store is locked']] });
  const env = setup();
  const wrong = makeVault(env, fakeTerminal(['pw', 'pw']));
  await wrong.write('login', NAME, loginValue());
  const r = await direct(['forget', NAME], makeVault(env, fakeTerminal(['x', 'y', 'z'])), never);
  assert.deepEqual(r, { code: 1, lines: [['err', 'the store is locked']] });
});

test('secrets forget of a login that cannot be removed says so and keeps the login', { timeout: 60000 }, async () => {
  await withServer({}, {}, async (server, { vault }) => {
    const failing = {
      read: (type, name) => vault.read(type, name),
      itemPath: (type, name) => vault.itemPath(type, name),
      remove: async () => ({ error: 'could not write the store' }),
    };
    assert.deepEqual(await direct(['forget', NAME], failing), { code: 1, lines: [['err', 'could not write the store']] });
    assert.equal((await vault.read('login', NAME)).value.accessToken, 'ACCESS1');
  });
  const gone = {
    read: async () => ({ value: loginValue(), written: NOW.toISOString() }),
    itemPath: async () => ({ error: 'no path' }),
    remove: async () => ({ removed: false }),
  };
  assert.deepEqual(await direct(['forget', NAME], gone), {
    code: 1,
    lines: [['err', `${KEEP}: it offers no revocation address`], ['err', `${NAME} is not remembered`]],
  });
});

const DEAD_PID = 2147483646;
const lockOf = async (vault, name = NAME) => `${(await vault.itemPath('login', name)).path}.lock`;

test('secrets forget of a login takes over the lock of a dead process, leaves no lock, and leaves the client list alone', { timeout: 60000 }, async () => {
  await withServer({}, {}, async (server, { env, vault }) => {
    const lock = await lockOf(vault);
    fs.writeFileSync(lock, `${DEAD_PID} ${new Date().toISOString()}\n`);
    const clients = path.join(vaultFolder(env), 'clients.json');
    fs.writeFileSync(clients, '{"clients":[]}');
    const other = await lockOf(vault, 'shop/other');
    fs.writeFileSync(other, '1');
    assert.deepEqual(await direct(['forget', NAME], vault), { code: 0, lines: [['out', `forgot ${NAME}`]] });
    assert.equal(server.log.length, 1);
    assert.ok(!fs.existsSync(lock));
    assert.ok(fs.existsSync(clients));
    assert.ok(fs.existsSync(other));
  });
});

test('secrets forget of a login with no lock leaves no lock file', { timeout: 60000 }, async () => {
  const { vault } = await loginStore();
  const lock = await lockOf(vault);
  assert.equal((await direct(['forget', NAME], vault)).code, 0);
  assert.ok(!fs.existsSync(lock));
});

test('secrets forget of a login held by a live process waits, then forgets, and never removes that fresh lock', { timeout: 10000 }, async () => {
  await withServer({}, {}, async (server, { vault }) => {
    const lock = await lockOf(vault);
    const text = `${process.pid} ${new Date().toISOString()}\n`;
    fs.writeFileSync(lock, text);
    const lockLimits = { lockWaitMs: 300, lockStaleMs: 120000 };
    const lines = [];
    const code = await secretsCommand(['forget', NAME], {
      out: (t) => lines.push(['out', t]), err: (t) => lines.push(['err', t]), usage: () => 2,
    }, {
      terminal: fakeTerminal(), vault, fetchImpl: loopbackFetch, lockLimits,
    });
    assert.deepEqual({ code, lines }, { code: 0, lines: [['out', `forgot ${NAME}`]] });
    assert.equal(fs.readFileSync(lock, 'utf8'), text);
    assert.equal(server.log.length, 1);
    assert.deepEqual(await vault.read('login', NAME), { missing: true });
  });
});

test('secrets forget of a login tells the server the token that is current after the lock', { timeout: 60000 }, async () => {
  await withServer({}, {}, async (server, { vault }) => {
    let reads = 0;
    const renewing = {
      read: async (type, name) => {
        reads += 1;
        const got = await vault.read(type, name);
        return reads === 1 ? got : { ...got, value: { ...got.value, refreshToken: 'REFRESH2' } };
      },
      itemPath: (type, name) => vault.itemPath(type, name),
      remove: (type, name) => vault.remove(type, name),
    };
    assert.deepEqual(await direct(['forget', NAME], renewing), { code: 0, lines: [['out', `forgot ${NAME}`]] });
    assert.equal(reads, 2);
    assert.equal(server.log.length, 1);
    assert.equal(server.log[0].form.token, 'REFRESH2');
    assert.ok(!JSON.stringify(server.log).includes('REFRESH1'));
  });
});

test('secrets forget of a login that is gone or unreadable at the second read sends nothing', { timeout: 60000 }, async () => {
  const never = async () => { throw new Error('must not be called'); };
  for (const [second, lines] of [
    [{ missing: true }, [['err', `${NAME} is not remembered`]]],
    [{ error: 'could not read the store' }, [['err', 'could not read the store']]],
  ]) {
    const { vault } = await loginStore({ revocationAddress: 'http://127.0.0.1:9/revoke' });
    let reads = 0;
    const racing = {
      read: async (type, name) => { reads += 1; return reads === 1 ? vault.read(type, name) : second; },
      itemPath: (type, name) => vault.itemPath(type, name),
      remove: async () => { throw new Error('must not be called'); },
    };
    assert.deepEqual(await direct(['forget', NAME], racing, never), { code: 1, lines });
    assert.equal((await vault.read('login', NAME)).value.accessToken, 'ACCESS1');
  }
});

test('secrets forget of a login prints no token anywhere', { timeout: 60000 }, async () => {
  await withServer({ revokeStatus: 500 }, {}, async (server, { vault }) => {
    const r = await direct(['forget', NAME], vault);
    const all = JSON.stringify(r);
    for (const word of ['ACCESS1', 'REFRESH1']) assert.ok(!all.includes(word), word);
  });
});

test('secrets forget of a plain http revocation address uses it as it is', { timeout: 60000 }, async () => {
  // The stand-in is on http, so the tests above already use it; this one names the rule: no TLS is asked for.
  await withServer({}, {}, async (server, { vault }) => {
    assert.ok(server.base.startsWith('http://'));
    assert.equal((await direct(['forget', NAME], vault)).code, 0);
    assert.equal(server.log.length, 1);
  });
});

test('secrets forget and the list of logins work through main with the keychain stand-ins', { timeout: 60000 }, async () => {
  const env = setup({ DBUS_SESSION_BUS_ADDRESS: 'unix:path=/run/user/1000/bus' });
  const vault = vaultAccess({ env, terminal: fakeTerminal(), now: () => NOW });
  assert.deepEqual(await vault.write('login', NAME, loginValue()), { ok: true });
  assert.equal((await cli([], env)).stdout, `login ${NAME}, ${MCP_URL}, remembered ${DAY}\n`);
  const r = await cli(['forget', NAME], env);
  assert.deepEqual(r, { code: 0, stdout: `forgot ${NAME}\n`, stderr: `${KEEP}: it offers no revocation address\n` });
  assert.equal((await cli([], env)).stdout, 'nothing is remembered\n');
});

test('secrets lists a login and a secret and passes over an item of another type', async () => {
  const items = [
    { type: 'other', name: 'x', value: 1, written: NOW.toISOString() },
    { type: 'login', name: NAME, value: loginValue(), written: NOW.toISOString() },
    { type: 'secret', name: CF, value: 'v', written: NOW.toISOString() },
  ];
  const r = await direct([], { list: async () => ({ items, damaged: [] }) });
  assert.deepEqual(r, { code: 0, lines: [['out', `login ${NAME}, ${MCP_URL}, remembered ${DAY}`], ['out', `secret ${CF}, ***, remembered ${DAY}`]] });
  const only = await direct([], { list: async () => ({ items: [items[0]], damaged: [] }) });
  assert.deepEqual(only, { code: 0, lines: [['out', 'nothing is remembered']] });
});

test('secrets forget of a login with an empty or unusable token sends nothing', { timeout: 60000 }, async () => {
  const never = async () => { throw new Error('must not be called'); };
  const reason = `${KEEP}: the remembered login could not be read`;
  const cases = [
    { refreshToken: '' }, { refreshToken: 'has space' }, { refreshToken: null, accessToken: '' }, { refreshToken: null, accessToken: 'a b' },
    { refreshToken: undefined, accessToken: undefined },
    // The key left out: a missing refresh token is no token, only null means there is none.
    { refreshToken: undefined, accessToken: 'ACCESS1' },
  ];
  for (const more of cases) {
    const { vault } = await loginStore({ revocationAddress: 'http://127.0.0.1:9/revoke', ...more });
    const r = await direct(['forget', NAME], vault, never);
    assert.deepEqual(r, { code: 0, lines: [['err', reason], ['out', `forgot ${NAME}`]] }, JSON.stringify(more));
  }
});
