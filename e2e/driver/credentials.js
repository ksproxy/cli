// The "credentials" object against the real servers (docs/SECRETS.md), in a project of its own in each group, beside
// the old fields of the main inventory: keys, kubeconfigs and Kafka client files remembered with ksproxy secrets set
// --from-file or read by a bash source, a database login from a variable and the store, ksproxy doctor, ksproxy
// validate, ksproxy reconnect, and a start that is killed with SIGKILL. The owner's side runs in a pseudo-terminal
// (script), where the driver types the passphrase of the store, made for this run: the runner has no keychain. Nothing
// that is printed, logged or answered may hold a secret of the run or the path of a private file.
import { spawn } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { inventory } from './inventory.js';
import {
  StdioClient, clip, processes, stdoutOf, waitFor,
} from './lib.js';
import { STATE, auditEntries, pidsOf } from './session.js';
import { lineRe, runSsh } from './tunnels.js';

const HOME = os.homedir();
const PROJECT = 'creds';
const CHECK_PROJECT = 'creds-check';
const PROJECT_DIR = path.join(STATE, 'p', PROJECT);
const PRIVATE_DIR = path.join(PROJECT_DIR, 'session', 'private');
const FIXTURES = path.join(HOME, 'e2e-fixtures');
// A path of a private file: of the session folder, or of the temporary folder of doctor or portforward.
const PRIVATE_PATH = /session\/private|\/private\/[^\s"']*\.(kubeconfig|identityFile|clientConfig)/;
// The text of a bash source of this file: no output may repeat it.
const BASH_ARGS = /cat \/(secrets|kube)\//;
const SESSION_PLACE = 'the session folder while running';
const BAD_KUBECONFIG = 'E2E_BAD_KUBECONFIG: clusters[0].cluster.certificate-authority is a relative path; use certificate-authority-data or an absolute path';

const secret = (key) => ({ from: 'secret', key });
const bash = (args) => ({ from: 'bash', args });
const entry = (kind, name) => {
  const { passwordEnv, tunnel, ...rest } = inventory[kind].find((target) => target.name === name);
  return { ...structuredClone(rest), tunnel: structuredClone(tunnel) };
};

// The Host names of web1 for the keys from a source. The configuration of the runner gives them no IdentityFile, so
// only the key that ksproxy passes can log in.
const SSH_HOSTS = ['web1-store', 'web1-crlf', 'web1-bash', 'web1-app', 'web1-tun'];

const sshTarget = (name, host, identityFile, extra = {}) => ({
  name, host, credentials: { identityFile }, description: 'web1 with a key from a source', allow: ['uptime', 'hostname'], ...extra,
});
const pgTarget = (name, base, password, extra = {}) => {
  const {
    user, tunnel, ...rest
  } = entry('postgres', base);
  return {
    ...rest, name, ...(tunnel === undefined ? {} : { tunnel }), credentials: { user: { from: 'env', key: 'SHOP_DB_USER' }, password }, ...extra,
  };
};
const tunnelled = () => {
  const target = pgTarget('pg-tunnel-store', 'pg-tunnel', secret('E2E_DB_PASSWORD'));
  return { ...target, tunnel: { ...target.tunnel, host: 'web1-tun', credentials: { identityFile: secret('E2E_SSH_KEY') } } };
};
const kafkaTarget = (name, clientConfig) => {
  const { clientConfig: old, ...rest } = entry('kafka', 'kafka-prod');
  delete rest.tunnel;
  return { ...rest, name, credentials: { clientConfig } };
};
const kubeTarget = (name, proxyPort, kubeconfig) => ({
  name, proxyPort, credentials: { kubeconfig }, description: `lab cluster, ${name}`, allow: ['get ...'],
});

// Per group: the targets of the project, by kind, with the label of each kind; the values to remember (name, and how);
// the port forwards; the target that a start after a kill opens alone, one without a private file.
export const PROJECTS = {
  a: {
    targets: {
      ssh: [
        sshTarget('store-web1', 'web1-store', secret('E2E_SSH_KEY')),
        sshTarget('crlf-web1', 'web1-crlf', secret('E2E_SSH_KEY_CRLF')),
        sshTarget('bash-web1', 'web1-bash', bash('cat /secrets/id_ed25519')),
        sshTarget('store-app1', 'web1-app', secret('E2E_SSH_KEY'), { jumps: [...entry('ssh', 'app1').jumps] }),
      ],
      postgres: [
        pgTarget('pg-store', 'shop-db', secret('E2E_DB_PASSWORD')),
        pgTarget('pg-bash', 'shop-db', bash('cat /secrets/shop_db_password')),
        tunnelled(),
      ],
    },
  },
  b: {
    targets: {
      kafka: [
        kafkaTarget('kafka-store', secret('E2E_KAFKA_CLIENT')),
        kafkaTarget('kafka-bash', bash('cat /secrets/kafka-read.properties')),
        kafkaTarget('kafka-file', { from: 'file', key: '~/secrets/kafka-read.properties' }),
      ],
    },
  },
  c: {
    targets: {
      kubernetes: [
        kubeTarget('lab-store', 8101, secret('E2E_KUBECONFIG')),
        kubeTarget('lab-bash', 8102, bash('cat /kube/lab-viewer.yaml')),
        kubeTarget('lab-bad', 8103, secret('E2E_BAD_KUBECONFIG')),
        kubeTarget('lab-file', 8104, { from: 'file', key: '~/.kube/lab-viewer.yaml' }),
      ],
    },
    portforwards: {
      kubernetes: [
        {
          name: 'redis-of-target', target: 'lab-store', to: 'web.shop.svc:6379', localPort: 18091,
        },
        {
          name: 'redis-of-cluster', credentials: { kubeconfig: bash('cat /kube/lab-deployer.yaml') }, to: 'web.shop.svc:6379', localPort: 18092,
        },
      ],
    },
  },
};
// The project of ksproxy validate (group a): a remembered secret, a variable that nothing sets, an old field, a bash
// source that would leave a marker file if it ran, and a file source.
const MARKER = path.join(HOME, 'e2e-marker');
export const VALIDATE_PROJECT = {
  targets: {
    ssh: [sshTarget('ssh-file', 'web1-store', { from: 'file', key: '/secrets/id_ed25519' })],
    postgres: [
      pgTarget('pg-remembered', 'shop-db', secret('E2E_DB_PASSWORD')),
      pgTarget('pg-unset', 'shop-db', { from: 'env', key: 'E2E_UNSET_PASSWORD' }),
      { ...entry('postgres', 'shop-db'), name: 'pg-old', passwordEnv: 'SHOP_DB_PASSWORD', tunnel: undefined },
      pgTarget('pg-marker', 'shop-db', bash(`touch ${MARKER}`)),
    ],
  },
};

const LABELS = {
  ssh: 'ssh', postgres: 'pg', kafka: 'kfk', kubernetes: 'kube',
};
const FLAGS = { a: ['--pg', 'pg-store'], b: ['--kafka', 'kafka-file'], c: ['--kube', 'lab-file'] };
// The private files that must stand in the folder while every target is open.
const LEAST_FILES = { a: 5, b: 2, c: 3 };

// Runs command in a pseudo-terminal, as the owner does, and types an answer to each hidden question: the passphrase,
// or typed (the value of secrets set); any other question of a value gets Enter.
function inTerminal(command, env, passphrase, typed = '') {
  const child = spawn('script', ['--quiet', '--flush', '--return', '--command', command, '/dev/null'], {
    env: {
      PATH: process.env.PATH, HOME, LANG: 'C.UTF-8', TERM: 'dumb', SHELL: '/bin/bash', ...env,
    },
    stdio: ['pipe', 'pipe', 'pipe'],
  });
  let text = '';
  let answered = 0;
  const prompts = /(passphrase of the ksproxy store \(hidden\): |new passphrase for the ksproxy store \(hidden\): |the same passphrase again \(hidden\): )|\(hidden, Enter to skip\): /g;
  const take = (chunk) => {
    text += chunk.toString('utf8').replace(/\r/g, '');
    prompts.lastIndex = answered;
    for (let found = prompts.exec(text); found !== null; found = prompts.exec(text)) {
      answered = prompts.lastIndex;
      child.stdin.write(`${found[1] === undefined ? typed : passphrase}\r`);
    }
  };
  child.stdout.on('data', take);
  child.stderr.on('data', take);
  const exited = new Promise((resolve) => child.on('exit', (code, signal) => resolve({ code, signal })));
  const run = {
    output: () => text,
    exited,
    async end(ms = 180000) {
      const timer = setTimeout(() => child.kill('SIGKILL'), ms);
      const how = await exited;
      clearTimeout(timer);
      return { ...how, text };
    },
    async stop() {
      child.stdin.write('\x03');
      return run.end(30000);
    },
  };
  return run;
}

async function startCreds(env, passphrase, flags) {
  const started = inTerminal(`ksproxy start --project ${PROJECT} ${flags.join(' ')}`, env, passphrase);
  let ended = null;
  started.exited.then((how) => { ended = how; });
  await waitFor(() => {
    if (ended !== null) throw new Error(`start ended (${JSON.stringify(ended)}) before it was ready:\n${started.output()}`);
    return started.output().includes('Leave this running.');
  }, { ms: 180000, what: 'start of the project creds to be ready' });
  return started;
}

// The private files that stand in the folder now: { name, mode, text }.
function privateFiles() {
  if (!fs.existsSync(PRIVATE_DIR)) return [];
  return fs.readdirSync(PRIVATE_DIR).sort().map((name) => {
    const file = path.join(PRIVATE_DIR, name);
    return { name, mode: fs.statSync(file).mode & 0o777, text: fs.readFileSync(file, 'utf8') };
  });
}

// Every file below dir with its text, without the folder of the private files.
function filesBelow(dir) {
  if (!fs.existsSync(dir)) return '';
  return fs.readdirSync(dir, { recursive: true }).map((name) => path.join(dir, String(name)))
    .filter((file) => !file.startsWith(PRIVATE_DIR) && fs.statSync(file).isFile())
    .map((file) => `${file}\n${fs.readFileSync(file, 'utf8')}`).join('\n');
}

// PING to a redis behind a port of the owner; gives the answer or the error.
const ping = (port) => new Promise((resolve) => {
  const socket = net.connect({ host: '127.0.0.1', port }, () => socket.write('PING\r\n'));
  const done = (text) => {
    socket.destroy();
    resolve(text);
  };
  socket.setTimeout(10000, () => done('timeout'));
  socket.once('data', (data) => done(data.toString('utf8').trim()));
  socket.once('error', (err) => done(err.code ?? err.message));
  socket.once('close', () => done('closed'));
});

function writeProject(name, value) {
  const dir = path.join(HOME, '.config', 'ksproxy', 'projects');
  fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
  fs.writeFileSync(path.join(dir, `${name}.json`), `${JSON.stringify(value, null, 2)}\n`, { mode: 0o600 });
}

// The Host entries of SSH_HOSTS in the runner's ssh configuration, which node may write again (see installLimitedHosts).
function installKeylessHosts() {
  const file = path.join(HOME, '.ssh', 'config');
  const hosts = SSH_HOSTS.map((name) => [`Host ${name}`, '  HostName web1', '  HostKeyAlias web1', '  User ops', '  IdentityAgent none',
    '  UserKnownHostsFile /secrets/known_hosts', '  GlobalKnownHostsFile /dev/null', '  StrictHostKeyChecking yes', '  BatchMode yes',
    '  ConnectTimeout 10', ''].join('\n'));
  const text = `${fs.readFileSync(file, 'utf8').trimEnd()}\n\n# Hosts of web1 without a key (e2e/driver/credentials.js).\n${hosts.join('')}`;
  fs.rmSync(file);
  fs.writeFileSync(file, text, { mode: 0o600 });
}

// What to remember in group, each as [name, path of the file] or [name, undefined, typed value].
function toRemember(group, env) {
  fs.mkdirSync(FIXTURES, { recursive: true, mode: 0o700 });
  const fixture = (name, text) => {
    const file = path.join(FIXTURES, name);
    fs.writeFileSync(file, text, { mode: 0o600 });
    return file;
  };
  if (group === 'a') {
    const key = fs.readFileSync('/secrets/id_ed25519', 'utf8');
    return [
      ['E2E_SSH_KEY', fixture('key', key)],
      ['E2E_SSH_KEY_CRLF', fixture('key-crlf', key.replace(/\n/g, '\r\n'))],
      ['E2E_DB_PASSWORD', undefined, env.SHOP_DB_PASSWORD],
    ];
  }
  if (group === 'b') return [['E2E_KAFKA_CLIENT', fixture('client.properties', fs.readFileSync('/secrets/kafka-read.properties', 'utf8'))]];
  const kubeconfig = fs.readFileSync('/kube/lab-deployer.yaml', 'utf8');
  return [
    ['E2E_KUBECONFIG', fixture('kubeconfig', kubeconfig)],
    ['E2E_BAD_KUBECONFIG', fixture('kubeconfig-bad', kubeconfig.replace(/certificate-authority-data: \S+/, 'certificate-authority: ca.crt'))],
  ];
}

// The calls of the agent to the targets of each group.
const CALLS = {
  a: [
    ...['store-web1', 'crlf-web1', 'bash-web1'].map((server) => ['ssh_exec', { server, command: 'hostname' }, (out) => out.trim() === 'web1']),
    ['ssh_exec', { server: 'store-app1', command: 'hostname' }, (out) => out.trim() === 'app1'],
    ...['pg-store', 'pg-bash'].map((target) => ['postgres_query', { target, query: 'select * from orders where id = 41' }, (out) => out.includes('41|')]),
    ['postgres_query', { target: 'pg-tunnel-store', query: 'select * from orders where id = 41' }, (out) => out.includes('41|')],
  ],
  b: ['kafka-store', 'kafka-bash', 'kafka-file'].map((target) => ['kafka_exec', { target, command: 'topics --list' }, (out) => out.includes('orders')]),
  c: ['lab-store', 'lab-bash', 'lab-file'].map((cluster) => ['kubectl', { cluster, args: ['get', 'pods', '-n', 'shop'] }, (out) => /^web-\S+ +1\/1 +Running /m.test(out)]),
};

const targetsOf = (group) => Object.entries(PROJECTS[group].targets).flatMap(([kind, list]) => list.map((target) => [LABELS[kind], target.name]));

export async function credentialsScenario({
  checks, env, group, secrets,
}) {
  const passphrase = `e2e-passphrase-${randomBytes(12).toString('hex')}`;
  secrets['store passphrase'] = passphrase;
  const texts = {};
  const keep = (place, text) => { texts[place] = `${texts[place] ?? ''}${text}\n`; };
  const owner = { ...env };
  writeProject(PROJECT, PROJECTS[group]);
  if (group === 'a') installKeylessHosts();

  checks.begin('credentials: ksproxy secrets');
  if (group === 'a') {
    const alone = await runSsh(['web1-store', 'true']);
    checks.check('the runner\'s own ssh has no key for web1-store: only a key from ksproxy logs in', alone.code !== 0 && alone.err.includes('Permission denied'), `${alone.code} ${alone.err}`);
  }
  const values = toRemember(group, env);
  for (const [name, file, typed] of values) {
    const how = await inTerminal(`ksproxy secrets set ${name}${file === undefined ? '' : ` --from-file ${file}`}`, owner, passphrase, typed).end();
    keep('the output of ksproxy secrets', how.text);
    checks.check(`ksproxy secrets set ${name}${file === undefined ? ', typed hidden' : ' --from-file'}`, how.code === 0 && how.text.includes(`remembered ${name}, `), how.text);
  }
  // The store holds them now: the files that they came from go.
  fs.rmSync(FIXTURES, { recursive: true, force: true });
  const list = await inTerminal('ksproxy secrets', owner, passphrase).end();
  keep('the output of ksproxy secrets', list.text);
  const files = values.filter(([, file]) => file !== undefined);
  checks.check('ksproxy secrets shows each remembered file by its size', list.code === 0
    && files.every(([name]) => new RegExp(`secret ${name}, [\\d.]+ (bytes|B|KiB), remembered`).test(list.text)), list.text);

  checks.begin('credentials: start');
  const started = await startCreds(owner, passphrase, ['--all']);
  const up = targetsOf(group).filter(([, name]) => name !== 'lab-bad');
  const terminal = () => started.output();
  const notUp = up.filter(([label, name]) => !lineRe(label, name, 'UP').test(terminal()) && !lineRe(label, name, 'WARN', '[^\\n]*').test(terminal()));
  checks.check(`start opens ${up.map(([, name]) => name).join(', ')}`, notUp.length === 0, terminal());
  if (group === 'c') {
    // The row of the terminal is clipped at its width; the audit log holds the whole text.
    checks.check('a kubeconfig with a relative certificate path is SKIPPED, and the row names the key',
      terminal().split('\n').some((line) => /^kube +SKIPPED +lab-bad /.test(line) && line.includes('E2E_BAD_KUBECONFIG: clusters[0].cluster.certificate-authority')), terminal());
    const logged = auditEntries(PROJECT).filter((e) => e.event === 'target_skipped' && e.target === 'lab-bad').map((e) => e.message);
    checks.check('the audit log has the whole text of why lab-bad is skipped', logged.includes(BAD_KUBECONFIG), JSON.stringify(logged));
  }
  const held = privateFiles();
  checks.check(`the folder of the private files is 0700 and holds at least ${LEAST_FILES[group]} files, each 0600`,
    fs.existsSync(PRIVATE_DIR) && (fs.statSync(PRIVATE_DIR).mode & 0o777) === 0o700 && held.length >= LEAST_FILES[group] && held.every((f) => f.mode === 0o600),
    held.map((f) => `${f.name} ${f.mode.toString(8)}`).join(', '));
  const badEnds = held.filter((f) => f.name.endsWith('identityFile') && (f.text.includes('\r') || !f.text.endsWith('\n') || f.text.endsWith('\n\n')));
  checks.check('each private key file has LF line ends and one at its end', badEnds.length === 0, badEnds.map((f) => f.name).join(', '));

  const config = JSON.parse(fs.readFileSync(path.join(PROJECT_DIR, 'session', 'mcp.json'), 'utf8')).mcpServers.ksproxy;
  const agent = new StdioClient(config.command, config.args, { PATH: process.env.PATH, HOME });
  await agent.request('initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'e2e-driver', version: '1.0' } });
  agent.notify('notifications/initialized');
  const calls = async (label) => {
    for (const [tool, args, expect] of CALLS[group]) {
      const answer = await agent.call(tool, args);
      checks.check(`${label}${tool} on ${args.server ?? args.target ?? args.cluster}`, !answer.isError && expect(stdoutOf(answer.text)), clip(answer.text, 1500));
    }
  };
  await calls('');
  if (group === 'c') {
    for (const port of [18091, 18092]) {
      const answer = await ping(port);
      checks.check(`the port forward on 127.0.0.1:${port} reaches redis in the cluster`, answer === '+PONG', answer);
    }
    checks.begin('credentials: reconnect');
    const before = privateFiles().find((f) => f.name.startsWith('lab-store'));
    // The time of the write: the file system may give a new file the inode of the old one.
    const writtenAt = () => fs.statSync(path.join(PRIVATE_DIR, before.name), { bigint: true }).mtimeNs;
    const old = before === undefined ? undefined : writtenAt();
    const again = await inTerminal(`ksproxy reconnect --project ${PROJECT} lab-store`, owner, passphrase).end();
    keep('the output of reconnect', again.text);
    checks.check('ksproxy reconnect lab-store ends well', again.code === 0 && /\bUP\b|\bWARN\b/.test(again.text), again.text);
    checks.check('the reconnect wrote the private kubeconfig again', old !== undefined && fs.existsSync(path.join(PRIVATE_DIR, before.name)) && writtenAt() > old, `before: ${old}`);
    await calls('after the reconnect: ');
    const answer = await waitFor(async () => (await ping(18091)) === '+PONG', { ms: 60000, everyMs: 1000, what: 'the port forward to answer again' }).then(() => '+PONG', (err) => err.message);
    checks.check('after the reconnect, the port forward of lab-store reaches redis again', answer === '+PONG', answer);
  }
  keep(SESSION_PLACE, filesBelow(path.join(PROJECT_DIR, 'session')));
  await agent.close();
  keep('the answers to the agent', agent.seen.join('\n'));
  const stopped = await started.stop();
  keep('the terminal of start', stopped.text);
  checks.check('Ctrl-C stops the start of the project', stopped.code === 0, JSON.stringify(stopped.code));
  checks.check('no private file is left after the stop', privateFiles().length === 0, privateFiles().map((f) => f.name).join(', '));

  checks.begin('credentials: doctor');
  const doctor = await inTerminal(`ksproxy doctor --project ${PROJECT}`, owner, passphrase).end(300000);
  keep('the output of doctor', doctor.text);
  const notOk = up.filter(([label, name]) => !new RegExp(`(^|\\s)${label} +${name} +(OK|WARN)\\b`).test(doctor.text));
  checks.check(`doctor: ${up.map(([, name]) => name).join(', ')} are OK`, notOk.length === 0, doctor.text);
  if (group === 'c') {
    checks.check('doctor: lab-bad FAILs with the text that names the key', doctor.text.split('\n').some((line) => /(^|\s)kube +lab-bad +FAIL /.test(line) && line.includes(BAD_KUBECONFIG)), doctor.text);
  }

  checks.begin('credentials: validate');
  const validated = await inTerminal(`ksproxy validate --project ${PROJECT}`, owner, passphrase).end();
  keep('the output of validate', validated.text);
  const count = targetsOf(group).length;
  checks.check(`validate: ${count} of ${count} targets OK`, validated.code === 0 && validated.text.includes(`${count} of ${count} targets OK`), validated.text);
  if (group === 'a') {
    writeProject(CHECK_PROJECT, VALIDATE_PROJECT);
    const check = await inTerminal(`ksproxy validate --project ${CHECK_PROJECT}`, owner, passphrase).end();
    keep('the output of validate', check.text);
    const line = (name, status, part) => check.text.split('\n').some((l) => new RegExp(`^(pg|ssh) +${name} +${status} `).test(l) && l.includes(part));
    checks.check('validate: a remembered secret is OK', line('pg-remembered', 'OK', 'secret E2E_DB_PASSWORD, remembered'), check.text);
    checks.check('validate: an unset variable FAILs', line('pg-unset', 'FAIL', 'env E2E_UNSET_PASSWORD is not set'), check.text);
    checks.check('validate: an old field is a WARN with the new form', line('pg-old', 'WARN', 'passwordEnv is old; write "credentials"'), check.text);
    checks.check('validate: a set variable is named', line('pg-remembered', 'OK', 'user: env SHOP_DB_USER, set'), check.text);
    checks.check('validate: a bash source is named, not run', line('pg-marker', 'OK', 'password: bash, not run (start and doctor run it)'), check.text);
    checks.check('validate: the bash source left no marker file, and its line is not shown', !fs.existsSync(MARKER) && !check.text.includes('e2e-marker'), check.text);
    checks.check('validate: a file source is named, not read', line('ssh-file', 'OK', 'identityFile: file, not checked (start and doctor read it)'), check.text);
    checks.check('validate: 4 of 5 targets OK, 1 warning, exit code 1', check.code === 1 && check.text.includes('4 of 5 targets OK, 1 warning'), check.text);
  }

  checks.begin('credentials: kill -9 of start');
  const killed = await startCreds(owner, passphrase, ['--all']);
  const [pid] = pidsOf((cmd) => /^(\S*\/)?node (--\S+ )*\S*ksproxy(\.js)? start .*--project creds\b/.test(cmd));
  checks.check('the start of the project is found', pid !== undefined, processes().join('\n'));
  if (pid !== undefined) process.kill(pid, 'SIGKILL');
  keep('the terminal of the killed start', (await killed.end(30000)).text);
  const left = privateFiles().map((f) => f.name);
  checks.check('after kill -9, the private files of that start are still there', left.length >= LEAST_FILES[group], left.join(', '));
  const warned = await inTerminal(`ksproxy doctor --project ${PROJECT}`, owner, passphrase).end(300000);
  keep('the output of doctor', warned.text);
  checks.check('doctor says that private files are left', warned.text.includes('private files of an earlier ksproxy start are left'), warned.text);
  const next = await startCreds(owner, passphrase, FLAGS[group]);
  checks.check('the next start, of a target without a private file, removes them all', privateFiles().length === 0, privateFiles().map((f) => f.name).join(', '));
  const ended = await next.stop();
  keep('the terminal of the next start', ended.text);
  checks.check('Ctrl-C stops the next start', ended.code === 0, JSON.stringify(ended.code));
  const leftovers = () => processes().filter((cmd) => cmd.includes('ControlPath=') || /^(\S*\/)?(kubectl|psql)\b/.test(cmd)
    || cmd.includes('/opt/kafka/') || /ksproxy(\.js)? (start|doctor)\b/.test(cmd));
  const running = await waitFor(() => (leftovers().length === 0 ? [] : null), { ms: 10000, what: 'the processes of the project to end' }).catch(leftovers);
  checks.check('no process of the project is left', running.length === 0, running.join('\n'));

  checks.begin('credentials: what is printed, logged and answered');
  texts['the audit log'] = filesBelow(path.join(PROJECT_DIR, 'logs'));
  for (const [place, text] of Object.entries(texts)) {
    const found = Object.entries(secrets).filter(([, value]) => text.includes(value)).map(([name]) => name);
    // ksproxy mcp runs the client of a kafka target with the path of its private file, which it reads from the session
    // folder, so paths are not looked for there.
    const paths = place === SESSION_PLACE ? BASH_ARGS.exec(text) : PRIVATE_PATH.exec(text) ?? BASH_ARGS.exec(text);
    checks.check(`${place}: no secret of the run, no private path and no bash line`, text !== '' && found.length === 0 && paths === null,
      `empty: ${text === ''}; found: ${found.join(', ')}; at: ${paths === null ? '' : clip(text.slice(Math.max(0, paths.index - 100), paths.index + 200))}`);
  }
  fs.writeFileSync(path.join(HOME, 'out', 'credentials.txt'), Object.entries(texts).map(([place, text]) => `== ${place}\n${text}`).join('\n'));
}
