// Installs the packages of scripts/pack-npm.mjs in the ways that a user installs them, with the node and npm of this
// machine, and runs what was installed: node scripts/test-npm.mjs PACKED. The packages come from a registry of this
// script on 127.0.0.1, which knows no other package, so nothing is taken from or sent to npm. Everything happens in a
// made-up home, with a made-up local target.
import assert from 'node:assert/strict';
import { execFile, spawn } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import readline from 'node:readline';
import { promisify } from 'node:util';

const exec = promisify(execFile);
const packedDir = path.resolve(process.argv[2]);
const packed = JSON.parse(fs.readFileSync(path.join(packedDir, 'packages.json'), 'utf8'));
const { version } = packed.at(-1).manifest;
const PACKAGE = `@ksproxy/cli@${version}`;
const PLATFORM = `${process.platform}-${process.arch}`;
const PROGRAM = path.join('@ksproxy', `cli-${PLATFORM}`, 'bin', 'ksproxy');
const dir = fs.realpathSync(fs.mkdtempSync('/tmp/kn-'));

const server = http.createServer((request, response) => {
  const url = `http://127.0.0.1:${server.address().port}`;
  const wanted = decodeURIComponent(new URL(request.url, url).pathname).slice(1);
  const file = packed.find((one) => wanted === `-/files/${one.file}`);
  if (file !== undefined) {
    response.end(fs.readFileSync(path.join(packedDir, file.file)));
    return;
  }
  const found = packed.find((one) => one.manifest.name === wanted);
  if (found === undefined) {
    response.writeHead(404, { 'content-type': 'application/json' }).end('{"error":"not found"}');
    return;
  }
  const data = fs.readFileSync(path.join(packedDir, found.file));
  const dist = { tarball: `${url}/-/files/${found.file}`, integrity: `sha512-${crypto.createHash('sha512').update(data).digest('base64')}` };
  response.writeHead(200, { 'content-type': 'application/json' });
  response.end(JSON.stringify({ name: wanted, 'dist-tags': { latest: version }, versions: { [version]: { ...found.manifest, dist } } }));
});

const [home, work] = ['home', 'work'].map((one) => path.join(dir, one));
const inherited = Object.fromEntries(Object.entries(process.env).filter(([key]) => !/^(npm_|(https?|all|no)_proxy$|ksproxy_|xdg_)/i.test(key)));

// The environment of an npm that knows only the registry above, with a cache of its own name.
const envFor = (cache) => ({
  ...inherited,
  HOME: home,
  npm_config_registry: `http://127.0.0.1:${server.address().port}/`,
  npm_config_cache: path.join(dir, cache),
  npm_config_userconfig: path.join(dir, 'npmrc'),
  npm_config_globalconfig: path.join(dir, 'npmrc-global'),
  npm_config_audit: 'false',
  npm_config_fund: 'false',
  npm_config_update_notifier: 'false',
});

const run = async (command, args, cache) => {
  try {
    return { code: 0, ...(await exec(command, args, { env: envFor(cache), cwd: work, encoding: 'utf8', timeout: 180000 })) };
  } catch (err) {
    return { code: err.code, stdout: err.stdout, stderr: err.stderr };
  }
};

// Whether the node that runs the launcher can become the program: process.execve came with Node 22.15.0 and 23.11.0.
const becomes = async () => (await exec('node', ['-p', 'typeof process.execve'], { env: envFor('node') })).stdout.trim() === 'function';

// The process that was started must be the program itself, with no node left beside it; where process.execve is
// missing, the launcher stays and the program is its child.
async function checkProcess(pid) {
  if (await becomes()) {
    const { stdout } = await exec('ps', ['-ww', '-o', 'command=', '-p', String(pid)]);
    assert.ok(stdout.includes(PROGRAM), `the process is not the program: ${stdout}`);
    return;
  }
  const { stdout } = await exec('ps', ['-A', '-ww', '-o', 'ppid=,command='], { maxBuffer: 1 << 24 });
  const children = stdout.split('\n').filter((line) => Number(line.trim().split(' ')[0]) === pid);
  assert.ok(children.some((line) => line.includes(PROGRAM)), `the program is not a child of the launcher: ${children.join(' | ')}`);
}

// The MCP server that the words start: initialize and tools/list, then the end of its input ends it. With direct, the
// words start the launcher or the program without npx, and the processes are checked.
async function mcp(words, cache, direct) {
  const [command, ...args] = words;
  const child = spawn(command, [...args, 'mcp'], { env: envFor(cache), cwd: work, stdio: ['pipe', 'pipe', 'pipe'] });
  let errors = '';
  child.stderr.on('data', (data) => { errors += data; });
  const limit = setTimeout(() => child.kill('SIGKILL'), 120000);
  const ended = new Promise((resolve) => { child.on('exit', (code, signal) => resolve(signal ?? code)); });
  const lines = readline.createInterface({ input: child.stdout })[Symbol.asyncIterator]();
  const ask = async (id, method, params) => {
    child.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', id, method, params })}\n`);
    const { value, done } = await lines.next();
    assert.ok(!done, `${method}: no answer\n${errors}`);
    const answer = JSON.parse(value);
    assert.equal(answer.id, id);
    assert.equal(answer.error, undefined, value);
    return answer.result;
  };
  await ask(1, 'initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'try', version: '0' } });
  const { tools } = await ask(2, 'tools/list', {});
  assert.ok(tools.some((tool) => tool.name === 'local_exec'), JSON.stringify(tools.map((tool) => tool.name)));
  if (direct) await checkProcess(child.pid);
  child.stdin.end();
  assert.equal(await ended, 0, errors);
  clearTimeout(limit);
}

async function works(way, words, cache, { direct }) {
  const [command, ...args] = words;
  const said = await run(command, [...args, '--version'], cache);
  assert.equal(said.code, 0, `${way}: ${said.stderr}`);
  assert.equal(said.stdout, `${version}\n`, `${way}: ${said.stderr}`);
  await mcp(words, cache, direct);
  console.log(`ok: ${way}`);
}

async function install(prefix, ...flags) {
  const got = await run('npm', ['install', '-g', '--prefix', path.join(dir, prefix), ...flags, PACKAGE], prefix);
  assert.equal(got.code, 0, got.stderr);
  return path.join(dir, prefix, 'bin', 'ksproxy');
}

const npx = (...flags) => ['npx', '--yes', ...flags, PACKAGE];

try {
  for (const one of [home, work, path.join(home, '.config', 'ksproxy')]) fs.mkdirSync(one, { recursive: true });
  const inventory = { targets: { local: [{ name: 'here', cwd: work, allow: ['echo *'] }] } };
  fs.writeFileSync(path.join(home, '.config', 'ksproxy', 'inventory.json'), JSON.stringify(inventory), { mode: 0o600 });
  await new Promise((resolve) => { server.listen(0, '127.0.0.1', resolve); });

  await works('npm install -g', [await install('global')], 'global', { direct: true });
  const launcher = path.join(dir, 'global', 'lib', 'node_modules', '@ksproxy', 'cli', 'bin', 'ksproxy.js');
  await works('the agent line of a Node install', [process.execPath, '--disable-sigusr1', launcher], 'global', { direct: true });
  await works('npx', npx(), 'global', { direct: false });
  await works('npx with an empty cache', npx(), 'empty', { direct: false });
  await works('npm install -g --ignore-scripts', [await install('noscripts', '--ignore-scripts')], 'noscripts', { direct: true });
  await works('npx --ignore-scripts', npx('--ignore-scripts'), 'npx-noscripts', { direct: false });

  // npm installs optional packages of a global install even with --omit=optional, so the line shows with npx.
  const [command, ...args] = npx('--omit=optional');
  const without = await run(command, [...args, '--version'], 'omit');
  assert.equal(without.code, 1, `${without.stdout}${without.stderr}`);
  assert.equal(without.stdout, '');
  assert.ok(without.stderr.includes(`ksproxy: the program file for ${PLATFORM} is missing: run npm install -g @ksproxy/cli without --omit=optional, or use install.sh`), without.stderr);
  console.log('ok: npx --omit=optional');
} finally {
  server.closeAllConnections();
  server.close();
  fs.rmSync(dir, { recursive: true, force: true });
}
