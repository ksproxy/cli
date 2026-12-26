// Random log lines and log folders, and what bare and lastRows of src/log-read.js give for them, for
// tests/random_log_read.rs. SEED, BARE and ROWS set the dice and the number of cases of each. The packed file here is
// made with what is written below; a bigger one is compared with KSP_LAST_ROWS=/its/path cargo test -p ksp-wire --test
// random_log_read:
//   KSP_TREE=/path/to/ksproxy KSP_OUT=/tmp/out node random.mjs
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import {
  dice, pack, temp, tree,
} from '../../tests/random/random.mjs';

const load = (name) => import(pathToFileURL(path.join(tree, 'src', name)));
const { bare, lastRows } = await load('log/log-read.js');
const { DATED_FORMAT, makeLogPrinter } = await load('log/log-format.js');
const { SEED = '20261225', BARE = '6000', ROWS = '1200' } = process.env;
const { below, one, chance } = dice(Number(SEED));
const lines = [];

// Names of servers, those of an older version and hostile ones.
const LONG = () => one(['a', 'x.', 'é', '中', '\u{1f600}']).repeat(1 + below(3)) + 'a'.repeat(292 + below(12)) + one(['', 'b', '\u{1f600}', '\u{1f600}'.repeat(4), 'é', '…', ' ']);
const NAME = () => (chance(0.08) ? LONG() : one([
  'web1', 'db1.example.com', 'deploy@bastion1.example.com', 'deploy@bastion1.example.com:2222', '192.0.2.7', '[2001:db8::1]:22', 'https://example.com/a?b=c&d',
  'a.*+?^${}()|[]\\b', '$&', '$1', "$'", '$$', 'bücher.example', '服务器', '\u{1f600}', 'e\u0301', '\ufffd', 'server', 'server1', 'theserver', 'the', 'can', 'canary', 'the server', 'the login server',
  'the server-2', 'the servers', 'the server_a', 'of the server', 'of', 'x;y', 'x…y', '…', '', 'a,b', '"web1"', '\0', '\u001b[31m', 'web1\u00a0', 'the serveré', 'and', 'web1 and db1',
]));
const GAP = () => (chance(0.9) ? ' ' : one(['', '  ', '\n', '\r', '\t', '\u2028', '\u2029', '\u00a0', '\ufeff', '\u0085', '\u200b', '\u3000', '\v', '…', ';']));
const WORDS = [
  'the shared connections to ', 'the shared connection to ', 'the first server ', 'anyone on the way to ', 'the host name ',
];
const AFTER = [
  ' can read them; use https', ' can', ' cannot', ' can_', ' can…', ' can…', '…', ';', '; check it', ' is gone', ' does not answer', ' and ', ' and web1', ' would use the same socket',
  ' cané', '  can', '\ncan', ' failed: no answer', '', ' and…', ' and web1 can read them',
];
// The lines as an older version wrote them.
const WHOLE = [
  (a) => `the shared connection to ${a} is gone: the target stays down until ksproxy start is run again`,
  (a) => `the route failed: the shared connection to ${a} does not answer: run ksproxy start again if it stays down`,
  (a) => `the first server ${a} failed: no answer`,
  (a, b) => `the shared connections to ${a} and ${b} would use the same socket; write one of them in another form`,
  (a) => `url: plain http: anyone on the way to ${a} can read them; use https`,
  (a, b) => `the browser login: anyone on the way to ${a} and ${b} can read them`,
  (a) => `the certificate was checked against the CA in "caFile" and the host name ${a}; check it`,
  () => 'not on allowlist',
  () => 'Jira, 10 of 63 tools',
];
function piece() {
  const words = one(WORDS);
  switch (below(12)) {
    case 0: return NAME();
    case 1: return GAP();
    case 2: return one(AFTER);
    case 3: return words.slice(0, below(words.length));
    case 4: return words.slice(below(words.length));
    case 5: return words.trimEnd() + GAP() + NAME();
    default: return words + NAME() + (chance(0.3) ? GAP() + NAME() : '') + one(AFTER);
  }
}
function text() {
  let out = chance(0.35) ? one(WHOLE)(NAME(), NAME()) : Array.from({ length: 1 + below(5) }, piece).join(chance(0.5) ? '' : ' ');
  // Cut as clip cuts, and never in the middle of a pair, which Rust text cannot hold.
  if (chance(0.25)) out = `${out.slice(0, below(out.length + 1))}${chance(0.9) ? '…' : ''}`;
  return out.toWellFormed();
}
const ODD = () => one([null, 7, true, [], ['the first server web1'], {}, { toString: 1 }]);
let changed = 0;
for (let n = 0; n < Number(BARE); n += 1) {
  const entry = {};
  const keys = ['event', 'message', 'reason', 'short', 'command'];
  if (chance(0.3)) keys.reverse();
  for (const key of keys) {
    if (key === 'event') {
      if (chance(0.9)) entry.event = one(['call', 'target_warn', 'target_down', 'target_skipped', 'target_opening', ['target_opening'], null]);
    } else if (chance(key === 'message' ? 0.8 : 0.3)) entry[key] = chance(0.03) ? ODD() : text();
  }
  const out = bare(entry);
  if (['message', 'reason', 'short'].some((key) => typeof out[key] === 'string' && out[key] !== entry[key])) changed += 1;
  // The limit of 300 units can cut a pair of the name. Rust text holds U+FFFD for the half.
  for (const key of ['message', 'reason', 'short']) if (typeof out[key] === 'string') out[key] = out[key].toWellFormed();
  lines.push({ bare: entry, gives: out });
}
console.log(`bare: ${changed} of ${BARE} lines name a server`);

// Log folders.
const PORTS = ['portforward_open', 'portforward_close'];
const root = temp('kw-last-');
const printer = makeLogPrinter({ format: DATED_FORMAT, verbose: true });
const TIMES = [
  '2026-12-24T23:59:59.999Z', '2026-12-25T00:00:00.000Z', '2026-12-25T00:00:00.001Z', '2026-12-25T09:59:59.999Z', '2026-12-25T10:00:00.000Z', '2026-12-31T23:59:59.999Z', '2027-01-01T00:00:00.000Z',
  '2028-02-29T10:00:00.000Z', '2026-12-25T00:00:00', '2026-12-25', 'no', '',
];
const NAMES = [
  'audit-20261224-235959.log', 'audit-20261225-000000.log', 'audit-20261225-000000-2.log', 'audit-20261225-000000-10.log', 'audit-20251231-120000.log', 'audit-20270101-000000.log', 'audit-20261225-000000-9.log',
  'audit-old.log', 'audit.log.1', 'audit-20261225-000000.log.gz', 'audit-2026122-000000.log',
];
let n = 0;
function entry(ids) {
  n += 1;
  const e = { n, ts: one(TIMES) };
  if (chance(0.92)) e.event = one(['call', 'call', 'call', 'call_start', 'call_start', 'call_start', 'list', 'session_start', 'target_down', 'target_opening', 'mystery', one(PORTS), null, 7]);
  if (chance(0.85)) e.callId = chance(0.05) ? one([null, 7, ['1'], {}]) : String(below(ids)).padStart(16, one(['0', 'a']));
  if (chance(0.8)) e.kind = one(['ssh', 'postgres', 'nope']);
  if (chance(0.8)) e.target = one(['web1', 'db1']);
  if (chance(0.5)) e.command = one(['uptime', 'café 中 \u{1f600}', 'x\u001b[31m']);
  if (chance(0.2)) e.decision = 'refused';
  if (chance(0.2)) e.message = 'the first server web1 failed';
  if (chance(0.005)) e.command = 'long '.repeat(below(chance(0.05) ? 200000 : 2000));
  return e;
}
function log(size) {
  const ids = 1 + below(size + 2);
  const list = Array.from({ length: size }, () => (chance(0.06)
    ? one(['', ' ', 'not json', '[1]', 'null', '{"event":"call"', '\u00a0', '{"n":0,"command":"r"}\r', '\ufeff{"n":0}', '\0'.repeat(20)])
    : JSON.stringify(entry(ids))));
  const bytes = Buffer.from(list.join('\n') + (chance(0.8) ? '\n' : ''));
  // Cut anywhere, also in a sign: a full disk, or a program that was killed.
  if (!chance(0.2)) return bytes;
  const at = below(bytes.length + 1);
  return chance(0.5) ? bytes.subarray(0, at) : bytes.subarray(at);
}
for (let c = 0; c < Number(ROWS); c += 1) {
  // Two time zones, set for this process: Node reads TZ again.
  process.env.TZ = one(['UTC', 'Etc/GMT-14']);
  const big = chance(0.008);
  const dir = path.join(root, String(c), 'logs');
  const files = ['audit.log', ...NAMES].filter((name) => chance(name === 'audit.log' ? 0.85 : 0.25)).map((name) => [name, log(big ? 200 + below(900) : below(9))]);
  fs.mkdirSync(dir, { recursive: true });
  for (const [name, bytes] of files) fs.writeFileSync(path.join(dir, name), bytes);
  // A folder in place of a log.
  const folder = chance(0.03) ? 'audit-20261225-000001.log' : undefined;
  if (folder !== undefined) fs.mkdirSync(path.join(dir, folder));
  const before = Date.parse(big ? '2030-01-01T00:00:00.000Z' : one(['2026-12-25T00:00:00.000Z', '2026-12-25T10:00:00.000Z', '2030-01-01T00:00:00.000Z', '2030-01-01T00:00:00.000Z']));
  const count = big ? one([500, 500, 500, 499]) : one([0, 1, 2, 3, 5, 10, 500, 500]);
  let asked = 0;
  // As earlierRows of src/start-screen/history.js asks.
  const rows = lastRows({ KSPROXY_STATE_DIR: path.join(root, String(c)) }, count, (e) => {
    asked += 1;
    return Date.parse(e.ts) < before && !PORTS.includes(e.event) && printer.line(e) !== null;
  });
  fs.rmSync(path.join(root, String(c)), { recursive: true });
  lines.push({
    files: files.map(([name, bytes]) => [name, bytes.toString('base64')]),
    ...(folder === undefined ? {} : { folder }),
    tz: process.env.TZ,
    before,
    count,
    asked,
    rows: rows.map((e) => e.n ?? null),
    lines: rows.slice(0, 20).map((e) => printer.line(e)),
  });
}
fs.rmSync(root, { recursive: true });
pack('random', lines);
