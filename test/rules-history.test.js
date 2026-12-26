// The rules history of a project (src/rules/rules-history.js): what start writes, what a reader finds, what is ignored, and
// the compaction. Only allow and block go in, never a field of the connection.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { rulesId } from '../src/rules/rules-id.js';
import {
  COMPACT_BYTES, READ_BYTES, RULES_FILE, compacted, historyRecords, latestRules, namedVersions, recordRules, ruleLookup, ruleTextAt,
  rulesAt, rulesHistoryPath,
} from '../src/rules/rules-history.js';
import { tempDir } from './temp.js';

const VERSION = '0.19.1';
const NOW = new Date('2026-12-17T10:00:00.000Z');
const LATER = new Date('2026-12-17T11:00:00.000Z');

// A state folder with its logs folder, as start makes it.
function stateFolder() {
  const dir = tempDir('ks-rh-');
  fs.mkdirSync(path.join(dir, 'logs'), { mode: 0o700 });
  return dir;
}

const lines = (dir) => fs.readFileSync(rulesHistoryPath(dir), 'utf8').trim().split('\n').map((line) => JSON.parse(line));

// A validated inventory, as loadInventory gives it: every kind has a list, and the targets have connection fields.
const inventory = (extra = {}) => ({
  ssh: [
    {
      name: 'web1', host: 'web1.example.com', port: 2222, user: 'deploy', jumps: ['bastion.example.com'], allow: ['uptime', 'ls *'], block: [],
    },
    { name: 'web2', host: 'web2.example.com', allow: 'any' },
  ],
  local: [{ name: 'infra', cwd: '/srv/infra', allow: ['make plan'], block: ['make apply'] }],
  mcp: [{ name: 'jm', url: 'https://mcp.example.com/mcp', allow: ['get_issue', { tool: 'add_comment', arguments: { issue_key: 'regex(SHOP-[0-9]+)' } }] }],
  ...extra,
});

test('the path: logs/rules.jsonl of the state folder given, or of the project of an environment', () => {
  assert.equal(RULES_FILE, 'rules.jsonl');
  assert.equal(rulesHistoryPath('/s/p/a'), '/s/p/a/logs/rules.jsonl');
  assert.equal(rulesHistoryPath({ KSPROXY_STATE_DIR: '/s', KSPROXY_PROJECT: 'a' }), '/s/p/a/logs/rules.jsonl');
  assert.equal(rulesHistoryPath({ KSPROXY_STATE_DIR: '/s' }), '/s/logs/rules.jsonl');
});

test('recordRules: one record for every target of the inventory, in one file of mode 0600, with allow and block only', () => {
  const dir = stateFolder();
  assert.equal(recordRules(dir, inventory(), { version: VERSION, now: NOW }), 4);
  assert.equal(fs.statSync(rulesHistoryPath(dir)).mode & 0o777, 0o600);
  const written = lines(dir);
  assert.deepEqual(written.map((one) => Object.keys(one)), written.map(() => ['ts', 'kind', 'name', 'v', 'allow', 'block', 'version']));
  assert.deepEqual(written[0], {
    ts: NOW.toISOString(), kind: 'ssh', name: 'web1', v: rulesId('ssh', ['uptime', 'ls *'], []), allow: ['uptime', 'ls *'], block: [], version: VERSION,
  });
  assert.deepEqual(written.map((one) => [one.kind, one.name, one.allow, one.block]), [
    ['ssh', 'web1', ['uptime', 'ls *'], []],
    ['ssh', 'web2', 'any', []],
    ['local', 'infra', ['make plan'], ['make apply']],
    ['mcp', 'jm', ['get_issue', { tool: 'add_comment', arguments: { issue_key: 'regex(SHOP-[0-9]+)' } }], []],
  ]);
  // No field of a connection is ever written: host, port, user, jumps, cwd, url.
  const text = fs.readFileSync(rulesHistoryPath(dir), 'utf8');
  for (const word of ['example.com', '2222', 'deploy', 'bastion', '/srv/infra']) assert.ok(!text.includes(word), word);
});

test('recordRules: a start with the same rules writes nothing; a change, a new target or rules that come back write one record each', () => {
  const dir = stateFolder();
  recordRules(dir, inventory(), { version: VERSION, now: NOW });
  assert.equal(recordRules(dir, inventory(), { version: '0.20.0', now: LATER }), 0);
  const changed = inventory();
  changed.ssh[0] = { ...changed.ssh[0], allow: ['uptime'] };
  changed.ssh.push({ name: 'web3', allow: ['df -h'] });
  assert.equal(recordRules(dir, changed, { version: '0.20.0', now: LATER }), 2);
  // The rules of web1 come back: their old id, in a new record, since the newest record of web1 is another.
  assert.equal(recordRules(dir, inventory(), { version: '0.20.0', now: LATER }), 1);
  const written = lines(dir);
  assert.deepEqual(written.slice(4).map((one) => [one.name, one.allow, one.version]), [
    ['web1', ['uptime'], '0.20.0'], ['web3', ['df -h'], '0.20.0'], ['web1', ['uptime', 'ls *'], '0.20.0'],
  ]);
  assert.equal(written[6].v, written[0].v);
  // A removed target keeps its records.
  assert.equal(recordRules(dir, { ssh: [] }, { version: VERSION, now: LATER }), 0);
  assert.equal(lines(dir).length, 7);
  // The same name under another kind is another target.
  assert.equal(recordRules(dir, { local: [{ name: 'web1', allow: ['uptime', 'ls *'] }] }, { version: VERSION, now: LATER }), 1);
});

test('recordRules: a target whose rules hold a hidden piece of its address gets no record; the others do', () => {
  const dir = stateFolder();
  const marker = 'ghp_MARKERbase1234567';
  const written = recordRules(dir, {
    http: [
      { name: 'g4', baseUrl: `https://api.example.com/${marker}`, allow: ['GET /echo', `GET /hooks/${marker}y`] },
      { name: 'g5', baseUrl: `https://api.example.com/${marker}`, allow: ['GET /echo'] },
      { name: 'g6', baseUrl: 'https://api.example.com/v1?key=abcdefgh12', allow: ['GET /v1'], block: ['GET /x abcdefgh12'] },
      { name: 'g7', baseUrl: 'https://api.example.com/v1', allow: ['GET /v1'] },
    ],
    mcp: [{ name: 'm1', url: `https://mcp.example.com/${marker}/mcp`, allow: [{ tool: 'get', arguments: { [marker]: '*' } }] }],
  }, { version: VERSION, now: NOW });
  assert.equal(written, 2);
  assert.deepEqual(lines(dir).map((one) => one.name), ['g5', 'g7']);
  assert.ok(!fs.readFileSync(rulesHistoryPath(dir), 'utf8').includes(marker));
  // It is tried at every start, and still writes nothing.
  assert.equal(recordRules(dir, { http: [{ name: 'g4', baseUrl: `https://api.example.com/${marker}`, allow: [`GET /${marker}`] }] }, { version: VERSION, now: NOW }), 0);
});

test('recordRules: a file that cannot be read or written throws, for the one WARN of start', () => {
  const dir = stateFolder();
  fs.mkdirSync(rulesHistoryPath(dir));
  assert.throws(() => recordRules(dir, inventory(), { version: VERSION, now: NOW }), /EISDIR/);
  const missing = path.join(tempDir('ks-rh-'), 'nothing');
  assert.throws(() => recordRules(missing, inventory(), { version: VERSION, now: NOW }), /ENOENT/);
});

test('a reader ignores a line that is garbled, lacks a field, has a field of the wrong type or a hash that does not match', () => {
  const dir = stateFolder();
  recordRules(dir, inventory(), { version: VERSION, now: NOW });
  const good = lines(dir)[0];
  const bad = [
    'not json', '[1]', 'null',
    { ...good, ts: 1 }, { ...good, kind: 'nosuchkind' }, { ...good, kind: 5 }, { ...good, name: null }, { ...good, v: 'ABC' }, { ...good, v: 7 },
    { ...good, version: 1 }, { ...good, allow: 'all' }, { ...good, block: 'x' },
    // The lists of another version under the id of this one.
    { ...good, allow: ['rm -rf /'] },
  ];
  fs.appendFileSync(rulesHistoryPath(dir), `\n  \n${bad.map((one) => (typeof one === 'string' ? one : JSON.stringify(one))).join('\n')}\n{"ts":`);
  const records = historyRecords(rulesHistoryPath(dir));
  assert.equal(records.length, 4);
  assert.deepEqual(records[0], good);
  assert.deepEqual(rulesAt(dir, 'ssh', 'web1', good.v).allow, ['uptime', 'ls *']);
});

test('latestRules, rulesAt and ruleTextAt: the rules of a target by its newest record or by an id, and the text of one rule', () => {
  const dir = stateFolder();
  recordRules(dir, inventory(), { version: VERSION, now: NOW });
  const changed = inventory();
  changed.ssh[0] = { ...changed.ssh[0], allow: ['uptime'], block: ['reboot'] };
  recordRules(dir, changed, { version: '0.20.0', now: LATER });
  const first = rulesId('ssh', ['uptime', 'ls *'], []);
  const second = rulesId('ssh', ['uptime'], ['reboot']);
  assert.deepEqual(latestRules(dir, 'ssh', 'web1'), {
    allow: ['uptime'], block: ['reboot'], ts: LATER.toISOString(), version: '0.20.0', v: second,
  });
  assert.equal(latestRules(dir, 'ssh', 'nope'), null);
  assert.deepEqual(rulesAt(dir, 'ssh', 'web1', first), {
    allow: ['uptime', 'ls *'], block: [], ts: NOW.toISOString(), version: VERSION,
  });
  // The id names lists: a renamed target finds the rules of its old name; another kind does not.
  assert.deepEqual(rulesAt(dir, 'ssh', 'renamed', first).allow, ['uptime', 'ls *']);
  assert.equal(rulesAt(dir, 'local', 'web1', first), null);
  assert.equal(rulesAt(dir, 'ssh', 'web1', '0000000000000000'), null);
  // The environment of a project reads the same file as its state folder.
  assert.deepEqual(latestRules({ KSPROXY_STATE_DIR: dir }, 'ssh', 'web1').allow, ['uptime']);

  assert.equal(ruleTextAt(dir, 'ssh', 'web1', first, 'allow[1]'), 'ls *');
  assert.equal(ruleTextAt(dir, 'ssh', 'web1', first, 'check allow[0]'), 'uptime');
  assert.equal(ruleTextAt(dir, 'ssh', 'web1', second, 'block[0]'), 'reboot');
  assert.equal(ruleTextAt(dir, 'mcp', 'jm', rulesId('mcp', inventory().mcp[0].allow, []), 'allow[1]'), 'add_comment {"issue_key":"regex(SHOP-[0-9]+)"}');
  // No rule: a form without an index, an index past the list, allow any, an id that is not a text or not there.
  assert.equal(ruleTextAt(dir, 'ssh', 'web1', first, 'none'), null);
  assert.equal(ruleTextAt(dir, 'ssh', 'web1', first, 'allow[2]'), null);
  assert.equal(ruleTextAt(dir, 'ssh', 'web2', rulesId('ssh', 'any', []), 'allow[0]'), null);
  assert.equal(ruleTextAt(dir, 'ssh', 'web1', undefined, 'allow[0]'), null);
  assert.equal(ruleTextAt(dir, 'ssh', 'web1', '0000000000000000', 'allow[0]'), null);
  assert.equal(ruleLookup(dir)('ssh', 'web1', first, 'allow[0]'), 'uptime');
});

test('ruleTextAt: a rule that is neither a text nor an MCP rule gives no text', () => {
  const dir = stateFolder();
  const allow = [{ tool: 5 }];
  fs.writeFileSync(rulesHistoryPath(dir), `${JSON.stringify({
    ts: NOW.toISOString(), kind: 'mcp', name: 'x', v: rulesId('mcp', allow, []), allow, block: [], version: VERSION,
  })}\n`);
  assert.equal(ruleTextAt(dir, 'mcp', 'x', rulesId('mcp', allow, []), 'allow[0]'), null);
});

test('historyRecords: read again when the file changed, [] when there is none or it cannot be read, and at most the last READ_BYTES', () => {
  const dir = stateFolder();
  const file = rulesHistoryPath(dir);
  assert.deepEqual(historyRecords(file), []);
  recordRules(dir, inventory(), { version: VERSION, now: NOW });
  const once = historyRecords(file);
  assert.equal(historyRecords(file), once, 'the same records while the file is the same');
  recordRules(dir, { ssh: [{ name: 'web9', allow: ['w'] }] }, { version: VERSION, now: NOW });
  assert.equal(historyRecords(file).length, 5);
  // More files than are kept: the first ones are read again.
  const others = Array.from({ length: 33 }, () => {
    const other = stateFolder();
    recordRules(other, { ssh: [{ name: 'a', allow: ['b'] }] }, { version: VERSION, now: NOW });
    return rulesHistoryPath(other);
  });
  for (const other of others) assert.equal(historyRecords(other).length, 1);
  assert.equal(historyRecords(others[0]).length, 1);
  // A folder in the place of the file cannot be read.
  const folder = path.join(stateFolder(), 'logs', RULES_FILE);
  fs.mkdirSync(folder);
  assert.deepEqual(historyRecords(folder), []);
  // A file larger than READ_BYTES: only its end is read, from the first whole line on.
  const big = rulesHistoryPath(stateFolder());
  const record = (name) => `${JSON.stringify({
    ts: NOW.toISOString(), kind: 'ssh', name, v: rulesId('ssh', ['x'], []), allow: ['x'], block: [], version: VERSION,
  })}\n`;
  fs.writeFileSync(big, `${record('first')}${'x'.repeat(READ_BYTES)}\n${record('last')}`);
  assert.deepEqual(historyRecords(big).map((one) => one.name), ['last']);
  // A file of one line larger than READ_BYTES has no whole line in its end.
  fs.writeFileSync(big, 'y'.repeat(READ_BYTES + 10));
  assert.deepEqual(historyRecords(big), []);
});

test('namedVersions: the ids that the current and the rotated audit logs of a folder name in rulesVersion', () => {
  const dir = stateFolder();
  const logs = path.join(dir, 'logs');
  assert.deepEqual(namedVersions(logs), new Set());
  fs.writeFileSync(path.join(logs, 'audit.log'), `${JSON.stringify({ event: 'call', ruleAt: 'allow[0]', rulesVersion: 'aaaaaaaaaaaaaaaa' })}\n`);
  fs.writeFileSync(path.join(logs, 'audit-20261201-100000.log'), `${JSON.stringify({ rulesVersion: 'bbbbbbbbbbbbbbbb' })}\n{"rulesVersion":"cccc"}\n`);
  // A rotated name that cannot be read is passed over.
  fs.mkdirSync(path.join(logs, 'audit-20261101-100000.log'));
  assert.deepEqual(namedVersions(logs), new Set(['aaaaaaaaaaaaaaaa', 'bbbbbbbbbbbbbbbb']));
});

test('compacted: the newest record of each target, and the first record of a target and id that a log names', () => {
  const r = (name, v, n) => ({ kind: 'ssh', name, v, n });
  const records = [r('a', '1', 0), r('a', '2', 1), r('b', '1', 2), r('a', '1', 3), r('a', '3', 4), r('a', '2', 5), r('a', '4', 6), r('b', '5', 7)];
  assert.deepEqual(compacted(records, new Set(['1', '2'])).map((one) => one.n), [0, 1, 2, 6, 7]);
  assert.deepEqual(compacted(records, new Set()).map((one) => one.n), [6, 7]);
});

test('recordRules compacts a history over the limit at start: what a kept log names stays, the rest goes, then the new records', () => {
  const dir = stateFolder();
  const logs = path.join(dir, 'logs');
  const many = (n) => ({ ssh: [{ name: 'web1', allow: [`step ${n}`] }], local: [{ name: 'infra', allow: [`plan ${n}`] }] });
  for (let n = 0; n < 6; n += 1) recordRules(dir, many(n), { version: VERSION, now: NOW });
  assert.equal(lines(dir).length, 12);
  const named = rulesId('ssh', ['step 1'], []);
  fs.writeFileSync(path.join(logs, 'audit-20261201-100000.log'), `${JSON.stringify({ event: 'call', ruleAt: 'allow[0]', rulesVersion: named })}\n`);
  // Under the limit nothing is compacted.
  recordRules(dir, many(5), { version: VERSION, now: LATER, limit: COMPACT_BYTES });
  assert.equal(lines(dir).length, 12);
  recordRules(dir, many(6), { version: VERSION, now: LATER, limit: 100 });
  assert.deepEqual(lines(dir).map((one) => [one.name, one.allow[0]]), [
    ['web1', 'step 1'], ['web1', 'step 5'], ['infra', 'plan 5'], ['web1', 'step 6'], ['infra', 'plan 6'],
  ]);
  assert.equal(fs.statSync(rulesHistoryPath(dir)).mode & 0o777, 0o600);
  assert.equal(ruleTextAt(dir, 'ssh', 'web1', named, 'allow[0]'), 'step 1');
  // A garbled line goes with the compaction.
  fs.appendFileSync(rulesHistoryPath(dir), 'garbled\n');
  recordRules(dir, many(6), { version: VERSION, now: LATER, limit: 100 });
  assert.ok(!fs.readFileSync(rulesHistoryPath(dir), 'utf8').includes('garbled'));
});

test('a torn last line does not swallow the next record: the new record starts on a line of its own; an empty file needs no newline', () => {
  const dir = stateFolder();
  const file = rulesHistoryPath(dir);
  // A first start, then a crash that left half a line with no newline at its end.
  recordRules(dir, inventory(), { version: VERSION, now: NOW });
  fs.appendFileSync(file, '{"ts":"2026-12-17T10:30:00.000Z","kind":"ssh","na');
  const changed = inventory();
  changed.ssh[0].allow = ['uptime', 'df -h'];
  assert.equal(recordRules(dir, changed, { version: VERSION, now: LATER }), 1);
  const texts = fs.readFileSync(file, 'utf8').split('\n');
  assert.ok(texts.some((line) => line.startsWith('{"ts":"2026-12-17T11:00:00.000Z"')), 'the new record has its own line');
  assert.ok(historyRecords(file).some((record) => record.allow.includes('df -h')));
  // An empty file (nothing was written yet) and a file that ends in a newline get no extra newline.
  const empty = stateFolder();
  fs.writeFileSync(rulesHistoryPath(empty), '', { mode: 0o600 });
  recordRules(empty, inventory(), { version: VERSION, now: NOW });
  assert.ok(!fs.readFileSync(rulesHistoryPath(empty), 'utf8').startsWith('\n'));
  recordRules(empty, changed, { version: VERSION, now: LATER });
  assert.ok(!fs.readFileSync(rulesHistoryPath(empty), 'utf8').includes('\n\n'));
});
