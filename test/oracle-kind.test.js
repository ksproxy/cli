import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import tls from 'node:tls';
import { marked } from '../src/rules/allowlist.js';
import { validateInventory } from '../src/inventory/inventory.js';
import { workRoot } from '../src/kinds/engines/command.js';
import oracle, {
  oracleCleanStdout, oracleInvocation, oraclePassed, oracleProgramEnv,
} from '../src/kinds/oracle/index.js';
import { selfSigned } from './fixtures/self-signed.js';
import { tempDir } from './temp.js';

const PASSWORD = "Pa ss'w$rd";
const MARK = `ksproxy-done-${'0123456789abcdef'.repeat(2)}`;

// A stand-in for sqlplus, written by the test: it reads its standard input and answers as sqlplus does. A statement that
// holds fail ends with exit code 1 and an ORA- error, one that holds sp2 prints an SP2- error and goes on, one that
// holds echo prints what it got as one quoted CSV value.
const STAND_IN = `#!${process.execPath}
const fs = require('node:fs');
const path = require('node:path');
const input = fs.readFileSync(0, 'utf8');
const lines = input.split('\\n');
const statement = lines[lines.length - 4];
const mark = lines[lines.length - 3].slice('PROMPT '.length);
const seen = {
  argv: process.argv.slice(2), input, cwd: process.cwd(), env: process.env,
  files: fs.readdirSync('.').sort().map((name) => ({ name, mode: fs.statSync(name).mode & 0o777, text: fs.readFileSync(name, 'utf8') })),
};
if (statement.includes('fail')) {
  process.stdout.write('ERROR:\\nORA-01017: invalid credential or not authorized; logon denied\\n');
  process.exit(1);
}
// The character set of the database, by the host of the CONNECT line: we8.example.com has an old one, fails.example.com
// does not answer, any other has AL32UTF8.
const connect = lines.find((line) => line.startsWith('CONNECT '));
if (statement.includes('nls_database_parameters')) {
  if (connect.includes('//fails.')) process.exit(1);
  const old = connect.includes('//we8.');
  process.stdout.write('"HEADER"\\n"CS' + (old ? 'WE8MSWIN1252' : 'AL32UTF8') + '"\\n' + (old ? '"Q697"\\n"Q65287"\\n"Q119070"\\n' : ''));
} else if (statement.includes('v$version')) process.stdout.write('"BANNER"\\n"Oracle AI Database 26ai Free Release 23.26.4.0.0"\\n\\n');
else if (statement.includes('sp2')) process.stdout.write('SP2-0158: unknown SET option "sp2"\\n');
else process.stdout.write('\\n"SEEN"\\n"' + JSON.stringify(seen).replaceAll('"', '""') + '"\\n\\n');
process.stdout.write(mark + '\\n');
`;

function standIn() {
  const file = path.join(tempDir('ks-sqlplus-'), 'sqlplus');
  fs.writeFileSync(file, STAND_IN, { mode: 0o700 });
  return file;
}

function world(extra = {}) {
  const dir = tempDir('ks-oracle-');
  return {
    PATH: process.env.PATH, HOME: dir, KSPROXY_STATE_DIR: path.join(dir, 'st'), KSPROXY_CONFIG_DIR: path.join(dir, 'cfg'), ...extra,
  };
}

const entry = (extra = {}) => ({
  name: 'erp-db', host: 'db1.example.com', service: 'ERPPDB1', user: 'agent_ro', passwordEnv: 'ERP_PW', allow: ['select ...'], ...extra,
});
const one = (extra = {}) => validateInventory({ oracle: [entry(extra)] }).oracle[0];
const ctxOf = (env, said = [], password = PASSWORD) => ({
  env, secrets: { ERP_PW: password }, signal: new AbortController().signal, say: (text) => said.push(text), timeoutMs: 20000, maxBytes: 65536,
});
const seenIn = (stdout) => JSON.parse(stdout.slice(stdout.indexOf('\n"{') + 2, stdout.lastIndexOf('"')).replaceAll('""', '"'));

const SETTINGS = [
  'SET DEFINE OFF', 'SET CMDSEP OFF', 'SET SQLTERMINATOR ";"', 'SET MARKUP CSV ON QUOTE ON', 'SET NUMWIDTH 50', 'SET NUMFORMAT TM9', 'SET LONG 32000',
  'SET LONGCHUNKSIZE 32000', 'SET TAB OFF', 'SET PAGESIZE 0', 'SET TRIMOUT ON', 'SET FEEDBACK 6',
];
const script = (statement, { readOnly = true, at = 'db1.example.com:1521', mark }) => [
  'WHENEVER SQLERROR EXIT FAILURE ROLLBACK',
  'WHENEVER OSERROR EXIT FAILURE ROLLBACK',
  ...SETTINGS,
  `CONNECT agent_ro/"${PASSWORD}"@//${at}/ERPPDB1:dedicated`,
  ...SETTINGS,
  ...(readOnly ? ['SET FEEDBACK OFF', 'SET TRANSACTION READ ONLY;', 'SET FEEDBACK 6'] : []),
  statement,
  `PROMPT ${mark}`,
  readOnly ? 'EXIT ROLLBACK' : 'EXIT COMMIT',
  '',
].join('\n');

test('an oracle entry has a service, port 1521 and the usual fields', () => {
  assert.deepEqual(one(), {
    kind: 'oracle', name: 'erp-db', host: 'db1.example.com', port: 1521, service: 'ERPPDB1', user: 'agent_ro', passwordEnv: 'ERP_PW',
    readOnly: true, tls: 'off', caFile: null, description: '', allow: ['select ...'], block: [],
  });
  assert.equal(one({ service: 'free.db1.example.com' }).service, 'free.db1.example.com');
  for (const service of [undefined, '', '-x', '.x', 'a/b', 'a:b', 'a b', 'a'.repeat(129)]) {
    assert.throws(() => one({ service }), { message: 'oracle "erp-db": service: must be 1 to 128 letters, digits, "_", "-" and ".", starting with a letter or a digit' }, String(service));
  }
  assert.throws(() => one({ database: 'x' }), /unknown field "database"/);
  assert.throws(() => one({ walletFolder: '/w' }), /unknown field "walletFolder"/);
});

test('tls: left out is plain, require is encrypted without a check, verify is checked and the default with a caFile', () => {
  assert.equal(one().tls, 'off');
  assert.equal(one({ tls: 'require' }).tls, 'require');
  assert.equal(one({ tls: 'verify' }).tls, 'verify');
  assert.deepEqual([one({ caFile: '/etc/ca.pem' }).tls, one({ caFile: '/etc/ca.pem' }).caFile], ['verify', '/etc/ca.pem']);
  for (const tls of ['prefer', 'off', true]) {
    assert.throws(() => one({ tls }), { message: 'oracle "erp-db": tls: must be "verify" or "require"' }, String(tls));
  }
  assert.throws(() => one({ tls: 'require', caFile: '/etc/ca.pem' }), /caFile: is used only with "tls": "verify"/);
  assert.deepEqual(oracle.secretFiles([one({ caFile: '/etc/ca.pem' }), one()]), ['/etc/ca.pem']);
  assert.equal(oracle.openingMessage(one({ caFile: '/etc/ca.pem' })), 'agent_ro@db1.example.com:1521/ERPPDB1, read-only, TLS verify with caFile');
});

test('with tls the client connects to the relay of the run, without TLS, also when a tunnel is there', () => {
  const made = oracleInvocation(one({ tls: 'verify' }), 'select 1', { password: PASSWORD, tunnel: { host: '127.0.0.1', port: 1 }, relay: { host: '127.0.0.1', port: 5000 } });
  assert.ok(made.input.includes('@//127.0.0.1:5000/ERPPDB1:dedicated\n'), made.input);
});

test('a target with tls makes the TLS connection itself: a server that does not verify stops it before sqlplus starts', async (t) => {
  const { cert, key } = selfSigned('db1.example.com');
  const server = tls.createServer({ cert, key }, (socket) => socket.on('error', () => {}));
  server.on('tlsClientError', () => {});
  await new Promise((resolve) => { server.listen(0, '127.0.0.1', resolve); });
  t.after(() => server.close());
  const { port } = server.address();
  const env = world({ KSPROXY_SQLPLUS: standIn() });
  const said = [];
  const target = one({ host: '127.0.0.1', port, tls: 'verify' });
  assert.deepEqual(await oracle.open(target, ctxOf(env, said)), { ok: false, error: 'the server\'s TLS certificate did not verify' });
  assert.match(said[0], /set "tls" to "require" to skip the check/);
  const result = await oracle.perform({ ...one({ host: '127.0.0.1', port, tls: 'require' }), program: env.KSPROXY_SQLPLUS }, {}, { ...ctxOf(env), input: 'select 1 from dual' });
  assert.equal(result.exitCode, 0, result.stderr);
  assert.match(seenIn(result.stdout).input, /@\/\/127\.0\.0\.1:\d+\/ERPPDB1:dedicated/);
  assert.ok(!seenIn(result.stdout).input.includes(`:${port}/`), 'not the port of the server');
});

test('credentials take a user and a password, and no connection string', () => {
  const { user, ...rest } = entry();
  const target = validateInventory({ oracle: [{ ...rest, passwordEnv: undefined, credentials: { user: { from: 'secret', key: 'ERP_USER' }, password: { from: 'secret', key: 'ERP_PW' } } }] }).oracle[0];
  assert.equal(target.userEnv, 'secret ERP_USER');
  assert.throws(() => one({ uriEnv: 'ERP_URI' }), /unknown field "uriEnv"/);
});

test('the opening line names the target and the mode', () => {
  assert.equal(oracle.openingMessage(one()), 'agent_ro@db1.example.com:1521/ERPPDB1, read-only');
  assert.equal(oracle.openingMessage(one({ readOnly: false })), 'agent_ro@db1.example.com:1521/ERPPDB1, read-write');
});

test('the program is sqlplus, or the one in KSPROXY_SQLPLUS', async () => {
  const env = world();
  assert.deepEqual(await oracle.open(one(), ctxOf({ ...env, PATH: '/nonexistent' })), { ok: false, error: 'program sqlplus was not found on PATH' });
  const program = standIn();
  const opened = await oracle.open(one(), ctxOf({ ...env, KSPROXY_SQLPLUS: program }));
  assert.deepEqual(opened, { ok: true, extras: { program, server: 'oracle', kept: { characterSet: 'AL32UTF8', quotes: [] } } });
});

test('the client runs with fixed options, and the login and the statement go on its standard input', async () => {
  const env = world({ SQLPATH: '/x', ORACLE_PATH: '/y', TWO_TASK: 'z', ORACLE_HOME: '/o' });
  const program = standIn();
  const result = await oracle.perform({ ...one(), program }, { allowed: true }, { ...ctxOf(env), input: '  select 1 from dual ;  ' });
  assert.equal(result.exitCode, 0, result.stdout);
  const seen = seenIn(result.stdout);
  assert.deepEqual(seen.argv, ['-S', '-L', '-R', '3', '/nolog']);
  const mark = /PROMPT (ksproxy-done-[0-9a-f]{32})\n/.exec(seen.input)[1];
  assert.equal(seen.input, script('select 1 from dual;', { mark }));
  assert.ok(!result.stdout.includes('ksproxy-done-" '));
  assert.ok(!result.stdout.trimEnd().endsWith(mark), 'the mark is cut from the output');
  assert.ok(result.stdout.startsWith('"SEEN"\n'), 'no blank lines at the start');
  const real = fs.realpathSync(path.dirname(program));
  assert.equal(seen.env[process.platform === 'darwin' ? 'DYLD_LIBRARY_PATH' : 'LD_LIBRARY_PATH'], real);
  assert.equal(seen.env.NLS_LANG, 'AMERICAN_AMERICA.AL32UTF8');
  for (const name of ['HOME', 'TMPDIR', 'TNS_ADMIN']) assert.equal(fs.existsSync(seen.env[name]), false, `${name} is the folder of the call`);
  assert.equal(fs.realpathSync(path.dirname(seen.env.HOME)), path.dirname(seen.cwd));
  for (const name of ['SQLPATH', 'ORACLE_PATH', 'TWO_TASK', 'ORACLE_HOME']) assert.equal(name in seen.env, false, name);
  assert.deepEqual(seen.files, [{ name: 'sqlnet.ora', mode: 0o600, text: 'NAMES.DIRECTORY_PATH=(EZCONNECT)\nDIAG_ADR_ENABLED=OFF\n' }]);
  assert.deepEqual(fs.readdirSync(workRoot(env)), []);
});

test('each run has a mark of its own', () => {
  const marks = [1, 2].map(() => /PROMPT (\S+)/.exec(oracleInvocation(one(), 'select 1', { password: PASSWORD }).input)[1]);
  assert.notEqual(marks[0], marks[1]);
});

test('a read-write target has no read-only line and commits; a tunnel changes only the address', () => {
  const made = oracleInvocation(one({ readOnly: false }), 'delete from t', { password: PASSWORD, tunnel: { host: '127.0.0.1', port: 4000 } });
  const mark = /PROMPT (\S+)/.exec(made.input)[1];
  assert.equal(made.input, script('delete from t;', { readOnly: false, at: '127.0.0.1:4000', mark }));
});

test('the folder of the libraries is in the variable of the system', () => {
  assert.deepEqual(oracleProgramEnv('/opt/ic', 'linux'), { LD_LIBRARY_PATH: '/opt/ic' });
  assert.deepEqual(oracleProgramEnv('/opt/ic', 'darwin'), { DYLD_LIBRARY_PATH: '/opt/ic' });
});

test('a run passed when the mark ends the output and no line outside a quoted value starts with SP2-', () => {
  const passed = (stdout, exitCode = 0) => oraclePassed({ exitCode, stdout, stderr: '' });
  assert.equal(passed(`\n"ID"\n"1"\n\n${MARK}\n`), true);
  assert.equal(passed(`${MARK}\r\n`), true);
  assert.equal(passed(`"A"\n"two\nSP2-0000: in a value"\n${MARK}\n`), true);
  assert.equal(passed(`"a""q\nSP2-1"\n${MARK}\n`), true);
  assert.equal(passed(`${MARK}\n`, 1), false);
  assert.equal(passed('"ID"\n"1"\n'), false);
  assert.equal(passed(''), false);
  assert.equal(passed(`${MARK}\n"1"\n`), false);
  assert.equal(passed(`SP2-0158: unknown SET option "x"\n${MARK}\n`), false);
  assert.equal(passed(`"A"\n"1"\nSP2-0027: Input is too long (> 4999 characters) - line ignored\n${MARK}\n`), false);
  assert.equal(passed(`"open\n${MARK}\n`), false);
});

test('the mark is cut from the output, and the blank lines at its start', () => {
  assert.equal(oracleCleanStdout(`\n\n"ID"\n"1"\n\n${MARK}\n`), '"ID"\n"1"\n\n');
  assert.equal(oracleCleanStdout(`${MARK}\n`), '');
  assert.equal(oracleCleanStdout('ERROR:\nORA-00904: bad\n'), 'ERROR:\nORA-00904: bad\n');
  assert.equal(oracleCleanStdout(`"${MARK}"\n"1"\n`), `"${MARK}"\n"1"\n`);
});

test('a run without the mark or with an SP2- error is a failed call', async () => {
  const program = standIn();
  const run = async (statement) => oracle.perform({ ...one({ allow: ['regex(.*)'] }), program }, { allowed: true }, { ...ctxOf(world()), input: statement });
  const sp2 = await run('select sp2 from dual');
  assert.deepEqual([sp2.exitCode, sp2.stdout], [1, 'SP2-0158: unknown SET option "sp2"\n']);
  const failed = await run('select fail from dual');
  assert.equal(failed.exitCode, 1);
  assert.match(failed.stdout, /ORA-01017/);
});

test('a password that sqlplus cannot take is refused when the target opens, and nothing runs', async () => {
  const env = world({ KSPROXY_SQLPLUS: '/nonexistent' });
  const program = standIn();
  for (const password of ['a"b', 'a\nb', 'a\rb', 'a\u0000b', 'x'.repeat(1025), 'é'.repeat(513)]) {
    const said = [];
    const opened = await oracle.open(one(), ctxOf({ ...env, KSPROXY_SQLPLUS: program }, said, password));
    assert.deepEqual(opened, { ok: false, error: 'sqlplus cannot take this password' }, JSON.stringify(password));
    assert.deepEqual(said, ['change the password of the user: sqlplus takes none with a double quote, a line end or a NUL, or over 1024 bytes']);
  }
  assert.equal((await oracle.open(one(), ctxOf({ ...env, KSPROXY_SQLPLUS: program }, [], 'x'.repeat(1024)))).ok, true);
});

test('the doctor check asks select 1 from dual, and names the ORA- code of a failure', async () => {
  const program = standIn();
  assert.deepEqual(await oracle.doctor({ target: one(), program }, ctxOf(world())), { ok: true, detail: 'select 1 from dual answered' });
  const bad = path.join(tempDir('ks-sqlplus-'), 'sqlplus');
  fs.writeFileSync(bad, `#!${process.execPath}\nprocess.stdout.write('ERROR:\\nORA-01017: invalid credential or not authorized; logon denied\\n'); process.exit(1);\n`, { mode: 0o700 });
  assert.deepEqual(await oracle.doctor({ target: one(), program: bad }, ctxOf(world())), { ok: false, detail: 'authentication failed; ORA-01017' });
  fs.writeFileSync(bad, `#!${process.execPath}\nprocess.exit(3);\n`, { mode: 0o700 });
  assert.deepEqual(await oracle.doctor({ target: one(), program: bad }, ctxOf(world())), { ok: false, detail: 'oracle exited with code 3' });
});

const decide = (statement, extra = {}) => oracle.decide(one({ allow: ['regex(.*)'], ...extra }), statement);
const refused = (statement, extra) => {
  const { allowed, short, reason } = decide(statement, extra);
  return allowed ? 'allowed' : `${short}: ${reason}`;
};

test('a first word that sqlplus keeps for itself is refused on every target, whatever the rules say', () => {
  for (const statement of ['host ls', 'describe t', 'set define on', 'connect a/b@c', 'spool /tmp/x', 'begin null', 'exit', 'start x', 'edit', 'prompt x', 'remark x']) {
    for (const readOnly of [true, false]) {
      const word = statement.split(' ')[0];
      if (word === 'begin') continue;
      assert.equal(refused(statement, { readOnly }), `client command: "${word}" does not start a statement that sqlplus sends to the database`, statement);
    }
  }
  assert.equal(decide('host ls', { allow: ['host ls'], readOnly: false }).allowed, false);
});

test('every start of a statement that sqlplus sends to the database passes on a read-write target', () => {
  for (const statement of [
    'select 1 from dual', 'with a as (select 1 b from dual) select b from a', '(select 1 from dual)', 'insert into t values (1)', 'commit', 'rollback',
    'set transaction read write', 'set role all', 'set constraint all deferred', 'set constraints all immediate', 'explain plan for select 1 from dual',
    'call p(1)', 'flashback table t to before drop', 'purge recyclebin', 'lock table t in share mode',
  ]) assert.equal(refused(statement, { readOnly: false }), 'allowed', statement);
});

test('a read-only target takes SELECT and WITH only, without FOR UPDATE and without an inline routine', () => {
  const writes = (word) => `read-only target: "${word}" can change data or the schema, and this target is read-only`;
  assert.equal(refused('select 1 from dual'), 'allowed');
  assert.equal(refused('WITH a AS (select 1 b from dual) select b from a'), 'allowed');
  for (const [statement, word] of [
    ['commit', 'commit'], ['delete from t', 'delete'], ['set role all', 'set'], ['explain plan for select 1 from dual', 'explain'], ['(select 1 from dual)', '('],
    ['select * from t for update', 'for update'], ['select * from t where a in (select a from u for update)', 'for update'],
    ['select * from (with function f return number is) select 1 from dual', 'with function'],
    ['select * from (with procedure p is) select 1 from dual', 'with procedure'],
  ]) assert.equal(refused(statement), writes(word), statement);
  assert.equal(decide('delete from t', { allow: ['delete from t'] }).needs, 'set "readOnly": false on the target');
});

test('a statement over 4000 bytes with its ";" is refused', () => {
  const text = (bytes) => `select '${'x'.repeat(bytes - 'select \'\' from dual;'.length)}' from dual`;
  const long = { allow: ['select ...'] };
  assert.equal(refused(text(4000), long), 'allowed');
  assert.equal(refused(`${text(4000)};  `, long), 'allowed');
  assert.equal(refused(text(4001)), 'statement too long: an oracle statement is at most 4000 bytes with its ";", and this one is 4001: sqlplus cannot read a longer line');
  assert.equal(refused(`select '${'é'.repeat(2000)}' from dual`).startsWith('statement too long: '), true);
});

test('the reader and the block list come first', () => {
  assert.match(refused('select 1 -- x'), /^comment: /);
  assert.match(refused('select 1\nfrom dual'), /^line break: /);
  const blocked = decide('delete from t', { block: ['delete ...'] });
  assert.equal(blocked.blocked, true);
  assert.equal(decide('select * from t', { allow: ['select * from u'] }).unmatched, true);
  assert.deepEqual(decide('select 1 from dual').argv, ['select', '1', 'from', 'dual']);
});

test('a rule that a read-only target never allows is a warning, and no other rule is', () => {
  const target = one({ allow: ['commit', 'select 1 from dual', 'select \\* from t for update', 'describe t'] });
  assert.deepEqual(oracle.ruleWarnings(target), [
    'allow[0]: this rule never allows anything: set "readOnly": false on the target',
    'allow[2]: this rule never allows anything: set "readOnly": false on the target',
  ]);
  assert.deepEqual(oracle.ruleWarnings(one({ allow: ['commit'], readOnly: false })), []);
});

test('the notes for the agent and the tool', () => {
  const notes = oracle.agentSection(one());
  assert.ok(notes.includes('### Oracle target `erp-db`'), notes);
  assert.ok(notes.includes('- Read-only: the statement runs in a read-only transaction, and a statement that changes data or the schema is refused.'), notes);
  assert.ok(notes.includes('at most 4000 bytes'), notes);
  assert.ok(notes.includes('- One statement of plain SQL on one line: a `;` only at the very end, no comments, no backslash outside a quoted text, no prefixed strings such as `q\'[...]\'`. Quote a string with single quotes and double a quote inside it. `$` and `#` may stand inside a name (`v$session`).'), notes);
  assert.ok(!notes.includes('no `$`'), notes);
  assert.equal(oracle.tool.name, 'oracle_query');
  assert.equal(oracle.label, 'ora');
  assert.equal(oracle.flag, undefined);
});

test('the refusals of sqlplus carry the trace of a reader while the rule tester marks', () => {
  assert.deepEqual(marked(() => decide('host ls')).trace, { by: 'reader', at: null, marks: [] });
});

test('the password is hidden as it is and as JSON writes it, and only a select of a read-only target can write by into', () => {
  assert.deepEqual(oracle.hiddenForms(one(), { ERP_PW: 'a\\b' }), ['a\\\\b']);
  assert.equal(refused('select 1 into x from dual'), 'read-only target: "select" can change data or the schema, and this target is read-only');
});

test('a server whose banner does not name Oracle is not recorded', async () => {
  const program = path.join(tempDir('ks-sqlplus-'), 'sqlplus');
  fs.writeFileSync(program, `#!${process.execPath}\nprocess.stdout.write('"BANNER"\\n"Other"\\n${MARK}\\n');\n`, { mode: 0o700 });
  assert.deepEqual(await oracle.open(one(), ctxOf(world({ KSPROXY_SQLPLUS: program }))), { ok: true, extras: { program, kept: { unknown: true } } });
});

test('a read-only target refuses NEXTVAL of a sequence, in any letter case and in quotes; CURRVAL passes', () => {
  const writes = 'read-only target: "nextval" can change data or the schema, and this target is read-only';
  for (const statement of ['select seq.nextval from dual', 'select shop.seq."NEXTVAL" from dual', 'with a as (select seq . NextVal v from dual) select v from a']) {
    assert.equal(refused(statement), writes, statement);
    assert.equal(refused(statement, { readOnly: false }), 'allowed', statement);
  }
  for (const statement of ['select seq.currval from dual', 'select nextval from t', "select 'seq.nextval' from dual"]) assert.equal(refused(statement), 'allowed', statement);
  assert.deepEqual(oracle.ruleWarnings(one({ allow: ['select seq.nextval from dual'] })), ['allow[0]: this rule never allows anything: set "readOnly": false on the target']);
});

test('a user name of Oracle: a common user and a name with "$" without quotes, a name as it was quoted at CREATE USER in quotes', () => {
  for (const user of ['C##AGENT', 'app$ro#1', 'agent_ro', 'a.b-c', '"app_ro"', '"Mix.ed-1"', '"C##x"', 'a'.repeat(128)]) assert.equal(one({ user }).user, user);
  const text = 'oracle "erp-db": user: must be 1 to 128 letters, digits, "_", "-", ".", "$" and "#", not starting with "-", "$" or "#", or such characters in double quotes';
  for (const user of ['', '#a', '$a', '-a', 'a b', 'a/b', 'a@b', 'a"b', '"a', 'a"', '""', '"a b"', '"a"b"', '"a/b"', 'a;b', "a'b", 'a\\b', 'a\n', 'a'.repeat(129), `"${'a'.repeat(129)}"`, 5, undefined]) {
    assert.throws(() => one({ user }), { message: text }, JSON.stringify(user));
  }
  const made = oracleInvocation(one({ user: '"app_ro"' }), 'select 1', { password: PASSWORD });
  assert.ok(made.input.includes(`\nCONNECT "app_ro"/"${PASSWORD}"@//`), made.input);
});

test('a user name from a variable is checked as a written one', async () => {
  const { user, ...rest } = entry();
  const target = validateInventory({ oracle: [{ ...rest, userEnv: 'ERP_USER' }] }).oracle[0];
  const env = world({ KSPROXY_SQLPLUS: standIn() });
  const open = (value) => oracle.open(target, { ...ctxOf(env), secrets: { ERP_PW: PASSWORD, ERP_USER: value } });
  assert.equal((await open('C##AGENT')).ok, true);
  assert.deepEqual(await open('a b'), { ok: false, error: 'ERP_USER: user: must be 1 to 128 letters, digits, "_", "-", ".", "$" and "#", not starting with "-", "$" or "#", or such characters in double quotes' });
});

// The target of a session, as start records it after it opened the target.
async function opened(extra = {}) {
  const program = standIn();
  const target = one({ allow: ['regex(.*)'], ...extra });
  const result = await oracle.open(target, ctxOf(world({ KSPROXY_SQLPLUS: program })));
  return oracle.record({ target, ...result.extras }, { reviewed: false });
}
const answerOn = (target, statement) => {
  const decision = oracle.decide(target, statement);
  return decision.allowed ? 'allowed' : `${decision.short}: ${decision.reason}`;
};
const quoteText = (code) => `character not allowed: the character ${code} is not allowed: the database has the character set WE8MSWIN1252 and reads it as a quote`;
const unknownText = 'character not allowed: a character outside ASCII is not allowed: ksproxy could not ask the database which characters it reads as a quote';

test('at open the database is asked for its character set and the characters that it reads as a quote', async () => {
  const target = await opened({ host: 'we8.example.com' });
  assert.deepEqual(target.kept, { characterSet: 'WE8MSWIN1252', quotes: [697, 65287, 119070] });
  const program = path.join(tempDir('ks-sqlplus-'), 'sqlplus');
  const log = path.join(path.dirname(program), 'inputs');
  fs.writeFileSync(program, `#!${process.execPath}\nconst fs = require('node:fs');\nfs.appendFileSync(${JSON.stringify(log)}, fs.readFileSync(0, 'utf8'));\n`, { mode: 0o700 });
  await oracle.open(one(), ctxOf(world({ KSPROXY_SQLPLUS: program })));
  const asked = fs.readFileSync(log, 'utf8').split('\n').filter((line) => line.includes('nls_database_parameters'));
  assert.equal(asked.length, 1);
  assert.ok(Buffer.byteLength(asked[0]) <= 4000 && asked[0].startsWith('select '), asked[0]);
  assert.ok(asked[0].includes("unistr('\\'") && asked[0].includes("in ('AL32UTF8', 'UTF8')"), asked[0]);
});

test('a statement with a character that the database reads as a quote is refused, wherever it stands, on every target', async () => {
  for (const readOnly of [true, false]) {
    const target = await opened({ host: 'we8.example.com', readOnly });
    assert.equal(answerOn(target, "select 'a\uff07 union select 1' from dual"), quoteText('U+FF07'));
    assert.equal(answerOn(target, 'select 1 "a\u02b9" from dual'), quoteText('U+02B9'));
    assert.equal(answerOn(target, "select n'\u{1d11e}' from dual"), quoteText('U+1D11E'));
    assert.equal(answerOn(target, "select 'h\u00e9llo \u2019' from dual"), 'allowed');
    assert.equal(answerOn(target, 'select 1 from dual'), 'allowed');
  }
  const narrow = await opened({ host: 'we8.example.com', allow: ['select 1 from dual'] });
  const decision = oracle.decide(narrow, "select '\uff07' from dual");
  assert.equal(decision.unmatched, undefined, 'never sent to a reviewer');
  assert.equal(decision.short, 'character not allowed');
  assert.deepEqual(marked(() => oracle.decide(narrow, "select '\uff07' from dual")).trace, { by: 'reader', at: null, marks: [{ c: 8, role: 'refuse' }] });
});

test('when the database could not be asked, every character outside ASCII is refused', async () => {
  const target = await opened({ host: 'fails.example.com' });
  assert.deepEqual(target.kept, { unknown: true });
  assert.equal(answerOn(target, "select 'h\u00e9' from dual"), unknownText);
  assert.equal(answerOn(target, 'select 1 from dual'), 'allowed');
  const { kept, ...without } = target;
  assert.equal(answerOn(without, "select 'h\u00e9' from dual"), unknownText, 'an opened target with no answer');
});

test('a database with AL32UTF8 reads no character as a quote, and every character passes', async () => {
  const target = await opened();
  assert.equal(answerOn(target, "select 'a\uff07 union select 1 h\u00e9' from dual"), 'allowed');
});

test('ksproxy check does not connect: it decides by the rules and says what it cannot tell', () => {
  const target = one({ allow: ['regex(.*)'] });
  const decision = oracle.decide(target, "select '\uff07' from dual");
  assert.equal(decision.allowed, true);
  assert.deepEqual(oracle.checkExtra(target, decision), [
    'note: ksproxy check does not connect, so it cannot tell whether the database reads a character outside ASCII as a quote; a running ksproxy refuses one that it does',
  ]);
  assert.deepEqual(oracle.checkExtra(target, oracle.decide(target, 'select 1 from dual')), []);
});
