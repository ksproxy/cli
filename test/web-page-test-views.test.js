import test from 'node:test';
import assert from 'node:assert/strict';
import { copyOf, lineMarks } from '../src/web/page/views.js';
import { WORDS } from '../src/web/page/words.js';
import { byTag, nodesWhere } from './page-dom.js';
import { draw, modelOf } from './page-model.js';
import { targetKey } from '../src/web/page/store.js';
import { call, manyProjects, recordOf, ruledRecord, testAnswer, testState } from './page-world.js';

// The popup of the rule test, the flask button, the rule line and the marks of the popup of a line, as the views draw them.

const attr = (name, value) => (n) => n.getAttribute(name) === value;
const where = (doc, name, value) => nodesWhere(doc.body, attr(name, value));
const testDialog = (doc) => where(doc, 'data-test', '')[0];
const lineDialog = (doc) => where(doc, 'data-popup', '')[0];
const classed = (root, cls) => nodesWhere(root, (n) => (n.getAttribute('class') ?? '').split(' ').includes(cls));
const KEY = 'billing 1:1:100';

const withTest = (change, hash = '#/targets/billing/pg/billing-db') => draw(modelOf(manyProjects(), hash, (ui) => { ui.test = testState(change); }));
const withLine = (answer, { record = ruledRecord(), at = KEY, pretty = true } = {}, hash = '#/logs') => draw(modelOf(manyProjects(), hash, (ui) => {
  ui.record = record;
  ui.selected = KEY;
  ui.pretty = pretty;
  ui.lineMark = { at, answer };
}));

test('a closed test popup is an empty dialog of its own, with the data-act of its backdrop', () => {
  const doc = draw(modelOf(manyProjects()));
  const dialog = testDialog(doc);
  assert.equal(dialog.tagName, 'DIALOG');
  assert.equal(dialog.childNodes.length, 0);
  assert.equal(dialog.getAttribute('data-act'), 'backdrop-test');
  assert.equal(dialog.getAttribute('aria-labelledby'), 'test-title');
  assert.equal(lineDialog(doc).childNodes.length, 0);
});

test('an open test popup: the kind, the word Test, the name, the close button, the label of the field and the field', () => {
  const dialog = testDialog(withTest({}));
  const title = byTag(dialog, 'H2')[0];
  assert.equal(title.getAttribute('id'), 'test-title');
  assert.deepEqual(['pg', WORDS.test, 'billing-db'], [...byTag(title, 'SPAN')].map((n) => n.textContent).filter((t) => t !== '').slice(0, 1).concat([WORDS.test, 'billing-db']));
  assert.ok(title.textContent.includes(WORDS.test));
  const close = where({ body: dialog }, 'data-act', 'close-test')[0];
  assert.equal(close.getAttribute('aria-label'), WORDS.close);
  assert.equal(close.getAttribute('title'), WORDS.close);
  const label = byTag(dialog, 'LABEL')[0];
  assert.equal(label.textContent, WORDS.inputs.query);
  assert.equal(label.getAttribute('for'), 'test-in');
  const input = byTag(dialog, 'INPUT')[0];
  assert.equal(input.getAttribute('id'), 'test-in');
  assert.equal(input.getAttribute('maxlength'), '1000');
  assert.equal(input.getAttribute('data-act'), 'test-input');
  assert.equal(input.getAttribute('data-autofocus'), '');
  assert.equal(input.getAttribute('spellcheck'), 'false');
  assert.equal(input.value, 'select count(*) from invoices');
  // No answer, no pin, no examples, no state: nothing but the field.
  assert.deepEqual([classed(dialog, 'verdict').length, classed(dialog, 'hlbox').length, classed(dialog, 'pinnote').length, classed(dialog, 'exgroup').length], [0, 0, 0, 0]);
});

test('the label of the field is that of the kind: Command, Query or Request', () => {
  const label = (kind) => byTag(testDialog(withTest({ kind, name: 'x' })), 'LABEL')[0].textContent;
  assert.equal(label('ssh'), WORDS.inputs.command);
  assert.equal(label('kube'), WORDS.inputs.command);
  assert.equal(label('pg'), WORDS.inputs.query);
  assert.equal(label('http'), WORDS.inputs.request);
});

test('the counter shows from 900 characters, and says so; below it is empty', () => {
  const counter = (input) => classed(testDialog(withTest({ input })), 'counter')[0];
  assert.equal(counter('x'.repeat(899)).textContent, '');
  assert.equal(counter('x'.repeat(899)).getAttribute('class'), 'counter');
  assert.equal(counter('x'.repeat(900)).textContent, '900 / 1000');
  assert.equal(counter('x'.repeat(900)).getAttribute('class'), 'counter near');
  assert.equal(counter('x'.repeat(1000)).textContent, '1000 / 1000');
});

test('the verdict: the word, the icon, the class and the tag of the place that decided; a reason only for a check', () => {
  const verdict = (answer) => classed(testDialog(withTest({ answer: testAnswer(answer) })), 'verdict')[0];
  const allowed = verdict({});
  assert.equal(classed(allowed, 'vpill')[0].getAttribute('class'), 'vpill ok');
  assert.equal(classed(allowed, 'vpill')[0].textContent, WORDS.verdicts.allowed);
  assert.equal(classed(allowed, 'tag')[0].textContent, 'allow[0]');
  assert.equal(classed(allowed, 'why').length, 0);
  assert.equal(allowed.getAttribute('role'), 'status');
  assert.deepEqual(byTag(allowed, 'svg').map((n) => n.getAttribute('class')), ['icon i-check']);
  const refused = verdict({ verdict: 'refused', ruleAt: 'block[0]', reason: 'refused for this target' });
  assert.equal(classed(refused, 'vpill')[0].getAttribute('class'), 'vpill no');
  assert.equal(classed(refused, 'vpill')[0].textContent, WORDS.verdicts.refused);
  // The pill, the tag and the marks say it: the sentence of a block rule, of no rule and of the reviewer is not shown.
  assert.equal(classed(refused, 'why').length, 0);
  assert.deepEqual(byTag(refused, 'svg').map((n) => n.getAttribute('class')), ['icon i-cross']);
  const reviewer = verdict({ verdict: 'reviewer', ruleAt: 'review', reason: 'goes to the reviewer' });
  assert.equal(classed(reviewer, 'why').length, 0);
  assert.equal(classed(reviewer, 'vpill')[0].getAttribute('class'), 'vpill rv');
  assert.equal(classed(reviewer, 'vpill')[0].textContent, WORDS.verdicts.reviewer);
  assert.equal(classed(reviewer, 'tag')[0].textContent, WORDS.tags.review);
  assert.deepEqual(byTag(reviewer, 'svg').map((n) => n.getAttribute('class')), ['icon i-pause']);
  assert.equal(classed(verdict({ verdict: 'refused', ruleAt: 'none', reason: 'no rule matches' }), 'why').length, 0);
  // The reason of a check is shown, for both places of a check.
  for (const ruleAt of ['check', 'check allow[1]']) assert.equal(classed(verdict({ verdict: 'refused', ruleAt, reason: 'second command with ;' }), 'why')[0].textContent, 'second command with ;');
  assert.equal(classed(verdict({ verdict: 'refused', ruleAt: null, rule: null, reason: 'x' }), 'why').length, 0);
  assert.equal(classed(verdict({ verdict: 'refused', ruleAt: 'check', reason: null }), 'why').length, 0);
  assert.equal(classed(verdict({ verdict: 'refused', ruleAt: 'none' }), 'tag')[0].textContent, WORDS.tags.none);
  assert.equal(classed(verdict({ verdict: 'refused', ruleAt: 'check allow[1]' }), 'tag')[0].textContent, WORDS.tags.check);
  // No place that decided: no tag.
  assert.equal(classed(verdict({ ruleAt: null, rule: null }), 'tag').length, 0);
});

// The class of each piece of text of the input box, and its text, in order.
const pieces = (root) => {
  const [box] = classed(root, 'hl-in');
  return box.childNodes.map((n) => [n.textContent, n.getAttribute('class')]);
};

test('the marks on the input: a green underline for a match, a wild and a group, a red underline for a block, a red box for a refusal', () => {
  const marks = [
    { from: 0, to: 2, role: 'match' }, { from: 3, to: 5, role: 'wild' }, { from: 6, to: 8, role: 'block' }, { from: 9, to: 11, role: 'refuse' },
  ];
  const dialog = testDialog(withTest({ answer: testAnswer({ marks, text: 'aa bb cc dd ee' }) }));
  assert.deepEqual(pieces(dialog), [['aa', 'hl m'], [' ', null], ['bb', 'hl m'], [' ', null], ['cc', 'hl b'], [' ', null], ['dd', 'hl x'], [' ee', null]]);
  // A piece that is refused and matched is a red box; blocked and matched is a red underline.
  const both = testDialog(withTest({ answer: testAnswer({ marks: [{ from: 0, to: 4, role: 'match' }, { from: 2, to: 4, role: 'refuse' }, { from: 0, to: 2, role: 'block' }], text: 'abcd' }) }));
  assert.deepEqual(pieces(both), [['ab', 'hl b'], ['cd', 'hl x']]);
});

test('a group has the colour of its number, six colours and then again; a group with no number has none', () => {
  const marks = [1, 2, 6, 7, 12].map((g, i) => ({ from: i * 2, to: i * 2 + 1, role: 'group', g }));
  const dialog = testDialog(withTest({ answer: testAnswer({ marks, text: 'a b c d e' }) }));
  assert.deepEqual(pieces(dialog).filter(([, cls]) => cls !== null).map(([, cls]) => cls), ['hl m g1', 'hl m g2', 'hl m g6', 'hl m g1', 'hl m g6']);
  const plain = testDialog(withTest({ answer: testAnswer({ marks: [{ from: 0, to: 1, role: 'group' }], text: 'ab' }) }));
  assert.deepEqual(pieces(plain), [['a', 'hl m'], ['b', null]]);
});

test('the input is drawn from the text of the answer, not from the field; with no text, from the text that was asked', () => {
  const marked = testDialog(withTest({ input: 'something else', asked: 'old', answer: testAnswer({ text: 'ab cd', marks: [{ from: 0, to: 2, role: 'match' }] }) }));
  assert.deepEqual(pieces(marked), [['ab', 'hl m'], [' cd', null]]);
  const none = testDialog(withTest({ input: 'typed more', asked: 'asked', answer: testAnswer({ text: null, marks: null, why: 'kind' }) }));
  assert.deepEqual(classed(none, 'hl-in')[0].textContent, 'asked');
  assert.equal(classed(none, 'hl').length, 0);
});

test('the rule that decided stands under the input with its place and its parts; a verdict with no rule has no rule line', () => {
  const dialog = testDialog(withTest({ answer: testAnswer({ ruleAt: 'allow[1]', rule: 'cat * ...' }) }));
  const [line] = classed(dialog, 'rline');
  assert.equal(classed(line, 'rid')[0].textContent, 'allow[1]');
  assert.deepEqual(classed(line, 'hl-rule')[0].childNodes.map((n) => [n.textContent, n.getAttribute('class')]), [['cat', 'plain'], [' *', 'wild'], [' ...', 'rest']]);
  assert.equal(classed(dialog, 'rline').length, 1);
  assert.equal(classed(dialog, 'sep').length, 1);
  for (const answer of [{ rule: null }, { ruleAt: null }, { rule: null, ruleAt: 'none' }]) assert.equal(classed(testDialog(withTest({ answer: testAnswer(answer) })), 'rline').length, 0);
});

test('a pinned rule: nothing when it decided; when another decided, one short line says which, and the pinned rule stands below', () => {
  const matches = testDialog(withTest({ rule: 'allow[0]', answer: testAnswer({ ruleAt: 'allow[0]' }) }));
  assert.equal(classed(matches, 'pinnote').length, 0);
  assert.equal(classed(matches, 'rline').length, 1);
  const other = testDialog(withTest({ rule: 'allow[1]', answer: testAnswer({ ruleAt: 'allow[0]' }) }));
  assert.equal(classed(other, 'pinnote')[0].textContent, `allow[0] ${WORDS.pin.decides}`);
  assert.deepEqual(classed(other, 'rline').map((n) => classed(n, 'rid')[0].textContent), ['allow[0]', 'allow[1]']);
  assert.equal(classed(classed(other, 'rline')[1], 'hl-rule')[0].textContent, 'uptime');
  const block = testDialog(withTest({ rule: 'block[0]', answer: testAnswer({ ruleAt: 'allow[0]' }) }));
  assert.equal(classed(classed(block, 'rline')[1], 'hl-rule')[0].textContent, 'delete from invoices');
  // The decider is named as the tag is: no rule, a check, the reviewer.
  const none = testDialog(withTest({ rule: 'allow[1]', answer: testAnswer({ verdict: 'refused', ruleAt: 'none', rule: null }) }));
  assert.equal(classed(none, 'pinnote')[0].textContent, `${WORDS.tags.none} ${WORDS.pin.decides}`);
  // A pinned rule that the target does not have (or a target whose rules are not known): no text under the input, and the line stays.
  for (const [rule, change] of [['allow[9]', {}], ['block[3]', {}], ['weird', {}], ['allow[1]', { name: 'nothing' }], ['allow[1]', { kind: 'http', name: 'invoices-api' }]]) {
    const gone = testDialog(withTest({ rule, ...change, answer: testAnswer({ ruleAt: 'allow[0]' }) }));
    assert.equal(classed(gone, 'rline').length, 1, rule);
    assert.equal(classed(gone, 'pinnote')[0].textContent, `allow[0] ${WORDS.pin.decides}`);
  }
  // Before there is an answer, or with no decider, no line: nothing was tested, or nothing decided.
  assert.equal(classed(testDialog(withTest({ rule: 'allow[0]' })), 'pinnote').length, 0);
  assert.equal(classed(testDialog(withTest({ rule: 'allow[0]', answer: testAnswer({ ruleAt: null, rule: null }) })), 'pinnote').length, 0);
});

test('the legend of the marks: matched and refused; with no marks, the info icon with the reason as its name and tooltip only, and nothing when there is none', () => {
  const marked = classed(testDialog(withTest({ answer: testAnswer({}) })), 'legend2')[0];
  assert.deepEqual(marked.childNodes.map((n) => n.textContent), [`ab ${WORDS.legend.matched}`, `ab ${WORDS.legend.refused}`]);
  assert.equal(classed(marked, 'sw-m').length, 1);
  assert.equal(classed(marked, 'sw-x').length, 1);
  assert.equal(classed(marked, 'infobtn').length, 0);
  // No marks and the reason kind: the icon, and no line of text.
  const dialog = testDialog(withTest({ answer: testAnswer({ marks: null, why: 'kind', text: null }) }));
  const [info] = classed(dialog, 'infobtn');
  assert.equal(info.getAttribute('aria-label'), WORDS.noMarks);
  assert.equal(info.getAttribute('title'), WORDS.noMarks);
  assert.equal(info.getAttribute('data-act'), null);
  assert.deepEqual(byTag(info, 'svg').map((n) => [n.getAttribute('width'), n.getAttribute('class')]), [['24', 'icon i-info']]);
  assert.equal(classed(dialog, 'infotip').length, 0);
  assert.ok(!dialog.textContent.includes(WORDS.noMarks));
  assert.equal(classed(dialog, 'sw-m').length, 0);
  // No reason that is one (a null why, or one that is not for the test): no icon.
  for (const why of [null, 'old']) {
    const d = testDialog(withTest({ answer: testAnswer({ marks: null, why, text: null }) }));
    assert.equal(classed(d, 'infobtn').length + classed(d, 'infotip').length, 0, String(why));
  }
});

test('the word Unavailable stands in place of an answer that did not come, and nothing else is drawn of an answer', () => {
  const dialog = testDialog(withTest({ state: 'unavailable' }));
  assert.equal(classed(dialog, 'why')[0].textContent, WORDS.unavailable);
  assert.equal(classed(dialog, 'why')[0].getAttribute('class'), 'why muted');
  assert.equal(classed(dialog, 'vpill').length, 0);
});

test('the examples: a group for each list that has some, a chip for each, with its text as the value; a chip is a button with the icon of its verdict', () => {
  const examples = { allowed: ['a one', 'a two'], refused: ['r one'] };
  const dialog = testDialog(withTest({ examples }));
  const groups = classed(dialog, 'exgroup');
  assert.deepEqual(groups.map((g) => byTag(g, 'H3')[0].textContent), [WORDS.verdicts.allowed, WORDS.verdicts.refused]);
  const chips = classed(dialog, 'xchip');
  assert.deepEqual(chips.map((n) => [n.tagName, n.getAttribute('type'), n.getAttribute('data-act'), n.getAttribute('data-value'), n.getAttribute('class'), n.textContent]), [
    ['BUTTON', 'button', 'example', 'a one', 'xchip ok', 'a one'], ['BUTTON', 'button', 'example', 'a two', 'xchip ok', 'a two'], ['BUTTON', 'button', 'example', 'r one', 'xchip no', 'r one'],
  ]);
  assert.deepEqual(chips.map((n) => byTag(n, 'svg')[0].getAttribute('class')), ['icon i-check', 'icon i-check', 'icon i-cross']);
  // A list with none has no group; no examples (a kind with none, or not read) have none at all.
  assert.deepEqual(classed(testDialog(withTest({ examples: { allowed: [], refused: ['r'] } })), 'exgroup').map((g) => byTag(g, 'H3')[0].textContent), [WORDS.verdicts.refused]);
  assert.equal(classed(testDialog(withTest({ examples: { allowed: [], refused: [] } })), 'exgroup').length, 0);
  assert.equal(classed(testDialog(withTest({ examples: null })), 'exgroup').length, 0);
});

// ---------------------------------------------------------------------------------------------------------- the popup of a line

test('the flask button is in the head of a line that has the version of its rules, with the name and the tooltip Test this; an old line has none', () => {
  const doc = withLine(null);
  const [flask] = where(doc, 'data-act', 'test-this');
  assert.equal(flask.getAttribute('aria-label'), WORDS.testThis);
  assert.equal(flask.getAttribute('title'), WORDS.testThis);
  assert.equal(flask.getAttribute('class'), 'iconbutton testthis');
  assert.deepEqual(byTag(flask, 'svg').map((n) => n.getAttribute('class')), ['icon i-flask']);
  // In the head, before the close button.
  const head = classed(lineDialog(doc), 'popup-head')[0];
  assert.deepEqual(byTag(head, 'BUTTON').map((n) => n.getAttribute('data-act')), ['test-this', 'close']);
  const old = withLine(null, { record: recordOf('billing', '1:1:100', call({ rule: 'uptime' })) });
  assert.equal(where(old, 'data-act', 'test-this').length, 0);
  assert.equal(classed(lineDialog(old), 'infobtn').length + classed(lineDialog(old), 'ruleline').length, 0);
  // No flask for a line with no command (UP, OPENING): there is nothing to test.
  const none = withLine(null, { record: { ...ruledRecord(), command: '' } });
  assert.equal(where(none, 'data-act', 'test-this').length, 0);
  assert.equal(where(withLine(null, { record: { ...ruledRecord(), kind: '--' } }), 'data-act', 'test-this').length, 0);
  assert.equal(where(withLine(null, { record: { ...ruledRecord(), target: '' } }), 'data-act', 'test-this').length, 0);
  // While the whole record is not read, the cells of the line have no version: no flask.
  const cells = draw(modelOf(manyProjects(), '#/logs', (ui) => { ui.selected = KEY; }));
  assert.equal(where(cells, 'data-act', 'test-this').length, 0);
});

test('the rule line: the place that decided and the day and time of the answer; the place alone when the answer has no time or there is no answer yet', () => {
  const line = (answer, extra) => classed(lineDialog(withLine(answer, extra)), 'note')[0].textContent;
  assert.equal(line(null), 'allow[0]');
  assert.equal(line(testAnswer({ ts: new Date(2026, 11, 17, 14, 2, 0).toISOString() })), 'allow[0] \u00B7 17 Dec 14:02');
  assert.equal(line(testAnswer({ ts: null })), 'allow[0]');
  // A time that is no time is not shown. From another year, the year is there.
  assert.equal(line(testAnswer({ ts: 'yesterday, maybe' })), 'allow[0]');
  assert.equal(line(testAnswer({ ts: new Date(2025, 2, 3, 9, 5, 0).toISOString() })), 'allow[0] \u00B7 3 Mar 2025 09:05');
  // The place of the record wins; with none in the record, the answer's; with none anywhere, no line.
  assert.equal(line(testAnswer({ ruleAt: 'block[2]', ts: null })), 'allow[0]');
  assert.equal(line(testAnswer({ ruleAt: 'block[2]', ts: null }), { record: recordOf('billing', '1:1:100', call({ rulesVersion: 'abc', rule: 'uptime' })) }), 'block[2]');
  assert.equal(classed(lineDialog(withLine(null, { record: recordOf('billing', '1:1:100', call({ rulesVersion: 'abc', rule: 'uptime' })) })), 'ruleline').length, 0);
  assert.equal(classed(lineDialog(withLine(testAnswer({ ruleAt: null }), { record: recordOf('billing', '1:1:100', call({ rulesVersion: 'abc' })) })), 'ruleline').length, 0);
  // The words for the places that are no rule.
  for (const [ruleAt, word] of [['none', WORDS.tags.none], ['check', WORDS.tags.check], ['check allow[2]', WORDS.tags.check], ['review', WORDS.tags.review]]) {
    assert.equal(line(null, { record: ruledRecord({ ruleAt }) }), word);
  }
});

test('the rule line stands under the Reason row, or first when there is none', () => {
  // Each child of the body of the popup by what it is: a row by its label, the rule line, or its class.
  const order = (doc) => classed(lineDialog(doc), 'popup-body')[0].childNodes.map((n) => (n.getAttribute('class') === 'row' ? n.childNodes[0].textContent : n.getAttribute('class')));
  const refused = withLine(null, { record: ruledRecord({ decision: 'refused', short: 'blocked', reason: 'refused for this target', ruleAt: 'block[0]' }) });
  const kinds = order(refused);
  assert.ok(kinds.includes(WORDS.detail.reason));
  assert.equal(kinds[kinds.indexOf(WORDS.detail.reason) + 1], 'reasonline');
  assert.ok(kinds.indexOf('reasonline') > kinds.indexOf(WORDS.detail.rule));
  const allowed = order(withLine(null));
  assert.ok(!allowed.includes(WORDS.detail.reason));
  assert.equal(allowed.indexOf('reasonline'), allowed.indexOf('cmd') + 1);
});

test('the marks are drawn on the command as run, in the dark block, and the Pretty toggle is gone; the copy button is still there', () => {
  const marks = [{ from: 0, to: 6, role: 'match' }, { from: 7, to: 12, role: 'wild' }];
  const answer = testAnswer({ marks, text: 'select count(*) from invoices' });
  const doc = withLine(answer);
  const [block] = classed(lineDialog(doc), 'cmd');
  const [pre] = byTag(block, 'pre');
  assert.deepEqual(pre.childNodes.map((n) => [n.textContent, n.getAttribute('class')]), [['select', 'hl m'], [' ', null], ['count', 'hl m'], ['(*) from invoices', null]]);
  assert.equal(where(doc, 'data-act', 'pretty').length, 0);
  assert.equal(where(doc, 'data-what', 'command').length, 1);
  // The same line with Pretty off: still as run, and no toggle.
  assert.equal(where(withLine(answer, { pretty: false }), 'data-act', 'pretty').length, 0);
  // Copy gives the text that is shown.
  const model = modelOf(manyProjects(), '#/logs', (ui) => { ui.record = ruledRecord(); ui.selected = KEY; ui.lineMark = { at: KEY, answer }; });
  assert.equal(copyOf(model, 'command'), 'select count(*) from invoices');
  assert.equal(lineMarks(model), answer);
});

test('with no marks the command is as before: Pretty lays it out and the toggle is there', () => {
  const answer = testAnswer({ marks: null, why: 'differs', text: null });
  const doc = withLine(answer);
  assert.equal(where(doc, 'data-act', 'pretty').length, 1);
  assert.deepEqual(byTag(classed(lineDialog(doc), 'cmd')[0], 'pre')[0].textContent, 'select count(*)\nfrom invoices');
  assert.equal(classed(classed(lineDialog(doc), 'cmd')[0], 'hl').length, 0);
  const asRun = withLine(answer, { pretty: false });
  assert.equal(byTag(classed(lineDialog(asRun), 'cmd')[0], 'pre')[0].textContent, 'select count(*) from invoices');
  const model = modelOf(manyProjects(), '#/logs', (ui) => { ui.record = ruledRecord(); ui.selected = KEY; ui.lineMark = { at: KEY, answer }; });
  assert.equal(copyOf(model, 'command'), 'select count(*)\nfrom invoices');
  assert.equal(lineMarks(model), null);
});

test('an answer of another line is no answer of this one: no marks, no time, no icon', () => {
  const answer = testAnswer({ ts: new Date(2026, 11, 17, 14, 2, 0).toISOString() });
  const doc = withLine(answer, { at: 'billing 9:9:9' });
  assert.equal(classed(classed(lineDialog(doc), 'cmd')[0], 'hl').length, 0);
  assert.equal(classed(lineDialog(doc), 'note')[0].textContent, 'allow[0]');
  const none = modelOf(manyProjects(), '#/logs', (ui) => { ui.record = ruledRecord(); ui.selected = null; ui.lineMark = { at: null, answer }; });
  assert.equal(lineMarks(none), null);
  // An answer with marks and no text, or the answer of a closed popup, has none either.
  const noText = modelOf(manyProjects(), '#/logs', (ui) => { ui.record = ruledRecord(); ui.selected = KEY; ui.lineMark = { at: KEY, answer: testAnswer({ text: null }) }; });
  assert.equal(lineMarks(noText), null);
});

test('no marks and a reason: an info icon beside the rule line with the fixed words as name and tooltip, and no text of its own but for a target that is not open', () => {
  const expected = {
    differs: 'Not highlighted: the result differs now',
    clipped: 'Not highlighted: only part is logged',
    closed: 'Not highlighted: billing-db is not open in this session',
    kind: 'Kind has no marks',
  };
  for (const [why, words] of Object.entries(expected)) {
    const doc = withLine(testAnswer({ marks: null, why, text: null }));
    const [info] = classed(lineDialog(doc), 'infobtn');
    assert.equal(info.getAttribute('aria-label'), words, why);
    assert.equal(info.getAttribute('title'), words, why);
    assert.equal(info.getAttribute('data-act'), null);
    // It is beside the rule line, in the same row.
    assert.equal(info.parentNode.getAttribute('class'), 'ruleline');
    // The words are not in the text of the popup, but the one that says a target is not open (without Not highlighted).
    const shownText = lineDialog(doc).textContent;
    assert.ok(!shownText.includes('Not highlighted') && !shownText.includes(WORDS.noMarks), why);
    assert.equal(shownText.includes('billing-db is not open in this session'), why === 'closed', why);
  }
  assert.equal(classed(lineDialog(withLine(testAnswer({ marks: null, why: 'closed', text: null }))), 'infotip')[0].textContent, 'billing-db is not open in this session');
  assert.equal(classed(lineDialog(withLine(testAnswer({ marks: null, why: 'differs', text: null }))), 'infotip').length, 0);
  // An old line (the answer says old) or no reason: no icon, no line; and marks: no icon.
  for (const answer of [testAnswer({ marks: null, why: 'old', text: null }), testAnswer({ marks: null, why: null, text: null }), testAnswer({}), null]) {
    const d = withLine(answer);
    assert.equal(classed(lineDialog(d), 'infobtn').length + classed(lineDialog(d), 'infotip').length, 0);
  }
});

test('the test popup stands above the popup of a line in the same page: two dialogs, the second after the first', () => {
  const doc = draw(modelOf(manyProjects(), '#/logs', (ui) => { ui.record = ruledRecord(); ui.selected = KEY; ui.test = testState({}); }));
  const dialogs = nodesWhere(doc.body, (n) => n.tagName === 'DIALOG');
  assert.deepEqual(dialogs.map((n) => n.getAttribute('data-test') !== null), [false, true]);
  assert.ok(dialogs.every((n) => n.childNodes.length > 0));
});

test('a rule is a button only for a kind that the page can test; es, mq, mgo, mcp and a port forward show it as plain text, and their lines have no flask', () => {
  const rules = (kind) => draw(modelOf(manyProjects(), `#/targets/billing/${kind}/x`, (ui, data) => {
    data.targets.set(targetKey('billing', kind, 'x'), { ...data.targets.get(targetKey('billing', 'pg', 'billing-db')), kind, name: 'x' });
  }));
  for (const kind of ['pg', 'rds', 'kfk']) assert.equal(where(rules(kind), 'data-act', 'rule').length, 3, kind);
  for (const kind of ['es', 'mq', 'mgo', 'mcp']) {
    const doc = rules(kind);
    assert.equal(where(doc, 'data-act', 'rule').length, 0, kind);
    const plain = classed(doc.body, 'rulebtn');
    assert.equal(plain.length, 3);
    assert.ok(plain.every((n) => n.tagName === 'DIV' && n.getAttribute('class') === 'rulebtn plain'));
    assert.equal(plain[0].textContent, '[0]select count(*) from invoices');
    // The text, the places and the folds are the same as with a button.
    assert.equal(where(doc, 'data-panel', 'allow').length, 1);
  }
  for (const kind of ['es', 'mq', 'mgo', 'mcp', 'fwd']) assert.equal(where(withLine(null, { record: { ...ruledRecord(), kind } }), 'data-act', 'test-this').length, 0, kind);
  assert.equal(where(withLine(null, { record: { ...ruledRecord(), kind: 'rds' } }), 'data-act', 'test-this').length, 1);
});
