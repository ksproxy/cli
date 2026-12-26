import test, { after, afterEach } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { appendAudit, clock } from '../src/log/audit.js';
import { main } from '../src/cli/cli.js';
import { limits } from '../src/kinds/mcp/index.js';
import { parseLogFormat } from '../src/log/log-format.js';
import { PROJECT_KEY } from '../src/inventory/paths.js';
import { makeRows } from '../src/start/start-live.js';
import { callTool } from '../src/server/tools.js';
import { makeState } from '../src/web/state.js';
import {
  cleanupAll, fakeProcess, launch, makeWorld, ready, stopWith, waitFor,
} from './start-helpers.js';

// The ids of the rows of ksproxy start (the first 8 characters of the callId of a call, blank for any other row), the STARTED rows and their rewriting in place, through start itself: the audit
// log is fed entries by hand (a call_start and the call that ends it, each with one callId), and the exact bytes that
// start writes to a terminal are read.

const ESC = '\u001b';
const UP = (n) => `${ESC}[${n}A\r${ESC}[2K`;
const DOWN = (n) => `${ESC}[${n}B\r`;
const STAND_IN = fileURLToPath(new URL('./fixtures/mcp-server.js', import.meta.url));
const saved = { ...limits };
const COLUMNS = 60;
const T = (n) => `2026-12-14T10:00:${String(n).padStart(2, '0')}.000Z`;

after(cleanupAll);
afterEach(() => Object.assign(limits, saved));

// The row of the default layout on a terminal: the id (8 wide, blank for a row that is no call), then the columns of a log line.
const row = ({
  id, ts, status, duration = '', command, name = 'web1', kind = 'ssh', nameWidth = 10,
}) => `${String(id).padEnd(8)}  ${clock(ts)}  ${kind.padEnd(4)}  ${name.padEnd(nameWidth)}  ${status.padEnd(8)}  ${duration.padStart(6)}  ${command}`.trimEnd();
// The same row where there is no terminal: no id.
const plainRow = (fields) => row({ ...fields, id: '' }).slice(10);
const started = (id, ts, command, extra = {}) => `${row({
  id, ts, status: 'STARTED', command, ...extra,
})}\n`;
const done = (id, ts, command, extra = {}) => row({
  id, ts, status: 'ok', duration: '1.2s', command, ...extra,
});
const inPlace = (up, text) => `${UP(up)}${text}${DOWN(up)}`;

const base = {
  kind: 'ssh', target: 'web1', decision: 'allowed', command: 'uptime',
};
const startOf = (callId, ts, command = 'uptime', extra = {}) => ({
  ...base, ts, command, callId, event: 'call_start', ...extra,
});
const endOf = (callId, ts, command = 'uptime', extra = {}) => ({
  ...base, ts, command, callId, exitCode: 0, durationMs: 1200, ...extra,
});

// A stand-in process whose streams are terminals.
function tty({
  columns = 100, rows = 24, ttyId, stdout = {}, stderr = {},
} = {}) {
  const proc = fakeProcess();
  for (const [stream, extra] of [[proc.stdout, stdout], [proc.stderr, stderr]]) {
    Object.assign(stream, { isTTY: true, columns, rows }, ttyId === undefined ? {} : { ttyId }, extra);
    // rows null: a stream with no height at all, which counts as 24.
    if (rows === null) delete stream.rows;
  }
  return proc;
}

// A world whose runner terminal makes no difference: no colour unless asked, a known TERM.
async function worldOf({ colour = false, ...options } = {}) {
  const world = await makeWorld({ ...options, extraEnv: { TERM: 'xterm', ...(colour ? {} : { NO_COLOR: '1' }), ...options.extraEnv } });
  if (colour) delete world.env.NO_COLOR;
  delete world.env.FORCE_COLOR;
  return world;
}

let counter = 0;
const id16 = () => {
  counter += 1;
  return `${counter.toString(16).padStart(8, '0')}9a8b7c6d`;
};
// The id that start shows for a callId.
const sid = (callId) => callId.slice(0, 8);
const feed = (world, ...entries) => entries.forEach((entry) => appendAudit(world.auditLog, entry));
const showing = (proc, text, stream = 'stdout') => waitFor(() => proc[stream].text.includes(text), 8000, text);

// Starts on a terminal and waits for the READY row, which is the first row after the table: it is no call and has no id.
async function begin(proc, world, options = { all: true }, host = {}) {
  const run = launch(world, options, { process: proc, limits: { followMs: 20 }, ...host });
  await ready(run);
  await showing(proc, 'READY');
  return run;
}

test('a STARTED row at once, then its result in place with the time of the start, under the same id', async () => {
  const world = await worldOf();
  const proc = tty();
  const run = await begin(proc, world);
  assert.match(proc.stdout.text, /\n {10}\d\d:\d\d:\d\d {2}-- {4}session {5}READY /);
  const mark = proc.stdout.text.length;
  const callId = id16();
  feed(world, startOf(callId, T(1)));
  await showing(proc, 'STARTED');
  assert.equal(proc.stdout.text.slice(mark), started(sid(callId), T(1), 'uptime'));
  feed(world, endOf(callId, T(3)));
  await showing(proc, DOWN(1));
  assert.equal(proc.stdout.text.slice(mark), started(sid(callId), T(1), 'uptime') + inPlace(1, done(sid(callId), T(1), 'uptime')));
  // The lifecycle rows after the table are no calls: no id.
  assert.equal(await stopWith(run), 0);
  const closing = proc.stderr.text.split('\n').filter((line) => /session +CLOSING/.test(line));
  assert.equal(closing.length, 1);
  assert.match(closing[0], /^ {10}\d\d:\d\d:\d\d {2}-- {4}session {5}CLOSING /);
  assert.match(proc.stderr.text, /\n {10}\d\d:\d\d:\d\d {2}-- {4}session {5}CLOSED /);
  // The table before it has no id column.
  assert.match(proc.stderr.text, /^KIND {2}STATUS {3}NAME/m);
});

test('the colour of a row takes no place: it is rewritten in place, with the colour', async () => {
  const world = await worldOf({ colour: true });
  const proc = tty();
  const run = await begin(proc, world);
  const mark = proc.stdout.text.length;
  const callId = id16();
  feed(world, startOf(callId, T(1)), endOf(callId, T(2)));
  await showing(proc, DOWN(1));
  const text = proc.stdout.text.slice(mark);
  assert.equal(text.startsWith(started(sid(callId), T(1), 'uptime')), true);
  const result = text.slice(started(sid(callId), T(1), 'uptime').length);
  assert.equal(result, inPlace(1, done(sid(callId), T(1), 'uptime').replace(/ok {6}/, `${ESC}[32mok${ESC}[0m      `)));
  await stopWith(run);
});

test('two calls at the same time: each result goes back to its own row, up by the rows written since it', async () => {
  const world = await worldOf();
  const proc = tty();
  const run = await begin(proc, world);
  const mark = proc.stdout.text.length;
  const [a, b] = [id16(), id16()];
  feed(world, startOf(a, T(1), 'cat aa'));
  await showing(proc, 'cat aa');
  feed(world, startOf(b, T(2), 'cat bb'));
  await showing(proc, 'cat bb');
  feed(world, endOf(b, T(3), 'cat bb'));
  await showing(proc, DOWN(1));
  feed(world, endOf(a, T(4), 'cat aa'));
  await showing(proc, DOWN(2));
  assert.equal(proc.stdout.text.slice(mark), [
    started(sid(a), T(1), 'cat aa'),
    started(sid(b), T(2), 'cat bb'),
    inPlace(1, done(sid(b), T(2), 'cat bb')),
    inPlace(2, done(sid(a), T(1), 'cat aa')),
  ].join(''));
  await stopWith(run);
});

test('a refused call shows its own callId and no STARTED row; a LIST row has no id', async () => {
  const world = await worldOf();
  const proc = tty();
  const run = await begin(proc, world);
  const mark = proc.stdout.text.length;
  const a = id16();
  feed(world, startOf(a, T(1)));
  await showing(proc, 'STARTED');
  const refusedId = id16();
  feed(world, {
    ...base, ts: T(2), command: 'reboot', decision: 'refused', short: 'not on allowlist', reason: 'not on the allowlist', callId: refusedId,
  });
  await showing(proc, 'DENIED');
  feed(world, { ts: T(3), event: 'list' });
  await showing(proc, 'LIST');
  feed(world, endOf(a, T(4)));
  await showing(proc, DOWN(3));
  const text = proc.stdout.text.slice(mark);
  assert.equal(text.match(/STARTED/g).length, 1, 'the refused call has none');
  const lines = text.split('\n');
  assert.equal(lines[0], row({
    id: sid(a), ts: T(1), status: 'STARTED', command: 'uptime',
  }));
  assert.match(lines[1], new RegExp(`^${sid(refusedId)} {2}${clock(T(2))} {2}ssh {3}web1 +DENIED +reboot`));
  assert.match(lines[2], new RegExp(`^ {10}${clock(T(3))} {2}-- {4}\\S+ +LIST`));
  assert.equal(lines[3], `${inPlace(3, done(sid(a), T(1), 'uptime'))}`);
  await stopWith(run);
});

test('a call that ended when its row is no longer on the screen is a new row with the same id', async () => {
  for (const [rows, following, wanted] of [[6, 4, 'in place'], [6, 5, 'new row'], [null, 22, 'in place'], [null, 23, 'new row']]) {
    const world = await worldOf();
    const proc = tty({ rows });
    const run = await begin(proc, world);
    const a = id16();
    feed(world, startOf(a, T(1), 'cat first'));
    await showing(proc, 'cat first');
    const mark = proc.stdout.text.length;
    for (let i = 0; i < following; i += 1) feed(world, startOf(id16(), T(2), `cat n${i}`));
    await showing(proc, `cat n${following - 1}\n`);
    const after = proc.stdout.text.length;
    feed(world, endOf(a, T(9), 'cat first'));
    await waitFor(() => proc.stdout.text.length > after, 8000, 'the result');
    const result = proc.stdout.text.slice(after);
    const label = `rows ${rows}, ${following} rows after it`;
    assert.equal(proc.stdout.text.slice(mark, after).split('\n').length, following + 1, label);
    if (wanted === 'in place') assert.equal(result, inPlace(following + 1, done(sid(a), T(1), 'cat first')), label);
    else assert.equal(result, `${done(sid(a), T(9), 'cat first')}\n`, `${label}: the id of the STARTED row, the time of the end`);
    await stopWith(run);
  }
});

test('a window that was resized: the result is a new row with the same id', async () => {
  const world = await worldOf();
  const proc = tty();
  const run = await begin(proc, world);
  const a = id16();
  feed(world, startOf(a, T(1)));
  await showing(proc, 'STARTED');
  proc.stdout.emit('resize');
  const mark = proc.stdout.text.length;
  feed(world, endOf(a, T(5)));
  await waitFor(() => proc.stdout.text.length > mark, 8000, 'the result');
  assert.equal(proc.stdout.text.slice(mark), `${done(sid(a), T(5), 'uptime')}\n`);
  // A call that starts after the resize is in place again.
  const b = id16();
  feed(world, startOf(b, T(6), 'cat bb'), endOf(b, T(7), 'cat bb'));
  await showing(proc, 'cat bb\u001b');
  assert.equal(proc.stdout.text.endsWith(inPlace(1, done(sid(b), T(6), 'cat bb'))), true);
  await stopWith(run);
});

test('anything else written to the terminal through the rows of start freezes the earlier rows', async () => {
  const world = await worldOf();
  const proc = tty();
  const rows = makeRows({ stdout: proc.stdout, stderr: proc.stderr, env: world.env });
  const run = await begin(proc, world, { all: true }, { rows });
  const a = id16();
  feed(world, startOf(a, T(1)));
  await showing(proc, 'STARTED');
  rows.stream('stdout').write('a question without its line end: ');
  const mark = proc.stdout.text.length;
  feed(world, endOf(a, T(4)));
  await waitFor(() => proc.stdout.text.length > mark, 8000, 'the result');
  assert.equal(proc.stdout.text.slice(mark), `${done(sid(a), T(4), 'uptime')}\n`);
  assert.equal(await stopWith(run), 0);
});

test('stdout and stderr on two terminals count only their own rows; on one terminal they count each other\'s', async () => {
  limits.pingEveryMs = 0;
  const results = [];
  for (const ttyIds of [{ out: 'one', err: 'other' }, { out: 'same', err: 'same' }]) {
    const world = await worldOf();
    const file = path.join(world.env.KSPROXY_CONFIG_DIR, 'inventory.json');
    fs.writeFileSync(file, JSON.stringify({
      ...JSON.parse(fs.readFileSync(file, 'utf8')),
      mcp: [{
        name: 'loc', command: [process.execPath, STAND_IN, JSON.stringify({ tools: [{ name: 'get_issue', description: 'x', inputSchema: { type: 'object' } }] })], allow: ['get_issue'],
      }],
    }));
    // Narrow, so that the long lines of -v wrap (a row of the table still fits).
    const proc = tty({ columns: COLUMNS, rows: 200, stdout: { ttyId: ttyIds.out }, stderr: { ttyId: ttyIds.err } });
    const run = await begin(proc, world, { all: true, verbose: true });
    const a = id16();
    feed(world, startOf(a, T(1)));
    await showing(proc, 'STARTED');
    const errMark = proc.stderr.text.length;
    const outMark = proc.stdout.text.length;
    assert.equal((await callTool('mcp_call', { target: 'loc', tool: 'get_issue', arguments: {} }, world.env)).isError, false);
    // The rows of -v come as the request goes on: wait until they stop.
    let last = -1;
    await waitFor(async () => {
      const size = proc.stderr.text.length;
      const stable = size === last && size > errMark;
      last = size;
      await new Promise((resolve) => { setTimeout(resolve, 150); });
      return stable;
    }, 10000, 'the lines of -v');
    const errLines = proc.stderr.text.slice(errMark).split('\n').filter((line) => line !== '');
    assert.ok(errLines.length >= 1);
    assert.ok(errLines.every((line) => /^ {10}\d\d:\d\d:\d\d {2}mcp +loc /.test(line)), 'every line of -v has a blank id column');
    const errRows = errLines.reduce((sum, line) => sum + Math.ceil([...line].length / COLUMNS), 0);
    // The own call of mcp_call is a call of its own: its STARTED row is a row of stdout after the one that waits.
    const stdoutRows = proc.stdout.text.slice(outMark).split('\n').filter((line) => /STARTED|\bok\b/.test(line) && !line.includes(ESC)).length;
    feed(world, endOf(a, T(8)));
    await waitFor(() => new RegExp(`\\u001b\\[\\d+A\\r\\u001b\\[2K${sid(a)} `).test(proc.stdout.text), 8000, 'the result');
    const up = [...proc.stdout.text.matchAll(new RegExp(`\\u001b\\[(\\d+)A\\r\\u001b\\[2K${sid(a)} `, 'g'))].map((m) => Number(m[1]));
    results.push({ up, errRows, stdoutRows, lines: errLines.length });
    await stopWith(run);
  }
  const [apart, same] = results;
  assert.deepEqual(apart.up, [1 + apart.stdoutRows], 'the rows of the other terminal do not count');
  assert.deepEqual(same.up, [1 + same.stdoutRows + same.errRows], 'every wrapped row of the same terminal counts');
  assert.ok(same.errRows > same.lines, 'some line wrapped');
});

test('-v rows and the lines that a target says have a blank id column, the calls show their callId, on a terminal', async () => {
  limits.pingEveryMs = 0;
  const world = await worldOf();
  const file = path.join(world.env.KSPROXY_CONFIG_DIR, 'inventory.json');
  fs.writeFileSync(file, JSON.stringify({
    ...JSON.parse(fs.readFileSync(file, 'utf8')),
    mcp: [{
      name: 'loc', command: [process.execPath, STAND_IN, JSON.stringify({ tools: [{ name: 'get_issue', description: 'x', inputSchema: { type: 'object' } }] })], allow: ['get_issue'],
    }],
  }));
  const proc = tty();
  const run = await begin(proc, world, { all: true, verbose: true });
  const saidLines = () => proc.stderr.text.split('\n').filter((line) => / {2}mcp +loc +tools\/call/.test(line));
  for (let i = 0; i < 2; i += 1) await callTool('mcp_call', { target: 'loc', tool: 'get_issue', arguments: {} }, world.env);
  await waitFor(() => saidLines().length === 2, 8000, 'two rows of -v');
  const said = saidLines();
  for (const line of said) assert.match(line, /^ {10}\d\d:\d\d:\d\d {2}mcp {3}loc /);
  // The calls themselves are rows of stdout with the first 8 characters of their callId, each its own.
  const callRows = () => [...proc.stdout.text.matchAll(/^([0-9a-f]{8}) {2}\d\d:\d\d:\d\d {2}mcp {3}loc +STARTED/gm)].map((m) => m[1]);
  await waitFor(() => callRows().length === 2, 8000, 'two STARTED rows');
  assert.equal(new Set(callRows()).size, 2);
  const logged = fs.readFileSync(world.auditLog, 'utf8').split('\n').filter(Boolean).map((line) => JSON.parse(line));
  const callIds = logged.filter((entry) => entry.event === 'call_start').map((entry) => entry.callId);
  assert.deepEqual(callRows().sort(), callIds.map(sid).sort(), 'the id shown is the start of the callId of the log');
  await stopWith(run);
});

test('without a terminal: the old lines byte for byte, no STARTED row, no rewriting, no id column', async () => {
  const world = await worldOf();
  const proc = fakeProcess();
  const run = launch(world, { all: true }, { process: proc, limits: { followMs: 20 } });
  await ready(run);
  await showing(proc, 'READY');
  const mark = proc.stdout.text.length;
  const a = id16();
  feed(world, startOf(a, T(1), 'cat aa'));
  await new Promise((resolve) => { setTimeout(resolve, 200); });
  assert.equal(proc.stdout.text.slice(mark), '', 'no STARTED row');
  feed(world, endOf(a, T(2), 'cat aa'));
  await showing(proc, 'cat aa');
  assert.equal(proc.stdout.text.slice(mark), `${plainRow({ ts: T(2), status: 'ok', duration: '1.2s', command: 'cat aa' })}\n`);
  await stopWith(run);
  assert.equal(/STARTED|\u001b/.test(proc.stdout.text + proc.stderr.text), false);
  assert.match(proc.stdout.text, /\n\d\d:\d\d:\d\d {2}-- {4}session {5}READY /);
  assert.match(proc.stderr.text, /\n\d\d:\d\d:\d\d {2}-- {4}session {5}CLOSING /);
});

test('TERM=dumb on a stream that is a terminal gives the same lines as no terminal', async () => {
  const world = await worldOf({ extraEnv: { TERM: 'dumb' } });
  const proc = tty();
  const run = await begin(proc, world);
  const mark = proc.stdout.text.length;
  const a = id16();
  feed(world, startOf(a, T(1), 'cat aa'), endOf(a, T(2), 'cat aa'));
  await showing(proc, 'cat aa');
  assert.equal(proc.stdout.text.slice(mark), `${plainRow({ ts: T(2), status: 'ok', duration: '1.2s', command: 'cat aa' })}\n`);
  assert.doesNotMatch(proc.stdout.text, /STARTED|\u001b/);
  await stopWith(run);
});

test('json lines have no "id", on a terminal or not, and no STARTED row; the callId of a call stays whole', async () => {
  for (const asTerminal of [false, true]) {
    const world = await worldOf();
    const proc = asTerminal ? tty() : fakeProcess();
    const run = launch(world, { all: true, logFormat: { json: true } }, { process: proc, limits: { followMs: 20 } });
    await ready(run);
    const a = id16();
    feed(world, startOf(a, T(1), 'cat aa'), endOf(a, T(2), 'cat aa'), { ts: T(3), event: 'list' });
    await showing(proc, '"event":"list"');
    await stopWith(run);
    const lines = (proc.stdout.text + proc.stderr.text).split('\n').filter((line) => line.startsWith('{')).map((line) => JSON.parse(line));
    for (const line of lines) assert.equal(Object.hasOwn(line, 'id'), false, JSON.stringify(line));
    assert.equal(lines.every((line) => Object.keys(line)[0] === 'project'), true);
    const calls = lines.filter((line) => line.command === 'cat aa');
    assert.equal(calls.length, 1, 'no STARTED row in json');
    assert.equal(calls[0].durationMs, 1200);
    assert.equal(calls[0].callId, a);
    assert.equal(proc.stdout.text.includes(ESC), false);
  }
});

test('{id} in a pattern: the 8 characters of the callId, empty for a row that is no call, also without a terminal; the default layout of a plain stream has none', async () => {
  const world = await worldOf();
  const pattern = parseLogFormat('[{id}] {status} {command}').format;
  const proc = fakeProcess();
  const run = launch(world, { all: true, logFormat: pattern }, { process: proc, limits: { followMs: 20 } });
  await ready(run);
  const a = id16();
  feed(world, startOf(a, T(1), 'cat aa'), endOf(a, T(2), 'cat aa'));
  await showing(proc, 'cat aa');
  await stopWith(run);
  assert.match(proc.stdout.text, new RegExp(`^\\[${sid(a)}\\] ok {7}cat aa$`, 'm'));
  assert.match(proc.stdout.text, /^\[ {8}\] READY /m, 'a row that is no call: an empty field of the same width');
  assert.equal(proc.stdout.text.includes(ESC), false);
});

test('{id} in a pattern on a terminal: STARTED rows and the rewriting use the pattern, and the id is last when the pattern says so', async () => {
  const world = await worldOf();
  const proc = tty();
  const pattern = parseLogFormat('{status} {command} #{id}').format;
  const run = launch(world, { all: true, logFormat: pattern }, { process: proc, limits: { followMs: 20 } });
  await ready(run);
  await showing(proc, 'READY');
  assert.match(proc.stdout.text, /READY .*#\n/, 'no id for READY');
  const mark = proc.stdout.text.length;
  const a = id16();
  feed(world, startOf(a, T(1), 'cat aa'));
  await showing(proc, 'STARTED');
  feed(world, endOf(a, T(2), 'cat aa'));
  await showing(proc, DOWN(1));
  assert.equal(proc.stdout.text.slice(mark), `STARTED  cat aa #${sid(a)}\n${inPlace(1, `ok       cat aa #${sid(a)}`)}`);
  await stopWith(run);
});

test('a pattern without {id} on a terminal gets no id column', async () => {
  const world = await worldOf();
  const proc = tty();
  const run = launch(world, { all: true, logFormat: parseLogFormat('{time} {status} {command}').format }, { process: proc, limits: { followMs: 20 } });
  await ready(run);
  await showing(proc, 'READY');
  const a = id16();
  feed(world, startOf(a, T(1), 'cat aa'), endOf(a, T(2), 'cat aa'));
  await showing(proc, DOWN(1));
  assert.match(proc.stdout.text, new RegExp(`${clock(T(1))} STARTED {2}cat aa\\n\\u001b\\[1A`));
  assert.doesNotMatch(proc.stdout.text, /^ +\d+ {2}\d\d:/m);
  await stopWith(run);
});

test('a start whose stdout fails while the STARTED row is written stops with output closed', async () => {
  const world = await worldOf();
  const proc = tty();
  const run = await begin(proc, world);
  proc.stdout.onWrite = () => { throw new Error('closed'); };
  feed(world, startOf(id16(), T(1)));
  assert.equal(await run.done, 0);
  assert.match(proc.stderr.text, /CLOSING +output closed/);
  assert.equal(proc.stdout.text.match(/STARTED/g).length, 1, 'nothing is written after the failure');
});

test('an entry of a call without a callId (an old entry) is a row with a blank id', async () => {
  const world = await worldOf();
  const proc = tty();
  const run = await begin(proc, world);
  const mark = proc.stdout.text.length;
  feed(world, { ...endOf('x', T(2), 'cat aa'), callId: undefined });
  await showing(proc, 'cat aa');
  assert.equal(proc.stdout.text.slice(mark), `${row({
    id: '', ts: T(2), status: 'ok', duration: '1.2s', command: 'cat aa',
  })}\n`);
  await stopWith(run);
});

test('a call_start without a callId makes no STARTED row', async () => {
  const world = await worldOf();
  const proc = tty();
  const run = await begin(proc, world);
  const mark = proc.stdout.text.length;
  feed(world, { ...startOf('x', T(1)), callId: undefined });
  await new Promise((resolve) => { setTimeout(resolve, 200); });
  assert.equal(proc.stdout.text.slice(mark), '');
  const ended = id16();
  feed(world, endOf(ended, T(2), 'cat aa'));
  await showing(proc, 'cat aa');
  assert.equal(proc.stdout.text.slice(mark), `${row({
    id: sid(ended), ts: T(2), status: 'ok', duration: '1.2s', command: 'cat aa',
  })}\n`);
  await stopWith(run);
});

test('two projects in one start: each call keeps its own callId in its own row, STARTED and result', async () => {
  const world = await worldOf();
  delete world.env[PROJECT_KEY];
  const root = world.env.KSPROXY_STATE_DIR;
  for (const who of ['shop', 'ops']) {
    const dir = path.join(world.env.KSPROXY_CONFIG_DIR, 'projects');
    fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
    fs.writeFileSync(path.join(dir, `${who}.json`), JSON.stringify({
      ssh: [{
        name: 'web1', host: `web1.${who}.example.com`, description: 'web box', allow: ['uptime', 'cat *'],
      }],
    }));
  }
  const proc = tty();
  const done$ = main(['start', '--project', 'shop,ops', '--all'], world.env, { process: proc, limits: { followMs: 20 } });
  try {
    await waitFor(() => ['shop', 'ops'].every((name) => proc.stdout.text.includes(`[${name}] Leave this running`)), 20000, 'both sessions');
    await waitFor(() => (proc.stdout.text.match(/READY/g) ?? []).length === 2, 8000, 'both READY rows');
    const log = (who) => path.join(root, 'p', who, 'logs', 'audit.log');
    const [s, o] = [id16(), id16()];
    appendAudit(log('shop'), startOf(s, T(1), 'cat ss'));
    await showing(proc, 'cat ss');
    appendAudit(log('ops'), startOf(o, T(2), 'cat oo'));
    await showing(proc, 'cat oo');
    appendAudit(log('ops'), endOf(o, T(3), 'cat oo'));
    await showing(proc, DOWN(1));
    appendAudit(log('shop'), endOf(s, T(4), 'cat ss'));
    await showing(proc, DOWN(2));
    const out = proc.stdout.text;
    const rowOf = (who, status, cmd) => new RegExp(`(?:^|\\n|B\\r)([0-9a-f]{8}) {2}\\d\\d:\\d\\d:\\d\\d {2}ssh {3}${who}/web1 +${status} +(?:\\d\\.\\ds +)?${cmd}`);
    const ids = {
      ready: [...out.matchAll(/^( *)\d\d:\d\d:\d\d {2}-- {4}\S+ +READY/gm)].map((m) => m[1]),
      shopStart: out.match(rowOf('shop', 'STARTED', 'cat ss'))[1],
      opsStart: out.match(rowOf('ops', 'STARTED', 'cat oo'))[1],
      shopEnd: out.match(new RegExp(`${ESC}\\[2A\\r${ESC}\\[2K([0-9a-f]{8}) {2}\\d\\d:\\d\\d:\\d\\d {2}ssh {3}shop/web1 +ok`))[1],
      opsEnd: out.match(new RegExp(`${ESC}\\[1A\\r${ESC}\\[2K([0-9a-f]{8}) {2}\\d\\d:\\d\\d:\\d\\d {2}ssh {3}ops/web1 +ok`))[1],
    };
    assert.deepEqual(ids.ready, [' '.repeat(10), ' '.repeat(10)], 'READY rows have no id');
    assert.equal(ids.shopStart, ids.shopEnd);
    assert.equal(ids.opsStart, ids.opsEnd);
    assert.deepEqual([ids.shopStart, ids.opsStart], [sid(s), sid(o)]);
  } finally {
    proc.emit('SIGINT');
    assert.equal(await done$, 0);
  }
});

test('the callId is in the audit log and in `ksproxy log`, with no "id" key anywhere, and nothing that the agent gets carries it', async () => {
  const world = await worldOf();
  const proc = tty();
  const run = await begin(proc, world);
  const state = makeState(world.env, { followMs: 20, sessionMs: 40, waitMs: 300 });
  const changes = [];
  state.open((change) => changes.push(change));
  try {
    const first = await callTool('ssh_exec', { server: 'web1', command: 'uptime' }, world.env);
    assert.equal(first.isError, false);
    const refused = await callTool('ssh_exec', { server: 'web1', command: 'reboot' }, world.env);
    assert.equal(refused.isError, true);
    await waitFor(() => proc.stdout.text.includes(DOWN(1)), 8000, 'the result row');
    await showing(proc, 'DENIED');
    await waitFor(() => JSON.stringify([...state.picture(), ...changes]).includes('reboot'), 8000, 'the page lines');
    // What the agent gets.
    const listed = await callTool('list_targets', {}, world.env);
    for (const text of [first.text, refused.text, listed.text]) assert.doesNotMatch(text, /"id"|\bid:|STARTED|\u001b/);
    // The page.
    const page = JSON.stringify([...state.picture(), ...changes]);
    assert.doesNotMatch(page, /"id":/);
    assert.match(page, /"t":"log"/);
    // The audit log, the session file, `ksproxy log` and the md file for the agent.
    const entries = fs.readFileSync(world.auditLog, 'utf8').split('\n').filter(Boolean).map((line) => JSON.parse(line));
    assert.ok(entries.length >= 4);
    for (const entry of entries) assert.equal(Object.hasOwn(entry, 'id'), false, JSON.stringify(entry));
    // Every call that was decided has a callId, the refused one too; the agent never got it.
    const decided = entries.filter((entry) => entry.tool !== undefined);
    assert.ok(decided.some((entry) => entry.decision === 'refused'));
    for (const entry of decided) assert.match(entry.callId, /^[0-9a-f]{16}$/, JSON.stringify(entry));
    for (const text of [first.text, refused.text, listed.text]) {
      for (const { callId } of decided) assert.equal(text.includes(callId.slice(0, 8)), false);
      assert.doesNotMatch(text, /callId/);
    }
    const walk = (value) => (value !== null && typeof value === 'object'
      ? Object.entries(value).flatMap(([key, inner]) => [key, ...walk(inner)]) : []);
    const session = JSON.parse(fs.readFileSync(path.join(world.sessionDir, 'session.json'), 'utf8'));
    assert.equal(walk(session).includes('id'), false);
    assert.doesNotMatch(fs.readFileSync(path.join(world.sessionDir, 'AGENT.md'), 'utf8'), /STARTED/);
    const log = fakeProcess();
    assert.equal(await main(['log'], world.env, { process: log }), 0);
    const shown = log.stdout.text.split('\n').filter(Boolean);
    assert.ok(shown.length >= 2);
    for (const line of shown) assert.match(line, /^\d\d:\d\d:\d\d {2}\S/, line);
    const json = fakeProcess();
    assert.equal(await main(['log', '--json'], world.env, { process: json }), 0);
    for (const line of json.stdout.text.split('\n').filter(Boolean)) assert.equal(Object.hasOwn(JSON.parse(line), 'id'), false, line);
  } finally {
    state.close();
    await stopWith(run);
  }
});
