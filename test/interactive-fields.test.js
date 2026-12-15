import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { main } from '../src/cli.js';
import {
  EVERY_KIND, SET, SHOWN, fieldsOf, leadsTo, rulesOf, warningLines, warningsOf,
} from '../src/interactive/fields.js';
import { KINDS, cliName } from '../src/kinds/index.js';
import {
  FULL, MARK, MINIMAL, targetsOf,
} from './interactive-fixtures.js';
import { fakeProcess } from './start-helpers.js';
import { tempDir } from './temp.js';

const rows = (item) => fieldsOf(item).map(({ name, value }) => `${name}=${value}`);
const byName = (items, kind, name) => items.find((item) => item.kind === kind && item.name === name);

// What each target of FULL shows: the fields of the list with their value, any other field as set, and no default.
const FULL_ROWS = {
  'ssh web1': [
    'name=web1', 'host=web1.example.com', 'identityFile=set', 'options=set', 'jumps=2', 'init=set', 'description=web box',
    'review.reviewer=rev1', 'review.policy=set', 'review.accept=set', 'maxOutputKiB=2048', 'fileRoots=/srv/data, /srv/more',
  ],
  'kubernetes kube1': [
    'name=kube1', 'kubeconfig=set', 'proxyPort=18001', 'tunnel.host=bastion1', 'tunnel.localPort=set',
    'tunnel.remote=192.0.2.10:6443', 'tunnel.identityFile=set', 'tunnel.options=set', 'manifestRoots=/srv/manifests',
    'description=lab cluster', 'review.reviewer=rev1', 'review.policy=set', 'review.accept=set',
  ],
  'local infra': [
    'name=infra', 'cwd=/srv/infra', 'description=infra folder', 'review.reviewer=rev1', 'review.policy=set', 'review.programs=set',
    'protect=secret.txt', 'paths=docs/**, notes', 'programs=cat',
  ],
  // The tunnel of readProjects: its first server and the number of jumps with their value, any other field as set.
  'http api': [
    'name=api', 'baseUrl=https://web1.example.com:8443', 'auth.headerName=set', 'auth.headerEnv=API_KEY', 'description=status api',
    'review.reviewer=rev1', 'review.policy=set', 'review.accept=set', 'tunnel.host=bastion1', 'tunnel.jumps=1',
    'tunnel.identityFile=set', 'tunnel.options=set',
  ],
  'command report': [
    'name=report', 'program=/usr/local/bin/report', 'args=set', 'env.CHILD_TOKEN=REPORT_TOKEN', 'description=reports',
    'review.reviewer=rev1', 'review.policy=set', 'review.accept=set',
  ],
  'elasticsearch es1': [
    'name=es1', 'baseUrl=https://192.0.2.20:9200', 'auth.apiKeyEnv=ES_KEY', 'description=search', 'review.reviewer=rev1',
    'review.policy=set', 'review.accept=set',
  ],
  'elasticsearch es2': ['name=es2', 'baseUrl=https://192.0.2.27:9200', 'auth.basicUserEnv=ES_USER', 'auth.basicPasswordEnv=ES_PASS'],
  'rabbitmq mq1': [
    'name=mq1', 'baseUrl=http://192.0.2.21:15672', 'auth.basicUserEnv=MQ_USER', 'auth.basicPasswordEnv=MQ_PASS', 'description=queues',
    'review.reviewer=rev1', 'review.policy=set', 'review.accept=set',
  ],
  'redis cache': [
    'name=cache', 'host=192.0.2.22', 'port=6380', 'tls=true', 'db=2', 'userEnv=R_USER', 'passwordEnv=R_PASS', 'description=cache',
    'review.reviewer=rev1', 'review.policy=set', 'review.accept=set',
  ],
  // tls verify is the default of a target with a caFile.
  'postgres pg': [
    'name=pg', 'host=192.0.2.23', 'port=5433', 'database=shop', 'user=reader', 'passwordEnv=PG_PASS', 'readOnly=false',
    'caFile=/etc/ssl/shop-ca.pem', 'description=shop db', 'review.reviewer=rev1', 'review.policy=set', 'review.accept=set',
  ],
  'mysql my': [
    'name=my', 'host=192.0.2.24', 'port=3307', 'database=billing', 'user=reader', 'passwordEnv=MY_PASS', 'readOnly=false',
    'tls=require', 'client=mariadb', 'description=billing db', 'review.reviewer=rev1', 'review.policy=set', 'review.accept=set',
  ],
  'sqlite lite': [
    'name=lite', 'file=/srv/data/app.db', 'readOnly=false', 'description=app db', 'review.reviewer=rev1', 'review.policy=set',
    'review.accept=set',
  ],
  'mongodb mongo': [
    'name=mongo', 'uriEnv=MONGO_URI', 'database=shop', 'writes=true', 'joins=true', 'description=docs', 'review.reviewer=rev1',
    'review.policy=set', 'review.accept=set',
  ],
  'kafka events': [
    'name=events', 'bootstrap=192.0.2.25:9092', 'clientConfig=set', 'binDir=set', 'writes=true', 'description=events',
    'review.reviewer=rev1', 'review.policy=set', 'review.accept=set',
  ],
  'mcp jira': [
    'name=jira', 'description=tickets', 'arguments=set', 'timeoutSeconds=set', 'command=/usr/local/bin/jira-mcp', 'env.JIRA_URL=set',
    'env.JIRA_TOKEN=JIRA_TOKEN',
  ],
  'mcp remote': ['name=remote', 'url=https://web1.example.com:9443', 'login=set', 'tokenEnv=MCP_TOKEN', 'userEnv=MCP_USER'],
  'mcp oauth1': ['name=oauth1', 'url=http://192.0.2.26:80', 'login=set', 'scopes=set', 'callbackPort=set'],
};

test('the fields of a target of each kind: the listed ones with their value, any other as set, never a marked value', () => {
  const items = targetsOf(FULL);
  assert.deepEqual(items.map((item) => `${item.kind} ${item.name}`), Object.keys(FULL_ROWS));
  for (const item of items) {
    const shown = rows(item);
    assert.deepEqual(shown, FULL_ROWS[`${item.kind} ${item.name}`], `${item.kind} ${item.name}`);
    assert.ok(!shown.join('\n').includes(MARK), `${item.kind} ${item.name}`);
    assert.ok(!leadsTo(item).includes(MARK), `${item.kind} ${item.name}`);
    assert.ok(!warningsOf(item).join('\n').includes(MARK), `${item.kind} ${item.name}`);
  }
});

test('every field name of the list is a key of the targets of its kind', () => {
  const items = targetsOf(FULL);
  assert.deepEqual(Object.keys(SHOWN), KINDS.map((kind) => kind.key));
  for (const kind of KINDS) {
    const keys = new Set(items.filter((item) => item.kind === kind.key).flatMap((item) => Object.keys(item.target)));
    for (const name of SHOWN[kind.key]) assert.ok(keys.has(name), `${kind.key}: ${name}`);
  }
  const every = new Set(items.flatMap((item) => [...Object.keys(item.target), ...(item.tunnel === null ? [] : ['tunnel'])]));
  for (const name of EVERY_KIND) assert.ok(every.has(name), name);
  // postgres has no client: only mysql takes one.
  assert.ok(!SHOWN.postgres.includes('client'));
  assert.ok(SHOWN.mysql.includes('client'));
});

test('a target with only what it needs shows its needed fields: every default is left out', () => {
  const expected = {
    ssh: [['name=web1', 'host=web1.example.com']],
    kubernetes: [['name=kube1', 'kubeconfig=set', 'proxyPort=18001']],
    local: [['name=infra', 'cwd=/srv/infra']],
    http: [['name=api', 'baseUrl=https://web1.example.com:443']],
    command: [['name=report', 'program=/usr/local/bin/report']],
    elasticsearch: [['name=es1', 'baseUrl=https://192.0.2.20:9200']],
    rabbitmq: [['name=mq1', 'baseUrl=http://192.0.2.21:15672']],
    redis: [['name=cache', 'host=192.0.2.22']],
    postgres: [['name=pg', 'host=192.0.2.23', 'database=shop', 'user=reader', 'passwordEnv=PG_PASS']],
    mysql: [['name=my', 'host=192.0.2.24', 'database=billing', 'user=reader', 'passwordEnv=MY_PASS']],
    sqlite: [['name=lite', 'file=/srv/data/app.db']],
    mongodb: [['name=mongo', 'uriEnv=MONGO_URI', 'database=shop']],
    kafka: [['name=events', 'bootstrap=192.0.2.25:9092']],
    mcp: [['name=jira', 'command=/usr/local/bin/jira-mcp'], ['name=remote', 'url=https://web1.example.com:443']],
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
  assert.deepEqual(rows(reviewed[0]), ['name=web1', 'host=web1.example.com', 'review.reviewer=rev1', 'review.policy=set']);
  // A tls of verify is the default only with a caFile.
  const verify = targetsOf({ postgres: [{ ...MINIMAL.postgres[0], tls: 'verify' }] });
  assert.deepEqual(rows(verify[0]).slice(-1), ['tls=verify']);
});

test('a field of a later version, a value of another type and a kind that this version does not know show as set', () => {
  const [ssh] = targetsOf({ ssh: MINIMAL.ssh });
  const later = {
    ...ssh,
    target: {
      ...ssh.target, laterField: `${MARK}-30`, host: { nested: `${MARK}-31` }, jumps: 3, description: 7, fileRoots: [`${MARK}-32`, { x: 1 }],
    },
  };
  assert.deepEqual(rows(later), ['name=web1', 'host=set', 'description=7', 'laterField=set', 'jumps=set', 'fileRoots=set']);
  const [mcp] = targetsOf({ mcp: [MINIMAL.mcp[0]] });
  const odd = {
    ...mcp, target: { ...mcp.target, command: 'one word', env: { A: 5 } },
  };
  assert.deepEqual(rows(odd), ['name=jira', 'command=set', 'env.A=set']);
  const [http] = targetsOf({ http: MINIMAL.http });
  const badUrl = { ...http, target: { ...http.target, baseUrl: `not a url ${MARK}-33`, auth: 'bearer' } };
  assert.deepEqual(rows(badUrl), ['name=api', 'baseUrl=set', 'auth=set']);
  assert.equal(leadsTo(badUrl), '');
  const ftp = { ...http, target: { ...http.target, baseUrl: `ftp://web1.example.com/${MARK}-34` } };
  assert.deepEqual(rows(ftp), ['name=api', 'baseUrl=ftp://web1.example.com']);
  const unknown = {
    kind: 'later', name: 'x1', target: { name: 'x1', where: `${MARK}-35`, allow: [] }, raw: null, tunnel: null,
  };
  assert.deepEqual(rows(unknown), ['name=x1', 'where=set']);
  assert.equal(leadsTo(unknown), '');
  assert.deepEqual(warningsOf(unknown), []);
});

test('an entry of a file that is not valid shows each of its fields as set, its name alone with its value', () => {
  const item = {
    kind: 'ssh', name: 'web1', target: null, raw: { name: 'web1', host: `${MARK}-40`, allow: ['uptime'], odd: 1 }, tunnel: null,
  };
  assert.deepEqual(rows(item), ['name=web1', 'host=set', 'allow=set', 'odd=set']);
  assert.deepEqual(rows({ ...item, name: null, raw: { name: 5, host: 'x' } }), ['name=set', 'host=set']);
  assert.deepEqual(rows({ ...item, raw: { host: 'x' } }), ['host=set']);
  assert.equal(rulesOf(item), null);
  assert.equal(leadsTo(item), '');
  assert.deepEqual(warningsOf(item), []);
});

test('where each target leads: host, folder, program or address, never a path or a word of a command', () => {
  const items = targetsOf(FULL);
  const leads = Object.fromEntries(items.map((item) => [`${item.kind} ${item.name}`, leadsTo(item)]));
  assert.deepEqual(leads, {
    'ssh web1': 'web1.example.com',
    'kubernetes kube1': '192.0.2.10:6443 through bastion1',
    'local infra': '/srv/infra',
    'http api': 'https://web1.example.com:8443 through bastion1',
    'command report': '/usr/local/bin/report',
    'elasticsearch es1': 'https://192.0.2.20:9200',
    'elasticsearch es2': 'https://192.0.2.27:9200',
    'rabbitmq mq1': 'http://192.0.2.21:15672',
    'redis cache': '192.0.2.22:6380',
    'postgres pg': '192.0.2.23:5433',
    'mysql my': '192.0.2.24:3307',
    'sqlite lite': '/srv/data/app.db',
    'mongodb mongo': 'database shop',
    'kafka events': '192.0.2.25:9092',
    'mcp jira': '/usr/local/bin/jira-mcp',
    'mcp remote': 'https://web1.example.com:9443',
    'mcp oauth1': 'http://192.0.2.26:80',
  });
  assert.equal(leadsTo(targetsOf({ kubernetes: MINIMAL.kubernetes })[0]), 'port 18001');
  assert.equal(leadsTo(targetsOf({ redis: [{ ...MINIMAL.redis[0], host: '2001:db8::5' }] })[0]), '[2001:db8::5]:6379');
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

// The WARNING lines that ksproxy check prints for a target, from its own run.
async function checkWarnings(raw, flag, name, words) {
  const dir = tempDir('ks-fields-');
  const env = { KSPROXY_CONFIG_DIR: path.join(dir, 'cfg'), KSPROXY_STATE_DIR: path.join(dir, 'st') };
  fs.mkdirSync(env.KSPROXY_CONFIG_DIR);
  fs.writeFileSync(path.join(env.KSPROXY_CONFIG_DIR, 'inventory.json'), JSON.stringify(raw));
  const proc = fakeProcess();
  await main(['check', flag, name, ...words], env, { process: proc });
  return proc.stderr.text.split('\n').filter((line) => line.startsWith('WARNING: '));
}

test('the warnings of a target are the lines of ksproxy check', async () => {
  const raw = {
    ssh: [{ ...MINIMAL.ssh[0], allow: ['uptime', 'regex(ls (a+)+)'] }],
    rabbitmq: MINIMAL.rabbitmq.map((entry) => ({ ...entry, allow: ['GET /api/queues'] })),
    mcp: [{ ...MINIMAL.mcp[0], env: { API_TOKEN: `${MARK}-50` }, allow: ['search'] }],
  };
  const items = targetsOf(raw);
  const cases = [['ssh', 'web1', ['uptime']], ['rabbitmq', 'mq1', ['GET', '/api/queues']], ['mcp', 'jira', ['search']]];
  for (const [kind, name, words] of cases) {
    const item = byName(items, kind, name);
    const printed = await checkWarnings(raw, cliName(KINDS.find((k) => k.key === kind)), name, words);
    assert.ok(printed.length > 0, kind);
    assert.deepEqual(warningsOf(item), printed, kind);
    assert.ok(!printed.join('\n').includes(MARK));
  }
  // The warnings of one target object are worked out once.
  const item = byName(items, 'ssh', 'web1');
  assert.equal(warningsOf(item), warningsOf({ ...item }));
  assert.equal(SET, 'set');
  // A kind without ruleWarnings of its own has those of its allow rules, as in check: a copy of the kind without it.
  const { ruleWarnings, ...ssh } = KINDS.find((kind) => kind.key === 'ssh');
  assert.equal(typeof ruleWarnings, 'function');
  assert.deepEqual(warningLines(ssh, item.target), ['WARNING: ssh "web1": allow[1]: this pattern can be very slow on some inputs']);
  assert.deepEqual(warningLines(KINDS.find((kind) => kind.key === 'ssh'), item.target), warningsOf(item));
});
