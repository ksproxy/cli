import test from 'node:test';
import assert from 'node:assert/strict';
import * as fields from '../src/web/fields.js';
import { KINDS } from '../src/kinds/index.js';
import {
  CONNECTION, FULL, MARK, MINIMAL, targetsOf,
} from './web-fixtures.js';

const {
  EVERY_KIND, SET, SHOWN, fieldsOf, rulesOf,
} = fields;

const rows = (item) => fieldsOf(item).map(({ name, value }) => `${name}=${value}`);
const byName = (items, kind, name) => items.find((item) => item.kind === kind && item.name === name);

// What each target of FULL shows: only the fields of the list, with their value, and no default. No host, port, user,
// database, address, folder, file, program or tunnel: the page shows no connection.
const FULL_ROWS = {
  'ssh web1': ['description=web box', 'maxOutputKiB=2048'],
  'kubernetes kube1': ['description=lab cluster'],
  'local infra': ['description=infra folder'],
  // Of auth, only the names of the variables: the name of the header is no credential variable. Of the URL, only its
  // scheme, as the TLS mode: never its host, port or path.
  'http api': ['tls=https', 'auth.headerEnv=API_KEY', 'description=status api'],
  'command report': ['env.CHILD_TOKEN=REPORT_TOKEN', 'description=reports', 'ping=status --quick', 'pingEvery=60'],
  'elasticsearch es1': ['tls=https', 'auth.apiKeyEnv=ES_KEY', 'description=search'],
  'elasticsearch es2': ['tls=https', 'auth.basicUserEnv=ES_USER', 'auth.basicPasswordEnv=ES_PASS'],
  'rabbitmq mq1': ['tls=http', 'auth.basicUserEnv=MQ_USER', 'auth.basicPasswordEnv=MQ_PASS', 'description=queues'],
  'redis cache': ['tls=true', 'userEnv=R_USER', 'passwordEnv=R_PASS', 'description=cache'],
  // A connection string and a user from a variable: the name of the variable, and nothing of the connection.
  'redis cache2': ['userEnv=R_USER', 'passwordEnv=R_PASS', 'uriEnv=R_URI'],
  // tls verify is the default of a target with a caFile.
  'postgres pg': ['passwordEnv=PG_PASS', 'readOnly=false', 'description=shop db'],
  'postgres pg2': ['uriEnv=PG_URI'],
  'postgres pg3': ['passwordEnv=PG_PASS', 'userEnv=PG_USER'],
  // The name of the port forward that it uses, and nothing of where that leads.
  'postgres pg4': ['passwordEnv=PG_PASS', 'portforward=shop-way'],
  'mysql my': ['passwordEnv=MY_PASS', 'readOnly=false', 'tls=require', 'description=billing db'],
  'mysql my2': ['passwordEnv=MY_PASS', 'tls=require', 'userEnv=MY_USER', 'uriEnv=MY_URI'],
  'sqlite lite': ['readOnly=false', 'description=app db'],
  'oracle ora': ['passwordEnv=ORA_PASS', 'readOnly=false', 'description=erp database', 'userEnv=ORA_USER'],
  'mongodb mongo': ['uriEnv=MONGO_URI', 'writes=true', 'description=docs'],
  'kafka events': ['writes=true', 'description=events'],
  'cassandra cass': ['passwordEnv=CASS_PASS', 'readOnly=false', 'tls=require', 'description=events db'],
  'cassandra cass2': ['passwordEnv=CASS_PASS', 'userEnv=CASS_USER'],
  // A plain value of env is not shown, the variable of a fromEnv is.
  'mcp jira': ['description=tickets', 'timeoutSeconds=30', 'env.JIRA_URL=set', 'env.JIRA_TOKEN=JIRA_TOKEN'],
  'mcp remote': ['tls=https', 'tokenEnv=MCP_TOKEN', 'userEnv=MCP_USER', 'pingTimeoutSeconds=25'],
  'mcp oauth1': ['tls=http'],
  'mssql ms': ['passwordEnv=MS_PASS', 'readOnly=false', 'tls=require', 'description=order db'],
  'mssql ms2': ['passwordEnv=MS_PASS', 'userEnv=MS_USER'],
};

test('the fields of a target of each kind: only those of the list, never a marked value, never a connection', () => {
  const items = targetsOf(FULL);
  assert.deepEqual(items.map((item) => `${item.kind} ${item.name}`), Object.keys(FULL_ROWS));
  for (const item of items) {
    const shown = rows(item);
    assert.deepEqual(shown, FULL_ROWS[`${item.kind} ${item.name}`], `${item.kind} ${item.name}`);
    for (const value of [MARK, ...CONNECTION]) assert.ok(!shown.join('\n').includes(value), `${item.kind} ${item.name}: ${value}`);
  }
});

test('the list of fields: the description, the names of the credential variables, read-only, the TLS mode, the limits and the name of a portforward', () => {
  assert.deepEqual(EVERY_KIND, ['description', 'maxOutputKiB', 'portforward']);
  const sql = ['uriEnv', 'userEnv', 'passwordEnv', 'readOnly', 'tls'];
  assert.deepEqual(SHOWN, {
    ssh: [],
    kubernetes: [],
    local: [],
    http: ['baseUrl', 'auth'],
    command: ['env', 'ping', 'pingEvery'],
    elasticsearch: ['baseUrl', 'url', 'auth'],
    rabbitmq: ['baseUrl', 'url', 'auth'],
    redis: ['tls', 'uriEnv', 'userEnv', 'passwordEnv'],
    postgres: sql,
    mysql: sql,
    cassandra: ['userEnv', 'passwordEnv', 'readOnly', 'tls'],
    sqlite: ['readOnly'],
    oracle: ['userEnv', 'passwordEnv', 'readOnly', 'tls'],
    mongodb: ['uriEnv', 'writes'],
    kafka: ['writes'],
    mcp: ['url', 'env', 'tokenEnv', 'userEnv', 'timeoutSeconds', 'pingTimeoutSeconds'],
    mssql: ['userEnv', 'passwordEnv', 'readOnly', 'tls'],
  });
});

test('every field name of the list is a key of the targets of its kind, as validated or as written in the file', () => {
  const items = targetsOf(FULL);
  assert.deepEqual(Object.keys(SHOWN), KINDS.map((kind) => kind.key));
  for (const kind of KINDS) {
    const keys = new Set(items.filter((item) => item.kind === kind.key).flatMap((item) => Object.keys(item.target)));
    // The keys of the file, which an entry of a file that is not valid has, such as url of elasticsearch.
    for (const entry of FULL[kind.key]) for (const key of Object.keys(entry)) keys.add(key);
    for (const name of SHOWN[kind.key]) assert.ok(keys.has(name), `${kind.key}: ${name}`);
  }
  // A validated target has no portforward: the name stands beside it, as the item has it.
  const every = new Set([...items, ...KINDS.flatMap((kind) => FULL[kind.key]).map((entry) => ({ target: entry }))].flatMap((item) => Object.keys(item.target)));
  for (const name of EVERY_KIND) assert.ok(every.has(name), name);
});

test('a target with only what it needs shows its needed fields: every default is left out', () => {
  const expected = {
    ssh: [[]],
    kubernetes: [[]],
    local: [[]],
    http: [['tls=https']],
    command: [[]],
    elasticsearch: [['tls=https']],
    rabbitmq: [['tls=http']],
    redis: [[]],
    postgres: [['passwordEnv=PG_PASS']],
    mysql: [['passwordEnv=MY_PASS']],
    sqlite: [[]],
    oracle: [['passwordEnv=ORA_PASS']],
    mongodb: [['uriEnv=MONGO_URI']],
    kafka: [[]],
    cassandra: [['passwordEnv=CASS_PASS']],
    mcp: [[], ['tls=https']],
    mssql: [['passwordEnv=MS_PASS']],
  };
  const given = {
    description: '', maxOutputKiB: 256, fileRoots: [], block: [],
  };
  const defaults = {
    kubernetes: { manifestRoots: [] },
    redis: { port: 6379, tls: false, db: 0 },
    postgres: { port: 5432, readOnly: true, tls: 'prefer' },
    mysql: {
      port: 3306, readOnly: true, tls: 'prefer', client: 'mysql',
    },
    sqlite: { readOnly: true },
    oracle: { port: 1521, readOnly: true },
    cassandra: { port: 9042, readOnly: true },
    mssql: { port: 1433, readOnly: true },
    mongodb: { writes: false, joins: false },
    kafka: { writes: false },
    command: { args: [], env: {} },
  };
  for (const kind of KINDS) {
    assert.deepEqual(targetsOf({ [kind.key]: MINIMAL[kind.key] }).map(rows), expected[kind.key], kind.key);
    const spelled = MINIMAL[kind.key].map((entry) => ({ ...entry, ...given, ...defaults[kind.key] }));
    assert.deepEqual(targetsOf({ [kind.key]: spelled }).map(rows), expected[kind.key], `${kind.key} with its defaults spelled out`);
  }
  const mcp = targetsOf({
    mcp: [{
      ...MINIMAL.mcp[1], timeoutSeconds: 60, login: 'none', arguments: {},
    }],
  });
  assert.deepEqual(mcp.map(rows), [expected.mcp[1]]);
  const reviewed = targetsOf({
    reviewers: { rev1: { baseUrl: 'https://web1.example.com/v1', model: 'model1' } },
    ssh: [{
      ...MINIMAL.ssh[0], allow: ['uptime'], review: { reviewer: 'rev1', policy: 'only reads', accept: ['sure'] },
    }],
  });
  assert.deepEqual(rows(reviewed[0]), []);
  // An entry with uriEnv has the same defaults, and what its string gives is no field: only the variable shows. A tls
  // that the entry names beside uriEnv shows, also with its default value, since it asks for less than the string may ask for.
  const written = { redis: 'tls=false', postgres: 'tls=prefer', mysql: 'tls=prefer' };
  for (const kind of ['redis', 'postgres', 'mysql']) {
    const entry = { name: 'one', uriEnv: 'SHOP_URI' };
    const spelled = {
      ...entry, name: 'two', ...given, ...defaults[kind],
    };
    delete spelled.port;
    assert.deepEqual(targetsOf({ [kind]: [entry, spelled] }).map(rows), [['uriEnv=SHOP_URI'], [written[kind], 'uriEnv=SHOP_URI']], kind);
  }
  const named = targetsOf({ redis: [{ name: 'one', uriEnv: 'SHOP_URI', tls: true }], postgres: [{ name: 'two', uriEnv: 'SHOP_URI', tls: 'verify' }] });
  assert.deepEqual(named.map(rows), [['tls=true', 'uriEnv=SHOP_URI'], ['tls=verify', 'uriEnv=SHOP_URI']]);
  // cassandra: a plain connection, or verify with a caFile, is the default.
  const cass = targetsOf({ cassandra: [{ ...MINIMAL.cassandra[0], caFile: '/etc/ssl/events-ca.pem' }] });
  assert.deepEqual(rows(cass[0]), ['passwordEnv=CASS_PASS']);
  const unchecked = targetsOf({ cassandra: [{ ...MINIMAL.cassandra[0], tls: 'require' }] });
  assert.deepEqual(rows(unchecked[0]), ['passwordEnv=CASS_PASS', 'tls=require']);
  // oracle: the same two defaults.
  const ora = targetsOf({ oracle: [{ ...MINIMAL.oracle[0], caFile: '/etc/ssl/erp-ca.pem' }] });
  assert.deepEqual(rows(ora[0]), ['passwordEnv=ORA_PASS']);
  // A tls of verify is the default only with a caFile.
  const verify = targetsOf({ postgres: [{ ...MINIMAL.postgres[0], tls: 'verify' }] });
  assert.deepEqual(rows(verify[0]).slice(-1), ['tls=verify']);
});

test('a field of a later version is not shown; a value of another type in a field of the list shows as set', () => {
  const [ssh] = targetsOf({ ssh: MINIMAL.ssh });
  const later = {
    ...ssh,
    target: {
      ...ssh.target, laterField: `${MARK}-30`, host: { nested: `${MARK}-31` }, jumps: 3, description: 7, maxOutputKiB: [`${MARK}-32`],
    },
  };
  assert.deepEqual(rows(later), ['description=7', 'maxOutputKiB=set']);
  const [mcp] = targetsOf({ mcp: [MINIMAL.mcp[0]] });
  const odd = {
    ...mcp, target: { ...mcp.target, command: 'one word', env: { A: 5 } },
  };
  assert.deepEqual(rows(odd), ['env.A=set']);
  const [http] = targetsOf({ http: MINIMAL.http });
  const badAuth = { ...http, target: { ...http.target, baseUrl: `not a url ${MARK}-33`, auth: 'bearer' } };
  assert.deepEqual(rows(badAuth), ['tls=set', 'auth=set']);
  // A URL of another scheme, or no text: no scheme of it is shown.
  for (const baseUrl of [`ftp://web1.example.com/${MARK}-34`, 5]) {
    assert.deepEqual(rows({ ...http, target: { ...http.target, baseUrl } }), ['tls=set'], String(baseUrl));
  }
  // A kind that this version does not know shows the fields of every kind only.
  const unknown = {
    kind: 'later', name: 'x1', target: { name: 'x1', where: `${MARK}-35`, description: 'later box', allow: [] }, raw: null, tunnel: false,
  };
  assert.deepEqual(rows(unknown), ['description=later box']);
});

test('an entry of a file that is not valid shows each field of the list that it has as set, and no other', () => {
  const item = {
    kind: 'ssh', name: 'web1', target: null, raw: { name: 'web1', host: `${MARK}-40`, allow: ['uptime'], odd: 1 }, tunnel: false,
  };
  assert.deepEqual(rows(item), []);
  assert.deepEqual(rows({ ...item, raw: { description: `${MARK}-41`, host: 'x', maxOutputKiB: 5 } }), ['description=set', 'maxOutputKiB=set']);
  assert.deepEqual(rows({ ...item, raw: { portforward: { to: `${MARK}-51` }, tunnel: {} } }), ['portforward=set']);
  const pg = {
    kind: 'postgres', name: 'pg', target: null, raw: { host: `${MARK}-42`, passwordEnv: `${MARK}-43`, readOnly: 1 }, tunnel: false,
  };
  assert.deepEqual(rows(pg), ['passwordEnv=set', 'readOnly=set']);
  // A string written in place of the name of its variable shows as set too.
  assert.deepEqual(rows({ ...pg, raw: { uriEnv: `postgres://${MARK}-49`, userEnv: `${MARK}-50`, port: 5432 } }), ['uriEnv=set', 'userEnv=set']);
  assert.deepEqual(rows({ ...pg, kind: 'later' }), []);
  // The URL of an entry of a URL kind shows as the row of its TLS mode, as set: no name of a URL field.
  const api = {
    kind: 'http', name: 'api', target: null, raw: { baseUrl: `https://${MARK}-45`, description: 'api' }, tunnel: false,
  };
  assert.deepEqual(rows(api), ['tls=set', 'description=set']);
  assert.deepEqual(rows({ ...api, kind: 'mcp', raw: { url: `http://${MARK}-46` } }), ['tls=set']);
  // elasticsearch and rabbitmq write their URL as url in the file, the validated target holds it as baseUrl: an entry
  // that is not valid shows it as tls set too, of https or http.
  for (const kind of ['elasticsearch', 'rabbitmq']) {
    for (const url of [`https://192.0.2.20:9200/${MARK}-47`, `http://192.0.2.21:15672/${MARK}-48`]) {
      assert.deepEqual(rows({ ...api, kind, raw: { url, description: 'search' } }), ['tls=set', 'description=set'], `${kind} ${url}`);
    }
  }
  assert.equal(rulesOf(item), null);
});

test('the rules of a target, whole: allow any, word rules, mcp rules with arguments, and block', () => {
  const items = targetsOf(FULL);
  assert.deepEqual(rulesOf(byName(items, 'ssh', 'web1')), { allow: ['uptime', 'df -h'], block: ['rm *'] });
  assert.deepEqual(rulesOf(byName(items, 'mcp', 'jira')), {
    allow: ['jira_get_issue', 'jira_add_comment {"issue_key":"regex(SHOP-[0-9]+)"}'], block: ['jira_delete'],
  });
  const any = targetsOf({ ssh: [{ ...MINIMAL.ssh[0], allow: 'any' }] });
  assert.deepEqual(rulesOf(any[0]), { allow: ['any'], block: [] });
});

// The page shows no warning of ksproxy check: one can name the host of the target, as plain http does.
test('the fields give no warnings of ksproxy check', () => {
  assert.deepEqual(Object.keys(fields).sort(), ['EVERY_KIND', 'HIDDEN', 'SET', 'SHOWN', 'fieldsOf', 'jsonOf', 'rulesOf']);
  assert.equal(SET, 'set');
});

// ------------------------------------------------------------------------------------------------ the JSON view

const { HIDDEN, jsonOf } = fields;

// The items of FULL with the entry as it is written in the file, as the web page gets them (written by kind and name).
const written = (kind, name) => FULL[kind].find((entry) => entry.name === name);
const withWritten = (item) => [item, written(item.kind, item.name)];

// Every value of a tree, with the key it stands under.
function leaves(tree, key = null) {
  if (Array.isArray(tree)) return tree.map((one) => [key, one]);
  if (tree !== null && typeof tree === 'object') return Object.entries(tree).flatMap(([name, value]) => leaves(value, name));
  return [[key, tree]];
}

// The marks of what is never shown, in every field that is hidden, also those that this version does not know.
const MARKED = {
  host: `${MARK}-60`, port: `${MARK}-61`, user: `${MARK}-62`, database: `${MARK}-63`, url: `${MARK}-64`, baseUrl: `${MARK}-65`, tunnel: { host: `${MARK}-66`, jumps: [`${MARK}-67`] },
  jumps: [`${MARK}-68`], options: [`${MARK}-69`], headers: { Authorization: `${MARK}-70` }, init: [`${MARK}-71`], identityFile: `${MARK}-72`, folder: `${MARK}-73`, program: `${MARK}-74`,
  kubeconfig: `${MARK}-75`, file: `${MARK}-76`, nested: { deeper: { deepest: { more: { host: `${MARK}-77` } } } }, list: [`${MARK}-78`, { host: `${MARK}-79` }],
  futureField: { host: `${MARK}-80`, port: 5432, ports: [1, 2] },
};

test('jsonOf: the entry as written, name first, each key shown only by the allowlist, every other value exactly [hidden]', () => {
  assert.equal(HIDDEN, '[hidden]');
  for (const item of targetsOf(FULL)) {
    const entry = { ...written(item.kind, item.name), ...MARKED };
    const tree = jsonOf(item, entry);
    const where = `${item.kind} ${item.name}`;
    assert.deepEqual(Object.keys(tree), ['name', ...Object.keys(entry).filter((key) => key !== 'name')], where);
    const text = JSON.stringify(tree);
    for (const value of [MARK, ...CONNECTION]) assert.ok(!text.includes(value), `${where}: ${value}`);
    for (const key of Object.keys(MARKED)) {
      const shown = Object.hasOwn(written(item.kind, item.name), key);
      // A key of the entry that the lists do not name is hidden whole, also when the entry has it as a field of its own.
      if (!shown) assert.ok(JSON.stringify(tree[key]).replace(/"[^"]*":/g, '').replace(/"\[hidden\]"|[{}[\],]/g, '') === '', `${where}: ${key} ${JSON.stringify(tree[key])}`);
    }
    // The shape of a hidden object: its keys stay, a list is one [hidden].
    assert.deepEqual(tree.tunnel === undefined || tree.tunnel, tree.tunnel === undefined || { host: HIDDEN, jumps: HIDDEN });
    assert.deepEqual(tree.futureField, { host: HIDDEN, port: HIDDEN, ports: HIDDEN });
    assert.deepEqual(tree.nested, { deeper: { deepest: { more: HIDDEN } } });
    assert.equal(tree.list, HIDDEN);
    assert.equal(tree.name, item.name);
  }
});

test('jsonOf: the fields that the table shows show as written; the credential variables only as names; rules whole', () => {
  const tree = (kind, name) => jsonOf(...withWritten(targetsOf(FULL).find((item) => item.kind === kind && item.name === name)));
  assert.deepEqual(tree('ssh', 'web1'), {
    name: 'web1', host: HIDDEN, identityFile: HIDDEN, options: HIDDEN, jumps: HIDDEN, init: HIDDEN, description: 'web box', allow: ['uptime', 'df -h'], block: ['rm *'], review: { reviewer: HIDDEN, policy: HIDDEN, accept: HIDDEN }, maxOutputKiB: 2048, fileRoots: HIDDEN,
  });
  const http = tree('http', 'api');
  assert.deepEqual(http.auth, { headerName: HIDDEN, headerEnv: 'API_KEY' });
  assert.equal(http.baseUrl, HIDDEN);
  assert.deepEqual(http.allow, ['GET /status']);
  // The env of a command shows a plain text as the table does, and the variable of a fromEnv; the env of mcp never a plain value.
  assert.deepEqual(tree('command', 'report').env, { CHILD_TOKEN: { fromEnv: 'REPORT_TOKEN' } });
  const [command] = targetsOf({ command: [MINIMAL.command[0]] });
  assert.deepEqual(jsonOf(command, { name: 'report', env: { LANG: 'C', N: 5, F: { fromEnv: 'F_VAR' } } }).env, { LANG: 'C', N: 5, F: { fromEnv: 'F_VAR' } });
  // The two forms of the credential of elasticsearch and rabbitmq are written at the top: the variable names show.
  assert.deepEqual([tree('elasticsearch', 'es1').apiKeyEnv, tree('elasticsearch', 'es2').userEnv, tree('elasticsearch', 'es2').passwordEnv, tree('rabbitmq', 'mq1').userEnv, tree('rabbitmq', 'mq1').passwordEnv], ['ES_KEY', 'ES_USER', 'ES_PASS', 'MQ_USER', 'MQ_PASS']);
  assert.equal(tree('elasticsearch', 'es1').url, HIDDEN);
  const redis = tree('redis', 'cache');
  assert.deepEqual([redis.host, redis.port, redis.tls, redis.db, redis.userEnv, redis.passwordEnv], [HIDDEN, HIDDEN, true, HIDDEN, 'R_USER', 'R_PASS']);
  assert.deepEqual(tree('postgres', 'pg4').portforward, 'shop-way');
  assert.deepEqual(Object.entries(tree('postgres', 'pg')).filter(([key, value]) => value !== HIDDEN && key !== 'review'), [['name', 'pg'], ['passwordEnv', 'PG_PASS'], ['readOnly', false], ['tls', 'verify'], ['description', 'shop db'], ['allow', ['select *']], ['block', ['select * from secrets']]]);
  assert.deepEqual(tree('mongodb', 'mongo').writes, true);
  // mcp: the variable of a fromEnv, never a plain value; rules as the agent sees them (a rule with arguments is one line).
  const jira = tree('mcp', 'jira');
  assert.deepEqual(jira.env, { JIRA_URL: HIDDEN, JIRA_TOKEN: { fromEnv: 'JIRA_TOKEN' } });
  assert.deepEqual([jira.timeoutSeconds, jira.command, jira.arguments], [30, HIDDEN, { x: HIDDEN }]);
  assert.equal(jira.allow.length, 2);
  assert.equal(jira.allow[0], 'jira_get_issue');
  assert.ok(jira.allow[1].includes('jira_add_comment'));
  assert.deepEqual([tree('mcp', 'remote').tokenEnv, tree('mcp', 'remote').userEnv, tree('mcp', 'remote').url], ['MCP_TOKEN', 'MCP_USER', HIDDEN]);
  assert.equal(tree('mcp', 'remote').pingTimeoutSeconds, 25);
});

test('jsonOf: allow any stays any; a value of the wrong type is hidden; a later field is hidden; a list is one value', () => {
  const [ssh] = targetsOf({ ssh: [{ ...MINIMAL.ssh[0], allow: 'any' }] });
  assert.deepEqual(jsonOf(ssh, { name: 'web1', host: `${MARK}-90`, allow: 'any', laterField: `${MARK}-91` }), {
    name: 'web1', host: HIDDEN, allow: 'any', laterField: HIDDEN,
  });
  // Wrong types: where the table would show set, the JSON shows [hidden]; the key stays.
  const [mcp] = targetsOf({ mcp: [MINIMAL.mcp[0]] });
  const odd = jsonOf(mcp, {
    name: 'jira', description: { x: `${MARK}-92` }, maxOutputKiB: [`${MARK}-93`], timeoutSeconds: null, env: 'text', tokenEnv: { y: `${MARK}-94` }, command: ['a'],
  });
  assert.deepEqual(odd, {
    name: 'jira', description: HIDDEN, maxOutputKiB: HIDDEN, timeoutSeconds: HIDDEN, env: HIDDEN, tokenEnv: HIDDEN, command: HIDDEN,
  });
  const nonText = jsonOf(mcp, { name: 'jira', env: { A: 5, B: { fromEnv: ['x'] }, C: { fromEnv: 'NAME', plain: `${MARK}-95` } } });
  assert.deepEqual(nonText.env, { A: HIDDEN, B: HIDDEN, C: { fromEnv: 'NAME', plain: HIDDEN } });
  // A name that is no text, and a deep or wide hidden object are bounded.
  assert.equal(jsonOf(ssh, { name: 5 }).name, HIDDEN);
  let deep = `${MARK}-96`;
  for (let i = 0; i < 20; i += 1) deep = { a: deep };
  const cut = JSON.stringify(jsonOf(ssh, { name: 'web1', deep }));
  assert.ok(!cut.includes(MARK));
  assert.ok(cut.length < 200);
  const wide = jsonOf(ssh, { name: 'web1', ...Object.fromEntries(Array.from({ length: 5000 }, (_, i) => [`k${i}`, i])) });
  assert.equal(Object.keys(wide).length, 500);
  const inner = jsonOf(ssh, { name: 'web1', obj: Object.fromEntries(Array.from({ length: 5000 }, (_, i) => [`k${i}`, { a: 1 }])) });
  assert.ok(JSON.stringify(inner).length < 20000);
  // A key such as __proto__ is a key of the tree, not its prototype.
  const proto = jsonOf(ssh, JSON.parse('{"name":"web1","__proto__":{"host":"x"}}'));
  assert.deepEqual(Object.keys(proto), ['name', '__proto__']);
  assert.equal(Object.getPrototypeOf(proto), Object.prototype);
});

test('jsonOf: an entry of a file that is not valid shows its name and every other value as [hidden], rules included', () => {
  const item = {
    kind: 'postgres', name: 'pg', target: null, raw: { host: `${MARK}-97`, name: 'pg', passwordEnv: `${MARK}-98`, description: `${MARK}-99`, allow: [`${MARK}-100`], tunnel: { host: `${MARK}-101` } }, tunnel: false,
  };
  assert.deepEqual(jsonOf(item), {
    name: 'pg', host: HIDDEN, passwordEnv: HIDDEN, description: HIDDEN, allow: HIDDEN, tunnel: { host: HIDDEN },
  });
  assert.equal(jsonOf({ ...item, raw: { host: 'x' } }).name, undefined);
});

test('jsonOf: where the entry as written is not there, the keys of the validated target follow the same allowlist; none at all gives null', () => {
  const [pg] = targetsOf({ postgres: [{ ...MINIMAL.postgres[0], description: 'shop', allow: ['select *'] }] });
  const tree = jsonOf(pg);
  assert.equal(tree.name, 'pg');
  assert.equal(tree.passwordEnv, 'PG_PASS');
  assert.equal(tree.host, HIDDEN);
  assert.deepEqual(tree.allow, ['select *']);
  assert.ok(!JSON.stringify(tree).includes('192.0.2'));
  const any = targetsOf({ ssh: [{ ...MINIMAL.ssh[0], allow: 'any' }] })[0];
  assert.equal(jsonOf(any).allow, 'any');
  assert.equal(jsonOf({ kind: 'ssh', name: 'x', target: null, raw: null }), null);
  // A kind that this version does not know: the fields of every kind only.
  const unknown = {
    kind: 'later', name: 'x1', target: { name: 'x1', where: `${MARK}-102`, description: 'later box', allow: [], block: [] }, raw: null, tunnel: false,
  };
  assert.deepEqual(jsonOf(unknown), {
    name: 'x1', where: HIDDEN, description: 'later box', allow: [], block: [],
  });
});
