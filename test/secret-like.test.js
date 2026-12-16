import test from 'node:test';
import assert from 'node:assert/strict';
import {
  addressFindings, addressHidden, addressWarnings, headerGroup, nameLooksSecret, queryValues, secretLike, secretStrength,
  secretTextWarnings, shownAddress, targetWarnings, textHoldsSecret, textPieces,
} from '../src/checks.js';
import { echoForms } from '../src/kinds/shared.js';

const UUID = '550e8400-e29b-41d4-a716-446655440000';

test('secretLike: the names and values that pass without a word', () => {
  const quiet = [
    ['Notion-Version', '2022-06-28'], ['X-Scope-OrgID', 'team1'], ['X-Gitlab-Mcp-Server-Read-Only', 'true'], ['AWS_REGION', 'eu-west-1'],
    ['X-Auth-Type', 'basic'], ['AUTH_TYPE', 'basic'], ['X-Auth-Email', 'someone@example.com'], ['X-Auth-User', 'someone'],
    ['Idempotency-Key', UUID], ['X-Session-Affinity', 'sticky1'], ['AWS_ROLE_SESSION_NAME', 'session1'],
    ['TF_VAR_KEY_NAME', 'key1'], ['X-Monkey', 'x'], ['X-Locale', 'sk-SK'], ['X-Plan', 'Basic tier'],
    ['VAULT_ADDR', 'https://vault.example.com:8200'], ['DOCKER_HOST', 'tcp://192.0.2.1:2375'],
    ['AWS_ROLE_ARN', 'arn:aws:iam::123456789012:role/reader'], ['X-Request', UUID], ['X-Tenant-Id', 'tenant1'], ['NATS_URL', 'nats://web1:4222'],
    ['', ''], ['', 'plain words'], ['X-Version-Key', 'v1'], ['X-Flag-Code', 'on'], ['GITHUB_TOKEN_FILE', '/tmp/token'],
  ];
  for (const [name, value] of quiet) assert.equal(secretLike(name, value), null, `${name}: ${value}`);
});

test('secretLike: names that are found, with the plural and in any letter case', () => {
  const found = [
    'SSH_PASSPHRASE', 'BORG_PASSPHRASE', 'Cf-Access-Jwt-Assertion', 'JWT', 'PASSCODE', 'OPENAI_API_KEYS', 'DB_PASSWORDS', 'X-ApiKeys',
    'X-Access-Code', 'AZURE_STORAGE_CONNECTION_STRING', 'X-Atlassian-Token', 'X-CSRF-Token', 'Authorization', 'x-api-key', 'APP_KEY',
    'APPLICATION_CODE', 'ACCESS_KEY', 'SECRET_KEY', 'PRIVATE_KEY', 'AUTH_KEY', 'SIGNING_KEY', 'ENCRYPTION_KEY', 'MASTER_KEY',
    'LICENSE_KEY', 'DB_PASS', 'DB_PWD', 'GITHUB_PAT', 'AWS_CRED', 'CREDENTIALS', 'SESSION_COOKIE', 'X-Signature', 'X-Sig', 'SENTRY_DSN',
    'APIKEY', 'ACCESSKEY', 'SECRETKEY', 'SLACK_WEBHOOK_URL', 'X-Bearer', 'DB_PASSWD', 'MY_SECRET', 'secretKey', 'ApiKey', 'PGPASSWORD', 'MYSQLPASSWORD', 'REDISCLI_AUTH', 'MYSQL_PWD',
  ];
  for (const name of found) assert.equal(secretLike(name, 'x'), 'name', name);
  assert.equal(nameLooksSecret(undefined), false);
  assert.equal(nameLooksSecret('KEY'), false);
  assert.equal(nameLooksSecret('X-Connection'), false);
  assert.equal(nameLooksSecret('DB_CONNECTION_STRINGS'), true);
});

test('secretLike: values that are found, with a name that does not say so', () => {
  const values = [
    'Bearer abcdefghijkl', 'Basic dXNlcjpwYXNzd29yZA==', 'Token abcdefghijklmnop', 'eyJhbGciOiJIUzI1NiJ9.e30.x', 'ghp_abcdefghij', 'github_pat_abcdef',
    'glpat-abcdefghij', 'glsa_abcdefghij', 'hvs.abcdefghij', 'npm_abcdefghij', 'xoxb-123-456', 'AKIAIOSFODNN7EXAMPLE',
    '-----BEGIN PRIVATE KEY-----', `sk-${'a'.repeat(20)}`, 'https://TOKEN@web1.example.com/x', 'https://user:pw@web1.example.com',
    'https://web1.example.com/x?api_key=v1', 'https://web1.example.com/x?a=1&sig=abc',
  ];
  for (const value of values) assert.equal(secretLike('X-Foo', value), 'value', value);
  // A short word after the scheme, and a short sk- value, are not secrets.
  assert.equal(secretLike('X-Foo', 'Bearer short'), null);
  assert.equal(secretLike('X-Foo', 'sk-SK'), null);
  assert.equal(secretLike('X-Foo', 'https://web1.example.com/x?page=2'), null);
  assert.equal(secretLike('X-Foo', 'https://'), null);
  assert.equal(secretLike('X-Foo', 123), null);
  // A value wins over a name.
  assert.equal(secretLike('Authorization', 'Bearer abcdefghijkl'), 'value');
});

test('secretLike: a long run of letters and digits may be a secret', () => {
  assert.equal(secretLike('X-Foo', 'abcdefghij0123456789'), 'maybe');
  assert.equal(secretLike('X-Foo', 'abcdefghij012345678'), null);
  assert.equal(secretLike('X-Foo', 'abcdefghijklmnopqrstu'), null);
  assert.equal(secretLike('X-Foo', '01234567890123456789'), null);
  assert.equal(secretLike('X-Foo', 'abcdefghij0123456789.x'), null);
  assert.equal(secretLike('X-Foo', 'abcdefghij0123456789/x'), null);
  assert.equal(secretLike('X-Foo', 'abcdefghij 0123456789 x'), null);
  assert.equal(secretLike('X-Foo', UUID), null);
  assert.equal(secretLike('X-Foo', 'abcdefghij0123456789_-+='), 'maybe');
});

test('secretStrength: a value or a long value with a name is strong, the rest weak, and nothing is null', () => {
  assert.equal(secretStrength('X-Foo', 'ghp_abcdefghij'), 'strong');
  assert.equal(secretStrength('X-Api-Key', 'abcdefghijkl'), 'strong');
  assert.equal(secretStrength('X-Api-Key', 'abcdefghijk'), 'weak');
  assert.equal(secretStrength('X-Atlassian-Token', 'no-check'), 'weak');
  assert.equal(secretStrength('X-Csrf-Token', 'Fetch'), 'weak');
  assert.equal(secretStrength('X-Foo', 'abcdefghij0123456789'), 'weak');
  assert.equal(secretStrength('X-Foo', 'team1'), null);
  assert.equal(secretStrength('X-Api-Key', undefined), 'weak');
});

test('secretLike: a query name counts only in a text with a URL scheme', () => {
  for (const value of ['a?token=b', 'x?token=1', '&sig=abc', 'pass ?token= to filter']) assert.equal(secretLike('X-Foo', value), null, value);
  assert.equal(textHoldsSecret('pass ?token= to filter'), false);
  assert.equal(textHoldsSecret('a?token=b'), false);
});

test('textHoldsSecret: a scheme word and its token inside a longer text, for each scheme word', () => {
  for (const word of ['Bearer', 'Basic', 'Token', 'bearer']) {
    for (const text of [`curl -H "Authorization: ${word} abcdefghijklmnop"`, `uses ${word} abcdefghijklmnop for calls`, `Authorization: ${word} abcdefghijklmnop`]) {
      assert.equal(textHoldsSecret(text), true, text);
    }
    assert.equal(textHoldsSecret(`${word} short`), false);
    assert.equal(textHoldsSecret(`the ${word}`), false);
  }
  assert.equal(textHoldsSecret('Bearer of news arrives'), false);
  const target = { description: 'curl -H "Authorization: Bearer abcdefghijklmnop"', allow: ['GET /x -H "Authorization: Basic abcdefghijklmnop"'], block: ['Token abcdefghijklmnop'] };
  assert.deepEqual(secretTextWarnings(target).map((w) => w.split(':')[0]), ['description', 'allow[0]', 'block[0]']);
});

test('textHoldsSecret: a name=value piece is checked with its name, 12 characters or more for the value', () => {
  for (const text of ['--password=supersecretvalue1', '--token=abcdefghijklmnop', 'GET /x?password=hunter2hunter2', 'curl --api-key=abcdefghijkl',
    'run --token=abcdefghijklmnop --verbose']) assert.equal(textHoldsSecret(text), true, text);
  for (const text of ['--password=short', '--token=abcdef', '--name=abcdefghijklmnop', '--mode=supersecretvalue1', 'GET /x?page=hunter2hunter2', '=abcdefghijklmnop']) {
    assert.equal(textHoldsSecret(text), false, text);
  }
  assert.deepEqual(secretTextWarnings({ allow: ['GET /x?password=hunter2hunter2'] }).map((w) => w.split(':')[0]), ['allow[0]']);
});

test('textPieces and textHoldsSecret: a rule, a description or a word is cut at spaces, "=", brackets, quotes and "/"', () => {
  assert.deepEqual(textPieces('GET /a/b'), ['GET /a/b', 'GET', '/a/b', 'a', 'b']);
  assert.deepEqual(textPieces(''), ['']);
  for (const text of ['GET /hooks/ghp_abcdefghij', '--url=https://TOKEN@web1.example.com', 'curl "https://web1.example.com/x?api_key=1"',
    'Bearer abcdefghijkl', 'run (xoxb-123-456)']) assert.equal(textHoldsSecret(text), true, text);
  for (const text of ['GET /api/search', 'disk usage report', 'sk-SK', 'https://web1.example.com/x?page=2']) assert.equal(textHoldsSecret(text), false, text);
  assert.equal(textHoldsSecret(undefined), false);
  assert.equal(textHoldsSecret(5), false);
});

test('secretTextWarnings: the description and each rule, by field and number, never the text', () => {
  const marker = 'ghp_MARKERMARKER1234';
  const target = {
    description: `uses ${marker}`,
    allow: ['GET /ok', `GET /hooks/${marker}`, { tool: 'add', arguments: { k: marker } }, ['x', { y: 'Bearer abcdefghijkl' }], 7],
    block: [`DELETE /${marker}`, 'DELETE /x'],
  };
  const warnings = secretTextWarnings(target);
  assert.deepEqual(warnings.map((w) => w.split(':')[0]), ['description', 'allow[1]', 'allow[2]', 'allow[3]', 'block[0]']);
  assert.ok(!warnings.join('\n').includes(marker));
  assert.ok(!warnings.join('\n').includes('abcdefghijkl'));
  assert.deepEqual(secretTextWarnings({ description: 'plain', allow: 'any' }), []);
  assert.deepEqual(secretTextWarnings({ allow: ['GET /ok'] }), []);
});

test('targetWarnings: the warnings of the kind, or of the allow rules, then those for the texts', () => {
  const target = { allow: ['GET /a'], description: 'ghp_abcdefghij', block: [] };
  const text = 'description: holds a text that looks like a secret; the agent reads it, so name a variable for the secret instead';
  assert.deepEqual(targetWarnings({ ruleWarnings: () => ['one'] }, target), ['one', text]);
  assert.deepEqual(targetWarnings({}, { ...target, allow: ['*'] }).slice(-1), [text]);
  assert.deepEqual(targetWarnings({}, { allow: ['ls'] }), []);
});

test('addressFindings, shownAddress, queryValues, addressHidden and addressWarnings: the pieces that look like a secret', () => {
  const marker = 'ghp_MARKERMARKER1234';
  const href = `https://web1.example.com/hooks/${marker}/v1?tools=all&api_key=short&page=2&x=abcdefghij0123456789&e=%E2%9C%93%E2%9C%93%E2%9C%93&bad=%E0%A4%A&&n`;
  assert.deepEqual(addressFindings(href).map((one) => one.at), ['path[1]', 'query[1]', 'query[3]']);
  assert.deepEqual(addressFindings(href)[0].hide, [marker]);
  assert.deepEqual(addressFindings('not a url'), []);
  assert.deepEqual(addressFindings(undefined), []);
  assert.deepEqual(addressFindings('https://web1.example.com/a%2Fb0123456789012345678901/x').map((one) => one.hide.length), [2]);
  assert.equal(shownAddress(href), 'https://web1.example.com/hooks/[hidden]/v1');
  assert.equal(shownAddress('https://web1.example.com'), 'https://web1.example.com/');
  assert.equal(shownAddress('http://192.0.2.1:8080/a/b/'), 'http://192.0.2.1:8080/a/b/');
  assert.deepEqual(queryValues(href), ['abcdefghij0123456789', '%E2%9C%93%E2%9C%93%E2%9C%93', '%E0%A4%A']);
  assert.deepEqual(queryValues('nope'), []);
  assert.deepEqual(queryValues('https://web1.example.com/a?k=a+b+c+d+e'), ['a+b+c+d+e', 'a b c d e']);
  assert.deepEqual(addressHidden(href).includes(marker), true);
  assert.deepEqual(addressHidden(undefined), []);
  const warnings = addressWarnings(href, 'url', 'WHY');
  assert.deepEqual(warnings, ['url.path[1]: looks like a secret; WHY', 'url.query[1]: looks like a secret; WHY', 'url.query[3]: looks like a secret; WHY']);
  assert.ok(!warnings.join('').includes(marker));
});

test('headerGroup: the groups of the refused header names, in any letter case', () => {
  const groups = {
    connection: ['Host', 'connection', 'KEEP-ALIVE', 'te', 'trailer', 'Transfer-Encoding', 'upgrade', 'expect', 'content-length', 'Proxy-Authorization', 'proxy-x'],
    body: ['accept', 'Accept-Encoding', 'content-type', 'content-encoding', 'range'],
    login: ['authorization', 'Cookie', 'cookie2', 'set-cookie'],
    route: ['x-http-method-override', 'X-HTTP-Method', 'x-method-override', 'x-original-method', 'x-original-url', 'x-original-uri', 'x-rewrite-url',
      'x-http-host-override', 'x-original-host', 'X-Host'],
    who: ['origin', 'referer', 'forwarded', 'via', 'x-real-ip', 'X-Forwarded-For', 'sec-fetch-mode'],
    mcp: ['mcp-session-id', 'last-event-id'],
  };
  for (const [group, names] of Object.entries(groups)) for (const name of names) assert.equal(headerGroup(name), group, name);
  for (const name of ['X-Api-Key', 'x-scope-orgid', 'notion-version']) assert.equal(headerGroup(name), null, name);
});

test('echoForms: the token alone, the decoded id and key, and the percent and form encodings, from 8 characters on', () => {
  assert.deepEqual(echoForms('Token abcdefgh'), ['abcdefgh', 'Token%20abcdefgh', 'Token+abcdefgh']);
  assert.deepEqual(echoForms('Key abc'), []);
  assert.deepEqual(echoForms('abcdefgh'), []);
  assert.deepEqual(echoForms('Bearer abcdefgh'), ['abcdefgh', 'Bearer%20abcdefgh', 'Bearer+abcdefgh']);
  const key = Buffer.from('id01:key0123456789').toString('base64');
  assert.deepEqual(echoForms(key), ['id01:key0123456789', 'key0123456789', 'aWQwMTprZXkwMTIzNDU2Nzg5', 'id01%3Akey0123456789', 'id01%3akey0123456789'].filter((form) => form !== key));
  // Not an id:key: text that is not base64, or whose decoding has no colon, or ends in one.
  assert.deepEqual(echoForms('abc def ghij'), ['abc%20def%20ghij', 'abc+def+ghij']);
  assert.deepEqual(echoForms(Buffer.from('nocolonhere').toString('base64')).filter((form) => form.includes('nocolon')), []);
  assert.deepEqual(echoForms(Buffer.from('idonly:').toString('base64')).filter((form) => form.includes('idonly')), []);
  assert.deepEqual(echoForms(Buffer.from([0xff, 0xfe, 0x3a, 0x41, 0x42, 0x43, 0x44, 0x45]).toString('base64')).filter((form) => form.startsWith('id')), []);
  // Both letter cases of a percent escape, the strict form of "!'()*", and the form of a space.
  const value = "a b/c!d'e(f)g*h~i";
  assert.deepEqual(echoForms(value), [
    'a%20b%2Fc!d\'e(f)g*h~i', 'a%20b%2Fc%21d%27e%28f%29g%2Ah~i', 'a+b%2Fc%21d%27e%28f%29g*h%7Ei',
    'a%20b%2fc!d\'e(f)g*h~i', 'a%20b%2fc%21d%27e%28f%29g%2ah~i', 'a+b%2fc%21d%27e%28f%29g*h%7ei',
  ]);
  // The value without the spaces at its ends is encoded too; a plain value gives none.
  assert.deepEqual(echoForms(' abcdefg h '), ['%20abcdefg%20h%20', '+abcdefg+h+', 'abcdefg%20h', 'abcdefg+h']);
  assert.deepEqual(echoForms('abcdefghij-_.'), []);
});
