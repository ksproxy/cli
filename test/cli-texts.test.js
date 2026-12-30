import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { main } from '../src/cli/cli.js';
import { tokenPath } from '../src/server/token.js';
import { fakeProcess } from './start-helpers.js';
import { tempDir } from './temp.js';

// The errors and outputs of the commands of src/cli/cli.js and of ksproxy expose, as their exact texts: each line that
// docs/LANGUAGE.md changed, and which commands take a list of projects.

const SSH = { name: 'web1', host: 'web1.example.com', allow: ['df -h'] };

// A config and a state folder of its own; files maps a name in the config folder to the JSON of an inventory.
function setup(files = { 'inventory.json': { ssh: [SSH] } }) {
  const base = fs.realpathSync(tempDir('ks-cli-texts-'));
  const config = path.join(base, 'config');
  const state = path.join(base, 'state');
  fs.mkdirSync(path.join(config, 'projects'), { recursive: true });
  for (const [name, value] of Object.entries(files)) fs.writeFileSync(path.join(config, name), JSON.stringify(value));
  const env = { ...process.env, KSPROXY_CONFIG_DIR: config, KSPROXY_STATE_DIR: state };
  return { base, config, state, env };
}

async function run(args, env, extra = {}) {
  const proc = fakeProcess(extra);
  proc.exit = () => {};
  const code = await main(args, env, { process: proc });
  return { code, out: proc.stdout.text, err: proc.stderr.text };
}

// The first line of stderr: the usage follows it for a usage error.
const first = (result) => [result.code, result.err.split('\n')[0]];

test('only start, doctor, portforward and expose take a list of projects, and the refusal says so', async () => {
  const { env } = setup({ 'projects/aa.json': { ssh: [SSH] }, 'projects/bb.json': { ssh: [SSH] } });
  const refusal = 'a list of projects works only with start, doctor, portforward and expose';
  const taking = ['start', 'doctor', 'portforward', 'expose'];
  const others = ['validate', 'mcp', 'mcp-template', 'list', 'status', 'reconnect', 'check', 'log', 'init'];
  for (const command of others) {
    assert.deepEqual(first(await run([command, '--project', 'aa,bb'], env)), [2, refusal], command);
  }
  // A list is read: each of these goes on to a later word of its own, or to what it does with two projects.
  for (const command of taking) {
    const result = await run([command, '--project', 'aa,bb'], env);
    assert.ok(!result.err.includes('a list of projects'), `${command}: ${result.err}`);
  }
  // secrets and token take no --project at all: their usage line says so.
  for (const command of ['secrets', 'token']) {
    const result = await run([command, '--project', 'aa,bb'], env);
    assert.equal(result.code, 2, command);
    assert.match(result.err, /^usage: ksproxy /, command);
  }
});

test('a value or a word that the user typed stands in quotes', async () => {
  const { env } = setup();
  for (const [args, line] of [
    [['--project', 'aa,aa', 'start'], 'unknown command: "--project"'],
    [['start', '--project', 'aa,aa'], '--project names "aa" twice'],
    [['start', '--nope'], 'unknown option for start: "--nope"'],
    [['doctor', '--nope'], 'unknown option for doctor: "--nope"'],
    [['doctor', '--log-format', 'json'], 'unknown option for doctor: "--log-format"'],
    [['log', '--nope'], 'unknown option for log: "--nope"'],
    [['validate', 'web1'], 'unknown option for validate: "web1"'],
    [['list', '--nope'], 'unknown option: "--nope"'],
    [['mcp', '--all'], 'unknown option: "--all"; did you mean --all-projects?'],
    [['list', 'nope'], 'unknown kind: "nope"'],
    [['mcp-template'], 'no agent given; use claude, codex, gemini, cline or json'],
    [['mcp-template', 'nope'], 'unknown agent: "nope"; use claude, codex, gemini, cline or json'],
    [['mcp-template', 'claude', 'more'], 'unexpected word: "more"; use claude, codex, gemini, cline or json'],
    [['nope'], 'unknown command: "nope"'],
    [['expose', '--nope'], 'unknown option for expose: "--nope"'],
  ]) {
    assert.deepEqual(first(await run(args, env)), [2, line], args.join(' '));
  }
});

test('the old project named default: the path is quoted, and the agent entries are to be updated', async () => {
  const { env, config } = setup({ 'inventory.json': { ssh: [SSH] }, 'projects/default.json': { ssh: [SSH] } });
  const old = path.join(config, 'projects', 'default.json');
  assert.deepEqual(first(await run(['status', '--project', 'default'], env)), [2, `--project default now means inventory.json, but an old project named "default" is still here: "${old}"; rename it, for example to "default-old", and update your agent entries`]);
});

test('an option of the listener that start and doctor had is said without quotes around the command', async () => {
  const { env } = setup();
  assert.deepEqual(await run(['start', '--listen', '192.0.2.1:7443'], env), {
    code: 1, out: '', err: 'start has no --listen any more; beside it, run: ksproxy expose --all --listen HOST:PORT\n',
  });
  assert.equal((await run(['doctor', '--new-token', '--tls-cert', 'c'], env)).err, 'doctor has no --new-token any more; beside ksproxy start, run: ksproxy expose --all --listen HOST:PORT --tls-cert FILE --tls-key FILE --new-token\n');
});

test('init, list and status say what to run after ";"', async () => {
  const empty = setup({});
  const file = path.join(empty.config, 'inventory.json');
  assert.deepEqual(await run(['list'], empty.env), { code: 1, out: '', err: 'no inventory; run ksproxy init to write one\n' });
  assert.deepEqual(await run(['doctor', '--all-projects'], empty.env), { code: 1, out: '', err: 'no inventory; run ksproxy init to write one\n' });
  assert.deepEqual(await run(['init'], empty.env), { code: 0, out: `wrote "${file}"; edit it, then run: ksproxy start\n`, err: '' });
  assert.deepEqual(await run(['init'], empty.env), { code: 0, out: `already exists: "${file}"\n`, err: '' });
  assert.deepEqual(await run(['status'], empty.env), { code: 1, out: 'no session is running; run ksproxy start to open one\n', err: '' });
});

test('check warns with WARN, and says the known targets as start does', async () => {
  const { env } = setup({
    'inventory.json': {
      ssh: [{ ...SSH, allow: ['regex((a+)+b)'] }],
      portforwards: { ssh: [{ name: 'idle', host: 'db1.example.com', to: '192.0.2.5:5432' }] },
    },
  });
  const result = await run(['check', 'ssh', 'web1', 'df'], env);
  assert.equal(result.code, 1);
  assert.equal(result.err, 'WARN ssh "web1": allow[0]: this pattern can be very slow on some inputs\n'
    + 'WARN portforwards.ssh "idle": no target uses it and it has no "localPort", so it does nothing\n');
  assert.deepEqual(first(await run(['check', 'ssh', 'web2', 'df'], env)), [2, 'unknown ssh target "web2"; known ssh targets: web1']);
});

test('the token command quotes the file that cannot be read, and says how to make a token', async () => {
  const { env } = setup();
  assert.deepEqual(await run(['token'], env), { code: 0, out: 'there is no token; run ksproxy expose to make one\n', err: '' });
  const file = tokenPath(env);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, 'no record');
  assert.deepEqual(await run(['token'], env), {
    code: 1, out: '', err: `could not read "${file}": every request is refused while it cannot be read; run expose with --new-token to replace it\n`,
  });
});

test('expose says why it does not listen, with files in quotes', async () => {
  const { env, base } = setup();
  const expose = (args, extra) => run(['expose', ...args], env, extra);
  const listen = ['--all', '--listen', '127.0.0.1:7443'];
  assert.equal((await expose(listen)).err, 'a new token is shown only on a terminal; run this expose once with its output on a terminal\n');
  const none = path.join(base, 'none.pem');
  assert.match((await expose([...listen, '--tls-cert', none, '--tls-key', none])).err, new RegExp(`^--tls-cert: could not read "${none}".*\\n$`));
  const file = tokenPath(env);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, 'no record');
  assert.equal((await expose(listen)).err, `could not read "${file}"; run expose with --new-token to replace it\n`);
});

test('each entry of the list of expose that cannot be served', async () => {
  const { env } = setup();
  const listen = ['--listen', '127.0.0.1:7443'];
  for (const [word, code, line] of [
    ['default/nope', 2, 'default/nope: unknown kind: "nope"'],
    ['default/redis', 1, 'default/redis: project "default" has no redis target'],
    ['default/ssh/web2', 1, 'default/ssh/web2: project "default" has no ssh target "web2"'],
    ['other', 1, 'other: project "other" not found'],
    ['a/b/c/d', 2, 'a/b/c/d: write PROJECT, PROJECT/KIND or PROJECT/KIND/NAME'],
    [',', 2, '"": write PROJECT, PROJECT/KIND or PROJECT/KIND/NAME'],
  ]) {
    const [exit, said] = first(await run(['expose', word, ...listen], env));
    assert.deepEqual([exit, said], [code, line], word);
  }
});

test('a flag of a file without its value says that it needs a file', async () => {
  const { env } = setup();
  for (const flag of ['--tls-cert', '--tls-key']) {
    assert.deepEqual(first(await run(['expose', '--all', flag], env)), [2, `${flag} needs a file`], flag);
  }
});

test('start says without a terminal that no targets are chosen', async () => {
  const { env } = setup();
  assert.deepEqual(await run(['start'], env), {
    code: 1, out: '', err: 'no targets chosen; without a terminal, use --ssh, --kube, --local or --all\n',
  });
});
