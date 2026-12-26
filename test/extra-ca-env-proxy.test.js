import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import https from 'node:https';
import net from 'node:net';
import path from 'node:path';
import { caSigned } from './fixtures/self-signed.js';
import { tempDir } from './temp.js';

// The extra CAs through a proxy of the environment. start trusts the extra CA files with applyExtraCas, which sets
// Node's default CAs; with NODE_USE_ENV_PROXY=1, Node's own agent then makes the TLS connection to the service inside
// the CONNECT tunnel of HTTPS_PROXY, and that connection must trust the extra CAs too. Node reads NODE_USE_ENV_PROXY
// when it starts, so only a child Node can have it: each case runs one child that trusts the CA file with the real
// applyExtraCas (or not), then sends one GET with the http engine's send.

const trustModule = new URL('../src/inventory/trust.js', import.meta.url).href;
const engine = new URL('../src/kinds/engines/http.js', import.meta.url).href;
const { caCert, cert, key } = caSigned('localhost');
const REACH = { exitCode: 1, stdout: '', stderr: 'the service could not be reached\n' };
const ANSWER = {
  exitCode: 0, stdout: 'HTTP 200\ncontent-type: (none)\n\nthrough the proxy', stderr: '', ownStderr: true, truncated: false, cutOff: false, httpStatus: 200,
};

const closers = [];
after(() => Promise.all(closers.map((close) => close())));

const listen = (server) => new Promise((resolve) => {
  server.listen(0, '127.0.0.1', () => resolve(server.address().port));
});

// A loopback proxy that answers CONNECT only, to 127.0.0.1 whatever host is named, and keeps each request line.
async function connectProxy() {
  const lines = [];
  const sockets = new Set();
  const keep = (socket) => {
    sockets.add(socket);
    socket.on('close', () => sockets.delete(socket));
    socket.on('error', () => {});
  };
  const server = http.createServer((request, response) => {
    lines.push(`${request.method} ${request.url}`);
    response.writeHead(405).end();
  });
  server.on('connect', (request, client, head) => {
    lines.push(`CONNECT ${request.url}`);
    keep(client);
    const upstream = net.connect(Number(request.url.split(':').at(-1)), '127.0.0.1', () => {
      client.write('HTTP/1.1 200 Connection Established\r\n\r\n');
      upstream.write(head);
      upstream.pipe(client);
      client.pipe(upstream);
    });
    keep(upstream);
  });
  const port = await listen(server);
  closers.push(() => {
    for (const socket of sockets) socket.destroy();
    return new Promise((resolve) => { server.close(resolve); });
  });
  return { port, lines };
}

// A child Node with env that trusts caFile with applyExtraCas when it is not null, then sends one GET of /x to baseUrl
// and prints the result as JSON. The coverage folder of the test run, when there is one, is passed on.
function childGet(baseUrl, env, caFile) {
  const trust = caFile === null ? '' : `const { applyExtraCas } = await import(${JSON.stringify(trustModule)});
applyExtraCas([{ written: 'proxy-root.pem', path: ${JSON.stringify(caFile)} }], { say: () => {}, now: new Date() });`;
  const script = `${trust}
const { readRequest, send } = await import(${JSON.stringify(engine)});
const result = await send({ baseUrl: ${JSON.stringify(baseUrl)}, headers: {}, ...readRequest({ method: 'GET', path: '/x' }), timeoutMs: 5000, maxBytes: 100 });
process.stdout.write(JSON.stringify(result));`;
  const coverage = process.env.NODE_V8_COVERAGE === undefined ? {} : { NODE_V8_COVERAGE: process.env.NODE_V8_COVERAGE };
  const child = spawn(process.execPath, ['--input-type=module', '-e', script], {
    env: { PATH: process.env.PATH, ...coverage, ...env }, stdio: ['ignore', 'pipe', 'inherit'],
  });
  let out = '';
  child.stdout.on('data', (chunk) => { out += chunk; });
  return new Promise((resolve) => { child.on('close', (code) => resolve({ code, result: out === '' ? null : JSON.parse(out) })); });
}

test('the extra CAs are trusted inside the CONNECT tunnel of a proxy of the environment, and only they make the service trusted there', async () => {
  const service = https.createServer({ cert, key }, (request, response) => response.end('through the proxy'));
  const port = await listen(service);
  closers.push(() => new Promise((resolve) => { service.closeAllConnections(); service.close(resolve); }));
  const caFile = path.join(tempDir('ksproxy-envca-'), 'proxy-root.pem');
  fs.writeFileSync(caFile, caCert);
  const proxy = await connectProxy();
  const baseUrl = `https://localhost:${port}/`;
  const proxied = { HTTPS_PROXY: `http://127.0.0.1:${proxy.port}`, NO_PROXY: '', NODE_USE_ENV_PROXY: '1' };

  // Without the extra CA the service is reached through the proxy, and refused as untrusted.
  assert.deepEqual(await childGet(baseUrl, proxied, null), { code: 0, result: REACH });
  assert.deepEqual(proxy.lines, [`CONNECT localhost:${port}`]);
  // With it, the same request through the proxy is trusted and answered.
  assert.deepEqual(await childGet(baseUrl, proxied, caFile), { code: 0, result: ANSWER });
  assert.deepEqual(proxy.lines, [`CONNECT localhost:${port}`, `CONNECT localhost:${port}`]);
  // Without NODE_USE_ENV_PROXY the proxy is not used, and the extra CA is trusted all the same.
  const { NODE_USE_ENV_PROXY, ...direct } = proxied;
  assert.equal(NODE_USE_ENV_PROXY, '1');
  assert.deepEqual(await childGet(baseUrl, direct, caFile), { code: 0, result: ANSWER });
  assert.equal(proxy.lines.length, 2);
});
