import test, { after, before } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import httpKind from '../src/kinds/http/index.js';
import { InventoryError, validateInventory } from '../src/inventory.js';
import {
  checkHeaderFields, headerNameRefusal, headerWarnings,
} from '../src/checks.js';
import {
  authHeader, authProblem, authVariables, encodedForms, extraHeaders, schemePrefix, secretHeadersProblem, send,
} from '../src/kinds/engines/http.js';
import { callTool } from '../src/tools.js';
import { askControl } from '../src/control.js';
import { controlSocketPath } from '../src/paths.js';
import { main } from '../src/cli.js';
import {
  cleanupAll, fakeProcess, launch, makeWorld, ready, stopWith, waitFor,
} from './start-helpers.js';
import { openingsOf } from './start-rows.js';

// Task 2 of the wide support: auth.scheme with tokenEnv, secretHeaders and headers of an http target, and the checks that
// the mcp kind shares (checkHeaderFields, headerNameRefusal, headerWarnings).

const one = (entry) => validateInventory({ http: [{ name: 'g', baseUrl: 'https://h.example.com', ...entry }] }).http[0];
const fails = (entry, message) => assert.throws(() => one(entry), (err) => {
  assert.ok(err instanceof InventoryError);
  assert.equal(err.message, message);
  return true;
});
const cases = (name) => [name, name.toUpperCase(), name.toLowerCase()];

// Every name of the table that an http target refuses, with the group that says why.
const REFUSED = {
  connection: ['Host', 'Connection', 'Keep-Alive', 'TE', 'Trailer', 'Transfer-Encoding', 'Upgrade', 'Expect', 'Content-Length', 'Proxy-Authorization', 'Proxy-Connection', 'Proxy-X'],
  body: ['Accept-Encoding', 'Content-Type', 'Content-Encoding', 'Range'],
  login: ['Authorization', 'Cookie', 'Cookie2', 'Set-Cookie'],
  route: ['X-HTTP-Method-Override', 'X-HTTP-Method', 'X-Method-Override', 'X-Original-Method', 'X-Original-URL', 'X-Original-URI', 'X-Rewrite-URL', 'X-HTTP-Host-Override', 'X-Original-Host', 'X-Host'],
  who: ['Origin', 'Referer', 'Forwarded', 'Via', 'X-Real-IP', 'X-Forwarded-For', 'X-Forwarded-Host', 'Sec-Fetch-Mode', 'Sec-CH-UA'],
};
const WHY = {
  connection: 'is set by ksproxy or by Node for the connection, so it is refused',
  body: 'is set by ksproxy for the body and the answer, so it is refused',
  login: 'is a login: give it through "auth", not as a header',
  route: 'is a name that can make the server use another method, path or host than the rule allowed, so it is refused',
  who: 'says who asks or from where, so it is refused',
  mcp: 'is set by ksproxy for an MCP server, so it is refused',
};

test('every refused name is refused in three letter cases, in headers and in secretHeaders, with the reason of its group', () => {
  for (const [group, names] of Object.entries(REFUSED)) {
    for (const name of names.flatMap(cases)) {
      fails({ headers: { [name]: 'x' } }, `http "g": headers["${name}"]: ${WHY[group]}`);
      fails({ secretHeaders: { [name]: 'SOME_VAR' } }, `http "g": secretHeaders["${name}"]: ${WHY[group]}`);
    }
  }
  // accept is allowed as a plain header, and refused as a secret one.
  for (const name of cases('Accept')) {
    assert.deepEqual(one({ headers: { [name]: 'application/vnd.api+json' } }).headers, { [name]: 'application/vnd.api+json' });
    fails({ secretHeaders: { [name]: 'SOME_VAR' } }, `http "g": secretHeaders["${name}"]: ${WHY.body}`);
  }
  // The names of the group mcp are not refused for http, and are for mcp.
  for (const name of ['MCP-Session-Id', 'mcp-protocol-version', 'Last-Event-ID', 'LAST-EVENT-ID']) {
    assert.deepEqual(one({ headers: { [name]: 'v' } }).headers, { [name]: 'v' }, name);
    assert.throws(() => checkHeaderFields({ headers: { [name]: 'v' } }, 'w', { mcp: true }), { message: `w: headers["${name}"]: ${WHY.mcp}` });
    assert.throws(() => checkHeaderFields({ secretHeaders: { [name]: 'V' } }, 'w', { mcp: true }), { message: `w: secretHeaders["${name}"]: ${WHY.mcp}` });
  }
  // For mcp, accept is refused in plain headers too.
  assert.throws(() => checkHeaderFields({ headers: { Accept: 'x' } }, 'w', { mcp: true }), { message: `w: headers["Accept"]: ${WHY.body}` });
  assert.equal(headerNameRefusal('Accept', { mcp: false, plain: true }), null);
  assert.equal(headerNameRefusal('Accept', { mcp: false, plain: false }), WHY.body);
  assert.equal(headerNameRefusal('Accept', { mcp: true, plain: true }), WHY.body);
  assert.equal(headerNameRefusal('X-Scope-OrgID', { mcp: true, plain: true }), null);
  assert.equal(headerNameRefusal('mcp-x', { mcp: false, plain: true }), null);
});

test('two names that differ only in letter case are refused, also across the two fields and beside auth.headerName', () => {
  fails({ headers: { 'X-One': 'a', 'x-one': 'b' } }, 'http "g": headers["x-one"]: the name is also given in headers["X-One"]; names that differ only in letter case are the same name');
  fails({ secretHeaders: { 'DD-Key': 'A_VAR', 'dd-KEY': 'B_VAR' } }, 'http "g": secretHeaders["dd-KEY"]: the name is also given in secretHeaders["DD-Key"]; names that differ only in letter case are the same name');
  fails({ secretHeaders: { 'X-One': 'A_VAR' }, headers: { 'x-ONE': 'b' } }, 'http "g": headers["x-ONE"]: the name is also given in secretHeaders["X-One"]; names that differ only in letter case are the same name');
  fails({ auth: { headerName: 'X-Key', headerEnv: 'K_VAR' }, headers: { 'x-key': 'b' } }, 'http "g": headers["x-key"]: the name is also given in auth.headerName; names that differ only in letter case are the same name');
  fails({ auth: { headerName: 'X-Key', headerEnv: 'K_VAR' }, secretHeaders: { 'X-KEY': 'B_VAR' } }, 'http "g": secretHeaders["X-KEY"]: the name is also given in auth.headerName; names that differ only in letter case are the same name');
  const fine = one({ auth: { headerName: 'X-Key', headerEnv: 'K_VAR' }, secretHeaders: { 'X-Other': 'B_VAR' }, headers: { 'X-Third': 'c' } });
  assert.deepEqual(fine.secretHeaders, { 'X-Other': 'B_VAR' });
  assert.deepEqual(fine.headers, { 'X-Third': 'c' });
  // A scheme form carries no header name of its own: Authorization is refused anyway.
  assert.deepEqual(one({ auth: { scheme: 'GenieKey', tokenEnv: 'K_VAR' }, headers: { 'X-A': 'a' } }).headers, { 'X-A': 'a' });
});

test('headers: 1 to 16 entries, each 1 to 256 printable ASCII characters without a space at its ends', () => {
  const at = (name) => `http "g": headers["${name}"]: must be 1 to 256 printable ASCII characters, with no space at its ends`;
  for (const value of ['a\r\nb', 'a\nb', 'a\u0000b', 'café', 'tab\there', '', ' lead', 'trail ', 'x'.repeat(257), 5, null, true, ['a'], { a: 1 }]) {
    fails({ headers: { 'X-Plain': value } }, at('X-Plain'));
  }
  assert.deepEqual(one({ headers: { 'X-Plain': 'x'.repeat(256) } }).headers, { 'X-Plain': 'x'.repeat(256) });
  assert.deepEqual(one({ headers: { 'X-Plain': 'two words' } }).headers, { 'X-Plain': 'two words' });
  const sixteen = Object.fromEntries(Array.from({ length: 16 }, (_, i) => [`X-N${i}`, 'v']));
  assert.equal(Object.keys(one({ headers: sixteen }).headers).length, 16);
  fails({ headers: { ...sixteen, 'X-N16': 'v' } }, 'http "g": headers: must be an object of 1 to 16 entries');
  for (const headers of [{}, [], 'x', null, 5, ['X-A']]) fails({ headers }, 'http "g": headers: must be an object of 1 to 16 entries');
  const eight = Object.fromEntries(Array.from({ length: 8 }, (_, i) => [`X-S${i}`, `VAR_${i}`]));
  assert.equal(Object.keys(one({ secretHeaders: eight }).secretHeaders).length, 8);
  fails({ secretHeaders: { ...eight, 'X-S8': 'VAR_8' } }, 'http "g": secretHeaders: must be an object of 1 to 8 entries');
  for (const secretHeaders of [{}, [], 'x', null]) fails({ secretHeaders }, 'http "g": secretHeaders: must be an object of 1 to 8 entries');
  // A name that is no header name is not shown.
  for (const name of ['X Key', 'café', 'X:Key', '', 'x'.repeat(65)]) {
    fails({ headers: { 'X-Ok': 'a', [name]: 'v' } }, 'http "g": headers[#2]: a header name is letters, digits and "-", 1 to 64 characters');
  }
  fails({ secretHeaders: { 'bad name': 'V_AR' } }, 'http "g": secretHeaders[#1]: a header name is letters, digits and "-", 1 to 64 characters');
  // The variable of secretHeaders is checked as every other.
  fails({ secretHeaders: { 'X-Key': 'lower' } }, 'http "g": secretHeaders["X-Key"]: must be the name of an environment variable (capitals, digits and "_") that does not start with KSPROXY_');
  fails({ secretHeaders: { 'X-Key': 5 } }, 'http "g": secretHeaders["X-Key"]: must be the name of an environment variable (capitals, digits and "_") that does not start with KSPROXY_');
  fails({ secretHeaders: { 'X-Key': 'HOME' } }, 'http "g": secretHeaders["X-Key"]: HOME is a variable the session needs; name a variable that must hold only the header value');
  // The shape of the target: the fields only when the entry has them, in the order headers hold them.
  const target = one({ headers: { 'X-Scope-OrgID': 'team1' }, secretHeaders: { 'DD-API-KEY': 'DD_API_KEY' } });
  assert.deepEqual(Object.keys(target), ['kind', 'name', 'baseUrl', 'auth', 'secretHeaders', 'headers', 'description', 'allow', 'block']);
  assert.equal('headers' in one({}), false);
  assert.equal('secretHeaders' in one({}), false);
});

test('a plain header that looks like a secret is refused, a weak one is a warning, and the value is never named', () => {
  const strong = [['X-Api-Key', 'abcdefghijkl'], ['X-Token', 'a'.repeat(12)], ['X-Any', 'ghp_abcdefghijklmnop'], ['X-Any', 'Bearer abcdefghijklmnop'], ['Authorization-Token', 'x'.repeat(40)]];
  for (const [name, value] of strong) {
    fails({ headers: { [name]: value } }, `http "g": headers["${name}"]: looks like a secret; remember it with ksproxy secrets set NAME and name it in "credentials": { "headers": { ... } }`);
  }
  for (const [name, value] of [['X-Atlassian-Token', 'no-check'], ['X-CSRF-Token', 'Fetch'], ['X-Api-Key', 'abc']]) {
    assert.deepEqual(one({ headers: { [name]: value } }).headers, { [name]: value });
    assert.deepEqual(httpKind.ruleWarnings(one({ headers: { [name]: value } })), [
      `headers["${name}"]: looks like a secret; a plain value is sent as written and is not hidden, so a secret belongs in "credentials": { "headers": { ... } }`,
    ]);
  }
  const maybe = 'abcdefghij0123456789klmnop';
  assert.deepEqual(httpKind.ruleWarnings(one({ headers: { 'X-Thing': maybe } })).length, 1);
  for (const [name, value] of [['Notion-Version', '2022-06-28'], ['X-Scope-OrgID', 'team1'], ['X-Auth-Type', 'something-long-here'], ['X-Gitlab-Mcp-Server-Read-Only', 'true']]) {
    assert.deepEqual(httpKind.ruleWarnings(one({ headers: { [name]: value } })), [], name);
  }
  assert.deepEqual(headerWarnings(undefined), []);
  assert.deepEqual(headerWarnings({ 'X-Atlassian-Token': 'no-check' }, 'mcp headers'), ['mcp headers["X-Atlassian-Token"]: looks like a secret; a plain value is sent as written and is not hidden, so a secret belongs in "credentials": { "headers": { ... } }']);
  assert.deepEqual(headerWarnings({ 'bad name': 'abcdefghij0123456789klmnop' }), ['headers[#1]: looks like a secret; a plain value is sent as written and is not hidden, so a secret belongs in "credentials": { "headers": { ... } }']);
});

test('auth.scheme with tokenEnv: the scheme is letters and a dash, at most 32, with one space and name= at most; Bearer and Basic say the field to use', () => {
  for (const scheme of ['GenieKey', 'Token token=', 'Api-Key', 'SSWS', '', 'K'.repeat(32), 'Splunk', 'DD-Key key=']) {
    assert.deepEqual(one({ auth: { scheme, tokenEnv: 'K_VAR' } }).auth, { scheme, tokenEnv: 'K_VAR' }, scheme);
  }
  const shape = 'http "g": auth.scheme: must be letters and "-", at most 32 characters, and then, when the service wants it, one space and name= (Token token=); "" sends the key alone';
  for (const scheme of ['Key2', 'Key1 token=', 'K'.repeat(33), 'Two Words', 'Token token', 'Token  token=', ' Token', 'Token ', 'Token token=x', 'café', 'A_B', 'A:B', 5, null, ['GenieKey'], 'Key\n', 'Token token=\n']) {
    fails({ auth: { scheme, tokenEnv: 'K_VAR' } }, shape);
  }
  for (const scheme of cases('Bearer')) {
    fails({ auth: { scheme, tokenEnv: 'K_VAR' } }, `http "g": auth.scheme: ${scheme} is sent by "bearerEnv": use auth {"bearerEnv": NAME}`);
  }
  for (const scheme of [...cases('Basic'), 'Bearer token=', 'basic user=']) {
    const word = scheme.split(' ')[0];
    const use = word.toLowerCase() === 'bearer' ? 'is sent by "bearerEnv": use auth {"bearerEnv": NAME}'
      : 'is sent by "basicUserEnv" and "basicPasswordEnv": use auth {"basicUserEnv": NAME, "basicPasswordEnv": NAME}';
    fails({ auth: { scheme, tokenEnv: 'K_VAR' } }, `http "g": auth.scheme: ${word} ${use}`);
  }
  fails({ auth: { scheme: 'GenieKey', tokenEnv: 'PATH' } }, 'http "g": auth.tokenEnv: PATH is a variable the session needs; name a variable that must hold only the key');
  fails({ auth: { scheme: 'GenieKey', tokenEnv: 'lower' } }, 'http "g": auth.tokenEnv: must be the name of an environment variable (capitals, digits and "_") that does not start with KSPROXY_');
  fails({ auth: { scheme: 'GenieKey' } }, 'http "g": auth: must be {"bearerEnv": NAME}, {"basicUserEnv": NAME, "basicPasswordEnv": NAME}, {"headerName": HEADER, "headerEnv": NAME} or {"scheme": SCHEME, "tokenEnv": NAME}');
  fails({ auth: { scheme: 'GenieKey', tokenEnv: 'K', bearerEnv: 'T' } }, 'http "g": auth: must be {"bearerEnv": NAME}, {"basicUserEnv": NAME, "basicPasswordEnv": NAME}, {"headerName": HEADER, "headerEnv": NAME} or {"scheme": SCHEME, "tokenEnv": NAME}');
});

test('the engine: the scheme header, the variable that holds the scheme already, the secret headers and the forms to hide', () => {
  assert.equal(schemePrefix('GenieKey'), 'GenieKey ');
  assert.equal(schemePrefix('Token token='), 'Token token=');
  assert.equal(schemePrefix(''), '');
  const auth = { scheme: 'GenieKey', tokenEnv: 'K_VAR' };
  assert.deepEqual(authVariables(auth), ['K_VAR']);
  assert.deepEqual(authHeader(auth, { K_VAR: 'abc123' }), { authorization: 'GenieKey abc123' });
  assert.deepEqual(authHeader({ scheme: 'Token token=', tokenEnv: 'K_VAR' }, { K_VAR: 'abc123' }), { authorization: 'Token token=abc123' });
  assert.deepEqual(authHeader({ scheme: '', tokenEnv: 'K_VAR' }, { K_VAR: 'abc123' }), { authorization: 'abc123' });
  assert.equal(authProblem(auth, { K_VAR: 'abc123' }), null);
  assert.equal(authProblem({ scheme: '', tokenEnv: 'K_VAR' }, { K_VAR: 'GenieKey abc' }), null);
  assert.equal(authProblem(auth, { K_VAR: 'GenieKeyabc' }), null, 'a word that only starts like the scheme is a key');
  for (const value of ['GenieKey abc', 'geniekey abc', 'GENIEKEY  abc', 'GenieKey ']) {
    assert.equal(authProblem(auth, { K_VAR: value }), 'K_VAR already starts with "GenieKey"; the variable holds the key alone', value);
  }
  assert.equal(authProblem({ scheme: 'Token token=', tokenEnv: 'K_VAR' }, { K_VAR: 'Token token=abc' }), 'K_VAR already starts with "Token token="; the variable holds the key alone');
  assert.equal(authProblem({ scheme: 'GenieKey', tokenEnv: 'K_VAR' }, { K_VAR: ' GenieKey abc' }), 'K_VAR already starts with "GenieKey"; the variable holds the key alone');
  for (const value of ['', 'a\r\nb', 'café', 'a\u0000b']) assert.equal(authProblem(auth, { K_VAR: value }), 'K_VAR holds a character that is not allowed');

  assert.equal(secretHeadersProblem(undefined, {}), null);
  assert.equal(secretHeadersProblem({ 'X-A': 'A_VAR', 'X-B': 'B_VAR' }, { A_VAR: 'a', B_VAR: 'b c' }), null);
  assert.equal(secretHeadersProblem({ 'X-A': 'A_VAR', 'X-B': 'B_VAR' }, { A_VAR: 'a', B_VAR: 'b\r\nX: y' }), 'B_VAR holds a character that is not allowed');
  assert.equal(secretHeadersProblem({ 'X-A': 'A_VAR' }, { A_VAR: '   ' }), 'A_VAR is empty or holds only spaces');
  assert.equal(secretHeadersProblem({ 'X-A': 'A_VAR' }, { A_VAR: 'café' }), 'A_VAR holds a character that is not allowed');
  assert.equal(secretHeadersProblem({ 'X-A': 'A_VAR' }, { A_VAR: '' }), 'A_VAR is empty or holds only spaces');
  assert.equal(secretHeadersProblem({ 'X-A': 'A_VAR' }, { A_VAR: ' \t ' }), 'A_VAR holds a character that is not allowed');

  assert.deepEqual(extraHeaders({}, {}), {});
  assert.deepEqual(extraHeaders({ headers: { 'X-Scope-OrgID': 'team1' } }, {}), { 'x-scope-orgid': 'team1' });
  assert.deepEqual(extraHeaders({ secretHeaders: { 'DD-API-KEY': 'A_VAR' } }, { A_VAR: 'secret one' }), { 'dd-api-key': 'secret one' });
  assert.deepEqual(extraHeaders({ headers: { 'X-A': 'a' }, secretHeaders: { 'X-B': 'B_VAR' } }, { B_VAR: 'b' }), { 'x-a': 'a', 'x-b': 'b' });

  // Hidden: the whole text of the header, the key trimmed, and what the secret headers add.
  assert.deepEqual(encodedForms(auth, { K_VAR: '  key  ' }).filter((form) => form.includes('key') && form !== '  key  ' && !form.includes('\\')), ['GenieKey   key  ', 'GenieKey   key', 'key']);
  assert.deepEqual(encodedForms({ scheme: '', tokenEnv: 'K_VAR' }, { K_VAR: 'plainkey' }), []);
  assert.deepEqual(encodedForms(null, { A: ' x ' }, [' extra '].map((form) => form.trim())).slice(0, 1), ['extra']);
});

test('the kind: opening line, secrets with each variable once, record with names only, open and warnings', () => {
  const target = (extra = {}) => ({
    kind: 'http', name: 'g', baseUrl: 'https://h.example.com/', auth: null, description: '', allow: ['GET /x'], block: [], ...extra,
  });
  assert.equal(httpKind.openingMessage(target({ auth: { scheme: 'GenieKey', tokenEnv: 'K_VAR' } })), 'https://h.example.com/, key with scheme GenieKey from K_VAR');
  assert.equal(httpKind.openingMessage(target({ auth: { scheme: '', tokenEnv: 'K_VAR' } })), 'https://h.example.com/, key alone from K_VAR');
  assert.equal(httpKind.openingMessage(target({ headers: { 'X-Scope-OrgID': 'team1' }, secretHeaders: { 'DD-API-KEY': 'A_VAR' } })), 'https://h.example.com/, no auth');
  assert.deepEqual(httpKind.secrets(target({ auth: { scheme: 'S', tokenEnv: 'K_VAR' }, secretHeaders: { 'X-A': 'A_VAR', 'X-B': 'K_VAR', 'X-C': 'A_VAR' } })), { env: ['K_VAR', 'A_VAR'], files: [] });
  assert.deepEqual(httpKind.secrets(target({ secretHeaders: { 'X-A': 'A_VAR' } })), { env: ['A_VAR'], files: [] });
  assert.deepEqual(httpKind.open(target({ secretHeaders: { 'X-A': 'A_VAR' } }), { secrets: { A_VAR: 'ok' } }), { ok: true, extras: {} });
  assert.deepEqual(httpKind.open(target({ secretHeaders: { 'X-A': 'A_VAR' } }), { secrets: { A_VAR: 'a\nb' } }), { ok: false, error: 'A_VAR holds a character that is not allowed' });
  assert.deepEqual(httpKind.open(target({ auth: { scheme: 'S', tokenEnv: 'K_VAR' }, secretHeaders: { 'X-A': 'A_VAR' } }), { secrets: { K_VAR: 'S k', A_VAR: 'a\nb' } }), { ok: false, error: 'K_VAR already starts with "S"; the variable holds the key alone' });
  const rec = httpKind.record({ target: target({ headers: { 'X-Scope-OrgID': 'team1' }, secretHeaders: { 'DD-API-KEY': 'A_VAR' } }) }, { reviewed: false });
  assert.deepEqual(rec.headers, ['X-Scope-OrgID']);
  assert.deepEqual(rec.secretHeaders, ['DD-API-KEY']);
  assert.ok(!JSON.stringify(rec).includes('team1'));
  assert.ok(!JSON.stringify(rec).includes('A_VAR'));
  const bare = httpKind.record({ target: target() }, { reviewed: false });
  assert.equal('headers' in bare, false);
  assert.equal('secretHeaders' in bare, false);
  // hiddenForms: with secret headers the trimmed form of each secret, short ones too.
  assert.deepEqual(httpKind.hiddenForms({ auth: null, secretHeaders: ['X-A'] }, { A_VAR: '  pad  ' }).filter((form) => form === 'pad'), ['pad']);
  assert.deepEqual(httpKind.hiddenForms({ auth: null }, { A_VAR: '  pad  ' }), []);
});

// The service: it answers each path with the secrets in the forms a server may print them.
const S1 = 'Zk/MARKER+one"q"';
const S2 = 'two MARKER two';
const S3 = '  pad-MARKER-three  ';
const SCHEME_KEY = 'GenieKey';
const CONFIG = {
  OPS_KEY: S1, DD_KEY: S2, DD_APP: S3,
};
const variants = (secret) => {
  const trimmed = secret.trim();
  const form = new URLSearchParams({ a: trimmed }).toString().slice(2);
  const percent = encodeURIComponent(trimmed);
  return [
    secret, trimmed, JSON.stringify(trimmed).slice(1, -1), percent, percent.replace(/%[0-9A-F]{2}/g, (pair) => pair.toLowerCase()), form,
  ].filter((text) => text.length >= 8);
};
const FORBIDDEN = [...new Set(Object.values(CONFIG).flatMap(variants)), `${SCHEME_KEY} ${S1}`];

const seen = [];
let service;
let other;
const reached = [];
let base;
before(async () => {
  other = http.createServer((req, res) => {
    reached.push({ url: req.url, headers: req.headers });
    res.end('other');
  });
  await new Promise((resolve) => { other.listen(0, '127.0.0.1', resolve); });
  const otherPort = other.address().port;
  service = http.createServer((req, res) => {
    seen.push({ method: req.method, url: req.url, headers: { ...req.headers } });
    const url = new URL(req.url, 'http://x');
    const raw = Object.values(CONFIG);
    if (url.pathname.endsWith('/echo')) {
      res.writeHead(200, { 'content-type': 'application/json' });
      res.end(JSON.stringify(req.headers));
    } else if (url.pathname.endsWith('/forms')) {
      res.writeHead(200, { 'content-type': 'text/plain' });
      const lines = raw.flatMap((secret) => {
        const trimmed = secret.trim();
        const percent = encodeURIComponent(trimmed);
        return [
          secret, trimmed, JSON.stringify({ v: trimmed }), JSON.stringify(secret),
          percent, percent.replace(/%[0-9A-F]{2}/g, (pair) => pair.toLowerCase()), new URLSearchParams({ a: trimmed }).toString(),
        ];
      });
      res.end(`${lines.join('\n')}\n${SCHEME_KEY} ${S1}\n`);
    } else if (url.pathname.endsWith('/split')) {
      res.writeHead(200, { 'content-type': 'text/plain' });
      const text = `begin ${S1.trim()} end ${S2} done`;
      const cut = text.indexOf(S1) + 6;
      res.write(text.slice(0, cut));
      setTimeout(() => res.end(text.slice(cut)), 30);
    } else if (url.pathname.endsWith('/fail')) {
      res.writeHead(500, { 'content-type': 'text/plain' });
      res.end(`failed with ${S1} and ${S2}`);
    } else if (url.pathname.endsWith('/redirect')) {
      res.writeHead(302, { location: `http://127.0.0.1:${otherPort}/landed?x=${encodeURIComponent(S1)}` });
      res.end();
    } else {
      res.writeHead(200, { 'content-type': 'application/json' });
      res.end(JSON.stringify({ url: req.url }));
    }
  });
  await new Promise((resolve) => { service.listen(0, '127.0.0.1', resolve); });
  base = `http://127.0.0.1:${service.address().port}/prefix`;
});
after(async () => {
  cleanupAll();
  for (const server of [service, other]) {
    server.closeAllConnections();
    await new Promise((resolve) => { server.close(resolve); });
  }
});

function filesUnder(dir) {
  const out = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) out.push(...filesUnder(full));
    else if (entry.isFile()) out.push(full);
  }
  return out;
}

async function cli(args, env) {
  const proc = fakeProcess();
  const code = await main(args, env, { process: proc });
  return { code, text: `${proc.stdout.text}\n${proc.stderr.text}` };
}

async function worldWith(targets) {
  const world = await makeWorld({ extraEnv: CONFIG });
  const file = path.join(world.env.KSPROXY_CONFIG_DIR, 'inventory.json');
  const inventory = JSON.parse(fs.readFileSync(file, 'utf8'));
  inventory.http = targets;
  fs.writeFileSync(file, JSON.stringify(inventory));
  return world;
}

const WIDE = (extra = {}) => ({
  name: 'wide',
  baseUrl: base,
  auth: { scheme: SCHEME_KEY, tokenEnv: 'OPS_KEY' },
  secretHeaders: { 'DD-API-KEY': 'DD_KEY', 'DD-APPLICATION-KEY': 'DD_APP' },
  headers: { 'X-Scope-OrgID': 'team1', Accept: 'application/vnd.test+json' },
  allow: ['GET /echo', 'GET /forms', 'GET /split', 'GET /fail', 'GET /redirect', 'GET /plain'],
  ...extra,
});

test('on the wire: the scheme, the secret headers and the plain headers are sent; accept takes the place of ksproxy\'s own; nothing goes to another host after a redirect', async () => {
  const world = await worldWith([WIDE()]);
  const run = launch(world, { http: ['wide'] });
  await ready(run);
  const agentEnv = { ...world.env };
  for (const name of Object.keys(CONFIG)) delete agentEnv[name];
  const before = seen.length;
  const echoed = await callTool('http_request', { target: 'wide', method: 'GET', path: '/echo' }, agentEnv);
  assert.equal(echoed.isError, false, echoed.text);
  const sent = seen[before].headers;
  assert.equal(sent.authorization, `${SCHEME_KEY} ${S1}`);
  assert.equal(sent['dd-api-key'], S2);
  assert.equal(sent['dd-application-key'], S3.trim());
  assert.equal(sent['x-scope-orgid'], 'team1');
  assert.equal(sent.accept, 'application/vnd.test+json');
  assert.ok(echoed.text.includes('team1'), 'a plain value is not hidden');
  assert.ok(echoed.text.includes('[hidden]'));
  // A redirect to another host: not followed, none of our headers go there, and the answer does not name the new place.
  const moved = await callTool('http_request', { target: 'wide', method: 'GET', path: '/redirect' }, agentEnv);
  assert.equal(moved.text, 'exit code: 1\n--- stdout ---\nHTTP 302\ncontent-type: (none)\n--- stderr ---\nthe service answered with a redirect, which is not followed');
  assert.deepEqual(reached, []);
  assert.equal(await stopWith(run), 0);
});

test('a variable that already starts with the scheme, or holds a line end, skips the target and names the variable only', async () => {
  const world = await worldWith([
    WIDE({ name: 'has', auth: { scheme: SCHEME_KEY, tokenEnv: 'HAS_SCHEME' }, secretHeaders: undefined }),
    WIDE({ name: 'split', auth: undefined, secretHeaders: { 'X-Key': 'BAD_HEADER' } }),
    WIDE({ name: 'fine' }),
  ]);
  world.env.HAS_SCHEME = `${SCHEME_KEY} MARKERmarkerMARKER`;
  world.env.BAD_HEADER = 'line one\r\nX-Injected: MARKERmarkerMARKER';
  const run = launch(world, { http: ['has', 'split', 'fine'] });
  await ready(run);
  const text = run.proc.stderr.text;
  assert.match(text, /SKIPPED +has +HAS_SCHEME already starts with "GenieKey"; the variable holds the key alone/);
  assert.match(text, /SKIPPED +split +BAD_HEADER holds a character that is not allowed/);
  assert.ok(!text.includes('MARKERmarkerMARKER'));
  assert.equal(await stopWith(run), 0);
});

test('no marker secret in the terminal, the log, session.json, AGENT.md, any answer or error: start, calls, errors, refusals, doctor, check, secrets, reconnect, list_targets', async () => {
  const world = await worldWith([WIDE()]);
  const run = launch(world, { http: ['wide'] });
  await ready(run);
  const agentEnv = { ...world.env };
  for (const name of Object.keys(CONFIG)) delete agentEnv[name];
  const texts = [];
  const ask = async (name, args) => {
    const reply = await callTool(name, args, agentEnv);
    texts.push(reply.text);
    return reply;
  };
  for (const route of ['/echo', '/forms', '/split', '/fail', '/redirect', '/plain']) await ask('http_request', { target: 'wide', method: 'GET', path: route });
  const forms = await ask('http_request', { target: 'wide', method: 'GET', path: '/forms' });
  assert.ok(forms.text.includes('[hidden]'));
  const split = await ask('http_request', { target: 'wide', method: 'GET', path: '/split' });
  assert.match(split.text, /^exit code: 0\n--- stdout ---\nHTTP 200\ncontent-type: text\/plain\n\nbegin \[hidden\] end \[hidden\] done$/);
  const fail = await ask('http_request', { target: 'wide', method: 'GET', path: '/fail' });
  assert.equal(fail.isError, true);
  const refused = await ask('http_request', { target: 'wide', method: 'GET', path: '/admin' });
  assert.match(refused.text, /^REFUSED \(http wide\)/);
  const headersField = await ask('http_request', { target: 'wide', method: 'GET', path: '/echo', headers: { Authorization: S1 } });
  assert.equal(headersField.isError, true);
  texts.push((await ask('list_targets', {})).text);
  const reconnect = await askControl(controlSocketPath(world.env), 'wide', () => {});
  texts.push(JSON.stringify(reconnect));
  const checked = await cli(['check', 'http', 'wide', 'GET', '/forms'], world.env);
  assert.equal(checked.code, 0);
  texts.push(checked.text);
  texts.push((await cli(['secrets'], world.env)).text);
  await waitFor(() => /http +wide +200/.test(run.proc.stdout.text), 10000, 'the live lines');
  const session = JSON.parse(fs.readFileSync(path.join(world.sessionDir, 'session.json'), 'utf8')).targets.find((t) => t.name === 'wide');
  const sessionText = fs.readFileSync(path.join(world.sessionDir, 'session.json'), 'utf8');
  assert.deepEqual(session.headers, ['X-Scope-OrgID', 'Accept']);
  assert.deepEqual(session.secretHeaders, ['DD-API-KEY', 'DD-APPLICATION-KEY']);
  assert.deepEqual(session.auth, { scheme: SCHEME_KEY, tokenEnv: 'OPS_KEY' });
  const opening = `${base}/, key with scheme GenieKey from OPS_KEY`;
  assert.deepEqual(openingsOf(world.auditLog, 'wide'), [opening, opening], 'the start and the reconnect');
  assert.equal(await stopWith(run), 0);
  texts.push(run.proc.stdout.text, run.proc.stderr.text, fs.readFileSync(world.auditLog, 'utf8'));
  for (const file of filesUnder(path.join(world.base, 'st'))) texts.push(fs.readFileSync(file, 'utf8'));
  const doctor = await cli(['doctor'], world.env);
  texts.push(doctor.text);
  for (const text of texts) {
    for (const secret of FORBIDDEN) assert.ok(!text.includes(secret), `a secret in: ${text.slice(0, 300)}`);
  }
  assert.ok(!sessionText.includes('team1'));
  assert.ok(!fs.readFileSync(world.auditLog, 'utf8').includes('team1'));
});

test('send: the headers given are sent as they are, and a header Node would refuse never reaches an error text', async () => {
  const got = [];
  const server = http.createServer((req, res) => {
    got.push(req.headers);
    res.end('ok');
  });
  await new Promise((resolve) => { server.listen(0, '127.0.0.1', resolve); });
  try {
    const url = `http://127.0.0.1:${server.address().port}/`;
    const result = await send({
      baseUrl: url, headers: { accept: 'text/plain', 'x-one': 'a' }, method: 'GET', segments: [], query: {}, timeoutMs: 5000, maxBytes: 1000,
    });
    assert.equal(result.exitCode, 0);
    assert.equal(got[0].accept, 'text/plain');
    assert.equal(got[0]['x-one'], 'a');
    const secret = 'MARKER-never-printed-1234';
    const bad = await send({
      baseUrl: url, headers: { 'x-two': `${secret}\r\nX: y` }, method: 'GET', segments: [], query: {}, timeoutMs: 5000, maxBytes: 1000,
    });
    assert.equal(bad.exitCode, 1);
    assert.ok(!JSON.stringify(bad).includes(secret));
    assert.equal(bad.stderr, 'the service could not be reached\n');
  } finally {
    server.closeAllConnections();
    await new Promise((resolve) => { server.close(resolve); });
  }
});
