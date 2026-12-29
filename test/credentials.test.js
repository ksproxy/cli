import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { InventoryError } from '../src/inventory/checks.js';
import { credentialRefs, secretNameOf } from '../src/secrets/credentials.js';
import {
  credentialFiles, credentialVariables, oldFieldWarnings, referencesOf, routeKeyFiles, sharedOldFieldWarnings, tunnelRoute,
  validateInventory,
} from '../src/inventory/inventory.js';
import { hideSecrets } from '../src/kinds/engines/http.js';
import { wayOutOf } from '../src/kinds/ssh/password-login.js';
import { kindByKey } from '../src/kinds/index.js';
import { forwardCluster, forwardsOf } from '../src/ports/portforward.js';
import { everySecretFile } from '../src/inventory/projects.js';
import { secretSources } from '../src/secrets/secret-sources.js';
import { loginMemory } from '../src/start/start.js';
import { readProjects } from '../src/web/data.js';
import { itemsOf, secretsLineOf } from '../src/web/project-lines.js';
import { newTally } from '../src/web/tally.js';
import { tempDir } from './temp.js';
import './guard.js';

// The object credentials of every kind, the source objects in env, and the warnings for the old fields.

const secret = (key) => ({ from: 'secret', key });
const fromEnv = (key) => ({ from: 'env', key });
const bash = (args) => ({ from: 'bash', args });
const file = (key) => ({ from: 'file', key });

const load = (targets, more = {}) => validateInventory({ targets, ...more });
// The one target of the kind of an inventory with this one entry, and the inventory.
function one(kind, entry, more = {}) {
  const inventory = load({ [kind]: [entry] }, more);
  return { inventory, target: inventory[kind][0] };
}
const http = (name, more) => ({
  name, baseUrl: 'https://web1.example.com', allow: ['GET /a'], ...more,
});
const service = (name, more) => ({
  name, url: 'https://web1.example.com', allow: ['GET /a'], ...more,
});
const sql = (name, more) => ({
  name, host: 'db1', database: 'shop', allow: ['select'], ...more,
});
const kube = (name, more) => ({
  name, proxyPort: 18001, allow: ['get pods'], ...more,
});
const names = (kind, target) => kindByKey(kind).secrets(target).env;

const refuses = (targets, text, more = {}) => assert.throws(
  () => load(targets, more),
  (err) => {
    assert.ok(err instanceof InventoryError, String(err));
    assert.equal(err.message, text);
    return true;
  },
);

test('every kind with a password or a token takes it from credentials, and names its source in the place of a variable', () => {
  const cases = [
    ['ssh', {
      name: 't', host: 'web1', allow: ['ls'], credentials: { password: secret('PW') },
    }, ['secret PW']],
    ['postgres', sql('t', { credentials: { user: 'report', password: fromEnv('PW') } }), ['env PW']],
    ['mysql', sql('t', { credentials: { user: secret('DBU'), password: secret('PW') } }), ['secret DBU', 'secret PW']],
    ['redis', {
      name: 't', host: 'db1', allow: ['get'], credentials: { user: 'report', password: bash('echo made-up') },
    }, ['user (user)', 'bash (password)']],
    ['mongodb', {
      name: 't', database: 'shop', allow: ['find orders'], credentials: { uri: secret('URI') },
    }, ['secret URI']],
    ['elasticsearch', service('t', { credentials: { apiKey: secret('KEY') } }), ['secret KEY']],
    ['elasticsearch', service('t', { credentials: { user: 'report', password: secret('PW') } }), ['user (user)', 'secret PW']],
    ['rabbitmq', service('t', { credentials: { user: secret('MQU'), password: secret('PW') } }), ['secret MQU', 'secret PW']],
    ['http', http('t', { credentials: { token: secret('TOK') } }), ['secret TOK']],
    ['http', http('t', { credentials: { scheme: 'Bearer', token: secret('TOK') } }), ['secret TOK']],
    ['http', http('t', { credentials: { scheme: 'GenieKey', token: secret('TOK') } }), ['secret TOK']],
    ['http', http('t', { credentials: { user: 'report', password: secret('PW') } }), ['user (user)', 'secret PW']],
    ['http', http('t', { credentials: { headers: { 'X-Key': file('~/keys/x') } } }), ['file (headers[#1])']],
    ['mcp', {
      name: 't', url: 'https://web1.example.com/mcp', login: 'token', allow: ['a'], credentials: { token: secret('TOK'), headers: { 'X-Key': secret('KEY') } },
    }, ['secret TOK', 'secret KEY']],
    ['mcp', {
      name: 't', url: 'https://web1.example.com/mcp', login: 'basic', allow: ['a'], credentials: { user: 'report', token: secret('TOK') },
    }, ['user (user)', 'secret TOK']],
  ];
  for (const [kind, entry, wanted] of cases) {
    const { target, inventory } = one(kind, entry);
    assert.deepEqual(names(kind, target), wanted, `${kind} ${JSON.stringify(entry.credentials)}`);
    assert.deepEqual(oldFieldWarnings(inventory, kind, 't'), []);
  }
});

test('the auth of an http target made from credentials is one of its own forms', () => {
  const auth = (credentials) => one('http', http('t', { credentials })).target.auth;
  assert.deepEqual(auth({ token: secret('TOK') }), { bearerEnv: 'secret TOK' });
  assert.deepEqual(auth({ scheme: 'GenieKey', token: secret('TOK') }), { scheme: 'GenieKey', tokenEnv: 'secret TOK' });
  assert.deepEqual(auth({ scheme: '', token: secret('TOK') }), { scheme: '', tokenEnv: 'secret TOK' });
  assert.deepEqual(auth({ user: 'report', password: fromEnv('PW') }), { basicUserEnv: 'user (user)', basicPasswordEnv: 'env PW' });
  assert.equal(auth({}), null);
});

test('a plain user of postgres and mysql is the user of the target; a user from a source is as userEnv', () => {
  const plain = one('postgres', sql('t', { credentials: { user: 'report', password: secret('PW') } })).target;
  assert.equal(plain.user, 'report');
  assert.equal(plain.userEnv, undefined);
  const named = one('postgres', sql('t', { credentials: { user: secret('DBU'), password: secret('PW') } })).target;
  assert.equal(named.user, null);
  assert.equal(named.userEnv, 'secret DBU');
  assert.deepEqual(kindByKey('postgres').secrets(named).users, ['secret DBU']);
});

test('a uri from credentials: the string names the server, the user and the password of the entry win', () => {
  const { target } = one('postgres', { name: 't', allow: ['select'], credentials: { uri: secret('URI') } });
  assert.equal(target.uriEnv, 'secret URI');
  assert.equal(target.passwordEnv, null);
  const both = one('redis', { name: 't', allow: ['get'], credentials: { uri: fromEnv('URI'), password: secret('PW') } }).target;
  assert.deepEqual([both.uriEnv, both.passwordEnv], ['env URI', 'secret PW']);
});

test('kubeconfig, identityFile and clientConfig take a file, as the plain field does', () => {
  const lab = one('kubernetes', kube('lab', { credentials: { kubeconfig: file('~/kube/lab.yaml') } })).target;
  assert.equal(lab.kubeconfig, path.join(process.env.HOME, 'kube/lab.yaml'));
  const web = one('ssh', {
    name: 'web1', host: 'web1', allow: ['ls'], credentials: { identityFile: file('/keys/id') },
  }).target;
  assert.equal(web.identityFile, '/keys/id');
  const logs = one('kafka', {
    name: 'logs', bootstrap: 'kafka1:9092', allow: ['kafka-topics.sh --list'], credentials: { clientConfig: file('/keys/client.properties') },
  }).target;
  assert.equal(logs.clientConfig, '/keys/client.properties');
});

test('a whole file from another source keeps its reference in the field, is looked up as a secret, and is no file to protect', () => {
  const inventory = load({
    ssh: [{
      name: 'web1', host: 'web1', allow: ['ls'], credentials: { identityFile: secret('WEB1_KEY') },
    }],
    kubernetes: [kube('lab', {
      credentials: { kubeconfig: bash('cat lab.yaml') },
      tunnel: {
        host: 'bastion1', localPort: 16443, remote: '127.0.0.1:6443', credentials: { identityFile: fromEnv('TUNNEL_KEY') },
      },
    })],
    kafka: [{
      name: 'logs', bootstrap: 'kafka1:9092', allow: ['topics --list'], credentials: { clientConfig: secret('CLIENT') },
    }],
    redis: [{
      name: 'cache', host: 'redis1', allow: ['ping'], tunnel: { host: 'bastion1', credentials: { identityFile: secret('HOP_KEY') } },
    }],
  });
  assert.equal(inventory.ssh[0].identityFile, 'secret WEB1_KEY');
  assert.equal(inventory.kubernetes[0].kubeconfig, 'bash (kubeconfig)');
  assert.equal(inventory.kubernetes[0].tunnel.identityFile, 'env TUNNEL_KEY');
  assert.equal(inventory.kafka[0].clientConfig, 'secret CLIENT');
  assert.equal(tunnelRoute(inventory, 'redis', 'cache').identityFile, 'secret HOP_KEY');
  assert.deepEqual(credentialVariables(inventory).sort(), ['CLIENT', 'HOP_KEY', 'TUNNEL_KEY', 'WEB1_KEY']);
  const refs = referencesOf(inventory);
  assert.equal(refs.get('secret WEB1_KEY').whole, true);
  const { files } = everySecretFile(inventory, { others: [], unreadable: null, reason: null });
  assert.ok(files.every((one) => path.isAbsolute(one)), files.join(' '));
});

test('one key file of a source behind one server is one connection, two are refused', () => {
  const hop = (name, key) => ({
    name, host: 'redis1', allow: ['ping'], tunnel: { host: 'bastion1', credentials: { identityFile: secret(key) } },
  });
  assert.doesNotThrow(() => load({ redis: [hop('a', 'K'), hop('b', 'K')] }));
  refuses(
    { redis: [hop('a', 'K'), hop('b', 'OTHER')] },
    'redis "b": tunnel: every target behind bastion1 must give the same tunnel.credentials.identityFile, tunnel.options and tunnel.credentials.password, or none (they share one connection)',
  );
});

test('a new cluster of the port forwards takes a kubeconfig from a source; the same source is the same cluster', () => {
  const forward = (name, port, source) => ({
    name, to: `api.shop.svc:${port}`, localPort: port, credentials: { kubeconfig: source },
  });
  const inventory = validateInventory({
    targets: {},
    portforwards: { kubernetes: [forward('a', 8001, secret('LAB')), forward('b', 8002, secret('LAB')), forward('c', 8003, bash('cat x'))] },
  });
  assert.deepEqual(forwardsOf(inventory).map((one) => one.cluster), ['a', 'a', 'c']);
  assert.equal(forwardCluster(inventory, 'a').kubeconfig, 'secret LAB');
  assert.deepEqual(credentialVariables(inventory), ['LAB']);
  assert.throws(() => validateInventory({
    targets: { kubernetes: [kube('lab', { credentials: { kubeconfig: secret('LAB') } })] },
    portforwards: { kubernetes: [forward('a', 8001, secret('LAB'))] },
  }), { message: 'portforwards.kubernetes "a": kubeconfig: it is the one of the kubernetes target "lab"; write "target": "lab"' });
});

test('a tunnel takes password and identityFile in its own credentials', () => {
  const tunnel = { host: 'bastion1', credentials: { password: secret('BP'), identityFile: file('/keys/b') } };
  const { inventory } = one('postgres', sql('shop-db', { credentials: { user: 'report', password: secret('PW') }, tunnel }));
  const route = tunnelRoute(inventory, 'postgres', 'shop-db');
  assert.equal(route.passwordEnv, 'secret BP');
  assert.equal(route.identityFile, '/keys/b');
  assert.deepEqual(routeKeyFiles(inventory), ['/keys/b']);
  assert.deepEqual(credentialVariables(inventory), ['PW', 'BP']);
  const lab = load({
    kubernetes: [kube('lab', {
      kubeconfig: '/keys/kube', tunnel: { host: 'bastion1', localPort: 16443, remote: '127.0.0.1:6443', credentials: { password: fromEnv('BP') } },
    })],
  });
  assert.equal(lab.kubernetes[0].tunnel.passwordEnv, 'env BP');
});

test('a new server and a new cluster of the port forwards take credentials, a way to a target takes none', () => {
  const inventory = validateInventory({
    targets: {},
    portforwards: {
      ssh: [{
        name: 'pf1', to: 'db1:5432', host: 'bastion1', credentials: { password: secret('BP') },
      }],
      kubernetes: [{
        name: 'pf2', to: 'web.shop.svc:80', credentials: { kubeconfig: file('/keys/kube') },
      }],
    },
  });
  assert.equal(tunnelRoute(inventory, 'portforward', 'pf1').passwordEnv, 'secret BP');
  assert.deepEqual(routeKeyFiles(inventory), ['/keys/kube']);
  assert.throws(() => validateInventory({
    targets: { kubernetes: [kube('lab', { credentials: { kubeconfig: file('/keys/kube') } })] },
    portforwards: { kubernetes: [{ name: 'pf2', to: 'web.shop.svc:80', credentials: { kubeconfig: file('/keys/kube') } }] },
  }), { message: 'portforwards.kubernetes "pf2": kubeconfig: it is the one of the kubernetes target "lab"; write "target": "lab"' });
  assert.throws(() => validateInventory({
    targets: { ssh: [{ name: 'web1', host: 'web1', allow: ['ls'] }] },
    portforwards: {
      ssh: [{
        name: 'pf1', to: 'db1:5432', target: 'web1', credentials: { password: secret('BP') },
      }],
    },
  }), { message: /^portforwards\.ssh "pf1": give one way, not both/ });
});

test('env of a command target and of a local mcp server takes a source object per variable', () => {
  const env = {
    A: secret('AK'), B: fromEnv('BK'), C: 'plain', D: bash('echo made-up'), E: bash('echo made-up'), F: bash('echo other'),
  };
  const command = one('command', {
    name: 'report', program: 'echo', allow: ['now'], env,
  }).target;
  assert.deepEqual(command.env, {
    A: 'secret AK', B: 'env BK', D: 'bash (env["D"])', E: 'bash (env["E"])', F: 'bash (env["F"])',
  });
  assert.deepEqual(command.plainEnv, { C: 'plain' });
  assert.deepEqual(names('command', command), ['secret AK', 'env BK', 'bash (env["D"])', 'bash (env["E"])', 'bash (env["F"])']);
  const mcp = one('mcp', {
    name: 'm', command: ['server'], allow: ['a'], env: { A: secret('AK'), C: 'plain' },
  }).target;
  assert.deepEqual(mcp.env, { A: { fromEnv: 'secret AK' }, C: 'plain' });
  refuses(
    { command: [{ name: 'r', program: 'echo', allow: ['now'], env: { A: { from: 'secret', name: 'x' } } }] },
    'command "r": env["A"]: with "from": "secret", the fields must be exactly "from" and "key"',
  );
});

test('a reviewer takes apiKey', () => {
  const reviewers = { r1: { baseUrl: 'https://web1.example.com', model: 'm', credentials: { apiKey: secret('RK') } } };
  const inventory = load({}, { reviewers });
  assert.equal(inventory.reviewers.r1.keyEnv, 'secret RK');
  assert.deepEqual(credentialVariables(inventory), ['RK']);
  refuses({}, 'reviewer "r1": credentials.apiKey: must be { from, key }, never the API key itself', {
    reviewers: { r1: { ...reviewers.r1, credentials: { apiKey: 'sk-made-up-123' } } },
  });
});

test('only a user takes a plain text; every other key refuses it without repeating it', () => {
  refuses(
    { postgres: [sql('shop-db', { credentials: { user: 'u', password: 'made-up-pass' } })] },
    'postgres "shop-db": credentials.password: must be { from, key }, never the password itself',
  );
  refuses(
    { mongodb: [{ name: 't', database: 'shop', allow: ['find a'], credentials: { uri: 'mongodb://u:p@db1' } }] },
    'mongodb "t": credentials.uri: must be { from, key }, never the connection string itself',
  );
  refuses(
    { http: [http('t', { credentials: { token: 'made-up-token' } })] },
    'http "t": credentials.token: must be { from, key }, never the token itself',
  );
  refuses(
    { http: [http('t', { credentials: { headers: { 'X-Key': 'made-up' } } })] },
    'http "t": credentials.headers["X-Key"]: must be { from, key }, never the header value itself',
  );
  refuses(
    { http: [http('t', { credentials: { headers: { 'bad name': 'made-up' } } })] },
    'http "t": credentials.headers[#1]: must be { from, key }, never the header value itself',
  );
  refuses(
    { redis: [{ name: 't', host: 'db1', allow: ['get'], credentials: { user: 'u'.repeat(257), password: secret('PW') } }] },
    'redis "t": credentials.user: a user name is 1 to 256 printable characters',
  );
  refuses(
    { redis: [{ name: 't', host: 'db1', allow: ['get'], credentials: { user: 'a\nb', password: secret('PW') } }] },
    'redis "t": credentials.user: a user name is 1 to 256 printable characters',
  );
  refuses(
    { redis: [{ name: 't', host: 'db1', allow: ['get'], credentials: { user: '', password: secret('PW') } }] },
    'redis "t": credentials.user: must be { from, key }, never the user name itself',
  );
});

test('old and new for the same key in one entry are refused', () => {
  const cases = [
    [{ ssh: [{ name: 't', host: 'web1', allow: ['ls'], passwordEnv: 'A', credentials: { password: secret('B') } }] }, 'ssh "t": give passwordEnv or credentials.password, not both'],
    [{ ssh: [{ name: 't', host: 'web1', allow: ['ls'], identityFile: '/k', credentials: { identityFile: file('/k') } }] }, 'ssh "t": give identityFile or credentials.identityFile, not both'],
    [{ postgres: [sql('t', { user: 'a', credentials: { user: 'b', password: secret('B') } })] }, 'postgres "t": give user or credentials.user, not both'],
    [{ postgres: [sql('t', { user: 'a', credentials: { user: secret('U'), password: secret('B') } })] }, 'postgres "t": give user or credentials.user, not both'],
    [{ postgres: [sql('t', { userEnv: 'U', credentials: { user: 'b', password: secret('B') } })] }, 'postgres "t": give userEnv or credentials.user, not both'],
    [{ http: [http('t', { auth: { bearerEnv: 'A' }, credentials: { token: secret('B') } })] }, 'http "t": give auth or credentials.token, credentials.user or credentials.password, not both'],
    [{ http: [http('t', { secretHeaders: { 'X-A': 'A' }, credentials: { headers: { 'X-B': secret('B') } } })] }, 'http "t": give secretHeaders or credentials.headers, not both'],
    [{ kubernetes: [kube('t', { kubeconfig: '/k', tunnel: { host: 'b', localPort: 16443, remote: 'a:1', passwordEnv: 'A', credentials: { password: secret('B') } } })] }, 'kubernetes "t": give tunnel.passwordEnv or tunnel.credentials.password, not both'],
  ];
  for (const [targets, text] of cases) refuses(targets, text);
});

test('the shape of credentials', () => {
  refuses({ ssh: [{ name: 't', host: 'web1', allow: ['ls'], credentials: 'made-up' }] }, 'ssh "t": credentials: must be an object');
  refuses({ ssh: [{ name: 't', host: 'web1', allow: ['ls'], credentials: { token: secret('A') } }] }, 'ssh "t": credentials: the fields here are password, identityFile');
  refuses({ http: [http('t', { credentials: { apiKey: secret('A') } })] }, 'http "t": credentials: the fields here are token, scheme, user, password, headers');
  refuses({ mcp: [{ name: 't', url: 'https://web1.example.com', allow: ['a'], credentials: { password: secret('A') } }] }, 'mcp "t": credentials: the fields here are token, user, headers');
  refuses({ sqlite: [{ name: 't', file: '/db', allow: ['select'], credentials: {} }] }, 'sqlite "t": unknown field "credentials"');
  refuses({ postgres: [sql('t', { user: 'u', passwordEnv: 'P', tunnel: { host: 'b', credentials: 'x' } })] }, 'postgres "t": tunnel.credentials: must be an object');
  refuses({ postgres: [sql('t', { user: 'u', passwordEnv: 'P', tunnel: { host: 'b', credentials: { user: 'x' } } })] }, 'postgres "t": tunnel.credentials: the fields here are password, identityFile');
  refuses({ http: [http('t', { credentials: { headers: 'x' } })] }, 'http "t": credentials.headers: must be an object of header names, each with { from, key }');
});

test('the combinations of an http target', () => {
  const of = (credentials) => ({ http: [http('t', { credentials })] });
  refuses(of({ scheme: 'GenieKey' }), 'http "t": credentials.scheme: needs credentials.token');
  refuses(of({ token: secret('A'), user: 'u' }), 'http "t": give credentials.token, or credentials.user and credentials.password, not both');
  refuses(of({ token: secret('A'), password: secret('B') }), 'http "t": give credentials.token, or credentials.user and credentials.password, not both');
  refuses(of({ user: 'u' }), 'http "t": credentials.user and credentials.password must be given together');
  refuses(of({ password: secret('B') }), 'http "t": credentials.user and credentials.password must be given together');
  assert.throws(() => load(of({ scheme: 'Basic', token: secret('A') })), { message: /^http "t": credentials\.scheme: Basic / });
});

test('the rules of the old fields hold for the keys, and their texts name the keys', () => {
  refuses(
    { postgres: [{ name: 't', host: 'db1', allow: ['select'], credentials: { uri: secret('U') } }] },
    'postgres "t": give credentials.uri or host, not both',
  );
  refuses(
    { postgres: [{ name: 't', allow: ['select'], credentials: { uri: secret('U'), user: 'u' } }] },
    'postgres "t": credentials.user next to credentials.uri needs credentials.password; the password in the string belongs to the user in the string',
  );
  refuses(
    { postgres: [sql('t', { credentials: { user: secret('DB_PASSWORD'), password: secret('P') } })] },
    'postgres "t": credentials.user: DB_PASSWORD is named like a password; a password belongs in credentials.password, and credentials.user names the variable of the user name',
  );
  refuses(
    { mysql: [sql('t', { credentials: { user: secret('P'), password: secret('P') } })] },
    'mysql "t": credentials.user and credentials.password use the same secret; each needs a source of its own',
  );
  refuses(
    { elasticsearch: [service('t', { credentials: { apiKey: secret('K'), user: 'u', password: secret('P') } })] },
    'elasticsearch "t": give credentials.user and credentials.password, or credentials.apiKey, not both',
  );
  // A refusal of the kind about something else keeps its own words.
  refuses({ ssh: [{ name: 't', host: 'web1', credentials: { password: secret('P') }, allow: 7 }] }, (() => {
    try {
      load({ ssh: [{ name: 't', host: 'web1', passwordEnv: 'P', allow: 7 }] });
    } catch (err) {
      return err.message;
    }
    return '';
  })());
});

test('the old fields keep working, and each is named once with its new form', () => {
  const warnings = (kind, entry, more) => oldFieldWarnings(one(kind, entry, more).inventory, kind, entry.name);
  assert.deepEqual(warnings('ssh', {
    name: 't', host: 'web1', allow: ['ls'], passwordEnv: 'PW', identityFile: '/keys/id',
  }), [
    'passwordEnv is old; write "credentials": { "password": { "from": "secret", "key": "PW" } }',
    'identityFile is old; write "credentials": { "identityFile": { "from": "file", "key": "..." } }',
  ]);
  assert.deepEqual(warnings('postgres', sql('t', { user: 'report', passwordEnv: 'PW', tunnel: { host: 'b', passwordEnv: 'BP', identityFile: '/k' } })), [
    'passwordEnv is old; write "credentials": { "password": { "from": "secret", "key": "PW" } }',
    'user is old; write "credentials": { "user": "..." }',
    'tunnel.passwordEnv is old; write "tunnel": { "credentials": { "password": { "from": "secret", "key": "BP" } } }',
    'tunnel.identityFile is old; write "tunnel": { "credentials": { "identityFile": { "from": "file", "key": "..." } } }',
  ]);
  assert.deepEqual(warnings('http', http('t', { auth: { bearerEnv: 'A' } })), ['auth.bearerEnv is old; write "credentials": { "token": { "from": "secret", "key": "A" } }']);
  assert.deepEqual(warnings('http', http('t', { auth: { basicUserEnv: 'U', basicPasswordEnv: 'P' } })), [
    'auth.basicUserEnv is old; write "credentials": { "user": { "from": "secret", "key": "U" } }',
    'auth.basicPasswordEnv is old; write "credentials": { "password": { "from": "secret", "key": "P" } }',
  ]);
  assert.deepEqual(warnings('http', http('t', { auth: { headerName: 'X-Key', headerEnv: 'K' }, secretHeaders: { 'X-B': 'B', 'X-C': 'C' } })), [
    'auth.headerEnv is old; write "credentials": { "headers": { "HEADER": { "from": "secret", "key": "K" } } }',
    'secretHeaders is old; write "credentials": { "headers": { "HEADER1": { "from": "secret", "key": "B" }, "HEADER2": { "from": "secret", "key": "C" } } }',
  ]);
  assert.deepEqual(warnings('http', http('t', { auth: { scheme: 'GenieKey', tokenEnv: 'K' } })), [
    'auth.tokenEnv is old; write "credentials": { "scheme": "GenieKey", "token": { "from": "secret", "key": "K" } }',
  ]);
  assert.deepEqual(warnings('command', {
    name: 't', program: 'echo', allow: ['a'], env: { A: { fromEnv: 'AK' }, B: 'plain' },
  }), ['env["A"].fromEnv is old; write "env": { "A": { "from": "secret", "key": "AK" } }']);
  // A name with a command in secrets is given by that command, which the new form runs through bash.
  assert.deepEqual(warnings('http', http('t', { auth: { bearerEnv: 'A' } }), { secrets: { A: { command: ['pass', 'show', 'a'] } } }), [
    'auth.bearerEnv is old; write "credentials": { "token": { "from": "bash", "args": "..." } }',
  ]);
});

test('the old fields of a reviewer and of a port forward are said with their names', () => {
  const inventory = validateInventory({
    reviewers: { r1: { baseUrl: 'https://web1.example.com', model: 'm', keyEnv: 'RK' } },
    targets: { command: [{ name: 'c', program: 'echo', allow: ['a'], review: { reviewer: 'r1', policy: 'reads only' } }] },
    portforwards: {
      ssh: [{
        name: 'pf1', to: 'db1:5432', host: 'bastion1', passwordEnv: 'BP',
      }],
      kubernetes: [{ name: 'pf2', to: 'web.shop.svc:80', kubeconfig: '/keys/kube' }],
    },
  });
  const forwards = [{ name: 'pf1' }, { name: 'pf2' }];
  assert.deepEqual(sharedOldFieldWarnings(inventory, [...inventory.command, ...inventory.command, {}], forwards), [
    'reviewer "r1": keyEnv is old; write "credentials": { "apiKey": { "from": "secret", "key": "RK" } }',
    'portforward "pf1": passwordEnv is old; write "credentials": { "password": { "from": "secret", "key": "BP" } }',
    'portforward "pf2": kubeconfig is old; write "credentials": { "kubeconfig": { "from": "file", "key": "..." } }',
  ]);
  assert.deepEqual(sharedOldFieldWarnings(inventory, [], []), []);
});

test('a command of secrets is for an old field only', () => {
  refuses(
    { http: [http('t', { credentials: { token: secret('A') } })] },
    'inventory: secrets: A: no target or reviewer uses it',
    { secrets: { A: { command: ['pass'] } } },
  );
});

test('credentialVariables: the keys of secret and env sources, never a file, a bash source or a plain user', () => {
  const inventory = load({
    command: [{
      name: 'c', program: 'echo', allow: ['a'], env: {
        A: secret('A'), B: fromEnv('B'), C: file('/c'), D: bash('x'), E: { fromEnv: 'E' },
      },
    }],
    rabbitmq: [service('m', { credentials: { user: 'report', password: secret('P') } })],
  });
  assert.deepEqual([...credentialVariables(inventory)].sort(), ['A', 'B', 'E', 'P']);
});

test('a copy of an inventory has no references, so it throws rather than miss one', () => {
  const inventory = load({});
  for (const read of [referencesOf, credentialFiles]) assert.throws(() => read({ ...inventory }), /not an inventory that validateInventory gave/);
});

test('secretNameOf: a variable, the key of secret and env, and nothing for the other sources', () => {
  assert.equal(secretNameOf('A'), 'A');
  assert.equal(secretNameOf('secret A'), 'A');
  assert.equal(secretNameOf('env A'), 'A');
  for (const ref of ['file (password)', 'bash (env["A"])', 'user (user 2)']) assert.equal(secretNameOf(ref), null);
});

test('credentialRefs: one reference for one source, the field by the name that asks', () => {
  const refs = credentialRefs();
  const entry = (credentials) => ({
    name: 'x', host: 'web1', allow: ['ls'], credentials,
  });
  refs.take('ssh', entry({ password: bash('x') }), 'ssh "a"', 'a');
  refs.take('ssh', entry({ password: bash('x') }), 'ssh "b"', 'b');
  assert.deepEqual([...refs.refs.keys()], ['bash (password)']);
  assert.deepEqual([...refs.refs.get('bash (password)').fields], [['a', 'credentials.password'], ['b', 'credentials.password']]);
  // Another source of the same key has a number; the password of a tunnel is the key password too.
  refs.take('ssh', entry({ password: bash('y') }), 'ssh "e"', 'e');
  refs.take('postgres', sql('t', { credentials: { user: 'report', password: secret('P') }, tunnel: { host: 'b1', credentials: { password: bash('x') } } }), 'postgres "t"', 't');
  assert.deepEqual([...refs.refs.keys()].filter((ref) => ref.startsWith('bash')), ['bash (password)', 'bash (password 2)']);
  // A kind without credentials keeps the entry, and an error that is no inventory error is given as it is.
  const plain = refs.take('sqlite', entry({}), 'sqlite "c"', 'c');
  assert.deepEqual(plain.entry, entry({}));
  const failure = new Error('x');
  assert.equal(refs.take('ssh', entry({ password: bash('x') }), 'ssh "d"', 'd').rename(failure), failure);
});

test('a file source is a file no local target may reach, in this inventory and in every other one', () => {
  const inventory = load({ http: [http('t', { credentials: { token: file('/keys/token') } })] });
  assert.deepEqual(credentialFiles(inventory), ['/keys/token']);
  const other = {
    targets: {
      http: [{ credentials: { token: file('~/keys/other'), headers: { 'X-A': file('/keys/header') } } }],
      command: [{ env: { A: file('/keys/env') } }],
      ssh: [{ tunnel: { credentials: { identityFile: file('/keys/tunnel') } } }, null, 7],
    },
    reviewers: { r: { credentials: { apiKey: file('relative/is/no/path') } } },
    portforwards: { kubernetes: [{ credentials: { kubeconfig: file('/keys/kube') } }] },
  };
  const { files } = everySecretFile(inventory, { others: [{ where: 'x', raw: other }], unreadable: null });
  for (const wanted of ['/keys/token', path.join(process.env.HOME, 'keys/other'), '/keys/header', '/keys/env', '/keys/tunnel', '/keys/kube']) {
    assert.ok(files.includes(wanted), `${wanted}: ${files.join(' ')}`);
  }
  assert.ok(!files.some((f) => f.includes('relative')));
});

// The sources of the references of an inventory, with a store and a terminal that record what they are asked.
function sourcesOf(inventory, { held = {}, stored = {}, answers = [] } = {}) {
  const written = {};
  const said = [];
  const sources = secretSources({
    held: new Map(Object.entries(held)),
    commands: {},
    commandEnv: { PATH: process.env.PATH },
    refs: referencesOf(inventory),
    vault: {
      read: async (_, name) => (Object.hasOwn(stored, name) ? { value: stored[name] } : { missing: true }),
      write: async (_, name, value) => {
        written[name] = value;
        return { ok: true };
      },
    },
    terminal: { canAsk: true, exclusive: (fn) => fn(), ask: async () => ({ value: answers.shift() ?? '' }) },
    ask: true,
    say: (line) => said.push(line),
  });
  return { sources, written, said };
}

test('lookup reads the source of a reference, and its error names the key of credentials', async () => {
  const dir = tempDir('ks-cred-');
  fs.writeFileSync(path.join(dir, 'key'), 'from-the-file\n');
  const inventory = load({
    http: [
      http('a', { credentials: { token: secret('TOK') } }),
      http('b', { credentials: { user: 'report', password: secret('TOK') } }),
      http('c', { credentials: { token: fromEnv('UNSET') } }),
      http('d', { credentials: { token: file(path.join(dir, 'key')) } }),
      http('e', { credentials: { token: bash('printf made-up-value') } }),
    ],
  });
  const { sources, written, said } = sourcesOf(inventory, { answers: ['typed-value'] });
  const [a, b, c, d, e] = inventory.http.map((target) => target.auth.bearerEnv ?? target.auth.basicUserEnv);
  const read = async (ref, about) => sources.lookup(ref, about);
  assert.deepEqual(await read(c, 'c'), { error: 'credentials.token: env UNSET is not set' });
  assert.equal((await read(c, 'another')).error, 'credentials.token: env UNSET is not set');
  assert.deepEqual(await read(d, 'd'), { value: 'from-the-file', from: 'file' });
  assert.deepEqual(await read(e, 'e'), { value: 'made-up-value', from: 'bash' });
  assert.deepEqual(await read(a, 'a'), { value: 'typed-value', from: 'typed' });
  assert.deepEqual(await read(b, 'b'), { value: 'report', from: 'plain' });
  await sources.remember([a, b, c, d]);
  assert.deepEqual(written, { TOK: 'typed-value' });
  assert.deepEqual(said, ['remembered TOK']);
  assert.deepEqual(sources.origins([c]).map((o) => [o.name, o.source]), [['TOK', 'typed']]);
  assert.deepEqual(sources.origins([a]), []);
});

test('two targets with a plain user name each get their own', async () => {
  const inventory = load({
    http: ['viewer', 'root', 'viewer'].map((user, i) => http(`w${i}`, { credentials: { user, password: secret('TOK') } })),
    redis: ['reader', 'admin'].map((user, i) => ({
      name: `r${i}`, host: 'db1', allow: ['get'], credentials: { user, password: secret('TOK') },
    })),
  });
  const { sources } = sourcesOf(inventory);
  const users = [...inventory.http.map((target) => target.auth.basicUserEnv), ...inventory.redis.map((target) => target.userEnv)];
  const got = await Promise.all(users.map((ref) => sources.lookup(ref, 'a')));
  assert.deepEqual(got.map(({ value }) => value), ['viewer', 'root', 'viewer', 'reader', 'admin']);
});

test('a value of many lines is hidden line by line, the lines of 8 characters or more', () => {
  const value = 'first-line-of-key\r\n}\nsecond-line-of-key';
  assert.equal(hideSecrets('a first-line-of-key b } c second-line-of-key', [value]), 'a [hidden] b } c [hidden]');
  assert.equal(hideSecrets(value, [value]), '[hidden]');
});

test('the web page lists the names of secrets of sources, and no file or command', () => {
  const root = tempDir('ks-cred-web-');
  const configDir = path.join(root, 'cfg');
  fs.mkdirSync(configDir, { mode: 0o700 });
  fs.writeFileSync(path.join(configDir, 'inventory.json'), JSON.stringify({
    targets: {
      command: [{
        name: 'c', program: 'echo', allow: ['a'], env: { A: secret('AK'), B: bash('x'), C: fromEnv('CK') },
      }],
      ssh: [{
        name: 'web1', host: 'web1', allow: ['ls'], tunnel: undefined, credentials: { password: secret('PW') },
      }],
      elasticsearch: [service('es', { credentials: { user: 'report', password: file('/keys/es') }, tunnel: { host: 'bastion1', credentials: { password: secret('BP') } } })],
      rabbitmq: [service('mq', { credentials: { apiKey: undefined, user: 'report', password: secret('MQ') }, tunnel: { host: 'bastion2', credentials: { password: bash('y') } } })],
    },
  }));
  const { projects } = readProjects({ KSPROXY_CONFIG_DIR: configDir, KSPROXY_STATE_DIR: path.join(root, 'st') });
  assert.equal(projects[0].error, null);
  const watched = {
    name: null, project: projects[0], items: itemsOf(projects[0]), tally: newTally(),
  };
  const line = secretsLineOf(watched, false, undefined);
  assert.deepEqual(line.items.map((item) => item.name), ['AK', 'BP', 'CK', 'MQ', 'PW']);
});

test('a target and its tunnel keep their own sources, also when both have the same name', () => {
  const tunnel = (more) => ({ host: 'bastion1', ...more });
  const load1 = (entry) => {
    const { inventory, target } = one('postgres', sql('t', entry));
    return [target.passwordEnv, tunnelRoute(inventory, 'postgres', 't').passwordEnv];
  };
  assert.deepEqual(load1({ credentials: { user: 'u', password: secret('P') }, tunnel: tunnel({ credentials: { password: fromEnv('P') } }) }), ['secret P', 'env P']);
  assert.deepEqual(load1({ user: 'u', passwordEnv: 'P', tunnel: tunnel({ credentials: { password: secret('P') } }) }), ['P', 'secret P']);
  assert.deepEqual(load1({ credentials: { user: 'u', password: secret('P') }, tunnel: tunnel({ passwordEnv: 'P' }) }), ['secret P', 'P']);
  const web = one('http', http('t', { auth: { basicUserEnv: 'U', basicPasswordEnv: 'P' }, tunnel: tunnel({ credentials: { password: secret('P') } }) }));
  assert.equal(web.target.auth.basicPasswordEnv, 'P');
  assert.equal(tunnelRoute(web.inventory, 'http', 't').passwordEnv, 'secret P');
});

test('a lookup names the key that asked: of the target, of its tunnel, and a header by its number', async () => {
  const inventory = load({
    postgres: [sql('t', { credentials: { user: 'u', password: fromEnv('P') }, tunnel: { host: 'bastion1', credentials: { password: fromEnv('P') } } })],
    http: [http('h', { credentials: { headers: { 'X-Private': fromEnv('H') } } })],
  });
  const { sources } = sourcesOf(inventory);
  assert.equal((await sources.lookup('env P', 't')).error, 'credentials.password: env P is not set');
  assert.equal((await sources.lookup('env P', 'the tunnel of t')).error, 'tunnel.credentials.password: env P is not set');
  assert.equal((await sources.lookup('env H', 'h')).error, 'credentials.headers[#1]: env H is not set');
});

test('a key that is needed and not given is said as needed', () => {
  refuses({ postgres: [sql('t', { credentials: { user: 'u' } })] }, 'postgres "t": needs credentials.password: { from, key }');
});

test('the way out of a refused password is one that can be typed, for every source', () => {
  assert.equal(wayOutOf('secret P', 'store'), 'to replace P, run: ksproxy secrets set P');
  assert.equal(wayOutOf('env P', 'env'), 'P came from the variable P: change it and start again');
  assert.equal(wayOutOf('file #1', 'file'), 'the password came from its file in "credentials": change the file and start again');
  assert.equal(wayOutOf('bash #2', 'bash'), 'the password came from its bash source in "credentials": change what it gives and start again');
});

test('lines are hidden also without their indent, and fast when there are thousands', () => {
  assert.equal(hideSecrets('password: made-up-pw-1', ['db:\n    password: made-up-pw-1\n']), '[hidden]');
  const many = Array.from({ length: 7000 }, (_, i) => `line-${i}-x`).join('\n');
  const started = Date.now();
  assert.equal(hideSecrets(`${'line-none '.repeat(100000)}line-6999-x`, [many]).endsWith(' [hidden]'), true);
  assert.ok(Date.now() - started < 5000);
});

test('a refusal of a kind about a plain user names credentials.user; a kind without keys keeps its words', () => {
  assert.throws(() => load({ postgres: [sql('t', { credentials: { user: 'a b', password: secret('P') } })] }), { message: /^postgres "t": credentials\.user: must / });
  assert.throws(() => load({
    command: [{
      name: 'c', program: 'echo', allow: 7, env: { A: secret('A') },
    }],
  }), { message: /^command "c": allow/ });
});

test('a password that a server refused is one, however its name is written; a source without a name is its own', () => {
  const memory = loginMemory();
  const way = (name, passwordEnv) => ({
    name, host: 'web1', options: [], passwordEnv,
  });
  memory.failed(way('a', 'P'));
  assert.match(memory.problem(way('b', 'secret P')), /^not tried: an earlier login of a failed/);
  memory.failed(way('c', 'bash (password)'));
  assert.match(memory.problem(way('d', 'bash (password)')), /^not tried: an earlier login of c failed/);
  assert.equal(memory.problem(way('e', 'bash (password 2)')), null);
});

test('passwordEnv and a secret source of the same name behind one server are not the same, and the refusal says why', () => {
  const server = (name, more) => ({
    name, host: 'redis1', allow: ['ping'], tunnel: { host: 'bastion1', ...more },
  });
  assert.throws(
    () => load({ redis: [server('a', { passwordEnv: 'P' }), server('b', { credentials: { password: secret('P') } })] }),
    { message: /must give the same .* \(they share one connection\); the old field with "P" and the secret "P" are not the same: the old field reads the variable first$/ },
  );
  // In the other order the secret comes first: the text names the old field all the same, not "secret P".
  assert.throws(
    () => load({ redis: [server('a', { credentials: { password: secret('P') } }), server('b', { passwordEnv: 'P' })] }),
    { message: /must give the same .* \(they share one connection\); the old field with "P" and the secret "P" are not the same: the old field reads the variable first$/ },
  );
  assert.throws(
    () => load({ redis: [server('a', { credentials: { password: secret('P') } }), server('b', {})] }),
    { message: 'redis "b": tunnel: every target behind bastion1 must give the same tunnel.credentials.identityFile, tunnel.options and tunnel.credentials.password, or none (they share one connection)' },
  );
});

test('one source for the two keys of one login is refused, in every kind that has them', () => {
  const sources = [[bash('echo made-up'), 'bash line'], [file('/keys/one'), 'file'], [secret('ONE'), 'secret'], [fromEnv('ONE'), 'variable']];
  for (const [source, what] of sources) {
    const same = (kind, entry, first, second) => assert.throws(() => load({ [kind]: [entry] }), {
      message: `${kind} "t": credentials.${first} and credentials.${second} use the same ${what}; each needs a source of its own`,
    });
    const both = { user: source, password: source };
    for (const kind of ['postgres', 'mysql']) same(kind, sql('t', { credentials: both }), 'user', 'password');
    same('postgres', { name: 't', allow: ['select'], credentials: { uri: source, password: source } }, 'uri', 'password');
    same('postgres', { name: 't', allow: ['select'], credentials: { uri: source, user: source, password: secret('P') } }, 'uri', 'user');
    same('redis', { name: 't', host: 'db1', allow: ['get'], credentials: both }, 'user', 'password');
    same('redis', { name: 't', allow: ['get'], credentials: { uri: source, password: source } }, 'uri', 'password');
    same('rabbitmq', service('t', { credentials: both }), 'user', 'password');
    same('elasticsearch', service('t', { credentials: both }), 'user', 'password');
    same('http', http('t', { credentials: both }), 'user', 'password');
    same('mcp', {
      name: 't', url: 'https://web1.example.com/mcp', login: 'basic', allow: ['a'], credentials: { user: source, token: source },
    }, 'user', 'token');
  }
  // Two sources are two, and one source may give two targets, two headers or two variables their value.
  const two = sql('t', { credentials: { user: bash('echo a'), password: bash('echo b') } });
  assert.equal(load({ postgres: [two] }).postgres.length, 1);
  assert.equal(load({ http: [http('t', { credentials: { headers: { 'X-A': secret('K'), 'X-B': secret('K') } } })] }).http.length, 1);
  const env = one('command', {
    name: 'r', program: 'echo', allow: ['now'], env: { A: bash('x'), B: bash('x') },
  }).target.env;
  assert.deepEqual(Object.keys(env), ['A', 'B']);
});

test('lines that start with many blanks are found fast, and still hidden, with and without their indent', () => {
  const indent = ' '.repeat(40);
  const value = Array.from({ length: 3000 }, (_, i) => `${indent}line-${i}-value`).join('\n');
  const started = Date.now();
  const blanks = ' '.repeat(1024 * 1024);
  assert.equal(hideSecrets(blanks, [value]), blanks);
  assert.ok(Date.now() - started < 2000, `${Date.now() - started} ms`);
  assert.equal(hideSecrets(`a${indent}line-7-value b line-2999-value`, [value]), 'a[hidden] b [hidden]');
  // A line that is short without its blanks is found with them; a line of blanks alone is no line.
  const short = 'first-line-of-a-key\n          }\n            \n';
  assert.equal(hideSecrets('x          } y            z', [short]), 'x[hidden] y            z');
});

test('an old field and credentials that name one variable for the two keys of one login are refused', () => {
  const mixed = (kind, entry, first, second, what) => assert.throws(() => load({ [kind]: [entry] }), {
    message: `${kind} "t": ${first} and ${second} use the same ${what}; each needs a source of its own`,
  });
  mixed('rabbitmq', service('t', { userEnv: 'X', credentials: { password: fromEnv('X') } }), 'userEnv', 'credentials.password', 'variable');
  mixed('elasticsearch', service('t', { passwordEnv: 'X', credentials: { user: secret('X') } }), 'credentials.user', 'passwordEnv', 'secret');
  mixed('redis', {
    name: 't', host: 'db1', allow: ['get'], userEnv: 'X', credentials: { password: secret('X') },
  }, 'userEnv', 'credentials.password', 'secret');
  mixed('postgres', sql('t', { user: undefined, uriEnv: 'X', credentials: { password: secret('X') } }), 'uriEnv', 'credentials.password', 'secret');
  mixed('mcp', {
    name: 't', url: 'https://web1.example.com/mcp', login: 'basic', allow: ['a'], userEnv: 'X', credentials: { token: fromEnv('X') },
  }, 'userEnv', 'credentials.token', 'variable');
  // Two names are two, and old fields alone keep their rules.
  assert.equal(load({ rabbitmq: [service('t', { userEnv: 'A', credentials: { password: secret('B') } })] }).rabbitmq.length, 1);
  assert.equal(load({ rabbitmq: [service('t', { userEnv: 'X', passwordEnv: 'X' })] }).rabbitmq.length, 1);
});

test('the web page lists the secrets of targets with and without a login; a key file from a secret is a whole file', () => {
  const root = tempDir('ks-cred-web-whole-');
  const configDir = path.join(root, 'cfg');
  fs.mkdirSync(configDir, { mode: 0o700 });
  fs.writeFileSync(path.join(configDir, 'inventory.json'), JSON.stringify({
    targets: {
      kubernetes: [kube('lab', { kubeconfig: '/keys/kube', tunnel: { host: 'bastion1', localPort: 16443, remote: '127.0.0.1:6443', credentials: { identityFile: secret('JUMP_KEY') } } })],
      ssh: [{ name: 'web1', host: 'web1', allow: ['ls'], credentials: { identityFile: secret('WEB_KEY') } }],
      redis: [{ name: 'open', host: 'db1', allow: ['get'] }, { name: 'string', allow: ['get'], credentials: { uri: secret('REDIS_URI') } }],
      postgres: [{ name: 'pg', allow: ['select'], credentials: { uri: secret('PG_URI') } }],
      http: [http('none', {})],
      command: [{ name: 'c', program: 'echo', allow: ['a'], env: { A: 'plain' } }],
      mcp: [{ name: 'local', command: ['/usr/local/bin/jira-mcp'], env: { A: 'plain' } }, { name: 'remote', url: 'https://web1.example.com/mcp' }],
      kafka: [{ name: 'events', bootstrap: '192.0.2.25:9092' }],
    },
  }));
  const { projects } = readProjects({ KSPROXY_CONFIG_DIR: configDir, KSPROXY_STATE_DIR: path.join(root, 'st') });
  assert.equal(projects[0].error, null);
  const watched = {
    name: null, project: projects[0], items: itemsOf(projects[0]), tally: newTally(),
  };
  // What secrets() of a kind names is always the text of a reference.
  for (const item of watched.items.values()) {
    const refs = kindByKey(item.base ?? item.kind).secrets?.(item.target).env ?? [];
    assert.ok(refs.every((ref) => typeof ref === 'string'), `${item.kind} ${item.name}`);
  }
  const line = secretsLineOf(watched, false, undefined);
  assert.deepEqual(line.items.map((item) => [item.name, item.file === true]), [['JUMP_KEY', true], ['PG_URI', false], ['REDIS_URI', false], ['WEB_KEY', true]]);
});
