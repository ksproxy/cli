import { test } from 'node:test';
import assert from 'node:assert/strict';
import { sampleInventory, validateInventory } from '../src/inventory/inventory.js';
import { InventoryError } from '../src/inventory/checks.js';
import {
  KINDS, kindByFlag, kindByKey, kindByTool, secretFilesOf,
} from '../src/kinds/index.js';
import './guard.js';
import { checkKind } from './kind-contract.js';
import { steady } from './steady.js';

const steadyDecide = (kind, ...args) => steady(() => kind.decide(...args));

const OPTIONAL = [
  'wordsNotForReview', 'notForReview', 'reviewServerCheck', 'scrubDirs', 'scrubText', 'forCheck', 'checkExtra', 'secretFiles',
  'reapStale', 'prepare', 'close', 'onCloseTimeout', 'sessionFiles', 'secrets', 'checkInput', 'ports', 'freeSample', 'listFields', 'count', 'sshMayAsk',
];

// The entries of a kind whose sample is empty, for the check of its validate.
const ENTRIES = {
  sqlite: [{ name: 'shop', file: '/srv/shop/shop.db', description: 'shop data' }],
};

test('every built-in kind meets the contract', () => {
  for (const kind of KINDS) checkKind(kind, KINDS, ENTRIES[kind.key]);
  // Only a kind without a sample needs entries of its own.
  assert.deepEqual(KINDS.filter((kind) => kind.sample.length === 0).map((kind) => kind.key), Object.keys(ENTRIES));
});

test('the built-in kinds between them use and leave out each optional function', () => {
  assert.ok(OPTIONAL.every((name) => KINDS.some((kind) => kind[name] !== undefined)));
  assert.ok(OPTIONAL.every((name) => KINDS.some((kind) => kind[name] === undefined)));
});

test('the contract check refuses each kind of mistake', () => {
  const [ssh, kubernetes] = KINDS;
  const bad = (change) => {
    const kind = { ...ssh, ...change };
    checkKind(kind, [kind, kubernetes]);
  };
  assert.doesNotThrow(() => checkKind(ssh, KINDS));
  assert.throws(() => bad({ key: 'Ssh' }), /key/);
  assert.throws(() => bad({ key: '1ssh' }), /key/);
  assert.throws(() => bad({ flag: 'a b' }), /flag/);
  assert.throws(() => bad({ label: 'ssh!' }), /label/);
  assert.throws(() => bad({ label: 'sshss' }), /at most 4 characters/);
  assert.doesNotThrow(() => bad({ glyph: undefined }));
  for (const glyph of ['', 'ab', '\u{E8B1} ', 7]) assert.throws(() => bad({ glyph }), /glyph is one sign/);
  for (const flag of ['all', 'verbose', 'help', 'version']) assert.throws(() => bad({ flag }), /flag is an option of its own/);
  assert.throws(() => bad({ key: 'kube' }), /also a key, a label or a tool name of kubernetes/);
  assert.throws(() => bad({ label: 'kube' }), /label must be unique/);
  assert.throws(() => bad({ tool: { ...ssh.tool, name: 'kubectl' } }), /also a key, a label or a tool name of kubernetes/);
  const loc = { ...ssh, key: 'loc' };
  assert.throws(() => checkKind(loc, [loc, KINDS[2]]), /also a key, a label or a tool name of local/);
  assert.throws(() => checkKind(ssh, [ssh, { ...ssh }]), /must be unique/);
  assert.throws(() => bad({ closeMs: 0 }), /closeMs/);
  assert.throws(() => bad({ closeLimit: undefined }), /closeLimit/);
  assert.throws(() => bad({ close: undefined }), /closeLimit/);
  assert.throws(() => bad({ decide: 'x' }), /decide/);
  assert.throws(() => bad({ reapStale: 'x' }), /reapStale/);
  assert.throws(() => bad({ toolBullet: 'nothing' }), /names the tool/);
  assert.throws(() => bad({ cutHint: '' }), /cutHint is one line of text/);
  assert.throws(() => bad({ cutHint: 'two\nlines' }), /cutHint is one line of text/);
  assert.throws(() => bad({ cutHint: 7 }), /cutHint is one line of text/);
  assert.doesNotThrow(() => bad({ cutHint: undefined }));
  assert.throws(() => bad({ tool: { ...ssh.tool, detailShape: 'string' } }), /tool.detailShape is object or left out/);
  assert.throws(() => bad({ tool: { ...ssh.tool, listed: true } }), /tool.listed is false or left out/);
  assert.throws(() => bad({ tool: { ...ssh.tool, auditedDetail: () => null } }), /auditedDetail is only for an object call/);
  assert.throws(() => bad({ tool: { ...ssh.tool, detailText: () => '' } }), /detailText is only for an object call/);
});

test('the contract check holds a kind whose call is an object to its audit functions', () => {
  const http = kindByKey('http');
  const others = KINDS.filter((kind) => kind !== http);
  const bad = (change) => {
    const kind = { ...http, tool: { ...http.tool, ...change } };
    checkKind(kind, [kind, ...others]);
  };
  assert.doesNotThrow(() => checkKind(http, KINDS));
  assert.throws(() => bad({ detailIsArray: true }), /an object call is not an array/);
  assert.throws(() => bad({ detailKey: 'path' }), /detailKey of an object call is not an argument/);
  assert.throws(() => bad({ auditedDetail: undefined }), /tool.auditedDetail/);
  assert.throws(() => bad({ detailText: undefined }), /tool.detailText/);
  const bent = { ...http, checkInput: 'x' };
  assert.throws(() => checkKind(bent, [bent, ...others]), /http: checkInput/);
});

test('the contract check holds a brokered kind to perform, and every other kind to command and state', async (t) => {
  const { default: vault } = await import('./fixtures/kind-brokered.js');
  const [ssh, kubernetes] = KINDS;
  const list = (kind) => [kind, ...KINDS.filter((other) => other !== vault)];
  KINDS.push(vault);
  t.after(() => KINDS.pop());
  assert.doesNotThrow(() => checkKind(vault, list(vault)));
  const brokered = (change) => {
    const kind = { ...vault, ...change };
    checkKind(kind, list(kind));
  };
  assert.throws(() => brokered({ perform: undefined }), /vault: perform/);
  assert.throws(() => brokered({ command: ssh.command }), /a brokered kind has no command/);
  assert.throws(() => brokered({ state: ssh.state }), /a brokered kind has no state/);
  assert.throws(() => brokered({ probe: 'x' }), /vault: probe/);
  assert.throws(() => brokered({ secrets: 'x' }), /vault: secrets/);
  assert.throws(() => brokered({ brokered: 'yes' }), /brokered is true or left out/);
  assert.doesNotThrow(() => brokered({ cutHint: 'a narrower call' }));
  assert.doesNotThrow(() => brokered({ probe: undefined, secrets: undefined }));
  const hooks = { tunnelTo: () => 'vault.example.com:8200', tunnelProblem: () => null };
  assert.doesNotThrow(() => brokered(hooks));
  assert.doesNotThrow(() => brokered({ ...hooks, tunnelListener: true }));
  assert.doesNotThrow(() => brokered({ tunnelTo: hooks.tunnelTo }));
  assert.throws(() => brokered({ tunnelTo: 'x' }), /vault: tunnelTo/);
  assert.throws(() => brokered({ ...hooks, tunnelProblem: 'x' }), /vault: tunnelProblem/);
  assert.throws(() => brokered({ tunnelProblem: hooks.tunnelProblem }), /tunnelProblem is only for a kind with tunnelTo/);
  assert.throws(() => brokered({ tunnelListener: true }), /tunnelListener is only for a kind with tunnelTo/);
  assert.throws(() => brokered({ ...hooks, tunnelListener: false }), /tunnelListener is true or left out/);
  assert.throws(() => brokered({ ...hooks, tunnelListener: 'yes' }), /tunnelListener is true or left out/);
  assert.throws(() => brokered({ ...hooks, sample: [{ ...vault.sample[0], tunnel: { host: 'bastion1' } }] }), /a sample has no tunnel/);
  // tunnelRuns: the client of the kind runs on the last server of its route, so it has no address and no listener.
  assert.doesNotThrow(() => brokered({ tunnelRuns: true }));
  assert.throws(() => brokered({ tunnelRuns: false }), /tunnelRuns is true or left out/);
  assert.throws(() => brokered({ tunnelRuns: 'yes' }), /tunnelRuns is true or left out/);
  assert.throws(() => brokered({ ...hooks, tunnelRuns: true }), /tunnelRuns and tunnelTo exclude each other/);
  assert.throws(() => brokered({ tunnelRuns: true, tunnelListener: true }), /tunnelListener is only for a kind with tunnelTo/);
  // tunnelProblem refines a client on a server too: sqlite refuses a read-write file on a server with it.
  assert.doesNotThrow(() => brokered({ tunnelRuns: true, tunnelProblem: hooks.tunnelProblem }));
  assert.throws(() => brokered({ tunnelRuns: true, tunnelProblem: 'x' }), /vault: tunnelProblem/);
  // refusedReason, a brokered kind's optional function: a function or left out.
  assert.doesNotThrow(() => brokered({ refusedReason: () => null }));
  assert.throws(() => brokered({ refusedReason: 'x' }), /vault: refusedReason/);
  assert.throws(() => brokered({ tunnelProblem: hooks.tunnelProblem }), /tunnelProblem is only for a kind with tunnelTo or tunnelRuns/);
  // A kind may have no sample; the test then gives entries, and without them the contract fails.
  const empty = { ...vault, sample: [] };
  assert.doesNotThrow(() => checkKind(empty, list(empty), vault.sample));
  assert.throws(() => brokered({ sample: [] }), /vault: entries to validate/);
  assert.throws(() => brokered({ tunnelRuns: true, sample: [{ ...vault.sample[0], tunnel: { host: 'bastion1' } }] }), /a sample has no tunnel/);
  const plain = (change) => {
    const kind = { ...ssh, ...change };
    checkKind(kind, [kind, kubernetes]);
  };
  assert.throws(() => plain({ command: undefined }), /ssh: command/);
  assert.throws(() => plain({ state: undefined }), /ssh: state/);
  assert.throws(() => plain({ perform: async () => ({}) }), /perform is only for a brokered kind/);
  assert.throws(() => plain({ probe: async () => 'up' }), /probe is only for a brokered kind/);
  assert.throws(() => plain({ brokered: false }), /brokered is true or left out/);
  for (const name of ['tunnelTo', 'tunnelProblem', 'hiddenNow', 'refusedReason']) {
    assert.throws(() => plain({ [name]: () => null }), new RegExp(`${name} is only for a brokered kind`));
  }
  assert.throws(() => plain({ tunnelListener: true }), /tunnelListener is only for a brokered kind/);
  assert.throws(() => plain({ tunnelRuns: true }), /tunnelRuns is only for a brokered kind/);
  // ssh and kubernetes are not brokered and have secrets since passwordEnv: the saved password of the login of an ssh
  // target, and of the tunnel of a cluster. local has none.
  assert.ok(KINDS.slice(0, 3).every((kind) => kind.brokered === undefined));
  assert.equal(KINDS[2].secrets, undefined);
  assert.deepEqual(ssh.secrets({}), { env: [], files: [] });
  assert.deepEqual(KINDS[1].secrets({ tunnel: null }), { env: [], files: [] });
});

test('the opening line, the DOWN and UP texts and the session fields are today\'s, in today\'s order', () => {
  const [ssh, kubernetes, local] = KINDS;
  assert.equal(ssh.openingMessage({ host: 'h' }), 'h');
  assert.equal(ssh.openingMessage({ host: 'h', jumps: ['ssh j'] }), 'h, then 1 jump');
  assert.equal(ssh.openingMessage({ host: 'h', jumps: ['ssh j', 'ssh k'] }), 'h, then 2 jumps');
  assert.equal(kubernetes.openingMessage({ proxyPort: 8001 }), 'port 8001');
  assert.equal(local.openingMessage({ cwd: '/f' }), '/f');
  assert.equal(ssh.downMessage({ name: 'web1' }, 'down'), 'connection lost');
  assert.equal(local.downMessage({ name: 'infra' }, 'down'), 'folder not found');
  assert.equal(kubernetes.downMessage({ name: 'lab' }, 'auth'), 'the cluster refused the token');
  assert.equal(kubernetes.downMessage({ name: 'lab' }, 'fail'), 'the cluster does not answer; see "kube-lab.log"');
  assert.equal(kubernetes.downMessage({ name: 'lab' }, 'down'), 'the proxy does not answer');
  assert.deepEqual(KINDS.map((kind) => kind.backMessage), ['connection is back', 'connection is back', 'folder is back', 'the call service is back', 'the call service is back', 'the call service is back', 'the call service is back', 'the call service is back', 'the call service is back', 'the call service is back', 'select 1 answers again', 'the call service is back', 'the call service is back', 'the call service is back', 'the call service is back', 'the MCP server answers again', 'the call service is back']);

  const common = { name: 'n', description: 'd', allow: ['x'] };
  const sshTarget = { ...common, host: 'h', jumps: ['ssh j'] };
  assert.deepEqual(Object.keys(ssh.record({ target: sshTarget, socket: '/s' }, { reviewed: true })), [
    'kind', 'name', 'description', 'allow', 'host', 'jumps', 'socket', 'state', 'review',
  ]);
  assert.deepEqual(Object.keys(ssh.record({ target: { ...common, host: 'h' }, socket: '/s' }, { reviewed: false })), [
    'kind', 'name', 'description', 'allow', 'host', 'socket', 'state',
  ]);
  const cluster = { ...common, proxyPort: 8001, manifestRoots: [] };
  assert.deepEqual(Object.keys(kubernetes.record({ target: cluster, handle: { tunnel: null, state: 'auth' } }, { reviewed: true })), [
    'kind', 'name', 'description', 'allow', 'proxyPort', 'manifestRoots', 'tunnel', 'state', 'review',
  ]);
  const folder = {
    ...common, cwd: '/tmp', protect: ['a'], review: { programs: ['ls'] },
  };
  const recorded = local.record({ target: folder }, {
    env: { PATH: '/usr/bin' }, selected: [folder], secretFiles: ['/k'], reviewed: true,
  });
  assert.deepEqual(Object.keys(recorded), [
    'kind', 'name', 'description', 'allow', 'cwd', 'path', 'protected', 'state', 'review', 'protect', 'programs',
  ]);
  assert.equal(recorded.protected[0], '/k');
  assert.deepEqual(recorded.programs, ['ls']);
});

test('the kinds that write session files name ssh_config and kubeconfig, also with nothing open', () => {
  const files = KINDS.filter((kind) => kind.sessionFiles !== undefined).flatMap((kind) => kind.sessionFiles([], {}));
  assert.deepEqual(files.map((file) => file.name), ['ssh_config', 'kubeconfig']);
  assert.ok(files.every((file) => typeof file.text === 'string'));
});

test('command gives a program, its arguments and the run options', () => {
  const session = { targets: [{ kind: 'local', name: 'infra', cwd: '/tmp/infra' }] };
  const decisions = {
    ssh: { allowed: true, rule: 'df -h', command: 'df -h' },
    kubernetes: { allowed: true, rule: 'get ...' },
    local: { allowed: true, rule: 'ls', argv: ['ls', '-l'] },
  };
  const targets = {
    ssh: { kind: 'ssh', name: 'web1', host: 'web1.example.com' },
    kubernetes: { kind: 'kubernetes', name: 'lab', proxyPort: 8001 },
    local: { kind: 'local', name: 'infra', cwd: '/tmp/infra', path: '/usr/bin' },
  };
  for (const kind of KINDS.filter((k) => k.brokered !== true)) {
    const spec = kind.command(targets[kind.key], decisions[kind.key], {
      dir: '/tmp/session', env: { PATH: '/usr/bin' }, session, input: ['get', 'pods'],
    });
    assert.equal(typeof spec.program, 'string', kind.key);
    assert.ok(Array.isArray(spec.args), kind.key);
    assert.ok(spec.args.every((a) => typeof a === 'string'), kind.key);
    assert.equal(typeof spec.options.env, 'object', kind.key);
  }
});

test('secretFilesOf collects the credential files of every kind that names them, in list order', () => {
  const inventory = {
    ssh: [{ name: 'web1' }],
    kubernetes: [{ name: 'lab', kubeconfig: '/k/lab.yaml' }, { name: 'prod', kubeconfig: '/k/prod.yaml' }],
    local: [{ name: 'infra' }],
    postgres: [{ name: 'shop', caFile: '/k/db-ca.pem' }, { name: 'local-db', caFile: null }],
    mysql: [],
    oracle: [],
    mssql: [],
    kafka: [{ name: 'k', clientConfig: null }],
    cassandra: [],
  };
  assert.deepEqual(secretFilesOf(inventory), ['/k/lab.yaml', '/k/prod.yaml', '/k/db-ca.pem']);
  assert.deepEqual(secretFilesOf({
    ssh: [], kubernetes: [], local: [], postgres: [], mysql: [], oracle: [], mssql: [], kafka: [], cassandra: [],
  }), []);
});

test('the list holds the kinds in their fixed order', () => {
  assert.ok(Array.isArray(KINDS));
  assert.deepEqual(KINDS.map((kind) => kind.key), ['ssh', 'kubernetes', 'local', 'http', 'command', 'elasticsearch', 'rabbitmq', 'redis', 'postgres', 'mysql', 'sqlite', 'oracle', 'mongodb', 'kafka', 'cassandra', 'mcp', 'mssql']);
});

test('the sample inventory holds the sample of every kind that has one, in list order', () => {
  assert.deepEqual(Object.keys(sampleInventory()), ['targets']);
  const sample = sampleInventory().targets;
  // A kind with an empty sample (sqlite) is left out, so ksproxy init writes nothing for it.
  assert.deepEqual(Object.keys(sample), KINDS.filter((kind) => kind.key !== 'sqlite').map((kind) => kind.key));
  for (const kind of KINDS.filter((item) => item.sample.length > 0)) {
    // Each entry is that of the kind, with the same names and, when no port is taken, the same ports; a credential is
    // written in the form of credentials.
    assert.deepEqual(sample[kind.key].map(({ name, proxyPort }) => [name, proxyPort]), kind.sample.map(({ name, proxyPort }) => [name, proxyPort]));
  }
});

test('the lookups return the kind for each of its names and undefined for an unknown name', () => {
  for (const kind of KINDS) {
    assert.equal(kindByKey(kind.key), kind);
    assert.equal(kindByFlag(kind.flag), kind.flag === undefined ? undefined : kind);
    assert.equal(kindByTool(kind.tool.name), kind);
  }
  assert.equal(kindByKey('nope'), undefined);
  assert.equal(kindByFlag('nope'), undefined);
  assert.equal(kindByTool('nope'), undefined);
});

test('the contract check takes an optional doctor hook, and holds it to a function', () => {
  const [ssh, kubernetes] = KINDS;
  const withHook = (doctor) => {
    const kind = { ...ssh, doctor };
    checkKind(kind, [kind, kubernetes]);
  };
  assert.doesNotThrow(() => withHook(undefined));
  assert.doesNotThrow(() => withHook(async () => ({ ok: true, detail: 'connected' })));
  assert.throws(() => withHook('x'), /ssh: doctor/);
});

// One call of each kind, for the block list of its sample target.
const CALLS = {
  ssh: 'rm -rf x',
  kubernetes: ['delete', 'pod', 'web1'],
  local: 'rm x',
  http: { method: 'DELETE', path: '/api/x' },
  command: 'usage x',
  elasticsearch: { method: 'DELETE', path: '/logs-old' },
  rabbitmq: { method: 'DELETE', path: '/api/queues/%2F/orders' },
  redis: 'DEL k',
  postgres: 'delete from orders',
  mysql: 'delete from orders',
  sqlite: 'delete from orders',
  oracle: 'delete from orders',
  mongodb: { command: { delete: 'orders', deletes: [{ q: {}, limit: 0 }] } },
  kafka: 'topics --delete --topic logs-old',
  cassandra: 'delete from orders where id = 1',
  mcp: { tool: 'delete_issue', arguments: {} },
  mssql: 'delete from orders',
};

test('every kind takes block, refuses "any" there, and refuses a blocked call with blocked and no unmatched', () => {
  assert.deepEqual(Object.keys(CALLS), KINDS.map((kind) => kind.key));
  for (const kind of KINDS) {
    const entry = kind.sample[0] ?? ENTRIES[kind.key][0];
    const one = (block) => validateInventory({ [kind.key]: [{ ...entry, block }] })[kind.key][0];
    assert.throws(() => one('any'), (err) => err instanceof InventoryError && /: block: must be /.test(err.message), kind.key);
    const rule = kind.key === 'mcp' ? 'delete_issue' : 'regex(.*)';
    const decision = steadyDecide(kind, one([rule]), CALLS[kind.key], {});
    assert.deepEqual(decision, {
      allowed: false, blocked: true, reason: `refused for this target by the rule block[0]: ${rule}`, short: 'blocked',
    }, kind.key);
    // Without the list the same call is not blocked.
    assert.equal(steadyDecide(kind, one([]), CALLS[kind.key], {}).blocked, undefined, kind.key);
  }
});
