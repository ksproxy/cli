// The shared part of the trial of the built-in MySQL client (see README.md): the helper run as a call of the mysql
// kind runs it (runClient, the request as JSON on stdin), the programs mysql and mariadb with the options of the mysql
// kind (in the client containers), SQL as root, and small stand-ins. Each script that imports it gets the users of the
// trial made again on every running server, with passwords made now and kept only in memory.
import { spawn } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import tls from 'node:tls';
import { fileURLToPath, pathToFileURL } from 'node:url';

const REPO = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const load = (file) => import(pathToFileURL(path.join(REPO, file)).href);
const { BUILTIN_SCRIPT } = await load('src/kinds/engines/builtin-client.js');
const { runClient } = await load('src/kinds/engines/command.js');
const { mysqlInvocation } = await load('src/kinds/mysql/index.js');
export { BUILTIN_SCRIPT, net, tls };

export const TRIAL_DIR = process.env.TRIAL_DIR ?? path.join(os.tmpdir(), 'ksproxy-trial-mysql');
export const CERTS = path.join(TRIAL_DIR, 'certs');
const STATE = fs.mkdtempSync(path.join(os.tmpdir(), 'trial-state-'));
process.on('exit', () => fs.rmSync(STATE, { recursive: true, force: true }));

export const isMaria = (server) => server.startsWith('tr-ma');

// docker with its output; input goes to its stdin, env is added to its environment.
export function docker(args, { input = '', env = {} } = {}) {
  return new Promise((resolve) => {
    const child = spawn('docker', args, { env: { ...process.env, ...env } });
    const out = [];
    const err = [];
    child.stdout.on('data', (c) => out.push(c));
    child.stderr.on('data', (c) => err.push(c));
    child.on('close', (code) => resolve({ code, stdout: Buffer.concat(out).toString('utf8'), stderr: Buffer.concat(err).toString('utf8') }));
    child.stdin.on('error', () => {});
    child.stdin.end(input);
  });
}

// SQL as root on a server, inside its container, on stdin; the root password stays in the environment of the container.
export function rootSql(server, sql) {
  const client = isMaria(server)
    ? 'MYSQL_PWD="$MARIADB_ROOT_PASSWORD" exec mariadb --skip-ssl'
    : 'MYSQL_PWD="$MYSQL_ROOT_PASSWORD" exec mysql';
  return docker(['exec', '-i', server, 'sh', '-c', `${client} -uroot --default-character-set=utf8mb4 -N --batch`], {
    input: `SET NAMES utf8mb4;\n${sql}\n`,
  });
}

// Waits until a server answers on its port again (after docker start).
export async function waitReady(server) {
  const admin = isMaria(server) ? ['mariadb-admin', '--skip-ssl'] : ['mysqladmin'];
  for (let i = 0; i < 60; i += 1) {
    if ((await docker(['exec', server, ...admin, 'ping', '-h127.0.0.1', '--silent'])).code === 0) return;
    await new Promise((resolve) => { setTimeout(resolve, 2000); });
  }
  throw new Error(`${server} does not answer`);
}

export const NAMES = ['tr-my', 'tr-my-exp', 'tr-my-notls', 'tr-ma', 'tr-ma-exp', 'tr-ma-notls', 'tr-ma-plain'];
// The address of each running server on the trial network.
export const SERVERS = {};
for (const name of NAMES) {
  const r = await docker(['inspect', '-f', '{{.State.Running}} {{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}', name]);
  const [running, address] = r.stdout.trim().split(' ');
  if (running === 'true') SERVERS[name] = address;
}
if (!SERVERS['tr-my'] || !SERVERS['tr-ma']) throw new Error('the servers of the trial do not run; start them with setup.sh');

// The passwords of this run: made now, in no file and no argument.
const word = () => crypto.randomBytes(9).toString('base64url');
export const PW = {
  sha2_user: `Sha2-${word()}`,
  native_user: `Native-${word()}`,
  sha256_user: `Sha256-${word()}`,
  ed_user: `Ed-${word()}`,
  expired_user: `Expired-${word()}`,
  uni_user: `Pässwörd-日本-🔑-${word()}`,
  empty_user: '',
  file_user: `File-${word()}`,
};
export const SECRETS = Object.values(PW).filter((v) => v !== '');
// A password that no user of the trial has.
export const WRONG = `Wrong-${word()}`;

// The users of the trial: one for each login method, an expired one, one with a password outside ASCII, one with an
// empty password, and one with the FILE privilege.
function usersSql(server) {
  const ma = isMaria(server);
  const users = ['sha2_user', 'native_user', ma ? 'ed_user' : 'sha256_user', 'expired_user', 'uni_user', 'empty_user', 'file_user'];
  const list = users.map((u) => `'${u}'@'%'`).join(', ');
  return [
    `DROP USER IF EXISTS ${list};`,
    ma
      ? `CREATE USER 'sha2_user'@'%' IDENTIFIED VIA caching_sha2_password USING PASSWORD('${PW.sha2_user}');`
      : `CREATE USER 'sha2_user'@'%' IDENTIFIED WITH caching_sha2_password BY '${PW.sha2_user}';`,
    ma
      ? `CREATE USER 'native_user'@'%' IDENTIFIED BY '${PW.native_user}';`
      : `CREATE USER 'native_user'@'%' IDENTIFIED WITH mysql_native_password BY '${PW.native_user}';`,
    ma
      ? `CREATE USER 'ed_user'@'%' IDENTIFIED VIA ed25519 USING PASSWORD('${PW.ed_user}');`
      : `CREATE USER 'sha256_user'@'%' IDENTIFIED WITH sha256_password BY '${PW.sha256_user}';`,
    `CREATE USER 'expired_user'@'%' IDENTIFIED BY '${PW.expired_user}' PASSWORD EXPIRE;`,
    `CREATE USER 'uni_user'@'%' IDENTIFIED BY '${PW.uni_user}';`,
    "CREATE USER 'empty_user'@'%' IDENTIFIED BY '';",
    `CREATE USER 'file_user'@'%' IDENTIFIED BY '${PW.file_user}';`,
    `GRANT ALL ON trial.* TO ${list};`,
    "GRANT FILE ON *.* TO 'file_user'@'%';",
  ].join('\n');
}
await Promise.all(Object.keys(SERVERS).map(async (server) => {
  const r = await rootSql(server, usersSql(server));
  if (r.code !== 0) throw new Error(`the users of ${server} could not be made: ${r.stderr.trim()}`);
}));

// A request of the mysql kind to the helper.
export function request(server, fields = {}) {
  const user = fields.user ?? 'native_user';
  return {
    kind: 'mysql',
    host: SERVERS[server],
    port: 3306,
    name: 'db.trial.test',
    user,
    password: PW[user] ?? WRONG,
    database: 'trial',
    tls: 'prefer',
    caFile: null,
    readOnly: true,
    statement: 'select 1',
    ...fields,
  };
}

// The helper through runClient, as a call of the kind runs it: the request on stdin, the time limit and the output limit.
export async function helper(req, { timeoutMs = 20000, maxBytes = 1024 * 1024 * 64, withMax = false } = {}) {
  const started = Date.now();
  const result = await runClient({
    program: process.execPath,
    fixedArgs: ['--disable-sigusr1', BUILTIN_SCRIPT],
    words: [],
    env: { ...process.env, KSPROXY_STATE_DIR: STATE },
    childEnv: {},
    folderPaths: {},
    timeoutMs,
    maxBytes,
    input: JSON.stringify(withMax ? { ...req, maxBytes } : req),
  });
  return { ...result, ms: Date.now() - started };
}

// The program mysql or mariadb on a server, with the options that the mysql kind gives it. The password goes in
// MYSQL_PWD through the environment of docker, so it is in no argument.
export function program(family, server, statement, {
  user = 'native_user', password, readOnly = true, tls: mode = 'prefer', caFile = null, timeoutMs = 30000,
} = {}) {
  const target = {
    host: SERVERS[server], port: 3306, database: 'trial', user, readOnly, tls: mode, caFile, family,
  };
  const inv = mysqlInvocation(target, statement, { password: password ?? PW[user], caBundle: null });
  const args = ['exec', '-i', '-e', 'MYSQL_PWD', '-e', 'MYSQL_TEST_LOGIN_FILE=/nonexistent/no-login-file.cnf', `tr-cli-${family}`, family,
    ...inv.fixedArgs, ...inv.words];
  return new Promise((resolve) => {
    const child = spawn('docker', args, { env: { ...process.env, ...inv.childEnv } });
    const out = [];
    const err = [];
    child.stdout.on('data', (c) => out.push(c));
    child.stderr.on('data', (c) => err.push(c));
    const timer = setTimeout(() => child.kill('SIGKILL'), timeoutMs);
    child.stdin.end();
    child.on('close', (code) => {
      clearTimeout(timer);
      resolve({ exitCode: code, stdout: Buffer.concat(out).toString('utf8'), stderr: Buffer.concat(err).toString('utf8') });
    });
  });
}

// Point 9 on a text: the passwords of this run that it holds, as they are or escaped as in JSON.
export const secretsIn = (text) => SECRETS.filter((s) => text.includes(s) || text.includes(JSON.stringify(s).slice(1, -1)));

// Prints the rows, one JSON line each, then a last line that says whether a password of this run is in them.
export function report(rows) {
  const lines = rows.map((r) => JSON.stringify(r));
  for (const line of lines) console.log(line);
  const found = secretsIn(lines.join('\n'));
  console.log(JSON.stringify({ label: 'point 9: passwords of this run in this output', found: found.length }));
}

// --- packets for the stand-ins
export function packet(seq, payload) {
  const head = Buffer.alloc(4);
  head.writeUIntLE(payload.length, 0, 3);
  head[3] = seq & 0xff;
  return Buffer.concat([head, payload]);
}

// A packet reader on a socket: next() gives { seq, payload }, or null once the socket ended.
export function reader(socket) {
  let buf = Buffer.alloc(0);
  let waiting = null;
  let ended = false;
  const pump = () => {
    if (!waiting) return;
    if (buf.length >= 4 && buf.length >= 4 + buf.readUIntLE(0, 3)) {
      const len = buf.readUIntLE(0, 3);
      const p = { seq: buf[3], payload: buf.subarray(4, 4 + len) };
      buf = buf.subarray(4 + len);
      const w = waiting;
      waiting = null;
      w(p);
      return;
    }
    if (ended) {
      const w = waiting;
      waiting = null;
      w(null);
    }
  };
  socket.on('data', (c) => { buf = Buffer.concat([buf, c]); pump(); });
  for (const event of ['end', 'close', 'error']) socket.on(event, () => { ended = true; pump(); });
  return { next: () => new Promise((r) => { waiting = r; pump(); }) };
}

// A stand-in on a free port of 127.0.0.1.
export function listen(handler) {
  const server = net.createServer(handler);
  return new Promise((resolve) => { server.listen(0, '127.0.0.1', () => resolve(server)); });
}
