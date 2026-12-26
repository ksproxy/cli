// Random files listen.json of broken and wrong types, and what src/listen-status.js shows of them. The pid 1 lives.
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import {
  dice, pack, temp, tree,
} from './random.mjs';

const { listenerLines, readListener } = await import(pathToFileURL(path.join(tree, 'src/server/listen-status.js')));
const { below, one, chance } = dice(20260108);
const env = { KSPROXY_STATE_DIR: temp('kw-') };
const file = path.join(env.KSPROXY_STATE_DIR, 'listen', 'listen.json');
fs.mkdirSync(path.dirname(file));
const ANY = () => one([null, true, false, 0, 1, -1, 1.5, 1e21, -0.5, '', 'x', [], ['a'], [1], {}, { a: 1 }]);
const TEXTS = ['192.0.2.31', 'claude-code 2.1', 'unknown', '', 'a\u001bb', 'é中', '\u202e', 'p\nq', 'default', 'shop'];
const TIMES = ['2026-11-24T09:05:07.000Z', '2026-02-30T09:05:07.000Z', '2026-11-24', '2026-11-24T09:05:07', '0033-01-02T03:04:05.000Z', '-000033-01-02T03:04:05.000Z', '+012026-01-02T03:04:05.000Z', 'yesterday', '', '2026-13-01T00:00:00Z', null, null];
const texts = () => Array.from({ length: below(4) }, () => one(TEXTS));
function client() {
  const c = {
    from: one(TEXTS), client: one(TEXTS), firstSeen: one(TIMES.slice(0, 7)), lastCall: chance(0.95) ? one([...TIMES.slice(0, 7), null]) : one(TIMES), calls: one([0, 1, 3, 1e21, 12]), projects: texts(), open: below(3), wrong: below(4),
  };
  if (chance(0.06)) c[one(Object.keys(c))] = ANY();
  if (chance(0.02)) delete c[one(Object.keys(c))];
  return c;
}
const lines = [];
for (let n = 0; n < 5000; n += 1) {
  const r = {
    version: 1, pid: 1, addresses: [one(TEXTS), ...texts()], tls: chance(0.5), clients: Array.from({ length: below(4) }, client),
  };
  if (chance(0.15)) r[one(Object.keys(r).filter((key) => key !== 'pid'))] = ANY();
  if (chance(0.03)) delete r[one(Object.keys(r))];
  if (chance(0.1)) r.processStartedAt = one([0, 'x', null, 1.5]);
  if (chance(0.1)) r.pid = one([null, 0, -1, 1.5, '1', [1], 1e21]);
  let text = JSON.stringify(r);
  if (chance(0.03)) text = one(['', 'null', '[]', '7', text.slice(1), `${text}x`, `\ufeff${text}`, text.replace('"version":1', '"version":1.0')]);
  fs.writeFileSync(file, text);
  lines.push({ file: text, lines: listenerLines(env, new Date(0)), read: readListener(env, () => true) !== null });
}
pack('listen-status', lines);
