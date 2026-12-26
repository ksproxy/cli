// Makes expose.jsonl.gz: made-up folders, lines of `ksproxy expose` made at random (right and wrong) and what the Node
// version does with each: the two streams, the exit code, the files that changed, and, of an expose that listens, what
// it answers to a few messages before a Ctrl-C. tests/cli/expose_random.rs replays them. Run with Node 24, from the
// root of the repository, as a user or as root:
//   node rust/crates/commands/tests/random/expose.mjs [SEED] [COUNT]
import fs from 'node:fs';
import http from 'node:http';
import net from 'node:net';
import path from 'node:path';
import zlib from 'node:zlib';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.join(here, '../../../../..');
const { main } = await import(path.join(root, 'src/cli/cli.js'));
const { fakeProcess } = await import(path.join(root, 'test/start-helpers.js'));
const SSH = path.join(here, '../cli/expose-ssh.sh');
const TLS = { cert: fs.readFileSync(path.join(here, '../cli/expose-tls.crt'), 'utf8'), key: fs.readFileSync(path.join(here, '../cli/expose-tls.key'), 'utf8') };

let seed = Number(process.argv[2] ?? 1);
const COUNT = Number(process.argv[3] ?? 2000);
const random = () => {
  seed = (seed + 0x6d2b79f5) | 0;
  let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};
const pick = (list) => list[Math.floor(random() * list.length)];
const some = (list, most) => Array.from({ length: Math.floor(random() * (most + 1)) }, () => pick(list));

const ssh = (name) => ({ name, host: `${name}.example.com`, description: `${name} box`, allow: ['uptime', 'df -h'] });
const file = (at, text, mode) => ({ at, text, ...(mode === undefined ? {} : { mode }) });
const json = (at, value) => file(at, JSON.stringify(value));
const session = (targets) => file('st/session/session.json', `{"version":1,"pid":@PID@,"startedAt":"2026-11-20T00:00:00.000Z","targets":${JSON.stringify(targets)}}`);
const record = (name) => ({ kind: 'ssh', name, description: `${name} box`, allow: ['uptime', 'df -h'], host: `${name}.example.com`, socket: `@BASE@/st/s/ssh-${name}`, state: 'up' });
const LOCAL = { kind: 'local', name: 'infra', description: 'a folder', allow: ['cat *'], cwd: '@BASE@/work', path: '/usr/bin:/bin', protected: [], state: 'up' };
const INVENTORY = {
  ssh: [ssh('web1'), ssh('db1')],
  local: [{ name: 'infra', cwd: '@BASE@/work', description: 'a folder', allow: ['cat *'] }],
  redis: [{ name: 'cache', host: '192.0.2.7', description: 'a cache', passwordEnv: 'SHOP_CACHE_PASSWORD', allow: ['GET *'] }],
};
const PORTS = { portforwards: { ssh: [{ name: 'db', host: 'bastion1.example.com', to: '192.0.2.20:5432', localPort: 15432 }], kubernetes: [] } };
const TOKEN = JSON.stringify({ version: 1, sha256: 'a'.repeat(64), created: '2026-11-01T10:00:00.000Z', expires: '2999-11-01T10:00:00.000Z', revoked: null, lastUsed: null, lastAddress: null }, null, 2);
const FILES = [file('work/a.txt', 'hello a\n'), file('tls.crt', TLS.cert), file('tls.key', TLS.key, 0o600), file('junk.pem', 'not a certificate\n')];

const worlds = [
  [],
  [
    ...FILES, json('cfg/inventory.json', INVENTORY), json('cfg/projects/shop.json', { ssh: [ssh('web1'), ssh('bastion1')] }),
    json('cfg/projects/empty.json', {}), json('cfg/projects/ports.json', PORTS),
    file('st/s/ssh-web1', ''), file('st/s/ssh-db1', ''), session([record('web1'), record('db1'), LOCAL]),
  ],
  [...FILES, json('cfg/inventory.json', INVENTORY), json('cfg/projects/default.json', { ssh: [ssh('old1')] }), json('cfg/projects/shop.json', { ssh: [ssh('web1')] })],
  [
    ...FILES, file('cfg/inventory.json', '{ nope'), json('cfg/projects/shop.json', { ssh: [{ name: 'x' }] }), json('cfg/projects/ops.json', { ssh: [ssh('web1')] }),
    file('st/listen/token.json', 'not json', 0o600),
  ],
  [...FILES, file('cfg/projects', 'a file'), json('cfg/inventory.json', { ssh: [ssh('web1')] })],
  [
    ...FILES, json('cfg/inventory.json', INVENTORY), file('st/logs/audit.log/x', 'x'), file('st/listen/token.json', TOKEN, 0o600),
    file('st/session/session.json', '{ broken'),
  ],
  [...FILES, json('cfg/inventory.json', INVENTORY), json('st/listen/listen.json', { version: 1, pid: 1, addresses: ['192.0.2.20:7777'], tls: false, clients: [] })],
  [...FILES, json('cfg/projects/ports.json', PORTS), json('cfg/projects/empty.json', {}), json('cfg/inventory.json', {})],
];

const PROJECTS = ['shop', 'default', 'empty', 'ports', 'ops', 'nope', 'Bad', ''];
const ENTRIES = ['default', 'shop', 'empty', 'ports', 'nope', 'default/ssh', 'default/local', 'default/redis', 'shop/ssh', 'shop/local', 'default/ssh/db1',
  'default/ssh/web1', 'shop/ssh/bastion1', 'default/ssh/nope', 'default/ssh/*', 'default/*', '*', 'default/dns', 'default/ssh/a/b', 'a b', '', ',', 'x'.repeat(30)];
const list = () => Array.from({ length: 1 + Math.floor(random() * 2) }, () => Array.from({ length: 1 + Math.floor(random() * 2) }, () => pick(ENTRIES)).join(','));
const NAMES = ['web1', 'db1', 'infra', 'cache', 'bastion1', 'nope', ' web1 , db1', '', ','];
const flag = () => {
  const name = pick(['ssh', 'ssh', 'ssh', 'local', 'redis', 'kube', 'http']);
  const value = pick(NAMES);
  return random() < 0.5 ? [`--${name}=${value}`] : [`--${name}`, value];
};
const projectWords = () => {
  const names = Array.from({ length: random() < 0.3 ? 2 : 1 }, () => pick(PROJECTS)).join(',');
  return random() < 0.5 ? [`--project=${names}`] : ['--project', names];
};
const JUNK = ['--view', '-v', '--portforward', '--extra-ca-file', '--bogus', '-', '--', '--all=1', '--listen', '--tls-cert', '--\u001b[31m', '--project', '--ssh', '--new-token=1'];
const LISTEN = [
  ['--listen', '127.0.0.1:@PORT@'], ['--listen=127.0.0.1:@PORT@'], ['--listen', '127.0.0.1:@PORT@'], ['--listen=127.0.0.1:@PORT@'],
  ['--listen', 'web1:1'], ['--listen', '192.0.2.10:1'], ['--listen=127.0.0.1'], ['--listen=0.0.0.0:1'], ['--listen='],
];
const TLSES = [
  [], [], [], [], [], ['--tls-cert', '@BASE@/tls.crt', '--tls-key', '@BASE@/tls.key'], ['--tls-cert=@BASE@/junk.pem', '--tls-key=@BASE@/tls.key'],
  ['--tls-cert', '@BASE@/none', '--tls-key', '@BASE@/tls.key'], ['--tls-cert', '@BASE@/tls.crt'], ['--tls-key', 'a', '--tls-key', 'b'], ['--tls-cert', '@BASE@/work', '--tls-key', 'x'],
];

// Lines that mostly listen.
const GOOD = [
  ['--all'], ['--all-projects', '--all'], ['--ssh', 'db1'], ['--ssh=web1,db1', '--local', 'infra'], ['--redis=cache'], ['default'], ['default/ssh'],
  ['shop,default/local'], ['default/ssh/web1', 'default/redis/cache'], ['--project', 'shop', '--all'], ['--project=shop,default', '--all'],
  ['--project=default,ports,shop', '--all'], ['--project', 'shop', '--ssh=web1'], ['default', 'shop/ssh/bastion1'],
];
function goodLine() {
  return ['expose', ...pick(GOOD), '--listen', '127.0.0.1:@PORT@', ...pick([[], [], [], ['--new-token'], ['--tls-cert', '@BASE@/tls.crt', '--tls-key', '@BASE@/tls.key']])];
}

function line() {
  const what = pick(['all', 'all', 'flags', 'flags', 'list', 'list', 'mix', 'none']);
  const parts = [];
  if (random() < 0.3) parts.push(projectWords());
  if (random() < 0.15) parts.push(['--all-projects']);
  if (what === 'all') parts.push(['--all']);
  if (what === 'flags') parts.push(flag(), ...(random() < 0.3 ? [flag()] : []));
  if (what === 'list') parts.push(list());
  if (what === 'mix') parts.push(...some([['--all'], flag(), list(), projectWords(), ['--all-projects']], 4));
  if (random() < 0.93) parts.push(pick(LISTEN));
  parts.push(pick(TLSES));
  if (random() < 0.25) parts.push(['--new-token']);
  if (random() < 0.08) parts.push([pick(JUNK)]);
  // In any order: the value of a flag stays behind it.
  for (let i = parts.length - 1; i > 0; i -= 1) {
    const j = Math.floor(random() * (i + 1));
    [parts[i], parts[j]] = [parts[j], parts[i]];
  }
  return ['expose', ...parts.flat()];
}

const fill = (text, base) => text.replaceAll('@BASE@', base).replaceAll('@PID@', String(process.pid));
function build(world, base) {
  for (const one of world) {
    const at = path.join(base, one.at);
    fs.mkdirSync(path.dirname(at), { recursive: true });
    fs.writeFileSync(at, fill(one.text, base));
    fs.chmodSync(at, one.mode ?? 0o644);
    for (let dir = path.dirname(at); dir !== base; dir = path.dirname(dir)) fs.chmodSync(dir, 0o755);
  }
}

// What differs from run to run.
const steady = (text, base, port) => text
  .replaceAll(base, '@BASE@')
  .replaceAll(`127.0.0.1:${port}`, '127.0.0.1:@PORT@')
  .replaceAll(`(pid ${process.pid})`, '(pid @PID@)')
  .replace(/ksp_[A-Za-z0-9_-]{43}/g, '@TOKEN@')
  .replace(/[0-9a-f]{64}/g, '@HASH@')
  .replace(/\d{4}-\d\d-\d\d/g, '@DATE@')
  .replace(/(?<![0-9])\d\d:\d\d:\d\d(\.\d+Z)?/g, '@TIME@')
  .replace(/\.\d+\.[0-9a-f]{12}\.tmp/g, '.@TMP@');

// Of a log, what a line says that does not differ from run to run.
const rows = (text) => text.split('\n').filter(Boolean).map((one) => {
  const e = JSON.parse(one);
  return [e.event, e.message, e.tool, e.target, e.decision, e.from].map((field) => field ?? '').join('|');
}).join('\n');

function snapshot(base, port) {
  const out = {};
  const walk = (dir) => {
    for (const name of fs.readdirSync(dir).sort()) {
      const at = path.join(dir, name);
      const stat = fs.lstatSync(at);
      const mode = (stat.mode & 0o777).toString(8);
      const key = path.relative(base, at);
      if (stat.isDirectory()) {
        out[key] = `dir ${mode}`;
        walk(at);
      } else {
        const text = fs.readFileSync(at, 'utf8');
        out[key] = `${mode} ${steady(key.endsWith('audit.log') ? rows(text) : text, base, port)}`;
      }
    }
  };
  walk(base);
  return out;
}

const freePort = () => new Promise((resolve) => {
  const server = net.createServer();
  server.listen(0, '127.0.0.1', () => {
    const { port } = server.address();
    server.close(() => resolve(port));
  });
});

// The messages that are sent to an expose that listens.
const call = (name, args) => ['tools/call', { name, arguments: args }];
const PATHS = ['/mcp', '/mcp', '/mcp', '/p/shop/mcp', '/p/default/mcp', '/p/empty/mcp', '/p/ports/mcp', '/p/nope/mcp'];
const MESSAGES = [
  ['initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'agent', version: '1' } }], ['ping', {}], ['tools/list', {}], call('list_targets', {}), call('ssh_exec', { server: 'web1', command: 'uptime' }),
  call('ssh_exec', { server: 'db1', command: 'df -h' }), call('ssh_exec', { server: 'nope', command: 'uptime' }), call('ssh_exec', { server: 'bastion1', command: 'rm x' }),
  call('local_exec', { target: 'infra', command: 'cat a.txt' }), call('redis_command', { target: 'cache', command: 'GET k' }), call('nope', {}),
];

const post = (port, target, token, message) => new Promise((resolve) => {
  const req = http.request({
    host: '127.0.0.1', port, method: 'POST', path: target, agent: false,
    headers: { authorization: `Bearer ${token}`, 'content-type': 'application/json' },
  }, (res) => {
    let text = '';
    res.setEncoding('utf8');
    res.on('data', (chunk) => { text += chunk; });
    res.on('end', () => resolve([res.statusCode, text]));
  });
  req.on('error', () => resolve([0, '']));
  req.end(JSON.stringify(message));
});

const base = fs.realpathSync(fs.mkdtempSync('/tmp/ksc-mk-'));
const cases = [];
let listened = 0;
for (let n = 0; n < COUNT; n += 1) {
  const good = random() < 0.2;
  const index = good ? pick([1, 1, 1, 1, 2, 5]) : pick([0, 1, 1, 1, 1, 1, 2, 3, 4, 5, 6, 7]);
  const folder = path.join(base, 'w');
  fs.rmSync(folder, { recursive: true, force: true });
  fs.mkdirSync(folder);
  build(worlds[index], folder);
  const port = await freePort();
  const args = good ? goodLine() : line();
  const tty = random() < (good ? 0.95 : 0.85);
  const env = {
    PATH: process.env.PATH, KSPROXY_CONFIG_DIR: `${folder}/cfg`, KSPROXY_STATE_DIR: `${folder}/st`, KSPROXY_SSH: SSH, NO_COLOR: '1',
    SHOP_CACHE_PASSWORD: 'made-up',
  };
  const before = snapshot(folder, port);
  const proc = fakeProcess();
  proc.stdout.isTTY = tty;
  proc.exit = () => {};
  const real = args.map((word) => word.replaceAll('@BASE@', folder).replaceAll('@PORT@', String(port)));
  let code;
  const done = main(real, env, { process: proc }).then((got) => { code = got; });
  const ready = () => /^\[listen\] (?:token from .*\n(?:.*\/mcp\n)+|a new token was made; it is shown only now\n(?:claude .*"\n)+)/m.test(proc.stdout.text);
  for (let i = 0; i < 2000 && code === undefined && !ready(); i += 1) await new Promise((r) => setTimeout(r, 5));
  const sent = [];
  if (code === undefined) {
    if (!ready()) throw new Error(`neither ends nor listens: ${JSON.stringify(args)}\n${proc.stdout.text}${proc.stderr.text}`);
    listened += 1;
    const tls = proc.stdout.text.includes('(https)');
    const token = /Bearer (ksp_[A-Za-z0-9_-]{43})"/.exec(proc.stdout.text)?.[1] ?? 'ksp_none';
    // Over TLS only the lines are compared.
    for (let i = 0; i < (tls ? 0 : 4); i += 1) {
      const target = pick(PATHS);
      const [method, params] = pick(MESSAGES);
      const [status, body] = await post(port, target, token, { jsonrpc: '2.0', id: i, method, params });
      sent.push({ path: target, method, params, status, body: steady(body, folder, port) });
    }
    proc.emit('SIGINT');
    await done;
  }
  const after = snapshot(folder, port);
  const changed = {};
  for (const key of new Set([...Object.keys(before), ...Object.keys(after)])) if (before[key] !== after[key]) changed[key] = after[key] ?? null;
  cases.push({ world: index, args, tty, code, out: steady(proc.stdout.text, folder, port), err: steady(proc.stderr.text, folder, port), changed, sent });
}
fs.rmSync(base, { recursive: true, force: true });
const text = [{ worlds }, ...cases].map((one) => JSON.stringify(one)).join('\n');
fs.writeFileSync(path.join(here, 'expose.jsonl.gz'), zlib.gzipSync(`${text}\n`, { level: 9 }));
console.log(`${cases.length} lines, ${listened} listened`);
process.exit(0);
