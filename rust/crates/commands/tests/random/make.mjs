// Makes cases.jsonl.gz: made-up folders, command lines made at random (right and wrong) and what the Node version
// answers to each: the two streams, the exit code and the files that the command changed. The Rust test
// tests/cli/random.rs replays them. Run with Node 24, from the root of the repository:
//   node rust/crates/commands/tests/random/make.mjs [SEED] [COUNT]
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.join(here, '../../../../..');
const { main } = await import(path.join(root, 'src/cli/cli.js'));
const { BIN_PATH } = await import(path.join(root, 'src/start/start.js'));
const PROGRAM = '/opt/ksproxy/ksproxy';
const SSH = path.join(here, '../cli/fake-ssh.sh');
// The one that also makes the shared connections that doctor opens.
const MASTER = path.join(here, '../cli/ssh-master.sh');

let seed = Number(process.argv[2] ?? 1);
const COUNT = Number(process.argv[3] ?? 3000);
const random = () => {
  seed = (seed + 0x6d2b79f5) | 0;
  let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};
const pick = (list) => list[Math.floor(random() * list.length)];
const some = (list, most) => Array.from({ length: Math.floor(random() * (most + 1)) }, () => pick(list));

const ssh = (name, allow = ['uptime', 'df -h', 'systemctl status *']) => ({ name, host: `${name}.example.com`, allow });
const INVENTORY = {
  reviewers: { r1: { baseUrl: 'http://127.0.0.1:9/v1/', model: 'm' } },
  targets: {
    ssh: [
      { ...ssh('web1'), review: { reviewer: 'r1', policy: 'read-only' }, description: 'production web box' },
      ssh('web2', 'any'),
      { ...ssh('jmp', ['uptime']), jumps: ['ssh -i .ssh/key user@bastion1'] },
      ssh('slow', ['regex((a+)+)', 'regex(uptime.*)']),
      { ...ssh('forwarded'), portforward: 'db' },
    ],
    kubernetes: [{ name: 'lab', kubeconfig: '@BASE@/kube.yaml', proxyPort: 18001, allow: ['get ...'], block: ['delete ...'] }],
    local: [{ name: 'infra', cwd: '@BASE@/work', allow: ['cat *', 'ls ...'], protect: ['vault'] }],
    postgres: [{ name: 'orders', host: 'db1.example.com', database: 'shop', user: 'agent_ro', passwordEnv: 'SHOP_DB_PASSWORD', allow: ['select ...'] }],
    redis: [{ name: 'cache', host: '192.0.2.7', allow: ['GET *'] }],
    http: [{ name: 'grafana', url: 'https://grafana.example.com', allow: ['GET /api/...'] }],
  },
  portforwards: {
    ssh: [
      { name: 'db', target: 'web1', to: 'db.internal:5432', localPort: 15432, description: 'the database' },
      { name: 'spare', target: 'web1', to: 'spare.internal:80' },
    ],
  },
};

const entry = (ts, extra) => ({ ts, ...extra });
const VALUES = ['web1', 'lab', '', 'a b', 'x'.repeat(50), '\u001b[31mred', 'ü😀', 0, -1, 1.5, true, null, [], ['a'], {}, { toString: 1 }];
const EVENTS = ['call', 'call', 'call', 'call_start', 'list', 'session_start', 'session_stop', 'target_up', 'target_down', 'target_skipped', 'mystery', 'said', 'portforward_open', 'review'];
function logEntry(i) {
  const e = entry(pick(['2026-11-20T12:00:05.000Z', '2026-11-21T23:59:59.999Z', 'x', 5, undefined]), {
    event: pick(EVENTS), tool: pick(['ssh_exec', 'kubectl', 'local_exec', 'sql_query', 'nope']),
    kind: pick(['ssh', 'kube', 'loc', 'pg', 'fwd', 'zz', undefined]), target: pick(['web1', 'lab', 'warehouse-eu', 'infra', pick(VALUES)]),
    command: pick([`cmd ${i}`, 'uptime', pick(VALUES)]), decision: pick(['allowed', 'refused', 'reviewed', undefined]),
    rule: pick(['uptime', undefined, pick(VALUES)]), short: pick(['not on allowlist', undefined, pick(VALUES)]),
    exitCode: pick([0, 1, null, undefined]), durationMs: pick([3, 120, 61000, 'x', undefined]),
    stdoutBytes: pick([0, 7, 123456, undefined]), stderrBytes: pick([0, undefined]),
    callId: pick([undefined, `c${i}`, '3f9a1c0b7d2e4a65']), from: pick([undefined, '192.0.2.10', 'agent']),
    message: pick([undefined, 'connection lost', pick(VALUES)]),
  });
  for (const key of Object.keys(e)) if (random() < 0.08) delete e[key];
  return JSON.stringify(e);
}
const logText = (n) => Array.from({ length: n }, (_, i) => (random() < 0.05 ? 'not json' : logEntry(i))).join('\n') + '\n';

const session = (targets, extra = {}) => JSON.stringify({ version: 1, pid: '@PID@', startedAt: '2026-11-20T00:00:00.000Z', targets, ...extra })
  .replace('"@PID@"', '@PID@');
const sshRecord = (name, state = 'up', folder = 'st') => ({ kind: 'ssh', name, description: '', allow: [], host: `${name}.example.com`, socket: `@BASE@/${folder}/s/ssh-${name}`, state });
const SAMPLE_TOKEN = JSON.stringify({ version: 1, sha256: 'a'.repeat(64), created: '2026-11-01T10:00:00.000Z', expires: '2999-11-01T10:00:00.000Z', revoked: null, lastUsed: null, lastAddress: null }, null, 2);

const file = (at, text, mode) => ({ at, text, ...(mode === undefined ? {} : { mode }) });
const json = (at, value) => file(at, JSON.stringify(value));
// Credentials from every kind of source, set and not set, good and bad.
const key = (from, name) => ({ from, key: name });
const http = (name, credentials) => ({ name, baseUrl: `https://${name}.example.com/`, credentials, allow: ['GET /x'] });
const CREDENTIALS = {
  reviewers: { gpt: { baseUrl: 'https://api.example.com/v1/', model: 'm', credentials: { apiKey: key('env', 'REVIEW_KEY') } }, old: { baseUrl: 'https://api.example.com/v1/', model: 'm', keyEnv: 'OLD_KEY' }, bare: { baseUrl: 'https://api.example.com/v1/', model: 'm' } },
  secrets: { CMD_TOKEN: { command: ['printf', 'x'] } },
  targets: {
    ssh: [
      { name: 'a', host: 'a.example.com', allow: ['uptime'], credentials: { identityFile: key('file', '@BASE@/kube.yaml'), password: key('env', 'WEB_PW') } },
      { name: 'b', host: 'b.example.com', allow: ['uptime'], passwordEnv: 'TWO_LINES' },
      { name: 'c', host: 'c.example.com', allow: ['uptime'], identityFile: '~/no-such-key' },
    ],
    http: [
      http('jira', { token: key('env', 'JIRA_TOKEN') }), http('grafana', { token: { from: 'bash', args: 'printf x' } }),
      http('wiki', { headers: { 'X-Key': key('file', '@BASE@/kube.yaml'), 'X-Other': key('env', 'BLANK') } }),
      http('nope', { token: key('secret', 'NOPE') }), http('cmd', { token: key('env', 'CMD_TOKEN') }),
      { name: 'old', baseUrl: 'https://old.example.com/', auth: { bearerEnv: 'CMD_TOKEN' }, allow: ['GET /x'] },
    ],
    redis: [{ name: 'cache', allow: ['GET x'], credentials: { uri: key('env', 'BAD_URI') } }],
    command: [{ name: 'deploy', program: '/bin/echo', env: { TOKEN: key('env', 'WEB_PW'), OTHER: 'plain', OLD: { fromEnv: 'WEB_PW' } }, args: ['x'], allow: ['x'] }],
    postgres: [{ name: 'shop', host: 'db1.example.com', database: 'shop', allow: ['select 1'], credentials: { user: 'report', password: key('env', 'WEB_PW') } }],
  },
  portforwards: {
    ssh: [{ name: 'pf', host: 'bastion2.example.com', to: 'db2.example.com:5432', localPort: 15432, credentials: { password: key('env', 'PF_PW') } }],
    kubernetes: [{ name: 'pk', kubeconfig: '@BASE@/kube.yaml', to: 'db.shop.svc:5432', localPort: 15433 }],
  },
};
const SET = { WEB_PW: 'a-password', TWO_LINES: 'one\ntwo', BLANK: '  ', BAD_URI: 'garbage', REVIEW_KEY: 'k-value' };

const worlds = [
  [],
  [
    json('cfg/inventory.json', INVENTORY), file('kube.yaml', 'apiVersion: v1\n'), file('work/a.txt', 'a\n'), file('work/vault/x', 'x\n'),
    json('cfg/projects/shop.json', { ssh: [ssh('bastion1')], mcp: [{ name: 'jira', url: 'https://jira.example.com/mcp', allow: ['search_*'] }] }),
    json('cfg/projects/ops.json', { kubernetes: [{ name: 'ops', kubeconfig: '@BASE@/kube.yaml', proxyPort: 18002, allow: ['get ...'] }] }),
    file('st/s/ssh-web1', ''),
    file('st/session/session.json', session([sshRecord('web1'), sshRecord('web2'), { kind: 'local', name: 'infra', allow: [], cwd: '@BASE@/work', state: 'up' }, { kind: 'mystery', name: 'm', allow: [], state: 'up' }], { selected: [{ kind: 'kubernetes', name: 'lab' }, { kind: 'ssh', name: 'web1' }] })),
    file('st/p/shop/s/ssh-bastion1', ''),
    file('st/p/shop/session/session.json', session([sshRecord('bastion1', 'up', 'st/p/shop'), { kind: 'mcp', name: 'jira', allow: [], state: 'down', reason: 'login expired' }])),
    file('st/logs/audit.log', logText(120)), file('st/logs/audit-20261120-100000.log', logText(40)),
    file('st/logs/audit-20261120-110000.log', logText(40)), file('st/p/shop/logs/audit.log', logText(30)),
    file('st/listen/token.json', SAMPLE_TOKEN, 0o600),
    json('st/listen/listen.json', { version: 1, pid: 1, addresses: ['192.0.2.20:7777'], tls: false, clients: [] }),
  ],
  [json('cfg/inventory.json', { ssh: [ssh('web1')] }), json('cfg/projects/default.json', { ssh: [ssh('old1')] })],
  [
    file('cfg/inventory.json', '{\n  "ssh": [ nope ] }'), file('cfg/projects/aaa.json', '[1]'), json('cfg/projects/zzz.json', { ssh: [{ name: 'x' }] }),
    json('cfg/projects/ok.json', { ssh: [ssh('web1')] }), file('st/listen/token.json', 'not json', 0o600), file('st/p/default/x', ''),
  ],
  [file('cfg/projects', 'a file'), file('st/logs/audit.log', logText(10)), file('st/session/session.json', '{ broken')],
  [file('cfg/inventory.json', JSON.stringify({ targets: { ssh: [ssh('web1')] } }), 0o666)],
  [json('cfg/inventory.json', CREDENTIALS), json('cfg/projects/shop.json', { targets: { http: [http('jira', { token: key('env', 'JIRA_TOKEN') })] } }), file('kube.yaml', 'x\n')],
  // For doctor: targets that open without a network, and targets that cannot open.
  [
    json('cfg/inventory.json', {
      targets: {
        ssh: [ssh('web1'), ssh('web2', []), { ...ssh('jmp', ['uptime']), jumps: ['ssh user@bastion1'] }],
        local: [{ name: 'infra', cwd: '@BASE@/work', allow: ['cat *'] }, { name: 'gone', cwd: '@BASE@/nowhere', allow: [] }, { name: 'keys', cwd: '@BASE@/keys', allow: ['ls'] }],
        command: [{ name: 'deploy', program: '/bin/echo', args: ['x'], allow: ['x'] }, { name: 'lost', program: '@BASE@/no-program', args: ['x'], allow: ['x'] }],
        http: [http('jira', { token: key('env', 'JIRA_TOKEN') })],
      },
      portforwards: {
        ssh: [
          { name: 'db', target: 'web1', to: 'db1.example.com:5432', localPort: 15432 },
          { name: 'far', host: 'bastion2.example.com', to: 'db2.example.com:5432', localPort: 15433 },
          { name: 'near', host: 'bastion1.example.com', to: 'db2.example.com:5432', localPort: 15434, identityFile: '@BASE@/keys/k' },
        ],
      },
    }),
    json('cfg/projects/shop.json', { ssh: [ssh('web1'), ssh('old1')] }),
    json('cfg/projects/live.json', { ssh: [ssh('web1')] }),
    file('st/p/live/session/session.json', session([])),
    file('work/a.txt', 'a\n'), file('keys/k', 'a made-up key\n', 0o600),
  ],
];
const DOCTOR = worlds.length - 1;
const RUN = ['--ssh', 'web1', '--ssh=web2,jmp', '--local', 'infra', '--local=gone,keys', '--command=deploy', '--http=jira', 'lost', 'deploy', 'web1', 'jmp', 'infra', 'nope', '--all', '-v'];

const PROJECT = ['--project', '--project=shop', '--project=default', '--project=ops', '--project=nope', '--project=', '--project=Bad', '--project=a,b', '--project=a,a', 'shop', 'default', '--all-projects'];
const JUNK = ['', '-', '--', 'x', '--bogus', '=', '--all-projects=1', '\u001b[2J', 'ü', 'a\nb', '--help', '-h'];
const KINDS = ['ssh', 'kube', 'kubernetes', 'local', 'pg', 'postgres', 'redis', 'http', 'mcp', 'es', 'db'];
const NAMES = ['web1', 'web2', 'jmp', 'slow', 'forwarded', 'lab', 'infra', 'orders', 'cache', 'grafana', 'bastion1', 'nope', '--project', '--project=shop'];
const COMMANDS = ['uptime', 'df', '-h', 'rm', '-rf', '/', 'ls', 'cat', 'a.txt', 'vault/x', '/etc/hosts', 'get', 'pods', 'secrets', 'delete', 'systemctl', 'status', 'nginx', 'select 1', 'select', '1', 'GET', 'k', '/api/x', 'ls;', '"', 'aaaaaaaaaaaaaaaaaaaaaaaaaaaa!', '--all-projects', '=x'];
const START = ['--ssh', '--ssh=web1', '--kube', 'lab', '--local=', '--all', '-v', '--verbose', '--view', '-i', '--interactive', '--log-format', '--log-format={time}', '--log-format=json', '--log-format={no}', '{kind}', '--extra-ca-file', '--extra-ca-file=/x/ca.pem', '--extra-ca-file=rel', '--extra-ca-file=', '~/ca.pem', '--listen', '--listen=1.2.3.4:5', '--new-token', '--tls-cert', '--tls-key=k', '--portforward', 'db', '--pg=a, b', 'web1', ','];
const LOG = ['-n', '1', '2', '7', '0', '5000', '5001', 'abc', '--denied', '--json', '--from', '192.0.2.10', 'agent', '--log-format', '--log-format=json', '--log-format', '{time} {status} {name} {command}', '{id}|{kind}|{project}|{target}|{duration}|{date}|{tool}', '{nope}', '{'];

function line() {
  const command = pick(['secrets', 'secrets', 'secrets', 'list', 'list', 'check', 'check', 'check', 'check', 'log', 'log', 'log', 'status', 'token', 'init', 'mcp-template', 'start', 'doctor', 'open', 'open', 'portforward', 'expose', 'expose', 'validate', 'mcp', '--version', '--help', '-h', 'nope', '']);
  const maybe = (list, chance = 0.35) => (random() < chance ? some(list, 2) : []);
  const mix = (...parts) => {
    const words = parts.flat();
    if (random() < 0.08) words.splice(Math.floor(random() * (words.length + 1)), 0, pick(JUNK));
    return words;
  };
  switch (command) {
    case 'list': return mix(command, maybe(PROJECT), maybe(KINDS, 0.5), maybe(PROJECT, 0.15));
    case 'check': return mix(command, maybe(PROJECT), pick(KINDS), pick(NAMES), [pick(COMMANDS), ...some(COMMANDS, 2)].slice(0, random() < 0.05 ? 0 : 3));
    case 'log': return mix(command, maybe(PROJECT), some(LOG, 4));
    case 'status': case 'init': return mix(command, maybe(PROJECT, 0.6));
    case 'token': return mix(command, maybe(['revoke'], 0.5), maybe(PROJECT, 0.1));
    case 'mcp-template': return mix(command, maybe(['claude', 'codex', 'gemini', 'cline', 'json'], 0.9), maybe(PROJECT), maybe(['claude', 'codex', 'gemini', 'cline', 'json', 'x'], 0.15));
    // Only lines that end as a usage error or as the text of the moved options: nothing is opened.
    case 'start': case 'doctor': return [command, ...maybe(PROJECT), ...some(START, 4), '--bogus', '--bogus'];
    case 'open': return ['doctor', ...pick([[], [], ['--project=shop'], ['--project', 'shop,default'], ['--all-projects'], ['--project=live'], ['--project=live,shop'], ['--project=nope']]), ...some(RUN, 3)];
    // Only lines that end by themselves: with a terminal, one that names a port forward that is none.
    case 'portforward': return mix(command, maybe(PROJECT), some(['--all', '--ssh', '--kube=x', '--portforward', '-v', '--view', '--all=1', '--extra-ca-file', '--log-format', 'db', 'spare', 'x', '--bogus'], 2), 'nope');
    // Only lines that are refused: no listener is named that can listen.
    case 'expose': return mix(command, some(['--all', '--all', '--all-projects', '--project=shop', '--project', 'shop,default', 'default', 'default/ssh', 'default/ssh/web1,shop', 'shop/*', 'ops/kube', 'nope', 'ssh/x/y/z', '--ssh', 'web1', '--ssh=nope', '--ssh=', '--local=infra', '--kube=lab', '--view', '--portforward', '--tls-cert', '--tls-key=k', '--new-token', '-v', '--listen'], 4), pick(['--listen=web1:1', '--listen=web1:1', '--listen=web1:1', '--listen=', '--new-token']));
    case 'validate': return mix(command, maybe(PROJECT), maybe(['x', '--all', '\u001b', '--verbose', '--all-projects'], 0.3));
    case 'mcp': return [command, ...maybe(PROJECT), pick(['--all', '--all-project', '--all-projects=x'])];
    case 'secrets': return mix(command, some(['set', 'forget', 'list', 'TOKEN', 'PATH', 'lower', 'KSPROXY_X', 'shop/web1', 'Shop/a', 'shop/', 'a/b/c', 'v', 'sk-live-x', '', '--from-file', '--from-file=', '/nowhere', '--help', '-h', '--project'], 4), maybe(['x', '--from-file'], 0.1));
    case '': return some(['--help', 'x'], 1);
    default: return mix(command, maybe(PROJECT, 0.2));
  }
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
const steady = (text, base) => text
  .replaceAll(base, '@BASE@')
  .replaceAll(`session pid ${process.pid},`, 'session pid @PID@,')
  .replaceAll(`(pid ${process.pid})`, '(pid @PID@)')
  .replace(/\d{4}-\d\d-\d\d/g, '@DATE@')
  .replace(/(?<![0-9])\d\d:\d\d:\d\d(\.\d+Z)?/g, '@TIME@')
  .replace(/\.\d+\.[0-9a-f]{12}\.tmp/g, '.@TMP@');

function snapshot(base) {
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
      } else out[key] = `${mode} ${steady(fs.readFileSync(at, 'utf8'), base)}`;
    }
  };
  walk(base);
  return out;
}

process.umask(0o022);
const cases = [];
for (let i = 0; i < COUNT; i += 1) {
  const args = line().filter((word, at) => at > 0 || word !== undefined);
  const opens = args[0] === 'doctor' && args.at(-1) !== '--bogus';
  const world = opens ? DOCTOR : args[0] === 'validate' ? pick([6, 6, 6, 1, 0, 3, 5]) : args[0] === 'log' || args[0] === 'status' || args[0] === 'check' ? pick([1, 1, 1, 1, 0, 2, 3, 4]) : Math.floor(random() * worlds.length);
  const extra = {};
  if (opens) {
    if (random() < 0.3) extra.KSPROXY_FAKE_FAIL = pick(['web1.example.com', 'web2.example.com', 'bastion2.example.com']);
    if (random() < 0.5) extra.JIRA_TOKEN = 'jira-value';
  }
  if (world === 6) {
    for (const [name, value] of Object.entries(SET)) if (random() < 0.7) extra[name] = value;
    if (random() < 0.3) extra.JIRA_TOKEN = 'jira-value';
  }
  if (random() < 0.3) extra.TERM = pick(['dumb', 'xterm']);
  if (random() < 0.15) extra.NO_COLOR = '1';
  if (random() < 0.1) extra.KSPROXY_PROJECT = pick(['shop', 'Bad Name', 'default']);
  const tty = random() < 0.25;
  const stdin = args[0] === 'portforward' && random() < 0.8;
  const columns = tty ? pick([undefined, 20, 50, 80, 200]) : undefined;

  const base = fs.realpathSync(fs.mkdtempSync('/tmp/ksm-'));
  build(worlds[world], base);
  const env = { PATH: process.env.PATH, KSPROXY_CONFIG_DIR: `${base}/cfg`, KSPROXY_STATE_DIR: `${base}/st`, KSPROXY_SSH: opens ? MASTER : SSH, ...extra };
  const stream = () => ({ text: '', isTTY: false, columns: undefined, write(t) { this.text += t; return true; } });
  const stdout = stream();
  stdout.isTTY = tty;
  stdout.columns = columns;
  const stderr = stream();
  const proc = { stdout, stderr, stdin: { isTTY: stdin }, env, execPath: PROGRAM, exit() {}, on() {}, off() {}, removeListener() {} };
  stdout.on = () => {};
  stdout.off = () => {};
  const before = snapshot(base);
  let code;
  try {
    code = await main(args, env, { process: proc });
  } catch (err) {
    stderr.write(`ksproxy: ${err?.message ?? err}\n`);
    code = 1;
  }
  const after = snapshot(base);
  const changed = {};
  for (const key of new Set([...Object.keys(before), ...Object.keys(after)])) {
    if (before[key] !== after[key]) changed[key] = after[key] ?? null;
  }
  // The program file of the Node version takes no flag of Node and has no script.
  const own = (text) => text.replaceAll(` --disable-sigusr1 ${BIN_PATH} `, ' ')
    .replaceAll(`"--disable-sigusr1",\n        ${JSON.stringify(BIN_PATH)},\n        `, '');
  cases.push({ world, args, opens, stdin, env: extra, tty, columns, code, out: steady(own(stdout.text), base), err: steady(stderr.text, base), changed });
  fs.rmSync(base, { recursive: true, force: true });
}

const lines = [JSON.stringify({ worlds }), ...cases.map((c) => JSON.stringify(c))];
fs.writeFileSync(path.join(here, 'cli.jsonl.gz'), zlib.gzipSync(`${lines.join('\n')}\n`, { level: 9 }));
const codes = cases.reduce((all, c) => ({ ...all, [c.code]: (all[c.code] ?? 0) + 1 }), {});
console.log(cases.length, 'cases', JSON.stringify(codes), 'first words', new Set(cases.map((c) => c.args[0])).size);
