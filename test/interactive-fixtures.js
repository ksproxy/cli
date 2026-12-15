import { tunnelRoute, validateInventory } from '../src/inventory.js';
import { KINDS } from '../src/kinds/index.js';

// Made-up inventories for the tests of the screens of the interactive mode. Every value that a screen must never show
// holds SECRET-MARK, so that a test can say that no line holds it.

export const MARK = 'SECRET-MARK';
const M = (n) => `${MARK}-${n}`;

// One target of each kind with every field set; the fields that are shown with their value hold made-up values, every
// other value a mark.
export const FULL = {
  reviewers: { rev1: { baseUrl: 'https://web1.example.com/v1', model: 'model1', keyEnv: 'REVIEW_KEY' } },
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
  }],
  local: [{
    name: 'infra',
    cwd: '/srv/infra',
    allow: ['ls ...', 'cat ...'],
    protect: ['secret.txt'],
    paths: ['docs/**', 'notes'],
    programs: ['cat'],
    review: { reviewer: 'rev1', policy: M(9), programs: ['ls'] },
  }],
  http: [{
    name: 'api',
    baseUrl: `https://web1.example.com:8443/${M(10)}`,
    auth: { headerName: `X-${M(12)}`, headerEnv: 'API_KEY' },
    allow: ['GET /status'],
    tunnel: { host: 'bastion1', jumps: [`ssh ${M(13)}@bastion2`] },
  }],
  command: [{
    name: 'report', program: '/usr/local/bin/report', args: ['--x', M(14)], env: { CHILD_TOKEN: { fromEnv: 'REPORT_TOKEN' } }, allow: ['usage *'],
  }],
  elasticsearch: [{
    name: 'es1', url: `https://192.0.2.20:9200/${M(15)}`, apiKeyEnv: 'ES_KEY', allow: ['GET /_cat/indices'],
  }],
  rabbitmq: [{
    name: 'mq1', url: `http://192.0.2.21:15672/${M(16)}`, userEnv: 'MQ_USER', passwordEnv: 'MQ_PASS', allow: ['GET /api/queues'],
  }],
  redis: [{
    name: 'cache', host: '192.0.2.22', port: 6380, tls: true, db: 2, userEnv: 'R_USER', passwordEnv: 'R_PASS', allow: ['GET *'],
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
    allow: ['select *'],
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
    allow: ['select *'],
  }],
  sqlite: [{
    name: 'lite', file: '/srv/data/app.db', readOnly: false, allow: ['select *'],
  }],
  mongodb: [{
    name: 'mongo', uriEnv: 'MONGO_URI', database: 'shop', writes: true, joins: true, allow: ['find orders'],
  }],
  kafka: [{
    name: 'events', bootstrap: '192.0.2.25:9092', clientConfig: `/home/someone/${M(17)}`, binDir: `/opt/${M(18)}/bin`, writes: true, allow: ['topics --list'],
  }],
  mcp: [
    {
      name: 'jira',
      command: ['/usr/local/bin/jira-mcp', '--token', M(19)],
      env: { JIRA_URL: `https://${M(20)}`, JIRA_TOKEN: { fromEnv: 'JIRA_TOKEN' } },
      allow: ['jira_get_issue', { tool: 'jira_add_comment', arguments: { issue_key: 'regex(SHOP-[0-9]+)' } }],
      block: ['jira_delete'],
      arguments: { x: M(21) },
      timeoutSeconds: 30,
    },
    {
      name: 'remote', url: `https://web1.example.com:9443/${M(22)}?k=${M(23)}`, login: 'basic', tokenEnv: 'MCP_TOKEN', userEnv: 'MCP_USER', allow: ['search'],
    },
    {
      name: 'oauth1', url: 'http://192.0.2.26/mcp', login: 'oauth', scopes: [M(24)], callbackPort: 40123, allow: ['search'],
    },
  ],
};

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
  mongodb: [{ name: 'mongo', uriEnv: 'MONGO_URI', database: 'shop' }],
  kafka: [{ name: 'events', bootstrap: '192.0.2.25:9092' }],
  mcp: [{ name: 'jira', command: ['/usr/local/bin/jira-mcp'] }, { name: 'remote', url: 'https://web1.example.com/mcp' }],
};

// The Targets of a valid inventory as readProjects of src/interactive/data.js gives them.
export function targetsOf(raw) {
  const inventory = validateInventory(raw);
  return KINDS.flatMap((kind) => inventory[kind.key].map((target) => {
    const route = tunnelRoute(inventory, kind.key, target.name);
    return {
      kind: kind.key, name: target.name, target, raw: null, tunnel: route === null ? null : { host: route.host, jumps: route.jumps.length },
    };
  }));
}

// A Project as readProjects gives it.
export function projectOf(name, targets, error = null) {
  const file = `/home/someone/.config/ksproxy/${name === null ? 'inventory' : `projects/${name}`}.json`;
  return {
    name, file, logFile: `/home/someone/.local/state/ksproxy/${name ?? 'default'}/logs/audit.log`, stamp: `1:${name}`, error, targets,
  };
}
