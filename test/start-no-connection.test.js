import test, { after, before } from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { validateInventory } from '../src/inventory.js';
import { KINDS, kindByKey } from '../src/kinds/index.js';
import { connectors } from '../src/kinds/mcp/index.js';
import { NO_CERTIFICATE_WHY } from '../src/start.js';
import { startService } from './fixtures/kind-tunnelled.js';
import {
  loopbackFetch, playUser, startAuthStandIn, startHttpStandIn,
} from './fixtures/mcp-server.js';
import { respServer, simpleAnswer } from './fixtures/resp-server.js';
import {
  cleanupAll, fakeProcess, freePorts, launch, makeWorld, ready, stopWith,
} from './start-helpers.js';
import { openingsOf, rowRe } from './start-rows.js';
import { steering, writeWrapper } from './sqlite-helpers.js';

// The screen of ksproxy start in the default format never shows the connection of a target: not its host, its user,
// its database or its port. Each case below is one real start of one kind, whose targets hold made-up markers in every
// field that can hold them (the host, the user, the database, the port, the url, the route of a tunnel, the
// kubeconfig, the command line of an MCP server...), and that opens with every warning that start can show for that
// kind. The screen, stderr and stdout up to the session lines, must hold no marker. The one exception is the address
// that the owner opens in a browser to log in to an MCP server. The audit log still keeps the connection.

const HOST = 'marker-host.example.com';
const USER = 'marker-user';
const DB = 'marker-db';
const PORT = 45454;
const MARKERS = ['marker-host', 'marker-user', 'marker-db', String(PORT)];
const LOGIN_LINE = 'open this address in a browser to log in:';

const key = (...parts) => ['KSPROXY', ...parts].join('_');
const fixture = (name) => fileURLToPath(new URL(`./fixtures/${name}`, import.meta.url));

// The route of a tunnel, with the markers in its first server, its settings and its jump.
const JUMP = `ssh -p ${PORT} ${USER}@${HOST}`;
const ROUTE = { host: `${USER}@${HOST}`, jumps: [JUMP], options: [`Port=${PORT}`] };

// The rules of the kinds on the http engine that give every warning of their rules: a slow pattern, a block rule that
// looks for +key:, one that never matches, one whose path is always refused, and allow rules that a block rule makes dead.
const SLOW_HTTP = 'regex(GET /(a+)+)';
const HTTP_RULES = {
  allow: [SLOW_HTTP, 'GET /x', 'GET /y'],
  block: ['GET /y', 'regex(.*\\+key:a.*)', SLOW_HTTP, 'regex(get /x)', 'GET /a;b'],
};
// The same for the SQL kinds: a slow and wide pattern, a "*" for the star, a write on a read-only target, a block rule
// in capitals, one with "*" for a name, a slow block rule, and an allow rule that a block rule makes dead.
const SQL_RULES = {
  allow: ['select ...', 'regex(select .*.*.*.*.*.*.*.*.*.*.*.*y)', 'select * from users', 'delete from x', "regex(select '.*' from t)"],
  block: ['delete ...', 'regex((a+)+)', 'regex(DROP .*)', 'drop table *'],
};

// The stand-ins of this file: an HTTP service at the end of the tunnels of the http kinds, a Redis server, the line
// service of the mongosh stand-in, and the MCP servers with the authorization server of a browser login.
const closers = [];
const stand = {};
const savedConnectors = { ...connectors };
// The MCP servers are reached by their marker host: each address is sent to the stand-in that its host and path
// name, on 127.0.0.1, as no test reaches the network.
function routed(address) {
  const url = new URL(address);
  if (url.host === `auth.${HOST}:${PORT}`) return `${stand.auth.base}${url.pathname}${url.search}`;
  if (url.host !== `${HOST}:${PORT}`) return String(address);
  // A url with a query has it for its warning only: the stand-in answers on /mcp.
  if (url.pathname.startsWith('/plain/')) return `${stand.plainMcp.base}${url.pathname.slice('/plain'.length)}`;
  return `${stand.oauthMcp.base}${url.pathname}${url.search}`;
}
const routedFetch = (address, init) => loopbackFetch(routed(address), init);

before(async () => {
  const server = http.createServer((req, res) => {
    req.resume();
    res.writeHead(200, { 'content-type': 'application/json' });
    res.end('{"status":"green","name":"opsreader"}');
  });
  await new Promise((resolve) => { server.listen(0, '127.0.0.1', resolve); });
  closers.push(() => {
    server.closeAllConnections();
    return new Promise((resolve) => { server.close(resolve); });
  });
  stand.httpPort = server.address().port;
  stand.redis = await respServer(simpleAnswer);
  closers.push(() => stand.redis.close());
  stand.line = await startService();
  closers.push(() => stand.line.close());
  const tools = ['get_issue', 'add_comment', 'drop_all'].map((name) => ({
    name, description: `made-up tool ${name}`, inputSchema: { type: 'object', properties: { body: { type: 'string' } } },
  }));
  stand.plainMcp = await startHttpStandIn({ tools });
  closers.push(stand.plainMcp.close);
  // The authorization server names every address of its login on the marker host, in plain http.
  const authBase = `http://auth.${HOST}:${PORT}`;
  stand.auth = await startAuthStandIn({
    iss: false,
    metadata: {
      issuer: authBase,
      authorization_endpoint: `${authBase}/authorize`,
      token_endpoint: `${authBase}/token`,
      registration_endpoint: `${authBase}/register`,
      revocation_endpoint: `${authBase}/revoke`,
    },
  });
  closers.push(stand.auth.close);
  const accept = (token) => (stand.auth.issued().includes(token) ? 'ok' : 'refused');
  stand.oauthMcp = await startHttpStandIn({
    tools, oauth: { authServer: authBase, accept, resourceMetadata: { resource: `http://${HOST}:${PORT}/mcp` } },
  });
  closers.push(stand.oauthMcp.close);
  connectors.fetch = routedFetch;
  const realHttp = savedConnectors.http;
  connectors.http = (options) => realHttp({ ...options, fetchImpl: options.fetchImpl ?? routedFetch });
});

after(async () => {
  Object.assign(connectors, savedConnectors);
  cleanupAll();
  for (const close of closers) await close();
});

// A terminal input for the start of a browser login: start may ask on it, and nothing is ever typed.
function ttyStdin() {
  const input = new EventEmitter();
  Object.assign(input, {
    isTTY: true, setRawMode() {}, resume() {}, pause() {},
  });
  return input;
}

// The browser of the owner: it opens the login address on its stand-in and lets the login through.
function browser() {
  const opened = [];
  return {
    opened,
    open(address) {
      opened.push(address);
      return playUser(routed(address));
    },
  };
}

const write = (file, text, mode = 0o644) => {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, text, { mode });
  return file;
};

// The cases: the kind, its targets (made in the world w), the variables of its start, and what it must show. shows
// holds the texts that the screen must have besides the warnings of the rules (the notes of an open, the warnings of a
// route, of a short secret, of a login); up the names of the targets with an UP row (all by default); opening the
// targets whose OPENING entry in the audit log keeps the connection.
const CASES = [
  {
    kind: 'ssh',
    targets: () => [{
      name: 'web1',
      host: `${USER}@${HOST}`,
      options: [`Port=${PORT}`, `User=${USER}`, `ProxyJump=${USER}@${HOST}:${PORT}`, `HostKeyAlias=${DB}`],
      jumps: [JUMP],
      allow: ['uptime', 'regex(cat .*.*.*.*.*.*.*.*.*.*.*.*y)', 'echo a$b', 'regex(echo "x")', 'cat \u0001', 'rm *'],
      block: ['rm ...', 'regex((a+)+)', 'regex( ls)'],
    }],
    opening: ['web1'],
  },
  {
    kind: 'kubernetes',
    targets: async (w) => {
      const [proxyPort, localPort] = await freePorts(2);
      return [{
        name: 'lab',
        kubeconfig: w.kubeconfig,
        proxyPort,
        tunnel: { host: HOST, localPort, remote: `${HOST}:${PORT}`, options: [`User=${USER}`, `Port=${PORT}`] },
        allow: ['get ...', 'apply -f *', 'config view', 'regex(a(b+)+)', 'delete pods *', 'create configmap * --from-file *'],
        block: ['delete ...', 'regex((a+)+)', 'kubectl delete ...'],
      }];
    },
  },
  {
    // A cluster that refuses the token: its WARN row takes the place of UP.
    kind: 'kubernetes',
    env: { [key('FAKE', 'KUBECTL', 'STATUS')]: '401' },
    targets: async (w) => [{
      name: 'lab', kubeconfig: w.kubeconfig, proxyPort: (await freePorts(1))[0], allow: ['get ...'],
    }],
    up: [],
    shows: ['token rejected by the cluster'],
  },
  {
    kind: 'local',
    targets: (w) => {
      const cwd = path.join(w.base, `${HOST}-${PORT}`, USER, DB);
      write(path.join(cwd, 'docs', 'a.txt'), 'made-up text\n');
      write(path.join(cwd, '.env'), 'MADE_UP=1\n');
      return [{
        name: 'here',
        cwd,
        allow: ['cat *', 'regex(cat .*.*.*.*.*.*.*.*.*.*.*.*y)', 'rm *'],
        block: ['rm ...', 'regex((a+)+)'],
        paths: ['docs'],
        programs: ['grep', 'env'],
      }];
    },
    shows: ['programs grep, env may run with any arguments inside docs', 'holds .env'],
    opening: ['here'],
  },
  {
    kind: 'http',
    env: { NC_USER: USER, NC_PASSWORD: 'pw' },
    targets: () => [{
      name: 'api',
      baseUrl: `http://${HOST}:${PORT}/${DB}/`,
      auth: { basicUserEnv: 'NC_USER', basicPasswordEnv: 'NC_PASSWORD' },
      ...HTTP_RULES,
      tunnel: ROUTE,
    }],
    shows: ['baseUrl: plain http', NO_CERTIFICATE_WHY, 'NC_PASSWORD holds a secret shorter than'],
    opening: ['api'],
  },
  {
    kind: 'command',
    env: { NC_PASSWORD: 'made-up-password-0042' },
    targets: (w) => {
      const program = path.join(w.base, HOST, 'fake-client.js');
      fs.mkdirSync(path.dirname(program), { recursive: true });
      fs.copyFileSync(fixture('fake-client.js'), program);
      fs.chmodSync(program, 0o755);
      return [{
        name: 'cmd',
        program,
        args: ['--host', HOST, '--port', String(PORT), '--user', USER, '--db', DB],
        env: { PGPASSWORD: { fromEnv: 'NC_PASSWORD' } },
        allow: ['summary *', 'regex(usage .*.*.*.*.*.*.*.*.*.*.*.*y)', 'drop *'],
        block: ['drop ...', 'regex((a+)+)', 'fake-client.js ...'],
      }];
    },
    opening: ['cmd'],
  },
  {
    kind: 'elasticsearch',
    env: { NC_USER: USER, NC_PASSWORD: 'made-up-password-0042' },
    targets: () => [{
      name: 'es', url: `http://${HOST}:${PORT}/${DB}`, userEnv: 'NC_USER', passwordEnv: 'NC_PASSWORD', ...HTTP_RULES, tunnel: ROUTE,
    }],
    shows: ['url: plain http', NO_CERTIFICATE_WHY],
    opening: ['es'],
  },
  {
    kind: 'rabbitmq',
    env: { NC_USER: USER, NC_PASSWORD: 'made-up-password-0042' },
    targets: () => [{
      name: 'mq',
      url: `http://${HOST}:${PORT}/${DB}`,
      userEnv: 'NC_USER',
      passwordEnv: 'NC_PASSWORD',
      allow: ['regex(GET /api/(a+)+)', 'GET /api/x', 'GET /api/y'],
      block: ['GET /api/y', 'regex(.*\\+key:a.*)', SLOW_HTTP, 'regex(get /x)', 'GET /api/a;b', 'regex(GET /api/vhosts/%2f)'],
      tunnel: ROUTE,
    }],
    shows: ['url: plain http', NO_CERTIFICATE_WHY],
  },
  {
    kind: 'redis',
    env: { NC_USER: USER, NC_PASSWORD: 'made-up-password-0042' },
    port: () => stand.redis.port,
    targets: () => [{
      name: 'cache',
      host: HOST,
      port: PORT,
      db: 3,
      userEnv: 'NC_USER',
      passwordEnv: 'NC_PASSWORD',
      allow: ['GET *', 'regex(GET (a+)+)', 'KEYS *', 'SET * *'],
      block: ['SET ...', 'regex((a+)+)', 'regex(set .*)'],
      tunnel: ROUTE,
    }],
    shows: [NO_CERTIFICATE_WHY],
    opening: ['cache'],
  },
  {
    kind: 'postgres',
    env: { NC_PASSWORD: 'made-up-password-0042', [key('PSQL')]: fixture('fake-psql.js') },
    targets: () => [{
      name: 'pg', host: HOST, port: PORT, database: DB, user: USER, passwordEnv: 'NC_PASSWORD', ...SQL_RULES, tunnel: ROUTE,
    }],
    shows: [NO_CERTIFICATE_WHY],
    opening: ['pg'],
  },
  {
    kind: 'mysql',
    env: { NC_PASSWORD: 'made-up-password-0042', [key('MYSQL')]: fixture('fake-mysql.js') },
    targets: () => [{
      name: 'my', host: HOST, port: PORT, database: DB, user: USER, passwordEnv: 'NC_PASSWORD', ...SQL_RULES, tunnel: ROUTE,
    }],
    shows: [NO_CERTIFICATE_WHY],
    opening: ['my'],
  },
  {
    // A file on this machine in a folder named by the markers, and a file on the last server of a route.
    kind: 'sqlite',
    targets: (w) => {
      const file = write(path.join(w.base, `${HOST}-${PORT}`, USER, `${DB}.db`), 'made-up database bytes\n');
      w.env[key('SQLITE3')] = writeWrapper(path.join(w.base, 'bin', 'sqlite3'), steering(path.join(w.base, 'here-ctl')).ctl);
      w.env[key('FAKE', 'SSH', 'RUN', 'PROGRAM')] = writeWrapper(path.join(w.base, 'server-bin', 'sqlite3'), steering(path.join(w.base, 'server-ctl')).ctl);
      return [
        { name: 'here', file, ...SQL_RULES },
        {
          name: 'there', file: `/srv/${HOST}/${PORT}/${USER}/${DB}.db`, ...SQL_RULES, tunnel: ROUTE,
        },
      ];
    },
    opening: ['here', 'there'],
  },
  {
    kind: 'mongodb',
    env: { NC_URI: `mongodb://${USER}:made-up-password-0042@${HOST}:${PORT}/${DB}` },
    port: () => stand.line.port,
    targets: (w) => {
      const log = path.join(w.base, 'mongosh.log');
      const mode = write(path.join(w.base, 'mongosh.mode'), 'tunnel');
      w.env[key('MONGOSH')] = write(path.join(w.base, 'bin', 'mongosh'), `#!/bin/sh\nexport FAKE_MONGOSH_LOG='${log}'\nexport FAKE_MONGOSH_MODE_FILE='${mode}'\nexec '${process.execPath}' '${fixture('fake-mongosh.js')}' "$@"\n`, 0o755);
      return [{
        name: 'mongo',
        uriEnv: 'NC_URI',
        database: DB,
        allow: ['find ...', 'insert orders', 'aggregate orders +key:$out', 'regex(count .*.*.*.*.*.*.*.*.*.*.*.*x)', 'count *'],
        block: ['count *', 'regex((a+)+)', 'regex(find \\+key:x)'],
        tunnel: ROUTE,
      }];
    },
    shows: [NO_CERTIFICATE_WHY],
    opening: ['mongo'],
  },
  {
    // Only kafka-topics is in the folder of the clients: the others are named in a note.
    kind: 'kafka',
    targets: (w) => {
      const binDir = path.join(w.base, `${HOST}-${PORT}`, 'kafka');
      write(path.join(binDir, 'kafka-topics'), `#!/bin/sh\nexec '${process.execPath}' '${fixture('fake-kafka.js')}' kafka-topics "$@"\n`, 0o755);
      return [{
        name: 'kfk',
        bootstrap: `${HOST}:${PORT}`,
        binDir,
        allow: ['topics --describe --topic *', 'topics --create --topic *', 'regex(topics .*.*.*.*.*.*.*.*.*.*.*.*y)', 'groups --list'],
        block: ['groups ...', 'regex((a+)+)', 'regex( topics)'],
      }];
    },
    shows: ['kafka-consumer-groups was not found: calls that need it are refused'],
    opening: ['kfk'],
  },
  {
    // A local MCP server whose command line and variables hold the markers, and the notes of its tools.
    kind: 'mcp',
    targets: (w) => {
      const options = write(path.join(w.base, 'mcp.json'), JSON.stringify({
        era: 'legacy',
        tools: ['get_issue', 'add_comment', 'drop_all'].map((name) => ({ name, description: `made-up tool ${name}`, inputSchema: { type: 'object', properties: { body: { type: 'string' } } } })),
      }));
      return [{
        name: 'tools',
        command: [
          process.execPath, fixture('mcp-server.js'), `@${options}`, `--db-url=postgres://${USER}:pw@${HOST}:${PORT}/${DB}`,
          '--api-token=made-up', 'Authorization: Bearer made-up', 'API_TOKEN=made-up', `--host=${HOST}`, `--port=${PORT}`,
        ],
        env: {
          DB_HOST: HOST, DB_PORT: String(PORT), DB_USER: USER, DB_NAME: DB, DB_PASSWORD: 'made-up-plain-text',
        },
        allow: ['get_issue', { tool: 'add_comment', arguments: { body: 'regex((a+)+)', nothere: 'x' } }, 'missing_tool', 'drop_all'],
        block: ['drop_all', { tool: 'x', arguments: { k: 'regex((a+)+)' } }],
      }];
    },
    shows: ['allow[2]: the MCP server does not list the tool missing_tool', 'allow[1]: the tool add_comment declares no argument nothere'],
    opening: ['tools'],
  },
  {
    // A remote MCP server with basic auth and a query that looks like a secret, in plain http.
    kind: 'mcp',
    env: { NC_USER: USER, NC_PASSWORD: 'made-up-password-0042' },
    targets: () => [{
      name: 'remote',
      url: `http://${HOST}:${PORT}/plain/mcp?api_key=1&${DB}=2`,
      login: 'basic',
      userEnv: 'NC_USER',
      tokenEnv: 'NC_PASSWORD',
      allow: ['get_issue'],
    }],
    shows: ['url: plain http', 'url.query[0]: its name looks like a secret'],
    opening: ['remote'],
  },
  {
    // A remote MCP server with a browser login whose addresses are all on the marker host, in plain http: the address
    // to open in the browser is the only place where the host may show.
    kind: 'mcp',
    login: true,
    targets: () => [{
      name: 'cloud', url: `http://${HOST}:${PORT}/mcp`, login: 'oauth', allow: ['get_issue'],
    }],
    shows: [
      'url: plain http',
      'the browser login: plain http at its issuer, authorization address, token address, registration address and revocation address',
      LOGIN_LINE,
    ],
    opening: ['cloud'],
  },
];

// A world for one case: its inventory holds only the targets of the case, and every stream of a tunnel reaches the
// stand-in of the kind (the HTTP service when the kind names none).
async function worldOf(one) {
  const w = await makeWorld({
    ssh: [],
    extraEnv: {
      NO_COLOR: '1',
      [key('HEALTH', 'MS')]: '600000',
      [key('SECURITY')]: fixture('fake-security.js'),
      [key('SECRET', 'TOOL')]: fixture('fake-secret-tool.js'),
      DBUS_SESSION_BUS_ADDRESS: 'unix:path=/run/user/1000/bus',
      ...one.env,
    },
  });
  w.env[key('FAKE', 'SSH', 'STREAM', 'PORT')] = String(one.port?.() ?? stand.httpPort);
  w.env.FAKE_KEYCHAIN_FILE = path.join(w.base, 'items.json');
  // The kubeconfig names the markers too: its server, its user and its context.
  fs.writeFileSync(w.kubeconfig, [
    'apiVersion: v1', 'kind: Config',
    `clusters: [{name: ${DB}, cluster: {server: "https://${HOST}:${PORT}"}}]`,
    `users: [{name: ${USER}, user: {token: made-up}}]`,
    `contexts: [{name: ${DB}, context: {cluster: ${DB}, user: ${USER}}}]`,
    `current-context: ${DB}`, '',
  ].join('\n'));
  const targets = await one.targets(w);
  const inventory = { [one.kind]: targets };
  fs.writeFileSync(path.join(w.env[key('CONFIG', 'DIR')], 'inventory.json'), JSON.stringify(inventory));
  return { w, targets: validateInventory(inventory)[one.kind] };
}

// Whether the screen has a WARN row of the target with the text, which a long row shows cut, with an ellipsis.
const CUT = 100;
const shows = (screen, name, text) => screen.split('\n').some((line) => / WARN /.test(line) && line.includes(` ${name} `) && line.includes(text.slice(0, CUT)));

// The screen of a start that is ready: what it wrote on stderr and stdout, up to and with the session lines.
const screenOf = (run) => `${run.proc.stderr.text}\n${run.proc.stdout.text}`;

// The markers on the screen, after taking out exactly the login addresses that the browser was given, each on the line
// after the login line. Gives the lines that still hold a marker.
function markersOn(screen, addresses = []) {
  const lines = screen.split('\n');
  for (const address of addresses) {
    const at = lines.indexOf(address);
    assert.ok(at > 0, `the login address is on the screen:\n${screen}`);
    assert.ok(lines[at - 1].endsWith(LOGIN_LINE), lines[at - 1]);
    lines.splice(at, 1);
  }
  return lines.filter((line) => MARKERS.some((marker) => line.includes(marker)));
}

test('the screen of start shows no host, user, database or port of any kind; the audit log keeps them', { timeout: 120000 }, async (t) => {
  // Every kind has a case.
  assert.deepEqual([...new Set(CASES.map((one) => one.kind))].sort(), KINDS.map((kind) => kind.key).sort());
  for (const [i, one] of CASES.entries()) {
    await t.test(`${one.kind} ${i}`, async () => {
      const kind = kindByKey(one.kind);
      const { w, targets } = await worldOf(one);
      const login = browser();
      const host = { limits: { kubeCloseMs: 1 }, ...(one.login ? { process: fakeProcess({ stdin: ttyStdin() }), openBrowser: login.open } : {}) };
      const run = launch(w, { all: true }, host);
      await ready(run);
      const screen = screenOf(run);
      try {
        assert.doesNotMatch(screen, /SKIPPED/, screen);
        // Each target is UP (or WARN in place of UP), after each warning of its rules and each other warning of its kind.
        for (const target of targets) {
          if ((one.up ?? targets.map((item) => item.name)).includes(target.name)) assert.match(screen, rowRe(kind.label, 'UP', target.name, '.*'), screen);
          for (const warning of kind.ruleWarnings(target)) assert.ok(shows(screen, target.name, warning), `${warning}\n${screen}`);
        }
        for (const text of one.shows ?? []) assert.ok(screen.includes(text.slice(0, CUT)), `${text}\n${screen}`);
        // No marker shows, but in the one address of a browser login.
        assert.equal(login.opened.length, one.login ? 1 : 0);
        assert.deepEqual(markersOn(screen, login.opened), []);
        if (one.login) assert.ok(login.opened[0].startsWith(`http://auth.${HOST}:${PORT}/authorize?`), login.opened[0]);
        // The audit log keeps the connection in OPENING.
        for (const name of one.opening ?? []) {
          const [message] = openingsOf(w.auditLog, name);
          assert.ok(MARKERS.some((marker) => message.includes(marker)), `${name}: ${message}`);
        }
      } finally {
        assert.equal(await stopWith(run), 0);
      }
    });
  }
});
