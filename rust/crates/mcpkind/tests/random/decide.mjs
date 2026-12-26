// Random calls of `decideCall` of the kind mcp (src/kinds/mcp/rules.js), with the answers of the Node version.
//
//   node decide.mjs OUT.jsonl.gz SEED COUNT
//
// Each line is [target text, input text, marked, answer] or, where Node throws, [target, input, marked, null, message].
// Both texts are raw JSON, broken and wrong types included. No lone surrogate and no number that no f64 holds: Rust
// reads neither (rust/DIFFERENCES.md); no group with the flag i, and no slow pattern.
import fs from 'node:fs';
import zlib from 'node:zlib';
import { marked } from '../../../../../src/rules/allowlist.js';
import { decideCall } from '../../../../../src/kinds/mcp/rules.js';

const [out, seedText = 'seed', countText = '20000'] = process.argv.slice(2);

let state = [...seedText].reduce((h, c) => Math.imul(h ^ c.charCodeAt(0), 16777619) >>> 0, 2166136261);
const random = () => {
  state = (state + 0x6d2b79f5) >>> 0;
  let t = state;
  t = Math.imul(t ^ (t >>> 15), t | 1);
  t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};
const chance = (p) => random() < p;
const pick = (list) => list[Math.floor(random() * list.length)];
const many = (max, make) => Array.from({ length: Math.floor(random() * (max + 1)) }, make);

// Texts of JSON. An object is written by hand, so that it may name a key twice and keep any order.
const str = (text) => JSON.stringify(text);
const obj = (pairs) => `{${pairs.map(([k, v]) => `${str(k)}:${v}`).join(',')}}`;
const arr = (items) => `[${items.join(',')}]`;

const TOOLS = ['get', 'Get', 'GET', 'add', 'delete_issue', 'a.b-c', 'İ', 'K', 'k', 'x', 'constructor', '__proto__', 'bad name', '', ' get', 't'.repeat(129)];
const NAMES = ['k', 'm', 'K', '1', '2', '10', 'a.b', 'cloudId', '__proto__', 'constructor', 'toString', 'length', '0', '_', 'a b', '-x', '.y', 'é'];
const STRINGS = ['', ' ', '*', '\\*', 'v', 'vv', 'V', 'true', 'TRUE', ' True ', 'false', '1', ' 1 ', '01', '1.0', '1e0', '0x1', '0X1F', '31', '0b1', '0o1', '+1', '-1', '-0', '.5', '0.5', '5.', 'Infinity', '-Infinity', 'inf', 'nan', 'NaN', '1_0', '１', ' 1﻿', '\t1\n', ' 5', '9007199254740993', '0x20000000000001', '0x20000000000003', '1e400', 'SHOP-1', 'HR-1', 'a\nb', 'a b', 'ab', '{"a":1}', '😀', 'é', 'null', '[1]', 'x'.repeat(999), 'x'.repeat(1000), 'x'.repeat(1001)];
const NUMBERS = ['0', '-0', '1', '1.0', '1e0', '5', '-1', '0.5', '31', '1e21', '1e-7', '9007199254740993', '9007199254740992', '0.1', '100', '1.5e300', '18446744073709551617'];
const PATTERNS = ['regex(v.*)', 'regex(SHOP-[0-9]+)', 'regex(a.b)', 'regex(.*"v".*)', 'regex([Tt]rue|1)', 'regex(x+)', 'regex(\\{.*\\})', 'regex(\\d+)', 'regex(null)', 'regex(a[)', 'regex()', 'regex( )', 'regex(a)|(b)', '  regex(v)  ', 'regex((?!x).*)', 'regex(.*)', 'regex(\\)', 'regex(\\[.*\\])', 'regex(abc', 'a regex(b)', 'regex([\\s\\S]*)', 'regex(^v$)', 'regex(.)', 'regex(\\p{L}+)', 'regex(😀.)'];

const scalar = () => {
  const roll = random();
  if (roll < 0.45) return str(pick(STRINGS));
  if (roll < 0.7) return pick(NUMBERS);
  if (roll < 0.85) return pick(['true', 'false']);
  if (roll < 0.9) return 'null';
  return str(pick(PATTERNS));
};
const value = (depth = 0) => {
  if (depth > 2 || chance(0.75)) return scalar();
  if (chance(0.5)) return arr(many(3, () => value(depth + 1)));
  return obj(many(3, () => [pick(NAMES), value(depth + 1)]));
};
const junk = () => pick(['null', 'true', '1', '0', '"x"', '""', '{}', '[]', '[null]', '["a"]', '{"length":0}', '{"length":1}', '{"a":1}', '"ab"']);

const nameOf = (common) => (chance(0.8) ? pick(common) : pick(NAMES));
const ruleValue = () => (chance(0.35) ? str(pick(PATTERNS)) : (chance(0.1) ? value() : scalar()));
const named = () => (chance(0.05) ? junk() : obj(many(3, () => [nameOf(['k', 'm', '1', '2', 'cloudId']), ruleValue()])));
const toolText = () => (chance(0.75) ? str(pick(['get', 'add', 'x'])) : (chance(0.9) ? str(pick(TOOLS)) : junk()));
const rule = () => {
  if (chance(0.3)) return str(pick(['get', 'add', 'x', ...TOOLS]));
  if (chance(0.04)) return junk();
  const pairs = [];
  if (chance(0.97)) pairs.push(['tool', toolText()]);
  if (chance(0.95)) pairs.push(['arguments', named()]);
  return obj(pairs);
};
const rules = () => (chance(0.04) ? junk() : arr(many(4, rule)));

const target = () => {
  const pairs = [];
  if (chance(0.97)) pairs.push(['allow', rules()]);
  if (chance(0.6)) pairs.push(['block', rules()]);
  if (chance(0.35)) pairs.push(['arguments', chance(0.85) ? obj(many(2, () => [nameOf(['cloudId', 'k', '1']), chance(0.9) ? scalar() : value()])) : junk()]);
  return obj(pairs);
};

const args = () => {
  if (chance(0.04)) return junk();
  return obj(many(4, () => [nameOf(['k', 'm', '1', '2', 'cloudId']), value()]));
};
const deep = (levels) => `{"k":${'['.repeat(levels)}${']'.repeat(levels)}}`;
const input = () => {
  if (chance(0.03)) return junk();
  const pairs = [];
  if (chance(0.97)) pairs.push(['tool', toolText()]);
  if (chance(0.92)) pairs.push(['arguments', chance(0.02) ? deep(pick([62, 63, 64, 70])) : args()]);
  if (chance(0.03)) pairs.push([pick(NAMES), scalar()]);
  if (chance(0.02)) pairs.push([pick(NAMES), scalar()]);
  if (chance(0.03)) pairs.push(['tool', toolText()]);
  return obj(pairs);
};

const lines = [];
const count = Number(countText);
let t = target();
while (lines.length < count) {
  if (chance(0.2)) t = target();
  const i = input();
  const mark = chance(0.2);
  const parsed = JSON.parse(t);
  // A target of a session file is an object.
  if (parsed === null || typeof parsed !== 'object' || Array.isArray(parsed)) continue;
  const run = () => decideCall(parsed, JSON.parse(i));
  try {
    lines.push(JSON.stringify([t, i, mark, mark ? marked(run) : run()]));
  } catch (err) {
    lines.push(JSON.stringify([t, i, mark, null, err.message]));
  }
}
fs.writeFileSync(out, zlib.gzipSync(`${lines.join('\n')}\n`, { level: 9 }));
