// Random request heads, and what a Node server with the options of src/web/server.js makes of each: the head that a
// handler gets, or why there is none.
import http from 'node:http';
import net from 'node:net';
import { dice, pack } from './random.mjs';

const { below, one, chance } = dice(20260301);
const seen = new WeakMap();
const show = (expect) => (req, res) => {
  const given = (name) => req.headers[name] ?? null;
  seen.set(req.socket, {
    expect,
    method: req.method,
    url: req.url,
    host: given('host'),
    origin: given('origin'),
    authorization: given('authorization'),
    content_type: given('content-type'),
    content_length: given('content-length'),
  });
  res.end();
};
const server = http.createServer({ maxHeaderSize: 8192 }, show('Nothing'));
server.maxHeadersCount = 50;
server.on('checkContinue', show('Continue'));
server.on('checkExpectation', show('Other'));
server.on('connection', (socket) => server.emit('made', socket));
const made = new Map();
server.on('made', (socket) => made.set(socket.remotePort, socket));
server.on('clientError', (err, socket) => {
  if (!seen.has(socket)) seen.set(socket, { error: err.code });
  socket.destroy();
});
await new Promise((resolve) => { server.listen(0, '127.0.0.1', resolve); });
const { port } = server.address();

function outcome(text) {
  return new Promise((resolve) => {
    let local;
    let answer = '';
    const client = net.connect(port, '127.0.0.1', () => {
      local = client.localPort;
      client.end(text, 'latin1');
    });
    client.on('data', (piece) => { answer += piece; });
    client.on('error', () => {});
    client.on('close', () => {
      const got = seen.get(made.get(local));
      resolve(got ?? (answer.startsWith('HTTP/1.1 400') ? { error: 'NO_HOST' } : { error: 'NOTHING' }));
    });
  });
}

const METHODS = ['GET', 'GET', 'GET', 'POST', 'POST', 'HEAD', 'PUT', 'OPTIONS', 'DELETE', 'M-SEARCH', 'QUERY', 'get', 'GETT', 'BAD', 'G', ''];
const URLS = ['/', '/', '/api/test', '/api/log?project=a&at=1:2:3', '*', 'http://a@b/c', 'x://', '/\u00e9', '/a b', '/%00', ''];
const VERSIONS = ['HTTP/1.1', 'HTTP/1.1', 'HTTP/1.1', 'HTTP/1.1', 'HTTP/1.0', 'HTTP/2.0', 'HTTP/0.9', 'HTTP/1.2', 'http/1.1', ''];
const NAMES = ['Host', 'host', 'HOST', 'Origin', 'origin', 'Authorization', 'Content-Type', 'Content-Length', 'Expect', 'Connection', 'Transfer-Encoding', 'Upgrade', 'User-Agent', 'X-A', 'a', 'Bad Name', '', 'Cont\u00e9nt'];
const VALUES = ['a', 'b', '127.0.0.1:7', '', ' ', '\t x \t', 'Bearer k', 'application/json', 'text/plain; charset=x', '0', '3', '03', '-1', '100-continue', '100-Continue, x', 'x', 'close', 'keep-alive', 'chunked', 'gzip, chunked', 'websocket', 'upgrade', '\u00ff', 'a\u0001b', 'a\u007fb', 'a, b'];
const EOL = () => (chance(0.985) ? '\r\n' : one(['\n', '\r', '\r\r\n', '\n\r']));
const field = () => `${chance(0.93) ? one(NAMES.slice(0, 15)) : one(NAMES)}${chance(0.99) ? ':' : one([' :', '', '::'])}${one(['', ' ', ' ', '\t '])}${one(VALUES)}`;

function head() {
  const fields = [];
  if (chance(0.85)) fields.push('Host: a');
  const kind = below(10);
  if (kind === 0) {
    // Near the most headers.
    const count = 44 + below(14);
    while (fields.length < count) fields.push(chance(0.1) ? field() : `x${fields.length}: v`);
  } else {
    for (let n = below(7); n > 0; n -= 1) fields.push(field());
  }
  if (chance(0.3)) fields.sort(() => below(3) - 1);
  let url = chance(0.93) ? one(URLS.slice(0, 4)) : one(URLS);
  if (kind === 1) {
    // Near the most bytes: of one value, of the address, or of a name.
    const long = 'v'.repeat(8150 + below(60));
    const where = below(3);
    if (where === 0) fields.push(`p: ${long}`);
    else if (where === 1) url = `/${long}`;
    else fields.push(`${long}: p`);
  }
  let text = `${chance(0.05) ? one(['\r\n', '\n', '\r\n\r\n']) : ''}${chance(0.93) ? one(METHODS.slice(0, 7)) : one(METHODS)} ${url} ${chance(0.93) ? 'HTTP/1.1' : one(VERSIONS)}${EOL()}`;
  for (const line of fields) text += `${line}${EOL()}`;
  text += EOL();
  if (chance(0.12)) {
    const at = below(text.length + 1);
    const put = one(['\0', '\x01', '\r', '\n', ' ', '\t', ':', '\x7f', '\x80', '"', ',']);
    text = chance(0.5) ? text.slice(0, at) + put + text.slice(at) : text.slice(0, at) + put + text.slice(at + 1);
  }
  if (chance(0.05)) text = text.slice(0, below(text.length + 1));
  return text;
}

const lines = [];
await Promise.all(Array.from({ length: 20 }, async () => {
  for (let n = 0; n < 600; n += 1) {
    const text = head();
    lines.push({ text, got: await outcome(text) });
  }
}));
server.closeAllConnections();
server.close();
// The order of the workers is not that of the next run.
lines.sort((a, b) => (a.text < b.text ? -1 : Number(a.text > b.text)));
pack('http', lines);
