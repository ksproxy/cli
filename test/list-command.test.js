import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { main, takeProject } from '../src/cli/cli.js';
import { kindByKey } from '../src/kinds/index.js';
import { fakeProcess } from './start-helpers.js';
import { tempDir } from './temp.js';

const dirs = [];

after(() => {
  for (const dir of dirs) fs.rmSync(dir, { recursive: true, force: true });
});

// A valid target of a kind: its sample, with another name.
const entry = (key, name) => ({ ...kindByKey(key).sample[0], name });

function world() {
  const base = fs.realpathSync(tempDir('ks-list-'));
  dirs.push(base);
  const config = path.join(base, 'cfg');
  const env = { KSPROXY_CONFIG_DIR: config, KSPROXY_STATE_DIR: path.join(base, 'st') };
  const put = (file, value) => {
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, typeof value === 'string' ? value : JSON.stringify(value));
  };
  return {
    base, env, config, put,
    inventory: (value) => put(path.join(config, 'inventory.json'), value),
    project: (name, value) => put(path.join(config, 'projects', `${name}.json`), value),
  };
}

async function cli(args, env) {
  const proc = fakeProcess();
  const code = await main(args, env, { process: proc });
  return { code, stdout: proc.stdout.text, stderr: proc.stderr.text };
}

// The folder with every file in it: the names and the contents, to see that a command wrote nothing.
function snapshot(dir) {
  return fs.readdirSync(dir, { recursive: true }).sort().map((name) => {
    const file = path.join(dir, name);
    return fs.statSync(file).isFile() ? `${name}=${fs.readFileSync(file, 'utf8')}` : name;
  });
}

function shop(w) {
  w.inventory({ ssh: [entry('ssh', 'web1')] });
  w.project('shop', {
    mcp: [entry('mcp', 'cloudflare'), entry('mcp', 'jira')],
    postgres: [entry('postgres', 'orders-db')],
    kubernetes: [entry('kubernetes', 'lab')],
  });
  w.project('ops', { ssh: [entry('ssh', 'bastion1'), entry('ssh', 'web2')], redis: [entry('redis', 'cache')] });
}

test('list shows the default, then each project by name, each by kind in the order of the kinds', async () => {
  const w = world();
  shop(w);
  const r = await cli(['list'], w.env);
  assert.equal(r.code, 0);
  assert.equal(r.stderr, '');
  assert.equal(r.stdout, [
    'project default', '  ssh', '    web1',
    'project ops', '  ssh', '    bastion1', '    web2', '  redis', '    cache',
    'project shop', '  kubernetes', '    lab', '  postgres', '    orders-db', '  mcp', '    cloudflare', '    jira',
    '',
  ].join('\n'));
});

test('list shows the names of the targets only, never a host, a description or a secret variable', async () => {
  const w = world();
  w.inventory({
    ssh: [entry('ssh', 'web1')],
    postgres: [entry('postgres', 'orders-db')],
    http: [entry('http', 'grafana')],
    mcp: [entry('mcp', 'jira')],
  });
  const r = await cli(['list'], w.env);
  for (const word of [
    'web1.example.com', 'production web box', 'db.internal', 'SHOP_DB_PASSWORD', 'agent_ro', 'GRAFANA_TOKEN', 'JIRA_TOKEN',
    'dashboards', 'allow', 'systemctl',
  ]) assert.ok(!r.stdout.includes(word), word);
  assert.equal(r.stdout, [
    'project default', '  ssh', '    web1', '  http', '    grafana', '  postgres', '    orders-db', '  mcp', '    jira', '',
  ].join('\n'));
});

test('list leaves out a default inventory that does not exist, without a message', async () => {
  const w = world();
  w.project('shop', { ssh: [entry('ssh', 'web1')] });
  const r = await cli(['list'], w.env);
  assert.deepEqual([r.code, r.stdout, r.stderr], [0, 'project shop\n  ssh\n    web1\n', '']);
});

test('list does not show projects/default.json as a second default, and skips names that are no project and files that are no json', async () => {
  const w = world();
  w.inventory({ ssh: [entry('ssh', 'web1')] });
  w.project('default', { ssh: [entry('ssh', 'old1')] });
  w.project('Bad Name', { ssh: [entry('ssh', 'bad1')] });
  w.put(path.join(w.config, 'projects', 'notes.txt'), 'hello');
  const r = await cli(['list'], w.env);
  assert.deepEqual([r.code, r.stdout, r.stderr], [0, 'project default\n  ssh\n    web1\n', '']);
});

test('list shows a project without a target as (no targets), and the default too', async () => {
  const w = world();
  w.inventory({});
  w.project('empty', { ssh: [] });
  const r = await cli(['list'], w.env);
  assert.deepEqual([r.code, r.stdout, r.stderr], [0, 'project default\n  (no targets)\nproject empty\n  (no targets)\n', '']);
});

test('list --project shows that project only, in both spellings', async () => {
  const w = world();
  shop(w);
  const want = 'project ops\n  ssh\n    bastion1\n    web2\n  redis\n    cache\n';
  for (const args of [['list', '--project', 'ops'], ['list', '--project=ops']]) {
    const r = await cli(args, w.env);
    assert.deepEqual([r.code, r.stdout, r.stderr], [0, want, '']);
  }
});

test('list --project default shows the default inventory only', async () => {
  const w = world();
  shop(w);
  for (const args of [['list', '--project', 'default'], ['list', '--project=default']]) {
    const r = await cli(args, w.env);
    assert.deepEqual([r.code, r.stdout, r.stderr], [0, 'project default\n  ssh\n    web1\n', '']);
  }
});

test('list takes the project flag before or after the kind', async () => {
  const w = world();
  shop(w);
  const a = await cli(['list', '--project', 'ops', 'ssh'], w.env);
  const b = await cli(['list', 'ssh', '--project', 'ops'], w.env);
  assert.equal(a.stdout, 'project ops\n  ssh\n    bastion1\n    web2\n');
  assert.deepEqual(b, a);
});

test('list --project refuses a list of projects, and a bad name, as the other commands do', async () => {
  const w = world();
  shop(w);
  const many = await cli(['list', '--project', 'ops,shop'], w.env);
  assert.equal(many.code, 2);
  assert.equal(many.stdout, '');
  assert.match(many.stderr, /^a list of projects works only with start, doctor, portforward and expose\nUsage: ksproxy <command>/);
  const bad = await cli(['list', '--project', 'Bad'], w.env);
  assert.equal(bad.code, 2);
  assert.match(bad.stderr, /^--project: a project name must be 1 to 24 characters/);
});

test('list --project NAME with no such file says what loadInventory says, on stderr, with exit 1', async () => {
  const w = world();
  shop(w);
  const r = await cli(['list', '--project', 'nope'], w.env);
  assert.equal(r.code, 1);
  assert.equal(r.stdout, '');
  assert.equal(r.stderr, `inventory not found: "${path.join(w.config, 'projects', 'nope.json')}"; run ksproxy init --project nope to write one\n`);
});

test('list --project default with no default inventory says what loadInventory says', async () => {
  const w = world();
  w.project('shop', { ssh: [entry('ssh', 'web1')] });
  const r = await cli(['list', '--project', 'default'], w.env);
  assert.equal(r.code, 1);
  assert.equal(r.stdout, '');
  assert.equal(r.stderr, `inventory not found: "${path.join(w.config, 'inventory.json')}"; run ksproxy init to write one\n`);
});

test('list --project NAME with a broken file says the error, on stderr, with exit 1, and no kind line', async () => {
  const w = world();
  w.project('shop', '{ not json');
  const r = await cli(['list', '--project', 'shop', 'ssh'], w.env);
  assert.equal(r.code, 1);
  assert.equal(r.stdout, '');
  assert.equal(r.stderr, `inventory "${path.join(w.config, 'projects', 'shop.json')}" is not valid JSON at line 1, column 3\n`);
});

test('list with no inventory file at all says to run init, with exit 1', async () => {
  const w = world();
  for (const args of [['list'], ['list', 'ssh']]) {
    const r = await cli(args, w.env);
    assert.deepEqual([r.code, r.stdout, r.stderr], [1, '', 'no inventory; run ksproxy init to write one\n']);
  }
  fs.mkdirSync(path.join(w.config, 'projects'), { recursive: true });
  const r = await cli(['list'], w.env);
  assert.deepEqual([r.code, r.stdout, r.stderr], [1, '', 'no inventory; run ksproxy init to write one\n']);
});

test('list with a projects entry that is a file counts as no project files', async () => {
  const w = world();
  w.inventory({ ssh: [entry('ssh', 'web1')] });
  w.put(path.join(w.config, 'projects'), 'not a folder');
  const r = await cli(['list'], w.env);
  assert.deepEqual([r.code, r.stdout, r.stderr], [0, 'project default\n  ssh\n    web1\n', '']);
});

test('list says it when the projects folder cannot be read, and still lists the default', async () => {
  const w = world();
  w.inventory({ ssh: [entry('ssh', 'web1')] });
  fs.symlinkSync('projects', path.join(w.config, 'projects'));
  const r = await cli(['list'], w.env);
  assert.equal(r.code, 1);
  assert.equal(r.stdout, 'project default\n  ssh\n    web1\n');
  assert.match(r.stderr, /^could not read the folder ".*projects": /);
});

test('list with only an unreadable projects folder says that, and not that there is no inventory', async () => {
  const w = world();
  fs.mkdirSync(w.config, { recursive: true });
  fs.symlinkSync('projects', path.join(w.config, 'projects'));
  const r = await cli(['list'], w.env);
  assert.equal(r.code, 1);
  assert.equal(r.stdout, '');
  assert.match(r.stderr, /^could not read the folder ".*projects": [^\n]*\n$/);
});

test('list shows the good projects and one stderr line for each broken file, with exit 1', async () => {
  const w = world();
  shop(w);
  w.project('aaa', '{ not json');
  w.project('zzz', { ssh: [{ name: 'x' }] });
  const r = await cli(['list'], w.env);
  assert.equal(r.code, 1);
  assert.equal(r.stdout, [
    'project default', '  ssh', '    web1',
    'project ops', '  ssh', '    bastion1', '    web2', '  redis', '    cache',
    'project shop', '  kubernetes', '    lab', '  postgres', '    orders-db', '  mcp', '    cloudflare', '    jira',
    '',
  ].join('\n'));
  const lines = r.stderr.split('\n');
  assert.equal(lines.length, 3);
  assert.equal(lines[0], `project aaa: inventory "${path.join(w.config, 'projects', 'aaa.json')}" is not valid JSON at line 1, column 3`);
  assert.match(lines[1], /^project zzz: /);
  assert.equal(lines[2], '');
});

test('list shows a broken default inventory as one stderr line and still lists the projects', async () => {
  const w = world();
  w.inventory('[1]');
  w.project('shop', { ssh: [entry('ssh', 'web1')] });
  const r = await cli(['list'], w.env);
  assert.equal(r.code, 1);
  assert.equal(r.stdout, 'project shop\n  ssh\n    web1\n');
  assert.match(r.stderr, /^project default: inventory: top level must be an object\n$/);
});

test('list with a kind shows that kind only, by its friendly name or its short word', async () => {
  const w = world();
  shop(w);
  w.project('lab', { kubernetes: [entry('kubernetes', 'lab2')], postgres: [entry('postgres', 'pg2')] });
  for (const word of ['kubernetes', 'kube']) {
    const r = await cli(['list', word], w.env);
    assert.deepEqual([r.code, r.stdout, r.stderr], [0, 'project lab\n  kubernetes\n    lab2\nproject shop\n  kubernetes\n    lab\n', '']);
  }
  for (const word of ['postgres', 'pg']) {
    const r = await cli(['list', word], w.env);
    assert.deepEqual([r.code, r.stdout, r.stderr], [0, 'project lab\n  postgres\n    pg2\nproject shop\n  postgres\n    orders-db\n', '']);
  }
  const mcp = await cli(['list', 'mcp'], w.env);
  assert.equal(mcp.stdout, 'project shop\n  mcp\n    cloudflare\n    jira\n');
});

test('list with a kind leaves out a project that has no target of it, even an empty one', async () => {
  const w = world();
  w.inventory({});
  w.project('empty', {});
  w.project('shop', { ssh: [entry('ssh', 'web1')] });
  const r = await cli(['list', 'ssh'], w.env);
  assert.deepEqual([r.code, r.stdout, r.stderr], [0, 'project shop\n  ssh\n    web1\n', '']);
});

test('list with a kind that no project has says so, with the friendly name, and exit 0', async () => {
  const w = world();
  shop(w);
  for (const [word, name] of [['mongodb', 'mongodb'], ['mongo', 'mongodb'], ['es', 'elasticsearch'], ['sqlite', 'sqlite']]) {
    const r = await cli(['list', word], w.env);
    assert.deepEqual([r.code, r.stdout, r.stderr], [0, `no ${name} targets\n`, '']);
  }
  const one = await cli(['list', '--project', 'shop', 'ssh'], w.env);
  assert.deepEqual([one.code, one.stdout, one.stderr], [0, 'no ssh targets\n', '']);
});

test('list with a kind that no good project has, and a broken file, shows the error only', async () => {
  const w = world();
  w.inventory({ ssh: [entry('ssh', 'web1')] });
  w.project('bad', '{ not json');
  const r = await cli(['list', 'redis'], w.env);
  assert.equal(r.code, 1);
  assert.equal(r.stdout, '');
  assert.match(r.stderr, /^project bad: /);
});

test('list refuses an unknown kind, a second word and an unknown option as usage errors, with the usage text', async () => {
  const w = world();
  shop(w);
  for (const [args, text] of [
    [['list', 'db'], 'unknown kind: "db"'],
    [['list', 'ssh', 'kube'], 'list takes at most one kind'],
    [['list', 'db', 'kube'], 'list takes at most one kind'],
    [['list', '--all'], 'unknown option: "--all"'],
    [['list', 'ssh', '-v'], 'unknown option: "-v"'],
    [['list', '--project', 'ops', '--bogus', 'ssh'], 'unknown option: "--bogus"'],
  ]) {
    const r = await cli(args, w.env);
    assert.equal(r.code, 2, args.join(' '));
    assert.equal(r.stdout, '');
    assert.ok(r.stderr.startsWith(`${text}\nUsage: ksproxy <command>\n`), `${args.join(' ')}: ${r.stderr}`);
  }
});

test('list writes no file and makes no session or state folder', async () => {
  const w = world();
  shop(w);
  w.project('bad', '{ not json');
  const before = snapshot(w.base);
  for (const args of [['list'], ['list', 'ssh'], ['list', '--project', 'ops'], ['list', 'mongo'], ['list', 'db']]) await cli(args, w.env);
  assert.deepEqual(snapshot(w.base), before);
  assert.ok(!fs.existsSync(w.env.KSPROXY_STATE_DIR));
});

test('list ignores an inherited project name in the environment', async () => {
  const w = world();
  shop(w);
  const inherited = { ...w.env, [['KSPROXY', 'PROJECT'].join('_')]: 'shop' };
  const r = await cli(['list', 'ssh'], inherited);
  assert.equal(r.code, 0);
  assert.equal(r.stderr, '');
  assert.equal(r.stdout, 'project default\n  ssh\n    web1\nproject ops\n  ssh\n    bastion1\n    web2\n');
});

test('the usage text has the list line after the status line, lined up', async () => {
  const r = await cli(['--help'], {});
  const lines = r.stdout.split('\n');
  const at = lines.findIndex((line) => line.startsWith('  status '));
  assert.equal(lines[at + 1], '  list [--project NAME] [KIND]              list every target the inventory files define, by project and kind');
  assert.equal(lines[at + 1].indexOf('list every'), lines[at].indexOf('show every'));
});

test('takeProject tells no flag from default only when asked, and keeps its result as it was otherwise', () => {
  assert.deepEqual(takeProject(['--project', 'default'], { named: true }), { project: null, rest: [], named: true });
  assert.deepEqual(takeProject(['--project=shop', 'ssh'], { named: true }), { project: 'shop', rest: ['ssh'], named: true });
  assert.deepEqual(takeProject(['ssh'], { named: true }), { project: null, rest: ['ssh'], named: false });
  assert.deepEqual(takeProject(['--project', 'default']), { project: null, rest: [] });
});

test('list names a folder called x.json in projects, and still lists the good project', async () => {
  const w = world();
  w.project('shop', { ssh: [entry('ssh', 'web1')] });
  fs.mkdirSync(path.join(w.config, 'projects', 'x.json'));
  const r = await cli(['list'], w.env);
  assert.equal(r.code, 1);
  assert.equal(r.stdout, 'project shop\n  ssh\n    web1\n');
  const lines = r.stderr.split('\n');
  assert.equal(lines.length, 2);
  assert.ok(lines[0].startsWith('project x: '), lines[0]);
});

test('list shows a project file that is a link to a valid inventory file', { skip: process.platform === 'win32' }, async () => {
  const w = world();
  w.put(path.join(w.base, 'elsewhere', 'real.json'), { ssh: [entry('ssh', 'web1')] });
  fs.mkdirSync(path.join(w.config, 'projects'), { recursive: true });
  fs.symlinkSync(path.join(w.base, 'elsewhere', 'real.json'), path.join(w.config, 'projects', 'linked.json'));
  const r = await cli(['list'], w.env);
  assert.deepEqual([r.code, r.stdout, r.stderr], [0, 'project linked\n  ssh\n    web1\n', '']);
});

test('list names a project file it cannot read, and still lists the others', { skip: process.platform === 'win32' || process.getuid?.() === 0 }, async () => {
  const w = world();
  w.project('aaa', { ssh: [entry('ssh', 'web1')] });
  w.project('locked', { ssh: [entry('ssh', 'web2')] });
  const file = path.join(w.config, 'projects', 'locked.json');
  fs.chmodSync(file, 0o000);
  try {
    const r = await cli(['list'], w.env);
    assert.equal(r.code, 1);
    assert.equal(r.stdout, 'project aaa\n  ssh\n    web1\n');
    const lines = r.stderr.split('\n');
    assert.equal(lines.length, 2);
    assert.ok(lines[0].startsWith('project locked: '), lines[0]);
  } finally {
    fs.chmodSync(file, 0o600);
  }
});
