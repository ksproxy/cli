// Tries a program file of ksproxy (scripts/build-binary.mjs) on the machine it was built for, as a user would use it:
// node scripts/test-binary.mjs PATH-TO-PROGRAM. Everything happens in a made-up home, with a made-up local target and a
// made-up ssh target whose ssh is test/fixtures/fake-ssh.js. The program gets a PATH without node, so that it cannot
// use one. The node that runs this script runs only the script and the stand-in ssh.
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import readline from 'node:readline';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const program = fs.realpathSync(process.argv[2]);
const version = JSON.parse(fs.readFileSync(path.join(ROOT, 'package.json'), 'utf8')).version;
// A short path: the socket paths of a session have a small limit.
const home = fs.realpathSync(fs.mkdtempSync('/tmp/kb-'));
const PASSWORD = 'made up password 42';

const askLog = path.join(home, 'ask.log');
// No keychain of this machine: with another home, macOS would ask in a window.
const bin = path.join(home, 'bin');
fs.mkdirSync(bin);
for (const name of ['security', 'secret-tool']) fs.writeFileSync(path.join(bin, name), '#!/bin/sh\nexit 36\n', { mode: 0o755 });
const ssh = path.join(home, 'fake-ssh');
fs.writeFileSync(ssh, `#!/bin/sh\nexec '${process.execPath}' '${path.join(ROOT, 'test', 'fixtures', 'fake-ssh.js')}' "$@"\n`, { mode: 0o755 });
const env = {
  HOME: home, PATH: `${bin}:/usr/bin:/bin`, USER: os.userInfo().username, LANG: 'en_US.UTF-8',
  KSPROXY_SSH: ssh, KSPROXY_FAKE_SSH_ASK: 'password', KSPROXY_FAKE_SSH_ASK_PASSWORD: PASSWORD, KSPROXY_FAKE_SSH_ASK_LOG: askLog,
  WEB1_PASSWORD: PASSWORD,
  // Not a part of ksproxy: the program takes it out of the environment, so no target gets it.
  KSPROXY_PART: 'nothing',
};

// start --view needs a terminal: python3 gives the program one, on macOS and Linux alike, and passes what comes in and
// goes out. A byte 3 on its input is Ctrl-C of that terminal. It ends when the program closes the terminal (pty.spawn
// of an older python3 does not on macOS).
const IN_TERMINAL = `
import os, pty, select, sys
pid, terminal = pty.fork()
if pid == 0:
    os.execv(sys.argv[1], sys.argv[1:])
inputs = [terminal, 0]
while True:
    ready = select.select(inputs, [], [])[0]
    if terminal in ready:
        try:
            data = os.read(terminal, 4096)
        except OSError:
            break
        if not data:
            break
        os.write(1, data)
    if 0 in ready:
        data = os.read(0, 4096)
        if data:
            os.write(terminal, data)
        else:
            inputs.remove(0)
sys.exit(os.waitstatus_to_exitcode(os.waitpid(pid, 0)[1]))
`;

const running = [];
const step = (text) => console.log(`ok: ${text}`);
const run = (args, more = {}) => execFileSync(program, args, { env: { ...env, ...more }, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'], timeout: 60000 });

async function waitFor(what, predicate, ms = 60000) {
  const deadline = Date.now() + ms;
  for (;;) {
    const got = await predicate();
    if (got) return got;
    if (Date.now() > deadline) throw new Error(`timed out waiting for ${what}`);
    await new Promise((resolve) => { setTimeout(resolve, 50); });
  }
}

// The lines of the MCP server that command and args start, as the agent starts it: ask(method, params) gives a result.
function mcpClient(command, args) {
  const child = spawn(command, args, { env, stdio: ['pipe', 'pipe', 'inherit'] });
  running.push(child);
  const answers = new Map();
  readline.createInterface({ input: child.stdout }).on('line', (line) => {
    const message = JSON.parse(line);
    answers.set(message.id, message);
  });
  let id = 0;
  return async (method, params) => {
    const own = (id += 1);
    child.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', id: own, method, params })}\n`);
    const answer = await waitFor(`the answer of ${method}`, () => answers.get(own));
    assert.equal(answer.error, undefined, JSON.stringify(answer.error));
    return answer.result;
  };
}

// The first lines of the stream of the page, up to the one of type t.
async function streamLine(address, key, t) {
  const response = await fetch(`${address}api/stream`, { headers: { Authorization: `Bearer ${key}` }, signal: AbortSignal.timeout(30000) });
  assert.equal(response.status, 200);
  let text = '';
  for await (const chunk of response.body) {
    text += Buffer.from(chunk).toString('utf8');
    const found = text.split('\n').slice(0, -1).map((line) => JSON.parse(line)).find((line) => line.t === t);
    if (found !== undefined) return found;
  }
  throw new Error(`the stream ended without a ${t} line`);
}

async function main() {
  assert.equal(run(['--version']).trim(), version);
  step(`--version is ${version}`);

  const inventory = path.join(home, '.config', 'ksproxy', 'inventory.json');
  run(['init']);
  assert.ok(fs.existsSync(inventory));
  step('init writes a sample inventory');

  const folder = path.join(home, 'project');
  fs.mkdirSync(folder);
  fs.writeFileSync(inventory, JSON.stringify({
    targets: {
      local: [{ name: 'here', cwd: folder, allow: ['env', 'echo *'] }],
      ssh: [{ name: 'web1', host: 'web1.example.com', passwordEnv: 'WEB1_PASSWORD', allow: ['uptime'] }],
    },
  }), { mode: 0o600 });
  assert.match(run(['check', 'local', 'here', 'echo', 'hello']), /allow/i);
  assert.match(run(['validate']), /2 of 2 targets OK/);
  step('check and validate');

  const start = spawn('python3', ['-I', '-c', IN_TERMINAL, program, 'start', '--all', '--view'], { env, stdio: ['pipe', 'pipe', 'pipe'] });
  running.push(start);
  let said = '';
  start.stdout.on('data', (chunk) => { said += chunk; });
  start.stderr.on('data', (chunk) => { said += chunk; });
  try {
    await waitFor('start to be ready', () => said.includes('Leave this running'));
    assert.ok(!said.includes('WARN the web page'), said);
    step('start with a local and an ssh target');

    const asked = fs.readFileSync(askLog, 'utf8').trim().split('\n').map((line) => JSON.parse(line));
    assert.deepEqual(asked.map((one) => [one.prompt, one.right]), [["alice@web1.example.com's password: ", true]]);
    step('the ssh password went to ssh through the helper');

    const { command, args } = JSON.parse(run(['mcp-template', 'json'])).mcpServers.ksproxy;
    assert.deepEqual([command, args], [program, ['mcp']]);
    const ask = mcpClient(command, args);
    await ask('initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'try', version: '0' } });
    const call = async (words) => (await ask('tools/call', { name: 'local_exec', arguments: { target: 'here', command: words } })).content[0].text;
    assert.match(await call('echo hello'), /^hello$/m);
    const got = await call('env');
    assert.ok(got.includes(`HOME=${home}`), got);
    for (const name of ['KSPROXY_PART', 'NODE_OPTIONS']) assert.ok(!got.includes(`${name}=`), `${name} reached the target`);
    step('an MCP call through ksproxy mcp, and no variable of ksproxy in the target');

    const [, address, key] = /Web page: (http:\/\/127\.0\.0\.1:\d+\/)#k=([0-9a-f]{64})/.exec(said);
    for (const [file, type] of [['', 'text/html'], ['app.js', 'text/javascript'], ['style.css', 'text/css'], ['vendor/pico.min.css', 'text/css']]) {
      const response = await fetch(`${address}${file}`);
      assert.equal(response.status, 200, file);
      assert.ok(response.headers.get('content-type').startsWith(type), file);
      assert.ok((await response.arrayBuffer()).byteLength > 100, file);
    }
    const paths = await streamLine(address, key, 'paths');
    assert.deepEqual([paths.node, paths.bin], [program, null]);
    step('the web page, its files and its data');

    start.stdin.write('\u0003');
    await waitFor('start to end', () => start.exitCode !== null || start.signalCode !== null);
    assert.equal(start.exitCode, 0, said);
    await waitFor('the page to end', () => fetch(address).then(() => false, () => true));
    step('Ctrl-C ends start and its page');
  } catch (err) {
    console.error(said);
    throw err;
  }
}

try {
  await main();
} finally {
  for (const child of running) child.kill('SIGKILL');
  fs.rmSync(home, { recursive: true, force: true });
}
