import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { InventoryError } from '../src/checks.js';
import { credentialRefs } from '../src/credentials.js';
import { validateInventory } from '../src/inventory.js';
import { sqlServiceKind, tlsFailure } from '../src/kinds/engines/sql-service.js';
import { workRoot } from '../src/kinds/engines/command.js';
import { cqlshBin, sqlcmdBin, sqlplusBin } from '../src/paths.js';
import { tempDir } from './temp.js';

// What a kind on sqlServiceKind may choose, proved with kinds that exist only here and a stand-in client; none of them
// is in the list of kinds.

const fake = fileURLToPath(new URL('./fixtures/fake-sqlish.js', import.meta.url));
const PASSWORD = 'pa"ss word';
const quoted = (password) => password.replaceAll('"', '""');

// The kind with every value of today: only what sqlServiceKind cannot do without.
const PLAIN = {
  key: 'plainsql',
  label: 'plq',
  word: 'plainsql',
  noun: 'plainsql target',
  countNoun: 'plainsql target(s)',
  title: 'Plain SQL',
  dialect: 'postgres',
  defaultPort: 1000,
  sample: [],
  extraKeys: [],
  extra: () => ({}),
  findings: () => [],
  program: (target, env) => env.SQLISH_BIN ?? fake,
  invocation: (target, statement) => ({
    fixedArgs: ['--host', target.host], words: [], childEnv: {}, input: statement,
  }),
  serverOf: (value) => `server:${value}`,
  notHolding: [],
  printedForms: () => [],
  notes: [],
  tool: { name: 'plainsql_query' },
};

const scripted = (target, statement, { password }) => ({
  fixedArgs: ['--host', target.host],
  words: [],
  childEnv: { SQLISH_SERVICE: target.service },
  input: `connect ${target.user}/"${quoted(password)}"\n${statement};\nexit\n`,
  files: { 'sqlish-creds': `password="${quoted(password)}"\n` },
});

const CHOSEN = {
  ...PLAIN,
  key: 'sqlish',
  versionQuery: 'select banner from v$version',
  serverIn: (stdout) => /Banner of (\w+)/.exec(stdout)?.[1],
  databaseKey: 'service',
  checkDatabase: (value, at) => {
    if (typeof value !== 'string' || !/^[a-z]+$/.test(value)) throw new InventoryError(`${at}: must be small letters`);
    return value;
  },
  tls: { modes: ['verify', 'require'], byDefault: 'require', withCaFile: 'verify' },
  invocation: scripted,
  writtenForms: (password) => [quoted(password)],
  programEnv: (folder) => ({ LD_LIBRARY_PATH: folder }),
  readOnlySetting: false,
  notHolding: ['oracleish'],
};

const chosen = sqlServiceKind(CHOSEN);
const plain = sqlServiceKind(PLAIN);

const entry = (extra = {}) => ({
  name: 'shop', host: 'db.internal', user: 'agent_ro', passwordEnv: 'SHOP_DB_PASSWORD', allow: ['select ...'], ...extra,
});
const check = (kind, raw) => kind.validate(raw, 'entry "shop"', { reviewers: [] });
const chosenTarget = (extra = {}) => check(chosen, entry({ service: 'shop', ...extra }));
const plainTarget = (extra = {}) => check(plain, entry({ database: 'shop', ...extra }));

function world(extra = {}) {
  const dir = tempDir('ks-sqlish-');
  return {
    PATH: process.env.PATH, HOME: dir, KSPROXY_STATE_DIR: path.join(dir, 'st'), KSPROXY_CONFIG_DIR: path.join(dir, 'cfg'), ...extra,
  };
}

const secrets = { SHOP_DB_PASSWORD: PASSWORD };
const ctxOf = (env, said = []) => ({
  env, secrets, signal: new AbortController().signal, say: (text) => said.push(text), timeoutMs: 20000, maxBytes: 65536,
});

async function call(kind, target, statement, env = world(), opened = {}) {
  const result = await kind.perform({ ...target, program: opened.program ?? env.SQLISH_BIN ?? fake }, { allowed: true }, {
    ...ctxOf(env), input: statement, opened,
  });
  assert.equal(result.exitCode, 0, result.stderr);
  return JSON.parse(result.stdout);
}

test('a kind asks its own question at open and reads the server in the whole answer', async () => {
  const opened = await chosen.open(chosenTarget(), ctxOf(world()));
  assert.equal(opened.ok, true, opened.error);
  assert.equal(opened.extras.server, 'oracleish');
  assert.deepEqual(opened.notes, ['this server does not hold read-only: use an account that may only read']);
});

test('without its own question a kind asks select version() and reads the second line', async () => {
  const env = world();
  const seen = [];
  const asking = sqlServiceKind({
    ...PLAIN,
    invocation: (target, statement) => {
      seen.push(statement);
      return { fixedArgs: ['--host', target.host], words: [], input: 'v$version' };
    },
  });
  const opened = await asking.open(check(asking, entry({ database: 'shop' })), ctxOf(env));
  assert.deepEqual(seen, ['select version()']);
  assert.equal(opened.extras.server, 'server:------');
});

test('a kind names the field of the database and checks its value', () => {
  const target = chosenTarget();
  assert.equal(target.service, 'shop');
  assert.equal('database' in target, false);
  assert.throws(() => chosenTarget({ service: 'Shop' }), { message: 'entry "shop": service: must be small letters' });
  assert.throws(() => check(chosen, entry({ database: 'shop' })), /unknown key "database"/);
  assert.equal(chosen.openingMessage(target), 'agent_ro@db.internal:1000/shop, read-only, TLS require');
  assert.equal(plainTarget().database, 'shop');
  assert.throws(() => plainTarget({ database: '-x' }), { message: 'entry "shop": database: must be 1 to 63 letters, digits, "_", "-" and ".", not starting with "-"' });
  assert.throws(() => check(plain, entry({ service: 'shop' })), /unknown key "service"/);
});

test('the field of the database is in the address of a user from a variable', () => {
  const target = chosenTarget({ user: undefined, userEnv: 'SHOP_DB_USER' });
  assert.equal(target.service, 'shop');
  assert.equal(chosen.openingMessage(target), 'user from SHOP_DB_USER at db.internal:1000/shop, read-only, TLS require');
});

test('a name of the database that holds the word certificate is no TLS failure', async () => {
  const said = [];
  const target = chosenTarget({ host: 'named.internal', service: 'certificateshop', tls: 'verify' });
  const opened = await chosen.open(target, ctxOf(world(), said));
  assert.equal(opened.ok, true, opened.error);
  assert.deepEqual(said, []);
});

test('a kind with no connection string takes no uriEnv', () => {
  assert.throws(() => chosenTarget({ uriEnv: 'SHOP_DB_URI' }), /unknown key "uriEnv"/);
  assert.throws(() => chosenTarget({ uriEnv: 'SHOP_DB_URI', user: undefined, userEnv: 'SHOP_DB_USER' }), /unknown key "uriEnv"/);
});

test('a kind chooses the values of tls and the default with and without a caFile', () => {
  assert.equal(chosenTarget().tls, 'require');
  assert.equal(chosenTarget({ caFile: '/etc/ca.pem' }).tls, 'verify');
  assert.equal(chosenTarget({ tls: 'verify' }).tls, 'verify');
  assert.throws(() => chosenTarget({ tls: 'prefer' }), { message: 'entry "shop": tls: must be "verify" or "require"' });
  const one = sqlServiceKind({ ...PLAIN, tls: { modes: ['verify'], byDefault: 'verify', withCaFile: 'verify' } });
  assert.throws(() => check(one, entry({ database: 'shop', tls: 'require' })), { message: 'entry "shop": tls: must be "verify"' });
  assert.equal(plainTarget().tls, 'prefer');
  assert.equal(plainTarget({ caFile: '/etc/ca.pem' }).tls, 'verify');
  assert.throws(() => plainTarget({ tls: 'off' }), { message: 'entry "shop": tls: must be "verify", "require" or "prefer"' });
});

test('a kind with no tunnelProblem takes verify through a tunnel, and its invocation has the real host', () => {
  assert.equal(chosen.tunnelProblem, undefined);
  const made = scripted(chosenTarget({ tls: 'verify' }), 'select 1', { password: PASSWORD, tunnel: { host: '127.0.0.1', port: 1 } });
  assert.deepEqual(made.fixedArgs, ['--host', 'db.internal']);
});

test('the statement and the login go on the standard input, and private files are in the folder of the call', async () => {
  const env = world();
  const seen = await call(chosen, chosenTarget(), 'select 1', env);
  assert.deepEqual(seen.argv, ['--host', 'db.internal']);
  assert.equal(seen.stdin, `connect agent_ro/"pa""ss word"\nselect 1;\nexit\n`);
  assert.deepEqual(seen.files, [{ name: 'sqlish-creds', mode: 0o600, text: 'password="pa""ss word"\n' }]);
  assert.equal(fs.existsSync(seen.cwd), false);
  assert.deepEqual(fs.readdirSync(workRoot(env)), []);
});

test('the doctor check gets the same standard input and files as a call', async () => {
  const env = world();
  const result = await chosen.doctor({ target: chosenTarget(), program: fake }, ctxOf(env));
  assert.equal(result.ok, true, result.detail);
  assert.deepEqual(fs.readdirSync(workRoot(env)), []);
});

test('the doctor check asks the query of the kind, and select 1 without one', async () => {
  const asked = [];
  const invocation = (target, statement) => {
    asked.push(statement);
    return { fixedArgs: ['--host', target.host], words: [], input: statement };
  };
  const run = async (spec) => {
    const kind = sqlServiceKind({ ...PLAIN, ...spec, invocation });
    return kind.doctor({ target: check(kind, entry({ database: 'shop' })), program: fake }, ctxOf(world()));
  };
  assert.deepEqual(await run({}), { ok: true, detail: 'select 1 answered' });
  assert.deepEqual(await run({ doctorQuery: 'select 1 from dual' }), { ok: true, detail: 'select 1 from dual answered' });
  assert.deepEqual(asked, ['select 1', 'select 1 from dual']);
});

test('the way out of a TLS failure names only the modes of the kind', () => {
  const system = 'the certificate was checked against the system\'s CAs and the "host" of this target; name the CA that signed it in "caFile"';
  const bundle = 'the certificate was checked against the CAs that Node trusts, the extra CAs and the "host" of this target; check that "extraCaFiles" or --extra-ca-file names the CA that signed it';
  const wayOut = (text, tls, modes, caBundle = null) => tlsFailure(text, { host: 'db.internal', tls, caFile: null }, caBundle, undefined, { modes }).wayOut;
  const bad = 'certificate verify failed';
  assert.equal(wayOut(bad, 'verify', ['verify']), system);
  assert.equal(wayOut(bad, 'verify', ['verify', 'require']), `${system}, or set "tls" to "require" to skip the check`);
  assert.equal(wayOut(bad, 'verify', ['verify', 'prefer']), `${system}, or set "tls" to "prefer" to skip the check`);
  assert.equal(wayOut(bad, 'verify', ['prefer', 'require', 'verify']), `${system}, or set "tls" to "require" or "prefer" to skip the check`);
  assert.equal(wayOut(bad, 'verify', ['verify'], '/b.pem'), `${bundle}, or name it in "caFile"`);
  assert.equal(wayOut(bad, 'verify', ['verify', 'require'], '/b.pem'), `${bundle}, name it in "caFile", or set "tls" to "require" to skip the check`);
  const none = 'server does not support SSL';
  assert.equal(wayOut(none, 'require', ['verify', 'require']), '"tls" is "require", which needs TLS');
  assert.equal(wayOut(none, 'require', ['require', 'prefer']), '"tls" is "require", which needs TLS; set "tls" to "prefer" to connect without it');
});

test('open and the doctor check give the way out with the modes of the kind', async () => {
  const kind = sqlServiceKind({
    ...PLAIN,
    tls: { modes: ['require'], byDefault: 'require', withCaFile: 'require' },
    invocation: () => ({ fixedArgs: ['--host', 'x'], words: [], input: 'no tls' }),
    program: () => fake,
  });
  const target = check(kind, entry({ database: 'shop' }));
  const said = [];
  await kind.open(target, ctxOf(world(), said));
  const checked = await kind.doctor({ target, program: fake }, ctxOf(world()));
  assert.deepEqual([...said, checked.wayOut], ['"tls" is "require", which needs TLS', '"tls" is "require", which needs TLS']);
});

// A client like one that ends with 0 after a failure and says it in a line of its output.
function judging(seen = []) {
  return sqlServiceKind({
    ...PLAIN,
    passed: (result) => {
      seen.push(result);
      return !result.stdout.includes('FAILED-HERE');
    },
    cleanStdout: (stdout) => stdout.replace(/^(noise|FAILED-HERE)\n/gm, ''),
  });
}
const ran = async (kind, input, options = {}) => kind.perform({ ...check(kind, entry({ database: 'shop' })), program: fake }, { allowed: true }, {
  ...ctxOf(world()), input: JSON.stringify(input), opened: {}, ...options,
});

test('a kind says whether a finished run passed, on what the client printed', async () => {
  const seen = [];
  const kind = judging(seen);
  const failed = await ran(kind, { out: 'rows\nFAILED-HERE\n', err: 'why\n' });
  assert.equal(failed.exitCode, 1);
  assert.equal(failed.stdout, 'rows\n');
  assert.equal(failed.stderr, 'why\n');
  assert.deepEqual(seen, [{ exitCode: 0, stdout: 'rows\nFAILED-HERE\n', stderr: 'why\n' }]);
  assert.equal((await ran(kind, { out: 'FAILED-HERE\n', code: 3 })).exitCode, 3);
  assert.equal((await ran(kind, { out: 'rows\n', code: 3 })).exitCode, 0);
  assert.equal((await ran(plain, { out: 'rows\nFAILED-HERE\n' })).exitCode, 0);
  assert.equal((await ran(plain, { out: 'rows\n', code: 3 })).exitCode, 3);
});

test('a kind cleans the output before it is shown', async () => {
  assert.equal((await ran(judging(), { out: 'noise\nrows\n' })).stdout, 'rows\n');
  assert.equal((await ran(plain, { out: 'noise\nrows\n' })).stdout, 'noise\nrows\n');
});

test('a run that did not finish is not judged, and its output is cleaned all the same', async () => {
  const seen = [];
  const kind = judging(seen);
  const slow = await ran(kind, { out: 'noise\nrows\n', waits: true }, { timeoutMs: 1500 });
  assert.equal(slow.timedOut, true);
  assert.doesNotMatch(slow.stdout, /noise/);
  const long = await ran(kind, { out: 'noise\nrows and more rows\n', waits: true }, { maxBytes: 12 });
  assert.equal(long.truncated, true);
  assert.doesNotMatch(long.stdout, /noise/);
  const gone = await kind.perform({ ...check(kind, entry({ database: 'shop' })), program: '/no/such/client' }, { allowed: true }, {
    ...ctxOf(world()), input: 'x', opened: {},
  });
  assert.equal(gone.exitCode, null);
  assert.match(gone.stderr, /^could not start the program/);
  assert.deepEqual(seen, []);
});

test('the question at open and the doctor check get the verdict of the kind', async () => {
  const invocation = () => ({ fixedArgs: ['--host', 'x'], words: [], input: JSON.stringify({ out: 'header\nrows\nFAILED-HERE\n' }) });
  const kind = sqlServiceKind({ ...PLAIN, invocation, passed: (result) => !result.stdout.includes('FAILED-HERE') });
  const target = check(kind, entry({ database: 'shop' }));
  const opened = await kind.open(target, ctxOf(world()));
  assert.equal(opened.extras.server, undefined);
  const checked = await kind.doctor({ target, program: fake }, ctxOf(world()));
  assert.deepEqual(checked, { ok: false, detail: 'plainsql exited with code 1' });
});

test('the password as the script and the files write it is among the hidden forms', () => {
  const target = chosenTarget();
  assert.deepEqual(chosen.hiddenForms(target, secrets), ['pa""ss word']);
  assert.deepEqual(plain.hiddenForms(plainTarget(), secrets), []);
});

test('a kind gives the client variables that point into the folder of the program, also behind a link', async () => {
  const dir = tempDir('ks-link-');
  const link = path.join(dir, 'sqlish');
  fs.symlinkSync(fake, link);
  const env = world({ SQLISH_BIN: link, LD_LIBRARY_PATH: '/of/the/caller', DYLD_LIBRARY_PATH: '/of/the/caller' });
  const seen = await call(chosen, chosenTarget(), 'select 1', env);
  assert.equal(seen.env.LD_LIBRARY_PATH, fs.realpathSync(path.dirname(fake)));
  assert.equal(seen.env.DYLD_LIBRARY_PATH, undefined);
  const without = await call(plain, plainTarget(), 'select 1', env);
  assert.equal(without.env.LD_LIBRARY_PATH, undefined);
  assert.equal(without.env.DYLD_LIBRARY_PATH, undefined);
});

test('a program that is gone leaves the folder of its path, and the call says it could not start', async () => {
  const seen = [];
  const kind = sqlServiceKind({ ...CHOSEN, programEnv: (folder) => { seen.push(folder); return {}; } });
  const result = await kind.perform({ ...chosenTarget(), program: '/no/such/folder/sqlish' }, { allowed: true }, {
    ...ctxOf(world()), input: 'select 1', opened: {},
  });
  assert.equal(result.exitCode, null);
  assert.deepEqual(seen, ['/no/such/folder']);
});

test('a kind whose server has no read-only setting does not say that the statement runs in a read-only transaction', () => {
  const text = chosen.agentSection(chosenTarget());
  assert.ok(text.includes('\n- Read-only: a statement that changes data or the schema is refused.\n'), text);
  assert.doesNotMatch(text, /transaction/);
  assert.ok(plain.agentSection(plainTarget()).includes('\n- Read-only: the statement runs in a read-only transaction, and a statement that changes data or the schema is refused.\n'));
  assert.equal(chosen.decide(chosenTarget(), 'update t set a = 1').allowed, false);
});

test('cassandra, mssql and oracle take user and password in credentials, and no uri', () => {
  for (const kind of ['cassandra', 'mssql', 'oracle']) {
    const take = (credentials) => credentialRefs().take(kind, { name: 'shop', credentials }, 'entry "shop"', 'shop');
    const taken = take({ user: 'agent_ro', password: { from: 'env', key: 'SHOP_DB_PASSWORD' } });
    assert.equal(taken.entry.user, 'agent_ro', kind);
    assert.equal(typeof taken.entry.passwordEnv, 'string', kind);
    const named = take({ user: { from: 'env', key: 'SHOP_DB_USER' }, password: { from: 'env', key: 'SHOP_DB_PASSWORD' } });
    assert.equal(typeof named.entry.userEnv, 'string', kind);
    assert.throws(() => take({ uri: { from: 'env', key: 'SHOP_DB_URI' } }), /credentials: the keys here are user, password/, kind);
  }
  // The three are not kinds yet.
  assert.throws(() => validateInventory({ cassandra: [] }), /unknown key "cassandra"/);
});

test('cqlshBin, sqlcmdBin and sqlplusBin: the override for tests, else the client name', () => {
  for (const [bin, variable, name] of [[cqlshBin, 'KSPROXY_CQLSH', 'cqlsh'], [sqlcmdBin, 'KSPROXY_SQLCMD', 'sqlcmd'], [sqlplusBin, 'KSPROXY_SQLPLUS', 'sqlplus']]) {
    assert.equal(bin({}), name);
    assert.equal(bin({ [variable]: '/x/client' }), '/x/client');
    assert.equal(typeof bin(), 'string');
  }
});

test('a kind may check the user name its own way, in the entry and in a variable; without the choice the check of today holds', async () => {
  const checkUser = (value, at) => {
    if (typeof value !== 'string' || !/^[A-Za-z"#]+$/.test(value)) throw new InventoryError(`${at}: must be letters, "#" and quotes`);
    return value;
  };
  const own = sqlServiceKind({ ...PLAIN, checkUser });
  assert.equal(check(own, entry({ database: 'shop', user: 'C##x' })).user, 'C##x');
  assert.throws(() => check(own, entry({ database: 'shop', user: 'agent_ro' })), { message: 'entry "shop": user: must be letters, "#" and quotes' });
  assert.throws(() => plainTarget({ user: 'C##x' }), /user: must be 1 to 63 letters/);
  // The user name of a variable is checked by the same choice, when the target is used.
  const fromVariable = check(own, entry({ database: 'shop', user: undefined, userEnv: 'SHOP_DB_USER' }));
  const env = world();
  const run = (value) => own.open(fromVariable, { ...ctxOf(env), secrets: { ...secrets, SHOP_DB_USER: value } });
  assert.equal((await run('C##x')).ok, true);
  assert.deepEqual(await run('a_b'), { ok: false, error: 'SHOP_DB_USER: user: must be letters, "#" and quotes' });
});

const scriptedRun = (run) => () => ({ fixedArgs: ['--host', 'x'], words: [], input: JSON.stringify(run) });

test('a kind says which text of a failed run is its error, at open and in the doctor check', async () => {
  const invocation = scriptedRun({ out: 'certificate verify failed\n', code: 1 });
  const verified = { ...PLAIN, invocation };
  const checked = async (spec) => {
    const kind = sqlServiceKind(spec);
    const target = check(kind, entry({ database: 'shop', tls: 'verify' }));
    const opened = await kind.open(target, ctxOf(world()));
    return [opened, await kind.doctor({ target, program: fake }, ctxOf(world()))];
  };
  const [opened, doctor] = await checked(verified);
  assert.equal(opened.ok, true);
  assert.equal(doctor.detail, 'plainsql exited with code 1');
  const [failed, told] = await checked({ ...verified, errorText: (result) => result.stdout });
  assert.deepEqual(failed, { ok: false, error: 'the server\'s TLS certificate did not verify' });
  assert.equal(told.detail, 'the server\'s TLS certificate did not verify');
  const refused = { ...PLAIN, invocation: scriptedRun({ out: 'connection refused\n', code: 1 }), errorText: (result) => result.stdout };
  assert.equal((await checked(refused))[1].detail, 'connection refused');
});

test('a tls that an entry cannot write, off, names no TLS failure', async () => {
  const kind = sqlServiceKind({
    ...PLAIN,
    tls: { modes: ['verify', 'require'], byDefault: 'off', withCaFile: 'verify' },
    invocation: () => ({ fixedArgs: ['--host', 'x'], words: [], input: 'no tls' }),
  });
  const target = check(kind, entry({ database: 'shop' }));
  assert.equal((await kind.open(target, ctxOf(world()))).ok, true);
  assert.equal((await kind.doctor({ target, program: fake }, ctxOf(world()))).detail, 'plainsql exited with code 1');
  assert.equal(kind.openingMessage(target), 'agent_ro@db.internal:1000/shop, read-only');
  assert.equal(kind.openingMessage(check(kind, entry({ database: 'shop', tls: 'require' }))), 'agent_ro@db.internal:1000/shop, read-only, TLS require');
});

test('a kind says what writes on a read-only target, in the decision and in the warnings of its rules', () => {
  const kind = sqlServiceKind({ ...PLAIN, writing: (words) => (words[0] === 'select' ? 'select' : undefined) });
  const target = check(kind, entry({ database: 'shop', allow: ['select 1', 'delete from t'] }));
  assert.equal(kind.decide(target, 'select 1').reason, '"select" can change data or the schema, and this target is read-only');
  assert.equal(kind.decide(target, 'delete from t').allowed, true);
  assert.match(kind.ruleWarnings(target)[0], /^allow\[0\]: /);
  assert.equal(kind.ruleWarnings(target).length, 1);
});

test('a kind gives the line of the agent notes about the text of a statement', () => {
  const kind = sqlServiceKind({ ...PLAIN, textLine: (target) => `- Text of ${target.name}.` });
  const lines = kind.agentSection(check(kind, entry({ database: 'shop' }))).split('\n');
  assert.ok(lines.includes('- Text of shop.'));
  assert.equal(lines.filter((line) => line.startsWith('- One statement of plain SQL')).length, 0);
  assert.ok(plain.agentSection(plainTarget()).includes('\n- One statement of plain SQL: a `;` only at the very end,'));
});

test('a kind names a failure of its own, at open and in the doctor check, also with no TLS', async () => {
  const own = { error: 'the server wants more', wayOut: 'give it more' };
  const seen = [];
  const kind = sqlServiceKind({
    ...PLAIN,
    tls: { modes: ['verify', 'require'], byDefault: 'off', withCaFile: 'verify' },
    invocation: scriptedRun({ out: 'certificate wants more\n', code: 1 }),
    errorText: (result) => result.stdout,
    openFailure: (result, target) => {
      seen.push([result.exitCode, target.tls]);
      return result.stdout.includes('wants more') ? own : null;
    },
  });
  for (const tls of [undefined, 'verify']) {
    const target = check(kind, entry({ database: 'shop', tls }));
    const said = [];
    assert.deepEqual(await kind.open(target, ctxOf(world(), said)), { ok: false, error: own.error });
    assert.deepEqual(said, [own.wayOut]);
    assert.deepEqual(await kind.doctor({ target, program: fake }, ctxOf(world())), { ok: false, detail: own.error, wayOut: own.wayOut });
  }
  assert.deepEqual(seen.slice(0, 2), [[1, 'off'], [1, 'off']]);
  // A run that passed is no failure.
  const passing = sqlServiceKind({ ...PLAIN, openFailure: () => own });
  assert.equal((await passing.open(check(passing, entry({ database: 'shop' })), ctxOf(world()))).ok, true);
  assert.equal((await passing.doctor({ target: check(passing, entry({ database: 'shop' })), program: fake }, ctxOf(world()))).ok, true);
});

test('a kind asks more at open and keeps the answer on the entry and its record, where decide finds it; a reconnect asks again', async () => {
  const asked = [];
  let answer = 'first';
  const kind = sqlServiceKind({
    ...PLAIN,
    invocation: (target, statement) => ({ fixedArgs: ['--host', target.host], words: [], input: statement }),
    atOpen: async (ask, target) => {
      const result = await ask('select more', 10000);
      asked.push([result.exitCode, JSON.parse(result.stdout).stdin, target.name]);
      return { said: answer };
    },
  });
  const target = check(kind, entry({ database: 'shop' }));
  const opened = await kind.open(target, ctxOf(world()));
  assert.deepEqual(asked, [[0, 'select more', 'shop']]);
  assert.deepEqual(opened.extras.kept, { said: 'first' });
  assert.deepEqual(kind.record({ target, ...opened.extras }, { reviewed: false }).kept, { said: 'first' });
  answer = 'second';
  assert.deepEqual((await kind.open(target, ctxOf(world()))).extras.kept, { said: 'second' });
});

test('what a kind asks at open gives a failed result when it cannot run, and nothing is asked for a skipped target', async () => {
  const seen = [];
  const spec = {
    ...PLAIN,
    atOpen: async (ask) => {
      seen.push(await ask('select more', 10000));
      return 'unknown';
    },
  };
  const env = world();
  const failing = sqlServiceKind({ ...spec, invocation: (target, statement) => { if (statement === 'select more') throw new Error('no'); return PLAIN.invocation(target, statement); } });
  const target = check(failing, entry({ database: 'shop' }));
  assert.equal((await failing.open(target, ctxOf(env))).extras.kept, 'unknown');
  assert.equal(seen[0].exitCode, null);
  const skipped = sqlServiceKind({ ...spec, openFailure: () => ({ error: 'no', wayOut: 'none' }), invocation: scriptedRun({ out: '', code: 1 }) });
  assert.equal((await skipped.open(check(skipped, entry({ database: 'shop' })), ctxOf(env))).ok, false);
  assert.equal(seen.length, 1);
});

test('without the choice nothing is asked or kept', async () => {
  const opened = await plain.open(plainTarget(), ctxOf(world()));
  assert.equal('kept' in opened.extras, false);
  assert.equal('kept' in plain.record({ target: plainTarget(), ...opened.extras }, { reviewed: false }), false);
});
