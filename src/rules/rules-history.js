import fs from 'node:fs';
import path from 'node:path';
import { rotatedLogs } from '../log/audit.js';
import { addressHidden, isObject } from '../inventory/checks.js';
import { kindByKey } from '../kinds/index.js';
import { OWN_NAME, kindsOf } from '../kinds/own.js';
import { describeRule } from '../kinds/mcp/rules.js';
import { logDir, writeFileAtomic } from '../inventory/paths.js';
import {
  ID_RE, blockList, ruleAtPlace, rulesId,
} from './rules-id.js';

// The rules history of a project: logs/rules.jsonl in its state folder (never the config folder), mode 0600, one JSON
// line for each change of the rules of a target, { ts, kind, name, v, allow, block, version }: v is the version id of
// rulesId (src/rules/rules-id.js), allow and block the lists of the target ("any" for allow any, [] for no block) and version
// the version of ksproxy that wrote it. Only start writes it (recordRules), once, after its inventory is read; it holds
// no host, port, user or any other field of a target. It is only shown: the log readers find the text of the rule of a
// call by its rulesVersion and ruleAt. Nothing that decides imports this file (test/rules-history-boundary.test.js).

export const RULES_FILE = 'rules.jsonl';
// A history larger than this is compacted at start.
export const COMPACT_BYTES = 1024 * 1024;
// The most of the end of the file that is read.
export const READ_BYTES = 16 * 1024 * 1024;
// The most files whose records are kept in memory.
const CACHED_FILES = 32;

// The history file: of the state folder given as a text, or of the project of an environment.
export function rulesHistoryPath(where) {
  return typeof where === 'string' ? path.join(where, 'logs', RULES_FILE) : path.join(logDir(where), RULES_FILE);
}

const keyOf = (record) => `${record.kind}:${record.name}`;

// One line of the file as a record, or null: a line that is not JSON, lacks a field, has a field of the wrong type, or
// whose v is not the id of its own kind and lists is ignored, so that no line can give other lists to an id.
function recordOf(line) {
  let record;
  try {
    record = JSON.parse(line);
  } catch {
    return null;
  }
  if (!isObject(record)) return null;
  const {
    ts, kind, name, v, allow, block, version,
  } = record;
  // A kind of ksproxy, or one with the shape of the name of an own kind: the file of a project can have lost it since.
  const typed = typeof ts === 'string' && typeof kind === 'string' && (kindByKey(kind) !== undefined || OWN_NAME.test(kind))
    && typeof name === 'string'
    && typeof v === 'string' && ID_RE.test(v) && typeof version === 'string' && (allow === 'any' || Array.isArray(allow)) && Array.isArray(block);
  if (!typed || rulesId(kind, allow, block) !== v) return null;
  return {
    ts, kind, name, v, allow, block, version,
  };
}

// The text of the last READ_BYTES of the file; when that is not the whole file, from the first whole line.
function readTail(file) {
  const fd = fs.openSync(file, 'r');
  try {
    const { size } = fs.fstatSync(fd);
    const from = Math.max(0, size - READ_BYTES);
    const buffer = Buffer.alloc(size - from);
    const read = fs.readSync(fd, buffer, 0, buffer.length, from);
    const text = buffer.subarray(0, read).toString('utf8');
    return from === 0 ? text : text.slice(text.indexOf('\n') + 1);
  } finally {
    fs.closeSync(fd);
  }
}

// The records of the text of a history file, in its order.
const parseRecords = (text) => text.split('\n').filter((line) => line.trim() !== '').map(recordOf).filter((record) => record !== null);

const cache = new Map();

// The records of a history file, oldest first, read again only when the file changed; [] when it cannot be read.
export function historyRecords(file) {
  let stat;
  try {
    stat = fs.statSync(file);
  } catch {
    return [];
  }
  const stamp = `${stat.ino}:${stat.size}:${stat.mtimeMs}`;
  const kept = cache.get(file);
  if (kept?.stamp === stamp) return kept.records;
  let text;
  try {
    text = readTail(file);
  } catch {
    return [];
  }
  const records = parseRecords(text);
  cache.delete(file);
  if (cache.size >= CACHED_FILES) cache.delete(cache.keys().next().value);
  cache.set(file, { stamp, records });
  return records;
}

const shown = ({
  allow, block, ts, version,
}) => ({
  allow, block, ts, version,
});

// The newest rules of the target kind:name in the history of where (a state folder, or an environment), as
// { allow, block, ts, version, v }, or null.
export function latestRules(where, kind, name) {
  const record = historyRecords(rulesHistoryPath(where)).findLast((one) => one.kind === kind && one.name === name);
  return record === undefined ? null : { ...shown(record), v: record.v };
}

// The rules of the version id v of the target kind:name, { allow, block, ts, version }, or null: ts and version of
// the first start that wrote them for that target. An id names lists, not a target: when the target has no record of
// it (it was renamed), the first record of the same kind and id stands in.
export function rulesAt(where, kind, name, v) {
  const same = historyRecords(rulesHistoryPath(where)).filter((one) => one.kind === kind && one.v === v);
  const record = same.find((one) => one.name === name) ?? same[0];
  return record === undefined ? null : shown(record);
}

// The text of a rule, as the log has shown it: a text rule as it is, an MCP rule as describeRule writes it; null for
// anything else.
function ruleText(rule) {
  if (typeof rule === 'string') return rule;
  try {
    return describeRule(rule);
  } catch {
    return null;
  }
}

// The text of the rule that ruleAt names (allow[N], block[N] or check allow[N]) in the rules of version v of the
// target kind:name, or null when the form names no rule or the history has no such version or rule.
export function ruleTextAt(where, kind, name, v, ruleAt) {
  const place = ruleAtPlace(ruleAt);
  if (place === null || typeof v !== 'string') return null;
  const rules = rulesAt(where, kind, name, v);
  const list = rules?.[place.list];
  return Array.isArray(list) && place.index < list.length ? ruleText(list[place.index]) : null;
}

// ruleTextAt bound to the history of where: what the log readers give to logFields of src/log/audit.js as ruleText.
export const ruleLookup = (where) => (kind, name, v, ruleAt) => ruleTextAt(where, kind, name, v, ruleAt);

// The version ids that the audit log files of a folder name in rulesVersion: the current file and the rotated ones.
const NAMED_RE = /"rulesVersion":"([0-9a-f]{16})"/g;
export function namedVersions(dir) {
  const named = new Set();
  for (const name of ['audit.log', ...rotatedLogs(dir)]) {
    let text;
    try {
      text = fs.readFileSync(path.join(dir, name), 'utf8');
    } catch {
      continue;
    }
    for (const match of text.matchAll(NAMED_RE)) named.add(match[1]);
  }
  return named;
}

// The records kept by a compaction, in their order: the newest of each target, and the first record of each target
// and version id that a log file still names.
export function compacted(records, named) {
  const newest = new Map();
  records.forEach((record, i) => newest.set(keyOf(record), i));
  const seen = new Set();
  return records.filter((record, i) => {
    if (newest.get(keyOf(record)) === i) return true;
    const pair = `${keyOf(record)} ${record.v}`;
    if (!named.has(record.v) || seen.has(pair)) return false;
    seen.add(pair);
    return true;
  });
}

// Every text in a value: its strings, and the keys of its objects.
function textsOf(value) {
  if (typeof value === 'string') return [value];
  if (Array.isArray(value)) return value.flatMap(textsOf);
  if (value !== null && typeof value === 'object') return Object.entries(value).flatMap(([key, one]) => [key, ...textsOf(one)]);
  return [];
}

// Whether the lists of a target hold a piece of its address (baseUrl or url) that the log shows as [hidden]: a piece of
// the path that looks like a secret, or a value of the query (addressHidden of src/inventory/checks.js). Such a target gets no
// record, so that the history never holds what the log hides; its lines show the index of the rule alone.
function holdsHidden(target) {
  const address = [target.baseUrl, target.url].find((one) => typeof one === 'string');
  if (address === undefined) return false;
  const hidden = addressHidden(address);
  return hidden.length > 0 && textsOf([target.allow, target.block]).some((text) => hidden.some((piece) => text.includes(piece)));
}

const lineOf = (record) => `${JSON.stringify({
  ts: record.ts, kind: record.kind, name: record.name, v: record.v, allow: record.allow, block: record.block, version: record.version,
})}\n`;

// At start, once, after the inventory was read and the log folder made: every target of the inventory (validated, as
// loadInventory gives it; every target, not only those that open) whose id differs from the newest record of that
// target gets a record, all in one append; but one whose lists hold a hidden piece of its address (holdsHidden). A history over limit bytes is compacted first. version is the version of
// ksproxy. Gives the number of records written. Throws when the file cannot be read or written: start says one WARN and
// goes on, since nothing decides by it.
// A file with a torn last line (a crash mid-write) does not end in a newline: the next record starts on a line of its own, so
// it is not glued to the torn text and lost. A missing or empty file needs none.
function endsInNewline(file) {
  let fd;
  try {
    fd = fs.openSync(file, 'r');
  } catch {
    return true;
  }
  try {
    const { size } = fs.fstatSync(fd);
    if (size === 0) return true;
    const last = Buffer.alloc(1);
    fs.readSync(fd, last, 0, 1, size - 1);
    return last[0] === 10;
  } finally {
    fs.closeSync(fd);
  }
}

export function recordRules(where, inventory, { version, now = new Date(), limit = COMPACT_BYTES }) {
  const file = rulesHistoryPath(where);
  const there = fs.existsSync(file);
  let records = there ? parseRecords(readTail(file)) : [];
  if (there && fs.statSync(file).size > limit) {
    records = compacted(records, namedVersions(path.dirname(file)));
    writeFileAtomic(file, records.map(lineOf).join(''));
  }
  const newest = new Map(records.map((record) => [keyOf(record), record.v]));
  const ts = now.toISOString();
  const lines = kindsOf(inventory).flatMap((kind) => (inventory[kind.key] ?? []).flatMap((target) => {
    const v = rulesId(kind.key, target.allow, target.block);
    if (newest.get(`${kind.key}:${target.name}`) === v || holdsHidden(target)) return [];
    return [lineOf({
      ts, kind: kind.key, name: target.name, v, allow: target.allow, block: blockList(target.block), version,
    })];
  }));
  if (lines.length > 0) {
    fs.appendFileSync(file, `${endsInNewline(file) ? '' : '\n'}${lines.join('')}`, { mode: 0o600 });
    fs.chmodSync(file, 0o600);
  }
  return lines.length;
}
