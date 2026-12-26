// Random patterns, printers with entries of broken and wrong types, and names in a column, with what src/log-format.js
// gives; and the places of every sign of Unicode, as runs [from, to).
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { dice, pack, tree } from './random.mjs';

const {
  DEFAULT_FORMAT, FIELDS, fitName, makeLogPrinter, parseLogFormat, placesOf,
} = await import(pathToFileURL(path.join(tree, 'src/log/log-format.js')));
const { KINDS } = await import(pathToFileURL(path.join(tree, 'src/kinds/index.js')));
const { below, one, chance } = dice(20260102);

const SIGNS = ['a', 'Z', '0', ' ', ' ', '  ', '-', '/', '…', 'é', 'e\u0301', '中', '　', '\u{1F600}', '\u2764\ufe0f', '\u{1f3f4}\u{e0067}\u{e007f}', '\u{10400}',
  '\u0000', '\n', '\t', '\u001b[31m', '\u202e', '\u200b', '\u200d', '\ufeff', '\u0085', '\u007f', '"', '\\', '{', '}', '{name}', '\u{1d11e}', '\u0600'];
const words = (most, signs = SIGNS) => Array.from({ length: below(most + 1) }, () => one(signs)).join('');
const lines = [];

for (let n = 0; n < 4000; n += 1) {
  const piece = () => one([() => `{${one(FIELDS)}}`, () => `{${one(FIELDS)}}`, () => '{{', () => '}}', () => '{', () => '}', () => words(3),
    () => words(4, ['a', ' ', '|', 'é', '中', '\u{1F600}']), () => `{${words(2)}}`, () => 'json'])();
  const pattern = Array.from({ length: below(7) }, piece).join('');
  const { error } = parseLogFormat(pattern);
  lines.push({ pattern, error: error ?? null });
}

const NAMES = ['web1', 'lab', 'a', 'x'.repeat(31), 'x'.repeat(32), 'web-prod-eu', 'Web1', 'a b', '', '中\u{1F600}', 'agent', 'session', 'we\u001bb'];
const PROJECTS = [null, 'shop', 'p'.repeat(24), 'ops', 'default'];
for (let n = 0; n < 3000; n += 1) {
  const project = one(PROJECTS) ?? 'default';
  const target = one(NAMES);
  const fit = chance(0.8) ? `${project}/${target}` : one([target, project]);
  const width = below(45);
  lines.push({
    fit, project, target, width, got: fitName({ name: fit, project, target }, width),
  });
}

const ANY = () => one([null, true, false, 0, 1, -1, 1.5, 127, 1e21, '', 'x', [], [1, null, 'a'], {}, { a: 1 }, words(5), { toString: 1 }, [[{ toString: null }]], { valueOf: 1 }]);
const EVENTS = ['call', 'call', 'call', 'call_start', 'list', 'target_up', 'target_down', 'target_opening', 'target_reconnect', 'target_skipped', 'target_warn',
  'target_review', 'target_recovered', 'session_start', 'session_closing', 'session_end', 'doctor_ok', 'doctor_fail', 'said', 'mystery', 'toString', 'portforward_open', 'portforward_close'];
// Labels and tools of own kinds, and what only looks like one.
const OWN_LABELS = ['shop', 'wh', 'a-1', 'fwd', 'shops', 'Shop', '1a', 'warehouse'];
const OWN_TOOLS = ['shop_exec', 'warehouse_exec', 'httpie_exec', 'kinds_exec', 'mssql_exec', 'S_exec', 'shop_run', '_exec'];
const GOOD = {
  ts: () => one(['2026-12-14T19:00:59.000Z', '2026-01-02T03:04:05.678Z', '2026-12-14', 'no time', '0033-01-02T03:04:05.000Z', 0, 1790000000000]),
  event: () => one(EVENTS),
  kind: () => one([...KINDS.map((k) => k.label), ...KINDS.map((k) => k.key), 'nope', ...OWN_LABELS, ...OWN_LABELS]),
  tool: () => one([...KINDS.map((k) => k.tool.name), 'nope', ...OWN_TOOLS, ...OWN_TOOLS]),
  target: () => (chance(0.7) ? one(NAMES) : words(12)),
  command: () => one(['uptime', 'df -h', words(12), words(60)]),
  args: () => one([['get', 'pods'], [], [words(4), words(4)], ['a', null, 1]]),
  decision: () => one(['allowed', 'allowed', 'refused']),
  exitCode: () => one([0, 0, 1, 127, null, '1', words(2)]),
  durationMs: () => one([0, 49, 120, 1500, 59949, 59950, 61000, 3600000, 1e9]),
  rule: () => one(['uptime', words(6)]),
  short: () => one(['not on allowlist', words(8), null]),
  reason: () => one(['no rule allows it', words(30), null]),
  message: () => one(['opening', words(20), 'm'.repeat(2100)]),
  from: () => one(['192.0.2.7', words(4)]),
  callId: () => one(['3f9a1c0b7d2e4a65', '3f9a1c0b', 'ZZ9a1c0b7d2e4a65']),
  timedOut: () => one([true, false]),
  spawnError: () => one([null, 'ENOENT']),
  httpStatus: () => one([200, 404, 500, 99, '200']),
  stdoutBytes: () => one([0, 5, 1e7]),
  stderrBytes: () => one([0, 5]),
  review: () => one([{ reason: words(6) }, {}, null]),
  count: () => one(['3 rules', 3]),
  description: () => one(['a web server', words(6)]),
  project: () => one(['shop', 'other']),
  port: () => one(['pg', words(3)]),
  pid: () => one([42, '42']),
};

function entry() {
  const out = {};
  for (const [key, make] of Object.entries(GOOD)) {
    const usual = ['ts', 'event', 'kind', 'target', 'command', 'decision', 'exitCode', 'durationMs'].includes(key);
    if (!chance(usual ? 0.88 : 0.25)) continue;
    out[key] = chance(0.06) ? ANY() : make();
  }
  if (chance(0.05)) out[one(['7', 'extra', 'é'])] = ANY();
  return out;
}

for (let n = 0; n < 1900; n += 1) {
  let format = DEFAULT_FORMAT;
  const kind = below(10);
  if (kind === 0) format = { json: true };
  else if (kind > 5) {
    const parts = Array.from({ length: 1 + below(8) }, () => (chance(0.6) ? `{${one(FIELDS)}}` : words(2, [' ', '|', '  ', 'x', '{{', '}}', '中', '\u{1F600}'])));
    format = parseLogFormat(`${parts.join('')}{${one(FIELDS)}}`).format;
  }
  const options = { project: one(PROJECTS), several: chance(0.5), verbose: chance(0.4) };
  const lifted = chance(0.2) ? one([Infinity, 45, 12, 10]) : undefined;
  const printer = makeLogPrinter({ ...options, format, ...(lifted === undefined ? {} : { maxName: lifted }) });
  const calls = [];
  for (let i = 0; i < 6; i += 1) {
    if (chance(0.2)) {
      const names = Array.from({ length: below(4) }, () => (chance(0.25) ? { name: words(6) } : { project: one(PROJECTS), target: one(NAMES) }));
      printer.setNames(names);
      calls.push(['names', names]);
    }
    const width = one([undefined, undefined, 0, 1, 2, 3, 20, 30, 31, 46, 50, 60, 80, 120, 240, below(100)]);
    const how = { width, showId: chance(0.3) };
    if (chance(0.15)) {
      const said = {
        ts: '2026-12-14T19:00:59.000Z', kind: one(['mcp', 'ssh', words(2)]), target: one(NAMES), text: words(40),
      };
      calls.push(['said', said, how, printer.said(said, how)]);
    } else {
      how.color = chance(0.5);
      if (chance(0.1)) how.name = one([words(5), null, 'inventory', 'x'.repeat(50)]);
      const given = entry();
      try {
        calls.push(['line', given, how, printer.line(given, how)]);
      } catch {
        calls.push(['threw', given, how]);
      }
    }
  }
  lines.push({
    options: { ...options, format, ...(lifted === undefined ? {} : { maxName: lifted === Infinity ? '$Infinity' : lifted }) },
    isDefault: format === DEFAULT_FORMAT,
    calls,
  });
}
pack('log-format', lines);

const runs = [];
for (let code = 0; code < 0x110000; code += 1) {
  const places = placesOf(String.fromCodePoint(code));
  const last = runs.at(-1);
  if (last?.places === places) last.to = code + 1;
  else runs.push({ from: code, to: code + 1, places });
}
pack('log-places', runs);
