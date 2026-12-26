// Random log folders and session files of broken and wrong types, and what src/log-read.js gives for them.
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import {
  dice, pack, temp, tree,
} from './random.mjs';

const load = (name) => import(pathToFileURL(path.join(tree, 'src', name)));
const { bare, isCall, lastCallSummary, lineSubjects, logRows } = await load('log/log-read.js');
const { DEFAULT_FORMAT, makeLogPrinter } = await load('log/log-format.js');
const { KINDS } = await load('kinds/index.js');
const { below, one, chance } = dice(20260103);
const lines = [];

const ANY = () => one([null, true, 0, 7, '', 'x', [], ['a'], {}, { a: 1 }, 'call', ['call'], { toString: 1 }, ['a', { toString: null }], { valueOf: 1 }]);
const IDS = ['a', 'b', 'c', 'd', '3f9a1c0b7d2e4a65'];
function entry() {
  const e = {};
  const set = (key, share, make) => { if (chance(share)) e[key] = chance(0.05) ? ANY() : make(); };
  set('ts', 0.9, () => one(['2026-11-20T12:00:01.000Z', '2026-11-20T23:59:59.999Z', 'no']));
  set('event', 0.9, () => one(['call', 'call', 'call', 'call_start', 'call_start', 'list', 'session_start', 'session_end', 'target_up', 'target_opening', 'mystery', 'toString']));
  set('kind', 0.8, () => one(['ssh', 'loc', 'kubernetes', 'nope']));
  set('target', 0.8, () => one(['web1', 'lab']));
  set('command', 0.8, () => one(['uptime', 'café 中', 'x\u001b[31m']));
  set('message', 0.2, () => 'opening');
  set('decision', 0.8, () => one(['allowed', 'refused']));
  set('callId', 0.6, () => one(IDS));
  set('from', 0.4, () => one(['192.0.2.7', '192.0.2.8']));
  return e;
}
function log() {
  return Array.from({ length: below(7) }, () => (chance(0.1)
    ? one(['', ' ', 'not json', '[1]', 'null', '7', '"x"', '{"event":"call"', ' {"command":"spaces"} ', '\u00a0', '{"command":"r"}\r', '{"event":"list","event":"call"}'])
    : JSON.stringify(entry()))).join('\n') + (chance(0.8) ? '\n' : '');
}

const orThrew = (work) => { try { return work(); } catch (err) { return { threw: err.message }; } };

const root = temp('kw-');
for (let n = 0; n < 2500; n += 1) {
  const env = { KSPROXY_STATE_DIR: path.join(root, String(n)) };
  const logs = path.join(root, String(n), 'logs');
  fs.mkdirSync(logs, { recursive: true });
  const names = ['audit.log', 'audit-20261120-100000.log', 'audit-20261120-110000.log', 'audit-20261120-110000-2.log', 'audit-old.log'];
  const files = names.filter(() => chance(0.6)).map((name) => [name, log()]);
  for (const [name, text] of files) fs.writeFileSync(path.join(logs, name), text);
  const options = { denied: chance(0.3), json: chance(0.3), ...(chance(0.3) ? { from: '192.0.2.7' } : {}) };
  const printer = makeLogPrinter({ format: DEFAULT_FORMAT, verbose: true });
  const ended = new Set();
  const rows = files.map(([name]) => logRows(path.join(logs, name), options, printer, ended));
  lines.push({
    files,
    options,
    rows: rows.map((list) => list.map(({ raw }) => raw)),
    calls: rows.map((list) => list.map((row) => isCall(row.entry))),
    bare: rows.map((list) => list.map((row) => bare(row.entry))),
    ended: [...ended].sort(),
    summary: orThrew(() => lastCallSummary(env)),
  });
}

const NAMES = ['web1', 'lab', 'a', 'Web1', '', 'x'.repeat(31), 'x'.repeat(32)];
const ODD = () => one([null, 7, true, 'x', [], ['ssh'], {}, { toString: 1 }, [{ toString: null }], { valueOf: 1 }, [null], ['web1']]);
for (let n = 0; n < 3000; n += 1) {
  const good = below(3) > 0;
  const own = chance(0.5);
  const item = () => {
    if (!good && chance(0.1)) return ODD();
    const out = { kind: one(['ssh', 'local', 'mcp', 'mssql', ...(own ? ['shop', 'shop', 'wares'] : [])]), name: one(good ? ['web1', 'lab', 'a'] : NAMES) };
    if (!good && chance(0.12)) out[one(['kind', 'name'])] = one([ODD(), one(KINDS).label, 'constructor']);
    if (!good && chance(0.05)) delete out[one(['kind', 'name'])];
    if (chance(0.3)) out.n = below(9);
    return out;
  };
  const list = () => (!good && chance(0.05) ? ODD() : Array.from({ length: below(6) }, item));
  const session = {};
  if (chance(0.95)) session.targets = list();
  if (chance(0.85)) session.selected = list();
  if (own && chance(0.9)) {
    const kind = () => (chance(0.1) ? ODD() : {
      name: one(['shop', 'shop', 'wares', 'wares', 'ssh', 'Shop', 'kinds', ODD()]),
      ...(chance(0.6) ? { label: one(['shop', 'wh', 'ssh', 'fwd', 'shops', 'a-1', ODD()]) } : {}),
      ...(chance(0.3) ? { description: one(['The shop', '', ODD()]) } : {}),
    });
    session.kinds = chance(0.05) ? ODD() : Array.from({ length: 1 + below(4) }, kind);
  }
  let subjects = null;
  try {
    subjects = lineSubjects(session).map((s) => (s.skipped === undefined ? { target: s.target } : { skipped: { kind: s.skipped.kind, name: s.skipped.name } }));
  } catch {
    // null: status leaves such a session out
  }
  lines.push({ session, subjects });
}
pack('log-read', lines);
