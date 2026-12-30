import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import mssql, { mssqlPrintedForms, mssqlServer, mssqlWriting, sqlcmdFailure, sqlcmdVersion } from '../src/kinds/mssql/index.js';
import { InventoryError, validateInventory } from '../src/inventory/inventory.js';
import { KINDS, kindByCliName, kindByFlag, kindByKey, kindByTool } from '../src/kinds/index.js';
import { TSQL_STATEMENT_WORDS, readStatement } from '../src/kinds/engines/sql.js';
import { workRoot } from '../src/kinds/engines/command.js';
import { checkKind } from './kind-contract.js';
import { answerTest } from '../src/rules/rule-tester.js';
import { fieldOf, testable } from '../src/web/page/test-parts.js';
import { prettyOf } from '../src/web/page/pretty.js';
import { WORDS } from '../src/web/page/words.js';
import { fieldsOf } from '../src/web/fields.js';
import { tempDir } from './temp.js';

const fake = fileURLToPath(new URL('./fixtures/fake-sqlcmd.js', import.meta.url));
const PASSWORD = 'Pa"ss word';
const secrets = { ORDERS_DB_PASSWORD: PASSWORD };

const entry = (extra = {}) => ({
  name: 'orders', host: 'db1.example.com', database: 'orders', user: 'agent_ro', passwordEnv: 'ORDERS_DB_PASSWORD', allow: ['select ...'], ...extra,
});
const one = (extra) => validateInventory({ mssql: [entry(extra)] }).mssql[0];

function world() {
  const root = tempDir('ksproxy-mssql-');
  return { PATH: process.env.PATH, HOME: root, KSPROXY_STATE_DIR: path.join(root, 'state'), TMPDIR: root, KSPROXY_SQLCMD: fake };
}

// The stand-in under another name, which changes its answer to --version.
function renamed(env, name) {
  const link = path.join(env.HOME, name);
  fs.symlinkSync(fake, link);
  return { ...env, KSPROXY_SQLCMD: link };
}

const ctxOf = (env, said = []) => ({
  env, secrets, signal: new AbortController().signal, say: (text) => said.push(text), timeoutMs: 20000, maxBytes: 65536,
});

async function perform(target, statement, { env = world(), opened = {}, timeoutMs = 20000 } = {}) {
  return mssql.perform({ ...target, program: fake }, { allowed: true }, { ...ctxOf(env), timeoutMs, input: statement, opened });
}
async function seen(target, statement, options) {
  const result = await perform(target, statement, options);
  assert.equal(result.exitCode, 0, result.stdout + result.stderr);
  return JSON.parse(result.stdout);
}
const allowed = (statement, extra) => mssql.decide(one(extra), statement);
const reason = (statement, extra = { allow: ['select ...', 'with ...', 'delete ...', 'exec ...', '...'] }) => allowed(statement, extra).reason;

test('mssql is a brokered kind without a flag and meets the contract', () => {
  assert.equal(KINDS.at(-1), mssql);
  checkKind(mssql, KINDS);
  assert.equal(kindByKey('mssql'), mssql);
  assert.equal(kindByCliName('mssql'), mssql);
  assert.equal(kindByTool('mssql_query'), mssql);
  assert.equal(mssql.flag, undefined);
  assert.equal(kindByFlag('mssql'), undefined);
  assert.deepEqual([mssql.label, mssql.word, mssql.brokered], ['ms', 'mssql', true]);
});

test('an entry has port 1433, read-only and no TLS when it names none', () => {
  assert.deepEqual(one({}), {
    kind: 'mssql', name: 'orders', host: 'db1.example.com', port: 1433, database: 'orders', user: 'agent_ro', passwordEnv: 'ORDERS_DB_PASSWORD', readOnly: true, tls: 'off', caFile: null, description: '', allow: ['select ...'], block: [],
  });
  assert.equal(one({ caFile: '/etc/ca.pem' }).tls, 'verify');
  assert.equal(one({ tls: 'require' }).tls, 'require');
  assert.equal(one({ tls: 'verify' }).tls, 'verify');
});

test('an entry takes verify and require only, and a host is one name or address', () => {
  const refused = (extra, message) => assert.throws(() => one(extra), (err) => {
    assert.ok(err instanceof InventoryError);
    assert.equal(err.message, message);
    return true;
  });
  for (const tls of ['prefer', 'off', 'disable']) refused({ tls }, 'mssql "orders": tls: must be "verify" or "require"');
  refused({ tls: 'require', caFile: '/etc/ca.pem' }, 'mssql "orders": caFile: is used only with "tls": "verify"; this target has "tls": "require"');
  const host = 'mssql "orders": host: must be a host name or address of letters, digits, "." and "-", at most 253 characters, not starting with "-"';
  refused({ host: 'db1\\SQLEXPRESS' }, host);
  refused({ host: 'db1,1433' }, host);
  assert.throws(() => one({ uriEnv: 'ORDERS_URI' }), /unknown field "uriEnv"/);
});

test('the run of a call: the arguments, the file and the environment', async () => {
  const env = { ...world(), SQLCMDSERVER: 'other.example.com', SQLCMDINI: '/x', LANG: 'C' };
  const got = await seen(one({}), 'select name from dbo.t;', { env });
  assert.deepEqual(got.argv, [
    '-S', 'tcp:db1.example.com,1433', '-U', 'agent_ro', '-d', 'orders', '-x', '-b', '-l', '5', '-N', 'disable',
    '-k', '1', '-s', '\u001f', '-y', '0', '-i', 'query.sql',
  ]);
  const lines = got.text.split('\n');
  assert.equal(lines.length, 5);
  assert.equal(lines[0], 'select name from dbo.t;');
  assert.equal(lines[1], 'GO');
  assert.match(lines[2], /^print N'ksproxy-end-[0-9a-f-]+'$/);
  assert.deepEqual(lines.slice(3), ['GO', '']);
  assert.equal(got.mode, 0o600);
  assert.equal(got.env.HOME, got.cwd);
  assert.deepEqual(got.home, ['query.sql']);
  assert.equal(got.env.SQLCMDUSER, 'agent_ro');
  assert.equal(got.env.SQLCMDPASSWORD, PASSWORD);
  assert.deepEqual(Object.keys(got.env).filter((key) => key.startsWith('SQL') || key.startsWith('SSL')).sort(), ['SQLCMDPASSWORD', 'SQLCMDUSER']);
  assert.equal(fs.existsSync(got.cwd), false);
  assert.deepEqual(fs.readdirSync(workRoot(env)), []);
});

test('each call has a marker of its own', async () => {
  const markers = [];
  for (let i = 0; i < 2; i += 1) markers.push((await seen(one({}), 'select 1')).text.split('\n')[2]);
  assert.notEqual(markers[0], markers[1]);
});

test('each tls gives sqlcmd its own options: none disables encryption, require skips the check, verify checks', async () => {
  const options = async (extra) => {
    const got = await seen(one(extra), 'select 1', { opened: { caBundle: '/tmp/bundle.pem' } });
    return [got.argv.slice(got.argv.indexOf('-N'), got.argv.indexOf('-k')), got.env.SSL_CERT_FILE];
  };
  assert.deepEqual(await options({}), [['-N', 'disable'], undefined]);
  assert.deepEqual(await options({ tls: 'require' }), [['-N', 'true', '-C'], undefined]);
  assert.deepEqual(await options({ tls: 'verify' }), [['-N', 'true'], '/tmp/bundle.pem']);
  assert.deepEqual(await options({ caFile: '/etc/ca.pem' }), [['-N', 'true'], '/etc/ca.pem']);
  assert.equal(mssql.openingMessage(one({})), 'agent_ro@db1.example.com:1433/orders, read-only');
});

test('require adds -C, a tunnel dials the loopback address under the real name, a CA file goes in SSL_CERT_FILE', async () => {
  const required = await seen(one({ tls: 'require', port: 1500 }), 'select 1');
  assert.deepEqual(required.argv.slice(1, 2), ['tcp:db1.example.com,1500']);
  assert.deepEqual(required.argv.slice(10, 13), ['-N', 'true', '-C']);
  const tunnelled = await seen(one({ tls: 'verify' }), 'select 1', { opened: { tunnel: { host: '127.0.0.1', port: 40001 } } });
  assert.equal(tunnelled.argv[1], 'tcp:127.0.0.1,40001');
  assert.deepEqual(tunnelled.argv.slice(12, 14), ['--server-name', 'db1.example.com']);
  assert.equal(mssql.tunnelProblem, undefined);
  const named = await seen(one({ caFile: '/etc/ca.pem' }), 'select 1');
  assert.equal(named.env.SSL_CERT_FILE, '/etc/ca.pem');
  // Go reads the folders of the system beside SSL_CERT_FILE, so with a caFile they are one that holds nothing.
  assert.equal(named.env.SSL_CERT_DIR, `${named.cwd}/no-certs`);
  assert.equal(required.env.SSL_CERT_DIR, undefined);
  const bundled = await seen(one({ tls: 'verify' }), 'select 1', { opened: { caBundle: '/tmp/bundle.pem' } });
  assert.equal(bundled.env.SSL_CERT_FILE, '/tmp/bundle.pem');
  assert.equal(bundled.env.SSL_CERT_DIR, undefined);
});

test('a call passed only when sqlcmd ended with 0 and the last line is the marker, which is cut', async () => {
  const passed = await perform(one({}), 'select newline');
  assert.equal(passed.exitCode, 0);
  assert.equal(passed.stdout, 'row\n');
  const unfinished = await perform(one({}), "select 'unfinished'");
  assert.equal(unfinished.exitCode, 1);
  assert.equal(unfinished.stdout, 'half\n');
  const failed = await perform(one({}), 'select * from fail');
  assert.equal(failed.exitCode, 1);
  assert.match(failed.stdout, /Invalid object name 'fail'/);
});

test('a line that only looks like a marker is neither taken as one nor cut', async () => {
  const { cleanStdout, passed } = await import('../src/kinds/mssql/marker.js');
  const forged = 'ksproxy-end-0123456789abcdef-0123456789abcdef';
  assert.equal(passed({ exitCode: 0, stdout: `${forged}\n` }), false);
  assert.equal(cleanStdout(`${forged}\n`), `${forged}\n`);
  assert.equal(cleanStdout(''), '');
  assert.equal(passed({ exitCode: 0, stdout: '' }), false);
});

test('open knows the program by its --version and refuses any other sqlcmd', async () => {
  const env = world();
  const opened = await mssql.open(one({}), ctxOf(env));
  assert.equal(opened.ok, true, opened.error);
  assert.equal(opened.extras.server, 'sqlserver');
  for (const name of ['sqlcmd-old', 'sqlcmd-odbc']) {
    const said = [];
    assert.deepEqual(await mssql.open(one({}), ctxOf(renamed(env, name), said)), { ok: false, error: "this sqlcmd is not Microsoft's Go sqlcmd 1.10.0 or newer" });
    assert.deepEqual(said, ["install Microsoft's sqlcmd (the Go version) 1.10.0 or newer, or name it in KSPROXY_SQLCMD"]);
  }
  assert.deepEqual(fs.readdirSync(workRoot(env)), []);
});

test('open of a tunnelled target asks through the tunnel', async () => {
  const opened = await mssql.open(one({}), { ...ctxOf(world()), tunnel: { host: '127.0.0.1', port: 40001 } });
  assert.equal(opened.ok, true, opened.error);
});

test('the doctor check asks select 1 and checks the program first', async () => {
  const env = world();
  assert.deepEqual(await mssql.doctor({ target: one({}) }, ctxOf(env)), { ok: true, detail: 'select 1 answered' });
  const old = await mssql.doctor({ target: one({}) }, ctxOf(renamed(env, 'sqlcmd-old')));
  assert.equal(old.ok, false);
  assert.equal(old.detail, "this sqlcmd is not Microsoft's Go sqlcmd 1.10.0 or newer");
});

test('the version of sqlcmd', () => {
  assert.equal(sqlcmdVersion('Version: v1.10.0\n'), true);
  assert.equal(sqlcmdVersion('sqlcmd\n\nVersion: v2.0.0\n'), true);
  assert.equal(sqlcmdVersion('Version: v1.9.9\n'), false);
  assert.equal(sqlcmdVersion('Version 18.3.0001.1 Linux\n'), false);
});

test('the server in the answer to select @@version', () => {
  assert.equal(mssqlServer('Microsoft SQL Server 2022 (RTM) \n'), 'sqlserver');
  assert.equal(mssqlServer('Microsoft SQL Azure (RTM) - 12.0.2000.8\n'), 'azure');
  assert.equal(mssqlServer('PostgreSQL 16\n'), undefined);
});

test('the forms in which sqlcmd can show a password', () => {
  assert.deepEqual(mssqlPrintedForms('plain'), []);
  assert.deepEqual(mssqlPrintedForms('a\tb"c/d<&>'), ['a b"c/d<&>', 'a\\tb\\"c/d<&>', 'a\\tb\\"c\\/d<&>', 'a\tb&quot;c/d&lt;&amp;&gt;']);
});

test('a command of sqlcmd at the start is refused, whatever the rules say', () => {
  const open = { allow: ['...', 'exit ...', 'go', ': r x'], readOnly: false };
  for (const [statement, command] of [
    [':r /etc/passwd', ':'], [' :out x', ':'], ['!! ls', '!!'], ['exit (select 1)', 'exit'], ['QUIT', 'quit'], ['GO', 'go'], ['reset', 'reset'], ['ed', 'ed'], ['on error ignore', 'on error'],
  ]) {
    const decision = mssql.decide(one(open), statement);
    assert.equal(decision.allowed, false, statement);
    assert.equal(decision.reason, `"${command}" is a command of sqlcmd, not SQL`, statement);
    assert.equal(decision.short, 'client command', statement);
  }
  assert.equal(mssql.decide(one(open), 'select 1 go').allowed, true);
});

test('a read-only target takes texts that start with SELECT or WITH and hold no statement word', () => {
  assert.equal(allowed('select name from dbo.t').allowed, true);
  assert.equal(allowed('with x as (select 1 as a) select a from x', { allow: ['with ...'] }).allowed, true);
  assert.equal(allowed('select [open], [set] from dbo.t').allowed, true);
  assert.equal(allowed("select 'delete from t'").allowed, true);
  assert.equal(reason('delete from dbo.t'), '"delete" can change data or the schema, and this target is read-only');
  assert.equal(reason('exec sp_who'), '"exec" can change data or the schema, and this target is read-only');
  assert.equal(reason('sp_who'), '"sp_who" can change data or the schema, and this target is read-only');
  for (const statement of ['(select 1)', '((select 1)) union (select 2)', '(with x as (select 1 as a) select a from x)']) {
    assert.equal(allowed(statement, { allow: ['...'] }).allowed, true, statement);
  }
  assert.equal(reason('(select 1) drop table t'), '"drop" can start a second statement, and no rule of this target names it');
  assert.equal(reason('(delete from t)'), '"delete" can change data or the schema, and this target is read-only');
  assert.equal(reason('('), '"(" can change data or the schema, and this target is read-only');
  assert.equal(reason('( )'), '")" can change data or the schema, and this target is read-only');
  assert.equal(allowed('select id from t order by id offset 10 rows fetch next 5 rows only').allowed, true);
  assert.equal(reason('select next value for dbo.seq'), '"next" can change data or the schema, and this target is read-only');
  assert.equal(allowed('select next value for dbo.seq', { readOnly: false }).allowed, true);
  for (const word of TSQL_STATEMENT_WORDS) {
    const why = word === 'into' ? 'can change data or the schema, and this target is read-only' : 'can start a second statement, and no rule of this target names it';
    assert.equal(reason(`select 1 ${word} x`), `"${word}" ${why}`);
    assert.equal(mssqlWriting(readStatement(`select 1 ${word} x`, 'tsql')), word);
  }
  assert.equal(allowed('delete from dbo.t', { allow: ['delete ...'], readOnly: false }).allowed, true);
  assert.equal(allowed('delete from dbo.t', { allow: ['delete ...'] }).needs, 'set "readOnly": false on the target');
});

test('the block list and the words of the log', () => {
  const target = { allow: ['select ...'], block: ['select \\* from secret'] };
  assert.equal(allowed('select * from secret', target).allowed, false);
  const decision = allowed('select * from t', target);
  assert.deepEqual(decision.argv, ['select', '*', 'from', 't']);
  assert.deepEqual(mssql.wordPlaces('select * from t').words.length, 4);
  assert.equal(allowed('select 1 -- x', target).short, 'comment');
});

test('a rule that a read-only target stops gets a warning', () => {
  const warnings = mssql.ruleWarnings(one({ allow: ['select ...', 'delete from t'] }));
  assert.equal(warnings.length, 1);
  assert.match(warnings[0], /^allow\[1\]: /);
  assert.deepEqual(mssql.ruleWarnings(one({ allow: ['delete from t'], readOnly: false })), []);
});

test('the agent notes of a target speak of T-SQL', () => {
  const text = mssql.agentSection(one({}));
  assert.match(text, /Tool: `mssql_query`/);
  assert.ok(text.includes("- One line of T-SQL: no comments, a `;` only at the very end. Quote a string with `'...'` or `N'...'` and double a quote inside it; quote a name with `[...]` or `\"...\"`."), text);
  assert.equal(text.includes('no prefixed strings'), false);
  assert.ok(text.includes('- Read-only: a statement that changes data or the schema is refused.'), text);
  assert.ok(text.includes('- On this target a statement starts with SELECT or WITH and holds, outside quotes, no word that can begin a T-SQL statement, such as INSERT, EXEC, SET or FETCH; write a column of such a name as `[name]`.'), text);
  assert.equal(mssql.agentSection(one({ readOnly: false })).includes('On this target a statement starts'), false);
  assert.ok(text.includes('- A command of sqlcmd at the start of a statement (`:`, `!!`, GO, EXIT, QUIT, RESET, ED, ON ERROR) is refused.'), text);
  assert.ok(text.includes('- A result has no column names, and its columns are separated by the character U+001F.'), text);
});

test('a portforward gives an mssql target its host and port', () => {
  const inventory = validateInventory({
    portforwards: { ssh: [{ name: 'orders-route', to: 'db1.example.com:14330', host: 'bastion1' }] },
    targets: { mssql: [entry({ host: undefined, portforward: 'orders-route' })] },
  });
  assert.deepEqual([inventory.mssql[0].host, inventory.mssql[0].port], ['db1.example.com', 14330]);
});

test('the rule tester makes examples for an mssql target', () => {
  const target = {
    kind: 'mssql', name: 'orders', allow: ['select \\* from dbo.orders'], host: 'db1.example.com', port: 1433, database: 'orders', user: 'agent_ro', state: 'up',
  };
  const env = { KSPROXY_STATE_DIR: tempDir('ksproxy-mssql-rt-') };
  const answer = answerTest({
    id: 1, mode: 'examples', project: 'default', kind: 'mssql', name: 'orders', input: null, logged: null,
  }, { env, targetOf: () => ({ state: 'open', target }) });
  assert.deepEqual(answer.examples.allowed.map((example) => example.input), ['select * from dbo . orders']);
  assert.ok(answer.examples.refused.some((example) => example.input === 'drop table x'));
});

test('the web page reads an mssql command as SQL and names its test field Query', () => {
  assert.equal(testable('ms'), true);
  assert.equal(fieldOf('ms'), WORDS.inputs.query);
  assert.equal(prettyOf('select a from t where b = 1', 'ms').changed, true);
});

test('the web page leaves out the tls that is the default of the entry', () => {
  const shown = (extra) => fieldsOf({ kind: 'mssql', target: one(extra) }).map((field) => field.name);
  assert.deepEqual(shown({}), ['passwordEnv']);
  assert.deepEqual(shown({ caFile: '/etc/ca.pem' }), ['passwordEnv']);
  assert.deepEqual(shown({ tls: 'verify' }), ['passwordEnv', 'tls']);
});

test('a certificate that does not verify, which sqlcmd says on its standard output, skips the target and fails the doctor check', async () => {
  const target = one({ host: 'bad-cert.example.com', tls: 'verify' });
  const said = [];
  const way = 'the certificate was checked against the system\'s CAs and the "host" of this target; name the CA that signed it in "caFile", or set "tls" to "require" to skip the check';
  assert.deepEqual(await mssql.open(target, ctxOf(world(), said), 'linux'), { ok: false, error: 'the server\'s TLS certificate did not verify' });
  assert.deepEqual(said, [way]);
  assert.deepEqual(await mssql.doctor({ target }, ctxOf(world()), 'linux'), { ok: false, detail: 'the server\'s TLS certificate did not verify', wayOut: way });
});

test('the doctor check shows the first line that a failed sqlcmd printed, without the password or a user from a variable', async () => {
  const checked = async (target, more = {}) => mssql.doctor({ target }, { ...ctxOf(world()), ...more });
  assert.deepEqual(await checked(one({ host: 'refused.example.com' })), { ok: false, detail: "authentication failed; mssql: Login failed for user 'agent_ro'. (18456)" });
  const named = one({ host: 'echo.example.com', user: undefined, userEnv: 'ORDERS_DB_USER' });
  const said = await checked(named, { secrets: { ...secrets, ORDERS_DB_USER: 'agent_hidden' } });
  assert.equal(said.detail, `mssql exited with code 1; Sqlcmd: Error: [hidden] [31m [hidden] ${'x'.repeat(400)}`.slice(0, 'mssql exited with code 1; '.length + 200));
});

test('a server that demands encryption skips a target without TLS and says which tls to set', async () => {
  const target = one({ host: 'forced.example.com' });
  const way = 'set "tls" to "require", or to "verify" with "caFile"';
  const said = [];
  assert.deepEqual(await mssql.open(target, ctxOf(world(), said), 'linux'), { ok: false, error: 'the server demands encryption' });
  assert.deepEqual(said, [way]);
  assert.deepEqual(await mssql.doctor({ target }, ctxOf(world()), 'linux'), { ok: false, detail: 'the server demands encryption', wayOut: way });
  assert.equal((await mssql.open(one({ host: 'forced.example.com', tls: 'require' }), ctxOf(world()))).ok, true);
});

// macWayOut replaces pieces of texts, one of them of src/kinds/engines/sql-service.js: a new word there would leave
// "caFile", which macOS cannot have, in the way out, with no error.
test('on macOS the way out names the keychain or no file, never caFile', async () => {
  for (const [host, tls, way] of [
    ['bad-cert.example.com', 'verify', 'the certificate was checked against the system\'s CAs and the "host" of this target; add the CA that signed it to the keychain, or set "tls" to "require" to skip the check'],
    ['forced.example.com', undefined, 'set "tls" to "require", or to "verify"'],
  ]) {
    const target = one(tls === undefined ? { host } : { host, tls });
    const said = [];
    await mssql.open(target, ctxOf(world(), said), 'darwin');
    assert.deepEqual(said, [way]);
    assert.equal((await mssql.doctor({ target }, ctxOf(world()), 'darwin')).wayOut, way);
  }
});

test('the same words are no demand of encryption when the target has TLS', () => {
  const out = { exitCode: 1, stdout: 'TLS Handshake failed: cannot read handshake packet: EOF\n', stderr: '' };
  assert.equal(sqlcmdFailure(out, { tls: 'require' }), null);
  const reset = { ...out, stdout: 'TLS Handshake failed: cannot read handshake packet: read tcp 192.0.2.1:5->192.0.2.2:1433: read: connection reset by peer\n' };
  assert.equal(sqlcmdFailure(reset, { tls: 'off' }).error, 'the server demands encryption');
  assert.equal(sqlcmdFailure(out, { tls: 'off' }).error, 'the server demands encryption');
  assert.equal(sqlcmdFailure({ ...out, stdout: 'other\n' }, { tls: 'off' }), null);
});

const rw = (rule, statement) => mssql.decide(one({ allow: Array.isArray(rule) ? rule : [rule], readOnly: false }), statement);
const second = (word) => ({ reason: `"${word}" can start a second statement, and no rule of this target names it`, short: 'second statement' });
const runs = (rule, ...statements) => {
  for (const statement of statements) assert.equal(rw(rule, statement).allowed, true, `${rule} | ${statement}: ${rw(rule, statement).reason}`);
};
const refusedFor = (rule, word, ...statements) => {
  for (const statement of statements) {
    const { allowed: passed, reason: why, short } = rw(rule, statement);
    assert.deepEqual([passed, why, short], [false, second(word).reason, second(word).short], `${rule} | ${statement}`);
  }
};

test('a statement word after the first passes only when a rule writes it out, on every target', () => {
  refusedFor('select ...', 'drop', 'select 1 drop table t', 'select * from t where a = 1 drop table t', '(select 1) drop table t', 'select 1. drop table t');
  refusedFor('select \\* from t ...', 'delete', 'select * from t delete from t');
  refusedFor('...', 'exec', 'select 1 exec sp_who');
  refusedFor('regex(select .*)', 'drop', 'select 1 drop table t');
  refusedFor('select ...', 'end conversation', "select 1 end conversation '1'");
  refusedFor('select ...', '{ call', 'select 1 {call p}');
  runs('select 1 drop table t', 'select 1 drop table t');
  runs('select 1 drop ...', 'select 1 drop table t');
  runs("select 1 end conversation *", "select 1 end conversation '1'");
  refusedFor('select 1 drop ...', 'exec', 'select 1 drop table t exec p');
  // A second SELECT and a label are not statement words.
  runs('select ...', 'select 1 select 2', 'select a from t union select b from u', 'select next value for dbo.seq');
});

test('a literal rule or a * value never holds a second statement', () => {
  for (const rule of ['select *', 'select \\* from t where a = *']) {
    for (const statement of ['select 1 drop table t', 'select * from t where a = 1 drop table t']) {
      assert.equal(rw(rule, statement).allowed, false, `${rule} | ${statement}`);
    }
  }
});

test('the words that belong to the first statement pass under an open rule', () => {
  runs('update ...', 'update t set a = 1', 'update top (5) dbo.t set a = 1, b = 2 where c = 3', 'update t set a = 1 output inserted.a into @log where b = 2', 'update t with (rowlock) set a = 1');
  runs('insert ...', 'insert into t values (1)', 'insert top (5) into t select * from u', 'insert into t (a) output inserted.a into @log values (1)', 'insert t values (1)', 'insert into t default values', 'insert into t select a from u');
  runs('delete ...', 'delete from t where a = 1', 'delete from t output deleted.a into @log where a = 1');
  runs('merge ...', 'merge into t using u on t.a = u.a when matched then update set t.b = u.b when not matched then insert (a) values (u.a) output inserted.a into @log', 'merge t using u on t.a = u.a when matched then delete');
  runs('select ...', 'select (select 1) into x', 'select * into dbo.copy from t', 'select a into #x from t order by a offset 1 rows fetch next 1 rows only', 'select case when a = 1 then 2 end from t');
  runs('with ...', 'with x as (select 1 as a) select a from x', 'with x as (select 1 as a), y (b) as (select a from x) update t set a = 1', 'with x as (select 1 as a) delete from x', 'with x as (select 1 as a) insert into t select a from x', 'with x as (select 1 as a) merge into t using x on t.a = x.a when matched then update set t.a = 1', "with xmlnamespaces ('u' as n) select 1 as a");
  runs('create ...', 'create table t (a int references u (a) on delete cascade on update set null)', 'create table t (a int, b int references u on delete set default)');
  runs('alter ...', 'alter table t with check add constraint c check (a > 0)', 'alter table t with nocheck add c int', 'alter table dbo.t add c int', 'alter table t drop column c', 'alter table [dbo].[t] alter column c int', 'alter table t enable trigger x', 'alter table t disable trigger all', 'alter database d set recovery simple');
  runs('grant ...', 'grant select, insert, update, delete on dbo.t to u', 'grant execute on dbo.p to u', 'grant create table to u');
  runs('revoke ...', 'revoke grant option for select on dbo.t from u', 'revoke insert from u');
  runs('deny ...', 'deny delete, alter on dbo.t to u');
});

test('only those places are exempt: the same word anywhere else is a second statement', () => {
  refusedFor('update ...', 'set', 'update t set a = 1 set nocount on');
  refusedFor('update ...', 'into', 'update t set a = 1 into x');
  refusedFor('update ...', 'delete', 'update t set a = 1 delete from t');
  refusedFor('insert ...', 'exec', 'insert into t default values exec p', 'insert into t select 1 exec p');
  // EXEC runs any procedure and any text, so a rule writes it out, after INSERT too.
  refusedFor('insert ...', 'exec', "insert into t exec ('drop table x')", 'insert into t exec dbo.p 1', 'insert into t values (1) exec p', 'insert into t exec p');
  refusedFor('insert into dbo . t ...', 'exec', "insert into dbo.t exec('drop table x')");
  refusedFor('insert ...', 'execute', 'insert into t execute dbo.p');
  runs('insert into t exec dbo . p', 'insert into t exec dbo.p');
  refusedFor('insert ...', 'into', 'insert into t values (1) into u');
  refusedFor('delete ...', 'drop', 'delete from t drop table t');
  refusedFor('merge ...', 'delete', 'merge into t using u on t.a = u.a when matched then update set t.a = 1 delete from t');
  refusedFor('select ...', 'into', 'select 1 into a into b', 'select 1 select * into x from t');
  refusedFor('...', 'into', '(select 1) select * into x from t');
  runs('...', '(select 1 as a into x)');
  refusedFor('update ...', 'into', 'update t set a = 1 output inserted.a select * into x from u');
  refusedFor('with ...', 'drop', 'with x as (select 1 as a) drop table t');
  refusedFor('with ...', 'into', 'with x as (select 1 as a) select a from x select 1 into y');
  refusedFor('with ...', 'delete', 'with x as (select 1 as a) select a from x delete from t', 'with x as (select 1 as a) update t set a = 1 delete from t');
  refusedFor('create ...', 'drop', 'create table t (a int) drop table u', 'create view v as select 1 drop table t');
  refusedFor('create ...', 'set', 'create procedure p as set nocount on', 'create database d set recovery simple');
  refusedFor('alter ...', 'drop', 'alter table t add c int drop table u', 'alter table t rebuild drop table u');
  // A bracket that is never closed ends nothing early.
  refusedFor('with ...', 'drop', 'with x as (select 1 drop table t');
  refusedFor('grant ...', 'drop', 'grant select on t to u drop table t');
  refusedFor('begin ...', 'update', 'begin tran update t set a = 1 commit');
  refusedFor('if ...', 'drop', 'if 1 = 1 drop table t');
});

test('the words of an option hint are no statement, on a read-only target too', () => {
  for (const statement of ["select 1 option (use hint ('X'))", "select 1 option (maxdop 1, use hint ('X', 'Y'))", "select 1 option (use plan n'<x/>')", "select 1 option (use hint ('X'), use hint ('Y'))"]) {
    runs('select ...', statement);
    assert.equal(allowed(statement).allowed, true, statement);
  }
  refusedFor('select ...', 'use', 'select 1 use master', "select 1 option (use hint ('X')) use master", 'select 1 use hint', 'select f (use plan) from t', 'select 1 option (use master)');
});

test('no rule gets a warning for the second statement', () => {
  assert.deepEqual(mssql.ruleWarnings(one({ allow: ['update t set a = *', 'select ...', 'insert into t exec p'], readOnly: false })), []);
});

test('each word of a first statement passes once and only at its place', () => {
  refusedFor('update ...', 'set', 'update t set a = 1 set identity_insert t on');
  refusedFor('merge ...', 'delete', 'merge into t using u on t.a = u.a when matched and case when t.b = 1 then delete end = 1 then update set t.b = 2;');
  refusedFor('merge ...', 'update', 'merge into t using (select case when 1 = 1 then update end as a) as u on t.a = u.a when matched then delete;');
  runs('merge ...', 'merge into t using u on t.a = u.a when matched and case when u.b = 1 then 2 else 3 end = 2 then delete;', 'merge into t using u on t.a = u.a when matched then update set t.b = case when u.b = 1 then 2 end;');
  refusedFor('alter ...', 'drop', 'alter table t add c int drop table u');
  runs('alter ...', 'alter table t drop column c');
  refusedFor('grant ...', 'drop', 'grant select on t to u drop table x', 'grant select drop table x to u');
  runs('grant ...', 'grant kill database connection to u', 'grant receive on q to u', 'grant backup database to u');
});

test('a run that ended with another code than 0 did not pass, also when its last line is the marker', async () => {
  const { newMarker, passed } = await import('../src/kinds/mssql/marker.js');
  const marker = newMarker();
  assert.equal(passed({ exitCode: 0, stdout: `${marker}\n` }), true);
  assert.equal(passed({ exitCode: 1, stdout: `${marker}\n` }), false);
});

test('a failed doctor check where sqlcmd printed nothing says the verdict alone, and every place of a secret is hidden', async () => {
  const checked = (host) => mssql.doctor({ target: one({ host }) }, ctxOf(world()));
  assert.deepEqual(await checked('silent.example.com'), { ok: false, detail: 'mssql exited with code 1' });
  assert.equal((await checked('twice.example.com')).detail, 'mssql exited with code 1; [hidden] and [hidden]');
});

test('on a read-only target no other first word than SELECT and WITH passes, VALUES neither', () => {
  for (const statement of ['values (1)', 'table t', '( values (1) )']) {
    assert.equal(allowed(statement, { allow: ['...'] }).allowed, false, statement);
  }
});

test('SQLCMDPASSWORD is the only variable of sqlcmd that holds the password', async () => {
  const got = await seen(one({}), 'select 1');
  assert.deepEqual(Object.keys(got.env).filter((key) => got.env[key].includes(PASSWORD)), ['SQLCMDPASSWORD']);
});

test('a connection reset in the handshake is the same demand of encryption', async () => {
  assert.deepEqual(await mssql.open(one({ host: 'reset.example.com' }), ctxOf(world())), { ok: false, error: 'the server demands encryption' });
});

test('a server without encryption skips a target with tls require or verify', async () => {
  for (const tls of ['require', 'verify']) {
    const target = one({ host: 'plain.example.com', tls });
    const way = `"tls" is "${tls}", which needs TLS`;
    const said = [];
    assert.deepEqual(await mssql.open(target, ctxOf(world(), said)), { ok: false, error: 'the server does not offer TLS' });
    assert.deepEqual(said, [way]);
    assert.deepEqual(await mssql.doctor({ target }, ctxOf(world())), { ok: false, detail: 'the server does not offer TLS', wayOut: way });
  }
  assert.equal((await mssql.open(one({ host: 'plain.example.com' }), ctxOf(world()))).ok, true);
});

test('IF EXISTS right after DROP and its object, or after DROP COLUMN or CONSTRAINT, is part of that statement', () => {
  runs('drop ...', 'drop table if exists t', 'drop view if exists dbo.v', 'drop procedure if exists p', 'drop external table if exists t', 'drop index if exists ix on t');
  runs('alter ...', 'alter table t drop column if exists c', 'alter table t drop constraint if exists k');
  refusedFor('drop ...', 'drop', 'drop table if exists t drop table u');
  refusedFor('drop ...', 'if', 'drop table t if exists (select 1) select 2', 'drop table if exists t if exists (select 1) select 2', 'drop table t if 1 = 1 select 1');
  refusedFor('alter ...', 'if', 'alter table t add c int if exists (select 1) select 2', 'alter table t drop column c if exists (select 1) select 2');
  refusedFor('select ...', 'if', 'select 1 if exists (select 1) select 2');
});

test('a second SET is not that of UPDATE STATISTICS or of ALTER DATABASE', () => {
  refusedFor('update ...', 'set', 'update statistics dbo.u set context_info 0x99', 'update statistics dbo.u with fullscan set context_info 0x99');
  runs('update ...', 'update statistics dbo.u');
  runs('alter database ...', 'alter database d set recovery simple', 'alter database current set recovery simple', 'alter database scoped configuration set maxdop = 1', 'alter database scoped configuration for secondary set maxdop = 1', 'alter database scoped configuration clear procedure_cache');
  refusedFor('alter database ...', 'set', 'alter database scoped configuration clear procedure_cache set context_info 0x99', 'alter database d collate latin1_general_bin set context_info 0x99');
});

test('only INTO is exempt right after INSERT or MERGE', () => {
  refusedFor('insert ...', 'openquery', "insert openquery (srv, 'select a from t') values (1)", "insert top (1) openquery (srv, 'q') values (1)");
  refusedFor('insert ...', 'openrowset', "insert openrowset ('p', 's', 'q') values (1)");
});

test('MERGE right before JOIN is a join hint, on a read-only target too', () => {
  for (const statement of ['select * from a inner merge join b on a.x = b.x', 'select * from a left merge join b on a.x = b.x', 'select * from a join b on a.x = b.x option (merge join)']) {
    runs('select ...', statement);
    assert.equal(allowed(statement).allowed, true, statement);
  }
  refusedFor('select ...', 'merge', 'select * from a inner merge join b on a.x = b.x merge into c using d on 1 = 1 when matched then delete;');
  refusedFor('select ...', 'drop', 'select * from a option (merge join) drop table t');
});

test('more words that belong to an ALTER or CREATE, each with a second statement behind it that is refused', () => {
  for (const [rule, statement] of [
    ['alter ...', 'alter role r add member u'],
    ['alter ...', 'alter role r drop member u'],
    ['alter ...', 'alter server role r add member u'],
    ['alter ...', 'alter table shop..t add c int'],
    ['alter ...', 'alter table t set (system_versioning = off)'],
    ['alter ...', 'alter table t alter column a add persisted'],
    ['alter ...', 'alter table t alter column a drop persisted'],
    ['alter ...', 'alter table t alter column a add rowguidcol'],
    ['alter ...', 'alter table t alter column a drop not for replication'],
    ['alter ...', 'alter table t alter column a add sparse'],
    ['alter ...', "alter table t alter column a add masked with (function = 'default()')"],
    ['alter ...', 'alter table t alter column a drop hidden'],
    ['create ...', 'create or alter view v as select 1 as a'],
    ['create ...', 'create or alter procedure p as select 1'],
    ['create ...', 'create or alter function f () returns int as return 1'],
    ['create ...', 'create or alter trigger tr on t after update as select 1'],
  ]) {
    // A RETURN in a body and the UPDATE of AFTER UPDATE are words of the module, which a rule writes out (below).
    if (statement.includes(' as return ') || statement.includes('after update')) continue;
    runs(rule, statement);
    refusedFor(rule, 'drop', `${statement} drop table u`);
  }
  // The body of a trigger or a procedure, and a backup, are written out by the rule.
  refusedFor('create ...', 'insert', 'create trigger tr on t after insert as select 1');
  refusedFor('create ...', 'set', 'create procedure p as set nocount on');
  refusedFor('create ...', 'return', 'create or alter function f () returns int as return 1');
  refusedFor('create ...', 'update', 'create or alter trigger tr on t after update as select 1');
  refusedFor('alter ...', 'set', 'alter table t rebuild set context_info 0x99', 'alter table t set context_info 0x99');
  refusedFor('alter ...', 'add', 'alter role r rename to s add member u', 'alter table t alter column a int add persisted');
});

test('a DELETE or a SET away from its place is refused', () => {
  refusedFor('create ...', 'delete', 'create table n (a int) delete from t');
  refusedFor('merge ...', 'set', 'merge into t using u on t.a = u.a when matched then delete set context_info 0x99');
});

// On macOS sqlcmd reads no CA file: it trusts the keychain. So each hook takes the platform, as the folder code does.
const MAC_CA = '"caFile" does not work for mssql on macOS: sqlcmd trusts the CAs of the keychain there; add the CA to the keychain and leave out "caFile"';

test('on macOS a target with caFile is not opened, and the doctor check, validate and check say the same', async () => {
  const env = world();
  const target = one({ caFile: '/etc/ca.pem' });
  assert.deepEqual(await mssql.open(target, ctxOf(env), 'darwin'), { ok: false, error: MAC_CA });
  assert.deepEqual(await mssql.doctor({ target }, ctxOf(env), 'darwin'), { ok: false, detail: MAC_CA });
  assert.equal(mssql.valueProblem(target, secrets, { tunnel: false }, 'darwin'), MAC_CA);
  assert.deepEqual(mssql.forCheck(target, {}, 'darwin'), { refusal: MAC_CA });
  assert.equal(fs.existsSync(workRoot(env)) ? fs.readdirSync(workRoot(env)).length : 0, 0);
});

test('on macOS tls verify without caFile and tls require stay as they are, and on Linux a caFile works', async () => {
  for (const extra of [{ tls: 'verify' }, { tls: 'require' }, {}]) {
    const target = one(extra);
    assert.equal((await mssql.open(target, ctxOf(world()), 'darwin')).ok, true);
    assert.equal((await mssql.doctor({ target }, ctxOf(world()), 'darwin')).ok, true);
    assert.equal(mssql.valueProblem(target, secrets, { tunnel: false }, 'darwin'), null);
    assert.deepEqual(mssql.forCheck(target, {}, 'darwin'), { target });
  }
  const target = one({ caFile: fileURLToPath(import.meta.url) });
  assert.equal((await mssql.open(target, ctxOf(world()), 'linux')).ok, true);
  assert.equal((await mssql.doctor({ target }, ctxOf(world()), 'linux')).ok, true);
  assert.equal(mssql.valueProblem(target, secrets, { tunnel: false }, 'linux'), null);
  assert.deepEqual(mssql.forCheck(target, {}, 'linux'), { target });
});

test('a target that names no user or password in its secrets keeps the problem of the shared kind for validate', () => {
  const target = one({ user: undefined, userEnv: 'ORDERS_DB_USER' });
  assert.match(mssql.valueProblem(target, { ...secrets, ORDERS_DB_USER: 'a b' }, { tunnel: false }, 'linux'), /^ORDERS_DB_USER: user: /);
});

test('without a platform the hooks take that of the process', async () => {
  const target = one({ caFile: fileURLToPath(import.meta.url) });
  assert.deepEqual(mssql.forCheck(target, {}), process.platform === 'darwin' ? { refusal: MAC_CA } : { target });
});

test('each condition of an exempt word is needed', () => {
  refusedFor('alter ...', 'drop', 'alter role r drop u');
  refusedFor('alter ...', 'add', 'alter table t alter column a add constraint k default 0');
  refusedFor('alter ...', 'if', 'alter table t drop column if (select 1) select 2');
  refusedFor('create ...', 'alter', 'create or alter table t (a int)');
  refusedFor('drop ...', 'if', 'drop table if (select 1) select 2', 'drop if exists (select 1) select 2');
});

test('IF EXISTS passes only right after the one phrase that names the kind of object', () => {
  refusedFor('drop ...', 'if', 'drop table data if exists (select 1) select 2', 'drop view source if exists (select 1) select 2', 'drop data if exists (select 1) select 2');
  runs('drop ...', 'drop external data source if exists s', 'drop external file format if exists f', 'drop security policy if exists p', 'drop partition scheme if exists s', 'drop partition function if exists f', 'drop xml schema collection if exists c', 'drop external table if exists t');
});

// sqlcmd does not get the extra CAs on macOS, so nothing there may name them.
test('on macOS the bundle of the extra CAs is left out: of the opening line, of open and of the doctor check', async () => {
  const target = one({ tls: 'verify' });
  const ctx = () => ({ ...ctxOf(world()), extraCaBundle: '/tmp/bundle.pem' });
  const line = 'agent_ro@db1.example.com:1433/orders, read-only, TLS verify';
  assert.equal(mssql.openingMessage(target, ctx(), 'darwin'), line);
  assert.equal(mssql.openingMessage(target, ctx(), 'linux'), `${line} with the extra CAs`);
  assert.equal(mssql.openingMessage(target, undefined, 'linux'), line);
  assert.equal((await mssql.open(target, ctx(), 'darwin')).extras.caBundle, undefined);
  assert.equal((await mssql.open(target, ctx(), 'linux')).extras.caBundle, '/tmp/bundle.pem');
  const bad = one({ tls: 'verify', host: 'bad-cert' });
  const opened = { target: bad, program: (await mssql.open(target, ctx(), 'darwin')).extras.program };
  assert.doesNotMatch((await mssql.doctor(opened, ctx(), 'darwin')).wayOut, /extra CAs/);
  assert.match((await mssql.doctor(opened, ctx(), 'linux')).wayOut, /extra CAs/);
  assert.equal(mssql.openingMessage(target, ctx()).endsWith('with the extra CAs'), process.platform !== 'darwin');
});

test('on macOS a way out names the keychain or "verify" alone, never caFile', async () => {
  const cases = [
    [one({ tls: 'verify', host: 'bad-cert' }), 'the server\'s TLS certificate did not verify', 'the certificate was checked against the system\'s CAs and the "host" of this target; add the CA that signed it to the keychain, or set "tls" to "require" to skip the check'],
    [one({ host: 'forced.example.com' }), 'the server demands encryption', 'set "tls" to "require", or to "verify"'],
  ];
  for (const [target, error, wayOut] of cases) {
    const said = [];
    assert.deepEqual(await mssql.open(target, ctxOf(world(), said), 'darwin'), { ok: false, error });
    assert.deepEqual(said, [wayOut]);
    assert.deepEqual(await mssql.doctor({ target }, ctxOf(world()), 'darwin'), { ok: false, detail: error, wayOut });
  }
});
