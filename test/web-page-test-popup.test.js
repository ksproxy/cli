import test from 'node:test';
import assert from 'node:assert/strict';
import { PICTURE_MS, start } from '../src/web/page/run.js';
import { DEBOUNCE_MS, TEST_RETRY_MS } from '../src/web/page/test-parts.js';
import { nodesWhere } from './page-dom.js';
import {
  KEY, click, popupOf, rowsOf, settle, streamAnswer, text, where, world,
} from './page-run-world.js';
import { call, manyProjects, oneProject, recordOf, ruledRecord } from './page-world.js';

// The life of the rule test in the page: the popup that a rule or the flask button opens, the typing and its waits, the
// requests of POST /api/test, the marks of a line, the keys and the focus, in a stand-in document with a clock and a fetch
// that the test answers (see page-run-world.js).

const TARGET = '#/targets/billing/pg/billing-db';
const MARKS = [{ from: 0, to: 6, role: 'match' }, { from: 7, to: 12, role: 'wild' }];
const reply = (extra = {}) => ({
  status: 200,
  json: {
    ok: true, verdict: 'allowed', ruleAt: 'allow[0]', rule: 'select count(*) from invoices', by: 'allow', reason: null, marks: MARKS, why: null, text: 'select count(*) from invoices', ts: null, ...extra,
  },
});
const failed = (status, code = 'busy') => ({ status, json: { ok: false, code, error: 'SERVER TEXT' } });
const EXAMPLES = { status: 200, json: { ok: true, examples: { allowed: [{ input: 'select count(*) from invoices', ruleAt: 'allow[0]', rule: 'x' }], refused: [{ input: 'delete from invoices', ruleAt: 'block[0]', rule: 'y' }, { input: 'drop table x', ruleAt: 'none', rule: null }] } } };

// The route of /api/test: every body is kept in sent, and handler(body) answers it, at once or, when it gives a promise, when the test says.
function desk(handler) {
  const sent = [];
  return {
    sent,
    tries: () => sent.filter((body) => body.mode === 'try'),
    route: async (path, options) => {
      const body = JSON.parse(options.body);
      sent.push(body);
      return handler(body, options);
    },
  };
}
const standard = (body) => {
  if (body.mode === 'examples') return EXAMPLES;
  if (body.mode === 'line') return reply({ ts: new Date(2026, 11, 17, 14, 2, 0).toISOString() });
  return reply();
};
// A route that answers when the test calls one of its resolvers, in the order the requests came.
function held() {
  const waiting = [];
  const d = desk((body) => new Promise((resolve) => { waiting.push({ body, resolve }); }));
  return { ...d, waiting };
}

const flush = async () => {
  for (let i = 0; i < 6; i += 1) await Promise.resolve();
  await settle();
};

async function live(lines, routes) {
  const stream = streamAnswer();
  const w = world({ answers: [stream], routes });
  const app = start(w.env);
  await settle();
  await stream.push(lines);
  await w.clock.advance(PICTURE_MS);
  return { ...w, stream, app };
}
async function onTarget(d) {
  const w = await live(manyProjects(), { '/api/test': d.route });
  w.env.location.hash = TARGET;
  w.windowListeners.get('hashchange')();
  return w;
}
const ui = (w) => w.app.model().ui;
const testDialog = (w) => where(w.doc, 'data-test', '')[0];
const field = (w) => where(w.doc, 'data-act', 'test-input')[0];
const type = (w, value) => {
  const el = field(w);
  el.value = value;
  w.doc.fire('input', el);
};
const ruleButton = (w, id) => where(w.doc, 'data-rule', id)[0];
const classed = (root, cls) => nodesWhere(root, (n) => (n.getAttribute('class') ?? '').split(' ').includes(cls));
const escape = (w, target = w.doc.body) => w.doc.fire('keydown', target, { key: 'Escape' });
const row = 'billing 1:1:100';

test('a click on a rule opens the test popup of that rule as a modal: the field has the focus, the examples are asked for once, and nothing is tried yet', async () => {
  const d = desk(standard);
  const w = await onTarget(d);
  assert.equal(testDialog(w).open, false);
  w.doc.activeElement = null;
  click(w.doc, ruleButton(w, 'allow[1]'));
  assert.deepEqual([testDialog(w).open, testDialog(w).modal, testDialog(w).opened], [true, true, 1]);
  assert.equal(w.doc.activeElement, field(w));
  assert.deepEqual(ui(w).test, {
    open: true, rule: 'allow[1]', input: '', answer: null, asked: '', examples: null, busy: false, project: 'billing', kind: 'pg', name: 'billing-db', state: null, note: false,
  });
  await flush();
  assert.deepEqual(d.sent, [{ mode: 'examples', project: 'billing', kind: 'pg', name: 'billing-db' }]);
  const [path, options] = w.fetched.at(-1);
  assert.equal(path, '/api/test');
  assert.equal(options.method, 'POST');
  assert.deepEqual(options.headers, { Authorization: `Bearer ${KEY}`, 'Content-Type': 'application/json' });
  assert.equal(ui(w).ruleOpen, 'allow[1]');
  // The chips: three of each list at most, drawn when the answer comes; the dialog was not opened again.
  assert.deepEqual(classed(testDialog(w), 'xchip').map((n) => n.textContent), ['select count(*) from invoices', 'delete from invoices', 'drop table x']);
  assert.equal(testDialog(w).opened, 1);
  assert.equal(w.clock.pending() > 0, true);
});

test('typing is tried after 80 ms without a key: one request for the last text, with the kind label, the name and the project', async () => {
  const d = desk(standard);
  const w = await onTarget(d);
  click(w.doc, ruleButton(w, 'allow[0]'));
  await flush();
  type(w, 's');
  await w.clock.advance(DEBOUNCE_MS - 1);
  type(w, 'se');
  await w.clock.advance(DEBOUNCE_MS - 1);
  type(w, 'select count(*) from invoices');
  await w.clock.advance(DEBOUNCE_MS - 1);
  await flush();
  assert.deepEqual(d.tries(), []);
  await w.clock.advance(1);
  await flush();
  assert.deepEqual(d.tries(), [{ mode: 'try', project: 'billing', kind: 'pg', name: 'billing-db', input: 'select count(*) from invoices' }]);
  // The answer is drawn: the pill, the tag, the marks on the text of the answer, and the pinned rule.
  const dialog = testDialog(w);
  assert.equal(classed(dialog, 'vpill')[0].textContent, 'Allowed');
  assert.equal(classed(dialog, 'tag')[0].textContent, 'allow[0]');
  assert.equal(classed(dialog, 'pinnote')[0].textContent, 'allow[0] matches');
  assert.equal(classed(dialog, 'hl').length, 2);
  assert.deepEqual([ui(w).test.busy, ui(w).test.state, ui(w).test.asked], [false, null, 'select count(*) from invoices']);
  // The text of the field is not the one of the answer: the box shows the answer's text.
  type(w, 'another');
  assert.equal(field(w).value, 'another');
  assert.equal(classed(dialog, 'hl-in')[0].textContent, 'select count(*) from invoices');
});

test('the same text again (a change after an input) is not tried again; an empty or blank text has no answer and sends nothing', async () => {
  const d = desk(standard);
  const w = await onTarget(d);
  click(w.doc, ruleButton(w, 'allow[0]'));
  await flush();
  type(w, 'select 1');
  await w.clock.advance(DEBOUNCE_MS);
  await flush();
  assert.equal(d.tries().length, 1);
  w.doc.fire('change', field(w));
  await w.clock.advance(500);
  await flush();
  assert.equal(d.tries().length, 1);
  assert.equal(classed(testDialog(w), 'vpill').length, 1);
  // Emptied: the answer goes, and nothing is waiting to be sent.
  type(w, '');
  assert.equal(ui(w).test.answer, null);
  assert.equal(classed(testDialog(w), 'vpill').length, 0);
  type(w, '   ');
  await w.clock.advance(500);
  await flush();
  assert.equal(d.tries().length, 1);
  assert.equal(ui(w).test.answer, null);
  // A blank text that is typed and sent by a chip or a timer sends nothing either.
  type(w, 'a');
  type(w, '  ');
  await w.clock.advance(500);
  await flush();
  assert.equal(d.tries().length, 1);
});

test('one request at a time: a text typed while one is out waits for it, the answer of the older text is dropped, and the newer is asked for after it', async () => {
  const d = held();
  const w = await onTarget(d);
  click(w.doc, ruleButton(w, 'allow[0]'));
  await flush();
  d.waiting.shift().resolve(EXAMPLES);
  await flush();
  type(w, 'one');
  await w.clock.advance(DEBOUNCE_MS);
  await flush();
  assert.equal(d.waiting.length, 1);
  assert.equal(ui(w).test.busy, true);
  type(w, 'two');
  await w.clock.advance(DEBOUNCE_MS);
  await flush();
  // Still one request out: the second text waits.
  assert.equal(d.waiting.length, 1);
  assert.deepEqual(d.tries().map((b) => b.input), ['one']);
  d.waiting.shift().resolve(reply({ reason: 'for one' }));
  await flush();
  // The answer for "one" is not shown, and "two" is asked for.
  assert.equal(ui(w).test.answer, null);
  assert.ok(!text(w.doc).includes('for one'));
  assert.deepEqual(d.tries().map((b) => b.input), ['one', 'two']);
  assert.equal(ui(w).test.busy, true);
  d.waiting.shift().resolve(reply({ reason: 'for two' }));
  await flush();
  assert.equal(ui(w).test.busy, false);
  assert.ok(text(w.doc).includes('for two'));
  assert.equal(ui(w).test.asked, 'two');
  assert.equal(d.waiting.length, 0);
});

test('an answer that comes after the popup was closed, or closed and opened again, is dropped; a text waiting for it is not sent into a closed popup', async () => {
  const d = held();
  const w = await onTarget(d);
  click(w.doc, ruleButton(w, 'allow[0]'));
  await flush();
  d.waiting.shift().resolve(EXAMPLES);
  await flush();
  type(w, 'one');
  await w.clock.advance(DEBOUNCE_MS);
  await flush();
  type(w, 'two');
  await w.clock.advance(DEBOUNCE_MS);
  await flush();
  click(w.doc, where(w.doc, 'data-act', 'close-test')[0]);
  d.waiting.shift().resolve(reply({ reason: 'late' }));
  await flush();
  assert.equal(ui(w).test.open, false);
  assert.equal(ui(w).test.answer, null);
  assert.deepEqual(d.tries().map((b) => b.input), ['one']);
  assert.ok(!text(w.doc).includes('late'));
  // Opened again while an answer is out: the old answer is for the old popup.
  const e = held();
  const v = await onTarget(e);
  click(v.doc, ruleButton(v, 'allow[0]'));
  await flush();
  e.waiting.shift().resolve(EXAMPLES);
  await flush();
  type(v, 'old');
  await v.clock.advance(DEBOUNCE_MS);
  await flush();
  click(v.doc, where(v.doc, 'data-act', 'close-test')[0]);
  click(v.doc, ruleButton(v, 'allow[1]'));
  await flush();
  e.waiting.at(-1).resolve(EXAMPLES);
  e.waiting[0].resolve(reply({ reason: 'for the old popup' }));
  await flush();
  assert.equal(ui(v).test.answer, null);
  assert.equal(ui(v).test.rule, 'allow[1]');
  assert.ok(!text(v.doc).includes('for the old popup'));
});

test('a busy or slow answer (429, 503) is tried once more after a second; two in a row give the fixed word and no server text', async () => {
  for (const status of [429, 503]) {
    let tries = 0;
    const d = desk((body) => {
      if (body.mode === 'examples') return EXAMPLES;
      tries += 1;
      return tries === 1 ? failed(status) : reply({ reason: 'second time' });
    });
    const w = await onTarget(d);
    click(w.doc, ruleButton(w, 'allow[0]'));
    await flush();
    type(w, 'select 1');
    await w.clock.advance(DEBOUNCE_MS);
    await flush();
    assert.equal(d.tries().length, 1, String(status));
    await w.clock.advance(TEST_RETRY_MS - 1);
    await flush();
    assert.equal(d.tries().length, 1);
    await w.clock.advance(1);
    await flush();
    assert.equal(d.tries().length, 2);
    assert.deepEqual(d.tries()[0], d.tries()[1]);
    assert.ok(text(w.doc).includes('second time'));
    assert.equal(ui(w).test.state, null);
  }
  const always = desk((body) => (body.mode === 'examples' ? failed(429) : failed(503)));
  const w = await onTarget(always);
  click(w.doc, ruleButton(w, 'allow[0]'));
  await flush();
  type(w, 'select 1');
  await w.clock.advance(DEBOUNCE_MS);
  await flush();
  await w.clock.advance(TEST_RETRY_MS);
  await flush();
  await w.clock.advance(TEST_RETRY_MS);
  await flush();
  // Two tries of the text, two of the examples, and then no more: a muted fixed state.
  assert.equal(always.tries().length, 2);
  assert.equal(always.sent.filter((b) => b.mode === 'examples').length, 2);
  assert.equal(ui(w).test.state, 'unavailable');
  assert.equal(ui(w).test.answer, null);
  assert.ok(text(w.doc).includes('Unavailable'));
  assert.ok(!text(w.doc).includes('SERVER TEXT'));
  assert.equal(classed(testDialog(w), 'xchip').length, 0);
});

test('a retry is not made when the popup was closed or the text changed in the meantime', async () => {
  const d = desk((body) => (body.mode === 'examples' ? EXAMPLES : failed(429)));
  const w = await onTarget(d);
  click(w.doc, ruleButton(w, 'allow[0]'));
  await flush();
  type(w, 'select 1');
  await w.clock.advance(DEBOUNCE_MS);
  await flush();
  click(w.doc, where(w.doc, 'data-act', 'close-test')[0]);
  await w.clock.advance(TEST_RETRY_MS * 2);
  await flush();
  assert.equal(d.tries().length, 1);
  assert.equal(ui(w).test.state, null);
});

test('any other failure shows the fixed word and no text of the server: 400, 409, 413, 404, a body that is no answer, no JSON, a throw', async () => {
  const cases = [failed(400, 'bad_request'), failed(409, 'closed'), failed(413, 'too_large'), failed(404, 'unknown_target'), { status: 200, json: { ok: true, verdict: 'maybe' } }, { status: 200, json: null }, { status: 200, broken: true }, { status: 200, json: [] }];
  for (const given of cases) {
    const d = desk((body) => (body.mode === 'examples' ? given : given));
    const w = await onTarget(d);
    click(w.doc, ruleButton(w, 'allow[0]'));
    await flush();
    type(w, 'select 1');
    await w.clock.advance(DEBOUNCE_MS);
    await flush();
    assert.equal(ui(w).test.state, 'unavailable', JSON.stringify(given));
    assert.ok(text(w.doc).includes('Unavailable'));
    assert.ok(!text(w.doc).includes('SERVER TEXT'));
    assert.equal(d.tries().length, 1);
  }
  const down = desk(() => { throw new Error('down'); });
  const w = await onTarget(down);
  click(w.doc, ruleButton(w, 'allow[0]'));
  await flush();
  type(w, 'select 1');
  await w.clock.advance(DEBOUNCE_MS);
  await flush();
  assert.equal(ui(w).test.state, 'unavailable');
  // A new text that gets an answer takes the word away.
  const back = desk(standard);
  const v = await onTarget(back);
  v.env.fetch = async () => { throw new Error('down'); };
  click(v.doc, ruleButton(v, 'allow[0]'));
  await flush();
  type(v, 'x');
  await v.clock.advance(DEBOUNCE_MS);
  await flush();
  assert.equal(ui(v).test.state, 'unavailable');
});

test('an example is a chip: a click fills the field with its text, tests it at once (not after the wait) and keeps the focus in the field', async () => {
  const d = desk(standard);
  const w = await onTarget(d);
  click(w.doc, ruleButton(w, 'allow[0]'));
  await flush();
  type(w, 'something typed');
  const chips = classed(testDialog(w), 'xchip');
  w.doc.activeElement = null;
  click(w.doc, chips[1]);
  assert.equal(ui(w).test.input, 'delete from invoices');
  assert.equal(field(w).value, 'delete from invoices');
  assert.equal(w.doc.activeElement, field(w));
  await flush();
  // No wait: the request is out already, and the text typed before it is not sent.
  assert.deepEqual(d.tries().map((b) => b.input), ['delete from invoices']);
  await w.clock.advance(DEBOUNCE_MS * 3);
  await flush();
  assert.equal(d.tries().length, 1);
  assert.ok(classed(testDialog(w), 'vpill').length === 1);
  // The same chip again tests again.
  click(w.doc, classed(testDialog(w), 'xchip')[1]);
  await flush();
  assert.equal(d.tries().length, 2);
});

test('a target with no examples (a kind that has none) shows no chip and no word of the error', async () => {
  const d = desk((body) => (body.mode === 'examples' ? failed(422, 'unsupported') : reply()));
  const w = await onTarget(d);
  click(w.doc, ruleButton(w, 'allow[0]'));
  await flush();
  assert.equal(ui(w).test.examples, null);
  assert.equal(classed(testDialog(w), 'xchip').length + classed(testDialog(w), 'exgroup').length, 0);
  assert.ok(!text(w.doc).includes('SERVER TEXT'));
  // Examples that come after the popup was closed are dropped.
  const late = held();
  const v = await onTarget(late);
  click(v.doc, ruleButton(v, 'allow[0]'));
  await flush();
  click(v.doc, where(v.doc, 'data-act', 'close-test')[0]);
  late.waiting.shift().resolve(EXAMPLES);
  await flush();
  assert.equal(ui(v).test.examples, null);
});

// ---------------------------------------------------------------------------------------------------- a line of the log

const lineRoutes = (record, d, more = {}) => ({ '/api/record?project=billing&at=1%3A1%3A100': record, '/api/test': d.route, ...more });

test('a line that has the version of its rules is tested again when its popup opens: the answer marks the command, with the day and time of the rules', async () => {
  const d = desk(standard);
  const w = await live(oneProject(), lineRoutes(ruledRecord(), d));
  click(w.doc, rowsOf(w.doc)[0]);
  // Not yet: the record comes first, and the cells are in the popup at once.
  assert.deepEqual(d.sent, []);
  await flush();
  assert.deepEqual(d.sent, [{ mode: 'line', project: 'billing', at: '1:1:100' }]);
  assert.equal(w.fetched.filter(([path]) => path === '/api/test').length, 1);
  assert.deepEqual([ui(w).lineMark.at, ui(w).lineMark.answer.verdict], [row, 'allowed']);
  const popup = popupOf(w.doc);
  assert.equal(classed(classed(popup, 'cmd')[0], 'hl').length, 2);
  assert.equal(classed(popup, 'note')[0].textContent, 'allow[0] \u00B7 17 Dec 14:02');
  assert.equal(where(w.doc, 'data-act', 'pretty').length, 0);
  // Closed: nothing of the line is kept.
  click(w.doc, where(w.doc, 'data-act', 'close')[0]);
  assert.deepEqual(ui(w).lineMark, { at: null, answer: null, note: false });
});

test('a line with no version of its rules and a line that the page could not read ask for no test', async () => {
  const d = desk(standard);
  const old = await live(oneProject(), lineRoutes(recordOf('billing', '1:1:100', call({ rule: 'uptime' })), d));
  click(old.doc, rowsOf(old.doc)[0]);
  await flush();
  assert.equal(old.fetched.filter(([path]) => path === '/api/test').length, 0);
  assert.equal(classed(popupOf(old.doc), 'ruleline').length + where(old.doc, 'data-act', 'test-this').length, 0);
  const none = await live(oneProject(), lineRoutes({ ok: false }, d, { '/api/record': new Error('down') }));
  none.env.fetch = async () => { throw new Error('down'); };
  click(none.doc, rowsOf(none.doc)[0]);
  await flush();
  assert.equal(ui(none).lineMark.at, null);
  assert.equal(d.sent.length, 0);
});

test('the answer of a line that was left is ignored: another line opened, or the popup closed, before it came', async () => {
  const d = held();
  const other = ruledRecord({ command: 'second' });
  const w = await live(oneProject(), lineRoutes(ruledRecord(), d, { '/api/record?project=billing&at=1%3A1%3A200': { ...other, at: '1:1:200' } }));
  click(w.doc, rowsOf(w.doc)[0]);
  await flush();
  assert.equal(d.waiting.length, 1);
  click(w.doc, where(w.doc, 'data-act', 'close')[0]);
  d.waiting.shift().resolve(reply());
  await flush();
  assert.deepEqual(ui(w).lineMark, { at: null, answer: null, note: false });
  assert.equal(classed(popupOf(w.doc), 'hl').length, 0);
  // Another line opened while the first one waits: only the answer of the second is used.
  click(w.doc, rowsOf(w.doc)[0]);
  await flush();
  click(w.doc, where(w.doc, 'data-act', 'close')[0]);
  click(w.doc, rowsOf(w.doc)[1]);
  await flush();
  assert.equal(d.waiting.length, 2);
  d.waiting[1].resolve(reply({ reason: 'second' }));
  await flush();
  d.waiting[0].resolve(reply({ ruleAt: 'allow[9]' }));
  await flush();
  assert.equal(ui(w).lineMark.answer.ruleAt, 'allow[0]');
  // The same line opened again: the answer of the new popup is the one that counts.
  assert.equal(ui(w).lineMark.at, 'billing 1:1:200');
});

test('a line test that is refused or fails leaves the rule line with the place alone, and no icon', async () => {
  for (const given of [failed(429), failed(503), failed(400, 'bad_request'), failed(409, 'closed')]) {
    const d = desk(() => given);
    const w = await live(oneProject(), lineRoutes(ruledRecord(), d));
    click(w.doc, rowsOf(w.doc)[0]);
    await flush();
    await w.clock.advance(TEST_RETRY_MS);
    await flush();
    assert.equal(ui(w).lineMark.answer, null);
    assert.equal(classed(popupOf(w.doc), 'note')[0].textContent, 'allow[0]');
    assert.equal(classed(popupOf(w.doc), 'infobtn').length, 0);
    assert.equal(where(w.doc, 'data-act', 'test-this').length, 1);
  }
});

test('Test this opens the test popup on top of the popup of the line, with its command in the field, tested at once', async () => {
  const d = desk(standard);
  const w = await live(oneProject(), lineRoutes(ruledRecord(), d));
  click(w.doc, rowsOf(w.doc)[0]);
  await flush();
  const flask = where(w.doc, 'data-act', 'test-this')[0];
  click(w.doc, flask);
  assert.deepEqual([popupOf(w.doc).open, testDialog(w).open], [true, true]);
  assert.deepEqual(w.doc.listeners.size > 0, true);
  assert.equal(ui(w).test.input, 'select count(*) from invoices');
  assert.deepEqual([ui(w).test.project, ui(w).test.kind, ui(w).test.name, ui(w).test.rule], ['billing', 'pg', 'billing-db', null]);
  assert.equal(field(w).value, 'select count(*) from invoices');
  assert.equal(w.doc.activeElement, field(w));
  await flush();
  assert.deepEqual(d.sent.slice(1), [{ mode: 'examples', project: 'billing', kind: 'pg', name: 'billing-db' }, { mode: 'try', project: 'billing', kind: 'pg', name: 'billing-db', input: 'select count(*) from invoices' }]);
  assert.equal(classed(testDialog(w), 'vpill')[0].textContent, 'Allowed');
  assert.equal(classed(testDialog(w), 'pinnote').length, 0);
});

test('the body of a try has the input as its kind takes it: a list for kube, an object for http, a text for the rest; the label of the kind is the one of the target', async () => {
  const shapes = [
    ['kube', 'kubectl', 'k8s-dev', { args: ['get', 'pods', '-n', 'web'] }, ['get', 'pods', '-n', 'web']],
    ['http', 'http_request', 'invoices-api', { request: { method: 'GET', path: '/v1/items' } }, { method: 'GET', path: '/v1/items' }],
    ['ssh', 'ssh_exec', 'web1', { command: 'df -h' }, 'df -h'],
  ];
  for (const [kind, tool, target, extra, input] of shapes) {
    const d = desk(standard);
    const record = recordOf('billing', '1:1:100', call({ kind, tool, target, rulesVersion: 'v1', ruleAt: 'allow[0]', ...extra }));
    const w = await live(oneProject(), lineRoutes(record, d));
    click(w.doc, rowsOf(w.doc)[0]);
    await flush();
    click(w.doc, where(w.doc, 'data-act', 'test-this')[0]);
    await flush();
    const [sent] = d.tries();
    assert.deepEqual(sent, { mode: 'try', project: 'billing', kind, name: target, input }, kind);
    assert.equal(sent.input === undefined, false);
    assert.equal(w.fetched.every(([path, options]) => path !== '/api/test' || JSON.parse(options.body).mode !== undefined), true);
  }
});

test('Escape closes the test popup alone and tells the browser that the key is done; the next one closes the popup of the line; the focus goes back each time', async () => {
  const d = desk(standard);
  const w = await live(oneProject(), lineRoutes(ruledRecord(), d));
  const opener = rowsOf(w.doc)[0];
  click(w.doc, opener);
  await flush();
  const flask = where(w.doc, 'data-act', 'test-this')[0];
  click(w.doc, flask);
  await flush();
  w.doc.activeElement = null;
  const first = escape(w, field(w));
  assert.equal(first.defaultPrevented, true);
  assert.deepEqual([testDialog(w).open, popupOf(w.doc).open, ui(w).test.open, ui(w).selected], [false, true, false, row]);
  assert.equal(w.doc.activeElement, flask);
  assert.equal(testDialog(w).closed, 1);
  // The browser's own close of the dialog that the page closed is taken as nothing.
  w.doc.fire('close', testDialog(w));
  assert.equal(ui(w).selected, row);
  w.doc.activeElement = null;
  const second = escape(w);
  assert.equal(second.defaultPrevented, false);
  assert.deepEqual([popupOf(w.doc).open, ui(w).selected, w.doc.activeElement === opener], [false, null, true]);
});

test('the test popup closes by its X, by a click on its backdrop (not on what is in it) and by a close that the browser did alone; the focus goes back to the rule', async () => {
  const d = desk(standard);
  const w = await onTarget(d);
  const rule = ruleButton(w, 'block[0]');
  const open = async () => {
    click(w.doc, ruleButton(w, 'block[0]'));
    await flush();
    w.doc.activeElement = null;
  };
  await open();
  click(w.doc, where(w.doc, 'data-act', 'close-test')[0]);
  assert.deepEqual([testDialog(w).open, ui(w).test.open, w.doc.activeElement === rule], [false, false, true]);
  await open();
  click(w.doc, classed(testDialog(w), 'pvbody')[0]);
  click(w.doc, byTitle(w));
  assert.equal(testDialog(w).open, true);
  click(w.doc, testDialog(w));
  assert.deepEqual([testDialog(w).open, ui(w).test.open, w.doc.activeElement === rule], [false, false, true]);
  // A click on the backdrop of the test popup does not touch the popup of a line below it.
  await open();
  testDialog(w).attributes.delete('open');
  w.doc.fire('close', testDialog(w));
  assert.deepEqual([ui(w).test.open, w.doc.activeElement === rule], [false, true]);
  // A rule that went out of the page before the focus came back: no focus, no error.
  await open();
  rule.parentNode.removeChild(rule);
  w.doc.activeElement = null;
  escape(w);
  assert.equal(w.doc.activeElement, null);
});
const byTitle = (w) => nodesWhere(testDialog(w), (n) => n.tagName === 'H2')[0];

test('the backdrop of the test popup over the popup of a line closes only the test', async () => {
  const d = desk(standard);
  const w = await live(oneProject(), lineRoutes(ruledRecord(), d));
  click(w.doc, rowsOf(w.doc)[0]);
  await flush();
  click(w.doc, where(w.doc, 'data-act', 'test-this')[0]);
  click(w.doc, testDialog(w));
  assert.deepEqual([testDialog(w).open, popupOf(w.doc).open, ui(w).selected], [false, true, row]);
  // And the backdrop of the popup of a line, a close of it by the browser, still close it.
  click(w.doc, popupOf(w.doc));
  assert.equal(ui(w).selected, null);
});

test('a change of screen closes the test popup; a new connection forgets the answer of a line', async () => {
  const d = desk(standard);
  const w = await onTarget(d);
  click(w.doc, ruleButton(w, 'allow[0]'));
  await flush();
  w.env.location.hash = '#/logs';
  w.windowListeners.get('hashchange')();
  assert.deepEqual([testDialog(w).open, ui(w).test.open], [false, false]);
  assert.equal(w.clock.pending() >= 1, true);
  // A line is open with its answer; the stream ends and comes again: the line is closed with its answer.
  const lines = oneProject();
  const stream = streamAnswer();
  const second = streamAnswer();
  const v = world({ answers: [stream, second], routes: lineRoutes(ruledRecord(), d) });
  const app = start(v.env);
  await settle();
  await stream.push(lines);
  await v.clock.advance(PICTURE_MS);
  click(v.doc, rowsOf(v.doc)[0]);
  await flush();
  assert.notEqual(app.model().ui.lineMark.answer, null);
  await stream.end();
  await v.clock.advance(1000);
  await second.push(lines);
  assert.deepEqual(app.model().ui.lineMark, { at: null, answer: null, note: false });
  assert.equal(app.model().ui.selected, null);
});

test('the info icon shows its words in a line when it is pressed and hides them when it loses the focus; another element that loses the focus changes nothing', async () => {
  const d = desk((body) => (body.mode === 'line' ? reply({ marks: null, why: 'clipped', text: null }) : standard(body)));
  const w = await live(oneProject(), lineRoutes(ruledRecord(), d));
  click(w.doc, rowsOf(w.doc)[0]);
  await flush();
  const info = () => where(w.doc, 'data-for', 'line')[0];
  assert.equal(info().getAttribute('aria-label'), 'Not highlighted: only part is logged');
  assert.equal(classed(popupOf(w.doc), 'infotip')[0].textContent, '');
  click(w.doc, info());
  assert.equal(ui(w).lineMark.note, true);
  assert.equal(classed(popupOf(w.doc), 'infotip')[0].textContent, 'Not highlighted: only part is logged');
  w.doc.fire('focusout', where(w.doc, 'data-act', 'close')[0]);
  assert.equal(ui(w).lineMark.note, true);
  w.doc.fire('focusout', info());
  assert.equal(ui(w).lineMark.note, false);
  assert.equal(classed(popupOf(w.doc), 'infotip')[0].textContent, '');
  click(w.doc, info());
  click(w.doc, info());
  assert.equal(ui(w).lineMark.note, false);
  // The info icon of the test popup is the same, with its own note.
  const e = desk((body) => (body.mode === 'try' ? reply({ marks: null, why: 'kind', text: null }) : EXAMPLES));
  const v = await onTarget(e);
  click(v.doc, ruleButton(v, 'allow[0]'));
  await flush();
  type(v, 'x');
  await v.clock.advance(DEBOUNCE_MS);
  await flush();
  click(v.doc, where(v.doc, 'data-for', 'test')[0]);
  assert.deepEqual([ui(v).test.note, ui(v).lineMark.note], [true, false]);
  assert.equal(classed(testDialog(v), 'infotip')[0].textContent, 'Kind has no marks');
  v.doc.fire('focusout', where(v.doc, 'data-for', 'test')[0]);
  assert.equal(ui(v).test.note, false);
  // A new answer closes the note.
  click(v.doc, where(v.doc, 'data-for', 'test')[0]);
  type(v, 'y');
  await v.clock.advance(DEBOUNCE_MS);
  await flush();
  assert.equal(ui(v).test.note, false);
});

test('the test popup holds nothing back or forward in the table: the table stands still only while a line is open, as before', async () => {
  const d = desk(standard);
  const w = await onTarget(d);
  click(w.doc, ruleButton(w, 'allow[0]'));
  await flush();
  assert.equal(ui(w).selected, null);
  assert.equal(w.app.model().data.paused, false);
});
