import test from 'node:test';
import assert from 'node:assert/strict';
import { readSecrets } from '../src/start.js';
import { kindByKey } from '../src/kinds/index.js';

// The short-secret warning of start: which sources it names, from the values and from the forms a kind hides.
const held = (entries) => async (name) => (entries[name] ? { value: entries[name] } : { error: `${name} is not set` });
const LONG = 'a-long-enough-secret';

test('a short value that is only a user name gives no warning; a short password does', async () => {
  const redis = kindByKey('redis');
  const target = { userEnv: 'R_USER', passwordEnv: 'R_PASS' };
  assert.deepEqual(redis.secrets(target), { env: ['R_USER', 'R_PASS'], files: [], users: ['R_USER'] });
  assert.deepEqual((await readSecrets(redis, target, held({ R_USER: 'bob', R_PASS: LONG }))).short, []);
  assert.deepEqual((await readSecrets(redis, target, held({ R_USER: 'bob', R_PASS: 'pw' }))).short, ['R_PASS']);

  const http = kindByKey('http');
  const basic = { auth: { basicUserEnv: 'H_USER', basicPasswordEnv: 'H_PASS' } };
  assert.deepEqual(http.secrets(basic), { env: ['H_USER', 'H_PASS'], files: [], users: ['H_USER'] });
  assert.deepEqual(http.secrets({ auth: { bearerEnv: 'H_TOK' } }), { env: ['H_TOK'], files: [] });
  assert.deepEqual((await readSecrets(http, basic, held({ H_USER: 'ann', H_PASS: LONG }))).short, []);

  const elastic = kindByKey('elasticsearch');
  const esBasic = { auth: { basicUserEnv: 'E_USER', basicPasswordEnv: 'E_PASS' } };
  assert.deepEqual(elastic.secrets(esBasic), { env: ['E_USER', 'E_PASS'], files: [], users: ['E_USER'] });
  assert.deepEqual((await readSecrets(elastic, esBasic, held({ E_USER: 'ann', E_PASS: LONG }))).short, []);
});

test('a hidden form shorter than 8 characters names the variable it came from, once, never a user name', async () => {
  const mongodb = kindByKey('mongodb');
  const target = { uriEnv: 'M_URI' };
  const decoded = await readSecrets(mongodb, target, held({ M_URI: 'mongodb://reporting:%41bc@db.example.com/shop' }));
  assert.deepEqual(decoded.short, []);
  assert.deepEqual(decoded.shortForms, ['M_URI']);
  assert.deepEqual((await readSecrets(mongodb, target, held({ M_URI: `mongodb://reporting:${LONG}@db.example.com/shop` }))).shortForms, []);

  const http = kindByKey('http');
  const basic = { auth: { basicUserEnv: 'H_USER', basicPasswordEnv: 'H_PASS' } };
  const both = await readSecrets(http, basic, held({ H_USER: 'a', H_PASS: 'b' }));
  assert.deepEqual([both.short, both.shortForms], [['H_PASS'], []], 'the base64 of a:b is short, and the password is named once');
  // A token of 8 characters with a space at its end is sent, and hidden, as 7.
  const edge = await readSecrets(http, { auth: { bearerEnv: 'H_TOK' } }, held({ H_TOK: 'abcdefg ' }));
  assert.deepEqual([edge.short, edge.shortForms], [[], ['H_TOK']], 'the form that is sent is short');
  // A basic password of 10 characters with spaces at its ends is hidden, trimmed, as 4; a user name is never named.
  const trimmed = await readSecrets(http, basic, held({ H_USER: '  ann-the-user ', H_PASS: '   ab12   ' }));
  assert.deepEqual([trimmed.short, trimmed.shortForms], [[], ['H_PASS']], 'the trimmed password is short');
  const userEdge = await readSecrets(http, basic, held({ H_USER: '  ann  ', H_PASS: LONG }));
  assert.deepEqual([userEdge.short, userEdge.shortForms], [[], []], 'the trimmed user name is short, and not named');

  // A local MCP server's secret of 8 characters with a line end is hidden, trimmed, as 7.
  const mcp = kindByKey('mcp');
  const local = { command: ['shop-mcp'], env: { SHOP_TOKEN: { fromEnv: 'M_TOK' } } };
  const lineEnd = await readSecrets(mcp, local, held({ M_TOK: 'abcdefg\n' }));
  assert.deepEqual([lineEnd.short, lineEnd.shortForms], [[], ['M_TOK']], 'the trimmed form is short');
  assert.deepEqual((await readSecrets(mcp, local, held({ M_TOK: `${LONG}\n` }))).shortForms, []);

  const redis = kindByKey('redis');
  const userOnly = await readSecrets(redis, { userEnv: 'R_USER', passwordEnv: 'R_PASS' }, held({ R_USER: 'bob', R_PASS: LONG }));
  assert.deepEqual(userOnly.shortForms, [], 'the escaped form of a short user name');
  const short = await readSecrets(redis, { userEnv: null, passwordEnv: 'R_PASS' }, held({ R_PASS: 'pw' }));
  assert.deepEqual([short.short, short.shortForms], [['R_PASS'], []], 'a short value is named once');
});

test('a kind whose hiddenForms throws, or has none, gives no form warning', async () => {
  const base = {
    secrets: () => ({ env: ['K'], files: [] }),
  };
  assert.deepEqual((await readSecrets(base, {}, held({ K: LONG }))).shortForms, []);
  const throwing = { ...base, hiddenForms: () => { throw new Error('no forms'); } };
  assert.deepEqual((await readSecrets(throwing, {}, held({ K: LONG }))).shortForms, []);
  const empty = { ...base, hiddenForms: () => ['', LONG] };
  assert.deepEqual((await readSecrets(empty, {}, held({ K: LONG }))).shortForms, []);
});
