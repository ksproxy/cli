import test, { after, before } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import tls from 'node:tls';
import redisKind, { checkHostName } from '../src/kinds/redis/index.js';
import { NO_CONNECTION, TLS_ASKED, redisConnection } from '../src/kinds/redis/connection.js';
import { escapeText } from '../src/kinds/engines/resp.js';
import { STRING_TEXTS, optionRefused, otherScheme } from '../src/kinds/engines/connection-string.js';
import { KINDS } from '../src/kinds/index.js';
import { InventoryError, validateInventory } from '../src/inventory.js';
import { askControl } from '../src/control.js';
import { callTool } from '../src/tools.js';
import { main } from '../src/cli.js';
import { readSecrets } from '../src/start.js';
import postgres from '../src/kinds/postgres/index.js';
import { checkKind } from './kind-contract.js';
import { respServer, simpleAnswer } from './fixtures/resp-server.js';
import { selfSigned } from './fixtures/self-signed.js';
import {
  cleanupAll, fakeProcess, launch, makeWorld, ready, stopWith, trackDir, waitFor,
} from './start-helpers.js';
import { NO_LATE_OPENING, openingsOf, rowRe } from './start-rows.js';
import { tempDir } from './temp.js';
import { noChildLeft, tunnelTo as sharedTunnelTo } from './tunnel-helpers.js';

// uriEnv on redis: the whole connection string of a redis target from a variable, which a command or the store can
// fill. The string is read by src/kinds/engines/connection-string.js; these tests look at what the redis kind makes of it.

const fakeSecretCmd = new URL('./fixtures/fake-secret-cmd.js', import.meta.url).pathname;
const LIMIT = { timeout: 60000 };
const key = (name) => ['KSPROXY', name].join('_');

// The parts of the strings of these tests: each is a text that is found nowhere else, so a search for it is sure.
const HOST = 'cache-5b2e.example.test';
const PORT = 59872;
const USER = 'cache_ro_5b2e';
const PASSWORD = 'pw-R3D1S@a/b:c?d#e%f+g-5b2e';
const ENCODED = encodeURIComponent(PASSWORD);
const URI = `redis://${USER}:${ENCODED}@${HOST}:${PORT}/3`;
const PIECES = [HOST, String(PORT), USER, PASSWORD, ENCODED];
const HOST_TEXT = 'host: must be a host name or an IP address';
const DB_TEXT = 'db: must be an integer from 0 to 65535';
const ASKS = ' asks for TLS; set "tls": true on the target, or name "tls" yourself to accept less';

const servers = [];
let plain;
let other;
const originalCAs = tls.getCACertificates('default');
before(async () => {
  plain = await respServer(simpleAnswer);
  other = await respServer(simpleAnswer);
  servers.push(plain, other);
});
after(async () => {
  tls.setDefaultCACertificates(originalCAs);
  for (const server of servers) await server.close();
  cleanupAll();
});

const written = (entry) => Object.fromEntries(Object.entries(entry).filter(([, value]) => value !== undefined));
const entryOf = (extra = {}) => written({
  name: 'cache', uriEnv: 'SHOP_CACHE_URI', allow: ['GET *'], ...extra,
});
const one = (extra) => validateInventory({ redis: [entryOf(extra)] }).redis[0];
const S = (uri, extra = {}) => ({ SHOP_CACHE_URI: uri, ...extra });
const made = (target, secrets) => redisConnection(target, secrets, checkHostName);
function fails(extra, message) {
  assert.throws(() => one(extra), (err) => {
    assert.ok(err instanceof InventoryError, err.message);
    assert.equal(err.message, message);
    return true;
  });
}

test('validate: uriEnv in place of host and port; db may be left out; tls is remembered as named or not', () => {
  assert.deepEqual(one({ description: 'd' }), {
    kind: 'redis', name: 'cache', host: null, port: null, tls: false, db: null, userEnv: null, passwordEnv: null, description: 'd', allow: ['GET *'], block: [], uriEnv: 'SHOP_CACHE_URI', tlsNamed: false,
  });
  const named = one({
    tls: true, db: 4, userEnv: 'SHOP_CACHE_USER', passwordEnv: 'SHOP_CACHE_PASSWORD',
  });
  assert.deepEqual([named.tls, named.tlsNamed, named.db, named.userEnv, named.passwordEnv], [true, true, 4, 'SHOP_CACHE_USER', 'SHOP_CACHE_PASSWORD']);
  assert.deepEqual([one({ tls: false }).tls, one({ tls: false }).tlsNamed], [false, true]);
  assert.equal(one({ passwordEnv: 'SHOP_CACHE_PASSWORD' }).passwordEnv, 'SHOP_CACHE_PASSWORD', 'passwordEnv alone is fine');
  const label = 'redis "cache"';
  fails({ host: 'cache.internal' }, `${label}: give uriEnv or host, not both`);
  fails({ port: 6379 }, `${label}: give uriEnv or port, not both`);
  fails({ userEnv: 'SHOP_CACHE_USER' }, `${label}: userEnv next to uriEnv needs passwordEnv; the password in the string belongs to the user in the string`);
  fails({ passwordEnv: 'SHOP_CACHE_URI' }, `${label}: uriEnv: names the same variable as passwordEnv; the connection string and the password each need a variable of their own`);
  fails({ userEnv: 'SHOP_CACHE_P', passwordEnv: 'SHOP_CACHE_P' }, `${label}: userEnv: names the same variable as passwordEnv; the user name and the password each need a variable of their own`);
  fails({ userEnv: 'SHOP_CACHE_URI', passwordEnv: 'P' }, `${label}: uriEnv: names the same variable as userEnv; the connection string and the user name each need a variable of their own`);
  for (const value of ['', 'lower', 'KSPROXY_URI', 5, null]) {
    fails({ uriEnv: value }, `${label}: uriEnv: must be the name of an environment variable (capitals, digits and "_") that does not start with KSPROXY_`);
  }
  fails({ uriEnv: 'HOME' }, `${label}: uriEnv: HOME is a variable the session needs; name a variable that must hold only the connection string`);
  fails({ db: -1 }, `${label}: ${DB_TEXT}`);
  fails({ tls: 'yes' }, `${label}: tls: must be true or false`);
  fails({ shell: 1 }, `${label}: unknown key "shell"`);
  // Without uriEnv, host is needed as before.
  fails({ uriEnv: undefined }, `${label}: ${HOST_TEXT}`);
});

test('an entry of today is unchanged, byte for byte: target, record, texts, secrets and the commands it sends', async () => {
  const today = validateInventory({
    redis: [{
      name: 'c', host: '127.0.0.1', port: plain.port, db: 2, userEnv: 'U', passwordEnv: 'P', allow: ['GET *'],
    }],
  }).redis[0];
  assert.equal(JSON.stringify(today), JSON.stringify({
    kind: 'redis', name: 'c', host: '127.0.0.1', port: plain.port, tls: false, db: 2, userEnv: 'U', passwordEnv: 'P', description: '', allow: ['GET *'], block: [],
  }));
  assert.equal(JSON.stringify(redisKind.record({ target: today }, { reviewed: false })), JSON.stringify({
    kind: 'redis', name: 'c', description: '', allow: ['GET *'], host: '127.0.0.1', port: plain.port, tls: false, db: 2, userEnv: 'U', passwordEnv: 'P', state: 'up',
  }));
  assert.equal(redisKind.openingMessage(today), `127.0.0.1:${plain.port}, database 2, user from U and password from P`);
  assert.deepEqual(redisKind.secrets(today), { env: ['U', 'P'], files: [], users: ['U'] });
  assert.equal(redisKind.tunnelTo(today), `127.0.0.1:${plain.port}`);
  assert.deepEqual(redisKind.open(today, { secrets: { U: 'u', P: 'p' } }), { ok: true, extras: {} });
  assert.deepEqual(redisKind.hiddenForms(today, { U: 'u', P: 'p"' }), ['u', 'p\\"']);
  assert.equal(made(today, {}).target, today, 'a target of today is the same object');
  const before = plain.commands.length;
  const result = await redisKind.perform(today, { allowed: true, rule: 'GET *' }, {
    secrets: { U: 'u', P: 'p' }, timeoutMs: 5000, maxBytes: 4096, signal: new AbortController().signal, input: 'GET k',
  });
  assert.deepEqual(result, { exitCode: 0, stdout: '"value-of-k"\n', stderr: '' });
  assert.deepEqual(plain.commands.slice(before), [['AUTH', 'u', 'p'], ['SELECT', '2'], ['GET', 'k']]);
});

test('the kind meets the contract with a uriEnv entry; secrets names uriEnv first, without nulls; texts name the variable', () => {
  checkKind(redisKind, KINDS, [entryOf({ description: 'cache' })]);
  assert.deepEqual(redisKind.secrets(one()), { env: ['SHOP_CACHE_URI'], files: [] });
  assert.deepEqual(redisKind.secrets(one({ passwordEnv: 'P' })), { env: ['SHOP_CACHE_URI', 'P'], files: [] });
  assert.deepEqual(redisKind.secrets(one({ userEnv: 'U', passwordEnv: 'P' })), { env: ['SHOP_CACHE_URI', 'U', 'P'], files: [], users: ['U'] });
  assert.equal(redisKind.shownSecrets, undefined, 'the user stays hidden on redis');
  assert.equal(redisKind.openingMessage(one()), 'connection string from SHOP_CACHE_URI');
  assert.equal(redisKind.openingMessage(one({ tls: true, db: 3, passwordEnv: 'P' })), 'connection string from SHOP_CACHE_URI over TLS, database 3, password from P');
  assert.equal(redisKind.openingMessage(one({ db: 0, userEnv: 'U', passwordEnv: 'P' })), 'connection string from SHOP_CACHE_URI, user from U and password from P');
  const record = redisKind.record({ target: one({ tls: true }) }, { reviewed: true });
  assert.deepEqual(record, {
    kind: 'redis', name: 'cache', description: '', allow: ['GET *'], host: null, port: null, tls: true, db: null, userEnv: null, passwordEnv: null, state: 'up', review: true, uriEnv: 'SHOP_CACHE_URI', tlsNamed: true,
  });
  assert.equal(redisKind.tunnelChecksCertificate(one({ tls: true })), true);
});

// ---------- redisConnection ----------

test('redisConnection: host, port, user, password and db from the string; the target itself is not changed', () => {
  const target = one();
  const got = made(target, S(URI));
  assert.deepEqual(got.target, {
    ...target, host: HOST, port: PORT, db: 3, userEnv: 'SHOP_CACHE_URI user', passwordEnv: 'SHOP_CACHE_URI',
  });
  assert.deepEqual(got.values, { 'SHOP_CACHE_URI user': USER, SHOP_CACHE_URI: PASSWORD });
  assert.deepEqual(got.notes, []);
  assert.equal(target.host, null);
  // rediss:// with tls named; without a port, 6379; without a path, db 0; an IPv6 address without its brackets.
  const secure = made(one({ tls: true }), S(`rediss://:pw-5b2e@${HOST}`));
  assert.deepEqual([secure.target.host, secure.target.port, secure.target.db, secure.target.tls, secure.target.userEnv], [HOST, 6379, 0, true, null]);
  assert.equal(made(one(), S('redis://:pw@[2001:db8::5b2e]:7000/1')).target.host, '2001:db8::5b2e');
  assert.equal(redisKind.tunnelTo(one(), S('redis://:pw@[2001:db8::5b2e]:7000/1')), '[2001:db8::5b2e]:7000');
});

test('redisConnection: db from the path is 1 to 5 digits within the range; the entry\'s db wins, and the path is checked all the same', () => {
  const db = (pathText, extra) => made(one(extra), S(`redis://:pw@${HOST}${pathText}`));
  assert.equal(db('').target.db, 0);
  assert.equal(db('/').target.db, 0);
  assert.equal(db('/00').target.db, 0);
  assert.equal(db('/15').target.db, 15);
  assert.equal(db('/65535').target.db, 65535);
  for (const bad of ['/1e2', '/-1', '/99999', '/123456', '/1/2', '/x', '/%20', '/1.0']) {
    assert.deepEqual(db(bad), { error: `SHOP_CACHE_URI: ${DB_TEXT}` }, bad);
  }
  assert.equal(db('/7', { db: 2 }).target.db, 2);
  assert.equal(db('/7', { db: 0 }).target.db, 0);
  assert.deepEqual(db('/1e2', { db: 2 }), { error: `SHOP_CACHE_URI: ${DB_TEXT}` });
});

test('redisConnection: each missing part, and the parts of the entry that win', () => {
  // A user without a password, also an empty one.
  for (const uri of [`redis://${USER}@${HOST}`, `redis://${USER}:@${HOST}`]) {
    assert.deepEqual(made(one(), S(uri)), { error: `SHOP_CACHE_URI${STRING_TEXTS.userWithoutPassword}` }, uri);
  }
  // A password without a user: the user is left out, not sent as an empty one.
  const noUser = made(one(), S(`redis://:${ENCODED}@${HOST}`));
  assert.deepEqual([noUser.target.userEnv, noUser.target.passwordEnv, noUser.values], [null, 'SHOP_CACHE_URI', { SHOP_CACHE_URI: PASSWORD }]);
  // No login at all: a server without one, with a note.
  for (const uri of [`redis://${HOST}`, `redis://:@${HOST}`, `redis://@${HOST}`]) {
    const none = made(one(), S(uri));
    assert.deepEqual([none.target.userEnv, none.target.passwordEnv, none.values, none.notes], [null, null, {}, ['SHOP_CACHE_URI holds no login']], uri);
  }
  // passwordEnv alone, for a string with a user and no password.
  const user = made(one({ passwordEnv: 'P' }), S(`redis://${USER}@${HOST}`, { P: 'pw-entry' }));
  assert.deepEqual([user.target.userEnv, user.target.passwordEnv, user.values], ['SHOP_CACHE_URI user', 'P', { 'SHOP_CACHE_URI user': USER }]);
  assert.deepEqual(made(one({ passwordEnv: 'P' }), S(`redis://${HOST}`, { P: 'x' })).notes, []);
  // userEnv and passwordEnv win over the login of the string, which is read all the same.
  const both = made(one({ userEnv: 'U', passwordEnv: 'P' }), S(URI, { U: 'u', P: 'p' }));
  assert.deepEqual([both.target.userEnv, both.target.passwordEnv, both.values], ['U', 'P', {}]);
});

// Strings that are refused, with the text each gives after the name of the variable; every piece of them that could be
// a secret or an address is looked for in the text.
const REFUSED = [
  ['another scheme', `postgres://u-5b2e:p4ss-5b2e@${HOST}/0`, otherScheme(['redis', 'rediss'])],
  ['a driver', `redis+sentinel://u-5b2e:p4ss-5b2e@${HOST}/0`, otherScheme(['redis', 'rediss'])],
  ['jdbc', `jdbc:redis://u-5b2e:p4ss-5b2e@${HOST}/0`, otherScheme(['redis', 'rediss'])],
  ['two lines', `redis://u-5b2e:p4ss-5b2e@${HOST}/0\nredis://u-5b2e:p4ss-5b2e@evil-5b2e.example.test/0`, STRING_TEXTS.cannotRead],
  ['a raw @ in the password', `redis://u-5b2e:p4ss@5b2e@${HOST}/0`, STRING_TEXTS.cannotRead],
  ['a password that would be a port', `redis://default:1234?5b2e@${HOST}:6379/0`, STRING_TEXTS.cannotRead],
  ['the .NET form', `${HOST}:6380,password=p4ss-5b2e,ssl=True`, STRING_TEXTS.laterForm],
  ['several servers', `redis://u-5b2e:p4ss-5b2e@${HOST},evil-5b2e.example.test/0`, STRING_TEXTS.severalServers],
  ['no server', 'redis://u-5b2e:p4ss-5b2e@/0', STRING_TEXTS.noServer],
  ['a host with an underscore', 'redis://u-5b2e:p4ss-5b2e@evil_5b2e.example.test/0', `: ${HOST_TEXT}`],
  ['port 0', `redis://u-5b2e:p4ss-5b2e@${HOST}:0/0`, STRING_TEXTS.cannotRead],
  ['a db that is no number', `redis://u-5b2e:p4ss-5b2e@${HOST}/1e2`, `: ${DB_TEXT}`],
  ['the option host', `redis://u-5b2e:p4ss-5b2e@${HOST}/0?host=evil-5b2e.example.test`, optionRefused('host')],
  ['the option password', `redis://${HOST}/0?password=p4ss-5b2e`, optionRefused('password')],
  ['the option db', `redis://u-5b2e:p4ss-5b2e@${HOST}/0?db=5`, optionRefused('db')],
  ['rediss without tls on the target', `rediss://u-5b2e:p4ss-5b2e@${HOST}/0`, ASKS],
  ['a TLS option without tls on the target', `redis://u-5b2e:p4ss-5b2e@${HOST}/0?ssl=true`, ASKS],
  ['a TLS value that cannot be read', `redis://u-5b2e:p4ss-5b2e@${HOST}/0?ssl=bogus-5b2e`, STRING_TEXTS.tlsUnknown],
  ['a client certificate', `rediss://u-5b2e:p4ss-5b2e@${HOST}/0?sslcert=%2Fc-5b2e.pem`, STRING_TEXTS.tlsUnknown],
  ['a user without a password', `redis://u-5b2e@${HOST}/0`, STRING_TEXTS.userWithoutPassword],
];
const REFUSED_PIECES = ['u-5b2e', 'p4ss', '5b2e', 'evil', HOST, '1234'];

test('redisConnection: each refused string gives its text, which holds no piece of the string; tunnelTo gives the same', () => {
  for (const [why, uri, text] of REFUSED) {
    const got = made(one(), S(uri));
    assert.deepEqual(got, { error: `SHOP_CACHE_URI${text}` }, why);
    for (const piece of REFUSED_PIECES) assert.ok(!got.error.includes(piece), `${why}: ${piece}`);
    assert.deepEqual(redisKind.tunnelTo(one(), S(uri)), got, why);
  }
  // No string at all cannot be read either.
  assert.deepEqual(made(one(), {}), { error: `SHOP_CACHE_URI${STRING_TEXTS.cannotRead}` });
});

test('TLS: rediss:// or an asking option needs "tls": true; an entry that names tls wins, and the options are then not used', () => {
  assert.equal(TLS_ASKED, ASKS);
  const asking = [`rediss://:pw@${HOST}`, `redis://:pw@${HOST}?ssl=true`, `redis://:pw@${HOST}?tls=1`, `redis://:pw@${HOST}?ssl_cert_reqs=required`];
  for (const uri of asking) {
    assert.deepEqual(made(one(), S(uri)), { error: `SHOP_CACHE_URI${ASKS}` }, uri);
    const secure = made(one({ tls: true }), S(uri));
    assert.equal(secure.target.tls, true, uri);
    // A weaker tls named on purpose wins too.
    assert.equal(made(one({ tls: false }), S(uri)).target.tls, false, uri);
  }
  // tls false named with rediss://: a plain connection, and the note names rediss as not used; never with tls true.
  assert.deepEqual(made(one({ tls: false }), S(`rediss://:pw@${HOST}`)).notes, ['SHOP_CACHE_URI: not used: rediss']);
  assert.deepEqual(made(one({ tls: false }), S(`rediss://:pw@${HOST}?x=1&connect_timeout=5`)).notes, ['SHOP_CACHE_URI: not used: rediss, connect_timeout and 1 more']);
  assert.deepEqual(made(one({ tls: true }), S(`rediss://:pw@${HOST}`)).notes, []);
  assert.deepEqual(made(one({ tls: false }), S(`redis://:pw@${HOST}`)).notes, []);
  // Asking for nothing passes without a note: the options were read and met.
  const none = made(one(), S(`redis://:pw@${HOST}?ssl=false&tls=no`));
  assert.deepEqual([none.target.tls, none.notes], [false, []]);
  // An option that cannot be read is refused unless the entry names tls; then it is named as not used.
  assert.deepEqual(made(one(), S(`redis://:pw@${HOST}?ssl=sometimes`)), { error: `SHOP_CACHE_URI${STRING_TEXTS.tlsUnknown}` });
  assert.deepEqual(made(one({ tls: true }), S(`rediss://:pw@${HOST}?ssl=sometimes&ssl_cert_reqs=required`)).notes, ['SHOP_CACHE_URI: not used: ssl and 1 more']);
  assert.deepEqual(made(one({ tls: true }), S(`rediss://:pw@${HOST}?sslcert=%2Fc.pem`)).notes, ['SHOP_CACHE_URI: not used: sslcert']);
});

test('redisConnection: options that are not used give a note that names the known ones and counts the rest', () => {
  const got = made(one(), S(`${URI}?connect_timeout=5&x-5b2e=1&protocol_version=3`));
  assert.deepEqual(got.notes, ['SHOP_CACHE_URI: not used: connect_timeout and 2 more']);
  assert.deepEqual(made(one(), S(`redis://${HOST}?x=1`)).notes, ['SHOP_CACHE_URI: not used: 1 option', 'SHOP_CACHE_URI holds no login']);
});

test('hiddenForms: the password of the string as written, decoded and escaped, the user, the whole string; never throws', () => {
  const forms = redisKind.hiddenForms(one(), S(URI));
  for (const text of [PASSWORD, ENCODED, URI, escapeText(PASSWORD), USER]) assert.ok(forms.includes(text), text);
  assert.ok(!forms.includes(HOST), 'the host is not hidden');
  const quoted = 'pw"\\x-5b2e';
  const escaped = redisKind.hiddenForms(one(), S(`redis://:${encodeURIComponent(quoted)}@${HOST}`));
  for (const text of [quoted, escapeText(quoted), encodeURIComponent(quoted)]) assert.ok(escaped.includes(text), text);
  const user = 'us"er-5b2e';
  assert.ok(redisKind.hiddenForms(one(), S(`redis://${encodeURIComponent(user)}:pw-5b2e-long@${HOST}`)).includes(escapeText(user)));
  // With userEnv, the user of the string is not used, and only the values are hidden.
  const named = redisKind.hiddenForms(one({ userEnv: 'U', passwordEnv: 'P' }), S(URI, { U: 'u-entry', P: 'p"entry' }));
  assert.ok(named.includes('p\\"entry') && named.includes('u-entry') && named.includes(PASSWORD), named.join(' '));
  assert.ok(!named.includes(USER));
  // A string that cannot be read, or none, never throws.
  assert.ok(redisKind.hiddenForms(one(), S('redis://u:pw%zz-5b2e@h/0')).includes('pw%zz-5b2e'));
  assert.deepEqual(redisKind.hiddenForms(one(), {}), []);
});

test('the short check: the user of a string (default) gives no warning, a short password does; the user stays hidden', async () => {
  const LONG = 'pw-long-enough-5b2e';
  const lookup = (secrets) => async (name) => ({ value: secrets[name] });
  const shortOf = async (kind, target, secrets) => (await readSecrets(kind, target, lookup(secrets))).shortForms;
  assert.deepEqual(await shortOf(redisKind, one(), S(`redis://default:${LONG}@${HOST}`)), []);
  assert.ok(redisKind.hiddenForms(one(), S(`redis://default:${LONG}@${HOST}`)).includes('default'), 'the user is hidden all the same');
  assert.deepEqual(redisKind.userForms(one(), S(`redis://default:${LONG}@${HOST}`)), ['default']);
  assert.deepEqual(await shortOf(redisKind, one(), S(`redis://default:q7z@${HOST}`)), ['SHOP_CACHE_URI']);
  // A password equal to the user is a password: still warned of.
  assert.deepEqual(redisKind.userForms(one(), S(`redis://default:default@${HOST}`)), []);
  assert.deepEqual(await shortOf(redisKind, one(), S(`redis://default:default@${HOST}`)), ['SHOP_CACHE_URI']);
  // An escaped user: both forms are user forms.
  assert.deepEqual(redisKind.userForms(one(), S(`redis://a%22b:${LONG}@${HOST}`)), ['a"b', 'a\\"b']);
  // No user of the string: with userEnv, without a user, a target of today, a string that cannot be read.
  assert.deepEqual(redisKind.userForms(one({ userEnv: 'U', passwordEnv: 'P' }), S(URI, { U: 'u', P: 'p' })), []);
  assert.deepEqual(redisKind.userForms(one(), S(`redis://:${LONG}@${HOST}`)), []);
  assert.deepEqual(redisKind.userForms(redisKind.validate({ name: 'c', host: 'h' }, 'redis "c"', {}), {}), []);
  assert.deepEqual(redisKind.userForms(one(), S('redis://u:pw%zz@h')), []);
  // postgres shows its user and does not hide it: a short user and a long password give no warning.
  const pg = validateInventory({ postgres: [{ name: 'shop', uriEnv: 'SHOP_DB_URI', allow: ['select ...'] }] }).postgres[0];
  assert.deepEqual(await shortOf(postgres, pg, { SHOP_DB_URI: `postgres://ab:${LONG}@${HOST}/shop` }), []);
  assert.deepEqual(await shortOf(postgres, pg, { SHOP_DB_URI: `postgres://ab:q7z@${HOST}/shop` }), ['SHOP_DB_URI']);
});

// ---------- open, perform and doctor ----------

const ctxOf = (secrets, extra = {}) => ({
  secrets, timeoutMs: 5000, maxBytes: 262144, signal: new AbortController().signal, input: 'GET k', ...extra,
});
const ALLOWED = { allowed: true, rule: 'GET *' };
const GOT = { exitCode: 0, stdout: '"value-of-k"\n', stderr: '' };
const local = (uri) => S(uri.replace(`${HOST}:${PORT}`, `127.0.0.1:${plain.port}`));

test('open: a refused string fails before anything; a good one opens with its notes; nothing is sent', async () => {
  const sent = plain.commands.length;
  for (const [why, uri, text] of REFUSED) {
    assert.deepEqual(await redisKind.open(one(), { secrets: S(uri) }), { ok: false, error: `SHOP_CACHE_URI${text}` }, why);
  }
  assert.deepEqual(await redisKind.open(one(), { secrets: S(URI) }), { ok: true, extras: {} });
  assert.deepEqual(await redisKind.open(one(), { secrets: S(`redis://${HOST}?schema=x`) }), { ok: true, extras: {}, notes: ['SHOP_CACHE_URI: not used: schema', 'SHOP_CACHE_URI holds no login'] });
  assert.equal(plain.commands.length, sent);
});

test('perform and doctor: AUTH with the user and password of the string, SELECT of its db; perform throws a fixed error', async () => {
  const record = redisKind.record({ target: one() }, { reviewed: false });
  const before = plain.commands.length;
  assert.deepEqual(await redisKind.perform(record, ALLOWED, ctxOf(local(URI))), GOT);
  assert.deepEqual(plain.commands.slice(before), [['AUTH', USER, PASSWORD], ['SELECT', '3'], ['GET', 'k']]);
  // A password without a user: AUTH with the password alone; no login: no AUTH; db 0: no SELECT.
  const mark = plain.commands.length;
  assert.deepEqual(await redisKind.perform(record, ALLOWED, ctxOf(S(`redis://:${ENCODED}@127.0.0.1:${plain.port}`))), GOT);
  assert.deepEqual(await redisKind.perform(record, ALLOWED, ctxOf(S(`redis://127.0.0.1:${plain.port}/0`))), GOT);
  assert.deepEqual(plain.commands.slice(mark), [['AUTH', PASSWORD], ['GET', 'k'], ['GET', 'k']]);
  // The entry's own login and db win.
  const own = redisKind.record({ target: one({ db: 5, userEnv: 'U', passwordEnv: 'P' }) }, { reviewed: false });
  const at = plain.commands.length;
  assert.deepEqual(await redisKind.perform(own, ALLOWED, ctxOf({ ...local(URI), U: 'u-entry', P: 'p-entry' })), GOT);
  assert.deepEqual(plain.commands.slice(at), [['AUTH', 'u-entry', 'p-entry'], ['SELECT', '5'], ['GET', 'k']]);
  // The secrets no longer make a connection: a fixed error, and nothing sent.
  const still = plain.commands.length;
  assert.throws(() => redisKind.perform(record, ALLOWED, ctxOf(S(`redis://:pw@127.0.0.1,x/0`))), (err) => err.message === NO_CONNECTION);
  assert.equal(plain.commands.length, still);

  const check = await redisKind.doctor({ kind: 'redis', target: one() }, ctxOf(local(URI)));
  assert.equal(check.ok, true, check.detail);
  assert.deepEqual(plain.commands.slice(-3), [['AUTH', USER, PASSWORD], ['SELECT', '3'], ['PING']]);
  assert.deepEqual(await redisKind.doctor({ kind: 'redis', target: one() }, ctxOf(S(`redis://${USER}@${HOST}`))), {
    ok: false, detail: `SHOP_CACHE_URI${STRING_TEXTS.userWithoutPassword}`,
  });
});

test('doctor hides every hidden part of the string in its detail: the password plain, encoded and escaped, and the user', async () => {
  const echoer = await respServer((words) => (words[0] === 'PING' ? `-ERR ${PASSWORD} ${ENCODED} ${USER} ${URI}\r\n` : '+OK\r\n'));
  servers.push(echoer);
  const check = await redisKind.doctor({ kind: 'redis', target: one() }, ctxOf(S(URI.replace(`${HOST}:${PORT}`, `127.0.0.1:${echoer.port}`))));
  assert.equal(check.ok, false);
  for (const piece of [PASSWORD, ENCODED, USER]) assert.ok(!check.detail.includes(piece), `${piece} in ${check.detail}`);
});

// ---------- TLS through a tunnel ----------

test('rediss through a tunnel: the tunnel goes to the host and port of the string, and the certificate is checked against that host', async () => {
  const good = selfSigned(HOST);
  const wrongCert = selfSigned('other-5b2e.example.test');
  const s = await respServer(simpleAnswer, { tlsOptions: { cert: good.cert, key: good.key } });
  const wrong = await respServer(simpleAnswer, { tlsOptions: { cert: wrongCert.cert, key: wrongCert.key } });
  servers.push(s, wrong);
  tls.setDefaultCACertificates([good.cert, wrongCert.cert]);
  const uri = `rediss://:${ENCODED}@${HOST}:${PORT}/2`;
  const target = redisKind.record({ target: one({ tls: true }) }, { reviewed: false });
  assert.equal(redisKind.tunnelTo(target, S(uri)), `${HOST}:${PORT}`);
  assert.deepEqual(redisKind.tunnelTo(one(), S(uri)), { error: `SHOP_CACHE_URI${ASKS}` });
  const t = sharedTunnelTo('ksproxy-ru-', s.port, `${HOST}:${PORT}`);
  assert.deepEqual(await redisKind.perform(target, ALLOWED, ctxOf(S(uri), { opened: { tunnel: t.tunnel } })), GOT);
  assert.deepEqual(s.commands, [['AUTH', PASSWORD], ['SELECT', '2'], ['GET', 'k']]);
  await noChildLeft(t.pids);
  const w = sharedTunnelTo('ksproxy-ru-', wrong.port, `${HOST}:${PORT}`);
  const refused = await redisKind.perform(target, ALLOWED, ctxOf(S(uri), { opened: { tunnel: w.tunnel } }));
  assert.equal(refused.exitCode, 1);
  assert.deepEqual(wrong.commands, [], 'no password to a server whose certificate is for another name');
  await noChildLeft(w.pids);
  // The doctor of the trial, with the tunnel on the entry as start puts it.
  const d = sharedTunnelTo('ksproxy-ru-', s.port, `${HOST}:${PORT}`);
  const probe = Object.defineProperty({ kind: 'redis', target: one({ tls: true }) }, 'tunnel', { value: d.tunnel, enumerable: false });
  assert.equal((await redisKind.doctor(probe, ctxOf(S(uri)))).ok, true);
  assert.deepEqual(s.commands.slice(-1), [['PING']]);
  await noChildLeft(d.pids);
  tls.setDefaultCACertificates(originalCAs);
});

// ---------- through start ----------

function filesUnder(dir) {
  if (!fs.existsSync(dir)) return [];
  return fs.readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) return filesUnder(full);
    return entry.isFile() ? [full] : [];
  });
}
const notIn = (texts, pieces) => {
  for (const text of texts) {
    for (const piece of pieces) {
      const found = /^\d+$/.test(piece) ? new RegExp(`(^|\\D)${piece}(\\D|$)`).test(text) : text.includes(piece);
      assert.ok(!found, `${piece} in: ${text.slice(0, 300)}`);
    }
  }
};

async function redisWorld(entries, extraEnv = {}) {
  const world = await makeWorld({ extraEnv: { NO_COLOR: '1', ...extraEnv } });
  const file = path.join(world.env.KSPROXY_CONFIG_DIR, 'inventory.json');
  const { secrets, ...rest } = entries;
  fs.writeFileSync(file, JSON.stringify({ ...JSON.parse(fs.readFileSync(file, 'utf8')), ...rest, ...(secrets ? { secrets } : {}) }));
  world.agentEnv = { ...world.env };
  for (const name of Object.keys(extraEnv)) delete world.agentEnv[name];
  world.controlSocket = path.join(world.socketDir, 'ctl-sock');
  return world;
}
const ownTexts = (world, run) => [run.proc.stdout.text, run.proc.stderr.text, ...filesUnder(path.join(world.base, 'st')).map((file) => fs.readFileSync(file, 'utf8'))];

// A server that echoes every word of a command back, so that a password that reaches the agent would show.
const echoAnswer = (words) => {
  const name = words[0].toUpperCase();
  if (name === 'AUTH' || name === 'SELECT') return '+OK\r\n';
  const text = `${words.join(' ')} ${PASSWORD} ${ENCODED} ${USER}`;
  return `$${Buffer.byteLength(text)}\r\n${text}\r\n`;
};

test('start: the string from a variable and from a command reaches the server; no part of it in a record, the password in no output', LIMIT, async () => {
  const echo = await respServer(echoAnswer);
  servers.push(echo);
  const local5 = `redis://${USER}:${ENCODED}@127.0.0.1:${echo.port}/3`;
  const world = await redisWorld({
    redis: [
      {
        name: 'cache', uriEnv: 'SHOP_CACHE_URI', allow: ['regex(.*)'], description: 'cache',
      },
      { name: 'cmd', uriEnv: 'CMD_CACHE_URI', allow: ['regex(.*)'] },
    ],
    secrets: { CMD_CACHE_URI: { command: [process.execPath, fakeSecretCmd] } },
  }, {
    SHOP_CACHE_URI: `${local5}?connect_timeout=5`,
    FAKE_SECRET_OUT: Buffer.from(`redis://:${ENCODED}@127.0.0.1:${echo.port}\n`).toString('base64'),
  });
  const run = launch(world, { redis: ['cache', 'cmd'] }, { limits: NO_LATE_OPENING });
  try {
    await ready(run);
    const err = run.proc.stderr.text;
    // The opening line is in the audit log; the screen names the variable only in the line on what is not used.
    assert.deepEqual(openingsOf(world.auditLog, 'cache'), ['connection string from SHOP_CACHE_URI']);
    assert.deepEqual(openingsOf(world.auditLog, 'cmd'), ['connection string from CMD_CACHE_URI']);
    assert.match(err, /\nrds +UP +cache +cache +1 rule\nrds +WARN +cache +SHOP_CACHE_URI: not used: connect_timeout\n/);
    assert.match(err, rowRe('rds', 'UP', 'cmd', '1 rule'));
    const replies = [];
    const before = echo.commands.length;
    for (const [target, command] of [['cache', `GET ${PASSWORD.replace(/[#?%]/g, '')}`], ['cmd', 'GET k'], ['cache', 'ACL WHOAMI']]) {
      const reply = await callTool('redis_command', { target, command }, world.agentEnv);
      replies.push(reply);
    }
    assert.deepEqual(echo.commands.slice(before, before + 3), [['AUTH', USER, PASSWORD], ['SELECT', '3'], ['GET', PASSWORD.replace(/[#?%]/g, '')]]);
    assert.deepEqual(echo.commands.slice(before + 3, before + 5), [['AUTH', PASSWORD], ['GET', 'k']]);
    assert.equal(replies[1].isError, false, replies[1].text);
    replies.push(await callTool('list_targets', {}, world.agentEnv));
    const recorded = JSON.parse(fs.readFileSync(path.join(world.sessionDir, 'session.json'), 'utf8')).targets;
    const cache = recorded.find((t) => t.name === 'cache');
    assert.deepEqual([cache.host, cache.port, cache.db, cache.userEnv, cache.passwordEnv, cache.uriEnv, cache.tlsNamed], [null, null, null, null, null, 'SHOP_CACHE_URI', false]);
    notIn(replies.map((reply) => reply.text), [PASSWORD, ENCODED, escapeText(PASSWORD)]);
    // The user of a string is hidden in the answers of its own target, as the value of userEnv is.
    notIn([replies[0].text, replies[2].text], [USER]);
    assert.match(replies[2].text, /^exit code: 0\n--- stdout ---\n"ACL WHOAMI \[hidden\] \[hidden\] \[hidden\]"$/);
  } finally {
    assert.equal(await stopWith(run), 0);
  }
  // The command of the agent is its own text, which the screen and the audit log show as it sent it.
  const own = ownTexts(world, run).map((text) => text.split(`GET ${PASSWORD.replace(/[#?%]/g, '')}`).join(''));
  notIn(own, [...PIECES, String(echo.port)].filter((piece) => piece !== String(PORT)));
});

test('start: each refused string skips its target with its text, and no piece of it is in any text', LIMIT, async () => {
  const pick = REFUSED.filter(([why]) => ['two lines', 'a password that would be a port', 'several servers', 'the option host', 'rediss without tls on the target', 'a user without a password', 'a db that is no number'].includes(why));
  const variable = (i) => `BAD_${i}_URI`;
  const world = await redisWorld({
    redis: pick.map((_, i) => ({ name: `bad${i}`, uriEnv: variable(i), allow: ['GET *'] })),
  }, Object.fromEntries(pick.map(([, uri], i) => [variable(i), uri])));
  const run = launch(world, { redis: pick.map((_, i) => `bad${i}`) });
  assert.equal(await run.done, 1);
  const err = run.proc.stderr.text;
  pick.forEach(([why, , text], i) => {
    assert.match(err, rowRe('rds', 'SKIPPED', `bad${i}`, `${variable(i)}${text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}`), why);
  });
  notIn(ownTexts(world, run), REFUSED_PIECES);
});

test('start: a reconnect reads the string again, and the new server is used from then on', LIMIT, async () => {
  const valueFile = path.join(tempDir('ks-redis-again-'), 'value');
  trackDir(path.dirname(valueFile));
  fs.writeFileSync(valueFile, `redis://:pw-first-5b2e@127.0.0.1:${plain.port}/1`);
  const world = await redisWorld({
    redis: [{ name: 'cache', uriEnv: 'SHOP_CACHE_URI', allow: ['GET *'] }],
    secrets: { SHOP_CACHE_URI: { command: [process.execPath, fakeSecretCmd] } },
  }, { FAKE_SECRET_OUT_FILE: valueFile });
  const run = launch(world, { redis: ['cache'] }, { limits: { followMs: 50 } });
  try {
    await ready(run);
    await waitFor(() => fs.existsSync(world.controlSocket), 20000, 'the control socket');
    const first = plain.commands.length;
    assert.equal((await callTool('redis_command', { target: 'cache', command: 'GET a' }, world.agentEnv)).isError, false);
    assert.deepEqual(plain.commands.slice(first), [['AUTH', 'pw-first-5b2e'], ['SELECT', '1'], ['GET', 'a']]);
    fs.writeFileSync(valueFile, `redis://other_5b2e:pw-other-5b2e@127.0.0.1:${other.port}/4`);
    const messages = [];
    assert.deepEqual(await askControl(world.controlSocket, 'cache', (message) => messages.push(message)), { end: 0 }, JSON.stringify(messages));
    // The core says that the server changed: once, to the command, on the screen of start and in the audit log.
    const moved = 'now connects to another server (SHOP_CACHE_URI changed)';
    assert.deepEqual(messages.filter((message) => JSON.stringify(message).includes('another server')), [{ error: `rds cache WARN ${moved}` }]);
    assert.equal(run.proc.stderr.text.split('another server').length, 2, run.proc.stderr.text);
    assert.match(run.proc.stderr.text, /rds +cache +WARN +now connects to another server \(SHOP_CACHE_URI changed\)\n/);
    const audited = fs.readFileSync(world.auditLog, 'utf8').trim().split('\n').map((line) => JSON.parse(line))
      .filter((entry) => entry.message === moved);
    assert.deepEqual(audited.map(({ event, target }) => [event, target]), [['target_warn', 'cache']]);
    const at = other.commands.length;
    const still = plain.commands.length;
    assert.equal((await callTool('redis_command', { target: 'cache', command: 'GET b' }, world.agentEnv)).isError, false);
    assert.deepEqual(other.commands.slice(at), [['AUTH', 'other_5b2e', 'pw-other-5b2e'], ['SELECT', '4'], ['GET', 'b']]);
    assert.equal(plain.commands.length, still, 'the old server gets nothing more');
  } finally {
    assert.equal(await stopWith(run), 0);
  }
  notIn(ownTexts(world, run), ['pw-first-5b2e', 'other_5b2e', 'pw-other-5b2e', String(other.port)]);
});

test('start: "tls": false with rediss:// uses the plain socket and names rediss as not used; the user default gives no short warning', LIMIT, async () => {
  const world = await redisWorld({
    redis: [{
      name: 'plain', uriEnv: 'SHOP_CACHE_URI', tls: false, allow: ['GET *'],
    }],
  }, { SHOP_CACHE_URI: `rediss://default:pw-long-enough-5b2e@127.0.0.1:${plain.port}/1` });
  const run = launch(world, { redis: ['plain'] });
  try {
    await ready(run);
    const err = run.proc.stderr.text;
    assert.match(err, /\nrds +UP +plain +1 rule\nrds +WARN +plain +SHOP_CACHE_URI: not used: rediss\n/);
    assert.ok(!/holds a secret/.test(err), err);
    const before = plain.commands.length;
    assert.equal((await callTool('redis_command', { target: 'plain', command: 'GET k' }, world.agentEnv)).isError, false);
    assert.deepEqual(plain.commands.slice(before), [['AUTH', 'default', 'pw-long-enough-5b2e'], ['SELECT', '1'], ['GET', 'k']]);
  } finally {
    assert.equal(await stopWith(run), 0);
  }
  notIn(ownTexts(world, run), ['pw-long-enough-5b2e']);
});

test('ksproxy doctor: a target with a string passes, and nothing of the string is on the screen', async () => {
  const world = await redisWorld({ redis: [{ name: 'cache', uriEnv: 'SHOP_CACHE_URI', allow: ['GET *'] }] }, {
    SHOP_CACHE_URI: `redis://${USER}:${ENCODED}@127.0.0.1:${plain.port}/3?connect_timeout=5`,
  });
  const proc = fakeProcess();
  const code = await main(['doctor', '--redis', 'cache'], world.env, { process: proc });
  assert.equal(code, 0, proc.stdout.text);
  assert.match(proc.stdout.text, /rds +cache +OK/);
  assert.match(proc.stdout.text, /rds +cache +WARN +SHOP_CACHE_URI: not used: connect_timeout\n/);
  notIn([proc.stdout.text, proc.stderr.text], [USER, PASSWORD, ENCODED, String(plain.port)]);
});

test('start: a redis target with a string behind a tunnel: the tunnel goes to the host and port of the string', LIMIT, async () => {
  const s = await respServer(simpleAnswer);
  servers.push(s);
  const world = await redisWorld({
    redis: [
      { name: 'far', uriEnv: 'SHOP_CACHE_URI', allow: ['GET *', 'PING'], tunnel: { host: 'bastion1' } },
      { name: 'strict', uriEnv: 'STRICT_CACHE_URI', allow: ['GET *'], tunnel: { host: 'bastion1' } },
      { name: 'six', uriEnv: 'SIX_CACHE_URI', allow: ['GET *', 'PING'], tunnel: { host: 'bastion1' } },
    ],
  }, {
    SHOP_CACHE_URI: `redis://:${ENCODED}@${HOST}:${PORT}/2`,
    STRICT_CACHE_URI: `rediss://:p4ss-5b2e@${HOST}/0`,
    SIX_CACHE_URI: `redis://:${ENCODED}@[2001:db8::5b2e]:7001/5`,
    [key('FAKE_SSH_STREAM_PORT')]: String(s.port),
    [key('HEALTH_MS')]: '600000',
  });
  world.env[key('FAKE_SSH_LOG')] = path.join(world.base, 'ssh.log');
  world.env[key('FAKE_SSH_PID_LOG')] = path.join(world.base, 'pids');
  const run = launch(world, { redis: ['far', 'strict', 'six'] });
  try {
    await ready(run);
    const err = run.proc.stderr.text;
    // The OPENING row (at once, for a route) has no connection; the audit log keeps the opening line.
    assert.match(err, rowRe('rds', 'OPENING', 'far'));
    assert.deepEqual(openingsOf(world.auditLog, 'far'), ['connection string from SHOP_CACHE_URI, through bastion1']);
    assert.match(err, rowRe('rds', 'SKIPPED', 'strict', `STRICT_CACHE_URI${ASKS.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}`));
    assert.ok(fs.readFileSync(world.env[key('FAKE_SSH_LOG')], 'utf8').includes(`"-W","${HOST}:${PORT}"`));
    const before = s.commands.length;
    const reply = await callTool('redis_command', { target: 'far', command: 'GET k' }, world.agentEnv);
    assert.deepEqual(reply, { text: 'exit code: 0\n--- stdout ---\n"value-of-k"', isError: false });
    assert.deepEqual(s.commands.slice(before), [['AUTH', PASSWORD], ['SELECT', '2'], ['GET', 'k']]);
    // An IPv6 host of the string: the tunnel goes to it in brackets, and the call goes through the tunnel.
    assert.ok(fs.readFileSync(world.env[key('FAKE_SSH_LOG')], 'utf8').includes('"-W","[2001:db8::5b2e]:7001"'));
    const six = s.commands.length;
    assert.equal((await callTool('redis_command', { target: 'six', command: 'GET k' }, world.agentEnv)).isError, false);
    assert.deepEqual(s.commands.slice(six), [['AUTH', PASSWORD], ['SELECT', '5'], ['GET', 'k']]);
  } finally {
    await stopWith(run);
  }
  notIn(ownTexts(world, run), [PASSWORD, ENCODED, 'p4ss-5b2e', HOST, String(PORT), '2001:db8::5b2e', '7001']);
  await noChildLeft(world.env[key('FAKE_SSH_PID_LOG')], 'every ssh to end');
});
