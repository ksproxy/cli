import test from 'node:test';
import assert from 'node:assert/strict';
import {
  FLUSH_MS, MAX_ROWS, addOlder, apply, goLive, newStore, nextRelease, release, rowKey, toggle,
} from '../src/web/page/store.js';
import {
  HOUR_MS, MINUTE_MS, bars, hourSeries, minuteSeries, peak, scaleOf,
} from '../src/web/page/charts.js';
import {
  TOKEN, agentText, claudeText, jsonText, projectUrl, remoteText, serverWords, shellWord,
} from '../src/web/page/agent-text.js';
import { allWords, WORDS } from '../src/web/page/words.js';
import { claudeCommand, mcpConfig } from '../src/agent-md.js';
import { nameOf, projectUrl as startProjectUrl } from '../src/start-many.js';
import { manyProjects, noProject } from './page-world.js';

const log = (n, ms = n * 1000, project = 'shop') => ({
  t: 'log', project, at: `1:1:${n}`, ms, time: '14:00:00', date: '2026-12-15', kind: 'ssh', name: `${project}/web1`, target: 'web1', status: 'ok', color: 'green', duration: '0.1s', command: `c${n}`, cut: false,
});
const unlog = (n, project = 'shop') => ({ t: 'unlog', project, at: `1:1:${n}` });

test('every line type goes into its place in the store, and an unknown one is ignored', () => {
  const store = newStore();
  for (const line of manyProjects()) apply(store, line);
  apply(store, { t: 'mystery' });
  assert.deepEqual(store.names, ['billing', 'default', 'shop']);
  assert.equal(store.problem, false);
  assert.equal(store.projects.size, 3);
  assert.equal(store.targets.size, 6);
  assert.equal(store.forwards.size, 1);
  assert.equal(store.secrets.size, 2);
  assert.equal(store.remembered.length, 2);
  assert.equal(store.listener.on, true);
  assert.equal(store.counts.size, 4);
  assert.deepEqual(store.hello, { stopping: false });
  apply(store, { t: 'hello', stopping: true });
  assert.deepEqual(store.hello, { stopping: true });
  // The time of start in a hello is kept as how far it is from the page's own clock, only when the page told its time.
  assert.equal(store.skew, 0);
  apply(store, { t: 'hello', stopping: false, now: 5000 });
  assert.equal(store.skew, 0);
  apply(store, { t: 'hello', stopping: false, now: 5000 }, 1000);
  assert.equal(store.skew, 4000);
  apply(store, { t: 'hello', stopping: false }, 2000);
  assert.equal(store.skew, 4000);
  apply(store, { t: 'hello', stopping: false, now: 'soon' }, 2000);
  assert.equal(store.skew, 4000);
  apply(store, { t: 'hello', stopping: false, now: 1e300 }, 2000);
  assert.equal(store.skew, 4000);
  apply(store, { t: 'hello', stopping: true });
  assert.equal(store.waiting.length, 6);
  assert.equal(store.pending, 6);
  assert.equal(store.rows.length, 0);
});

test('lines wait, come in together newest first, and the first batch comes at once', () => {
  const store = newStore();
  apply(store, log(1));
  apply(store, log(2));
  assert.equal(release(store, 0, false), true);
  assert.deepEqual(store.rows.map((r) => r.command), ['c2', 'c1']);
  assert.equal(store.pending, 0);
  goLive(store);
  assert.equal(release(store, 0, false), false);
  apply(store, log(3));
  assert.equal(release(store, 5, false), true);
  assert.equal(store.lastFlush, 5);
  apply(store, log(4));
  assert.equal(release(store, 5 + FLUSH_MS - 1, false), false);
  assert.equal(nextRelease(store, 5 + FLUSH_MS - 1), 1);
  assert.equal(release(store, 5 + FLUSH_MS, false), true);
  assert.deepEqual(store.rows.map((r) => r.command), ['c4', 'c3', 'c2', 'c1']);
  assert.equal(nextRelease(store, 9999), null);
});

test('a held table, and a paused one, let nothing in; unlog takes a started line away in its place', () => {
  const store = newStore();
  goLive(store);
  apply(store, log(1));
  assert.equal(release(store, 0, true), false);
  assert.equal(nextRelease(store, 0), 0);
  assert.equal(release(store, 0, false), true);
  apply(store, unlog(1));
  assert.equal(store.pending, 0);
  assert.equal(store.rows.length, 1);
  assert.equal(release(store, FLUSH_MS, false), true);
  assert.equal(store.rows.length, 0);
  apply(store, log(2));
  apply(store, unlog(2));
  assert.equal(release(store, 2 * FLUSH_MS, false), true);
  assert.equal(store.rows.length, 0);
  apply(store, log(3));
  toggle(store, 3 * FLUSH_MS);
  assert.equal(store.paused, false);
  assert.deepEqual(store.rows.map((r) => r.command), ['c3']);
});

test('pause, 12 new lines, resume', () => {
  const store = newStore();
  goLive(store);
  apply(store, log(1));
  release(store, 0, false);
  toggle(store, 10);
  assert.equal(store.paused, true);
  for (let n = 2; n < 14; n += 1) apply(store, log(n));
  assert.equal(release(store, 10 * FLUSH_MS, false), false);
  assert.equal(nextRelease(store, 10 * FLUSH_MS), null);
  assert.equal(store.pending, 12);
  assert.equal(store.rows.length, 1);
  toggle(store, 10 * FLUSH_MS);
  assert.equal(store.paused, false);
  assert.equal(store.rows.length, 13);
  assert.equal(store.pending, 0);
});

test('500 new lines in 10 seconds make at most 5 changes of the rows', () => {
  const store = newStore();
  goLive(store);
  let changes = 0;
  for (let n = 0; n < 500; n += 1) {
    const now = n * 20;
    apply(store, log(n, now));
    if (release(store, now, false)) changes += 1;
  }
  assert.ok(changes <= 5, `${changes} changes`);
  assert.ok(changes >= 4);
  assert.equal(release(store, 10_000, false), true);
  assert.equal(store.rows.length, 500);
});

test('the rows are at most MAX_ROWS, and older lines are added once, and none new means no older ones', () => {
  const store = newStore();
  for (let n = 0; n < MAX_ROWS + 5; n += 1) apply(store, log(n));
  release(store, 0, false);
  assert.equal(store.rows.length, MAX_ROWS);
  assert.equal(rowKey(store.rows[0]), 'shop 1:1:4004');
  const small = newStore();
  apply(small, log(10));
  release(small, 0, false);
  addOlder(small, 'shop', [log(5), log(10), { t: 'other' }, log(7)]);
  assert.deepEqual(small.rows.map((r) => r.command), ['c10', 'c7', 'c5']);
  assert.equal(small.noOlder.size, 0);
  addOlder(small, 'shop', [log(5)]);
  assert.ok(small.noOlder.has('shop'));
});

test('scaleOf goes in steps: 5, 10, 20, 50, then by tens', () => {
  assert.deepEqual([0, 1, 5, 6, 10, 11, 20, 21, 50, 51, 100, 101, 200, 201, 500, 501, 5001].map(scaleOf), [5, 5, 5, 10, 10, 20, 20, 50, 50, 100, 100, 200, 200, 500, 500, 1000, 10000]);
});

test('the series of minutes and hours hold the buckets of every list, and leave out the ones outside', () => {
  const now = new Date(2026, 11, 15, 14, 2, 30).getTime();
  const at = (ago) => Math.floor((now - ago) / MINUTE_MS) * MINUTE_MS;
  const minutes = minuteSeries([[{ at: at(0), allowed: 2, denied: 1 }], [{ at: at(0), allowed: 1, denied: 0 }, { at: at(5 * MINUTE_MS), allowed: 4, denied: 0 }, { at: at(90 * MINUTE_MS), allowed: 9, denied: 9 }]], now, 10);
  assert.equal(minutes.length, 10);
  assert.deepEqual(minutes[9], { at: at(0), allowed: 3, denied: 1 });
  assert.equal(minutes[4].allowed, 4);
  assert.equal(peak(minutes), 4);
  assert.equal(peak([]), 0);
  const hourStart = new Date(now).setMinutes(0, 0, 0);
  const hours = hourSeries([[{ at: hourStart, allowed: 5, denied: 0 }, { at: hourStart - 2 * HOUR_MS, allowed: 1, denied: 1 }, { at: hourStart - 30 * HOUR_MS, allowed: 7, denied: 7 }]], now);
  assert.equal(hours.length, 24);
  assert.equal(hours[23].allowed + hours[21].allowed, 6);
  assert.equal(peak(hours), 5);
});

test('a chart: a column for each slot, heights as shares of the scale, and the labels under them', () => {
  const tree = bars([{ at: 1, allowed: 5, denied: 5 }, { at: 2, allowed: 0, denied: 0 }], 20, (slot) => `L${slot.at}`);
  assert.equal(tree[1].class, 'chart');
  assert.equal(tree[1]['data-scale'], 20);
  const cols = tree[2].slice(2);
  assert.equal(cols.length, 2);
  assert.equal(cols[0][2][1].style.height, '25%');
  assert.equal(cols[0][3][1].style.height, '25%');
  assert.deepEqual(tree[3].slice(2).map((s) => s[2]), ['L1', 'L2']);
  assert.equal(bars([], 5, () => '', 'chart small')[1].class, 'chart small');
});

// ---------------------------------------------------------------------------------------------------------- agent text

const NODE = '/usr/bin/node';
const BIN = "/opt/ksproxy's dir/bin/ksproxy.js";
const FULL_PATHS = { nodePath: NODE, binPath: BIN };

test('the text of the page is the text of claudeCommand and mcpConfig, for many inputs', () => {
  for (const project of [null, 'billing', 'a b', "it's", 'x;y']) {
    for (const everyProject of [false, true]) {
      const full = { project, everyProject, full: FULL_PATHS };
      assert.equal(claudeText(full), claudeCommand(NODE, BIN, { project, everyProject }), `${project} ${everyProject}`);
      assert.deepEqual(JSON.parse(jsonText(full)), mcpConfig(NODE, BIN, project, everyProject));
      assert.equal(jsonText(full), JSON.stringify(mcpConfig(NODE, BIN, project, everyProject), null, 2));
      // Without the full paths: the program is ksproxy, and the node flags and the file stay out.
      const short = claudeText({ project, everyProject });
      assert.equal(short, claudeCommand('ksproxy', 'BIN', { project, everyProject }).replace(' --disable-sigusr1 BIN', ''));
      assert.deepEqual(JSON.parse(jsonText({ project, everyProject })).mcpServers.ksproxy, { command: 'ksproxy', args: ['mcp', ...(everyProject ? ['--all-projects'] : project === null ? [] : ['--project', project])] });
    }
  }
  assert.deepEqual(serverWords(), ['ksproxy', 'mcp']);
  assert.equal(shellWord('plain-word_1.2'), 'plain-word_1.2');
  assert.equal(shellWord('two words'), "'two words'");
});

test('the text for another machine is the command of start, with the word TOKEN', () => {
  const addresses = ['fe80::1%eth0', '192.0.2.20:7443'];
  for (const tls of [false, true]) {
    for (const project of ['default', 'billing']) {
      const url = startProjectUrl(tls ? 'https' : 'http', addresses, project === 'default' ? null : project);
      assert.equal(projectUrl(tls, addresses, project), url);
      assert.equal(remoteText('claude', tls, addresses, [project]), `claude mcp add --transport http ksproxy-${nameOf(project === 'default' ? null : project)} ${url} --header "Authorization: Bearer ${TOKEN}"`);
      assert.deepEqual(JSON.parse(remoteText('json', tls, addresses, [project])), { mcpServers: { [`ksproxy-${project}`]: { url, headers: { Authorization: `Bearer ${TOKEN}` } } } });
    }
  }
  assert.equal(projectUrl(false, ['fe80::1%eth0'], 'x'), 'http://fe80::1%25eth0/p/x/mcp');
  assert.equal(remoteText('claude', false, ['192.0.2.20:7443'], ['a', 'b']).split('\n\n').length, 2);
});

test('agentText gives the text of a choice: one project, all, the other machine, and none when nothing listens', () => {
  const listener = { on: true, tls: false, addresses: ['192.0.2.20:7443'] };
  assert.equal(agentText({ program: 'claude', machine: 'here', projects: ['a', 'b'], every: true, listener }), 'claude mcp add -s user ksproxy -- ksproxy mcp --all-projects');
  assert.equal(agentText({ program: 'claude', machine: 'here', projects: ['billing'], every: false, listener }), 'claude mcp add ksproxy -- ksproxy mcp --project billing');
  assert.equal(agentText({ program: 'claude', machine: 'here', projects: ['default'], every: false, listener }), 'claude mcp add ksproxy -- ksproxy mcp');
  assert.ok(agentText({ program: 'json', machine: 'here', projects: ['default'], every: false, listener }).startsWith('{'));
  assert.ok(agentText({ program: 'claude', machine: 'other', projects: ['billing'], every: false, listener }).includes('Bearer TOKEN'));
  assert.equal(agentText({ program: 'claude', machine: 'other', projects: ['billing'], every: false, listener: { on: false } }), '');
});

test('the list of words has every text once in a flat list', () => {
  const words = allWords();
  assert.ok(words.length > 80);
  assert.ok(words.every((w) => typeof w === 'string' && w !== ''));
  assert.equal(WORDS.menu.overview, 'Overview');
  assert.ok(noProject().length === 2);
});

test('100,000 lines held back keep at most MAX_ROWS waiting, pending keeps counting, and a LIST line is remembered when taken', () => {
  const store = newStore();
  store.paused = true;
  for (let n = 0; n < 100_000; n += 1) apply(store, n % 10 === 0 ? unlog(n) : log(n));
  assert.equal(store.waiting.length, MAX_ROWS);
  assert.equal(store.pending, 90_000);
  assert.equal(store.waiting.at(-1).at, '1:1:99999');
  apply(store, { ...log(5, 5000, 'shop'), status: 'LIST', time: '10:00:05' });
  apply(store, { ...log(3, 3000, 'shop'), status: 'LIST', time: '10:00:03' });
  apply(store, { ...log(7, 7000, 'shop'), status: 'LIST', time: '10:00:07' });
  assert.deepEqual(store.lists.get('shop'), { ms: 7000, time: '10:00:07' });
  assert.equal(store.lists.size, 1);
});

test('a full tab takes no older rows and keeps its newest ones; a tab with room takes only what fits, the newer ones first, and then has no older lines', () => {
  const store = newStore();
  for (let n = 0; n < MAX_ROWS; n += 1) apply(store, log(n + 10_000, (n + 10_000) * 1000));
  release(store, 0, false);
  const newest = store.rows[0].at;
  addOlder(store, 'shop', [log(1), log(2)]);
  assert.equal(store.rows.length, MAX_ROWS);
  assert.equal(store.rows[0].at, newest);
  assert.ok(!store.rows.some((r) => r.at === '1:1:1'));
  assert.ok(store.noOlder.has('shop'));
  // Room for one: the newer of two older lines fits, and then the tab is full.
  const part = newStore();
  for (let n = 0; n < MAX_ROWS - 1; n += 1) apply(part, log(n + 10_000, (n + 10_000) * 1000));
  release(part, 0, false);
  addOlder(part, 'shop', [log(1), log(2)]);
  assert.equal(part.rows.length, MAX_ROWS);
  assert.equal(part.rows.at(-1).at, '1:1:2');
  assert.ok(part.noOlder.has('shop'));
});

test('the paths line is kept as nodePath and binPath, and the text of Agents uses them only when asked', () => {
  const store = newStore();
  assert.equal(store.paths, null);
  apply(store, { t: 'paths', node: '/opt/node/bin/node', bin: '/opt/ksproxy/bin/ksproxy.js' });
  assert.deepEqual(store.paths, { nodePath: '/opt/node/bin/node', binPath: '/opt/ksproxy/bin/ksproxy.js' });
  const full = store.paths;
  const base = {
    program: 'claude', machine: 'here', projects: ['billing'], every: false, listener: { on: false },
  };
  assert.equal(agentText(base), 'claude mcp add ksproxy -- ksproxy mcp --project billing');
  assert.equal(agentText({ ...base, full }), claudeCommand(full.nodePath, full.binPath, { project: 'billing', everyProject: false }));
  assert.equal(agentText({ ...base, every: true, full }), claudeCommand(full.nodePath, full.binPath, { project: null, everyProject: true }));
  assert.equal(agentText({ ...base, program: 'json', projects: ['default'], full }), JSON.stringify(mcpConfig(full.nodePath, full.binPath, null, false), null, 2));
  assert.equal(agentText({ ...base, program: 'json', every: true, full }), JSON.stringify(mcpConfig(full.nodePath, full.binPath, null, true), null, 2));
});

test('a line that comes twice, as when an inventory file vanishes and returns, shows once', () => {
  const store = newStore();
  apply(store, log(1));
  apply(store, log(2));
  release(store, 0, false);
  goLive(store);
  apply(store, log(1));
  apply(store, log(3));
  apply(store, log(3));
  release(store, FLUSH_MS, false);
  assert.deepEqual(store.rows.map((r) => r.command), ['c3', 'c2', 'c1']);
  // A line taken away and sent again in one batch comes back once.
  apply(store, unlog(2));
  apply(store, log(2));
  apply(store, log(2));
  release(store, FLUSH_MS * 2, false);
  assert.deepEqual(store.rows.map((r) => r.command), ['c3', 'c2', 'c1']);
  addOlder(store, 'shop', [log(0), log(0), log(1)]);
  assert.deepEqual(store.rows.map((r) => r.command), ['c3', 'c2', 'c1', 'c0']);
});

test('the width of the Name column is the longest name that went into the rows: it grows, and never shrinks', () => {
  const store = newStore();
  assert.equal(store.nameWidth, 4);
  const named = (n, name) => ({ ...log(n, n * 1000), name });
  apply(store, named(1, 'ab'));
  // A line that waits changes nothing: the width moves with the rows that need it.
  assert.equal(store.nameWidth, 4);
  release(store, 0, false);
  assert.equal(store.nameWidth, 4);
  apply(store, named(2, 'billing/billing-db'));
  assert.equal(store.nameWidth, 4);
  release(store, FLUSH_MS, true);
  assert.equal(store.nameWidth, 4);
  release(store, FLUSH_MS, false);
  assert.equal(store.nameWidth, 18);
  // A shorter name, a row that goes away, and Older do not shrink it; an older and longer name grows it.
  apply(store, named(3, 'web1'));
  release(store, FLUSH_MS * 2, false);
  assert.equal(store.nameWidth, 18);
  apply(store, unlog(2));
  release(store, FLUSH_MS * 4, false);
  assert.equal(store.nameWidth, 18);
  addOlder(store, 'shop', [named(0, 'x'.repeat(30))]);
  assert.equal(store.nameWidth, 30);
  addOlder(store, 'shop', []);
  assert.equal(store.nameWidth, 30);
  // Pause and Resume: the lines go in at once and the width follows.
  toggle(store, 0);
  apply(store, named(9, 'y'.repeat(40)));
  assert.equal(store.nameWidth, 30);
  toggle(store, 0);
  assert.equal(store.nameWidth, 40);
});

// ------------------------------------------------------------------------------------------------ the order of the rows

const isTime = (ms) => typeof ms === 'number' && Number.isFinite(ms);
// Valid rows first, strictly newest first among those that have different times, then the rows without a time.
function assertNewestFirst(rows, label = '') {
  const firstBad = rows.findIndex((row) => !isTime(row.ms));
  const good = firstBad === -1 ? rows : rows.slice(0, firstBad);
  const rest = firstBad === -1 ? [] : rows.slice(firstBad);
  assert.ok(rest.every((row) => !isTime(row.ms)), `${label}: a row with a time stands after one without`);
  for (let i = 1; i < good.length; i += 1) assert.ok(good[i - 1].ms >= good[i].ms, `${label}: ${good[i - 1].ms} before ${good[i].ms}`);
}

test('a row whose time is no finite number goes after every row with a time, in a batch and in older lines', () => {
  const store = newStore();
  const odd = [undefined, Number.NaN, '5000', null, Infinity];
  const lines = [log(1, 3000), ...odd.map((ms, i) => ({ ...log(10 + i, 1), ms })), log(2, 9000), log(3, 6000), log(4, 6000)];
  for (const line of lines) apply(store, line);
  release(store, 0, false);
  // Valid rows newest first (the one that came later first among the same time), then the rest, the later one first.
  assert.deepEqual(store.rows.map((r) => r.command), ['c2', 'c4', 'c3', 'c1', 'c14', 'c13', 'c12', 'c11', 'c10']);
  // Older lines of a project come in the same order.
  addOlder(store, 'shop', [log(20, 100), { ...log(21, 1), ms: undefined }, log(22, 200), { ...log(23, 1), ms: Number.NaN }]);
  assert.deepEqual(store.rows.map((r) => r.command), ['c2', 'c4', 'c3', 'c1', 'c22', 'c20', 'c14', 'c13', 'c12', 'c11', 'c10', 'c21', 'c23']);
  assertNewestFirst(store.rows);
});

// A small seeded generator, so that a failure can be run again.
function seeded(seed) {
  let a = seed;
  return () => {
    a = (a + 0x6D2B79F5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

test('property: with batches over several projects, ties, odd times, older lines and unlog lines, the rows are always newest first', () => {
  for (let seed = 1; seed <= 40; seed += 1) {
    const random = seeded(seed);
    const pick = (list) => list[Math.floor(random() * list.length)];
    const store = newStore();
    goLive(store);
    const expected = new Map();
    let counter = 0;
    let now = 0;
    const make = (project) => {
      counter += 1;
      const ms = pick([undefined, null, Number.NaN, '77', Math.floor(random() * 20) * 1000, Math.floor(random() * 20) * 1000]);
      return { ...log(counter, 1, project), ms, at: `1:1:${counter}` };
    };
    for (let step = 0; step < 30; step += 1) {
      const projects = ['shop', 'billing', 'data'];
      for (let i = 0; i < Math.floor(random() * 12); i += 1) {
        const line = make(pick(projects));
        apply(store, line);
        expected.set(rowKey(line), line);
      }
      // Some lines end: their started line goes (the line may still wait, or be in the rows, or be none).
      for (const line of [...expected.values()]) {
        if (random() < 0.05) {
          apply(store, unlog(Number(line.at.split(':')[2]), line.project));
          expected.delete(rowKey(line));
        }
      }
      now += 2000;
      release(store, now, false);
      assertNewestFirst(store.rows, `seed ${seed} step ${step}`);
      if (random() < 0.3) {
        const older = Array.from({ length: Math.floor(random() * 8) }, () => make(pick(projects)));
        const before = new Set(store.rows.map(rowKey));
        addOlder(store, pick(projects), older);
        for (const line of store.rows) if (!before.has(rowKey(line))) expected.set(rowKey(line), line);
        assertNewestFirst(store.rows, `seed ${seed} older ${step}`);
      }
    }
    toggle(store, now + 10000);
    toggle(store, now + 20000);
    release(store, now + 30000, false);
    assertNewestFirst(store.rows, `seed ${seed} end`);
    // Nothing is lost or doubled.
    assert.equal(new Set(store.rows.map(rowKey)).size, store.rows.length);
    assert.ok(store.rows.every((row) => expected.has(rowKey(row))));
  }
});

test('rows of the same time keep the one that came later first', () => {
  const store = newStore();
  for (const n of [1, 2, 3]) apply(store, log(n, 5000));
  release(store, 0, false);
  assert.deepEqual(store.rows.map((r) => r.command), ['c3', 'c2', 'c1']);
});
