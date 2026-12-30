import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { main } from '../src/cli/cli.js';
import { oldFieldWarnings, sampleInventory, validateInventory } from '../src/inventory/inventory.js';
import { cleanupAll, fakeProcess } from './start-helpers.js';
import { tempDir } from './temp.js';
import { sayText } from '../src/texts/say.js';

// ksproxy validate: offline, runs no program, and shows no value, no path of a file source and no args of a bash source.

const CONFIG_KEY = ['KSPROXY', 'CONFIG', 'DIR'].join('_');
const STATE_KEY = ['KSPROXY', 'STATE', 'DIR'].join('_');
const PW = 'Qshop-S3CR3T-validate-value';
const BASH_ARGS = 'printf BASH-ARGS-%s MARK';

after(cleanupAll);

// A temporary config folder with these inventories, by project, null for the default.
function world(inventories, extraEnv = {}) {
  const base = fs.realpathSync(tempDir('ks-validate-'));
  const config = path.join(base, 'config');
  fs.mkdirSync(path.join(config, 'projects'), { recursive: true, mode: 0o700 });
  for (const [project, inventory] of Object.entries(inventories)) {
    const file = project === 'default' ? path.join(config, 'inventory.json') : path.join(config, 'projects', `${project}.json`);
    fs.writeFileSync(file, typeof inventory === 'string' ? inventory : JSON.stringify(inventory));
  }
  const env = {
    PATH: process.env.PATH, HOME: process.env.HOME, [CONFIG_KEY]: config, [STATE_KEY]: path.join(base, 'state'), ...extraEnv,
  };
  return { base, config, env };
}

// A store that holds items, and records what it was asked.
function fakeVault(items = {}, { error = null } = {}) {
  const calls = [];
  return {
    calls,
    async read(type, name) {
      calls.push(['read', type, name]);
      if (error !== null) return { error };
      return Object.hasOwn(items, name) ? { value: items[name], written: '2026-12-01' } : { missing: true };
    },
    async write() { throw new Error('validate writes nothing'); },
  };
}

async function run(w, args = [], host = {}) {
  const proc = fakeProcess();
  const code = await main(['validate', ...args], w.env, { process: proc, vault: fakeVault(), ...host });
  return { code, out: proc.stdout.text, err: proc.stderr.text };
}

// The lines as KIND NAME STATUS TEXT with one space, without the WARN of the permissions of the folder.
const lines = (text) => text.split('\n').filter((line) => line !== '')
  .map((line) => line.replace(/ {2,}/g, ' '));

const secret = (key) => ({ from: 'secret', key });
const fromEnv = (key) => ({ from: 'env', key });
const fromBash = (args) => ({ from: 'bash', args });
const fromFile = (key) => ({ from: 'file', key });

const http = (name, credentials) => ({
  name, baseUrl: `https://${name}.example.com/`, credentials, allow: ['GET /x'],
});

test('validate: every source of a target, a reviewer and a tunnel is checked, and no value, path or args shows', async () => {
  const w = world({ default: {} });
  const keyFile = path.join(w.base, 'KEY-PATH-MARK');
  fs.writeFileSync(keyFile, `${'k'.repeat(2000)}\n`);
  const tokenFile = path.join(w.base, 'TOKEN-PATH-MARK');
  fs.writeFileSync(tokenFile, 'file-token-value\n');
  fs.writeFileSync(path.join(w.config, 'inventory.json'), JSON.stringify({
    reviewers: {
      gpt: { baseUrl: 'https://api.example.com/v1/', model: 'm', credentials: { apiKey: secret('REVIEW_KEY') } },
    },
    targets: {
      postgres: [{
        name: 'shop-db', host: 'db1.example.com', database: 'shop', allow: ['select 1'], credentials: { user: 'report', password: secret('SHOP_DB_PASSWORD') },
      }],
      http: [
        http('jira', { token: fromEnv('JIRA_TOKEN') }),
        http('grafana', { token: fromBash(BASH_ARGS) }),
        http('wiki', { headers: { 'X-Key': fromFile(tokenFile) } }),
      ],
      ssh: [{
        name: 'web1', host: 'web1.example.com', allow: ['uptime'], credentials: { identityFile: fromFile(keyFile), password: fromEnv('WEB_PW') },
      }],
    },
  }));
  w.env.WEB_PW = PW;
  const vault = fakeVault({ SHOP_DB_PASSWORD: PW, REVIEW_KEY: `${PW}-review` });
  const r = await run(w, [], { vault });
  assert.deepEqual(lines(r.out), [
    '-- inventory OK loaded, 5 targets, 1 reviewer',
    '-- reviewer gpt OK apiKey: secret REVIEW_KEY, remembered',
    'ssh web1 OK password: env WEB_PW, set; identityFile: file, not checked (start and doctor read it)',
    'http jira FAIL token: env JIRA_TOKEN is not set',
    'http grafana OK token: bash, not run (start and doctor run it)',
    'http wiki OK headers[#1]: file, not checked (start and doctor read it)',
    'pg shop-db OK user: plain; password: secret SHOP_DB_PASSWORD, remembered',
    '4 of 5 targets OK, 0 warnings',
  ]);
  assert.equal(r.code, 1);
  for (const hidden of [PW, 'file-token-value', 'PATH-MARK', 'BASH-ARGS', 'printf', 'report']) {
    assert.equal((r.out + r.err).includes(hidden), false, hidden);
  }
  assert.deepEqual(vault.calls.map(([, , name]) => name).sort(), ['REVIEW_KEY', 'SHOP_DB_PASSWORD']);
});

test('validate: a missing secret and a bad ssh password are FAIL lines; no file is read and no bash source is run', async () => {
  const w = world({ default: {} }, { TWO: 'one\ntwo' });
  const empty = path.join(w.base, 'empty');
  fs.writeFileSync(empty, '');
  const dir = path.join(w.base, 'folder');
  fs.mkdirSync(dir);
  fs.writeFileSync(path.join(w.config, 'inventory.json'), JSON.stringify({
    targets: {
      ssh: [
        { name: 'a', host: 'a.example.com', allow: ['uptime'], credentials: { identityFile: fromFile(empty) } },
        { name: 'b', host: 'b.example.com', allow: ['uptime'], credentials: { identityFile: fromFile(path.join(w.base, 'gone')) } },
        { name: 'c', host: 'c.example.com', allow: ['uptime'], credentials: { identityFile: fromFile(dir) } },
        { name: 'd', host: 'd.example.com', allow: ['uptime'], credentials: { password: fromEnv('TWO') } },
      ],
      http: [
        http('e', { token: secret('NOPE') }),
        http('f', { token: fromBash('echo STDERR-MARK >&2; exit 3') }),
        http('g', { token: fromBash('echo $((') }),
        http('h', { token: fromFile(empty) }),
      ],
    },
  }));
  const r = await run(w);
  assert.deepEqual(lines(r.out).slice(1), [
    'ssh a OK identityFile: file, not checked (start and doctor read it)',
    'ssh b OK identityFile: file, not checked (start and doctor read it)',
    'ssh c OK identityFile: file, not checked (start and doctor read it)',
    'ssh d FAIL password: env TWO cannot be an ssh password: it has a line end or is longer than 1023 bytes',
    'http e FAIL token: secrets NOPE is not set; run ksproxy secrets set NOPE',
    'http f OK token: bash, not run (start and doctor run it)',
    'http g OK token: bash, not run (start and doctor run it)',
    'http h OK token: file, not checked (start and doctor read it)',
    '6 of 8 targets OK, 0 warnings',
  ]);
  assert.equal(r.code, 1);
  assert.equal((r.out + r.err).includes('STDERR-MARK'), false);
  assert.equal((r.out + r.err).includes('$(('), false);
});

test('validate: old fields get a WARN with the new form, counted, and count as OK', async () => {
  const w = world({
    default: {
      secrets: { CMD_TOKEN: { command: ['printf', 'cmd-value-%s', 'CMD-ARG-MARK'] } },
      reviewers: { gpt: { baseUrl: 'https://api.example.com/v1/', model: 'm', keyEnv: 'REVIEW_KEY' } },
      targets: {
        ssh: [{
          name: 'web1', host: 'web1.example.com', allow: ['uptime'], passwordEnv: 'WEB_PW',
        }],
        http: [{
          name: 'api', baseUrl: 'https://api.example.com/', auth: { bearerEnv: 'CMD_TOKEN' }, allow: ['GET /x'],
        }],
      },
    },
  }, { WEB_PW: PW });
  const r = await run(w, [], { vault: fakeVault({ REVIEW_KEY: 'k'.repeat(20) }) });
  const got = lines(r.out);
  assert.deepEqual(got.slice(0, 1), ['-- inventory OK loaded, 2 targets, 1 reviewer']);
  assert.match(got[1], /^-- reviewer gpt WARN keyEnv is old; write "credentials": \{ "apiKey": /);
  assert.match(got[2], /^ssh web1 WARN passwordEnv is old; write "credentials": \{ "password": \{ "from": "secret", "key": "WEB_PW" \} \}$/);
  assert.match(got[3], /^http api WARN auth\.bearerEnv is old; write /);
  assert.equal(got.at(-1), '2 of 2 targets OK, 3 warnings');
  assert.equal(r.code, 0);
  assert.equal(r.out.includes(PW), false);
  assert.equal(r.out.includes('CMD-ARG-MARK'), false);
});

test('validate: an old field that fails is a FAIL line, one warning is one warning', async () => {
  const w = world({
    default: {
      targets: {
        ssh: [{
          name: 'web1', host: 'web1.example.com', allow: ['uptime'], passwordEnv: 'WEB_PW',
        }, {
          name: 'web2', host: 'web2.example.com', allow: ['uptime'], identityFile: '~/no-such-key',
        }],
      },
    },
  });
  const r = await run(w);
  const got = lines(r.out);
  assert.equal(got[1], 'ssh web1 FAIL password: WEB_PW is not set');
  assert.equal(got[2], 'ssh web2 WARN identityFile is old; write "credentials": { "identityFile": { "from": "file", "key": "..." } }');
  assert.equal(got.at(-1), '1 of 2 targets OK, 1 warning');
});

test('validate: command and mcp variables, a tunnel, the port forwards and an entry with no credentials', async () => {
  const w = world({
    default: {
      portforwards: {
        ssh: [{
          name: 'pf-db', host: 'bastion2.example.com', to: 'db2.example.com:5432', localPort: 15432, credentials: { password: fromEnv('PF_PW') },
        }],
        kubernetes: [{
          name: 'pf-lab', kubeconfig: '~/no-such-kubeconfig', to: 'db.shop.svc:5432', localPort: 15433,
          tunnel: { host: 'bastion3.example.com', localPort: 16443, remote: '192.0.2.1:6443', credentials: { password: fromEnv('PF_PW') } },
        }],
      },
      targets: {
        command: [{
          name: 'deploy', program: '/bin/echo', env: { TOKEN: fromEnv('PF_PW'), OTHER: 'plain-text', OLD: { fromEnv: 'PF_PW' } }, args: ['x'], allow: ['x'],
        }],
        mcp: [{ name: 'tools', command: ['/bin/cat'], env: { KEY: fromEnv('PF_PW') }, allow: ['read_x'] }],
        redis: [{
          name: 'cache', host: 'cache.example.com', tunnel: { host: 'bastion1.example.com', credentials: { password: secret('TUN_PW') } }, allow: ['GET x'],
        }],
        local: [{ name: 'here', cwd: '/tmp', allow: ['cat *'] }],
      },
    },
  }, { PF_PW: PW });
  const r = await run(w, [], { vault: fakeVault({ TUN_PW: PW }) });
  const got = lines(r.out);
  assert.equal(got[0], '-- inventory OK loaded, 4 targets');
  assert.equal(got[1], 'loc here OK no credentials');
  assert.equal(got[2], 'cmd deploy WARN env["OLD"].fromEnv is old; write "env": { "OLD": { "from": "secret", "key": "PF_PW" } }');
  assert.equal(got[3], 'rds cache OK tunnel.password: secret TUN_PW, remembered');
  assert.equal(got[4], 'mcp tools OK env.KEY: env PF_PW, set');
  assert.equal(got[5], 'fwd pf-db OK password: env PF_PW, set');
  assert.equal(got[6], 'fwd pf-lab WARN kubeconfig is old; write "credentials": { "kubeconfig": { "from": "file", "key": "..." } }');
  assert.equal(got.at(-1), '4 of 4 targets OK, 2 warnings');
  assert.equal(r.code, 0);
});

test('validate: a store that cannot be read fails the target, and one value is read once', async () => {
  const w = world({
    default: {
      targets: { http: [http('a', { token: secret('T') }), http('b', { token: secret('T') })] },
    },
  });
  const vault = fakeVault({}, { error: 'the store is locked' });
  const r = await run(w, [], { vault });
  assert.deepEqual(lines(r.out).slice(1, 3), ['http a FAIL token: the store is locked', 'http b FAIL token: the store is locked']);
  assert.equal(vault.calls.length, 1);
});

test('validate: an inventory that does not load, or that others can change, is one FAIL line', async () => {
  const w = world({ default: '{ "targets": ' });
  const r = await run(w);
  assert.match(lines(r.out)[0], /^-- inventory FAIL inventory .* is not valid JSON/);
  assert.equal(lines(r.out).at(-1), '0 of 0 targets OK, 0 warnings');
  assert.equal(r.code, 1);
  fs.chmodSync(path.join(w.config, 'inventory.json'), 0o666);
  const open = await run(w);
  assert.match(lines(open.out)[0], /^-- inventory FAIL /);
  assert.equal(open.code, 1);
});

test('validate: a file that the inventory names and that others can change is a FAIL of its project', async () => {
  const w = world({ default: {} });
  const hosts = path.join(w.base, 'known_hosts');
  fs.writeFileSync(hosts, '', { mode: 0o666 });
  fs.chmodSync(hosts, 0o666);
  fs.writeFileSync(path.join(w.config, 'inventory.json'), JSON.stringify({
    targets: { ssh: [{ name: 'a', host: 'a.example.com', allow: ['uptime'], options: [`UserKnownHostsFile=${hosts}`] }] },
  }));
  const r = await run(w);
  assert.match(lines(r.out)[0], /^-- inventory FAIL /);
  assert.equal(r.code, 1);
});

test('validate: --project, --all-projects, and no inventory file', async () => {
  const one = { targets: { local: [{ name: 'here', cwd: '/tmp', allow: ['cat *'] }] } };
  const w = world({ default: one, shop: one });
  const picked = await run(w, ['--project', 'shop']);
  assert.equal(lines(picked.out).at(-1), '1 of 1 targets OK, 0 warnings');
  assert.equal(picked.code, 0);
  const all = await run(w, ['--all-projects']);
  assert.deepEqual(lines(all.out), [
    '-- default inventory OK loaded, 1 target',
    'loc default/here OK no credentials',
    '-- shop inventory OK loaded, 1 target',
    'loc shop/here OK no credentials',
    '2 of 2 targets OK, 0 warnings',
  ]);
  const none = await run(world({}), ['--all-projects']);
  assert.equal(none.code, 1);
  assert.match(none.err, /ksproxy init/);
});

test('validate: a usage error is 2', async () => {
  const w = world({});
  for (const args of [['web1'], ['--project', 'a,b'], ['--project', 'shop', '--all-projects'], ['--verbose']]) {
    const r = await run(w, args);
    assert.equal(r.code, 2, args.join(' '));
    assert.match(r.err, /Usage: ksproxy/);
  }
});

// A store that sends the process a signal at its first read.
function stoppingVault(proc, signal) {
  return {
    async read() {
      proc.emit(signal);
      return { value: 'a-value', written: '2026-12-01' };
    },
  };
}

test('validate: a stop ends the checks', async () => {
  const w = world({ default: { targets: { http: [http('a', { token: secret('A') }), http('b', { token: secret('B') })] } } });
  const proc = fakeProcess();
  assert.equal(await main(['validate'], w.env, { process: proc, vault: stoppingVault(proc, 'SIGINT') }), 1);
  assert.match(proc.stdout.text, /stopped: Ctrl-C/);
  assert.equal(proc.listenerCount('SIGINT'), 0);
});

test('validate: without a host.vault it opens the store of the config folder and never makes one', async () => {
  const w = world({ default: { targets: { http: [http('a', { token: secret('T') })] } } }, { KSPROXY_KEYCHAIN: 'off' });
  const proc = fakeProcess();
  const code = await main(['validate'], w.env, { process: proc });
  assert.equal(code, 1);
  assert.match(proc.stdout.text, /token: (secrets T is not set|.*store)/);
});

test('validate: a cluster with no tunnel, a tunnel key file, a plain user, a plain mcp variable and a reviewer without a key', async () => {
  const w = world({ default: {} });
  const file = path.join(w.base, 'CLUSTER-PATH-MARK');
  fs.writeFileSync(file, 'x\n');
  const other = path.join(w.base, 'OTHER-PATH-MARK');
  fs.writeFileSync(other, 'y\n');
  fs.writeFileSync(path.join(w.config, 'inventory.json'), JSON.stringify({
    reviewers: { bare: { baseUrl: 'https://api.example.com/v1/', model: 'm' } },
    portforwards: { kubernetes: [{ name: 'pf-new', kubeconfig: other, to: 'db.shop.svc:5432', localPort: 15433 }] },
    targets: {
      kubernetes: [
        { name: 'lab', kubeconfig: file, proxyPort: 18001, allow: ['get *'] },
        { name: 'far', kubeconfig: file, proxyPort: 18002, tunnel: { host: 'bastion1.example.com', localPort: 16443, remote: '192.0.2.1:6443', identityFile: file }, allow: ['get *'] },
      ],
      http: [http('api', { user: 'report', password: secret('PW') })],
      mcp: [{ name: 'tools', command: ['/bin/cat'], env: { PLAIN: 'text' }, allow: ['read_x'] }],
    },
  }));
  const r = await run(w, [], { vault: fakeVault({ PW }) });
  const got = lines(r.out);
  assert.equal(got[0], '-- inventory OK loaded, 4 targets, 1 reviewer', r.out);
  assert.deepEqual(got.slice(1), [
    '-- reviewer bare OK no credentials',
    'kube lab WARN kubeconfig is old; write "credentials": { "kubeconfig": { "from": "file", "key": "..." } }',
    'kube far WARN kubeconfig is old; write "credentials": { "kubeconfig": { "from": "file", "key": "..." } }; tunnel.identityFile is old; write "tunnel": { "credentials": { "identityFile": { "from": "file", "key": "..." } } }',
    'http api OK user: plain; password: secret PW, remembered',
    'mcp tools OK no credentials',
    'fwd pf-new WARN kubeconfig is old; write "credentials": { "kubeconfig": { "from": "file", "key": "..." } }',
    '4 of 4 targets OK, 3 warnings',
  ]);
  assert.equal(r.out.includes('report'), false);
});

test('validate: a stop between two projects starts no other one', async () => {
  const one = { targets: { http: [http('a', { token: secret('A') })] } };
  const w = world({ default: one, shop: one });
  const proc = fakeProcess();
  assert.equal(await main(['validate', '--all-projects'], w.env, { process: proc, vault: stoppingVault(proc, 'SIGTERM') }), 1);
  assert.equal(proc.stdout.text.includes('shop'), false);
  assert.match(proc.stdout.text, /stopped: terminated/);
});

test('init writes the sample in the new form, which loads with no old-field warning', () => {
  const sample = sampleInventory();
  const inventory = validateInventory(sample);
  for (const [key, entries] of Object.entries(sample.targets)) {
    for (const entry of entries) {
      assert.deepEqual(oldFieldWarnings(inventory, key, entry.name), [], `${key} ${entry.name}`);
      assert.equal(JSON.stringify(entry).includes('Env'), false, `${key} ${entry.name}`);
    }
  }
  const [shop] = sample.targets.postgres;
  assert.deepEqual(shop.credentials, { user: 'agent_ro', password: { from: 'secret', key: 'SHOP_DB_PASSWORD' } });
  assert.deepEqual(sample.targets.command[0].env, { REPORT_TOKEN: { from: 'secret', key: 'REPORT_TOKEN' } });
});

// Only an old field reads a command of secrets, and the WARN of an old field takes the place of the sources in its row,
// so no row shows these words today: the entry is held here by itself.
test('validate: the words for a command of secrets name it', () => {
  assert.equal(sayText('sourceNotRun', { label: 'password', what: sayText('sourceCommand', { name: 'CMD_TOKEN' }) }), 'password: command CMD_TOKEN, not run (start and doctor run it)');
});

test('validate: a kubeconfig that was read says that start checks its content', async () => {
  const w = world({
    default: {
      targets: {
        kubernetes: [{
          name: 'lab', proxyPort: 18001, allow: ['get *'], credentials: { kubeconfig: secret('LAB_KUBECONFIG') },
        }],
      },
    },
  });
  const r = await run(w, [], { vault: fakeVault({ LAB_KUBECONFIG: 'apiVersion: v1' }) });
  assert.equal(lines(r.out)[1], 'kube lab OK kubeconfig: secret LAB_KUBECONFIG, remembered; its content is checked at start');
});

test('validate: a closed terminal stops the checks and says so', async () => {
  const w = world({ default: { targets: { http: [http('a', { token: secret('A') })] } } });
  const proc = fakeProcess();
  assert.equal(await main(['validate'], w.env, { process: proc, vault: stoppingVault(proc, 'SIGHUP') }), 1);
  assert.equal(lines(proc.stdout.text).at(-2), '-- validate FAIL stopped: terminal closed');
  assert.equal(proc.listenerCount('SIGHUP'), 0);
});

test('validate: a whole file from a source is checked as its source, never as a path', async () => {
  const w = world({ default: {} }, { KEY_VAR: 'key-content-MARK' });
  fs.writeFileSync(path.join(w.config, 'inventory.json'), JSON.stringify({
    portforwards: {
      ssh: [{ name: 'pf', host: 'bastion2.example.com', to: 'db2.example.com:5432', localPort: 15432, credentials: { identityFile: fromEnv('KEY_VAR') } }],
      kubernetes: [{ name: 'pk', to: 'db.shop.svc:5432', localPort: 15433, credentials: { kubeconfig: fromBash('echo BASH-KUBE-MARK') } }],
    },
    targets: {
      ssh: [{ name: 'web1', host: 'web1.example.com', allow: ['uptime'], credentials: { identityFile: secret('WEB1_KEY') } }],
      kubernetes: [{
        name: 'lab', proxyPort: 18001, allow: ['get *'], credentials: { kubeconfig: secret('LAB_KUBECONFIG') },
        tunnel: { host: 'bastion1.example.com', localPort: 16443, remote: '192.0.2.1:6443', credentials: { identityFile: secret('MISSING_KEY') } },
      }],
      kafka: [{ name: 'events', bootstrap: 'kafka1.example.com:9092', allow: ['topics --list'], credentials: { clientConfig: fromEnv('KEY_VAR') } }],
    },
  }));
  const r = await run(w, [], { vault: fakeVault({ WEB1_KEY: 'line1\nline2\n', LAB_KUBECONFIG: 'apiVersion: v1' }) });
  assert.deepEqual(lines(r.out).slice(1), [
    'ssh web1 OK identityFile: secret WEB1_KEY, remembered',
    'kube lab FAIL tunnel.identityFile: secrets MISSING_KEY is not set; run ksproxy secrets set MISSING_KEY --from-file PATH',
    'kfk events OK clientConfig: env KEY_VAR, set',
    'fwd pf OK identityFile: env KEY_VAR, set',
    'fwd pk OK kubeconfig: bash, not run (start and doctor run it)',
    '2 of 3 targets OK, 0 warnings',
  ]);
  assert.equal(r.out.includes('MARK'), false);
});

test('validate: a value that start refuses before it connects is a FAIL line, without the value', async () => {
  const lineEnd = fromEnv('LINES');
  const w = world({ default: {} }, {
    LINES: 'MARK-one\nMARK-two', BAD_URI: 'MARK-garbage', BAD_USER: 'MARK user', BLANK: '   ', MONGO: 'MARK://db1',
  });
  const sql = (name, credentials) => ({
    name, host: 'db1.example.com', database: 'shop', allow: ['select 1'], credentials,
  });
  fs.writeFileSync(path.join(w.config, 'inventory.json'), JSON.stringify({
    targets: {
      http: [http('a', { token: lineEnd }), http('b', { headers: { 'X-Key': fromEnv('BLANK') } })],
      elasticsearch: [{
        name: 'es', url: 'https://es.example.com:9200', allow: ['GET /_cluster/health'], credentials: { apiKey: lineEnd },
      }],
      redis: [{ name: 'cache', allow: ['GET x'], credentials: { uri: fromEnv('BAD_URI') } }],
      postgres: [{ name: 'pg-uri', allow: ['select 1'], credentials: { uri: fromEnv('BAD_URI') } }, sql('pg-user', { user: fromEnv('BAD_USER'), password: fromEnv('BLANK') })],
      mongodb: [{
        name: 'orders', database: 'shop', allow: ['find orders'], credentials: { uri: fromEnv('MONGO') },
      }],
      mcp: [{
        name: 'far', url: 'https://mcp.example.com/mcp', login: 'token', allow: ['read_x'], credentials: { token: lineEnd },
      }],
    },
  }));
  const r = await run(w);
  const got = lines(r.out).slice(1, -1);
  assert.equal(got.length, 8, r.out);
  for (const line of got) assert.match(line, /^\S+ \S+ FAIL [^ ]+: /, line);
  assert.equal(lines(r.out).at(-1), '0 of 8 targets OK, 0 warnings');
  assert.equal(r.out.includes('MARK'), false);
});

test('validate: a closed output ends it without a trace', async () => {
  const w = world({ default: { targets: { http: [http('a', { token: fromBash('echo x') }), http('b', { token: fromBash('echo y') })] } } });
  const proc = fakeProcess();
  let writes = 0;
  // Once a write throws, once the stream says so by its event.
  for (const fail of [() => { throw new Error('write EPIPE'); }, () => proc.stdout.emit('error', new Error('write EPIPE'))]) {
    writes = 0;
    proc.stdout.write = () => {
      writes += 1;
      fail();
      return false;
    };
    assert.equal(await main(['validate'], w.env, { process: proc, vault: fakeVault() }), 1);
    assert.equal(writes, 1);
    assert.equal(proc.stdout.listenerCount('error'), 0);
  }
});

test('validate: no bash source and no command of secrets is run; without bash on PATH a bash source fails', async () => {
  const w = world({ default: {} });
  const ran = path.join(w.base, 'ran');
  fs.writeFileSync(path.join(w.config, 'inventory.json'), JSON.stringify({
    secrets: { CMD_TOKEN: { command: ['touch', ran] } },
    targets: {
      http: [
        http('a', { token: fromBash(`touch '${ran}'`) }),
        {
          name: 'b', baseUrl: 'https://b.example.com/', auth: { bearerEnv: 'CMD_TOKEN' }, allow: ['GET /x'],
        },
      ],
    },
  }));
  const r = await run(w);
  const got = lines(r.out);
  assert.equal(got[1], 'http a OK token: bash, not run (start and doctor run it)');
  assert.match(got[2], /^http b WARN auth\.bearerEnv is old; write /);
  assert.equal(r.code, 0);
  assert.equal(fs.existsSync(ran), false);
  const without = await run({ ...w, env: { ...w.env, PATH: w.base } });
  assert.equal(lines(without.out)[1], 'http a FAIL token: bash: not found on PATH');
  assert.equal(without.code, 1);
  // A variable comes before the command, as at start; without a warning the line names what was read.
  const set = await run({ ...w, env: { ...w.env, CMD_TOKEN: 'from-env-value' } });
  assert.match(lines(set.out)[2], /^http b WARN /);
});

test('validate: an old name with a command is not run when another of its target fails', async () => {
  const w = world({
    default: {
      secrets: { CMD_TOKEN: { command: ['false'] } },
      targets: {
        http: [{
          name: 'b', baseUrl: 'https://b.example.com/', auth: { bearerEnv: 'CMD_TOKEN' }, secretHeaders: { 'X-Key': 'NOT_SET' }, allow: ['GET /x'],
        }],
      },
    },
  });
  assert.equal(lines((await run(w)).out)[1], 'http b FAIL headers[#1]: NOT_SET is not set');
});

test('validate: values that the kinds take are OK, and a bad secret header of a remote mcp server is a FAIL', async () => {
  const w = world({ default: {} }, { GOOD: 'good-value', BLANK: '   ' });
  const mcp = (name, more) => ({
    name, allow: ['read_x'], ...more,
  });
  fs.writeFileSync(path.join(w.config, 'inventory.json'), JSON.stringify({
    targets: {
      postgres: [{
        name: 'shop-db', host: 'db1.example.com', database: 'shop', allow: ['select 1'], credentials: { user: fromEnv('GOOD'), password: secret('PW') },
      }],
      mcp: [
        mcp('bad', { url: 'https://mcp.example.com/mcp', credentials: { headers: { 'X-Key': fromEnv('BLANK') } } }),
        mcp('far', { url: 'https://mcp2.example.com/mcp', login: 'token', credentials: { token: fromEnv('GOOD') } }),
        mcp('near', { command: ['/bin/cat'], env: { KEY: fromEnv('GOOD') } }),
      ],
    },
  }));
  const r = await run(w, [], { vault: fakeVault({ PW: 'a-password' }) });
  assert.deepEqual(lines(r.out).slice(1), [
    'pg shop-db OK user: env GOOD, set; password: secret PW, remembered',
    'mcp bad FAIL headers[#1]: env BLANK is empty or holds only spaces',
    'mcp far OK token: env GOOD, set',
    'mcp near OK env.KEY: env GOOD, set',
    '3 of 4 targets OK, 0 warnings',
  ]);
});

test('validate: one bash line for the user and the password is the FAIL of start', async () => {
  const same = fromBash('echo BASH-SAME-MARK');
  const w = world({
    default: {
      targets: {
        postgres: [{
          name: 'shop-db', host: 'db1.example.com', database: 'shop', allow: ['select 1'], credentials: { user: same, password: same },
        }],
      },
    },
  });
  const r = await run(w);
  assert.equal(lines(r.out)[0], '-- inventory FAIL postgres "shop-db": credentials.user and credentials.password use the same bash line; each needs a source of its own');
  assert.equal(r.code, 1);
  assert.equal(r.out.includes('MARK'), false);
});

test('validate: a value that a kind refuses is named with its key', async () => {
  const w = world({ default: {} }, { TOK: 'MARK-one\nMARK-two', BLANK: '  ', BL: 'fine-value', URI: 'MARK-garbage' });
  fs.writeFileSync(path.join(w.config, 'inventory.json'), JSON.stringify({
    targets: {
      http: [http('a', { token: fromEnv('TOK') }), http('b', { token: secret('T'), headers: { 'X-Key': fromEnv('BLANK'), 'X-Other': fromEnv('BL') } })],
      redis: [{ name: 'cache', allow: ['GET x'], credentials: { uri: fromEnv('URI') } }],
    },
  }));
  const r = await run(w, [], { vault: fakeVault({ T: 'a-token-value' }) });
  const got = lines(r.out).slice(1, -1);
  assert.equal(got[0], 'http a FAIL token: env TOK holds a character that cannot be used in a header');
  assert.equal(got[1], 'http b FAIL headers[#1]: env BLANK is empty or holds only spaces');
  assert.match(got[2], /^rds cache FAIL uri: env URI does not hold a connection string/);
  assert.equal(r.out.includes('MARK'), false);
});

test('validate: an old field and credentials with one variable for user and password is the FAIL of start', async () => {
  const w = world({
    default: {
      targets: {
        rabbitmq: [{
          name: 'queue', url: 'https://mq.example.com:15671', allow: ['GET /api/overview'], userEnv: 'X', credentials: { password: fromEnv('X') },
        }],
      },
    },
  });
  const r = await run(w);
  assert.equal(lines(r.out)[0], '-- inventory FAIL rabbitmq "queue": userEnv and credentials.password use the same variable; each needs a source of its own');
  assert.equal(r.code, 1);
});
