import test, { after, before } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { main } from '../src/cli/cli.js';
import { callTool } from '../src/server/tools.js';
import { readAuditEntries } from '../src/log/audit.js';
import { sessionProtected } from '../src/kinds/local/folder.js';
import kubernetesKind from '../src/kinds/kubernetes/index.js';
import { hardRefusal, hardRefusalDetail } from '../src/kinds/kubernetes/cluster.js';
import {
  cleanupAll, fakeKubectl, fakeProcess, freePorts, launch, makeWorld, ready, stopWith,
} from './start-helpers.js';
import { tempDir } from './temp.js';

// kubectl create configmap with --from-file reads one file, or the regular files directly in one folder, from the
// fileRoots of the target. These tests use temporary folders, the stand-in kubectl and made-up names only.
const STATE_KEY = ['KSPROXY', 'STATE', 'DIR'].join('_');
const CONFIG_KEY = ['KSPROXY', 'CONFIG', 'DIR'].join('_');
const KUBECTL_KEY = ['KSPROXY', 'KUBECTL'].join('_');
const ENV_LOG_KEY = ['KSPROXY', 'FAKE', 'KUBECTL', 'ENV', 'LOG'].join('_');

let base;
let root;
let manifests;
let env;

before(() => {
  base = fs.realpathSync(tempDir('ks-kff-'));
  root = path.join(base, 'config');
  manifests = path.join(base, 'manifests');
  fs.mkdirSync(path.join(root, 'web'), { recursive: true });
  fs.mkdirSync(manifests);
  fs.mkdirSync(path.join(base, 'st'));
  fs.mkdirSync(path.join(base, 'cfg'));
  fs.writeFileSync(path.join(root, 'app.properties'), 'color=blue\n');
  fs.writeFileSync(path.join(root, 'web', 'nginx.conf'), 'worker_processes 1;\n');
  fs.writeFileSync(path.join(manifests, 'app.yaml'), 'kind: ConfigMap\n');
  fs.writeFileSync(path.join(base, 'outside.txt'), 'o\n');
  env = { ...process.env, [STATE_KEY]: path.join(base, 'st'), [CONFIG_KEY]: path.join(base, 'cfg') };
});

after(() => {
  cleanupAll();
  fs.rmSync(base, { recursive: true, force: true });
});

const file = () => path.join(root, 'app.properties');
const folder = () => path.join(root, 'web');
const gate = (args, { manifestRoots = [], fileRoots = [root], protectedList = [], ...rest } = {}) => hardRefusalDetail(
  args,
  manifestRoots,
  {
    fileRoots, protectedList, env, ...rest,
  },
);

const NEEDS = { reason: 'the flag --from-file needs a path', short: '--from-file needs a path' };
const ONLY = { reason: '--from-file is only allowed here as: create configmap NAME --from-file=PATH, or where a rule writes --from-file: no rule of this target names it', short: '--from-file: only create configmap' };
const FORM = { reason: '--from-file takes PATH or KEY=PATH', short: '--from-file: PATH or KEY=PATH' };
const NO_ROOTS = { reason: '--from-file is refused because this target has no fileRoots configured', short: 'no fileRoots', needs: 'set "fileRoots" on the target' };
const OUTSIDE = { reason: '--from-file path is outside the configured fileRoots', short: '--from-file: outside fileRoots' };
const COMMA = { reason: '--from-file takes one path: a comma or a double quote is not allowed in it', short: '--from-file: comma or quote' };
const NOT_ABSOLUTE = { reason: '--from-file needs an absolute path without a ".." part', short: '--from-file: not an absolute path' };
const UNKNOWN = { reason: '--from-file is refused: the files that ksproxy protects could not be worked out', short: '--from-file: protection unknown' };

test('the gate accepts create configmap with --from-file in every form kubectl reads', () => {
  const accepted = [
    ['create', 'configmap', 'web-config', `--from-file=${file()}`],
    ['create', 'configmap', 'web-config', `--from-file=app.properties=${file()}`],
    ['create', 'configmap', 'web-config', '--from-file', file()],
    ['create', 'configmap', 'web-config', '--from-file', `app=${file()}`],
    ['create', 'configmap', 'web-config', `--from_file=${file()}`],
    ['create', 'cm', 'web-config', `--from-file=${folder()}`],
    ['create', 'configmap', 'web-config', '-n', 'shop', `--from-file=${file()}`, '--from-file', folder(), '--dry-run=client', '-o', 'yaml'],
    ['create', 'configmap', 'web-config', `--from-file=${root}`, '--from-literal=mode=test'],
  ];
  for (const args of accepted) {
    assert.equal(gate(args), null, JSON.stringify(args));
    assert.equal(hardRefusal(args, [], { fileRoots: [root], protectedList: [], env }), null, JSON.stringify(args));
  }
});

test('the gate refuses a --from-file without a path, outside create configmap, or in another form', () => {
  const rows = [
    [['create', 'configmap', 'x', '--from-file'], NEEDS],
    [['create', 'configmap', 'x', '--from-file='], NEEDS],
    [['get', 'pods', '--from-file'], NEEDS],
    [['create', 'configmap', 'x', `--from-file==${file()}`], FORM],
    [['create', 'configmap', 'x', '--from-file=app.properties='], FORM],
    [['create', 'configmap', 'x', `--from-file=a=b=${file()}`], FORM],
    [['create', 'configmap', 'x', '--from-file', `=${file()}`], FORM],
    [['create', 'configmap', 'x', '--from-file=='], FORM],
    [['apply', `--from-file=${file()}`], ONLY],
    [['create', 'deployment', 'x', `--from-file=${file()}`], ONLY],
    [['get', 'configmap', `--from-file=${file()}`], ONLY],
    [['create', '-n', 'shop', 'configmap', 'x', `--from-file=${file()}`], ONLY],
    // The second --from-file is checked too.
    [['create', 'configmap', 'x', `--from-file=${file()}`, `--from-file=${path.join(base, 'outside.txt')}`], OUTSIDE],
    [['create', 'configmap', 'x', `--from-file=${file()}`, '--from-file'], NEEDS],
    [['create', 'configmap', 'x', `--from-file=${path.join(root, 'nope.txt')}`], {
      reason: `--from-file path does not exist: ${path.join(root, 'nope.txt')}`, short: '--from-file: not found',
    }],
  ];
  for (const [args, expected] of rows) assert.deepEqual(gate(args), expected, JSON.stringify(args));
  // The form is checked before the path: a bad form never looks at the file system.
  assert.deepEqual(gate(['create', 'configmap', 'x', '--from-file=a=b=c'], { fileRoots: [] }), FORM);
  assert.deepEqual(gate(['create', 'configmap', 'x', '--from-file=a=b'], { fileRoots: [] }), NO_ROOTS);
});

test('manifestRoots never opens --from-file, and fileRoots never opens -f, --filename or --patch-file', () => {
  const both = { manifestRoots: [manifests], fileRoots: [root] };
  assert.deepEqual(gate(['create', 'configmap', 'x', `--from-file=${file()}`], { manifestRoots: [manifests], fileRoots: [] }), NO_ROOTS);
  assert.deepEqual(hardRefusalDetail(['create', 'configmap', 'x', `--from-file=${file()}`], [manifests]), NO_ROOTS);
  assert.deepEqual(gate(['create', 'configmap', 'x', `--from-file=${path.join(manifests, 'app.yaml')}`], both), OUTSIDE);
  assert.deepEqual(gate(['apply', '-f', file()]), { reason: '-f is refused because this target has no manifestRoots configured', short: 'no manifestRoots', needs: 'set "manifestRoots" on the target' });
  assert.deepEqual(gate(['apply', `--filename=${file()}`]), {
    reason: '--filename is refused because this target has no manifestRoots configured', short: 'no manifestRoots', needs: 'set "manifestRoots" on the target',
  });
  assert.deepEqual(gate(['patch', 'deploy/x', '--patch-file', file()]), {
    reason: '--patch-file is refused because this target has no manifestRoots configured', short: 'no manifestRoots', needs: 'set "manifestRoots" on the target',
  });
  assert.deepEqual(gate(['apply', '-f', file()], both), { reason: '-f path is outside the configured manifestRoots', short: '-f: outside manifestRoots' });
  assert.equal(gate(['apply', '-f', path.join(manifests, 'app.yaml')], both), null);
});

test('--from-env-file, --template, -k and secrets keep their refusals, with fileRoots and with allow any', () => {
  const rows = [
    [['create', 'configmap', 'x', `--from-env-file=${file()}`], 'the flag --from-env-file is not allowed here: no rule of this target names it'],
    [['create', 'configmap', 'x', '--from_env_file', file()], 'the flag --from-env-file is not allowed here: no rule of this target names it'],
    [['get', 'configmap', 'x', `--template=${file()}`], 'the flag --template is not allowed here: no rule of this target names it'],
    [['apply', '-k', root], 'the flag -k is not allowed here: no rule of this target names it'],
    [['create', 'secret', 'generic', 'x', `--from-file=${file()}`], 'a secret resource is not allowed here: no rule of this target names it'],
    [['create', 'secret', 'tls', 'x', `--from-file=${file()}`], 'a secret resource is not allowed here: no rule of this target names it'],
  ];
  const target = {
    allow: 'any', manifestRoots: [], fileRoots: [root], protected: [],
  };
  for (const [args, reason] of rows) {
    assert.equal(gate(args)?.reason, reason, JSON.stringify(args));
    const decision = kubernetesKind.decide(target, args, env);
    assert.equal(decision.allowed, false, JSON.stringify(args));
    assert.equal(decision.reason, reason, JSON.stringify(args));
  }
});

test('decideKube gives the gate the fileRoots, the protected list and the problem of the target, and its rules come after', () => {
  const decide = (target, args) => kubernetesKind.decide({ allow: ['create configmap ...'], ...target }, args, env);
  const args = ['create', 'configmap', 'web-config', `--from-file=${file()}`];
  assert.deepEqual(decide({ fileRoots: [root], protected: [] }, args), { allowed: true, rule: 'create configmap ...' });
  assert.deepEqual(decide({ fileRoots: [root], protected: [] }, ['create', 'configmap', 'x', `--from-file=${path.join(base, 'outside.txt')}`]), {
    allowed: false, ...OUTSIDE,
  });
  assert.deepEqual(decide({}, args), { allowed: false, ...NO_ROOTS });
  assert.deepEqual(decide({ fileRoots: [root] }, args), { allowed: false, ...UNKNOWN });
  assert.deepEqual(decide({ fileRoots: [root], protected: [], protectedProblem: true }, args), { allowed: false, ...UNKNOWN });
  assert.deepEqual(decide({ fileRoots: [root], protected: [], protectedProblem: 'yes' }, args), { allowed: true, rule: 'create configmap ...' });
  assert.deepEqual(decide({ fileRoots: [root], protected: [file()] }, args), {
    allowed: false,
    reason: '--from-file is refused: the fileRoots folder that holds this path cannot be used: folder contains a file that ksproxy keeps from local targets (a kubeconfig, key, CA or client file named in an inventory, or the --tls-key file of ksproxy expose)',
    short: '--from-file: unusable fileRoots',
  });
  // The env decides ksproxy's own folders: a root inside the state folder cannot be used.
  assert.equal(decide({ fileRoots: [root], protected: [] }, args).allowed, true);
  assert.equal(
    kubernetesKind.decide({ allow: ['create configmap ...'], fileRoots: [root], protected: [] }, args, { ...env, [STATE_KEY]: path.join(root, 'st') }).short,
    '--from-file: unusable fileRoots',
  );
  const notListed = decide({ allow: ['get ...'], fileRoots: [root], protected: [] }, args);
  assert.equal(notListed.allowed, false);
  assert.deepEqual(notListed.argv, args);
});

test('open keeps whether the protected files were unknown, and record adds the three fields only for a target with fileRoots', async () => {
  const kubeconfig = path.join(base, 'kube.yaml');
  fs.writeFileSync(kubeconfig, 'apiVersion: v1\n');
  const sessionDir = path.join(base, 'st', 'open-session');
  fs.mkdirSync(sessionDir, { recursive: true });
  const openEnv = { ...env, [KUBECTL_KEY]: fakeKubectl };
  const [proxyPort] = await freePorts(1);
  const target = {
    kind: 'kubernetes', name: 'lab', kubeconfig, proxyPort, tunnel: null, manifestRoots: [], description: '', allow: [],
  };
  const opened = await kubernetesKind.open(target, { sessionDir, env: openEnv, secretFilesProblem: 'could not read "/x.json" to protect the files it names' });
  try {
    assert.equal(opened.ok, true);
    assert.equal(opened.extras.secretFilesProblem, true);
  } finally {
    await kubernetesKind.close({ handle: opened.extras.handle }, { env: openEnv });
  }
  const plain = await kubernetesKind.open(target, { sessionDir, env: openEnv, secretFilesProblem: null });
  try {
    assert.equal(plain.ok, true);
    assert.deepEqual(Object.keys(plain.extras), ['handle']);
  } finally {
    await kubernetesKind.close({ handle: plain.extras.handle }, { env: openEnv });
  }

  const handle = { tunnel: null, state: 'up' };
  const secretFiles = [kubeconfig];
  const without = kubernetesKind.record({ target, handle }, { env, secretFiles, reviewed: false });
  assert.deepEqual(Object.keys(without), ['kind', 'name', 'description', 'allow', 'proxyPort', 'manifestRoots', 'tunnel', 'state']);
  const withRoots = { ...target, fileRoots: [root] };
  const recorded = kubernetesKind.record({ target: withRoots, handle }, { env, secretFiles, reviewed: true });
  assert.deepEqual(Object.keys(recorded), [
    'kind', 'name', 'description', 'allow', 'proxyPort', 'manifestRoots', 'fileRoots', 'protected', 'tunnel', 'state', 'review',
  ]);
  assert.deepEqual(recorded.fileRoots, [root]);
  assert.deepEqual(recorded.protected, sessionProtected(secretFiles, env));
  const unknown = kubernetesKind.record({ target: withRoots, handle, secretFilesProblem: true }, { env, secretFiles, reviewed: false });
  assert.deepEqual(Object.keys(unknown), [
    'kind', 'name', 'description', 'allow', 'proxyPort', 'manifestRoots', 'fileRoots', 'protected', 'protectedProblem', 'tunnel', 'state',
  ]);
  assert.equal(unknown.protectedProblem, true);
  const empty = kubernetesKind.record({ target: { ...target, fileRoots: [] }, handle }, { env, secretFiles, reviewed: false });
  assert.deepEqual(empty.fileRoots, []);
});

test('forCheck gives the target as a session records it, and never refuses', () => {
  const target = {
    kind: 'kubernetes', name: 'lab', allow: ['get ...'], manifestRoots: [], tunnel: null,
  };
  const secretFiles = ['/srv/kube/lab.yaml'];
  assert.deepEqual(kubernetesKind.forCheck(target, { env, secretFiles, secretFilesProblem: null }), { target });
  assert.deepEqual(kubernetesKind.forCheck(target, { env, secretFiles, secretFilesProblem: 'cannot read' }), { target });
  const withRoots = { ...target, fileRoots: [root] };
  assert.deepEqual(kubernetesKind.forCheck(withRoots, { env, secretFiles, secretFilesProblem: null }), {
    target: { ...withRoots, protected: sessionProtected(secretFiles, env) },
  });
  assert.deepEqual(kubernetesKind.forCheck(withRoots, { env, secretFiles, secretFilesProblem: 'cannot read' }), {
    target: { ...withRoots, protected: sessionProtected(secretFiles, env), protectedProblem: true },
  });
});

test('the agent text says what --from-file takes, or that it is refused', () => {
  const section = (extra) => kubernetesKind.agentSection({
    kind: 'kubernetes', name: 'lab', description: '', allow: ['get ...'], manifestRoots: [], state: 'up', ...extra,
  }).split('\n');
  const refused = '- `--from-file` is refused: this cluster has no file folders configured.';
  const lines = section({});
  assert.equal(lines[lines.indexOf('- File flags (`-f`, `--patch-file`) are refused: this cluster has no manifest folders configured.') + 1], refused);
  assert.ok(section({ fileRoots: [] }).includes(refused));
  const withRoots = section({ fileRoots: ['/srv/shop/config', '/srv/shop/more'], manifestRoots: ['/srv/shop/manifests'] });
  const manifestLine = withRoots.findIndex((line) => line.startsWith('- `-f` and `--patch-file`'));
  assert.equal(
    withRoots[manifestLine + 1],
    '- `--from-file` (only with `create configmap`, unless a rule writes `--from-file`) takes the absolute path of one file, or of one folder for the regular files directly in it, inside: /srv/shop/config, /srv/shop/more',
  );
  assert.ok(!withRoots.includes(refused));
});

test('a session runs create configmap with a file and a folder inside fileRoots, unchanged, and refuses one outside without running', async () => {
  const world = await makeWorld({
    ssh: [],
    kubernetes: [
      { fileRoots: [root], allow: ['get ...', 'create configmap ...'] },
      { name: 'lab2', allow: ['get ...', 'create configmap ...'] },
    ],
  });
  const log = path.join(world.base, 'kubectl-runs.log');
  const run = launch(world, { all: true });
  await ready(run);
  try {
    const session = JSON.parse(fs.readFileSync(path.join(world.sessionDir, 'session.json'), 'utf8'));
    const [lab, lab2] = session.targets;
    assert.deepEqual(lab.fileRoots, [root]);
    assert.ok(Array.isArray(lab.protected) && lab.protected.includes(world.kubeconfig));
    assert.equal(Object.hasOwn(lab, 'protectedProblem'), false);
    assert.deepEqual(Object.keys(lab2), ['kind', 'name', 'description', 'allow', 'proxyPort', 'manifestRoots', 'tunnel', 'state']);

    const callEnv = { ...world.env, [ENV_LOG_KEY]: log };
    for (const args of [
      ['create', 'configmap', 'web-config', '-n', 'shop', `--from-file=${file()}`],
      ['create', 'configmap', 'web-files', '-n', 'shop', '--from-file', folder()],
    ]) {
      const r = await callTool('kubectl', { cluster: 'lab', args }, callEnv);
      assert.equal(r.isError, false, r.text);
      assert.ok(r.text.includes(`"--context","lab",${JSON.stringify(args).slice(1)}`), r.text);
    }
    assert.equal(fs.readFileSync(log, 'utf8').trim().split('\n').length, 2);
    const outside = await callTool('kubectl', {
      cluster: 'lab', args: ['create', 'configmap', 'x', `--from-file=${path.join(base, 'outside.txt')}`],
    }, callEnv);
    assert.equal(outside.isError, true);
    assert.ok(outside.text.includes('--from-file path is outside the configured fileRoots'), outside.text);
    const other = await callTool('kubectl', { cluster: 'lab2', args: ['create', 'configmap', 'x', `--from-file=${file()}`] }, callEnv);
    assert.equal(other.isError, true);
    assert.ok(other.text.includes('--from-file is refused because this target has no fileRoots configured'), other.text);
    assert.equal(fs.readFileSync(log, 'utf8').trim().split('\n').length, 2, 'the refused calls started nothing');
    const refused = readAuditEntries(world.auditLog).map(({ entry }) => entry)
      .filter((e) => e.event === 'call' && e.decision === 'refused').map((e) => e.short);
    assert.deepEqual(refused, ['--from-file: outside fileRoots', 'no fileRoots']);
  } finally {
    assert.equal(await stopWith(run), 0);
  }
});

function checkWorld(inventory) {
  const dir = fs.realpathSync(tempDir('ks-kffc-'));
  const config = path.join(dir, 'cfg');
  fs.mkdirSync(config);
  fs.writeFileSync(path.join(config, 'inventory.json'), JSON.stringify(inventory));
  return { dir, env: { ...process.env, [CONFIG_KEY]: config, [STATE_KEY]: path.join(dir, 'st') } };
}

async function check(args, checkEnv) {
  const proc = fakeProcess();
  const code = await main(['check', ...args], checkEnv, { process: proc });
  return { code, stdout: proc.stdout.text, stderr: proc.stderr.text };
}

test('ksproxy check --kube decides --from-file as a session does, with and without a tunnel', async () => {
  const kube = (extra) => ({
    kubeconfig: '/srv/kube/lab.yaml', allow: ['get ...', 'create configmap ...'], ...extra,
  });
  const { dir, env: checkEnv } = checkWorld({
    kubernetes: [
      kube({ name: 'lab', proxyPort: 18101, fileRoots: [root] }),
      kube({
        name: 'lab-tun', proxyPort: 18102, fileRoots: [root], tunnel: { host: 'bastion1', localPort: 18103, remote: '127.0.0.1:6443' },
      }),
      kube({ name: 'lab-plain', proxyPort: 18104 }),
    ],
  });
  for (const name of ['lab', 'lab-tun']) {
    let r = await check(['kube', name, 'create', 'configmap', 'web-config', `--from-file=${file()}`], checkEnv);
    assert.deepEqual(r, { code: 0, stdout: 'ALLOWED by rule: create configmap ...\n', stderr: '' }, name);
    r = await check(['kube', name, 'create', 'configmap', 'web-config', `--from-file=${path.join(base, 'outside.txt')}`], checkEnv);
    assert.deepEqual(r, { code: 1, stdout: `DENIED: ${OUTSIDE.reason}\n`, stderr: '' }, name);
    r = await check(['kube', name, 'get', 'pods', '-n', 'shop'], checkEnv);
    assert.deepEqual(r, { code: 0, stdout: 'ALLOWED by rule: get ...\n', stderr: '' }, name);
  }
  let r = await check(['kube', 'lab-plain', 'create', 'configmap', 'web-config', `--from-file=${file()}`], checkEnv);
  assert.deepEqual(r, { code: 1, stdout: `DENIED: ${NO_ROOTS.reason}\n`, stderr: '' });
  r = await check(['kube', 'lab-plain', 'get', 'pods'], checkEnv);
  assert.deepEqual(r, { code: 0, stdout: 'ALLOWED by rule: get ...\n', stderr: '' });

  // Another inventory file that cannot be read stops only --from-file.
  fs.mkdirSync(path.join(dir, 'cfg', 'projects'));
  fs.writeFileSync(path.join(dir, 'cfg', 'projects', 'ops.json'), '{ not json');
  r = await check(['kube', 'lab', 'create', 'configmap', 'web-config', `--from-file=${file()}`], checkEnv);
  assert.deepEqual(r, { code: 1, stdout: `DENIED: ${UNKNOWN.reason}\n`, stderr: '' });
  r = await check(['kube', 'lab', 'get', 'pods'], checkEnv);
  assert.deepEqual(r, { code: 0, stdout: 'ALLOWED by rule: get ...\n', stderr: '' });
  r = await check(['kube', 'lab-plain', 'get', 'secrets'], checkEnv);
  assert.deepEqual(r, { code: 1, stdout: 'DENIED: a secret resource is not allowed here: no rule of this target names it\n', stderr: '' });
});

test('a comma or a double quote in a --from-file value is refused before its form, and a relative path or a ".." part after it', () => {
  const rows = [
    [`--from-file=${path.join(base, 'outside.txt')},${file()}`, COMMA],
    [`--from-file=k=${path.join(base, 'outside.txt')},${file()}`, COMMA],
    [`--from-file=${file()},`, COMMA],
    [`--from-file="${file()}"`, COMMA],
    [`--from-file=a=b=c,d`, COMMA],
    ['--from-file=app.properties', NOT_ABSOLUTE],
    ['--from-file=./app.properties', NOT_ABSOLUTE],
    ['--from-file=k=x/../y', NOT_ABSOLUTE],
    [`--from-file=${root}/web/../app.properties`, NOT_ABSOLUTE],
    [`--from-file=${root}/web/..`, NOT_ABSOLUTE],
  ];
  for (const [flag, expected] of rows) assert.deepEqual(gate(['create', 'configmap', 'x', flag]), expected, flag);
  // Before the comma check: no value, and the command.
  assert.deepEqual(gate(['create', 'deployment', 'x', '--from-file=a,b']), ONLY);
  assert.deepEqual(gate(['create', 'configmap', 'x', '--from-file', 'a,b'], { fileRoots: [] }), COMMA);
});

test('the two inputs of the review are refused at the gate and by ksproxy check, with allow any', async () => {
  const dir = fs.realpathSync(tempDir('ks-kffr-'));
  const inRoot = path.join(dir, 'root');
  const outside = path.join(dir, 'outside');
  fs.mkdirSync(path.join(inRoot, 'data'), { recursive: true });
  fs.mkdirSync(path.join(inRoot, 'a', 'sub'), { recursive: true });
  fs.mkdirSync(path.join(outside, 'deep', 'dir'), { recursive: true });
  fs.writeFileSync(path.join(outside, 'lab.yaml'), 'x\n');
  fs.writeFileSync(path.join(inRoot, 'data', 'a.txt'), 'a\n');
  fs.symlinkSync(path.join(outside, 'deep', 'dir'), path.join(inRoot, 'a', 'sub', 'lnk'));
  const commaInput = ['create', 'configmap', 'x', `--from-file=${path.join(outside, 'lab.yaml')},/../../../../..${path.join(inRoot, 'data')}`];
  const keyInput = ['create', 'configmap', 'x', `--from-file=k=${path.join(outside, 'lab.yaml')},/../..${inRoot}`];
  const linkInput = ['create', 'configmap', 'x', `--from-file=${path.join(inRoot, 'a', 'sub', 'lnk')}/../..`];
  const target = {
    allow: 'any', manifestRoots: [], fileRoots: [inRoot], protected: [],
  };
  for (const [args, expected] of [[commaInput, COMMA], [keyInput, COMMA], [linkInput, NOT_ABSOLUTE]]) {
    assert.deepEqual(gate(args, { fileRoots: [inRoot] }), expected, args[3]);
    assert.deepEqual(kubernetesKind.decide(target, args, env), { allowed: false, ...expected }, args[3]);
  }
  const { env: checkEnv } = checkWorld({
    kubernetes: [{
      name: 'lab', kubeconfig: '/srv/kube/lab.yaml', proxyPort: 18111, allow: 'any', fileRoots: [inRoot],
    }],
  });
  for (const [args, expected] of [[commaInput, COMMA], [keyInput, COMMA], [linkInput, NOT_ABSOLUTE]]) {
    const r = await check(['kube', 'lab', ...args], checkEnv);
    assert.deepEqual(r, { code: 1, stdout: `DENIED: ${expected.reason}\n`, stderr: '' }, args[3]);
  }
  const r = await check(['kube', 'lab', 'create', 'configmap', 'x', `--from-file=${path.join(inRoot, 'data')}`], checkEnv);
  assert.deepEqual(r, { code: 0, stdout: 'ALLOWED by rule: any\n', stderr: '' });
});

test('ksproxy check kube allows a file under a root named .kube inside another root, in both orders of the roots', async () => {
  const dir = fs.realpathSync(tempDir('ks-kffo-'));
  const outer = path.join(dir, 'outer');
  const inner = path.join(outer, '.kube');
  fs.mkdirSync(inner, { recursive: true });
  fs.writeFileSync(path.join(inner, 'conf.txt'), 'c\n');
  const entry = (name, proxyPort, fileRoots) => ({
    name, kubeconfig: '/srv/kube/lab.yaml', proxyPort, allow: ['create configmap ...'], fileRoots,
  });
  const { env: checkEnv } = checkWorld({
    kubernetes: [entry('inner-first', 18121, [inner, outer]), entry('outer-first', 18122, [outer, inner]), entry('outer-only', 18123, [outer])],
  });
  for (const name of ['inner-first', 'outer-first']) {
    const r = await check(['kube', name, 'create', 'configmap', 'x', `--from-file=${path.join(inner, 'conf.txt')}`], checkEnv);
    assert.deepEqual(r, { code: 0, stdout: 'ALLOWED by rule: create configmap ...\n', stderr: '' }, name);
  }
  const r = await check(['kube', 'outer-only', 'create', 'configmap', 'x', `--from-file=${path.join(inner, 'conf.txt')}`], checkEnv);
  assert.deepEqual(r, { code: 1, stdout: 'DENIED: --from-file is refused: .kube looks like a file that holds secrets\n', stderr: '' });
});
