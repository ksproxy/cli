import test, { after, before } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { answerCall } from '../src/tools.js';
import { InventoryError, validateInventory } from '../src/inventory.js';
import { kindByKey } from '../src/kinds/index.js';
import { headerNameProblem, headerNameWarnings } from '../src/kinds/engines/http.js';
import { tempDir } from './temp.js';

// A secret in the path of an address, in a rule, in a description or in a word of a command: warned, never shown by
// the log or the record, and hidden in an answer. The marker stands for each secret.

const PIECE = 'ghp_MARKERpiece1234';
const root = fs.realpathSync(tempDir('ks-wiring-', os.tmpdir()));
fs.mkdirSync(path.join(root, 'st', 'logs'), { recursive: true, mode: 0o700 });
fs.mkdirSync(path.join(root, 'cfg'), { recursive: true, mode: 0o700 });
fs.mkdirSync(path.join(root, 'home'), { recursive: true, mode: 0o700 });
const env = {
  PATH: process.env.PATH,
  HOME: path.join(root, 'home'),
  [['KSPROXY', 'STATE', 'DIR'].join('_')]: path.join(root, 'st'),
  [['KSPROXY', 'CONFIG', 'DIR'].join('_')]: path.join(root, 'cfg'),
};

let server;
let base;
const seen = [];
before(async () => {
  server = http.createServer((req, res) => {
    seen.push(req.url);
    res.writeHead(200, { 'content-type': 'application/json' });
    if (req.url.endsWith('/_cluster/health')) res.end(JSON.stringify({ status: 'green', note: req.url }));
    else if (req.url.endsWith('/api/whoami')) res.end(JSON.stringify({ name: 'someone', note: req.url }));
    else res.end(`you asked ${req.url}`);
  });
  await new Promise((resolve) => { server.listen(0, '127.0.0.1', resolve); });
  base = `http://127.0.0.1:${server.address().port}`;
});
after(async () => {
  server.closeAllConnections();
  await new Promise((resolve) => { server.close(resolve); });
  fs.rmSync(root, { recursive: true, force: true });
});

function call(kind, target, secrets, input, opened) {
  return answerCall({
    kind, name: target.name, input, timeoutSeconds: 30,
  }, {
    calls: new Map([[`${kind}:${target.name}`, { target, secrets, opened }]]),
    session: { targets: [target] },
    env,
    signal: new AbortController().signal,
    review: async () => null,
    stderr: process.stderr,
  });
}

const WHY = 'the log, session.json and the answers show it as [hidden], but the inventory file holds it as written; a secret that must stay private belongs in a variable that the auth fields name';

for (const [key, field, doctorOne] of [['http', 'baseUrl', false], ['elasticsearch', 'url', true], ['rabbitmq', 'url', true]]) {
  test(`${key}: a secret in the path of the address is warned, [hidden] in the opening line and the record, sent as written, hidden in answers`, async () => {
    const kind = kindByKey(key);
    const entry = { name: 't1', [field]: `${base}/svc/${PIECE}/`, allow: key === 'http' ? ['GET /ping'] : ['GET /ping'] };
    const target = validateInventory({ [key]: [entry] })[key][0];
    const warnings = kind.ruleWarnings(target);
    const label = key === 'http' ? 'baseUrl' : 'url';
    assert.ok(warnings.includes(`${label}.path[1]: looks like a secret; ${WHY}`), warnings.join('\n'));
    assert.ok(!warnings.join('\n').includes(PIECE));
    assert.ok(!kind.openingMessage(target).includes(PIECE) && kind.openingMessage(target).includes('/svc/[hidden]/'));
    const opened = { kind: key, target };
    const record = kind.record(opened, { reviewed: false });
    assert.equal(record.baseUrl, `${base}/svc/[hidden]/`);
    assert.ok(!JSON.stringify(record).includes(PIECE));
    assert.deepEqual(kind.hiddenNow(opened), [PIECE]);
    assert.deepEqual(kind.hiddenNow(undefined), []);
    // The call reads the address from the opened entry, as the record holds it hidden, and the echo is hidden.
    const answer = await call(key, record, {}, { method: 'GET', path: '/ping' }, opened);
    assert.deepEqual(seen.at(-1), `/svc/${PIECE}/ping`);
    assert.ok(answer.text.includes('you asked /svc/[hidden]/ping'), answer.text);
    assert.ok(!answer.text.includes(PIECE));
    // Without an opened entry, the target's own address is used.
    seen.length = 0;
    await call(key, target, {}, { method: 'GET', path: '/ping' }, undefined);
    assert.deepEqual(seen, [`/svc/${PIECE}/ping`]);
    if (doctorOne) {
      const checked = await kind.doctor(opened, { secrets: {}, timeoutMs: 5000, signal: new AbortController().signal });
      assert.ok(!checked.detail.includes(PIECE), checked.detail);
    }
  });
}

test('http: a name of auth.headerName that changes the method, the path or the host is refused; names read for another purpose get a warning', () => {
  for (const name of ['X-HTTP-Method-Override', 'x-http-method', 'X-Method-Override', 'x-original-method', 'X-Original-URL', 'x-original-uri',
    'X-Rewrite-URL', 'x-http-host-override', 'X-Original-Host', 'X-Host']) {
    assert.equal(headerNameProblem(name), 'is a name that can make the server use another method, path or host than the rule allowed, so it is refused', name);
    assert.throws(
      () => validateInventory({ http: [{ name: 'g', baseUrl: 'https://grafana.example.com', auth: { headerName: name, headerEnv: 'K' }, allow: ['GET /x'] }] }),
      (err) => err instanceof InventoryError && err.message === 'http "g": auth.headerName: is a name that can make the server use another method, path or host than the rule allowed, so it is refused',
    );
  }
  assert.equal(headerNameProblem('X-Api-Key'), null);
  assert.match(headerNameProblem('Host'), /^must be letters/);
  assert.match(headerNameProblem(5), /^must be letters/);
  assert.match(headerNameProblem('x y'), /^must be letters/);
  const warned = 'auth.headerName: this header name is read by ksproxy, the server or a proxy for another purpose than a login; it may not do what you expect';
  for (const name of ['Keep-Alive', 'TE', 'Upgrade', 'Expect', 'Proxy-Foo', 'Accept-Encoding', 'Content-Encoding', 'Range', 'Cookie2', 'Set-Cookie',
    'Origin', 'Referer', 'Forwarded', 'Via', 'X-Real-IP', 'X-Forwarded-For', 'Sec-Fetch-Mode']) {
    assert.equal(headerNameProblem(name), null, name);
    assert.deepEqual(headerNameWarnings(name, 'auth.headerName'), [warned], name);
  }
  for (const name of ['X-Api-Key', 'Mcp-Session-Id', 'X-Scope-OrgID']) assert.deepEqual(headerNameWarnings(name, 'auth.headerName'), [], name);
  const kind = kindByKey('http');
  const make = (auth) => validateInventory({ http: [{ name: 'g', baseUrl: 'https://grafana.example.com', auth, allow: ['GET /x'] }] }).http[0];
  assert.deepEqual(kind.ruleWarnings(make({ headerName: 'Origin', headerEnv: 'K' })), [warned]);
  assert.deepEqual(kind.ruleWarnings(make({ headerName: 'X-Api-Key', headerEnv: 'K' })), []);
  assert.deepEqual(kind.ruleWarnings(make({ bearerEnv: 'K' })), []);
  assert.deepEqual(kind.ruleWarnings(make(undefined)), []);
});

test('http kinds: the token after a scheme word, the decoded id and key and the percent forms of a secret are hidden', () => {
  const http1 = kindByKey('http');
  const target = validateInventory({ http: [{ name: 'g', baseUrl: 'https://grafana.example.com', auth: { bearerEnv: 'K' }, allow: ['GET /x'] }] }).http[0];
  const forms = http1.hiddenForms(target, { K: 'Token abcd efgh' });
  for (const form of ['abcd efgh', 'Token%20abcd%20efgh', 'abcd%20efgh', 'abcd+efgh']) assert.ok(forms.includes(form), form);
  const es = kindByKey('elasticsearch');
  const id = Buffer.from('id01:key0123456789').toString('base64');
  const one = validateInventory({ elasticsearch: [{ name: 'e1', url: 'https://es.example.com', apiKeyEnv: 'K', allow: ['GET /_cat/*'] }] }).elasticsearch[0];
  const hidden = es.hiddenForms(one, { K: id });
  for (const form of ['id01:key0123456789', 'key0123456789']) assert.ok(hidden.includes(form), form);
});

test('command: the hidden forms of a secret, and a warning for an argument that looks like a secret, by number', () => {
  const command = kindByKey('command');
  const target = validateInventory({
    command: [{
      name: 'c1',
      program: '/usr/local/bin/report',
      args: ['--format', 'text', `--url=https://${PIECE}@web1.example.com/x`, '--x', 'https://web1.example.com/y?api_key=v1', '--ok=1'],
      env: { REPORT_TOKEN: { fromEnv: 'REPORT_TOKEN' } },
      allow: ['usage *', 'GET /hooks/ghp_abcdefghij', 'summary'],
      description: 'a report',
    }],
  }).command[0];
  const warnings = command.ruleWarnings(target);
  const args = (i) => `args[${i}]: holds a text that looks like a secret; the arguments are written whole to session.json and the log, so put the secret in env with {"fromEnv": NAME}`;
  assert.deepEqual(warnings.filter((text) => text.startsWith('args')), [args(2), args(4)]);
  assert.ok(!warnings.join('\n').includes(PIECE));
  assert.deepEqual(command.ruleWarnings({ ...target, args: ['--ok'] }), command.ruleWarnings({ ...target, args: [] }));
  const forms = command.hiddenForms(target, { REPORT_TOKEN: ' a"b/c d-e-f\n' });
  for (const form of ['a"b/c d-e-f', ' a\\"b/c d-e-f\\n', 'a%22b%2Fc%20d-e-f', '+a%22b%2Fc+d-e-f%0A']) assert.ok(forms.includes(form), form);
  assert.deepEqual(command.hiddenForms(target, {}), []);
});
