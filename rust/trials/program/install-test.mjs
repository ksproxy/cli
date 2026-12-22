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
const MISSING = `ksptrial: the program file for ${PLATFORM} is missing: run npm install -g @example/tool without --omit=optional, or use install.sh\n`;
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

function missing(way, command, env) {
  const [first, ...rest] = command;
  const got = run(first, [...rest, '--version'], env);
  assert.equal(got.status, 1, `${way}: ${got.stderr}`);
  assert.ok(got.stderr.includes(MISSING), `${way}: ${got.stderr}`);
  assert.equal(got.stdout, '', way);
  note(way, { exit: 1, message: 'as section 8 says' });
}

function install(prefix, cache, ...flags) {
  const got = run('npm', ['install', '-g', '--prefix', path.join(dir, prefix), ...flags, PACKAGE], envFor(cache));
  assert.equal(got.status, 0, `npm install -g ${flags.join(' ')}: ${got.stderr}`);
  return path.join(dir, prefix, 'bin', 'ksptrial');
}

const launcherOf = (prefix) => path.join(dir, prefix, 'lib', 'node_modules', '@example', 'tool', 'bin', 'ksproxy.js');
const npx = (...flags) => ['npx', '--yes', ...flags, PACKAGE];

try {
  note('tools', { platform: PLATFORM, node: process.version, npm: run('npm', ['--version'], envFor('c0')).stdout.trim(), execve: typeof process.execve });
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
  missing('npx --omit=optional', npx('--omit=optional'), envFor('c6'));
  const local = path.join(dir, 'local');
  fs.mkdirSync(local);
  fs.writeFileSync(path.join(local, 'package.json'), '{"name":"try","private":true}\n');
  const installed = spawnSync('npm', ['install', '--omit=optional', PACKAGE], { cwd: local, env: envFor('c9'), encoding: 'utf8' });
  assert.equal(installed.status, 0, installed.stderr);
  const localLauncher = path.join(local, 'node_modules', '@example', 'tool', 'bin', 'ksproxy.js');
  missing('npm install --omit=optional in a project', [path.join(local, 'node_modules', '.bin', 'ksptrial')], envFor('c9'));
  missing('npm install --omit=optional in a project, old agent line', [process.execPath, '--disable-sigusr1', localLauncher], envFor('c9'));
  const without = install('gone', 'c10');
  fs.rmSync(path.join(dir, 'gone', 'lib', 'node_modules', '@example', 'tool', 'node_modules', '@example', `tool-${PLATFORM}`), { recursive: true });
  missing('npm install -g, platform package removed afterwards', [without], envFor('c10'));

  // A program file that is there and cannot run: what the launcher says then.
  const program = path.join(dir, 'global', 'lib', 'node_modules', '@example', 'tool', 'node_modules', '@example', `tool-${PLATFORM}`, 'bin', 'ksproxy');
  fs.writeFileSync(program, Buffer.from([0x7f, 0x45, 0x4c, 0x46, 0, 0, 0, 0]));
  const broken = run(bin, ['--version'], envFor('c1'));
  note('a program file that cannot run', { exit: broken.status, signal: broken.signal, stderr: broken.stderr.replaceAll(dir, 'TMP').split('\n').filter(Boolean).slice(0, 3) });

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
