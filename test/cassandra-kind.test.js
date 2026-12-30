import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import tls from 'node:tls';
import { workRoot } from '../src/kinds/engines/command.js';
import cassandra from '../src/kinds/cassandra/index.js';
import { selfSigned } from './fixtures/self-signed.js';
import { tempDir } from './temp.js';

const PASSWORD = 'pa"ss% #;word';
const COMMANDS = [
  'capture', 'clear', 'cls', 'copy', 'debug', 'elapsed', 'exit', 'quit', 'expand', 'help', '?', 'history', 'login', 'paging', 'serial',
  'consistency', 'show', 'source', 'tracing', 'unicode', 'use',
];
const readOnlyText = (word) => `"${word}" can change data or the schema, and this target is read-only`;

// A stand-in cqlsh, written by the test. --help prints what Cassandra's cqlsh prints of it, or, with other, what
// scylla-cqlsh does. A call answers with one JSON line: its arguments, HOME, working folder, standard input and files.
// The statement "select ping" asks the host and port of the call once. A statement with "fail" ends with code 2 and
// the warning line of cqlsh.
const WARNING = 'WARNING: cqlsh was built against 4.0.0, but this server is 5.0.9.  All features may not work!';
function fakeCqlsh(dir, { help = '  --disable-history   Disable saving of history', helpCode = 0 } = {}) {
  const file = path.join(dir, 'cqlsh');
  fs.writeFileSync(file, `#!${process.execPath}
const fs = require('node:fs');
const net = require('node:net');
const argv = process.argv.slice(2);
if (argv[0] === '--help') {
  fs.writeFileSync(require('node:path').join(${JSON.stringify(dir)}, 'help-home'), process.env.HOME);
  process.stdout.write(${JSON.stringify(help)} + '\\n');
  process.exit(${helpCode});
}
const stdin = fs.readFileSync(0, 'utf8');
const files = fs.readdirSync('.').sort().map((name) => ({ name, mode: fs.statSync(name).mode & 0o777, text: fs.readFileSync(name, 'utf8') }));
const seen = { argv, home: process.env.HOME, cwd: process.cwd(), stdin, files };
const print = () => process.stdout.write(JSON.stringify(seen) + '\\n');
process.stdout.write(${JSON.stringify(`${WARNING}\n`)});
if (stdin.includes('fail')) { process.stdout.write('rows\\n'); process.stderr.write('SyntaxException\\n'); process.exitCode = 2; }
else if (stdin.startsWith('select ping')) {
  const socket = net.connect(Number(argv.at(-1)), argv.at(-2), () => socket.write('ping'));
  let answer = '';
  socket.on('data', (chunk) => { answer += chunk; });
  socket.on('error', (err) => { answer += err.code; });
  socket.on('close', () => { seen.answer = answer; print(); });
} else print();
`, { mode: 0o755 });
  return file;
}

function world(options) {
  const dir = tempDir('ks-cass-');
  return {
    PATH: process.env.PATH, HOME: dir, KSPROXY_STATE_DIR: path.join(dir, 'st'), KSPROXY_CONFIG_DIR: path.join(dir, 'cfg'), KSPROXY_CQLSH: fakeCqlsh(dir, options),
  };
}

const entry = (extra = {}) => ({
  name: 'events-db', host: 'db1.example.com', keyspace: 'events', user: 'agent_ro', passwordEnv: 'EVENTS_DB_PASSWORD', allow: ['select ...'], ...extra,
});
const validate = (extra) => cassandra.validate(entry(extra), 'entry "events-db"', { reviewers: [] });
const ctxOf = (env, said = [], password = PASSWORD) => ({
  env, secrets: { EVENTS_DB_PASSWORD: password }, signal: new AbortController().signal, say: (text) => said.push(text), timeoutMs: 20000, maxBytes: 65536,
});
async function call(target, statement, env = world(), opened = {}, options = {}) {
  const result = await cassandra.perform({ ...target, program: env.KSPROXY_CQLSH }, { allowed: true }, {
    ...ctxOf(env), input: statement, opened, ...options,
  });
  assert.equal(result.exitCode, 0, result.stderr);
  return { ...JSON.parse(result.stdout), result };
}

test('the names of the kind: no flag, the tool, the label and the port', () => {
  assert.equal(cassandra.key, 'cassandra');
  assert.equal(cassandra.flag, undefined);
  assert.equal(cassandra.label, 'cass');
  assert.equal(cassandra.word, 'cassandra');
  assert.equal(cassandra.tool.name, 'cassandra_query');
  assert.equal(cassandra.tunnelProblem, undefined);
  const target = validate();
  assert.equal(target.port, 9042);
  assert.equal(target.keyspace, 'events');
  assert.equal(target.readOnly, true);
  assert.equal(cassandra.tunnelTo(target), 'db1.example.com:9042');
});

test('tls: left out is plain, require, and verify by default with a caFile; no other value', () => {
  assert.equal(validate().tls, 'off');
  assert.equal(validate({ tls: 'require' }).tls, 'require');
  assert.equal(validate({ tls: 'verify' }).tls, 'verify');
  assert.equal(validate({ caFile: '/etc/ca.pem' }).tls, 'verify');
  for (const value of ['prefer', 'off']) {
    assert.throws(() => validate({ tls: value }), { message: 'entry "events-db": tls: must be "verify" or "require"' });
  }
  assert.throws(() => validate({ database: 'x' }), /unknown field "database"/);
  assert.throws(() => validate({ uriEnv: 'EVENTS_URI' }), /unknown field "uriEnv"/);
});

test('the opening line names TLS only where the target has it', () => {
  assert.equal(cassandra.openingMessage(validate()), 'agent_ro@db1.example.com:9042/events, read-only');
  assert.equal(cassandra.openingMessage(validate({ tls: 'require', readOnly: false })), 'agent_ro@db1.example.com:9042/events, read-write, TLS require');
  assert.equal(cassandra.openingMessage(validate({ caFile: '/etc/ca.pem' })), 'agent_ro@db1.example.com:9042/events, read-only, TLS verify with caFile');
});

test('keyspace is optional: without it cqlsh gets no -k, and the address names none', async () => {
  const target = validate({ keyspace: undefined });
  assert.equal(target.keyspace, null);
  assert.equal(cassandra.openingMessage(target), 'agent_ro@db1.example.com:9042, read-only');
  assert.equal(cassandra.openingMessage(validate({ keyspace: undefined, user: undefined, userEnv: 'CASS_USER', tls: 'require' })), 'user from CASS_USER at db1.example.com:9042, read-only, TLS require');
  const seen = await call(target, 'select * from events.clicks');
  assert.equal(seen.argv.includes('-k'), false);
  assert.deepEqual(seen.argv.slice(-2), ['db1.example.com', '9042']);
  assert.throws(() => validate({ keyspace: '-x' }), { message: 'entry "events-db": keyspace: must be 1 to 63 letters, digits, "_", "-" and ".", not starting with "-"' });
  assert.throws(() => validate({ keyspace: null }), /keyspace: must be/);
  assert.equal((await cassandra.open(target, ctxOf(world()))).ok, true);
});

test('a call starts cqlsh with fixed options, the statement on one line of standard input and the password in a private file', async () => {
  const env = world();
  const seen = await call(validate(), 'select * from clicks', env);
  assert.deepEqual(seen.argv, ['--cqlshrc', 'cqlshrc', '--credentials', 'credentials', '--no-color', '--disable-history', '--connect-timeout', '5', '--request-timeout', '20', '-k', 'events', 'db1.example.com', '9042']);
  assert.equal(seen.stdin, 'select * from clicks;\n');
  assert.deepEqual(seen.files, [
    { name: 'cqlshrc', mode: 0o600, text: '' },
    { name: 'credentials', mode: 0o600, text: `[plain_text_auth]\nusername = agent_ro\npassword = ${PASSWORD}\n` },
  ]);
  assert.equal(seen.home, seen.cwd);
  assert.equal(fs.existsSync(seen.cwd), false);
  assert.deepEqual(fs.readdirSync(workRoot(env)), []);
  assert.doesNotMatch(seen.result.stdout, /WARNING/);
});

test('one ";" ends the line, and a tunnel gives the address', async () => {
  assert.equal((await call(validate(), 'select 1 ;  ')).stdin, 'select 1 ;  \n');
  const seen = await call(validate(), 'select 1', world(), { tunnel: { host: '127.0.0.1', port: 5555 } });
  assert.deepEqual(seen.argv.slice(-2), ['127.0.0.1', '5555']);
});

test('a failed statement keeps the code of cqlsh, and the warning of its version is dropped', async () => {
  const env = world();
  const result = await cassandra.perform({ ...validate(), program: env.KSPROXY_CQLSH }, { allowed: true }, { ...ctxOf(env), input: 'select fail', opened: {} });
  assert.equal(result.exitCode, 2);
  assert.equal(result.stdout, 'rows\n');
});

test('open asks the server its version and finds the program; the help of cqlsh runs in a private HOME', async () => {
  const env = world();
  const opened = await cassandra.open(validate(), ctxOf(env));
  assert.deepEqual(opened, { ok: true, extras: { program: env.KSPROXY_CQLSH } });
  const helpHome = fs.readFileSync(path.join(env.HOME, 'help-home'), 'utf8');
  assert.equal(path.dirname(helpHome), workRoot(env));
  assert.equal(fs.existsSync(helpHome), false);
});

test('scylla-cqlsh is refused when the target opens, and a program that cannot say its help', async () => {
  const said = [];
  const scylla = world({ help: '  --execute   Execute the statement and quit.' });
  assert.deepEqual(await cassandra.open(validate(), ctxOf(scylla, said)), {
    ok: false, error: 'this cqlsh is not the one of Apache Cassandra: its --help has no --disable-history',
  });
  assert.deepEqual(said, ['ksproxy runs the cqlsh of Apache Cassandra, for ScyllaDB too, not scylla-cqlsh; install it, or name it in KSPROXY_CQLSH']);
  const broken = world({ helpCode: 1 });
  said.length = 0;
  assert.deepEqual(await cassandra.open(validate(), ctxOf(broken, said)), { ok: false, error: `could not run "${broken.KSPROXY_CQLSH}" --help` });
  assert.deepEqual(said, [`ksproxy reads the help of cqlsh to know which program it is; check that "${broken.KSPROXY_CQLSH}" runs`]);
  const doctor = await cassandra.doctor({ target: validate() }, ctxOf(scylla));
  assert.equal(doctor.ok, false);
  assert.match(doctor.detail, /not the one of Apache Cassandra/);
  assert.match(doctor.wayOut, /scylla-cqlsh/);
});

test('a password that the credentials file cannot hold is refused when the target opens', async () => {
  for (const password of [' x', 'x ', '\tx', 'x\u00a0', 'x\u001f', 'a\nb', 'a\rb']) {
    const said = [];
    assert.deepEqual(await cassandra.open(validate(), ctxOf(world(), said, password)), {
      ok: false, error: 'the password starts or ends with a space or holds a line end, which the credentials file of cqlsh cannot hold',
    }, JSON.stringify(password));
    assert.deepEqual(said, ['change the password of the user']);
  }
  assert.equal((await cassandra.open(validate(), ctxOf(world(), [], 'a b'))).ok, true);
});

test('the doctor check asks the version of the server', async () => {
  const env = world();
  const result = await cassandra.doctor({ target: validate(), program: env.KSPROXY_CQLSH }, ctxOf(env));
  assert.deepEqual(result, { ok: true, detail: 'select release_version from system.local answered' });
});

test('decide: a read-only target passes only SELECT, LIST, DESCRIBE and DESC', () => {
  const target = validate({ allow: ['regex(.*)'] });
  for (const statement of ['select * from t', 'LIST roles', 'describe tables', 'desc keyspaces']) {
    assert.equal(cassandra.decide(target, statement).allowed, true, statement);
  }
  for (const word of ['insert', 'update', 'delete', 'truncate', 'create', 'alter', 'drop', 'grant', 'revoke', 'begin', 'apply', 'add']) {
    const statement = word === 'begin' ? 'begin batch insert into t (a) values (1) apply batch' : `${word} x`;
    const decision = cassandra.decide(target, statement);
    assert.equal(decision.allowed, false, word);
    assert.equal(decision.reason, readOnlyText(word), word);
    assert.equal(decision.short, 'read-only target', word);
    assert.equal(decision.needs, 'set "readOnly": false on the target', word);
  }
  const writable = validate({ allow: ['regex(.*)'], readOnly: false });
  for (const statement of ['insert into t (a) values (1)', 'begin batch insert into t (a) values (1) apply batch', 'drop table t']) {
    assert.equal(cassandra.decide(writable, statement).allowed, true, statement);
  }
});

test('decide: a command of cqlsh is refused as the first word, on every target and under every rule', () => {
  for (const readOnly of [true, false]) {
    const target = validate({ allow: ['regex(.*)'], readOnly });
    for (const word of COMMANDS) {
      const statement = word === 'use' ? 'USE events' : `${word} x`;
      const decision = cassandra.decide(target, statement);
      assert.equal(decision.allowed, false, word);
      assert.equal(decision.reason, `"${word}" is a command of cqlsh, not CQL`, word);
      assert.equal(decision.short, 'client command', word);
      assert.equal(decision.needs, undefined, word);
      assert.equal(decision.unmatched, undefined, word);
    }
  }
  assert.equal(cassandra.decide(validate({ allow: ['regex(.*)'] }), 'select copy from t').allowed, true);
});

test('decide: a first word that is not ASCII letters is refused', () => {
  const target = validate({ allow: ['regex(.*)'], readOnly: false });
  for (const statement of ['(select 1)', '@file', '1 x', '"use" x', "'x'", '_x 1', '.quit', '! ls', '-x', '$$a$$']) {
    const decision = cassandra.decide(target, statement);
    assert.equal(decision.allowed, false, statement);
    assert.equal(decision.reason, 'a CQL statement must start with a word of letters', statement);
    assert.equal(decision.short, 'invalid statement', statement);
    assert.equal(decision.unmatched, undefined, statement);
  }
});

test('decide: the reader and the block list come first', () => {
  const target = validate({ allow: ['select ...'], block: ['copy ...'] });
  assert.equal(cassandra.decide(target, 'select 1; drop table t').short, 'more than one statement');
  assert.equal(cassandra.decide(target, 'select 1 -- x').short, 'comment');
  assert.match(cassandra.decide(target, 'copy t to \'x\'').reason, /^refused/i);
  const plain = cassandra.decide(target, 'select 1');
  assert.deepEqual(plain.argv, ['select', '1']);
  assert.equal(cassandra.decide(validate({ allow: ['select 2'] }), 'select 1').unmatched, true);
});

test('the notes for the agent name what a read-only target takes and the commands', () => {
  const text = cassandra.agentSection(validate());
  assert.ok(text.includes('### Cassandra target `events-db`'), text);
  assert.ok(text.includes('\n- Read-only: a statement that changes data or the schema is refused.\n'), text);
  assert.ok(text.includes('SELECT, LIST, DESCRIBE or DESC'), text);
});

test('the notes for the agent say how to write a table of a target without keyspace', () => {
  const line = '- This target has no keyspace: write a table as keyspace.table.';
  assert.ok(cassandra.agentSection(validate({ keyspace: undefined })).includes(`\n${line}\n`));
  assert.equal(cassandra.agentSection(validate()).includes(line), false);
});

test('the line of the agent notes about the statement is that of CQL, which allows $$', () => {
  const text = cassandra.agentSection(validate());
  assert.ok(text.includes('\n- One statement of CQL: a `;` only at the very end, no comments. Quote a string with single quotes and double a quote inside it, or write it between `$$`.\n'), text);
  assert.doesNotMatch(text, /plain SQL/);
  assert.equal(cassandra.decide(validate(), 'select * from t where a = $$x$$').allowed, true);
});

test('a rule that a read-only target refuses gets the warning of the SQL kinds', () => {
  const warned = (rule, extra = {}) => cassandra.ruleWarnings(validate({ allow: [rule], ...extra }));
  assert.equal(warned('begin batch ...').length, 1);
  assert.deepEqual(warned('begin batch ...', { readOnly: false }), []);
  for (const rule of ['select ...', 'list roles', 'describe tables', 'desc keyspaces']) assert.deepEqual(warned(rule), [], rule);
});

test('a rule that the kind always refuses says so, and never to set readOnly', () => {
  const warned = (rule, extra = {}) => cassandra.ruleWarnings(validate({ allow: ['select ...', rule], ...extra }));
  const never = (why) => [`allow[1]: this rule never allows anything: ${why}`];
  for (const readOnly of [true, false]) {
    for (const rule of ['copy ...', 'use events', 'consistency quorum', 'source ...']) {
      assert.deepEqual(warned(rule, { readOnly }), never('a command of cqlsh is always refused'), `${rule} ${readOnly}`);
    }
    assert.deepEqual(warned('* from t', { readOnly }), never('a CQL statement must start with a word of letters'), String(readOnly));
    assert.deepEqual(warned('...', { readOnly }), []);
    assert.deepEqual(warned('regex(copy x)', { readOnly }), []);
  }
  assert.deepEqual(warned('insert into t ...'), never('set "readOnly": false on the target'));
});

// A TLS server that answers one line with pong; its port and its CA file.
async function server(t, dnsName) {
  const { cert, key } = selfSigned(dnsName);
  const open = new Set();
  const listening = tls.createServer({ cert, key }, (socket) => {
    socket.on('error', () => {});
    socket.once('data', (data) => socket.end(`pong ${data}`));
  });
  listening.on('tlsClientError', () => {});
  listening.on('connection', (socket) => { open.add(socket); socket.on('close', () => open.delete(socket)); });
  await new Promise((resolve) => { listening.listen(0, '127.0.0.1', resolve); });
  t.after(() => {
    for (const socket of open) socket.destroy();
    listening.close();
  });
  const caFile = path.join(tempDir('ks-cass-ca-'), 'ca.pem');
  fs.writeFileSync(caFile, cert);
  return { port: listening.address().port, caFile };
}

test('with tls, ksproxy makes the connection and cqlsh talks plain to a loopback port of the call', async (t) => {
  const { port, caFile } = await server(t, 'localhost');
  for (const extra of [{ caFile }, { tls: 'require' }]) {
    const seen = await call(validate({ host: 'localhost', port, ...extra }), 'select ping');
    assert.equal(seen.answer, 'pong ping');
    assert.equal(seen.argv.at(-2), '127.0.0.1');
    assert.notEqual(seen.argv.at(-1), String(port));
    assert.equal(seen.argv.includes('--ssl'), false);
  }
});

test('a certificate of the wrong CA or name stops the target', async (t) => {
  const { port, caFile } = await server(t, 'other.example.com');
  for (const extra of [{ tls: 'verify' }, { caFile }]) {
    const said = [];
    const opened = await cassandra.open(validate({ host: 'localhost', port, ...extra }), ctxOf(world(), said));
    assert.deepEqual(opened, { ok: false, error: 'the server\'s TLS certificate did not verify' });
    assert.match(said[0], /^the certificate was checked against/);
  }
});

test('without tls, cqlsh talks to the server itself', async (t) => {
  const listening = net.createServer((socket) => socket.once('data', (data) => socket.end(`plain ${data}`)));
  await new Promise((resolve) => { listening.listen(0, '127.0.0.1', resolve); });
  t.after(() => listening.close());
  const { port } = listening.address();
  const seen = await call(validate({ host: '127.0.0.1', port }), 'select ping');
  assert.equal(seen.answer, 'plain ping');
  assert.equal(seen.argv.at(-1), String(port));
});

test('the sample of init is a valid entry', () => {
  assert.equal(cassandra.sample.length, 1);
  const target = cassandra.validate(cassandra.sample[0], 'entry', { reviewers: [] });
  assert.equal(target.keyspace, 'events');
  for (const rule of target.allow) assert.equal(cassandra.decide(target, rule.replaceAll('\\*', '*').replace(/ \*$/, ' 1')).allowed, true, rule);
});

test('the password as cqlsh prints it is hidden: escapes, and a doubled quote inside a collection', () => {
  const hidden = (password) => cassandra.hiddenForms(validate(), { EVENTS_DB_PASSWORD: password }).sort();
  assert.deepEqual(hidden('a\\b'), ['a\\\\b', 'a\\\\\\\\b'].sort());
  assert.deepEqual(hidden('a\tb\x01c\x7fd\xa0e'), ['a\\tb\\x01c\\x7fd\\xa0e', 'a\\\\tb\\\\u0001c\\x7fd\\xa0e'].sort());
  assert.deepEqual(hidden("o'k"), ["o''k"]);
});

test('hidden forms and the password variable', () => {
  const target = validate();
  assert.deepEqual(cassandra.secrets(target), { env: ['EVENTS_DB_PASSWORD'], files: [] });
  assert.deepEqual(cassandra.hiddenForms(target, { EVENTS_DB_PASSWORD: 'plain' }), []);
});
