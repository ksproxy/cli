import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { PassThrough } from 'node:stream';
import { main, takeProject } from '../src/cli/cli.js';
import { appendAudit } from '../src/log/audit.js';
import { PROJECT_KEY, PROJECT_RULE } from '../src/inventory/paths.js';
import { SECRETS_USAGE } from '../src/secrets/secrets-cli.js';
import { writeSession } from '../src/server/session.js';
import { sampleInventory } from '../src/inventory/inventory.js';
import { fakeProcess, fakeSsh } from './start-helpers.js';
import { tempDir } from './temp.js';

const CONFIG_KEY = ['KSPROXY', 'CONFIG', 'DIR'].join('_');
const STATE_KEY = ['KSPROXY', 'STATE', 'DIR'].join('_');
const SSH_KEY = ['KSPROXY', 'SSH'].join('_');

const dirs = [];

after(() => {
  for (const dir of dirs) fs.rmSync(dir, { recursive: true, force: true });
});

function world() {
  const base = fs.realpathSync(tempDir('ks-pc-'));
  dirs.push(base);
  const env = { ...process.env, [CONFIG_KEY]: path.join(base, 'cfg'), [STATE_KEY]: path.join(base, 'st'), [SSH_KEY]: fakeSsh };
  delete env[PROJECT_KEY];
  return { base, env, cfg: env[CONFIG_KEY], st: env[STATE_KEY] };
}

async function cli(args, env, host = {}) {
  const proc = fakeProcess();
  const code = await main(args, env, { process: proc, ...host });
  return { code, stdout: proc.stdout.text, stderr: proc.stderr.text };
}

function writeInventory(file, inventory) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, JSON.stringify(inventory));
}

const inventoryOf = (name) => ({ ssh: [{ name, host: `${name}.example.com`, allow: ['uptime'] }] });

function liveSessionOf(dir, startedAt, names) {
  const sockets = path.join(path.dirname(dir), 's');
  writeSession(dir, {
    version: 1,
    pid: process.pid,
    startedAt,
    targets: names.map((name) => ({
      kind: 'ssh', name, host: 'h', socket: path.join(sockets, `ssh-${name}`), allow: [], state: 'up',
    })),
  });
  fs.mkdirSync(sockets, { recursive: true });
  for (const name of names) fs.writeFileSync(path.join(sockets, `ssh-${name}`), '');
}

const callEntry = (command) => ({
  event: 'call', tool: 'ssh_exec', kind: 'ssh', target: 'web1', command, decision: 'allowed', rule: command, exitCode: 0,
});

function writeLog(dir, entries) {
  fs.mkdirSync(dir, { recursive: true });
  for (const entry of entries) appendAudit(path.join(dir, 'audit.log'), entry);
}

test('takeProject takes the flag in both spellings, anywhere, and leaves the other words', () => {
  assert.deepEqual(takeProject([]), { project: null, rest: [] });
  assert.deepEqual(takeProject(['--all', '--project', 'shop', '-v']), { project: 'shop', rest: ['--all', '-v'] });
  assert.deepEqual(takeProject(['--project=shop', '--all']), { project: 'shop', rest: ['--all'] });
  assert.deepEqual(takeProject(['--project=a_b-1']), { project: 'a_b-1', rest: [] });
});

test('takeProject refuses a flag given twice, without a value, or with a bad name', () => {
  assert.deepEqual(takeProject(['--project', 'a', '--project=b']), { error: '--project given twice' });
  assert.deepEqual(takeProject(['--project=a', '--project', 'b']), { error: '--project given twice' });
  assert.deepEqual(takeProject(['--project']), { error: '--project needs a project name' });
  assert.deepEqual(takeProject(['--project=']), { error: '--project needs a project name' });
  assert.deepEqual(takeProject(['--project', '']), { error: '--project needs a project name' });
  for (const bad of ['Shop', '-a', 'a'.repeat(25), 'a/b', '--all']) {
    assert.deepEqual(takeProject(['--project', bad]), { error: PROJECT_RULE }, bad);
  }
});

test('takeProject for check only looks before the kind', () => {
  const beforeKind = { beforeKind: true };
  assert.deepEqual(takeProject(['--project', 'shop', 'ssh', 'web1', 'uptime'], beforeKind), { project: 'shop', rest: ['ssh', 'web1', 'uptime'] });
  assert.deepEqual(takeProject(['--project=shop', 'ssh', 'web1', 'uptime'], beforeKind), { project: 'shop', rest: ['ssh', 'web1', 'uptime'] });
  assert.deepEqual(takeProject(['ssh', 'web1', 'grep', '--project', 'x'], beforeKind), { project: null, rest: ['ssh', 'web1', 'grep', '--project', 'x'] });
  assert.deepEqual(takeProject(['ssh', 'web1', 'grep', '--project=Bad'], beforeKind), { project: null, rest: ['ssh', 'web1', 'grep', '--project=Bad'] });
  assert.deepEqual(takeProject(['--project', 'a', '--project', 'b', 'ssh'], beforeKind), { error: '--project given twice' });
});

const ALL_ONLY = '--all-projects works only with start, doctor, validate, portforward, expose, mcp and mcp-template';
const ALL_TOGETHER = '--all-projects and --project cannot be given together';
const ALL_TWICE = '--all-projects given twice';
const everyProject = (rest) => ({
  allProjects: true, project: null, projects: [], rest,
});

test('takeProject with allProjects takes --all-projects, anywhere, and leaves the other words', () => {
  assert.deepEqual(takeProject(['--all-projects'], { allProjects: true }), everyProject([]));
  assert.deepEqual(takeProject(['--all', '--all-projects', '-v'], { allProjects: true }), everyProject(['--all', '-v']));
  assert.deepEqual(takeProject(['web1', '--all-projects'], { allProjects: true, list: true, env: world().env }), everyProject(['web1']));
  // Only the exact word is the flag: any other one is left for the command.
  for (const word of ['--all-project', '--all-projects=shop', '--all-projects=', '-all-projects', 'all-projects']) {
    assert.deepEqual(takeProject([word], { allProjects: true }), { project: null, rest: [word] }, word);
  }
  // Where --project needs its value the word is a project name that breaks the rule, as --all is.
  assert.deepEqual(takeProject(['--project', '--all-projects'], { allProjects: true }), { error: PROJECT_RULE });
});

test('takeProject with allProjects gives the result of before when the flag is not there, without the key allProjects', () => {
  assert.deepEqual(takeProject([], { allProjects: true }), { project: null, rest: [] });
  assert.deepEqual(takeProject(['--project', 'shop', '-v'], { allProjects: true }), { project: 'shop', rest: ['-v'] });
  assert.deepEqual(takeProject(['--project=shop,ops'], { allProjects: true, list: true }), {
    project: 'shop', projects: ['shop', 'ops'], rest: [],
  });
  assert.deepEqual(takeProject(['--project', 'default'], { allProjects: true, named: true }), { project: null, rest: [], named: true });
});

test('takeProject refuses --all-projects with --project, in both orders and spellings, and given twice', () => {
  const take = (args) => takeProject(args, { allProjects: true, list: true });
  for (const project of [['--project', 'shop'], ['--project=shop'], ['--project', 'shop,ops'], ['--project=default']]) {
    assert.deepEqual(take(['--all-projects', ...project]), { error: ALL_TOGETHER }, project.join(' '));
    assert.deepEqual(take([...project, '--all-projects']), { error: ALL_TOGETHER }, project.join(' '));
    assert.deepEqual(take([...project, '-v', '--all-projects', '--all']), { error: ALL_TOGETHER }, project.join(' '));
  }
  assert.deepEqual(take(['--all-projects', '--project']), { error: ALL_TOGETHER }, 'a --project without its value');
  assert.deepEqual(take(['--all-projects', '--all-projects']), { error: ALL_TWICE });
  assert.deepEqual(take(['--all-projects', '--all', '--all-projects', '--project', 'shop']), { error: ALL_TWICE });
});

test('takeProject without allProjects refuses the flag, also beside --project and given twice', () => {
  for (const args of [
    ['--all-projects'], ['-v', '--all-projects'], ['--all-projects', '--project', 'shop'], ['--project', 'shop', '--all-projects'],
    ['--all-projects', '--all-projects'],
  ]) {
    assert.deepEqual(takeProject(args), { error: ALL_ONLY }, args.join(' '));
    assert.deepEqual(takeProject(args, { named: true, list: true, env: world().env }), { error: ALL_ONLY }, args.join(' '));
  }
});

test('takeProject for check refuses --all-projects before the kind and leaves it in the command after the kind', () => {
  const beforeKind = { beforeKind: true };
  assert.deepEqual(takeProject(['--all-projects', 'ssh', 'web1', 'uptime'], beforeKind), { error: ALL_ONLY });
  assert.deepEqual(takeProject(['--project', 'shop', '--all-projects', 'ssh', 'web1', 'uptime'], beforeKind), { error: ALL_ONLY });
  for (const rest of [
    ['ssh', 'web1', 'grep', '--all-projects', 'x'],
    ['ssh', '--all-projects', 'web1'],
    ['ssh', 'web1', 'x', '--all-projects', '--all-projects', '--project', 'a'],
  ]) {
    assert.deepEqual(takeProject(rest, beforeKind), { project: null, rest });
    assert.deepEqual(takeProject(['--project', 'shop', ...rest], beforeKind), { project: 'shop', rest });
    assert.deepEqual(takeProject(rest, { ...beforeKind, allProjects: true }), { project: null, rest });
  }
});

test('an inherited project variable changes nothing in what takeProject gives for --all-projects', () => {
  for (const inherited of ['ops', 'default', 'Bad Name']) {
    const { env } = world();
    env[PROJECT_KEY] = inherited;
    const before = { ...env };
    assert.deepEqual(takeProject(['--all-projects', '-v'], { allProjects: true, list: true, env }), everyProject(['-v']), inherited);
    assert.deepEqual(env, before, 'the environment of the caller is not changed');
  }
});

test('--all-projects is a usage error for every command that does not take it, before anything is read', async () => {
  for (const inherited of [undefined, 'ops', 'Bad Name']) {
    const { env } = world();
    if (inherited !== undefined) env[PROJECT_KEY] = inherited;
    for (const args of [
      ['init', '--all-projects'],
      ['status', '--all-projects'],
      ['status', '--all-projects', '--project', 'shop'],
      ['status', '--project', 'shop', '--all-projects'],
      ['list', '--all-projects'],
      ['list', 'ssh', '--all-projects'],
      ['log', '-n', '5', '--all-projects'],
      ['reconnect', '--all-projects', 'web1'],
      ['reconnect', 'web1', '--all-projects'],
      ['check', '--all-projects', 'ssh', 'web1', 'uptime'],
    ]) {
      const r = await cli(args, env);
      assert.equal(r.code, 2, args.join(' '));
      assert.ok(r.stderr.startsWith(`${ALL_ONLY}\nUsage: ksproxy <command>`), r.stderr);
      assert.equal(r.stdout, '');
    }
    // token and secrets take no project flag at all: they answer as for any word they do not know. The store of this
    // test throws on any use, so no keychain program can start.
    const vault = new Proxy({}, { get: () => { throw new Error('the store was used'); } });
    for (const [args, message] of [
      [['token', '--all-projects'], 'usage: ksproxy token [revoke]; the token serves every project, so it takes no --project'],
      [['secrets', '--all-projects'], SECRETS_USAGE],
    ]) {
      const r = await cli(args, env, { vault });
      assert.equal(r.code, 2, args.join(' '));
      assert.ok(r.stderr.startsWith(`${message}\nUsage: ksproxy <command>`), r.stderr);
    }
    assert.ok(!fs.existsSync(env[CONFIG_KEY]) && !fs.existsSync(env[STATE_KEY]), 'nothing was read or written');
  }
});

// start and doctor with --all-projects, each with the words that let it run without a terminal.
const EVERY = [['start', '--all-projects', '--all'], ['doctor', '--all-projects']];

test('start and doctor with --all-projects: a wrong line of arguments is the usage error of several projects, before anything is read', async () => {
  const { env } = world();
  const ofOne = (flag) => `--${flag} names targets of one project; use it with a single --project`;
  const cases = [
    [['start', '--all-projects', '--ssh', 'web1'], ofOne('ssh')],
    [['start', '--kube=lab', '--all', '--all-projects'], ofOne('kube')],
    [['doctor', '--all-projects', '--local', 'infra'], ofOne('local')],
    [['doctor', '--all-projects', 'web1'], 'target names belong to one project; use them with a single --project'],
    [['start', '--all-projects', 'web1'], 'unknown option for start: "web1"'],
    [['start', '--all-projects', '--project', 'shop'], ALL_TOGETHER],
    [['doctor', '--project=shop', '--all-projects'], ALL_TOGETHER],
    [['start', '--all-projects', '--all-projects'], ALL_TWICE],
    [['start', '--all-project', '--all'], 'unknown option for start: "--all-project"'],
    [['doctor', '--all-projects=shop'], 'unknown option for doctor: "--all-projects=shop"'],
  ];
  for (const [args, message] of cases) {
    const r = await cli(args, env);
    assert.equal(r.code, 2, args.join(' '));
    assert.ok(r.stderr.startsWith(`${message}\nUsage: ksproxy <command>`), r.stderr);
    assert.equal(r.stdout, '');
  }
  assert.ok(!fs.existsSync(env[CONFIG_KEY]) && !fs.existsSync(env[STATE_KEY]), 'nothing was read or written');
});

// Runs mcp with these arguments on streams of its own: it gets the lines given, and then the end of its input. exited is
// the code that main gave process.exit, if it did.
async function mcp(args, env, lines = []) {
  const proc = fakeProcess({ stdin: new PassThrough(), stdout: new PassThrough() });
  let written = '';
  proc.stdout.on('data', (chunk) => { written += chunk; });
  proc.exit = (code) => { proc.exited = code; };
  proc.stdin.end(lines.map((line) => `${JSON.stringify(line)}\n`).join(''));
  const code = await main(['mcp', ...args], env, { process: proc });
  return {
    code, exited: proc.exited, stderr: proc.stderr.text, answers: written.split('\n').filter(Boolean).map((line) => JSON.parse(line)),
  };
}
const LIST_TARGETS = {
  jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name: 'list_targets' },
};

test('mcp --all-projects serves every running project, ends the process itself, and an inherited project chooses nothing', async () => {
  for (const inherited of [undefined, 'ops', 'Bad Name']) {
    const { env, st } = world();
    if (inherited !== undefined) env[PROJECT_KEY] = inherited;
    liveSessionOf(path.join(st, 'session'), '2026-12-13T08:00:00.000Z', ['web0']);
    liveSessionOf(path.join(st, 'p', 'shop', 'session'), '2026-12-13T09:00:00.000Z', ['web1']);
    // Words that mcp does not know are ignored, as before.
    for (const args of [['--all-projects'], ['-v', '--all-projects', 'word', '--al', '-all', 'all-projects', '--ALL']]) {
      const r = await mcp(args, env, [LIST_TARGETS]);
      assert.deepEqual([r.code, r.exited, r.stderr], [0, 0, ''], args.join(' '));
      assert.deepEqual(JSON.parse(r.answers[0].result.content[0].text).targets.map((target) => target.name), ['default/web0', 'shop/web1']);
    }
  }
});

test('mcp without the flag serves one project as before, and ends the process itself', async () => {
  const { env, st } = world();
  liveSessionOf(path.join(st, 'session'), '2026-12-13T08:00:00.000Z', ['web0']);
  liveSessionOf(path.join(st, 'p', 'shop', 'session'), '2026-12-13T09:00:00.000Z', ['web1']);
  for (const [args, names] of [[[], ['web0']], [['--project', 'shop'], ['web1']], [['--project=default', '-v', 'word', '--al', 'all-projects'], ['web0']]]) {
    const r = await mcp(args, env, [LIST_TARGETS]);
    assert.deepEqual([r.code, r.exited, r.stderr], [0, 0, ''], args.join(' '));
    assert.deepEqual(JSON.parse(r.answers[0].result.content[0].text).targets.map((target) => target.name), names);
  }
});

test('mcp refuses a word that starts with --all and is not the flag, with the flag or without it, and the flag beside --project', async () => {
  const { env } = world();
  const near = (word) => `unknown option: "${word}"; did you mean --all-projects?`;
  for (const [args, message] of [
    [['--all-project'], near('--all-project')],
    [['--all'], near('--all')],
    [['--all-projects=shop'], near('--all-projects=shop')],
    [['--allprojects', '--all'], near('--allprojects')],
    [['-v', '--all-projects', '--all-project'], near('--all-project')],
    [['--project', 'shop', '--all-project'], near('--all-project')],
    [['--all-projects', '--project', 'shop'], ALL_TOGETHER],
    [['--project=default', '--all-projects'], ALL_TOGETHER],
    [['--all-projects', '--all-projects'], ALL_TWICE],
  ]) {
    const r = await mcp(args, env, [LIST_TARGETS]);
    assert.deepEqual([r.code, r.exited, r.answers], [2, undefined, []], args.join(' '));
    assert.ok(r.stderr.startsWith(`${message}\nUsage: ksproxy <command>`), r.stderr);
  }
  assert.ok(!fs.existsSync(env[CONFIG_KEY]) && !fs.existsSync(env[STATE_KEY]), 'nothing was read or written');
});

test('start and doctor with --all-projects and no inventory file say so, exit 1; an old projects/default.json is none', async () => {
  const { env, cfg, st } = world();
  const none = { code: 1, stdout: '', stderr: 'no inventory; run ksproxy init to write one\n' };
  for (const args of EVERY) assert.deepEqual(await cli(args, env), none, args.join(' '));
  writeInventory(path.join(cfg, 'projects', 'default.json'), inventoryOf('old'));
  for (const args of EVERY) assert.deepEqual(await cli(args, env), none, args.join(' '));
  assert.equal(fs.existsSync(st), false, 'nothing was made');
});

test('start and doctor with --all-projects and a projects folder that cannot be read say so, exit 1, also with a default inventory', { skip: process.getuid?.() === 0 }, async () => {
  const { env, cfg, st } = world();
  const folder = path.join(cfg, 'projects');
  writeInventory(path.join(folder, 'shop.json'), inventoryOf('web1'));
  fs.chmodSync(folder, 0o000);
  try {
    for (const withDefault of [false, true]) {
      if (withDefault) writeInventory(path.join(cfg, 'inventory.json'), inventoryOf('web0'));
      for (const args of EVERY) {
        const r = await cli(args, env);
        assert.equal(r.code, 1, args.join(' '));
        assert.ok(r.stderr.startsWith(`could not read the folder "${folder}": EACCES`), r.stderr);
        assert.equal(r.stderr.indexOf('\n'), r.stderr.length - 1, 'one line');
        assert.equal(r.stdout, '');
      }
    }
    assert.equal(fs.existsSync(st), false, 'nothing was made');
  } finally {
    fs.chmodSync(folder, 0o700);
  }
});

test('check gives --all-projects after the kind to the rules of the target, unchanged', async () => {
  const { env, cfg } = world();
  writeInventory(path.join(cfg, 'inventory.json'), { ssh: [{ name: 'web1', host: 'h', allow: ['grep --all-projects x'] }] });
  let r = await cli(['check', 'ssh', 'web1', 'grep', '--all-projects', 'x'], env);
  assert.deepEqual([r.code, r.stdout, r.stderr], [0, 'ALLOWED by rule: grep --all-projects x\n', '']);
  r = await cli(['check', 'ssh', 'web1', 'grep', 'x'], env);
  assert.equal(r.code, 1);
});

test('init --project writes the sample into the project folder and says how to start it', async () => {
  const { env, cfg } = world();
  const file = path.join(cfg, 'projects', 'shop.json');
  const first = await cli(['init', '--project', 'shop'], env);
  assert.equal(first.code, 0);
  assert.equal(first.stdout, `wrote "${file}"; edit it, then run: ksproxy start --project shop\n`);
  assert.deepEqual(JSON.parse(fs.readFileSync(file, 'utf8')), sampleInventory());
  assert.equal(fs.statSync(file).mode & 0o777, 0o600);
  assert.equal(fs.statSync(path.join(cfg, 'projects')).mode & 0o777, 0o700);
  assert.ok(!fs.existsSync(path.join(cfg, 'inventory.json')));
  fs.writeFileSync(file, '{"ssh":[]}');
  const second = await cli(['init', '--project=shop'], env);
  assert.equal(second.code, 0);
  assert.equal(second.stdout, `already exists: "${file}"\n`);
  assert.equal(fs.readFileSync(file, 'utf8'), '{"ssh":[]}');
});

test('init without a project still writes inventory.json', async () => {
  const { env, cfg } = world();
  const r = await cli(['init'], env);
  assert.equal(r.stdout, `wrote "${path.join(cfg, 'inventory.json')}"; edit it, then run: ksproxy start\n`);
  assert.ok(!fs.existsSync(path.join(cfg, 'projects')));
});

test('a bad project flag is a usage error with the rule, for every command, before anything is read', async () => {
  const { env } = world();
  const cases = [
    [['init', '--project', 'Shop'], PROJECT_RULE],
    [['start', '--all', '--project=Shop'], PROJECT_RULE],
    [['status', '--project', 'x'.repeat(25)], PROJECT_RULE],
    [['log', '--project', 'a/b'], PROJECT_RULE],
    [['check', '--project', 'Shop', 'ssh', 'web1', 'uptime'], PROJECT_RULE],
    [['mcp', '--project', '-x'], PROJECT_RULE],
    [['status', '--project'], '--project needs a project name'],
    [['log', '--project', 'a', '--project', 'b'], '--project given twice'],
    [['check', '--project=a', '--project=b', 'ssh', 'web1', 'uptime'], '--project given twice'],
  ];
  for (const [args, message] of cases) {
    const r = await cli(args, env);
    assert.equal(r.code, 2, args.join(' '));
    assert.ok(r.stderr.startsWith(`${message}\nUsage: ksproxy <command>`), r.stderr);
    assert.equal(r.stdout, '');
  }
  assert.ok(!fs.existsSync(env[CONFIG_KEY]) && !fs.existsSync(env[STATE_KEY]), 'nothing was read or written');
});

test('both spellings of the flag give the same result for log', async () => {
  const { env, st } = world();
  writeLog(path.join(st, 'p', 'shop', 'logs'), [callEntry('df-shop')]);
  const a = await cli(['log', '--project', 'shop'], env);
  const b = await cli(['log', '--project=shop'], env);
  assert.equal(a.code, 0);
  assert.deepEqual(a, b);
  assert.match(a.stdout, /df-shop/);
});

test('a missing project file names the file and the init command', async () => {
  const { env, cfg } = world();
  const r = await cli(['check', '--project', 'nope', 'ssh', 'web1', 'uptime'], env);
  assert.equal(r.code, 2);
  assert.equal(r.stderr, `inventory not found: "${path.join(cfg, 'projects', 'nope.json')}"; run ksproxy init --project nope to write one\n`);
  const plain = await cli(['check', 'ssh', 'web1', 'uptime'], env);
  assert.equal(plain.stderr, `inventory not found: "${path.join(cfg, 'inventory.json')}"; run ksproxy init to write one\n`);
});

test('start --project with no project file names the file and the init command of that project', async () => {
  const { env, cfg, st } = world();
  const r = await cli(['start', '--project', 'nope', '--all'], env);
  assert.equal(r.code, 1);
  assert.ok(r.stderr.includes(`inventory not found: "${path.join(cfg, 'projects', 'nope.json')}"; run ksproxy init --project nope to write one`), r.stderr);
  assert.equal(fs.existsSync(path.join(st, 'p', 'nope')), false, 'nothing is made for a project that has no file');
});

test('check --project reads the project file; a flag after the kind is part of the command', async () => {
  const { env, cfg } = world();
  writeInventory(path.join(cfg, 'projects', 'shop.json'), inventoryOf('web1'));
  writeInventory(path.join(cfg, 'inventory.json'), { ssh: [{ name: 'web1', host: 'h', allow: ['grep --project x'] }] });
  let r = await cli(['check', '--project', 'shop', 'ssh', 'web1', 'uptime'], env);
  assert.equal(r.code, 0);
  assert.equal(r.stdout, 'ALLOWED by rule: uptime\n');
  r = await cli(['check', '--project=shop', 'ssh', 'web1', 'uptime'], env);
  assert.equal(r.stdout, 'ALLOWED by rule: uptime\n');
  r = await cli(['check', 'ssh', 'web1', 'grep', '--project', 'x'], env);
  assert.equal(r.code, 0);
  assert.equal(r.stdout, 'ALLOWED by rule: grep --project x\n');
  r = await cli(['check', 'ssh', 'web1', 'uptime'], env);
  assert.equal(r.code, 1);
});

test('log --project reads that project\'s log folder only', async () => {
  const { env, st } = world();
  writeLog(path.join(st, 'logs'), [callEntry('df-default')]);
  writeLog(path.join(st, 'p', 'shop', 'logs'), [callEntry('df-shop')]);
  writeLog(path.join(st, 'p', 'ops', 'logs'), [callEntry('df-ops')]);
  let r = await cli(['log', '--project', 'shop'], env);
  assert.match(r.stdout, /df-shop/);
  assert.doesNotMatch(r.stdout, /df-default|df-ops/);
  r = await cli(['log'], env);
  assert.match(r.stdout, /df-default/);
  assert.doesNotMatch(r.stdout, /df-shop|df-ops/);
  r = await cli(['log', '--project', 'none'], env);
  assert.equal(r.stdout, 'no log yet\n');
});

test('status without a session says how to start, for the default and for a project', async () => {
  const { env } = world();
  let r = await cli(['status'], env);
  assert.equal(r.code, 1);
  assert.equal(r.stdout, 'no session is running; run ksproxy start to open one\n');
  r = await cli(['status', '--project', 'shop'], env);
  assert.equal(r.code, 1);
  assert.equal(r.stdout, 'no session is running; run ksproxy start --project shop to open one\n');
});

test('status lists the default first, then each live project in name order', async () => {
  const { env, st } = world();
  liveSessionOf(path.join(st, 'p', 'shop', 'session'), '2026-11-20T00:00:02.000Z', ['web2']);
  liveSessionOf(path.join(st, 'session'), '2026-11-20T00:00:00.000Z', ['web0']);
  liveSessionOf(path.join(st, 'p', 'ops', 'session'), '2026-11-20T00:00:01.000Z', ['web1', 'web3']);
  writeSession(path.join(st, 'p', 'gone', 'session'), { version: 1, pid: 2 ** 22 + 12345, startedAt: 'old', targets: [] });
  writeSession(path.join(st, 'p', 'odd', 'session'), {
    version: 1, pid: process.pid, startedAt: 'odd', targets: 'no',
  });
  fs.mkdirSync(path.join(st, 'p', 'Bad Name', 'session'), { recursive: true });
  const { pid } = process;
  const r = await cli(['status'], env);
  assert.equal(r.code, 0);
  assert.equal(r.stdout, [
    `session pid ${pid}, started 2026-11-20T00:00:00.000Z`,
    '  up    ssh   web0',
    `project ops: session pid ${pid}, started 2026-11-20T00:00:01.000Z`,
    '  up    ssh   web1',
    '  up    ssh   web3',
    `project shop: session pid ${pid}, started 2026-11-20T00:00:02.000Z`,
    '  up    ssh   web2',
    '',
  ].join('\n'));
});

test('status with only projects live lists them without a default block', async () => {
  const { env, st } = world();
  liveSessionOf(path.join(st, 'p', 'shop', 'session'), 's', ['web2']);
  fs.writeFileSync(path.join(st, 'p', 'file'), '');
  const r = await cli(['status'], env);
  assert.equal(r.code, 0);
  assert.equal(r.stdout, `project shop: session pid ${process.pid}, started s\n  up    ssh   web2\n`);
});

test('status exits 1 when any listed target is not up, and shows each session\'s last call', async () => {
  const { env, st } = world();
  liveSessionOf(path.join(st, 'session'), 'd', ['web0']);
  liveSessionOf(path.join(st, 'p', 'shop', 'session'), 's', ['web2']);
  fs.rmSync(path.join(st, 'p', 'shop', 's', 'ssh-web2'));
  writeLog(path.join(st, 'p', 'shop', 'logs'), [
    { event: 'session_start' },
    {
      event: 'call', tool: 'ssh_exec', target: 'web2', command: 'uptime', decision: 'allowed', exitCode: 0,
    },
  ]);
  const r = await cli(['status'], env);
  assert.equal(r.code, 1);
  const lines = r.stdout.trim().split('\n');
  assert.equal(lines.length, 5);
  assert.equal(lines[1], '  up    ssh   web0');
  assert.equal(lines[2], `project shop: session pid ${process.pid}, started s`);
  assert.equal(lines[3], '  down  ssh   web2');
  assert.match(lines[4], /^ {2}last call \d\d:\d\d:\d\d · 1 call this session$/);
});

test('status never follows a link under p, and a session file that is malformed or cannot be read is left out without stopping the list', async () => {
  const { base, env, st } = world();
  // A live session outside the state folder, reached only through a planted link p/linked.
  const outside = path.join(base, 'outside');
  liveSessionOf(path.join(outside, 'session'), 'OUTSIDE-FILE', ['webx']);
  fs.mkdirSync(path.join(st, 'p'), { recursive: true });
  fs.symlinkSync(outside, path.join(st, 'p', 'linked'));
  // A target that is not an object, and a cluster whose recorded state is not a text while its port answers.
  const server = net.createServer();
  await new Promise((resolve) => { server.listen(0, '127.0.0.1', resolve); });
  try {
    writeSession(path.join(st, 'p', 'aa', 'session'), { version: 1, pid: process.pid, startedAt: 'a', targets: [null] });
    writeSession(path.join(st, 'p', 'bb', 'session'), {
      version: 1, pid: process.pid, startedAt: 'b', targets: [{ kind: 'kubernetes', name: 'k', proxyPort: server.address().port, state: 5 }],
    });
    // A session file that cannot be read: a folder in its place.
    fs.mkdirSync(path.join(st, 'p', 'cc', 'session', 'session.json'), { recursive: true });
    liveSessionOf(path.join(st, 'p', 'zz', 'session'), 'z', ['web2']);
    let r = await cli(['status'], env);
    assert.equal(r.code, 0);
    assert.equal(r.stdout, `project zz: session pid ${process.pid}, started z\n  up    ssh   web2\n`);
    for (const name of ['linked', 'aa', 'bb', 'cc']) {
      r = await cli(['status', '--project', name], env);
      assert.equal(r.code, 1, name);
      assert.equal(r.stdout, `no session is running; run ksproxy start --project ${name} to open one\n`, name);
    }
  } finally {
    await new Promise((resolve) => { server.close(resolve); });
  }
});

test('status --project shows that project only, under its header line', async () => {
  const { env, st } = world();
  liveSessionOf(path.join(st, 'session'), 'd', ['web0']);
  liveSessionOf(path.join(st, 'p', 'shop', 'session'), 's', ['web2']);
  liveSessionOf(path.join(st, 'p', 'ops', 'session'), 'o', ['web1']);
  const r = await cli(['status', '--project', 'shop'], env);
  assert.equal(r.code, 0);
  assert.equal(r.stdout, `project shop: session pid ${process.pid}, started s\n  up    ssh   web2\n`);
  const none = await cli(['status', '--project', 'other'], env);
  assert.equal(none.code, 1);
  assert.equal(none.stdout, 'no session is running; run ksproxy start --project other to open one\n');
});

async function mcpListTargets(env) {
  const proc = fakeProcess();
  const stdin = new PassThrough();
  const stdout = new PassThrough();
  let written = '';
  stdout.on('data', (c) => { written += c; });
  proc.stdin = stdin;
  proc.stdout = stdout;
  proc.exit = () => {};
  const done = main(['mcp'], env, { process: proc });
  stdin.write(`${JSON.stringify({
    jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name: 'list_targets', arguments: {} },
  })}\n`);
  stdin.end();
  assert.equal(await done, 0);
  return written;
}

test('an inherited project variable never chooses a project, for any command or path through main', async () => {
  for (const inherited of ['ops', 'Bad Name']) {
    const { env, cfg, st } = world();
    env[PROJECT_KEY] = inherited;
    writeInventory(path.join(cfg, 'inventory.json'), inventoryOf('web1'));
    writeInventory(path.join(cfg, 'projects', 'ops.json'), inventoryOf('other'));
    liveSessionOf(path.join(st, 'session'), 'd', ['web0']);
    liveSessionOf(path.join(st, 'p', 'ops', 'session'), 'o', ['webops']);
    writeLog(path.join(st, 'logs'), [callEntry('df-default')]);
    writeLog(path.join(st, 'p', 'ops', 'logs'), [callEntry('df-ops')]);

    let r = await cli(['log'], env);
    assert.match(r.stdout, /df-default/, inherited);
    assert.doesNotMatch(r.stdout, /df-ops/, inherited);

    r = await cli(['status'], env);
    assert.match(r.stdout, /^session pid \d+, started d\n {2}up {4}ssh {3}web0\n/, inherited);

    r = await cli(['check', 'ssh', 'web1', 'uptime'], env);
    assert.equal(r.stdout, 'ALLOWED by rule: uptime\n', inherited);
    r = await cli(['check', 'ssh', 'other', 'uptime'], env);
    assert.equal(r.code, 2, inherited);

    const fresh = world();
    fresh.env[PROJECT_KEY] = inherited;
    r = await cli(['init'], fresh.env);
    assert.equal(r.stdout, `wrote "${path.join(fresh.cfg, 'inventory.json')}"; edit it, then run: ksproxy start\n`, inherited);

    const exits = [[['--help'], 0], [['-h'], 0], [[], 0], [['--version'], 0], [['frobnicate'], 2], [['log', '-n', '0'], 2], [['start', '--bogus'], 2]];
    for (const [args, code] of exits) {
      r = await cli(args, env);
      assert.equal(r.code, code, args.join(' '));
    }

    const written = await mcpListTargets(env);
    assert.match(written, /web0/, inherited);
    assert.doesNotMatch(written, /webops/, inherited);
  }
});

test('the flag chooses the project even when the caller already has a different one in its environment', async () => {
  const { env, cfg } = world();
  env[PROJECT_KEY] = 'ops';
  writeInventory(path.join(cfg, 'projects', 'shop.json'), inventoryOf('web1'));
  writeInventory(path.join(cfg, 'projects', 'ops.json'), inventoryOf('other'));
  const r = await cli(['check', '--project', 'shop', 'ssh', 'web1', 'uptime'], env);
  assert.equal(r.stdout, 'ALLOWED by rule: uptime\n');
});

test('an old project named default makes --project default a usage error, whichever file or folder it is', async () => {
  for (const [where, make] of [
    ['cfg', (w) => writeInventory(path.join(w.cfg, 'projects', 'default.json'), inventoryOf('old'))],
    ['st', (w) => fs.mkdirSync(path.join(w.st, 'p', 'default'), { recursive: true })],
  ]) {
    const w = world();
    make(w);
    const path1 = where === 'cfg' ? path.join(w.cfg, 'projects', 'default.json') : path.join(w.st, 'p', 'default');
    const message = `--project default now means inventory.json, but an old project named "default" is still here: "${path1}"; rename it, for example to "default-old", and update your agent entries`;
    for (const args of [['status', '--project', 'default'], ['start', '--project=default,shop'], ['mcp', '--project', 'default'], ['check', '--project', 'default', 'ssh', 'web1', 'uptime']]) {
      const result = await cli(args, w.env);
      assert.equal(result.code, 2, args.join(' '));
      assert.ok(result.stderr.startsWith(`${message}\n`), result.stderr);
    }
    // --all-projects takes the default too once there is an inventory.json: the same refusal, before anything opens.
    writeInventory(path.join(w.cfg, 'inventory.json'), inventoryOf('web1'));
    for (const args of EVERY) {
      const result = await cli(args, w.env);
      assert.equal(result.code, 2, args.join(' '));
      assert.ok(result.stderr.startsWith(`${message}\nUsage: ksproxy <command>`), result.stderr);
      assert.equal(result.stdout, '');
    }
    // Without the flag, or with another name, nothing changes.
    assert.notEqual((await cli(['status'], w.env)).code, 2);
    assert.deepEqual(takeProject(['--project', 'shop'], { env: w.env }), { project: 'shop', rest: [] });
  }
});

test('the message names the file first when both an old file and an old folder exist', () => {
  const w = world();
  writeInventory(path.join(w.cfg, 'projects', 'default.json'), inventoryOf('old'));
  fs.mkdirSync(path.join(w.st, 'p', 'default'), { recursive: true });
  const { error } = takeProject(['--project', 'default'], { env: w.env });
  assert.ok(error.includes(`is still here: "${path.join(w.cfg, 'projects', 'default.json')}"`), error);
});

test('--project default still works without an old project of that name', async () => {
  const w = world();
  assert.deepEqual(takeProject(['--project', 'default'], { env: w.env }), { project: null, rest: [] });
  assert.deepEqual(takeProject(['--project', 'default,shop'], { list: true, env: w.env }), {
    project: null, projects: [null, 'shop'], rest: [],
  });
  const result = await cli(['status', '--project', 'default'], w.env);
  assert.notEqual(result.code, 2);
});
