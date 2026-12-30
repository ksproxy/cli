import test, { after, before } from 'node:test';
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import https from 'node:https';
import net from 'node:net';
import path from 'node:path';
import tls from 'node:tls';
import { validateInventory } from '../src/inventory/inventory.js';
import esKind from '../src/kinds/elasticsearch/index.js';
import { openStream, streamArgs } from '../src/kinds/engines/tunnel.js';
import httpKind from '../src/kinds/http/index.js';
import { hostAnswers } from '../src/kinds/http/reach.js';
import mcpKind, { limits } from '../src/kinds/mcp/index.js';
import { askJson } from '../src/kinds/mcp/oauth-http.js';
import mqKind from '../src/kinds/rabbitmq/index.js';
import redisKind from '../src/kinds/redis/index.js';
import { ensureDir, socketDir } from '../src/inventory/paths.js';
import { applyExtraCas, bundleText } from '../src/inventory/trust.js';
import { startHttpStandIn } from './fixtures/mcp-server.js';
import { respServer, simpleAnswer } from './fixtures/resp-server.js';
import { caSigned } from './fixtures/self-signed.js';
import { alive, waitFor } from './start-helpers.js';
import { tempDir } from './temp.js';

// The proof that every kind that connects with Node trusts the extra CA files: a made-up proxy root CA signs the
// certificate of a loopback TLS server for each kind, as a proxy that replaces certificates does. With Node's default
// CAs every connection is refused as untrusted; after the one real applyExtraCas of this process, with a file that
// holds the CA, every one succeeds. Each connection is made by the kind's own code (a call, a doctor check, the open,
// call and ping of a remote MCP server, or a request of its browser login, which use fetch), directly and through a
// fake tunnel for the kinds that take one (mcp takes none). No kind passes a CA of its own: each follows Node's
// default list. The guard of trustExtraCas, not Node, allows one real set of the list per process, so the tests run
// in order: refused, then trusted; the list is put back after them.

const key = (name) => ['KSPROXY', name].join('_');
const fakeSsh = new URL('./fixtures/fake-ssh.js', import.meta.url).pathname;
const TOKEN_VAR = 'CA_PROOF_TOKEN';
const TOKEN = 'tk-PR00F-6d1e-unmistakable';
const USER_VAR = 'CA_PROOF_USER';
const USER = 'proof-reader';
const PASSWORD_VAR = 'CA_PROOF_PASSWORD';
const PASSWORD = 'pw-PR00F-2b7c-unmistakable';
const UNTRUSTED = 'UNABLE_TO_VERIFY_LEAF_SIGNATURE';
const NOT_TRUSTED = 'the server\'s certificate is not trusted; set "extraCaFiles", or NODE_EXTRA_CA_CERTS for start, to its CA';
const PING_EVERY_MS = limits.pingEveryMs;

const { caCert, cert, key: certKey } = caSigned('localhost');
const saved = tls.getCACertificates('default');
const fingerprints = (pems) => pems.map((pem) => new crypto.X509Certificate(pem).fingerprint256).sort();

// Every TLS socket of a client, through a spy on tls.connect that passes each call on unchanged: the kinds, Node's
// https agent and fetch all connect through it, so the reason of a refusal is read from the socket itself.
const made = [];
const realConnect = tls.connect;
tls.connect = (...args) => {
  const socket = realConnect(...args);
  made.push(socket);
  return socket;
};

const closers = [];
const servers = {};
after(async () => {
  tls.connect = realConnect;
  tls.setDefaultCACertificates(saved);
  limits.pingEveryMs = PING_EVERY_MS;
  for (const close of closers) await close();
});

const listen = (server) => new Promise((resolve) => {
  server.listen(0, '127.0.0.1', resolve);
});

// The https service of the three kinds on the http engine: it keeps each request and answers it with JSON that the
// doctor checks of elasticsearch (status) and rabbitmq (name) accept.
async function httpsService() {
  const requests = [];
  const server = https.createServer({ cert, key: certKey }, (req, res) => {
    requests.push(`${req.method} ${req.url}`);
    req.resume();
    res.writeHead(200, { 'content-type': 'application/json' });
    res.end('{"status":"green","name":"monitoring"}');
  });
  await listen(server);
  closers.push(() => new Promise((resolve) => {
    server.closeAllConnections();
    server.close(resolve);
  }));
  return { port: server.address().port, requests };
}

// The MCP stand-in speaks plain HTTP: this front ends TLS with the CA-signed certificate and passes each connection on
// to it, so that fetch meets the certificate the proxy would show.
async function tlsFront(port) {
  const sockets = new Set();
  const keep = (socket) => {
    sockets.add(socket);
    socket.on('error', () => {});
    socket.on('close', () => sockets.delete(socket));
  };
  const server = tls.createServer({ cert, key: certKey }, (socket) => {
    const inner = net.connect(port, '127.0.0.1');
    keep(socket);
    keep(inner);
    socket.pipe(inner).pipe(socket);
  });
  server.on('tlsClientError', () => {});
  await listen(server);
  closers.push(() => new Promise((resolve) => {
    for (const socket of sockets) socket.destroy();
    server.close(resolve);
  }));
  return server.address().port;
}

before(async () => {
  servers.web = await httpsService();
  servers.cache = await respServer(simpleAnswer, { tlsOptions: { cert, key: certKey } });
  closers.push(() => servers.cache.close());
  servers.mcp = await startHttpStandIn();
  closers.push(() => servers.mcp.close());
  servers.mcpPort = await tlsFront(Number(new URL(servers.mcp.url).port));
  // A front of its own for the browser login: fetch keeps a connection to an address for later requests, and the
  // login's request must make a new one.
  servers.loginPort = await tlsFront(Number(new URL(servers.mcp.url).port));
});

const pidsOf = (file) => (fs.existsSync(file) ? fs.readFileSync(file, 'utf8').trim().split('\n').filter(Boolean).map(Number) : []);

// fn with a tunnel of the shape the core gives a kind, { connect }: each stream a fake ssh child in stream mode, joined
// to the loopback port, to the service address of the target as tunnelTo gives it. Then every stream is destroyed and
// its child gone.
async function throughTunnel(port, to, fn) {
  const dir = tempDir('ksproxy-ca-');
  const env = {
    ...process.env, [key('SSH')]: fakeSsh, [key('STATE_DIR')]: dir, [key('FAKE_SSH_STREAM_PORT')]: String(port), [key('FAKE_SSH_PID_LOG')]: path.join(dir, 'pids'),
  };
  ensureDir(socketDir(env));
  const socket = path.join(socketDir(env), 'tnl-test');
  fs.writeFileSync(socket, '');
  const args = streamArgs({ socket, jumps: [], to });
  const streams = [];
  const result = await fn(Object.freeze({
    connect() {
      const stream = openStream(args, env);
      streams.push(stream);
      return stream;
    },
  }));
  assert.ok(streams.length > 0, 'no stream of the tunnel was made');
  await waitFor(() => streams.every((stream) => stream.destroyed), 10000, 'every stream to be destroyed');
  await waitFor(() => pidsOf(env[key('FAKE_SSH_PID_LOG')]).every((pid) => !alive(pid)), 10000, 'every stream ssh to end');
  return result;
}

const ALLOWED = { allowed: true, rule: 'any' };
const signal = new AbortController().signal;
const REACH = { exitCode: 1, stdout: '', stderr: 'the server could not be reached\n' };
const GOT = {
  exitCode: 0, stdout: 'HTTP 200\ncontent-type: application/json\n\n{"status":"green","name":"monitoring"}', stderr: '', ownStderr: true, truncated: false, cutOff: false, httpStatus: 200,
};
const basicTarget = (kind) => (baseUrl) => ({
  kind, name: 'svc', baseUrl, auth: { basicUserEnv: USER_VAR, basicPasswordEnv: PASSWORD_VAR }, description: '', allow: 'any',
});
const BASIC = { [USER_VAR]: USER, [PASSWORD_VAR]: PASSWORD };
const HTTP_KINDS = [
  {
    kind: httpKind,
    target: (baseUrl) => ({
      kind: 'http', name: 'grafana', baseUrl, auth: { bearerEnv: TOKEN_VAR }, description: '', allow: ['GET /x'],
    }),
    secrets: { [TOKEN_VAR]: TOKEN },
    input: { method: 'GET', path: '/x' },
    // The doctor check of http is hostAnswers with no tlsOptions: the handshake alone.
    refusedCheck: (port, tunnelled) => ({
      ok: false,
      detail: tunnelled ? `no TLS answer from port ${port} through the tunnel (${UNTRUSTED})` : `the TLS handshake with port ${port} failed (${UNTRUSTED})`,
    }),
    trustedCheck: { ok: true, detail: 'host answers' },
  },
  {
    kind: esKind,
    target: basicTarget('elasticsearch'),
    secrets: BASIC,
    input: { method: 'GET', path: '/_cat/indices' },
    refusedCheck: () => ({ ok: false, detail: `could not connect: ${NOT_TRUSTED}` }),
    trustedCheck: { ok: true, detail: 'cluster green' },
  },
  {
    kind: mqKind,
    target: basicTarget('rabbitmq'),
    secrets: BASIC,
    input: { method: 'GET', path: '/api/queues/%2F' },
    refusedCheck: () => ({ ok: false, detail: `could not connect: ${NOT_TRUSTED}` }),
    trustedCheck: { ok: true, detail: 'the user is known' },
  },
];
const ctxOf = (secrets, input, opened) => ({
  secrets, timeoutMs: 5000, maxBytes: 262144, signal, input, opened,
});
const checkCtx = (secrets) => ({ secrets, timeoutMs: 5000, signal });

const redisTarget = (port) => ({
  kind: 'redis', name: 'cache', host: 'localhost', port, tls: true, db: 2, userEnv: null, passwordEnv: PASSWORD_VAR, allow: ['GET *'],
});
const REDIS_SECRETS = { [PASSWORD_VAR]: PASSWORD };
const REDIS_REFUSED = { exitCode: 1, stdout: '', stderr: 'the server could not be reached over TLS, or its certificate is not trusted for this host\n' };

// The open of a remote MCP server, then, once it is open, one call, one ping and the close, each through fetch.
async function mcpRound() {
  const target = validateInventory({
    mcp: [{ name: 'remote', url: `https://localhost:${servers.mcpPort}/mcp`, allow: ['tool_1'] }],
  }).mcp[0];
  const said = [];
  const result = await mcpKind.open(target, {
    env: {}, secrets: {}, signal, say: (line) => said.push(line),
  });
  if (!result.ok) return { result, said };
  const opened = { kind: 'mcp', target, ...result.extras };
  try {
    const answer = await mcpKind.perform(target, ALLOWED, ctxOf({}, { tool: 'tool_1', arguments: { key: 'k' } }, opened));
    limits.pingEveryMs = 0;
    const state = await mcpKind.probe(target, { opened });
    return {
      result: { ok: true }, said, answer, state,
    };
  } finally {
    limits.pingEveryMs = PING_EVERY_MS;
    await mcpKind.close(opened);
  }
}

// Every way a kind connects: { name, run, refused, trusted }. run makes the connection through the kind's own code and
// gives its result; refused and trusted are what it gives with the default CAs and with the proxy CA added, a value or
// a function that checks the result.
function ways() {
  const { web, cache } = servers;
  const direct = `https://localhost:${web.port}/api/`;
  const routed = 'https://localhost/api/';
  const list = [];
  for (const k of HTTP_KINDS) {
    const name = k.kind.key;
    const call = (baseUrl, opened) => k.kind.perform(k.target(baseUrl), ALLOWED, ctxOf(k.secrets, k.input, { target: k.target(baseUrl), ...opened }));
    const check = (baseUrl, tunnel) => k.kind.doctor({ kind: name, target: k.target(baseUrl), tunnel }, checkCtx(k.secrets));
    const to = k.kind.tunnelTo(k.target(routed));
    list.push(
      {
        name: `${name}: a call`, run: () => call(direct), refused: REACH, trusted: GOT,
      },
      {
        name: `${name}: a call through a tunnel`, run: () => throughTunnel(web.port, to, (tunnel) => call(routed, { tunnel })), refused: REACH, trusted: GOT,
      },
      {
        name: `${name}: the doctor check`, run: () => check(direct), refused: k.refusedCheck(web.port, false), trusted: k.trustedCheck,
      },
      {
        name: `${name}: the doctor check through a tunnel`,
        run: () => throughTunnel(web.port, to, (tunnel) => check(routed, tunnel)),
        refused: k.refusedCheck(443, true),
        trusted: k.trustedCheck,
      },
    );
  }
  list.push({
    name: 'hostAnswers with no options and no tlsOptions',
    run: () => hostAnswers(new URL(direct)),
    refused: HTTP_KINDS[0].refusedCheck(web.port, false),
    trusted: HTTP_KINDS[0].trustedCheck,
  });
  const routedCache = redisTarget(6380);
  const redisCall = (target, opened) => redisKind.perform(target, ALLOWED, ctxOf(REDIS_SECRETS, 'get k', opened));
  const redisCheck = (target, tunnel) => redisKind.doctor({ kind: 'redis', target, tunnel }, checkCtx(REDIS_SECRETS));
  list.push(
    {
      name: 'redis: a call', run: () => redisCall(redisTarget(cache.port)), refused: REDIS_REFUSED, trusted: { exitCode: 0, stdout: '"value-of-k"\n', stderr: '' },
    },
    {
      name: 'redis: a call through a tunnel',
      run: () => throughTunnel(cache.port, redisKind.tunnelTo(routedCache), (tunnel) => redisCall(routedCache, { tunnel })),
      refused: REDIS_REFUSED,
      trusted: { exitCode: 0, stdout: '"value-of-k"\n', stderr: '' },
    },
    {
      name: 'redis: the doctor check', run: () => redisCheck(redisTarget(cache.port)), refused: { ok: false, detail: 'could not connect' }, trusted: { ok: true, detail: 'PONG' },
    },
    {
      name: 'redis: the doctor check through a tunnel',
      run: () => throughTunnel(cache.port, redisKind.tunnelTo(routedCache), (tunnel) => redisCheck(routedCache, tunnel)),
      refused: { ok: false, detail: 'could not connect' },
      trusted: { ok: true, detail: 'PONG' },
    },
    {
      name: 'mcp: the open, a call and a ping of a remote server, through fetch',
      run: mcpRound,
      refused: (got) => {
        assert.deepEqual(got.result, { ok: false, error: 'the MCP server could not be reached; the reason is in the terminal of the session' });
        assert.equal(got.said.length, 1);
        assert.match(got.said[0], /^the MCP server failed: the MCP server could not be reached for server\/discover: the server's certificate is not trusted\b/);
      },
      trusted: {
        result: { ok: true },
        said: [],
        answer: {
          exitCode: 0, stdout: 'called tool_1 with {"key":"k"}', stderr: '', truncated: false,
        },
        state: 'up',
      },
    },
    {
      // The browser login asks with the global fetch, which follows the CA list of the process: nothing of its own.
      name: 'mcp: a request of the browser login, through fetch',
      run: () => askJson(`https://localhost:${servers.loginPort}/mcp`),
      refused: { error: 'a server of the login could not be reached', reason: NOT_TRUSTED },
      trusted: (got) => assert.deepEqual([got.status, got.body], [400, null]),
    },
  );
  return list;
}

// Runs one way and checks its result and every TLS socket it made: at least one, each refused by Node as signed by a
// CA it does not know, or each trusted.
async function connectAs(way, outcome) {
  made.length = 0;
  const got = await way.run();
  const expected = way[outcome];
  if (typeof expected === 'function') expected(got);
  else assert.deepEqual(got, expected, way.name);
  assert.ok(made.length > 0, `${way.name}: no TLS connection was made`);
  for (const socket of made) {
    if (outcome === 'refused') assert.equal(socket.authorizationError, UNTRUSTED, way.name);
    else assert.equal(socket.authorized, true, way.name);
  }
}

test('caSigned gives a made-up root CA and a certificate for the host that it signed, and no more', () => {
  const ca = new crypto.X509Certificate(caCert);
  const server = new crypto.X509Certificate(cert);
  assert.equal(ca.subject, 'O=Example Proxy\nCN=Proxy Root CA');
  assert.equal(ca.issuer, ca.subject);
  assert.equal(ca.ca, true);
  assert.equal(ca.verify(ca.publicKey), true);
  assert.equal(server.subject, 'CN=localhost');
  assert.equal(server.issuer, ca.subject);
  assert.equal(server.ca, false);
  assert.equal(server.subjectAltName, 'DNS:localhost');
  assert.equal(server.checkIssued(ca), true);
  assert.equal(server.verify(ca.publicKey), true);
  assert.equal(server.checkPrivateKey(crypto.createPrivateKey(certKey)), true);
  assert.equal(server.checkHost('localhost'), 'localhost');
  assert.equal(server.checkHost('web1.example.com'), undefined);
  // Each call makes a new CA of the same name, whose key did not sign this certificate.
  const other = new crypto.X509Certificate(caSigned('localhost').caCert);
  assert.equal(other.subject, ca.subject);
  assert.equal(server.verify(other.publicKey), false);
});

test('with the default CAs, every kind refuses the server as untrusted, directly and through a tunnel, before it sends anything', async () => {
  assert.ok(!fingerprints(saved).includes(new crypto.X509Certificate(caCert).fingerprint256));
  for (const way of ways()) await connectAs(way, 'refused');
  // Nothing of a call reached a server: no request, no command, no credential.
  assert.deepEqual(servers.web.requests, []);
  assert.deepEqual(servers.cache.commands, []);
  assert.deepEqual(servers.mcp.requests(), []);
});

test('after applyExtraCas with a file that holds the proxy CA, every kind trusts the server, directly and through a tunnel', async () => {
  const dir = tempDir('ksproxy-ca-');
  const file = path.join(dir, 'proxy-root.pem');
  fs.writeFileSync(file, caCert);
  const said = [];
  // The real read and the real tls module: what start and doctor call.
  const applied = applyExtraCas([{ written: '~/certs/proxy-root.pem', path: file }], { say: (line) => said.push(line), now: new Date() });
  try {
    const until = new crypto.X509Certificate(caCert).validToDate.toISOString().slice(0, 10);
    assert.deepEqual(said, [`extra CA: Proxy Root CA, until ${until} (from "~/certs/proxy-root.pem"), expires within 30 days`]);
    assert.deepEqual(fingerprints(applied.before), fingerprints(saved));
    assert.deepEqual(fingerprints(tls.getCACertificates('default')), fingerprints([...saved, caCert]));
    // The system's CAs as the real tls module gives them, for the bundle of psql and mysql, which holds every one of
    // them and the proxy CA. They are read only: the default list holds the CAs of before and the proxy CA, no more.
    assert.deepEqual(Object.keys(applied), ['before', 'system', 'certificates']);
    assert.deepEqual(fingerprints(applied.system), fingerprints(tls.getCACertificates('system')));
    const bundle = bundleText(applied);
    for (const pem of [...applied.system, caCert]) assert.ok(bundle.includes(pem.trimEnd()), 'a CA is missing from the bundle');
    for (const way of ways()) await connectAs(way, 'trusted');
    // Each call reached its server, directly and through the tunnel: the calls of the http kinds and the fixed GET of
    // the doctor checks of elasticsearch and rabbitmq (the check of http sends no request), and the GET of redis.
    assert.deepEqual(servers.web.requests.sort(), [
      'GET /api/_cat/indices', 'GET /api/_cat/indices', 'GET /api/_cluster/health', 'GET /api/_cluster/health',
      'GET /api/api/queues/%2F', 'GET /api/api/queues/%2F', 'GET /api/api/whoami', 'GET /api/api/whoami', 'GET /api/x', 'GET /api/x',
    ]);
    assert.deepEqual(servers.cache.commands.filter(([word]) => word === 'GET'), [['GET', 'k'], ['GET', 'k']]);
    assert.ok(servers.mcp.requests().some((request) => request.message?.method === 'tools/call'));
  } finally {
    tls.setDefaultCACertificates(saved);
  }
  assert.deepEqual(fingerprints(tls.getCACertificates('default')), fingerprints(saved));
});
