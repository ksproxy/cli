// Random bytes for frameReader and random services and pods for findPod of engines/pod-stream.js, with what Node says.
//
//   node make-stream.mjs OUT.jsonl.gz SEED FRAMES PODS
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { findPod, frameReader } from '../../../../../src/kinds/engines/pod-stream.js';
import { random as seeded, write } from './seeded.mjs';

const [out, seed = 'seed', frames = '3000', pods = '1500'] = process.argv.slice(2);
const { next, chance, pick, some } = seeded(seed);
const below = (n) => Math.floor(next() * n);
const lines = [];

// One frame of a server, mostly well formed.
function frame() {
  if (chance(0.04)) return Buffer.from(Array.from({ length: 1 + below(12) }, () => below(256)));
  const op = chance(0.95) ? pick([0, 0, 1, 2, 2, 2, 8, 9, 10]) : below(16);
  const control = op >= 8;
  const len = control ? pick([0, 1, 2, 30, 125, chance(0.1) ? 126 : 3]) : pick([0, 0, 1, 2, 3, 40, 125, 126, 127, 300, chance(0.02) ? pick([65535, 65536]) : 5]);
  const fin = control ? chance(0.95) : chance(0.6);
  let first = (fin ? 0x80 : 0) | op;
  if (chance(0.02)) first |= pick([0x10, 0x20, 0x40]);
  const masked = chance(0.02) ? 0x80 : 0;
  // A length is at times written longer than it needs, or said far over the limit.
  const form = len >= 65536 || chance(0.03) ? 127 : len >= 126 || chance(0.05) ? 126 : len;
  let head;
  if (form === 126) head = Buffer.from([first, masked | 126, len >> 8, len & 0xff]);
  else if (form === 127) {
    head = Buffer.alloc(10);
    head[0] = first;
    head[1] = masked | 127;
    head.writeBigUInt64BE(chance(0.1) ? pick([16777217n, 16777216n, 1n << 40n, (1n << 64n) - 1n]) : BigInt(len), 2);
  } else head = Buffer.from([first, masked | len]);
  return Buffer.concat([head, Buffer.alloc(len, below(256))]);
}

for (let i = 0; i < Number(frames); i += 1) {
  let all = Buffer.concat(Array.from({ length: 1 + below(8) }, frame));
  if (chance(0.3)) all = all.subarray(0, below(all.length + 1));
  const chunks = [];
  for (let at = 0; at < all.length;) {
    const take = 1 + (chance(0.5) ? below(8) : below(400)) + (all.length > 3000 ? 8000 : 0);
    chunks.push(all.subarray(at, at + take));
    at += take;
  }
  const read = frameReader();
  const want = [];
  for (const chunk of chunks) {
    try {
      want.push(read(chunk).map((m) => [m.op, m.payload.length, crypto.createHash('sha256').update(m.payload).digest('hex').slice(0, 16)]));
    } catch (err) {
      want.push(err.message);
      break;
    }
  }
  if (typeof want.at(-1) !== 'string') want.push(read.partial());
  lines.push({ f: 'frames', raw: chunks.map((c) => c.toString('base64')), want });
}

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'ksp-pods-'));
const socket = path.join(dir, 's');
let answers = new Map();
let asked = [];
const server = http.createServer((req, res) => {
  asked.push(req.url);
  const [status, body] = answers.get(req.url.split('?')[0]) ?? [404, '{}'];
  res.writeHead(status, { connection: 'close' });
  res.end(body);
});
await new Promise((resolve) => server.listen(socket, resolve));

const ODD = [undefined, null, true, false, 0, 1, -1, 1.5, '', 'x', [], {}, [1], { a: 1 }];
const maybe = (value, p = 0.9) => (chance(p) ? value : pick(ODD));
const NAMES = ['pg', 'http', 'db', 'a b', 'é', '10', '2', '__proto__', 'toString', ''];
const PORTS = [1, 80, 443, 5432, 5432, 65535, 65536, 0, -1, 5432.5, '5432', 'pg', 'http', 'nope', null, true];
const object = (entries) => Object.fromEntries(entries.filter(([, v]) => v !== undefined));
const container = () => maybe(object([['name', pick(NAMES)], ['ports', maybe(some([0].map(() => null), 0).concat(Array.from({ length: below(3) }, () => maybe(object([['name', maybe(pick(NAMES), 0.95)], ['containerPort', maybe(pick(PORTS), 0.5)]])))))]]));
const pod = () => maybe(object([
  ['metadata', maybe(object([['name', maybe(pick(['a', 'b', 'B', 'é', 'ｚ', '😀', 'a-1', 'a-2', ''])), ], ['deletionTimestamp', chance(0.15) ? pick([...ODD, '2026-01-01T00:00:00Z']) : undefined]]))],
  ['spec', maybe({ containers: maybe(Array.from({ length: below(3) }, container)) })],
  ['status', maybe(object([['phase', maybe(chance(0.85) ? 'Running' : 'Pending')], ['conditions', maybe(Array.from({ length: below(3) }, () => maybe({ type: maybe(pick(['Ready', 'Ready', 'ready'])), status: maybe(pick(['True', 'True', 'False'])) })))]]))],
]), 0.95);

for (let i = 0; i < Number(pods); i += 1) {
  const place = { namespace: pick(['billing', 'a b', 'a/b', 'é', '..', 'x?y#z', "n!*'()"]), service: pick(['postgres', 'c d', 's%2F', '.']), port: pick([5432, 80, 1, 65535]) };
  if (chance(0.25)) place.pod = pick(['postgres-0', 'p q', '..']);
  const selector = maybe(object(Array.from({ length: below(4) }, () => [pick(['app', 'tier', 'a b', '2', '10', '01', 'é', 'k=v,']), chance(0.8) ? pick(['pg', 'db', 'x y', '&=']) : pick([...ODD.slice(1), 1e21, -0, 0.1, { toString: 1 }, [null, [2, 'a']]])])));
  const spec = maybe(object([
    ['type', chance(0.1) ? 'ExternalName' : pick([undefined, 'ClusterIP', 5])],
    ['selector', selector],
    ['ports', maybe(Array.from({ length: below(3) }, () => maybe(object([['port', maybe(chance(0.8) ? place.port : pick(PORTS))], ['targetPort', chance(0.6) ? pick(PORTS) : pick([undefined, {}, []])]]))))],
  ]), 0.95);
  const service = JSON.stringify(maybe({ spec }, 0.97) ?? null);
  const list = JSON.stringify(maybe({ items: maybe(Array.from({ length: below(5) }, pod), 0.95) }, 0.95) ?? null);
  const one = JSON.stringify(pod() ?? null);
  const status = () => (chance(0.95) ? 200 : pick([201, 204, 301, 401, 403, 404, 500, 502]));
  const answer = { service: [status(), service], list: [status(), list], pod: [status(), one] };
  const ns = `/api/v1/namespaces/${encodeURIComponent(place.namespace)}`;
  answers = new Map([
    [`${ns}/services/${encodeURIComponent(place.service)}`, answer.service],
    [`${ns}/pods`, answer.list],
    [`${ns}/pods/${encodeURIComponent(place.pod ?? '')}`, answer.pod],
  ]);
  asked = [];
  let want;
  try {
    want = { found: await findPod(socket, place) };
  } catch (err) {
    want = { error: err.fixed === true ? err.message : null };
  }
  lines.push({ f: 'findPod', raw: [JSON.stringify(place), JSON.stringify(answer)], want: { ...want, asked } });
}
server.close();
fs.rmSync(dir, { recursive: true, force: true });
write(out, lines);
