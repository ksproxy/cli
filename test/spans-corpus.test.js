// The corpus of decisions (test/spans-corpus.js) for the marks of src/rules/allowlist.js: a decision made with marking off
// is the one the code of 0.19.1 made, and a marked decision is the same decision with one more field, trace, whose
// verdict follows the order of the checks and whose marks lie in the words of the call, as the log keeps them.
import test, { before } from 'node:test';
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  groupPlaces, isRegexRule, marked, regexSource, splitCommand,
} from '../src/rules/allowlist.js';
import { readRequest, requestWords } from '../src/kinds/engines/http.js';
import { readStatement } from '../src/kinds/engines/sql.js';
import { kindByKey } from '../src/kinds/index.js';
import { MAX_SPANS, SPAN_ROLES, spansOf } from '../src/rules/spans.js';
import {
  corpusCases, corpusFolders, decideCase, outcome, tidied,
} from './spans-corpus.js';
import { tempDir } from './temp.js';

const FIXTURE = path.join(path.dirname(fileURLToPath(import.meta.url)), 'fixtures', 'spans-corpus-decisions.json');
// UPDATE_SPANS_CORPUS=1 writes the fixture from the decisions of this code: only for a change that is meant to change
// decisions, after the change was checked.
const WRITE = process.env.UPDATE_SPANS_CORPUS === '1';

let base;
let cases;
// Each case with its decision unmarked and marked, as JSON and as objects.
let decided;

before(() => {
  base = fs.realpathSync(tempDir('ks-spans-', os.tmpdir()));
  cases = corpusCases(corpusFolders(base));
  decided = cases.map((one) => {
    const plain = outcome(() => decideCase(one));
    const withTrace = outcome(() => marked(() => decideCase(one)));
    return { one, plain, withTrace };
  });
});

const withoutTrace = (decision) => {
  const { trace, ...rest } = decision;
  return rest;
};

// The words of a call as the decision of its kind reads them, or null for a call its reader refuses.
function wordsOf(kind, input) {
  try {
    if (['ssh', 'local', 'command'].includes(kind)) return splitCommand(input);
    if (kind === 'kubernetes') return Array.isArray(input) && input.length > 0 && input.every((a) => typeof a === 'string') ? input : null;
    if (kind === 'http') return requestWords(readRequest(input));
    return readStatement(input, kind);
  } catch {
    return null;
  }
}

// The groups of the corpus as the fixture keeps them: for each kind, list and target, one hash of its decisions.
function groupHashes() {
  const groups = {};
  for (const { one, plain } of decided) {
    const group = one.label.replace(/ call \d+$/, '');
    (groups[group] ??= []).push(tidied(plain, base));
  }
  return Object.fromEntries(Object.entries(groups).map(([group, lines]) => [group, crypto.createHash('sha256').update(lines.join('\n')).digest('hex').slice(0, 16)]));
}

test('corpus: the decisions without marks are those of the code of 0.19.1, for every kind, list and target', () => {
  assert.ok(cases.length > 10000, `the corpus has ${cases.length} cases`);
  const now = groupHashes();
  if (WRITE) fs.writeFileSync(FIXTURE, `${JSON.stringify(now, null, 1)}\n`);
  const recorded = JSON.parse(fs.readFileSync(FIXTURE, 'utf8'));
  assert.deepEqual(Object.keys(now).sort(), Object.keys(recorded).sort());
  const changed = Object.keys(now).filter((group) => now[group] !== recorded[group]);
  assert.deepEqual(changed, [], 'these groups decide otherwise than 0.19.1');
});

test('corpus: a marked decision without its trace is the decision made without marks, as JSON, for every case', () => {
  const differ = decided.filter(({ plain, withTrace }) => JSON.stringify(withoutTrace(withTrace)) !== JSON.stringify(plain));
  assert.deepEqual(differ.map(({ one }) => one.label), []);
  // Without marks no decision has a trace, and a decision that throws throws the same with marks.
  assert.equal(decided.filter(({ plain }) => plain.trace !== undefined).length, 0);
  for (const { plain, withTrace } of decided) {
    for (const field of ['allowed', 'rule', 'reason', 'short', 'threw']) assert.equal(withTrace[field], plain[field]);
  }
});

test('corpus: the trace follows the order of the checks: the reader, the block list, then the rules and their checks', () => {
  const kinds = new Set();
  for (const { one, withTrace } of decided) {
    if (withTrace.threw !== undefined) continue;
    const { trace } = withTrace;
    const words = wordsOf(one.kind, one.input);
    // Every refusal of a reader of the corpus has a trace by reader; a decision on words has a trace whenever the
    // target is usable.
    if (trace === undefined) {
      assert.ok(words === null || one.kind === 'local', `${one.label} has no trace`);
      continue;
    }
    kinds.add(one.kind);
    assert.ok(['allow', 'block', 'any', 'programs', 'none', 'check', 'reader'].includes(trace.by), one.label);
    assert.ok(Array.isArray(trace.marks) && trace.marks.length <= 64, one.label);
    if (withTrace.blocked === true) {
      assert.equal(trace.by, 'block', one.label);
      assert.ok(one.target.block[trace.at] !== undefined, one.label);
    } else if (trace.by === 'block') {
      assert.fail(`${one.label}: by block without blocked`);
    }
    if (trace.by === 'reader') {
      assert.equal(withTrace.allowed, false);
      assert.ok(words === null || one.kind === 'kubernetes', one.label);
    }
    if (withTrace.allowed) {
      assert.ok(['allow', 'any', 'programs'].includes(trace.by), one.label);
      if (trace.by === 'allow') assert.equal(one.target.allow[trace.at], withTrace.rule, one.label);
    } else {
      assert.ok(!['allow', 'any', 'programs'].includes(trace.by), one.label);
    }
    if (withTrace.unmatched === true) assert.equal(trace.by, 'none', one.label);
    if (trace.by === 'check' && trace.at !== null) assert.equal(typeof one.target.allow[trace.at], 'string', one.label);
  }
  assert.deepEqual([...kinds].sort(), ['command', 'http', 'kubernetes', 'local', 'mysql', 'postgres', 'sqlite', 'ssh']);
});

test('corpus: every mark lies in the words joined by single spaces, or in the call the reader read', () => {
  let counted = 0;
  for (const { one, withTrace } of decided) {
    const marks = withTrace.trace?.marks ?? [];
    if (marks.length === 0) continue;
    const words = wordsOf(one.kind, one.input);
    for (const mark of marks) {
      counted += 1;
      assert.ok(['match', 'wild', 'group', 'block', 'refuse'].includes(mark.role), one.label);
      if (mark.c !== undefined) {
        assert.ok(Number.isInteger(mark.c) && mark.c >= 0 && mark.c < one.input.length, one.label);
      } else {
        const joined = words.join(' ');
        assert.ok(mark.from >= 0 && mark.from < mark.to && mark.to <= joined.length, `${one.label}: ${JSON.stringify(mark)} in ${joined.length}`);
      }
    }
  }
  assert.ok(counted > 10000, `${counted} marks`);
});

test('corpus: the word places of each kind give the words of its decision in the call as the log keeps it', () => {
  let checked = 0;
  for (const { one } of decided) {
    const words = wordsOf(one.kind, one.input);
    if (words === null) continue;
    const places = kindByKey(one.kind).wordPlaces(one.input);
    assert.equal(places.words.length, words.length, one.label);
    places.words.forEach((place, i) => {
      assert.equal(place.length, words[i].length, one.label);
      const shown = places.text.slice(place.at, place.at + place.kept);
      const word = words[i].slice(0, place.kept);
      assert.ok(shown === word || shown.toLowerCase() === word.toLowerCase(), `${one.label}: word ${i} ${JSON.stringify(word)} is ${JSON.stringify(shown)}`);
      checked += 1;
    });
  }
  assert.ok(checked > 50000, `${checked} words`);
});

test('corpus: the spans of every marked decision lie in the logged call, sorted, at most 32, with known roles', () => {
  let spanned = 0;
  for (const { one, withTrace } of decided) {
    const kind = kindByKey(one.kind);
    const spans = spansOf(kind, one.input, withTrace.trace);
    if (spans.length === 0) continue;
    spanned += 1;
    const { text } = kind.wordPlaces(one.input);
    assert.ok(spans.length <= MAX_SPANS, one.label);
    spans.forEach((span, i) => {
      assert.ok(SPAN_ROLES.includes(span.role), one.label);
      assert.ok(span.from >= 0 && span.from < span.to && span.to <= text.length, one.label);
      if (i > 0) assert.ok(spans[i - 1].from <= span.from, one.label);
    });
  }
  assert.ok(spanned > 4000, `${spanned} decisions with spans`);
});

test('corpus: wherever a regex rule allowed or blocked by a match, one run with indices finds the match again', () => {
  let found = 0;
  for (const { one, withTrace } of decided) {
    const { trace } = withTrace;
    if (trace === undefined || !['allow', 'block'].includes(trace.by)) continue;
    const rule = (trace.by === 'allow' ? one.target.allow : one.target.block)[trace.at];
    if (!isRegexRule(rule) || trace.marks.length === 0) continue;
    const source = trace.by === 'allow' ? regexSource(rule) : `(?s:${regexSource(rule)})`;
    const words = wordsOf(one.kind, one.input);
    const forms = [words, words.filter((word) => word !== '+body')];
    assert.ok(forms.some((form) => groupPlaces(source, form.join(' ')) !== null), one.label);
    found += 1;
  }
  assert.ok(found > 200, `${found} regex decisions`);
});
