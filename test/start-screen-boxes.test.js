import test from 'node:test';
import assert from 'node:assert/strict';
import { rowBox, targetBox } from '../src/start/screen/boxes.js';
import { makeState } from '../src/start/screen/state.js';
import { screenLines, wrapText } from '../src/start/screen/view.js';
import {
  CONNECTION, FULL, MARK, targetsOf,
} from './web-fixtures.js';

const TS = '2026-01-02T03:04:05.000Z';
// A box shows the local time of TS.
const at = new Date(TS);
const TIME = [at.getHours(), at.getMinutes(), at.getSeconds()].map((n) => String(n).padStart(2, '0')).join(':');
const call = (extra = {}) => ({
  ts: TS, kind: 'ssh', target: 'web1', decision: 'allowed', callId: 'aaaaaaaaaaaaaaaa', command: 'uptime', ...extra,
});
const rowOf = (id, entry, extra = {}) => ({
  id, text: ` ${id} row`, project: null, entry, ...extra,
});
const EVIL = 'x\u001b[2Jy\u001b]0;title\u0007z\rw';
const EVIL_OUT = 'x\\u001b[2Jy\\u001b]0;title\\u0007z\\u000dw';
const itemOf = (kind, name) => targetsOf(FULL).find((item) => item.kind === kind && item.name === name);

test('rowBox: a finished call, with its status, exit code, duration, command, rule, review and sizes', () => {
  const box = rowBox(rowOf(7, call({
    exitCode: 0, durationMs: 1200, stdoutBytes: 10, stderrBytes: 0, ruleAt: 'allow[0]', rule: 'uptime', review: { reason: 'looks fine' },
  })));
  assert.deepEqual(box, {
    title: `aaaaaaaa  ${TIME}  ssh  web1`,
    lines: ['status: ok, exit 0, 1.2s', 'command: uptime', 'rule: allow[0]', 'review: looks fine', 'size: out 10B, err 0B'],
  });
});

test('rowBox: the rule text comes from ruleText; a rule without ruleAt shows as it is; the project shows with several', () => {
  const entry = call({
    exitCode: 0, durationMs: 50, ruleAt: 'allow[1]', rulesVersion: 3,
  });
  const seen = [];
  const box = rowBox(rowOf(1, entry), {
    several: true,
    ruleText: (...args) => {
      seen.push(args);
      return 'df *';
    },
  });
  assert.equal(box.title, `aaaaaaaa  ${TIME}  ssh  default/web1`);
  assert.ok(box.lines.includes('rule: allow[1] df *'));
  assert.equal(seen.length, 1);
  assert.equal(seen[0][1], 'web1');
  const named = rowBox(rowOf(2, call({ exitCode: 0, rule: 'uptime' }), { project: 'acme' }), { several: true });
  assert.equal(named.title, `aaaaaaaa  ${TIME}  ssh  acme/web1`);
  assert.ok(named.lines.includes('rule: uptime'));
});

test('rowBox: a STARTED row shows what it has so far: no exit, no duration, no sizes', () => {
  assert.deepEqual(rowBox(rowOf(8, call({ event: 'call_start', exitCode: 0 }))), {
    title: `aaaaaaaa  ${TIME}  ssh  web1`, lines: ['status: STARTED', 'command: uptime'],
  });
});

test('rowBox: a refused call shows DENIED and its reason, never an exit code', () => {
  const box = rowBox(rowOf(9, call({ decision: 'refused', reason: 'blocked by rule rm *', command: 'rm -rf /srv' })));
  assert.deepEqual(box.lines, ['status: DENIED', 'command: rm -rf /srv', 'reason: blocked by rule rm *']);
});

test('rowBox: a review reason, or approved when there is none; a plain value is not a review', () => {
  assert.ok(rowOf(1, call({ exitCode: 0, review: { reason: 'checked' } })) && rowBox(rowOf(1, call({ exitCode: 0, review: { reason: 'checked' } }))).lines.includes('review: checked'));
  assert.ok(rowBox(rowOf(2, call({ exitCode: 0, review: {} }))).lines.includes('review: approved'));
  assert.ok(rowBox(rowOf(3, call({ exitCode: 0, review: null }))).lines.every((line) => !line.startsWith('review')));
  assert.ok(rowBox(rowOf(4, call({ exitCode: 0, review: 'x' }))).lines.every((line) => !line.startsWith('review')));
});

test('rowBox: an exit code that is not 0 is shown with the status; no exit code gives none; sizes of one stream only', () => {
  const failed = rowBox(rowOf(1, call({ exitCode: 2, stderrBytes: 5 })));
  assert.deepEqual(failed.lines.filter((line) => /^(status|size)/.test(line)), ['status: exit 2', 'size: err 5B']);
  const none = rowBox(rowOf(2, call({ exitCode: null, stdoutBytes: 'many' })));
  assert.deepEqual(none.lines, ['status: exit ?', 'command: uptime']);
  const first = rowBox(rowOf(3, call({ exitCode: 0, stdoutBytes: 7 })));
  assert.ok(first.lines.includes('size: out 7B'));
  assert.ok(first.lines.some((line) => line.startsWith('status: ok')));
  const empty = rowBox(rowOf(4, call({ exitCode: 0, stdoutBytes: 0 })));
  assert.ok(empty.lines.includes('size: out 0B'), 'a stream that gave nothing still has its size');
});

test('rowBox: an event without a call (a log line that is no call) shows its whole text', () => {
  const box = rowBox(rowOf(10, { ts: TS, event: 'session_start' }, { text: ' session started, all of it   ' }));
  assert.deepEqual(box, { title: `${TIME}  --  session`, lines: ['session started, all of it'] });
  const target = rowBox(rowOf(11, {
    ts: TS, event: 'target_down', kind: 'ssh', target: 'web1', message: 'connection lost',
  }, { text: ' web1 is down: connection lost' }));
  assert.equal(target.title, `${TIME}  ssh  web1`);
  assert.deepEqual(target.lines, ['web1 is down: connection lost']);
});

test('rowBox: a line that a target said, and a row without an entry', () => {
  const said = rowBox({
    id: 12, text: ' hello from web1', project: null, said: { ts: TS, kind: 'ssh', target: 'web1', text: 'hello from web1' },
  });
  assert.deepEqual(said, { title: `${TIME}  ssh  web1`, lines: ['hello from web1'] });
  assert.deepEqual(rowBox({ id: 13, text: ' just text ', project: null }), { title: 'line', lines: ['just text'] });
  assert.deepEqual(rowBox({ id: 15, project: null }), { title: 'line', lines: [''] });
  // An event that has no line has no fields: the title is line.
  assert.deepEqual(rowBox(rowOf(14, { ts: TS, event: 'nothing_known' }, { text: ' ?' })), { title: 'line', lines: ['?'] });
});

test('rowBox: a text with escape codes never shows raw, not in the title, the command, the reason or the review', () => {
  const entries = [
    call({
      command: EVIL, target: `web1${EVIL}`, exitCode: 1, review: { reason: EVIL }, rule: EVIL, stdoutBytes: 1,
    }),
    call({ decision: 'refused', reason: EVIL, command: EVIL }),
    call({ event: 'call_start', command: EVIL }),
  ];
  for (const [i, entry] of entries.entries()) {
    const box = rowBox(rowOf(i, entry, { text: ` ${EVIL}` }));
    const all = [box.title, ...box.lines].join('\n');
    assert.doesNotMatch(all, /[\u001b\u0007\r]/, JSON.stringify(all));
  }
  const refused = rowBox(rowOf(1, entries[1]));
  assert.ok(refused.lines.includes(`reason: ${EVIL_OUT}`));
  assert.ok(refused.lines.includes(`command: ${EVIL_OUT}`));
  assert.ok(rowBox(rowOf(0, entries[0])).lines.includes(`review: ${EVIL_OUT}`));
  const said = rowBox({
    id: 5, text: EVIL, project: null, said: { ts: TS, kind: 'ssh', target: 'web1', text: EVIL },
  });
  assert.doesNotMatch([said.title, ...said.lines].join('\n'), /[\u001b\u0007\r]/);
  const plain = rowBox({ id: 6, text: ` ${EVIL} `, project: null });
  assert.deepEqual(plain.lines, [EVIL_OUT]);
  // The state cleans a row too; the box of a row that the state kept holds no raw code either.
  const api = makeState({ label: 'default' });
  api.addRow(rowOf(7, entries[0], { text: ` ${EVIL}` }));
  const kept = rowBox(api.rowOf(7));
  assert.doesNotMatch([kept.title, ...kept.lines].join('\n'), /[\u001b\u0007\r]/);
});

test('targetBox: the status, the reason, the description and what is allowed', () => {
  const box = targetBox({
    status: 'DOWN', reason: 'connection lost', description: 'web box', count: '3 allowed', kind: 'ssh', name: 'web1',
  }, null);
  assert.deepEqual(box, {
    title: 'ssh  web1', lines: ['status: DOWN', 'reason: connection lost', 'description: web box', 'allowed: 3 allowed'],
  });
  assert.deepEqual(targetBox({
    status: undefined, reason: '', description: '', count: '', kind: 'ssh', name: 'web1',
  }, null).lines, ['status: not opened']);
});

test('targetBox: the fields of the web page and the allow and block rules of a known target', () => {
  const state = makeState({ label: 'default' });
  state.setTargets([{ target: 'web1', kind: 'ssh', description: 'web box' }]);
  state.applyEntry({ event: 'target_up', target: 'web1', count: '2 allowed' }, null);
  const box = targetBox(state.s.targets[0], itemOf('ssh', 'web1'));
  assert.deepEqual(box.lines, [
    'status: UP', 'description: web box', 'allowed: 2 allowed', 'maxOutputKiB: 2048',
    '', 'allow:', '  uptime', '  df -h', 'block:', '  rm *',
  ]);
  const any = targetsOf({ ssh: [{ name: 'web1', host: 'web1.example.com', allow: 'any' }] })[0];
  const free = targetBox({
    status: 'UP', reason: '', description: '', count: '', kind: 'ssh', name: 'web1',
  }, any);
  assert.deepEqual(free.lines, ['status: UP', '', 'allow:', '  any', 'block:', '  none']);
  // The rules of an mcp target are whole texts, with their arguments.
  const mcp = targetBox({
    status: 'UP', reason: '', description: '', count: '', kind: 'mcp', name: 'jira',
  }, itemOf('mcp', 'jira'));
  assert.ok(mcp.lines.includes('  jira_add_comment {"issue_key":"regex(SHOP-[0-9]+)"}'));
  assert.ok(mcp.lines.includes('  jira_delete'));
});

test('targetBox: a target that is not valid shows its status and its fields as set, no rules', () => {
  const box = targetBox({
    status: 'SKIPPED', reason: 'no key', description: '', count: '', kind: 'ssh', name: 'web1',
  }, {
    kind: 'ssh', target: null, raw: { name: 'web1', host: 'web1.example.com', description: 'x', maxOutputKiB: 'bad' },
  });
  assert.deepEqual(box.lines, ['status: SKIPPED', 'reason: no key', 'maxOutputKiB: set']);
});

test('targetBox: no host, URL, user, token, command or connection of a target, whatever the kind', () => {
  const items = targetsOf(FULL);
  assert.ok(items.length > 14);
  for (const item of items) {
    const box = targetBox({
      status: 'UP', reason: '', description: '', count: '', kind: item.kind, name: item.name,
    }, item);
    const shown = [box.title, ...box.lines].join('\n');
    for (const value of [MARK, ...CONNECTION]) assert.ok(!shown.includes(value), `${item.kind} ${item.name}: ${value}`);
  }
  // A target with a url, a host and a token in its entry, as the file has it.
  const secret = {
    kind: 'http',
    target: targetsOf({
      http: [{
        name: 'api', baseUrl: 'https://web1.example.com/v1', auth: { headerName: 'X-Key', headerEnv: 'API_KEY' }, description: 'shop api',
      }],
    })[0].target,
    raw: {
      name: 'api', url: 'https://192.0.2.9:9200', host: 'db1.example.com', token: 'tok-1234', password: 'pw-1234',
    },
  };
  const box = targetBox({
    status: 'UP', reason: '', description: 'shop api', count: '', kind: 'http', name: 'api',
  }, secret);
  const shown = [box.title, ...box.lines].join('\n');
  for (const value of ['web1.example.com', '192.0.2.9', 'db1.example.com', 'tok-1234', 'pw-1234', 'https://']) {
    assert.ok(!shown.includes(value), value);
  }
});

test('targetBox: a text with escape codes never shows raw: name, kind, status, reason, description', () => {
  const box = targetBox({
    status: EVIL, reason: EVIL, description: EVIL, count: EVIL, kind: EVIL, name: EVIL,
  }, null);
  const shown = [box.title, ...box.lines].join('\n');
  assert.doesNotMatch(shown, /[\u001b\u0007\r]/);
  assert.ok(box.lines.includes(`reason: ${EVIL_OUT}`));
  assert.ok(box.lines.includes(`description: ${EVIL_OUT}`));
  // A target that the state kept: its texts are cleaned on the way in, so the box holds no raw code either.
  const api = makeState({ label: 'default' });
  api.setTargets([{ target: `web1${EVIL}`, kind: 'ssh', description: EVIL }]);
  api.applyEntry({ event: 'target_down', target: `web1${EVIL}`, message: EVIL }, null);
  const kept = targetBox(api.s.targets[0], null);
  assert.doesNotMatch([kept.title, ...kept.lines].join('\n'), /[\u001b\u0007\r]/);
});

test('rowBox: the row of a DOWN or UP line has the reason, the text that -v would print, also without it', () => {
  // The row as start writes it without -v: it ends after the word.
  const box = (entry, word) => rowBox(rowOf(2, { ts: TS, kind: 'mcp', target: 'docs', ...entry }, { text: `   ${TIME}  mcp   docs        ${word}` })).lines;
  assert.deepEqual(box({ event: 'target_down', message: 'the MCP server did not answer server/discover' }, 'DOWN'), [
    `${TIME}  mcp   docs        DOWN`, 'reason: the MCP server did not answer server/discover',
  ]);
  assert.deepEqual(box({ event: 'target_recovered', message: 'the MCP server answers again' }, 'UP'), [
    `${TIME}  mcp   docs        UP`, 'reason: the MCP server answers again',
  ]);
  assert.deepEqual(box({ event: 'target_up', description: 'The docs server', count: '2 of 3 tools' }, 'UP'), [
    `${TIME}  mcp   docs        UP`, 'reason: The docs server, 2 of 3 tools',
  ]);
  // A row that holds the reason, as start -v writes it, does not say it twice; a row that was cut in it does.
  const down = { ts: TS, event: 'target_down', kind: 'mcp', target: 'docs', message: 'no answer from the server' };
  assert.deepEqual(box(down, 'DOWN              no answer from the server'), [`${TIME}  mcp   docs        DOWN              no answer from the server`]);
  assert.deepEqual(box(down, 'DOWN              no answer fr…'), [`${TIME}  mcp   docs        DOWN              no answer fr…`, 'reason: no answer from the server']);
  // Nothing behind the word, no line; a raw code never shows; any other state line has no such line.
  assert.deepEqual(box({ event: 'target_up' }, 'UP'), [`${TIME}  mcp   docs        UP`]);
  assert.deepEqual(box({ event: 'target_down', message: EVIL }, 'DOWN')[1], `reason: ${EVIL_OUT}`);
  assert.equal(box({ event: 'target_warn', message: 'slow' }, 'WARN  slow').length, 1);
});

test('the boxes on the screen: wrapped, drawn over the screen, no raw code in any line', async () => {
  const { boxOver } = await import('../src/start/screen/view.js');
  const api = makeState({ label: 'default' });
  api.setTargets([{ target: 'web1', kind: 'ssh', description: EVIL }]);
  api.addRow(rowOf(1, call({ command: EVIL, exitCode: 0 }), { text: ` ${EVIL}` }));
  const base = screenLines(api, { columns: 60, rows: 14 });
  const box = rowBox(api.rowOf(1));
  const lines = box.lines.flatMap((line) => wrapText(line, 50));
  const over = boxOver(base, { title: box.title, lines, scroll: 0 }, { columns: 60, rows: 14 });
  for (const line of over) assert.doesNotMatch(line.split('\u001b[7m').join('').split('\u001b[0m').join(''), /[\u001b\u0007\r]/);
  assert.ok(over.some((line) => line.includes('command: x\\u001b[2Jy')));
});
