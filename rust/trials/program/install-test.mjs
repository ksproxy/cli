// Installs the packages of pack.mjs from registry.mjs in every way of the plan, with the node and npm of PATH, and
// checks each: the version, the exit code, standard input and output, SIGTERM, and which processes stay beside it.
// node install-test.mjs PACKED-DIR [--pnpm] [--yarn] [--result FILE]. Everything it writes is in a temporary folder.
import assert from 'node:assert/strict';
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';

const { values, positionals } = parseArgs({ allowPositionals: true, options: { pnpm: { type: 'boolean' }, yarn: { type: 'string' }, result: { type: 'string' } } });
const HERE = path.dirname(fileURLToPath(import.meta.url));
const packed = path.resolve(positionals[0]);
const PLATFORM = `${process.platform}-${process.arch}`;
const PACKAGE = '@example/tool@1.0.0';
const NO_EXECVE = '--import=data:text/javascript,process.execve=undefined';
const escape = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
// The line of the launcher for a platform package that is not there, with what repairs that kind of install.
const missingLine = (repair) => new RegExp(`^ksptrial: the program file for ${PLATFORM} is missing: ${repair}, or use install\\.sh$`, 'm');
const IN_NPX = missingLine('remove the folder (.+/_npx/[0-9a-f]+) and run npx again');
const IN_GLOBAL = missingLine(escape('run npm install -g @example/tool'));
const IN_PROJECT = missingLine(escape('run npm install --include=optional @example/tool in this project'));
const dir = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'ksptrial-try-')));
const work = path.join(dir, 'work');
fs.mkdirSync(work);

const registry = spawn(process.execPath, [path.join(HERE, 'registry.mjs'), packed], { stdio: ['ignore', 'pipe', 'ignore'] });
const URL_OF_REGISTRY = await new Promise((resolve) => registry.stdout.once('data', (data) => resolve(String(data).trim())));

const base = Object.fromEntries(Object.entries(process.env).filter(([key]) => !/^(npm_|https?_proxy$|no_proxy$)/i.test(key)));
// An environment with an npm that knows only the made-up registry; cache names the npm cache it uses.
function envFor(cache) {
  return {
    ...base,
    HOME: path.join(dir, 'home'),
    npm_config_registry: URL_OF_REGISTRY,
    npm_config_cache: path.join(dir, cache),
    npm_config_userconfig: path.join(dir, 'npmrc'),
    npm_config_globalconfig: path.join(dir, 'npmrc-global'),
    npm_config_audit: 'false',
    npm_config_fund: 'false',
    npm_config_update_notifier: 'false',
  };
}
fs.mkdirSync(path.join(dir, 'home'));

const run = (command, args, env) => spawnSync(command, args, { env, cwd: work, encoding: 'utf8', timeout: 120000 });
// A process that has ended and waits to be collected is not alive.
const alive = (pid) => /^\s*[^Z\s]/.test(run('ps', ['-o', 'stat=', '-p', String(pid)], base).stdout);
const table = () => Object.fromEntries(execFileSync('ps', ['-A', '-o', 'pid=,ppid=,args='], { encoding: 'utf8' }).split('\n').filter(Boolean)
  .map((line) => line.trim().match(/^(\d+)\s+(\d+)\s+(.*)$/)).filter(Boolean).map(([, pid, ppid, args]) => [pid, { ppid, args }]));

// The processes from the one that was started down to the parent of the program: what stays beside it.
function beside(started, program) {
  if (started === program) return [];
  const all = table();
  const chain = [];
  for (let pid = all[program]?.ppid; pid !== undefined && pid !== '1'; pid = all[pid]?.ppid) {
    chain.unshift(all[pid].args);
    if (pid === String(started)) return chain;
  }
  return [`not a descendant: ${chain.join(' < ')}`];
}

// Starts the program and reads its first line and one echo. Then 'eof' closes standard input, and 'sigterm' signals the
// process that was started while standard input stays open, as cat holds it, not this script.
function session([command, ...args], env, end) {
  return new Promise((resolve, reject) => {
    const holder = spawn('cat', [], { stdio: ['pipe', 'pipe', 'ignore'] });
    const child = spawn(command, args, { env, cwd: work, detached: true, stdio: [holder.stdout, 'pipe', 'pipe'] });
    let out = '';
    let err = '';
    let seen;
    const stop = () => { holder.stdin.destroy(); holder.kill(); };
    const limit = setTimeout(() => { process.kill(-child.pid, 'SIGKILL'); stop(); reject(new Error(`no end in time: ${command} ${args.join(' ')}\n${out}\n${err}`)); }, 60000);
    const finish = (code, signal) => {
      const left = end === 'sigterm' && alive(seen.hello.pid);
      stop();
      // A moment for the end of standard input to end what is left.
      setTimeout(() => {
        clearTimeout(limit);
        const stays = seen !== undefined && alive(seen.hello.pid);
        if (stays) process.kill(seen.hello.pid, 'SIGKILL');
        resolve({ ...seen, out, err, code, signal, left, stays });
      }, 500);
    };
    child.stderr.on('data', (data) => { err += data; });
    child.stdout.on('data', (data) => {
      out += data;
      if (seen !== undefined || !out.includes('\nfirst line\n')) return;
      const hello = JSON.parse(out.slice(0, out.indexOf('\n')));
      seen = { hello, started: child.pid, beside: beside(child.pid, hello.pid) };
      if (end === 'sigterm') child.kill('SIGTERM');
      else holder.stdin.end('last, without a newline');
    });
    child.on('error', reject);
    child.on('exit', (code, signal) => {
      if (seen === undefined) { clearTimeout(limit); stop(); reject(new Error(`ended early: ${command} ${args.join(' ')}\n${out}\n${err}`)); return; }
      // In 'eof' the output must be complete; in 'sigterm' a program that stays would keep it open.
      if (end === 'sigterm') setTimeout(() => finish(code, signal), 1000);
      else if (child.stdout.readableEnded) finish(code, signal);
      else child.stdout.once('end', () => finish(code, signal));
    });
    holder.stdin.write('first line\n');
  });
}

const results = [];
function note(way, fields) {
  results.push({ way, ...fields });
  console.log(`${way}: ${JSON.stringify(fields)}`);
}

// command is the words that start the installed program; direct says that the program must be the process they start.
async function check(way, command, env, { direct }) {
  const [first, ...rest] = command;
  const version = run(first, [...rest, '--version'], env);
  assert.equal(version.stdout, '1.0.0\n', `${way}: ${version.stderr}`);
  assert.equal(version.status, 0, way);
  const eof = await session([...command, 'mcp', '--exit', '7'], env, 'eof');
  assert.equal(eof.code, 7, `${way}: ${eof.err}`);
  assert.equal(eof.out.slice(eof.out.indexOf('\n') + 1), 'first line\nlast, without a newline\n', way);
  assert.deepEqual(eof.hello.args, ['mcp', '--exit', '7'], way);
  assert.equal(eof.err, '', `${way}: nothing on stderr`);
  assert.equal(eof.stays, false, way);
  const term = await session([...command, 'mcp'], env, 'sigterm');
  if (direct) {
    assert.equal(eof.hello.pid, eof.started, `${way}: no process between`);
    assert.deepEqual(eof.beside, [], way);
    assert.equal(term.signal, 'SIGTERM', way);
    assert.match(term.err, /got SIGTERM/, way);
    assert.equal(term.left, false, way);
  }
  assert.equal(term.stays, false, `${way}: the end of standard input ends the program`);
  note(way, {
    version: '1.0.0', exit: eof.code, stdio: 'ok',
    sigterm: { reached: /got SIGTERM/.test(term.err), ended: term.signal ?? `code ${term.code}`, programLeftWhileStdinOpen: term.left },
    beside: eof.beside.map((args) => args.replaceAll(dir, 'TMP')),
    ignored: eof.hello.signals.ignored, blocked: eof.hello.signals.blocked,
  });
}

// The installed program must end with exit code 1, say nothing on standard output, and give the line on standard error.
function refuses(way, command, env, line) {
  const [first, ...rest] = command;
  const got = run(first, [...rest, '--version'], env);
  assert.equal(got.status, 1, `${way}: ${got.stdout}${got.stderr}`);
  assert.match(got.stderr, line, way);
  assert.equal(got.stdout, '', way);
  const said = got.stderr.match(line);
  note(way, { exit: 1, line: said[0].replaceAll(dir, 'TMP') });
  return said;
}

function works(way, command, env) {
  const [first, ...rest] = command;
  const got = run(first, [...rest, '--version'], env);
  assert.equal(got.stdout, '1.0.0\n', `${way}: ${got.stderr}`);
  note(way, { repaired: true });
}

function install(prefix, cache, ...flags) {
  const got = run('npm', ['install', '-g', '--prefix', path.join(dir, prefix), ...flags, PACKAGE], envFor(cache));
  assert.equal(got.status, 0, `npm install -g ${flags.join(' ')}: ${got.stderr}`);
  return path.join(dir, prefix, 'bin', 'ksptrial');
}

const packageOf = (prefix, ...parts) => path.join(dir, prefix, 'lib', 'node_modules', '@example', 'tool', ...parts);
const platformOf = (prefix, ...parts) => packageOf(prefix, 'node_modules', '@example', `tool-${PLATFORM}`, ...parts);
const launcherOf = (prefix) => path.join(dir, prefix, 'lib', 'node_modules', '@example', 'tool', 'bin', 'ksproxy.js');
const npx = (...flags) => ['npx', '--yes', ...flags, PACKAGE];

try {
  note('tools', { platform: PLATFORM, node: process.version, npm: run('npm', ['--version'], envFor('c0')).stdout.trim(), execve: typeof process.execve });
  const repository = JSON.parse(fs.readFileSync(path.join(HERE, '..', '..', '..', 'package.json'), 'utf8')).repository;
  for (const { manifest } of JSON.parse(fs.readFileSync(path.join(packed, 'packages.json'), 'utf8'))) {
    const main = manifest.name === '@example/tool';
    assert.deepEqual(manifest.repository, repository, manifest.name);
    assert.deepEqual(manifest.publishConfig, { access: 'public' }, manifest.name);
    assert.equal(manifest.preferUnplugged, main ? undefined : true, manifest.name);
    if (main) assert.deepEqual(manifest.cpu, ['arm64', 'x64']);
  }
  note('manifests', { repository: 'ok', access: 'public', cpu: 'ok', preferUnplugged: 'ok' });
  const bin = install('global', 'c1');
  await check('npm install -g', [bin], envFor('c1'), { direct: true });
  const old = [process.execPath, '--disable-sigusr1', launcherOf('global'), ];
  await check('node --disable-sigusr1 PATH/bin/ksproxy.js', old, envFor('c1'), { direct: true });
  const noExecve = { ...envFor('c1'), NODE_OPTIONS: NO_EXECVE };
  const child = await session([bin, 'mcp'], noExecve, 'sigterm');
  assert.equal(child.signal, 'SIGTERM', `without execve: ${child.err}`);
  assert.match(child.err, /got SIGTERM/);
  assert.equal(child.left, false);
  const ended = await session([bin, 'mcp', '--exit', '7'], noExecve, 'eof');
  assert.equal(ended.code, 7);
  assert.equal(ended.beside.length, 1, 'without execve: one node process beside it');
  note('npm install -g, without process.execve', { exit: 7, sigterm: 'passed on, both ended by it', beside: ['node (the launcher)'], ignored: ended.hello.signals.ignored });

  await check('npx', npx(), envFor('c1'), { direct: false });
  await check('npx, empty cache', npx(), envFor('c2'), { direct: false });
  await check('npm install -g --ignore-scripts', [install('noscripts', 'c3', '--ignore-scripts')], envFor('c3'), { direct: true });
  await check('npx --ignore-scripts', npx('--ignore-scripts'), envFor('c4'), { direct: false });
  // npm does not leave out optional packages of a global install, so this is what it does, not the message.
  await check('npm install -g --omit=optional', [install('omit', 'c5', '--omit=optional')], envFor('c5'), { direct: true });
  const npxCache = envFor('c6');
  const [, folder] = refuses('npx --omit=optional', npx('--omit=optional'), npxCache, IN_NPX);
  refuses('npx again, from the same cache', npx(), npxCache, IN_NPX);
  fs.rmSync(folder, { recursive: true });
  works('npx after the folder is removed', npx(), npxCache);

  const local = path.join(dir, 'local');
  fs.mkdirSync(local);
  fs.writeFileSync(path.join(local, 'package.json'), '{"name":"try","private":true}\n');
  const inLocal = (...args) => spawnSync('npm', args, { cwd: local, env: envFor('c9'), encoding: 'utf8' });
  assert.equal(inLocal('install', '--omit=optional', PACKAGE).status, 0);
  const localLauncher = path.join(local, 'node_modules', '@example', 'tool', 'bin', 'ksproxy.js');
  const localBin = [path.join(local, 'node_modules', '.bin', 'ksptrial')];
  refuses('npm install --omit=optional in a project', localBin, envFor('c9'), IN_PROJECT);
  refuses('npm install --omit=optional in a project, old agent line', [process.execPath, '--disable-sigusr1', localLauncher], envFor('c9'), IN_PROJECT);
  const repaired = inLocal('install', '--include=optional', '@example/tool');
  assert.equal(repaired.status, 0, repaired.stderr);
  works('the project after npm install --include=optional', localBin, envFor('c9'));

  const gone = install('gone', 'c10');
  fs.rmSync(platformOf('gone'), { recursive: true });
  refuses('npm install -g, platform package removed afterwards', [gone], envFor('c10'), IN_GLOBAL);
  install('gone', 'c10');
  works('the global install after npm install -g', [gone], envFor('c10'));

  const other = install('other', 'c11');
  const manifest = JSON.parse(fs.readFileSync(platformOf('other', 'package.json'), 'utf8'));
  fs.writeFileSync(platformOf('other', 'package.json'), JSON.stringify({ ...manifest, version: '0.9.0' }));
  refuses('a platform package of another version', [other], envFor('c11'),
    new RegExp(`^ksptrial: @example/tool-${PLATFORM} is version 0\\.9\\.0 and @example/tool is 1\\.0\\.0: run npm install -g @example/tool, or use install\\.sh$`, 'm'));
  install('other', 'c11');
  works('the other version after npm install -g', [other], envFor('c11'));

  const bits = install('bits', 'c12');
  fs.chmodSync(platformOf('bits', 'bin', 'ksproxy'), 0o644);
  refuses('a program file without the run bit', [bits], envFor('c12'),
    new RegExp(`^ksptrial: cannot run ${escape(platformOf('bits', 'bin', 'ksproxy'))}: it has no run permission, or its disk is mounted noexec$`, 'm'));

  const unknown = `Object.defineProperty(process,'arch',{value:'riscv64'})`;
  refuses('another processor', [bin], { ...envFor('c1'), NODE_OPTIONS: `--import=data:text/javascript,${encodeURIComponent(unknown)}` },
    new RegExp(`^ksptrial: no program file for ${process.platform}-riscv64: there is one for darwin-arm64, darwin-x64, linux-arm64 and linux-x64 only$`, 'm'));

  // A program file that is there and cannot run: what the launcher says then. Cut at 8 bytes and at 1 MB.
  for (const [prefix, cache, size] of [['cut8', 'c13', 8], ['cut1m', 'c14', 1000000]]) {
    const cut = install(prefix, cache);
    fs.truncateSync(platformOf(prefix, 'bin', 'ksproxy'), size);
    const broken = run(cut, ['--version'], envFor(cache));
    note(`a program file cut to ${size} bytes`, { exit: broken.status, signal: broken.signal, stderr: broken.stderr.replaceAll(dir, 'TMP').split('\n').filter(Boolean).slice(0, 3) });
  }

  if (values.pnpm) {
    const project = path.join(dir, 'pnpm');
    fs.mkdirSync(project);
    fs.writeFileSync(path.join(project, 'package.json'), '{"name":"try","private":true}\n');
    const env = envFor('c7');
    const added = spawnSync('pnpm', ['add', '--store-dir', path.join(dir, 'store'), PACKAGE], { cwd: project, env, encoding: 'utf8' });
    assert.equal(added.status, 0, added.stdout + added.stderr);
    note('pnpm version', { version: run('pnpm', ['--version'], env).stdout.trim() });
    await check('pnpm add', [path.join(project, 'node_modules', '.bin', 'ksptrial')], env, { direct: false });
    await check('pnpm dlx', ['pnpm', '--config.store-dir=' + path.join(dir, 'store2'), '--config.cache-dir=' + path.join(dir, 'dlx'), 'dlx', PACKAGE], env, { direct: false });
  }
  if (values.yarn) {
    const words = values.yarn.split(' ');
    const project = path.join(dir, 'yarn');
    fs.mkdirSync(project);
    fs.writeFileSync(path.join(project, 'package.json'), '{"name":"try","private":true}\n');
    const env = {
      ...envFor('c8'),
      YARN_REGISTRY: URL_OF_REGISTRY, YARN_CACHE_FOLDER: path.join(dir, 'yarn-cache'),
      ...(words.length > 1 ? { YARN_NPM_REGISTRY_SERVER: URL_OF_REGISTRY, YARN_UNSAFE_HTTP_WHITELIST: '127.0.0.1', YARN_NODE_LINKER: 'node-modules', YARN_ENABLE_GLOBAL_CACHE: 'false', YARN_ENABLE_IMMUTABLE_INSTALLS: 'false', YARN_GLOBAL_FOLDER: path.join(dir, 'yarn-global') } : {}),
    };
    const version = spawnSync(words[0], [...words.slice(1), '--version'], { cwd: project, env, encoding: 'utf8' });
    note('yarn version', { version: version.stdout.trim() });
    const added = spawnSync(words[0], [...words.slice(1), 'add', PACKAGE], { cwd: project, env, encoding: 'utf8' });
    assert.equal(added.status, 0, added.stdout + added.stderr);
    await check(`${words.join(' ')} add`, [path.join(project, 'node_modules', '.bin', 'ksptrial')], env, { direct: false });
  }
  if (values.result) fs.writeFileSync(values.result, `${JSON.stringify(results, null, 1)}\n`);
  console.log(`ok: every way on ${PLATFORM} with node ${process.version}`);
} finally {
  registry.kill();
  fs.rmSync(dir, { recursive: true, force: true });
}
