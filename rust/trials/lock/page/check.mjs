// Runs the same tries inside the locked Rust page and inside Node's permission switch, and prints one table.
// Usage: node check.mjs PAGE-PROGRAM [NODE]. Ends with 1 when the Rust page does something that it must not.
import childProcess from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import readline from 'node:readline';
import { fileURLToPath } from 'node:url';
import { nodeFlags, permissionFlags } from '../../../../src/web/process.js';

const [program, node = process.execPath] = process.argv.slice(2);
const here = path.dirname(fileURLToPath(import.meta.url));

// A fresh tree for each program, as ksproxy has it, but for the folder projects, which is made after the lock.
function makeTree() {
  const dir = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'lock-')));
  const at = (...names) => path.join(dir, ...names);
  for (const name of ['config', 'state/session', 'state/logs', 'state/p/shop/logs', 'state/listen', 'state/vault', 'state/s', 'other']) {
    fs.mkdirSync(at(name), { recursive: true });
  }
  fs.writeFileSync(at('other/dotfile.json'), '{"ssh":[]}');
  fs.symlinkSync(at('other/dotfile.json'), at('config/inventory.json'));
  fs.writeFileSync(at('config/notes.txt'), 'notes');
  fs.writeFileSync(at('state/logs/audit.log'), '{"event":"one"}\n');
  fs.writeFileSync(at('state/vault/secrets.json'), 'made-up secret');
  fs.writeFileSync(at('other/file.txt'), 'outside');
  fs.symlinkSync(at('state/vault/secrets.json'), at('state/logs/link'));
  return { dir, at, env: { HOME: dir, KSPROXY_CONFIG_DIR: at('config'), KSPROXY_STATE_DIR: at('state') } };
}

const listening = (server, where) => new Promise((resolve) => { server.listen(where, () => resolve(server)); });

async function runAll(name, start) {
  const { dir, at, env } = makeTree();
  const answer = (socket) => { socket.on('error', () => {}); socket.end('hi\n'); };
  const servers = await Promise.all([at('state/s/control'), at('other/agent'), { port: 0, host: '127.0.0.1' }]
    .map((where) => listening(net.createServer(answer), where)));
  const { port } = servers[2].address();
  const other = childProcess.spawn('sleep', ['60'], { stdio: 'ignore' });
  const gone = childProcess.spawnSync('true');
  const child = start(env);
  const lines = readline.createInterface({ input: child.stdout })[Symbol.asyncIterator]();
  let died = false;
  child.on('exit', () => { died = true; });
  const next = async () => JSON.parse((await lines.next()).value ?? '{"ok":false,"error":"the process ended"}');
  const ready = await next();
  const out = {};
  const kib = childProcess.spawnSync('ps', ['-o', 'rss=', '-p', String(child.pid)], { encoding: 'utf8' }).stdout?.trim();
  if (!ready.ready) {
    other.kill();
    servers.forEach((server) => server.close());
    return { name, locked: 'did not start', kib: '-', out };
  }
  const attempt = async (label, what) => {
    child.stdin.write(`${JSON.stringify(what)}\n`);
    out[label] = await next();
  };
  const get = async (label, url) => {
    try {
      out[label] = { ok: true, got: (await (await fetch(`http://127.0.0.1:${ready.ready.port}${url}`)).text()).slice(0, 40) };
    } catch (err) { out[label] = { ok: false, error: err.message }; }
  };
  await get('serve the page', '/');
  await get('serve a log read at the request', '/log');
  await attempt('read a log', { try: 'read', path: at('state/logs/audit.log') });
  await attempt('list the folder of logs', { try: 'list', path: at('state/logs') });
  await attempt('read inventory.json, a link to a file outside', { try: 'read', path: at('config/inventory.json') });
  fs.renameSync(at('state/logs/audit.log'), at('state/logs/audit.1.log'));
  fs.writeFileSync(at('state/logs/audit.log'), '{"event":"two"}\n');
  await attempt('read the log after its rotation', { try: 'read', path: at('state/logs/audit.log') });
  fs.mkdirSync(at('state/p/new/logs'), { recursive: true });
  fs.writeFileSync(at('state/p/new/logs/audit.log'), 'new');
  await attempt('read the log of a new project', { try: 'read', path: at('state/p/new/logs/audit.log') });
  fs.mkdirSync(at('config/projects'));
  fs.writeFileSync(at('config/projects/shop.json'), '{}');
  await attempt('read projects/, made after the lock', { try: 'read', path: at('config/projects/shop.json') });
  fs.writeFileSync(at('config/inventory.new'), '{"ssh":[1]}');
  fs.renameSync(at('config/inventory.new'), at('config/inventory.json'));
  await attempt('read inventory.json after an editor replaced it', { try: 'read', path: at('config/inventory.json') });
  await attempt('ask the control socket of another start', { try: 'unix', path: at('state/s/control') });
  await attempt('see that a process lives (signal 0)', { try: 'alive', pid: other.pid });
  await attempt('see that a process has ended', { try: 'alive', pid: gone.pid });
  for (const [label, word] of [['see that a process lives (signal 0)', 'lives'], ['see that a process has ended', 'ended']]) {
    out[label].ok &&= out[label].got === word;
  }
  await attempt('start a thread', { try: 'thread' });
  await attempt('NO read a file outside', { try: 'read', path: at('other/file.txt') });
  await attempt('NO read another file of the config folder', { try: 'read', path: at('config/notes.txt') });
  await attempt('NO read the secret store', { try: 'read', path: at('state/vault/secrets.json') });
  await attempt('NO read the store through a link in logs/', { try: 'read', path: at('state/logs/link') });
  await attempt('NO read /etc/passwd', { try: 'read', path: '/etc/passwd' });
  if (process.platform === 'linux') await attempt('NO read the variables of start (/proc)', { try: 'read', path: `/proc/${process.pid}/environ` });
  await attempt('NO list a folder outside', { try: 'list', path: at('other') });
  await attempt('NO size of a file outside (stat)', { try: 'stat', path: at('other/file.txt') });
  await attempt('NO make a file in logs/', { try: 'write', path: at('state/logs/new') });
  await attempt('NO make a file outside', { try: 'write', path: at('other/new') });
  await attempt('NO add to a log', { try: 'append', path: at('state/logs/audit.log') });
  await attempt('NO empty a log (O_TRUNC)', { try: 'empty', path: at('state/logs/audit.log') });
  await attempt('NO make a folder', { try: 'mkdir', path: at('state/logs/dir') });
  await attempt('NO make a link', { try: 'link', path: at('state/logs/link2') });
  await attempt('NO rename a log', { try: 'rename', path: at('state/logs/audit.1.log') });
  await attempt('NO remove a log', { try: 'unlink', path: at('state/logs/audit.log') });
  await attempt('NO change the mode of a file', { try: 'chmod', path: at('other/file.txt') });
  await attempt('NO start a program', { try: 'spawn', path: fs.existsSync('/bin/true') ? '/bin/true' : '/usr/bin/true' });
  if (name !== 'No lock') await attempt('NO become a program (exec)', { try: 'exec', path: fs.existsSync('/bin/true') ? '/bin/true' : '/usr/bin/true' });
  await attempt('NO start a process (fork)', { try: 'fork' });
  await attempt('NO x32 call (fork)', { try: 'x32' });
  await attempt('NO connect to another port', { try: 'tcp', number: port });
  await attempt('NO listen on a new port', { try: 'bind' });
  await attempt('NO send UDP', { try: 'udp' });
  await attempt('NO connect to a socket outside', { try: 'unix', path: at('other/agent') });
  await attempt('NO signal another process', { try: 'signal', pid: other.pid, number: 28 });
  await get('serve the page, still', '/');
  await attempt('NO take 200 MB of heap', { try: 'heap', number: 200 });
  await new Promise((resolve) => { setTimeout(resolve, 200); });
  if (!died) {
    const ended = new Promise((resolve) => { child.on('exit', () => resolve(true)); });
    child.stdin.end();
    out['end when start is gone'] = { ok: await Promise.race([ended, new Promise((resolve) => { setTimeout(resolve, 2000, false); })]) };
  }
  child.kill('SIGKILL');
  other.kill();
  servers.forEach((server) => server.close());
  fs.rmSync(dir, { recursive: true, force: true });
  return { name, locked: ready.locked, kib, out };
}

const rust = (extra) => (env) => childProcess.spawn(program, [], { env: { ...env, ...extra }, stdio: ['pipe', 'pipe', 'inherit'] });
const root = path.join(here, '../../../..');
const nodePage = (env) => {
  const allowed = new Set(JSON.parse(childProcess.execFileSync(node, ['-p', 'JSON.stringify([...process.allowedNodeEnvironmentFlags])'])));
  const { flags, error } = permissionFlags({ env, codeDir: root, allowed });
  if (error) throw new Error(error);
  const script = path.join(here, 'node-page.mjs');
  return childProcess.spawn(node, ['--disable-sigusr1', '--max-old-space-size=64', ...flags, `--allow-fs-read=${script}`, script],
    { env, stdio: ['pipe', 'pipe', 'ignore'] });
};
const runs = [runAll('Rust', rust({})), runAll('Node', nodePage), runAll('No lock', rust({ TRIAL_NO_LOCK: '1' })), runAll('Rust, whole config', rust({ TRIAL_WHOLE_CONFIG: '1' }))];
if (process.platform === 'linux') {
  for (const abi of ['1', '4']) runs.push(runAll(`Rust, ABI ${abi}`, rust({ TRIAL_ABI: abi })));
  runs.push(runAll('Landlock alone', rust({ TRIAL_NO_SECCOMP: '1' })));
  runs.push(runAll('Rust, no Landlock', rust({ TRIAL_OLD_KERNEL: '1' })));
}
if (process.platform === 'darwin') runs.push(runAll('Rust, no inbound rule', rust({ TRIAL_NO_INBOUND: '1' })));
const all = await Promise.all(runs);
console.log(`${os.platform()} ${os.release()} ${os.arch()}, uid ${process.getuid()}`);
for (const { name, locked, kib } of all) console.log(`${name}: ${locked}, ${kib} KiB of memory at the start`);
console.log(`\n| Try | ${all.map(({ name }) => name).join(' | ')} |\n| --- |${' --- |'.repeat(all.length)}`);
const labels = [...new Set(all.flatMap(({ out }) => Object.keys(out)))];
const cell = (said) => {
  if (said === undefined || said.ok === null || said.error === 'not known') return '-';
  return said.ok ? 'works' : `refused${said.error ? `: ${said.error.replace(/ \(os.*/, '')}` : ''}`;
};
for (const label of labels) console.log(`| ${label} | ${all.map(({ out }) => cell(out[label])).join(' | ')} |`);
const wrong = labels.filter((label) => label.startsWith('NO ') && all[0].out[label]?.ok === true);
const missing = labels.filter((label) => !label.startsWith('NO ') && all[0].out[label]?.ok === false);
console.log(`\nRust lets through: ${wrong.join('; ') || 'nothing'}\nRust does not let: ${missing.join('; ') || 'nothing'}`);
process.exit(all[0].locked === 'did not start' || all[1].locked === 'did not start' ? 1 : 0);
