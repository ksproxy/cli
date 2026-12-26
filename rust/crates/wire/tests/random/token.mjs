// Random files of token.json, whole and broken, and what src/token.js does with each: { file, presented, address, now },
// then the verdict, the state with its record, the lines and the warning, whether the use was written and the revoke.
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import {
  dice, pack, temp, tree,
} from './random.mjs';

const token = await import(pathToFileURL(path.join(tree, 'src/server/token.js')));
const {
  next, below, one, chance,
} = dice(20260101);
const DAY = 24 * 60 * 60 * 1000;
const T0 = Date.parse('2026-11-22T10:00:00.000Z');
const TEXTS = ['ksp_known', 'ksp_other', 'ksp_café', 'x', ' ksp_known'];
const digest = (text) => crypto.createHash('sha256').update(text).digest('hex');

const moment = () => T0 + one([0, 1, 59999, 60000, DAY, 335 * DAY, 335 * DAY + 1, 365 * DAY - 1, 365 * DAY, 400 * DAY, -DAY, below(500 * DAY)]);
const iso = (ms) => new Date(ms).toISOString();
const odd = () => one([null, true, false, 0, 1, 7, '', 'now', [], {}, ['a'], T0, '2026-11-22', '2026-11-22T10:00:00Z', '2026-11-22T10:00:00.000+00:00',
  '2026-11-22t10:00:00.000z', '2026-02-30T10:00:00.000Z', '2026-13-01T10:00:00.000Z', '2026-11-22T24:00:00.000Z', '-000000-01-01T00:00:00.000Z',
  '-000001-01-01T00:00:00.000Z', '+275760-09-13T00:00:00.000Z', '+275760-09-13T00:00:00.001Z', '+002026-11-22T10:00:00.000Z', '0000-01-01T00:00:00.000Z',
  ' 2026-11-22T10:00:00.000Z', '2026-11-22T10:00:00.000Z\n', '2026-11-22T10:00:00.0000Z', 'Sun, 22 Nov 2026 10:00:00 GMT']);
const address = () => one(['127.0.0.1', '::1', 'fe80::1%en0', '192.0.2.10', '', 'a b', 'a'.repeat(64), 'a'.repeat(65), 'café', '"\\"\\', '\u007f', '~', '!', 'x\n', '\u2028', undefined]);

function record() {
  const known = one(TEXTS);
  const used = chance(0.5);
  const r = {
    version: 1,
    sha256: digest(known),
    created: iso(T0),
    expires: iso(T0 + 365 * DAY),
    revoked: chance(0.25) ? iso(moment()) : null,
    lastUsed: used ? iso(moment()) : null,
    lastAddress: used ? one(['127.0.0.1', '::1', '"\\"\\', 'unknown']) : null,
  };
  const keys = Object.keys(r);
  if (chance(0.4)) {
    for (let n = 1 + below(2); n > 0; n -= 1) {
      const key = one(keys);
      if (chance(0.2)) delete r[key];
      else if (key === 'version') r[key] = one([1, 2, '1', null, true, 1.5, [1]]);
      else if (key === 'sha256') {
        r[key] = one([digest(known).toUpperCase(), digest(known).slice(1), `${digest(known)}0`, `${digest(known).slice(1)}g`, `${digest(known)}\n`, `é${digest(known).slice(2)}`, odd()]);
      } else if (key === 'lastAddress') r[key] = chance(0.6) ? address() ?? null : odd();
      else r[key] = chance(0.3) ? iso(moment()) : odd();
    }
  }
  if (chance(0.15)) r[one(['extra', '__proto__', '7', 'é', 'constructor'])] = one([1, 'x', null, { a: [1] }, 'é😀']);
  if (chance(0.1)) return Object.fromEntries(Object.entries(r).reverse());
  return r;
}

// The bytes of a file: the record as JSON in some form, and sometimes damaged.
function file() {
  const r = record();
  let text = one([() => JSON.stringify(r), () => `${JSON.stringify(r, null, 2)}\n`, () => JSON.stringify(r, null, '\t')])();
  if (chance(0.05)) text = text.replace('"version":1', one(['"version":1.0', '"version":1e0', '"version":10e-1', '"version":01', '"version":+1', '"version":1,"version":2', '"version":2,"version":1']));
  if (chance(0.03)) text = one(['', 'null', '[]', '1', '"x"', `[${text}]`, '{}', '{"version":1}']);
  if (chance(0.7)) text = text.padEnd(one([400, 512, 512, 512, 600, 1200, 300]));
  let bytes = Buffer.from(text);
  if (chance(0.03)) bytes = Buffer.concat([Buffer.from([0xef, 0xbb, 0xbf]), bytes]);
  if (chance(0.03)) bytes = Buffer.concat([bytes, Buffer.from(one(['x', '\0', '\u00a0', '\v', '}', ',']))]);
  if (chance(0.06) && bytes.length > 0) bytes[below(bytes.length)] = one([0, 0xff, 0xc3, 0x22, 0x20, 0x5c, 0x0a, 0x7d]);
  if (chance(0.03)) bytes = bytes.subarray(0, below(bytes.length + 1));
  if (chance(0.03) && bytes.includes('}')) {
    const end = bytes.lastIndexOf('}');
    bytes = Buffer.concat([bytes.subarray(0, end), Buffer.from(',"raw":"'), Buffer.from([0xff, 0xe2, 0x82, 0xf0]), Buffer.from('"'), bytes.subarray(end)]);
  }
  return bytes;
}

const env = { KSPROXY_STATE_DIR: path.join(temp('kw-'), 'st') };
const at = token.tokenPath(env);
fs.mkdirSync(path.dirname(at), { recursive: true });
const lines = [];
for (let n = 0; n < 6000; n += 1) {
  const bytes = file();
  const presented = one([...TEXTS, 'ksp_known', '', undefined]);
  const from = address();
  const ms = moment();
  const now = new Date(ms);
  fs.writeFileSync(at, bytes);
  const { state, record: kept } = token.tokenState(env, now);
  const line = {
    file: bytes.toString('base64'),
    presented,
    address: from,
    now: ms,
    verdict: token.checkToken(env, presented, now),
    state,
    record: kept,
    lines: kept === null ? null : token.tokenLines(kept, now),
    warning: kept === null ? null : token.expiryWarning(kept, now),
    noted: token.noteUse(env, from, now),
  };
  const read = () => fs.readFileSync(at).toString('base64');
  if (line.noted) line.afterNote = read();
  line.revoke = token.revokeToken(env, now);
  if (line.revoke === 'revoked') line.afterRevoke = read();
  lines.push(line);
}
next();
pack('token', lines);
