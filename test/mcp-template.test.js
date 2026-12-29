import test from 'node:test';
import assert from 'node:assert/strict';
import { main } from '../src/cli/cli.js';
import { BIN_PATH } from '../src/start/start.js';
import { PROJECT_KEY, PROJECT_RULE } from '../src/inventory/paths.js';
import { fakeProcess } from './start-helpers.js';

const WORDS = `${process.execPath} --disable-sigusr1 ${BIN_PATH} mcp`;

async function template(args, execPath = process.execPath) {
  const proc = fakeProcess({ execPath });
  const env = { ...process.env };
  delete env[PROJECT_KEY];
  const code = await main(['mcp-template', ...args], env, { process: proc });
  return { code, stdout: proc.stdout.text, stderr: proc.stderr.text };
}

test('mcp-template claude prints one line, for the default project, a project and every project', async () => {
  assert.deepEqual(await template(['claude']), { code: 0, stdout: `claude mcp add ksproxy -- ${WORDS}\n`, stderr: '' });
  assert.equal((await template(['claude', '--project', 'shop'])).stdout, `claude mcp add ksproxy -- ${WORDS} --project shop\n`);
  assert.equal((await template(['--project=shop', 'claude'])).stdout, `claude mcp add ksproxy -- ${WORDS} --project shop\n`);
  assert.equal((await template(['claude', '--project', 'default'])).stdout, `claude mcp add ksproxy -- ${WORDS}\n`);
  assert.equal((await template(['claude', '--all-projects'])).stdout, `claude mcp add -s user ksproxy -- ${WORDS} --all-projects\n`);
});

test('mcp-template codex, gemini and cline print the add command of that program', async () => {
  const line = async (args) => {
    const run = await template(args);
    assert.equal(run.code, 0, run.stderr);
    assert.equal(run.stderr, '');
    return run.stdout;
  };
  assert.equal(await line(['codex']), `codex mcp add ksproxy -- ${WORDS}\n`);
  assert.equal(await line(['codex', '--project', 'shop']), `codex mcp add ksproxy -- ${WORDS} --project shop\n`);
  assert.equal(await line(['codex', '--all-projects']), `codex mcp add ksproxy -- ${WORDS} --all-projects\n`);
  assert.equal(await line(['gemini']), `gemini mcp add ksproxy ${WORDS}\n`);
  assert.equal(await line(['gemini', '--project', 'shop']), `gemini mcp add ksproxy ${WORDS} --project shop\n`);
  assert.equal(await line(['gemini', '--all-projects']), `gemini mcp add -s user ksproxy ${WORDS} --all-projects\n`);
  assert.equal(await line(['cline']), `cline mcp add ksproxy --yes -- ${WORDS}\n`);
  assert.equal(await line(['cline', '--project', 'shop']), `cline mcp add ksproxy --yes -- ${WORDS} --project shop\n`);
  assert.equal(await line(['cline', '--all-projects']), `cline mcp add ksproxy --yes -- ${WORDS} --all-projects\n`);
});

test('mcp-template quotes a word of each add command for the shell', async () => {
  const node = "/opt/my dir/node";
  for (const agent of ['claude', 'codex', 'gemini', 'cline']) {
    assert.ok((await template([agent], node)).stdout.includes(` '/opt/my dir/node' --disable-sigusr1 `), agent);
  }
});

test('mcp-template json prints the mcpServers object, for the default project, a project and every project', async () => {
  const args = (...rest) => ({ mcpServers: { ksproxy: { command: process.execPath, args: ['--disable-sigusr1', BIN_PATH, 'mcp', ...rest] } } });
  const json = async (more) => {
    const run = await template(['json', ...more]);
    assert.equal(run.code, 0);
    assert.equal(run.stderr, '');
    assert.ok(run.stdout.endsWith('}\n'));
    return { text: run.stdout, value: JSON.parse(run.stdout) };
  };
  const plain = await json([]);
  assert.deepEqual(plain.value, args());
  assert.equal(plain.text, `${JSON.stringify(args(), null, 2)}\n`);
  assert.deepEqual((await json(['--project', 'shop'])).value, args('--project', 'shop'));
  assert.deepEqual((await json(['--all-projects'])).value, args('--all-projects'));
});

test('mcp-template quotes a word of the claude line for the shell, and not the JSON', async () => {
  const node = "/opt/my dir/it's/node";
  const claude = await template(['claude'], node);
  assert.equal(claude.stdout, `claude mcp add ksproxy -- '/opt/my dir/it'\\''s/node' --disable-sigusr1 ${BIN_PATH} mcp\n`);
  const json = await template(['json'], node);
  assert.equal(JSON.parse(json.stdout).mcpServers.ksproxy.command, node);
});

test('mcp-template checks the project as mcp does', async () => {
  const bad = await template(['claude', '--project', 'Bad Name']);
  assert.equal(bad.code, 2);
  assert.equal(bad.stdout, '');
  assert.ok(bad.stderr.startsWith(`${PROJECT_RULE}\n`));
  assert.match((await template(['claude', '--project'])).stderr, /^--project needs a project name\n/);
  assert.match((await template(['json', '--project', 'a', '--project', 'b'])).stderr, /^--project given twice\n/);
  assert.match((await template(['claude', '--all-projects', '--project', 'shop'])).stderr, /^--all-projects and --project cannot be given together\n/);
  assert.match((await template(['claude', '--all-projects', '--all-projects'])).stderr, /^--all-projects given twice\n/);
  assert.match((await template(['claude', '--project', 'a,b'])).stderr, /^a list of projects works only with start, doctor, portforward and expose\n/);
});

test('mcp-template without an agent, with an unknown one or with a word too many is a usage error that names every name', async () => {
  for (const [args, first] of [
    [[], 'no agent given'],
    [['--project', 'shop'], 'no agent given'],
    [['cursor'], 'unknown agent: "cursor"'],
    [['\u001b[31mred'], 'unknown agent: "'],
    [['claude', 'json'], 'unexpected word: "json"'],
    [['constructor'], 'unknown agent: "constructor"'],
    [['json', '\u001b[2Jx'], 'unexpected word: "'],
  ]) {
    const run = await template(args);
    assert.equal(run.code, 2, args.join(' '));
    assert.equal(run.stdout, '');
    assert.ok(run.stderr.startsWith(`${first}`), run.stderr);
    assert.ok(run.stderr.split('\n')[0].endsWith('use claude, codex, gemini, cline or json'), run.stderr);
    assert.ok(!run.stderr.includes('\u001b'));
    assert.match(run.stderr, /Usage: ksproxy <command>/);
  }
});
