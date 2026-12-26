import http from 'node:http';
import { digestOf, sameDigest } from '../server/token.js';

// The tiny web server of ksproxy start --view. It listens on 127.0.0.1 only, serves a fixed list of files from memory
// (never from the file system), and gives four answers behind a key: a stream of the picture and its changes, older
// log lines, one record, and the rule test (POST /api/test, the one route that is not GET: its body goes to ask). The
// data comes from the object `state` that the caller gives. Nothing here writes the key, the Authorization header or a
// body to a log, a file or an error text, and no cookie is read or set.

export const PAGE_LIMITS = Object.freeze({
  maxTabs: 4,
  stallMs: 30000,
  chunkBytes: 65536,
});

// A tab whose waiting changes pass this many bytes is cut.
const MAX_QUEUE = 8 * 1024 * 1024;
const KEEP_ALIVE_MS = 5000;
const HEADERS_MS = 10000;
const MAX_HEADERS = 50;
const MAX_HEADER_BYTES = 8192;
// device:inode:offset
const AT_RE = /^\d+:\d+:\d+$/;
// The key: 32 random bytes as 64 hex characters. Nothing else lets a request in, an empty text least of all.
const KEY_RE = /^[0-9a-f]{64}$/;
// The route of the rule test, and the most bytes of its body.
const TEST_PATH = '/api/test';
export const MAX_TEST_BODY = 4096;

const SAFE_HEADERS = Object.freeze({
  'Content-Security-Policy': "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'; require-trusted-types-for 'script'; trusted-types 'none'",
  'X-Content-Type-Options': 'nosniff',
  'Referrer-Policy': 'no-referrer',
  'Cache-Control': 'no-store',
  'Cross-Origin-Resource-Policy': 'same-origin',
});

const JSON_TYPE = 'application/json; charset=utf-8';

// Every answer, also a refusal, goes out with these headers.
function setSafeHeaders(res) {
  for (const [name, value] of Object.entries(SAFE_HEADERS)) res.setHeader(name, value);
}

function sendJson(res, status, value, extra = {}) {
  const body = Buffer.from(JSON.stringify(value));
  res.writeHead(status, { 'Content-Type': JSON_TYPE, 'Content-Length': body.length, ...extra });
  res.end(body);
}

// The value of a parameter that is there exactly once, else null.
function oneParam(params, name) {
  const all = params.getAll(name);
  return all.length === 1 ? all[0] : null;
}

// A failed rule test, as src/web/tester-route.js answers one.
const testFailed = (res, status, code, extra = {}) => sendJson(res, status, { ok: false, code, error: code === 'too_large' ? 'the test is too large' : 'the test is not valid' }, extra);

// Starts the page server. files: path -> { type, body }; the entry index.html is the page of /. Gives { port, close,
// tabs }: the port it listens on, close (async, ends every tab) and the number of open stream tabs. A key that is not
// 64 hex characters is refused by a rejected promise, which does not show the key. ask(body), when given, answers the
// rule test: it gets the body as JSON and gives a promise of { status, value }; without it the route is not found.
export function startPage({
  key, files, state, limits, ask,
}) {
  if (typeof key !== 'string' || !KEY_RE.test(key)) return Promise.reject(new Error('the key must be 64 hex characters'));
  const limit = { ...PAGE_LIMITS, ...limits };
  const entries = new Map();
  for (const [name, file] of (files instanceof Map ? files : Object.entries(files))) {
    entries.set(name, { type: file.type, body: Buffer.from(file.body) });
  }
  const keyDigest = digestOf(key);
  const tabs = new Set();
  let hosts = new Set();
  let origins = new Set();

  // The last tab is gone: the state may stop. Its failure is not our failure.
  function stopState() {
    try {
      state.close();
    } catch {
      // nothing to do
    }
  }

  function drop(tab) {
    if (!tabs.delete(tab)) return;
    clearTimeout(tab.timer);
    tab.queue = [];
    // A tab cut while state.open or state.picture runs: openStream stops the state after those calls, not inside them.
    if (tabs.size === 0 && !tab.opening) stopState();
  }

  function kill(tab) {
    drop(tab);
    tab.res.destroy();
  }

  // The next text for a tab: a piece of the first picture, then what waits in the queue.
  function nextPiece(tab) {
    if (tab.next < tab.items.length) {
      let text = '';
      let bytes = 0;
      while (tab.next < tab.items.length && bytes < limit.chunkBytes) {
        const json = JSON.stringify(tab.items[tab.next]);
        // undefined, a function or a symbol gives no text: not JSON
        if (json === undefined) throw new TypeError('not JSON');
        const line = `${json}\n`;
        tab.next += 1;
        text += line;
        bytes += Buffer.byteLength(line);
      }
      return text;
    }
    if (tab.queue.length > 0) {
      const text = tab.queue.join('');
      tab.queue = [];
      tab.queued = 0;
      return text;
    }
    return null;
  }

  // The tab does not take more for now: wait for drain, and cut the tab when it takes nothing for stallMs.
  function block(tab) {
    tab.blocked = true;
    tab.timer = setTimeout(() => kill(tab), limit.stallMs);
    tab.res.once('drain', () => {
      clearTimeout(tab.timer);
      tab.blocked = false;
      // eslint-disable-next-line no-use-before-define
      pump(tab);
    });
  }

  // Writes to a tab until the socket says stop. A piece that cannot be made (not JSON) cuts the tab.
  function pump(tab) {
    try {
      while (tab.ready && !tab.blocked) {
        const piece = nextPiece(tab);
        if (piece === null) return;
        if (!tab.res.write(piece)) block(tab);
      }
    } catch {
      kill(tab);
    }
  }

  // One change of the state, as one JSON line, for every tab.
  function onChange(change) {
    let json;
    try {
      json = JSON.stringify(change);
    } catch {
      json = undefined;
    }
    if (json === undefined) {
      for (const tab of [...tabs]) kill(tab);
      return;
    }
    const line = `${json}\n`;
    for (const tab of [...tabs]) {
      tab.queue.push(line);
      tab.queued += Buffer.byteLength(line);
      // After the pump: a tab that takes the change is not cut, only one whose queue stays over the limit.
      pump(tab);
      if (tab.queued > MAX_QUEUE) kill(tab);
    }
  }

  function openStream(res) {
    if (tabs.size >= limit.maxTabs) {
      sendJson(res, 429, { error: 'too many tabs' });
      return;
    }
    const tab = {
      res, items: [], next: 0, queue: [], queued: 0, ready: false, blocked: false, opening: true, timer: null,
    };
    tabs.add(tab);
    res.on('close', () => drop(tab));
    let items;
    try {
      if (tabs.size === 1) state.open(onChange);
      items = state.picture();
    } catch {
      tab.opening = false;
      drop(tab);
      sendJson(res, 500, { error: 'failed' });
      return;
    }
    tab.opening = false;
    // The tab was cut inside those calls (a change it could not take): nothing more to do for it.
    if (!tabs.has(tab)) {
      if (tabs.size === 0) stopState();
      return;
    }
    res.writeHead(200, { 'Content-Type': 'application/x-ndjson; charset=utf-8' });
    res.flushHeaders();
    tab.items = items;
    tab.ready = true;
    pump(tab);
  }

  // /api/log and /api/record: a project of the state and a place, else 404.
  function openOne(res, params, answer) {
    const project = oneParam(params, 'project');
    const at = oneParam(params, 'at');
    if (project === null || at === null || !AT_RE.test(at) || !state.projects().includes(project)) return false;
    const found = answer(project, at);
    if (found === null) return false;
    sendJson(res, 200, found);
    return true;
  }

  // The body of the rule test: application/json, at most MAX_TEST_BODY bytes (a larger one is answered at once, and
  // the connection closed after the answer), a JSON object; then ask's answer. A request that ends before its body is
  // whole gets nothing.
  function openTest(req, res) {
    if (ask === undefined) return false;
    const type = String(req.headers['content-type'] ?? '').split(';')[0].trim().toLowerCase();
    if (type !== 'application/json') {
      testFailed(res, 415, 'bad_request');
      return true;
    }
    const chunks = [];
    let size = 0;
    const onEnd = () => {
      let body;
      try {
        body = JSON.parse(Buffer.concat(chunks).toString('utf8'));
      } catch {
        testFailed(res, 400, 'bad_request');
        return;
      }
      Promise.resolve().then(() => ask(body)).then(({ status, value }) => sendJson(res, status, value), () => sendJson(res, 500, { error: 'failed' }));
    };
    // Past the limit nothing more is read or answered: the answer goes out, then the connection is cut.
    const onData = (chunk) => {
      size += chunk.length;
      if (size > MAX_TEST_BODY) {
        req.off('data', onData);
        req.off('end', onEnd);
        res.on('finish', () => req.destroy());
        testFailed(res, 413, 'too_large', { Connection: 'close' });
        return;
      }
      chunks.push(chunk);
    };
    req.on('data', onData);
    req.on('end', onEnd);
    return true;
  }

  function route(req, res) {
    const target = req.url;
    const cut = target.indexOf('?');
    const pathname = cut === -1 ? target : target.slice(0, cut);
    const params = new URLSearchParams(cut === -1 ? '' : target.slice(cut + 1));
    const apis = {
      [TEST_PATH]: () => openTest(req, res),
      '/api/stream': () => { openStream(res); return true; },
      '/api/log': () => openOne(res, params, (project, at) => {
        const lines = state.older(project, at);
        return lines === null ? null : { lines };
      }),
      '/api/record': () => openOne(res, params, (project, at) => state.record(project, at)),
    };
    const api = Object.hasOwn(apis, pathname) ? apis[pathname] : null;
    if (api !== null) {
      const header = req.headers.authorization ?? '';
      const presented = header.startsWith('Bearer ') ? header.slice(7) : '';
      if (!sameDigest(digestOf(presented), keyDigest)) {
        sendJson(res, 401, { error: 'key needed' });
        return;
      }
      if (!api()) sendJson(res, 404, { error: 'not found' });
      return;
    }
    const file = entries.get(pathname === '/' ? 'index.html' : pathname.slice(1));
    if (file === undefined) {
      sendJson(res, 404, { error: 'not found' });
      return;
    }
    res.writeHead(200, { 'Content-Type': file.type, 'Content-Length': file.body.length });
    res.end(file.body);
  }

  function handle(req, res) {
    setSafeHeaders(res);
    // Host and Origin first, on every route: this stops a page of another site, also by a rebound name.
    if (!hosts.has(req.headers.host) || (req.headers.origin !== undefined && !origins.has(req.headers.origin))) {
      sendJson(res, 403, { error: 'not allowed' });
      return;
    }
    // HEAD is not served either. The rule test is POST only, and its Origin must be there.
    const testing = req.url.split('?')[0] === TEST_PATH;
    const method = testing ? 'POST' : 'GET';
    if (req.method !== method) {
      sendJson(res, 405, { error: `${method} only` }, { Allow: method });
      return;
    }
    if (testing && req.headers.origin === undefined) {
      sendJson(res, 403, { error: 'not allowed' });
      return;
    }
    try {
      route(req, res);
    } catch {
      sendJson(res, 500, { error: 'failed' });
    }
  }

  const server = http.createServer({ maxHeaderSize: MAX_HEADER_BYTES }, handle);
  server.keepAliveTimeout = KEEP_ALIVE_MS;
  server.headersTimeout = HEADERS_MS;
  server.requestTimeout = HEADERS_MS;
  server.maxHeadersCount = MAX_HEADERS;
  // Any Expect header is refused, 100-continue too.
  const refuseExpectation = (req, res) => {
    setSafeHeaders(res);
    sendJson(res, 417, { error: 'not supported' });
  };
  server.on('checkContinue', refuseExpectation);
  server.on('checkExpectation', refuseExpectation);
  // A request the parser refuses gets a 400 when nothing was written yet on its socket (an answer under way is cut).
  server.on('clientError', (err, socket) => {
    if (!socket.writable || socket.bytesWritten > 0) {
      socket.destroy();
      return;
    }
    const head = Object.entries(SAFE_HEADERS).map(([name, value]) => `${name}: ${value}\r\n`).join('');
    socket.end(`HTTP/1.1 400 Bad Request\r\n${head}Content-Length: 0\r\nConnection: close\r\n\r\n`);
  });

  let closing = null;
  function close() {
    if (closing === null) {
      closing = new Promise((resolve) => {
        for (const tab of [...tabs]) kill(tab);
        server.close(() => resolve());
        server.closeAllConnections();
      });
    }
    return closing;
  }

  return new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => {
      server.off('error', reject);
      const { port } = server.address();
      hosts = new Set([`127.0.0.1:${port}`, `localhost:${port}`]);
      origins = new Set([`http://127.0.0.1:${port}`, `http://localhost:${port}`]);
      resolve({ port, close, tabs: () => tabs.size });
    });
  });
}
