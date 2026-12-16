import test, { after, before } from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import tls from 'node:tls';
import { fileURLToPath } from 'node:url';
import { PORT_KIND, readAuditEntries } from '../src/audit.js';
import { validateInventory } from '../src/inventory.js';
import { KINDS, kindByKey } from '../src/kinds/index.js';
import { connectors } from '../src/kinds/mcp/index.js';
import { sharedWarning } from '../src/owner-ports.js';
import { NO_CERTIFICATE_WHY } from '../src/start.js';
import { vaultAccess } from '../src/vault-access.js';
import { startService } from './fixtures/kind-tunnelled.js';
import {
  loopbackFetch, playUser, startAuthStandIn, startHttpStandIn,
} from './fixtures/mcp-server.js';
import { respServer, simpleAnswer } from './fixtures/resp-server.js';
import { caSigned } from './fixtures/self-signed.js';
import {
  cleanupAll, fakeProcess, freePorts, launch, makeWorld, ready, stopWith, trackDir,
} from './start-helpers.js';
import { openingsOf, rowRe } from './start-rows.js';
import { steering, writeWrapper } from './sqlite-helpers.js';

// The screen of ksproxy start in the default format never shows the connection of a target: not its host, its user,
// its database or its port. Each case below is one real start of one kind, whose targets hold made-up markers in every
// field that can hold them (the host, the user, the database, the port, the url, the route of a tunnel and its key, the
// kubeconfig, the command line of an MCP server, the files a target names...), and that opens with every warning that
// start can show for that kind. The screen, stderr and stdout of the whole run, the closing lines included, must hold
// no marker; so must the WARN, UP and REVIEW entries of the audit log, which keep their texts uncut. The one exception
// is the address that the owner opens in a browser to log in to an MCP server. The audit log still keeps the
// connection in its OPENING entries.
// Out of scope: what the ssh that opens a shared connection writes on its own stderr goes straight to the real
// terminal (its stdio is inherited), so no test of this process sees it.

const HOST = 'marker-host.example.com';
const USER = 'marker-user';
const DB = 'marker-db';
const PORT = 45454;
// The markers in any letter case; the port only as a number of its own, never inside a longer one such as a pid.
const MARKER = /marker-host|marker-user|marker-db|(?<!\d)45454(?!\d)/i;
const LOGIN_LINE = 'open this address in a browser to log in:';
const CUT_SIGN = '…';

const key = (...parts) => ['KSPROXY', ...parts].join('_');
const fixture = (name) => fileURLToPath(new URL(`./fixtures/${name}`, import.meta.url));
const SECRET = 'made-up-password-0042';

// The stand-ins of this file and the files that the targets name, in a folder whose path holds every marker.
const closers = [];
const stand = {};
const savedConnectors = { ...connectors };
const savedCas = tls.getCACertificates('default');
const marked = (name) => path.join(stand.dir, name);

// The route of a tunnel, with the markers in its first server, its settings, its key file and its jump.
const JUMP = `ssh -p ${PORT} ${USER}@${HOST}`;
const route = () => ({
  host: `${USER}@${HOST}`, jumps: [JUMP], identityFile: marked('id_route'), options: [`Port=${PORT}`],
});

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
const TOOL = (name, more = {}) => ({
  name, description: `made-up tool ${name}`, inputSchema: { type: 'object', properties: { body: { type: 'string' } } }, ...more,
});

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
  stand.dir = path.join(fs.realpathSync(fs.mkdtempSync('/tmp/ks-nc-')), `${HOST}-${PORT}`, USER, DB);
  trackDir(path.dirname(path.dirname(path.dirname(stand.dir))));
  fs.mkdirSync(path.join(stand.dir, 'manifests'), { recursive: true });
  for (const name of ['id_route', 'id_ssh', 'id_kube']) fs.writeFileSync(marked(name), 'made-up key\n', { mode: 0o600 });
  // A proxy root CA that signs the certificate of the marker host, for the TLS Redis server, and a CA file of the SQL kinds.
  const signed = caSigned(HOST);
  fs.writeFileSync(marked('extra-ca.pem'), signed.caCert);
  fs.writeFileSync(marked('ca.pem'), signed.caCert);
  fs.writeFileSync(marked('client.properties'), 'security.protocol=SSL\n');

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
  stand.redisTls = await respServer(simpleAnswer, { tlsOptions: { cert: signed.cert, key: signed.key } });
  closers.push(() => stand.redisTls.close());
  stand.line = await startService();
  closers.push(() => stand.line.close());
  const tools = ['get_issue', 'add_comment', 'drop_all'].map((name) => TOOL(name));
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
  tls.setDefaultCACertificates(savedCas);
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

// The browser of the owner: it opens the login address on its stand-in and lets the login through. before(), when
// given, runs first.
function browser(first = async () => {}) {
  const opened = [];
  return {
    opened,
    async open(address) {
      opened.push(address);
      await first();
      return playUser(routed(address));
    },
  };
}

const write = (file, text, mode = 0o644) => {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, text, { mode });
  return file;
};

// node, through a link, and a copy of the MCP stand-in (it starts only when it is the script that node runs, and it
// imports only modules of node), each with a short name that holds no marker. The OPENING entry of a local MCP server is
// its command line, cut at 120 signs in the log: with short words in front, its arguments, which hold the connection,
// are in it whatever the length of the path of the checkout, and the markers in it come from them.
const shortCommand = (w) => {
  const node = path.join(w.base, 'n');
  const server = path.join(w.base, 's.mjs');
  if (!fs.existsSync(node)) fs.symlinkSync(process.execPath, node);
  if (!fs.existsSync(server)) fs.copyFileSync(fixture('mcp-server.js'), server);
  return [node, server];
};

// The cases: the kind, its targets (made in the world w), more of the inventory (reviewers, extraCaFiles), the
// variables of its start, and what it must show. shows holds the texts that the screen must have besides the warnings
// of the rules (the notes of an open, the warnings of a route, of a secret, of a review, of a login); up the names of
// the targets with an UP row (all by default); opening the targets whose OPENING entry in the audit log keeps the
// connection; ports gives the name of each port of the owner with the pattern of the end of its UP row.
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
    }, {
      // A target with a key file and init, which changes the user on the server.
      name: 'web2',
      host: HOST,
      identityFile: marked('id_ssh'),
      init: [`sudo -u ${USER} -i`, `cd /srv/${DB}`],
      allow: ['uptime'],
    }],
    opening: ['web1', 'web2'],
  },
  {
    kind: 'kubernetes',
    targets: async (w) => {
      const [proxyPort, localPort, proxyPort2, localPort2] = await freePorts(4);
      return [{
        name: 'lab',
        kubeconfig: w.kubeconfig,
        proxyPort,
        tunnel: { host: HOST, localPort, remote: `${HOST}:${PORT}`, options: [`User=${USER}`, `Port=${PORT}`] },
        allow: ['get ...', 'apply -f *', 'config view', 'regex(a(b+)+)', 'delete pods *', 'create configmap * --from-file *'],
        block: ['delete ...', 'regex((a+)+)', 'kubectl delete ...'],
      }, {
        name: 'lab2',
        kubeconfig: w.kubeconfig,
        proxyPort: proxyPort2,
        tunnel: {
          host: `${USER}@${HOST}`, localPort: localPort2, remote: `${HOST}:${PORT}`, identityFile: marked('id_kube'),
        },
        manifestRoots: [marked('manifests')],
        allow: ['apply -f *'],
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
    // A cluster that does not answer: the WARN row names the log of the proxy. The third state, "proxy is not
    // answering", only comes from a health check after the open, which this file does not run.
    kind: 'kubernetes',
    env: { [key('FAKE', 'KUBECTL', 'STATUS')]: '500' },
    targets: async (w) => [{
      name: 'lab', kubeconfig: w.kubeconfig, proxyPort: (await freePorts(1))[0], allow: ['get ...'],
    }],
    up: [],
    shows: ['cluster did not answer, see kube-lab.log'],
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
    shows: [
      'programs grep, env may run with any arguments inside docs',
      'holds .env: list them in "protect" to also refuse commands given the whole folder',
      'programs that can act as you: env; the agent can use them with your whole account',
    ],
    opening: ['here'],
  },
  {
    // Plain http through a route with a short password; a header whose value has a short part once trimmed, with a
    // review; and a review whose reviewer has no key. The reviewers are on the marker host too.
    kind: 'http',
    env: {
      NC_USER: USER, NC_PASSWORD: 'pw', NC_HEADER: 'ab        ', NC_REVIEW_KEY: `${USER}-review-key-0042`,
    },
    more: () => ({
      reviewers: {
        checker: { baseUrl: `http://${HOST}:${PORT}/${DB}/v1`, model: 'made-up-model', keyEnv: 'NC_REVIEW_KEY' },
        keyless: { baseUrl: `https://${HOST}:${PORT}/v1`, model: 'made-up-model', keyEnv: 'NC_MISSING_KEY' },
      },
    }),
    targets: () => [{
      name: 'api',
      baseUrl: `http://${HOST}:${PORT}/${DB}/`,
      auth: { basicUserEnv: 'NC_USER', basicPasswordEnv: 'NC_PASSWORD' },
      ...HTTP_RULES,
      tunnel: route(),
    }, {
      name: 'api2',
      baseUrl: `https://${HOST}:${PORT}/${DB}/`,
      auth: { headerName: 'X-Marker-User', headerEnv: 'NC_HEADER' },
      allow: ['GET /x'],
      review: { reviewer: 'checker', policy: 'read only requests' },
    }, {
      name: 'api3',
      baseUrl: `https://${HOST}:${PORT}/${DB}/`,
      allow: ['GET /x'],
      review: { reviewer: 'keyless', policy: 'read only requests' },
    }],
    shows: [
      'baseUrl: plain http: any credential, every request and every answer travel without TLS, and anyone on the way to the server can read them; use https when the server has it',
      NO_CERTIFICATE_WHY,
      'NC_PASSWORD holds a secret shorter than 8 characters: hiding it in output can give it away',
      'NC_HEADER holds a secret with a part shorter than 8 characters: hiding it in output can give it away',
      'reviewer checker, accepts sure',
      'review is off: NC_MISSING_KEY is not set',
    ],
    opening: ['api', 'api2'],
  },
  {
    kind: 'command',
    env: { NC_PASSWORD: SECRET },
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
      }, {
        name: 'none', program, args: [`--host=${HOST}`], allow: [],
      }];
    },
    up: ['cmd', 'none'],
    shows: ['allowlist is empty, every command will be refused'],
    opening: ['cmd'],
  },
  {
    kind: 'elasticsearch',
    env: { NC_USER: USER, NC_PASSWORD: SECRET },
    targets: () => [{
      name: 'es', url: `http://${HOST}:${PORT}/${DB}`, userEnv: 'NC_USER', passwordEnv: 'NC_PASSWORD', ...HTTP_RULES, tunnel: route(),
    }],
    shows: ['url: plain http: any credential', NO_CERTIFICATE_WHY],
    opening: ['es'],
  },
  {
    kind: 'rabbitmq',
    env: { NC_USER: USER, NC_PASSWORD: SECRET },
    targets: () => [{
      name: 'mq',
      url: `http://${HOST}:${PORT}/${DB}`,
      userEnv: 'NC_USER',
      passwordEnv: 'NC_PASSWORD',
      allow: ['regex(GET /api/(a+)+)', 'GET /api/x', 'GET /api/y'],
      block: ['GET /api/y', 'regex(.*\\+key:a.*)', SLOW_HTTP, 'regex(get /x)', 'GET /api/a;b', 'regex(GET /api/vhosts/%2f)'],
      tunnel: route(),
    }],
    shows: ['url: plain http: any credential', NO_CERTIFICATE_WHY],
    opening: ['mq'],
  },
  {
    kind: 'redis',
    env: { NC_USER: USER, NC_PASSWORD: SECRET },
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
      tunnel: route(),
    }],
    shows: [NO_CERTIFICATE_WHY],
    opening: ['cache'],
  },
  {
    // Redis over TLS through a route, whose certificate for the marker host is signed by an extra CA of the inventory,
    // in a file whose folder holds the markers. The extra CAs can be set once in a process: this is the one case.
    kind: 'redis',
    env: { NC_PASSWORD: SECRET },
    port: () => stand.redisTls.port,
    more: () => ({ extraCaFiles: [marked('extra-ca.pem')] }),
    targets: () => [{
      name: 'cache', host: HOST, port: PORT, tls: true, passwordEnv: 'NC_PASSWORD', allow: ['GET *'], tunnel: route(),
    }],
    shows: ['[trust] extra CA: Proxy Root CA, until '],
    opening: ['cache'],
  },
  {
    kind: 'postgres',
    env: { NC_PASSWORD: SECRET, [key('PSQL')]: fixture('fake-psql.js') },
    targets: () => [{
      name: 'pg', host: HOST, port: PORT, database: DB, user: USER, passwordEnv: 'NC_PASSWORD', ...SQL_RULES, tunnel: route(),
    }, {
      name: 'pgv', host: HOST, port: PORT, database: DB, user: USER, passwordEnv: 'NC_PASSWORD', tls: 'verify', caFile: marked('ca.pem'), allow: ['select ...'],
    }, {
      name: 'pgw', host: HOST, port: PORT, database: DB, user: USER, passwordEnv: 'NC_PASSWORD', tls: 'require', readOnly: false, allow: ['select ...', 'delete from x'],
    }],
    shows: [NO_CERTIFICATE_WHY],
    opening: ['pg', 'pgv', 'pgw'],
  },
  {
    kind: 'mysql',
    env: { NC_PASSWORD: SECRET, [key('MYSQL')]: fixture('fake-mysql.js') },
    targets: () => [{
      name: 'my', host: HOST, port: PORT, database: DB, user: USER, passwordEnv: 'NC_PASSWORD', ...SQL_RULES, tunnel: route(),
    }, {
      name: 'myw', host: HOST, port: PORT, database: DB, user: USER, passwordEnv: 'NC_PASSWORD', tls: 'require', readOnly: false, allow: ['select ...', 'delete from x'],
    }],
    shows: [NO_CERTIFICATE_WHY],
    opening: ['my', 'myw'],
  },
  {
    // The whole connection from a variable, with and without a route, and only the user from one. The password of one
    // string is short, and an option of it is not used.
    kind: 'postgres',
    env: {
      NC_URI: `postgres://${USER}:pw@${HOST}:${PORT}/${DB}?application_name=${USER}&channel_binding=require`,
      NC_URI2: `jdbc:postgresql://${HOST}:${PORT}/${DB}?user=${USER}&password=${SECRET}`,
      NC_USER: USER,
      NC_PASSWORD: SECRET,
      [key('PSQL')]: fixture('fake-psql.js'),
    },
    targets: () => [{
      name: 'pgs', uriEnv: 'NC_URI', ...SQL_RULES, tunnel: route(),
    }, {
      name: 'pgj', uriEnv: 'NC_URI2', allow: ['select ...'],
    }, {
      name: 'pgb', uriEnv: 'NC_URI2', userEnv: 'NC_USER', passwordEnv: 'NC_PASSWORD', tls: 'verify', caFile: marked('ca.pem'), allow: ['select ...'],
    }, {
      name: 'pgu', host: HOST, port: PORT, database: DB, userEnv: 'NC_USER', passwordEnv: 'NC_PASSWORD', allow: ['select ...'],
    }],
    shows: [
      NO_CERTIFICATE_WHY,
      'NC_URI: not used: application_name',
      'NC_URI holds a secret with a part shorter than 8 characters: hiding it in output can give it away',
    ],
    opening: ['pgs', 'pgu'],
  },
  {
    kind: 'mysql',
    env: {
      NC_URI: `mysql://${USER}:${SECRET}@${HOST}:${PORT}/${DB}?charset=utf8mb4`,
      NC_USER: USER,
      NC_PASSWORD: SECRET,
      [key('MYSQL')]: fixture('fake-mysql.js'),
    },
    targets: () => [{
      name: 'mys', uriEnv: 'NC_URI', ...SQL_RULES, tunnel: route(),
    }, {
      name: 'myu', host: HOST, port: PORT, database: DB, userEnv: 'NC_USER', passwordEnv: 'NC_PASSWORD', allow: ['select ...'],
    }],
    shows: [NO_CERTIFICATE_WHY, 'NC_URI: not used: charset'],
    opening: ['mys', 'myu'],
  },
  {
    kind: 'redis',
    env: { NC_URI: `redis://${USER}:${SECRET}@${HOST}:${PORT}/3?connect_timeout=5` },
    port: () => stand.redis.port,
    targets: () => [{
      name: 'caches', uriEnv: 'NC_URI', allow: ['GET *'], tunnel: route(),
    }],
    shows: [NO_CERTIFICATE_WHY, 'NC_URI: not used: connect_timeout'],
    opening: ['caches'],
  },
  {
    // The MariaDB client, found as mariadb on PATH, with verify and a CA file whose folder holds the markers.
    kind: 'mysql',
    env: { NC_PASSWORD: SECRET },
    targets: (w) => {
      const bin = path.join(w.base, 'bin');
      fs.mkdirSync(bin, { recursive: true });
      fs.symlinkSync(fixture('fake-mysql.js'), path.join(bin, 'mariadb'));
      w.env.PATH = `${bin}:${w.env.PATH}`;
      delete w.env[key('MYSQL')];
      return [{
        name: 'maria', client: 'mariadb', host: HOST, port: PORT, database: DB, user: USER, passwordEnv: 'NC_PASSWORD', tls: 'verify', caFile: marked('ca.pem'), allow: ['select ...'],
      }];
    },
    opening: ['maria'],
  },
  {
    // The route and the address from port forwards: one that a target uses and that is a port of the owner too,
    // and a port of the owner alone. The rows of a port show the local address, and nothing of its entry.
    kind: 'postgres',
    env: { NC_PASSWORD: SECRET, [key('PSQL')]: fixture('fake-psql.js') },
    more: () => ({
      portforwards: {
        ssh: [
          {
            name: 'pg-way', to: `${HOST}:${PORT}`, ...route(), localPort: stand.ownPorts[0], description: 'made-up port',
          },
          {
            name: 'web-ui', to: `${HOST}:${PORT}`, ...route(), localPort: stand.ownPorts[1],
          },
        ],
      },
    }),
    targets: async () => {
      stand.ownPorts = await freePorts(2);
      return [{
        name: 'pgf', portforward: 'pg-way', database: DB, user: USER, passwordEnv: 'NC_PASSWORD', allow: ['select ...'],
      }];
    },
    shows: [NO_CERTIFICATE_WHY, sharedWarning('pg-way')],
    opening: ['pgf'],
    ports: () => [['pg-way', `made-up port +127\\.0\\.0\\.1:${stand.ownPorts[0]}`], ['web-ui', `127\\.0\\.0\\.1:${stand.ownPorts[1]}`]],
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
        { name: 'herew', file, readOnly: false, allow: ['select ...', 'delete from x'] },
        {
          name: 'there', file: `/srv/${HOST}/${PORT}/${USER}/${DB}.db`, ...SQL_RULES, tunnel: route(),
        },
      ];
    },
    opening: ['here', 'herew', 'there'],
  },
  {
    kind: 'mongodb',
    env: { NC_URI: `mongodb://${USER}:${SECRET}@${HOST}:${PORT}/${DB}` },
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
        tunnel: route(),
      }];
    },
    shows: [NO_CERTIFICATE_WHY],
    opening: ['mongo'],
  },
  {
    // Only kafka-topics is in the folder of the clients: the others are named in a note. A second target writes, with
    // a client configuration file whose folder holds the markers.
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
      }, {
        name: 'kfw',
        bootstrap: `${HOST}:${PORT},${USER}.${HOST}:${PORT}`,
        binDir,
        clientConfig: marked('client.properties'),
        writes: true,
        allow: ['topics --create --topic *'],
      }];
    },
    shows: ['kafka-consumer-groups was not found: calls that need it are refused'],
    opening: ['kfk', 'kfw'],
  },
  {
    // A local MCP server whose command line, variables and fixed arguments hold the markers, and the notes of its tools
    // and of its block rules.
    kind: 'mcp',
    targets: (w) => {
      const options = write(path.join(w.base, 'mcp.json'), JSON.stringify({
        era: 'legacy',
        tools: [
          ...['get_issue', 'add_comment', 'drop_all', 'twice', 'twice'].map((name) => TOOL(name)),
          TOOL('bad', { inputSchema: { type: 'string' } }),
        ],
      }));
      return [{
        name: 'tools',
        command: [
          ...shortCommand(w), `@${options}`, `--db-url=postgres://${USER}:pw@${HOST}:${PORT}/${DB}`,
          '--api-token=made-up', 'Authorization: Bearer made-up', 'API_TOKEN=made-up', `--host=${HOST}`, `--port=${PORT}`,
        ],
        env: {
          DB_HOST: HOST, DB_PORT: String(PORT), DB_USER: USER, DB_NAME: DB, DB_PASSWORD: 'made-up-plain-text',
        },
        arguments: { body: DB },
        allow: ['get_issue', { tool: 'add_comment', arguments: { body: 'regex((a+)+)', nothere: 'x' } }, 'missing_tool', 'drop_all', 'twice', 'bad'],
        block: ['drop_all', { tool: 'x', arguments: { k: 'regex((a+)+)' } }, { tool: 'get_issue', arguments: { gone: 'x' } }],
      }];
    },
    shows: [
      'allow[2]: the MCP server does not list the tool missing_tool',
      'allow[1]: the tool add_comment declares no argument nothere',
      'tool twice is not exported: the MCP server lists it more than once',
      'tool bad is not exported: its input schema does not have type "object" at the top',
      'block[1]: the MCP server does not list the tool x',
      'block[2]: the tool get_issue declares no argument gone',
    ],
    opening: ['tools'],
  },
  {
    // A local MCP server with more tools than start reads, more allowed tools than a target exports, and tools whose
    // schemas take more than the 1 MiB of a session.
    kind: 'mcp',
    targets: (w) => {
      const big = { type: 'object', properties: { body: { type: 'string', description: 'x'.repeat(6000) } } };
      const tools = Array.from({ length: 2001 }, (_, i) => TOOL(`t${i}`, i < 210 ? { inputSchema: big } : {}));
      const options = write(path.join(w.base, 'many.json'), JSON.stringify({ era: 'legacy', tools }));
      return [{
        name: 'many',
        command: [...shortCommand(w), `@${options}`, `--host=${HOST}`],
        allow: Array.from({ length: 205 }, (_, i) => `t${i}`),
      }];
    },
    shows: [
      'the MCP server lists more than 2000 tools; only the first 2000 were read',
      '5 more tools that the rules name are not exported: a target exports at most 200',
      'more tools are not exported: the tools of a session take at most 1 MiB',
    ],
    opening: ['many'],
  },
  {
    // Remote MCP servers in plain http: basic auth with a query that looks like a secret, a token, and no login.
    kind: 'mcp',
    env: { NC_USER: USER, NC_PASSWORD: SECRET, NC_TOKEN: `${USER}-token-0042` },
    targets: () => [{
      name: 'remote',
      url: `http://${HOST}:${PORT}/plain/mcp?api_key=1&${DB}=2`,
      login: 'basic',
      userEnv: 'NC_USER',
      tokenEnv: 'NC_PASSWORD',
      allow: ['get_issue'],
    }, {
      name: 'tokened', url: `http://${HOST}:${PORT}/plain/mcp`, login: 'token', tokenEnv: 'NC_TOKEN', allow: ['get_issue'],
    }, {
      name: 'open', url: `http://${HOST}:${PORT}/plain/mcp?${USER}=1`, allow: ['get_issue'],
    }],
    shows: ['url: plain http: any credential', 'url.query[0]: its name looks like a secret'],
    opening: ['remote', 'tokened', 'open'],
  },
  {
    // A remote MCP server with a browser login whose addresses are all on the marker host, in plain http, with scopes
    // and the callback port given: the address to open in the browser is the only place where the host may show. The
    // place of the login in the store is taken by a folder before the login ends, so it is not remembered.
    kind: 'mcp',
    login: true,
    targets: () => [{
      name: 'cloud', url: `http://${HOST}:${PORT}/mcp`, login: 'oauth', scopes: [`${DB}.read`], callbackPort: PORT, allow: ['get_issue'],
    }],
    shows: [
      'url: plain http: any credential',
      'the browser login: plain http at its issuer, authorization address, token address, registration address and revocation address: its tokens travel without TLS, and anyone on the way to the login server can read them; use https when the server has it',
      LOGIN_LINE,
      'the login was not remembered: the file is not a regular file',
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
  const inventory = { [one.kind]: targets, ...one.more?.() };
  fs.writeFileSync(path.join(w.env[key('CONFIG', 'DIR')], 'inventory.json'), JSON.stringify(inventory));
  return { w, targets: validateInventory(inventory)[one.kind] };
}

// A process whose stderr and stdout are terminals far wider than any row, so that no row is cut.
function wideProcess(extra) {
  const proc = fakeProcess(extra);
  for (const stream of [proc.stdout, proc.stderr]) Object.assign(stream, { isTTY: true, columns: 100000 });
  return proc;
}

// Whether the screen has a WARN row of the target that ends with the whole text.
const shows = (screen, name, text) => screen.split('\n').some((line) => / WARN /.test(line) && line.includes(` ${name} `) && line.endsWith(text));

// The screen of a start: what it wrote on stderr and stdout.
const screenOf = (run) => `${run.proc.stderr.text}\n${run.proc.stdout.text}`;

// The line of start for an extra CA names its file as the inventory writes it, and the folder of that file holds the
// markers here. It is not the connection of a target, but it does show the markers: it was reported, and is let through
// as the one other exception until it is decided. Remove this exception if start stops naming the file.
const isTrustLine = (line) => line.startsWith('[trust] extra CA: Proxy Root CA, until ') && line.includes(`(from ${marked('extra-ca.pem')})`);

// The lines of the screen that hold a marker, after taking out exactly the login addresses that the browser was given,
// each on the line after the login line, and the line of the extra CA.
function markersOn(screen, addresses = []) {
  const lines = screen.split('\n');
  for (const address of addresses) {
    const at = lines.indexOf(address);
    assert.ok(at > 0, `the login address is on the screen:\n${screen}`);
    assert.ok(lines[at - 1].endsWith(LOGIN_LINE), lines[at - 1]);
    lines.splice(at, 1);
  }
  return lines.filter((line) => MARKER.test(line) && !isTrustLine(line));
}

// The entries of the audit log that start writes for the lines of a target, but OPENING, which keeps the connection:
// each must hold no marker, in any field.
const AUDITED = ['target_warn', 'target_up', 'target_review', 'target_skipped'];
const markedEntries = (file) => readAuditEntries(file).map(({ entry }) => entry)
  .filter((entry) => AUDITED.includes(entry.event) && MARKER.test(JSON.stringify(entry)));

async function check(one, w, targets, run, login) {
  const kind = kindByKey(one.kind);
  await ready(run);
  const screen = screenOf(run);
  assert.doesNotMatch(screen, /SKIPPED/, screen);
  // No row is cut.
  assert.deepEqual(screen.split('\n').filter((line) => line.endsWith(CUT_SIGN)), []);
  // Each target is UP (or WARN in place of UP), after each warning of its rules and each other warning of its kind.
  for (const target of targets) {
    if ((one.up ?? targets.map((item) => item.name)).includes(target.name)) assert.match(screen, rowRe(kind.label, 'UP', target.name, '.*'), screen);
    for (const warning of kind.ruleWarnings(target)) assert.ok(shows(screen, target.name, warning), `${warning}\n${screen}`);
  }
  for (const text of one.shows ?? []) assert.ok(screen.includes(text), `${text}\n${screen}`);
  for (const [name, rest] of one.ports?.() ?? []) assert.match(screen, rowRe(PORT_KIND, 'UP', name, rest), screen);
  // No marker shows, but in the one address of a browser login.
  assert.equal(login.opened.length, one.login ? 1 : 0);
  assert.deepEqual(markersOn(screen, login.opened), []);
  if (one.login) assert.ok(login.opened[0].startsWith(`http://auth.${HOST}:${PORT}/authorize?`), login.opened[0]);
  assert.deepEqual(markedEntries(w.auditLog), []);
  // The audit log keeps the connection in OPENING.
  for (const name of one.opening ?? []) {
    const [message] = openingsOf(w.auditLog, name);
    assert.match(message, MARKER, name);
  }
}

test('the screen of start shows no host, user, database or port of any kind; the audit log keeps them', { timeout: 120000 }, async (t) => {
  // Every kind has a case.
  assert.deepEqual([...new Set(CASES.map((one) => one.kind))].sort(), KINDS.map((kind) => kind.key).sort());
  for (const [i, one] of CASES.entries()) {
    await t.test(`${one.kind} ${i}`, async () => {
      const { w, targets } = await worldOf(one);
      // The place of the login in the store, taken by a folder while the browser logs in.
      const place = async () => {
        const vault = vaultAccess({ env: w.env, terminal: { canAsk: false, exclusive: (fn) => fn(), note() {} } });
        fs.mkdirSync((await vault.itemPath('login', 'default/cloud')).path, { recursive: true });
      };
      const login = browser(place);
      const proc = wideProcess(one.login ? { stdin: ttyStdin() } : {});
      const run = launch(w, { all: true }, { process: proc, limits: { kubeCloseMs: 1 }, ...(one.login ? { openBrowser: login.open } : {}) });
      let failure = null;
      try {
        await check(one, w, targets, run, login);
      } catch (err) {
        failure = err;
      }
      const code = await stopWith(run);
      if (failure !== null) throw failure;
      assert.equal(code, 0);
      // The closing lines show no marker either.
      assert.deepEqual(markersOn(screenOf(run), login.opened), []);
      assert.deepEqual(markedEntries(w.auditLog), []);
    });
  }
});
