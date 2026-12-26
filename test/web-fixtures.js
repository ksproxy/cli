import { tunnelRoute, validateInventory } from '../src/inventory/inventory.js';
import { KINDS } from '../src/kinds/index.js';
import { forwardOfTarget, forwardsOf } from '../src/ports/portforward.js';

// Made-up inventories for the tests of the web page and its readers. Every value that the page must never show
// holds SECRET-MARK, so that a test can say that no line holds it.

export const MARK = 'SECRET-MARK';
const M = (n) => `${MARK}-${n}`;
// A review of a target, its policy a mark.
const review = (n) => ({ reviewer: 'rev1', policy: M(n), accept: ['sure', 'likely'] });

// One target of each kind with every field of its key list set (two of elasticsearch, whose two kinds of auth exclude
// each other, three of mcp, and one of postgres with a portforward). A value that is never shown is a mark, the
// commands of the secrets too, or a made-up value of a connection of CONNECTION; the fields that are shown hold made-up
// values.
export const FULL = {
  reviewers: { rev1: { baseUrl: 'https://web1.example.com/v1', model: 'model1', keyEnv: 'REVIEW_KEY' } },
  secrets: { PG_PASS: { command: ['/usr/local/bin/getpw', '--name', M(60)] }, REVIEW_KEY: { command: ['getkey', M(61)] } },
  portforwards: {
    ssh: [{
      name: 'shop-way',
      to: '192.0.2.29:5433',
      host: 'bastion3',
      jumps: [`ssh ${M(62)}@bastion2`],
      identityFile: `/home/someone/${M(63)}`,
      localPort: 18082,
      description: M(64),
    }],
  },
  ssh: [{
    name: 'web1',
    host: 'web1.example.com',
    identityFile: `/home/someone/${M(1)}`,
    options: [`ProxyJump=${M(2)}`],
    jumps: [`ssh ${M(3)}@bastion1`, 'ssh bastion2'],
    init: [`sudo -u ${M(4)} bash`],
    description: 'web box',
    allow: ['uptime', 'df -h'],
    block: ['rm *'],
    review: { reviewer: 'rev1', policy: M(5), accept: ['sure', 'likely'] },
    maxOutputKiB: 2048,
    fileRoots: ['/srv/data', '/srv/more'],
  }],
  kubernetes: [{
    name: 'kube1',
    kubeconfig: `/home/someone/${M(6)}`,
    proxyPort: 18001,
    manifestRoots: ['/srv/manifests'],
    tunnel: {
      host: 'bastion1', localPort: 16443, remote: '192.0.2.10:6443', identityFile: `/home/someone/${M(7)}`, options: [`User=${M(8)}`],
    },
    description: 'lab cluster',
    allow: ['get pods'],
    block: ['delete pods'],
    review: review(41),
  }],
  local: [{
    name: 'infra',
    cwd: '/srv/infra',
    description: 'infra folder',
    allow: ['ls ...', 'cat ...'],
    block: ['cat secret.txt'],
    protect: ['secret.txt'],
    paths: ['docs/**', 'notes'],
    programs: ['cat'],
    review: { reviewer: 'rev1', policy: M(9), programs: ['ls'] },
  }],
  http: [{
    name: 'api',
    baseUrl: `https://web1.example.com:8443/${M(10)}`,
    description: 'status api',
    auth: { headerName: `X-${M(12)}`, headerEnv: 'API_KEY' },
    allow: ['GET /status'],
    block: ['GET /status/secret'],
    review: review(42),
    tunnel: {
      host: 'bastion1', jumps: [`ssh ${M(13)}@bastion2`], identityFile: `/home/someone/${M(43)}`, options: [`User=${M(44)}`],
    },
  }],
  command: [{
    name: 'report',
    program: '/usr/local/bin/report',
    description: 'reports',
    args: ['--x', M(14)],
    env: { CHILD_TOKEN: { fromEnv: 'REPORT_TOKEN' } },
    allow: ['usage *'],
    block: ['usage --all'],
    review: review(45),
    ping: 'status --quick',
    pingEvery: 60,
  }],
  elasticsearch: [{
    name: 'es1',
    url: `https://192.0.2.20:9200/${M(15)}`,
    description: 'search',
    apiKeyEnv: 'ES_KEY',
    allow: ['GET /_cat/indices'],
    block: ['GET /_cat/indices/secret'],
    review: review(46),
  }, {
    name: 'es2', url: 'https://192.0.2.27:9200', userEnv: 'ES_USER', passwordEnv: 'ES_PASS', allow: ['GET /_cat/indices'],
  }],
  rabbitmq: [{
    name: 'mq1',
    url: `http://192.0.2.21:15672/${M(16)}`,
    description: 'queues',
    userEnv: 'MQ_USER',
    passwordEnv: 'MQ_PASS',
    allow: ['GET /api/queues'],
    block: ['GET /api/queues/secret'],
    review: review(47),
  }],
  redis: [{
    name: 'cache',
    host: '192.0.2.22',
    port: 6380,
    tls: true,
    db: 2,
    userEnv: 'R_USER',
    passwordEnv: 'R_PASS',
    description: 'cache',
    allow: ['GET *'],
    block: ['GET secret*'],
    review: review(48),
  }, {
    name: 'cache2', uriEnv: 'R_URI', db: 4, userEnv: 'R_USER', passwordEnv: 'R_PASS', allow: ['GET *'],
  }],
  postgres: [{
    name: 'pg',
    host: '192.0.2.23',
    port: 5433,
    database: 'shop',
    user: 'reader',
    passwordEnv: 'PG_PASS',
    readOnly: false,
    tls: 'verify',
    caFile: '/etc/ssl/shop-ca.pem',
    description: 'shop db',
    allow: ['select *'],
    block: ['select * from secrets'],
    review: review(49),
  }, {
    name: 'pg2', uriEnv: 'PG_URI', caFile: '/etc/ssl/shop-ca.pem', allow: ['select *'],
  }, {
    name: 'pg3', host: '192.0.2.28', database: 'shop', userEnv: 'PG_USER', passwordEnv: 'PG_PASS', allow: ['select *'],
  }, {
    name: 'pg4', portforward: 'shop-way', database: 'shop', user: 'reader', passwordEnv: 'PG_PASS', allow: ['select *'],
  }],
  mysql: [{
    name: 'my',
    host: '192.0.2.24',
    port: 3307,
    database: 'billing',
    user: 'reader',
    passwordEnv: 'MY_PASS',
    readOnly: false,
    tls: 'require',
    client: 'mariadb',
    description: 'billing db',
    allow: ['select *'],
    block: ['select * from secrets'],
    review: review(50),
  }, {
    name: 'my2', uriEnv: 'MY_URI', database: 'billing', userEnv: 'MY_USER', passwordEnv: 'MY_PASS', tls: 'require', allow: ['select *'],
  }],
  sqlite: [{
    name: 'lite',
    file: '/srv/data/app.db',
    readOnly: false,
    description: 'app db',
    allow: ['select *'],
    block: ['select * from secrets'],
    review: review(51),
  }],
  oracle: [{
    name: 'ora', host: '192.0.2.26', port: 1522, service: 'ERPPDB1', userEnv: 'ORA_USER', passwordEnv: 'ORA_PASS', readOnly: false, description: 'erp database',
  }],
  mongodb: [{
    name: 'mongo',
    uriEnv: 'MONGO_URI',
    database: 'shop',
    writes: true,
    joins: true,
    description: 'docs',
    allow: ['find orders'],
    block: ['find secrets'],
    review: review(52),
  }],
  kafka: [{
    name: 'events',
    bootstrap: '192.0.2.25:9092',
    clientConfig: `/home/someone/${M(17)}`,
    binDir: `/opt/${M(18)}/bin`,
    writes: true,
    description: 'events',
    allow: ['topics --list'],
    block: ['topics --describe'],
    review: review(53),
  }],
  cassandra: [{
    name: 'cass',
    host: '192.0.2.29',
    port: 9043,
    keyspace: 'events',
    user: 'reader',
    passwordEnv: 'CASS_PASS',
    readOnly: false,
    tls: 'require',
    description: 'events db',
    allow: ['select *'],
    block: ['select * from secrets'],
    review: review(54),
  }, {
    name: 'cass2', host: '192.0.2.30', keyspace: 'events', userEnv: 'CASS_USER', passwordEnv: 'CASS_PASS', allow: ['select *'],
  }],
  mcp: [
    {
      name: 'jira',
      description: 'tickets',
      command: ['/usr/local/bin/jira-mcp', '--token', M(19)],
      env: { JIRA_URL: `https://${M(20)}`, JIRA_TOKEN: { fromEnv: 'JIRA_TOKEN' } },
      allow: ['jira_get_issue', { tool: 'jira_add_comment', arguments: { issue_key: 'regex(SHOP-[0-9]+)' } }],
      block: ['jira_delete'],
      arguments: { x: M(21) },
      timeoutSeconds: 30,
    },
    {
      name: 'remote', url: `https://web1.example.com:9443/${M(22)}?k=${M(23)}`, login: 'basic', tokenEnv: 'MCP_TOKEN', userEnv: 'MCP_USER', allow: ['search'], pingTimeoutSeconds: 25,
    },
    {
      name: 'oauth1', url: 'http://192.0.2.26/mcp', login: 'oauth', scopes: [M(24)], callbackPort: 40123, allow: ['search'],
    },
  ],
  mssql: [{
    name: 'ms',
    host: '192.0.2.29',
    port: 14330,
    database: 'orders',
    user: 'reader',
    passwordEnv: 'MS_PASS',
    readOnly: false,
    tls: 'require',
    description: 'order db',
    allow: ['select *'],
    block: ['select * from secrets'],
    review: review(54),
  }, {
    name: 'ms2', host: '192.0.2.30', database: 'orders', userEnv: 'MS_USER', passwordEnv: 'MS_PASS', allow: ['select *'],
  }],
};

// Pieces of the connections of FULL: its hosts, ports, user, folders, files and programs. The page shows none.
export const CONNECTION = [
  'example.com', '192.0.2.', 'bastion', '/srv/', '/usr/local/', '/etc/ssl', '/home/someone', '/opt/', '18001', '18082', '16443', '6443', '6380',
  '5433', '3307', '9092', '9200', '9443', '15672', '40123', 'reader', 'mariadb', 'jira-mcp',
];

// One target of each kind with only what it needs.
export const MINIMAL = {
  ssh: [{ name: 'web1', host: 'web1.example.com' }],
  kubernetes: [{ name: 'kube1', kubeconfig: '/home/someone/kube.yaml', proxyPort: 18001 }],
  local: [{ name: 'infra', cwd: '/srv/infra', allow: ['ls'] }],
  http: [{ name: 'api', baseUrl: 'https://web1.example.com' }],
  command: [{ name: 'report', program: '/usr/local/bin/report' }],
  elasticsearch: [{ name: 'es1', url: 'https://192.0.2.20:9200' }],
  rabbitmq: [{ name: 'mq1', url: 'http://192.0.2.21:15672' }],
  redis: [{ name: 'cache', host: '192.0.2.22' }],
  postgres: [{
    name: 'pg', host: '192.0.2.23', database: 'shop', user: 'reader', passwordEnv: 'PG_PASS',
  }],
  mysql: [{
    name: 'my', host: '192.0.2.24', database: 'billing', user: 'reader', passwordEnv: 'MY_PASS',
  }],
  sqlite: [{ name: 'lite', file: '/srv/data/app.db' }],
  oracle: [{
    name: 'ora', host: '192.0.2.26', service: 'ERPPDB1', user: 'reader', passwordEnv: 'ORA_PASS',
  }],
  cassandra: [{
    name: 'cass', host: '192.0.2.29', keyspace: 'events', user: 'reader', passwordEnv: 'CASS_PASS',
  }],
  mongodb: [{ name: 'mongo', uriEnv: 'MONGO_URI', database: 'shop' }],
  kafka: [{ name: 'events', bootstrap: '192.0.2.25:9092' }],
  mcp: [{ name: 'jira', command: ['/usr/local/bin/jira-mcp'] }, { name: 'remote', url: 'https://web1.example.com/mcp' }],
  mssql: [{
    name: 'ms', host: '192.0.2.29', database: 'orders', user: 'reader', passwordEnv: 'MS_PASS',
  }],
};

// The Targets of a valid inventory as readProjects of src/web/data.js gives them: tunnel says whether it has
// one, forward the name of its portforward entry or null.
export function targetsOf(raw) {
  const inventory = validateInventory(raw);
  return KINDS.flatMap((kind) => inventory[kind.key].map((target) => ({
    kind: kind.key,
    name: target.name,
    target,
    raw: null,
    tunnel: tunnelRoute(inventory, kind.key, target.name) !== null,
    forward: forwardOfTarget(inventory, kind.key, target.name),
  })));
}

// The names of the ports of the owner of a valid inventory, as readProjects gives them.
export const portsOf = (raw) => forwardsOf(validateInventory(raw)).filter((forward) => forward.localPort !== null).map((forward) => forward.name);

// A Project as readProjects gives it.
export function projectOf(name, targets, error = null, ports = []) {
  const file = `/home/someone/.config/ksproxy/${name === null ? 'inventory' : `projects/${name}`}.json`;
  return {
    name, file, logFile: `/home/someone/.local/state/ksproxy/${name ?? 'default'}/logs/audit.log`, stamp: `1:${name}`, error, targets, ports,
  };
}
