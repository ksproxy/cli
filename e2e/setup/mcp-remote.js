// The remote MCP server of the e2e tests. server-everything serves Streamable HTTP on 127.0.0.1:3001 only (its
// default), started by npx from its cache with no network. In front of it, this https server on port 8443 holds the
// certificate of the run and lets in only requests that carry the bearer token of the run; it drops that header before
// it passes a request on. A second way in is for the target gateway-mcp (e2e/driver/inventory.js), which has no
// bearer token: a request that carries the header X-Gateway-Key with the key of the run (secretHeaders) is let in too,
// and the front drops that header as well. Every request is written to /httplog/mcp-requests.log as one JSON line:
// method, path, status, whether the bearer token and the key were right, wrong or missing, the Host header (the
// address of the server itself) and the plain header X-Client-Name, never a value, so that the driver can show which requests carried what. Files in /secrets: server.crt, server.key,
// token, gateway_key.
import { spawn } from 'node:child_process';
import { timingSafeEqual } from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import https from 'node:https';
import net from 'node:net';
import { setTimeout as sleep } from 'node:timers/promises';

const UPSTREAM = { host: '127.0.0.1', port: 3001 };
const PORT = 8443;
const expected = Buffer.from(`Bearer ${fs.readFileSync('/secrets/token', 'utf8').trim()}`);
const gatewayKey = Buffer.from(fs.readFileSync('/secrets/gateway_key', 'utf8').trim());
const LOG = '/httplog/mcp-requests.log';
// Headers of one connection only, which each side sets for itself.
const HOP = ['connection', 'keep-alive', 'transfer-encoding', 'upgrade', 'proxy-connection'];

const server = spawn('npx', ['-y', '@modelcontextprotocol/server-everything@2.3.1', 'streamableHttp'], {
  env: { ...process.env, npm_config_offline: 'true', PORT: String(UPSTREAM.port) },
  stdio: ['ignore', 'inherit', 'inherit'],
});
server.on('exit', (code, signal) => {
  console.error(`server-everything stopped (${code ?? signal})`);
  process.exit(1);
});
for (const name of ['SIGTERM', 'SIGINT']) {
  process.on(name, () => {
    server.kill('SIGTERM');
    process.exit(0);
  });
}

// ok, wrong or none, for a header value against the one the run expects.
const stateOf = (header, want) => {
  if (header === undefined) return 'none';
  const given = Buffer.from(header);
  return given.length === want.length && timingSafeEqual(given, want) ? 'ok' : 'wrong';
};
const logRequest = (req, status, bearer, gateway) => fs.appendFileSync(LOG, `${JSON.stringify({
  method: req.method, path: req.url, status, bearer, gateway, host: req.headers.host ?? null, client: req.headers['x-client-name'] ?? null,
})}\n`);
const without = (headers, names) => Object.fromEntries(Object.entries(headers).filter(([name]) => !names.includes(name)));

const front = https.createServer({
  cert: fs.readFileSync('/secrets/server.crt'),
  key: fs.readFileSync('/secrets/server.key'),
}, (req, res) => {
  const bearer = stateOf(req.headers.authorization, expected);
  const gateway = stateOf(req.headers['x-gateway-key'], gatewayKey);
  if (bearer !== 'ok' && gateway !== 'ok') {
    console.log(`401 ${req.method} ${req.url}`);
    logRequest(req, 401, bearer, gateway);
    res.writeHead(401, { 'Content-Type': 'text/plain', 'WWW-Authenticate': 'Bearer' });
    res.end('a valid bearer token is needed\n');
    return;
  }
  const headers = { ...without(req.headers, ['authorization', 'x-gateway-key', 'host', ...HOP]), host: `${UPSTREAM.host}:${UPSTREAM.port}` };
  const out = http.request({ ...UPSTREAM, method: req.method, path: req.url, headers }, (back) => {
    console.log(`${back.statusCode} ${req.method} ${req.url}`);
    logRequest(req, back.statusCode, bearer, gateway);
    res.writeHead(back.statusCode, without(back.headers, HOP));
    back.pipe(res);
  });
  out.on('error', (err) => {
    console.error(`upstream: ${err.message}`);
    if (!res.headersSent) res.writeHead(502, { 'Content-Type': 'text/plain' });
    res.end('upstream failed\n');
  });
  req.pipe(out);
});

// Listen only once the server answers on its port, so that the health check means the whole chain is up.
const deadline = Date.now() + 120000;
for (;;) {
  const ready = await new Promise((resolve) => {
    const socket = net.connect(UPSTREAM, () => {
      socket.end();
      resolve(true);
    });
    socket.on('error', () => resolve(false));
  });
  if (ready) break;
  if (Date.now() > deadline) throw new Error('server-everything did not open its port within 120 s');
  await sleep(200);
}
front.listen(PORT, '0.0.0.0', () => console.log(`https front on port ${PORT}`));
