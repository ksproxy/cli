import test from 'node:test';
import assert from 'node:assert/strict';
import * as fields from '../src/interactive/fields.js';
import { KINDS } from '../src/kinds/index.js';
import {
  CONNECTION, FULL, MARK, MINIMAL, targetsOf,
} from './interactive-fixtures.js';

const {
  EVERY_KIND, SET, SHOWN, fieldsOf, rulesOf,
} = fields;

const rows = (item) => fieldsOf(item).map(({ name, value }) => `${name}=${value}`);
const byName = (items, kind, name) => items.find((item) => item.kind === kind && item.name === name);

// What each target of FULL shows: only the fields of the list, with their value, and no default. No host, port, user,
// database, address, folder, file, program or tunnel: the screens show no connection.
const FULL_ROWS = {
  'ssh web1': ['description=web box', 'maxOutputKiB=2048'],
  'kubernetes kube1': ['description=lab cluster'],
  'local infra': ['description=infra folder'],
  // Of auth, only the names of the variables: the name of the header is no credential variable. Of the URL, only its
  // scheme, as the TLS mode: never its host, port or path.
  'http api': ['tls=https', 'auth.headerEnv=API_KEY', 'description=status api'],
  'command report': ['env.CHILD_TOKEN=REPORT_TOKEN', 'description=reports'],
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
  'mongodb mongo': ['uriEnv=MONGO_URI', 'writes=true', 'description=docs'],
  'kafka events': ['writes=true', 'description=events'],
  // A plain value of env is not shown, the variable of a fromEnv is.
  'mcp jira': ['description=tickets', 'timeoutSeconds=30', 'env.JIRA_URL=set', 'env.JIRA_TOKEN=JIRA_TOKEN'],
  'mcp remote': ['tls=https', 'tokenEnv=MCP_TOKEN', 'userEnv=MCP_USER'],
  'mcp oauth1': ['tls=http'],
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
    command: ['env'],
    elasticsearch: ['baseUrl', 'url', 'auth'],
    rabbitmq: ['baseUrl', 'url', 'auth'],
    redis: ['tls', 'uriEnv', 'userEnv', 'passwordEnv'],
    postgres: sql,
    mysql: sql,
    sqlite: ['readOnly'],
    mongodb: ['uriEnv', 'writes'],
    kafka: ['writes'],
    mcp: ['url', 'env', 'tokenEnv', 'userEnv', 'timeoutSeconds'],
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
    mongodb: [['uriEnv=MONGO_URI']],
    kafka: [[]],
    mcp: [[], ['tls=https']],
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

// The screen of one target shows no warning of ksproxy check: one can name the host of the target, as plain http does.
test('the fields give no warnings of ksproxy check', () => {
  assert.deepEqual(Object.keys(fields).sort(), ['EVERY_KIND', 'SET', 'SHOWN', 'fieldsOf', 'rulesOf']);
  assert.equal(SET, 'set');
});
