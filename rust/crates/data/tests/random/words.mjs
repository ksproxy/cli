// Random calls of src/kinds/redis/words.js with what Node answers, for tests/redis_words_random.rs:
//   node tests/random/words.mjs OUT.jsonl[.gz] SEED COUNT
import fs from 'node:fs';
import zlib from 'node:zlib';
import {
  commandRefusal, matchCommandNamed, normalizeWords, readCommand, regexRuleCase, regexRuleNeeds, regexRuleWord,
  wordsRefusal,
} from '../../../../../src/kinds/redis/words.js';

const [out, seedText, countText] = process.argv.slice(2);
let state = [...seedText].reduce((h, c) => Math.imul(h ^ c.charCodeAt(0), 16777619) >>> 0, 2166136261) || 1;
function random() {
  state ^= state << 13; state >>>= 0;
  state ^= state >>> 17;
  state ^= state << 5; state >>>= 0;
  return state / 4294967296;
}
const pick = (list) => list[Math.floor(random() * list.length)];
const chance = (p) => random() < p;
const some = (min, max, make) => Array.from({ length: min + Math.floor(random() * (max - min + 1)) }, make);

const NAMES = ['GET', 'SET', 'CONFIG', 'ACL', 'CLIENT', 'CLUSTER', 'XREAD', 'XREADGROUP', 'EVAL', 'FLUSHALL', 'SYNC', 'PSYNC',
  'REPLCONF', 'SHUTDOWN', 'BLPOP', 'AUTH', 'KEYS', 'MEMORY', 'FUNCTION', 'MONITOR', 'PING', 'RESTORE-ASKING', 'XINFO'];
const SUBS = ['GET', 'SET', 'REPLY', 'OFF', 'SKIP', 'ON', 'ACK', 'GETACK', 'BLOCK', 'WHOAMI', 'INFO', 'ID', 'GETNAME', 'NODES', 'MYID',
  'LIST', 'KILL', 'STREAMS', 'COUNT', 'requirepass', 'masterauth', 'masteruser', 'maxmemory', 'tls-key-file-pass', 'dir*',
  '[a]', 'a\\b', '?', '*', 'PASS', 'AUTH', 'x'];
const ODD = ['"', "'", '\\', '`', ';', ' ', '\u00a0', '\u2028', '\ufeff', '\u00e9', '\u0130', '\u0131', '\u017f', '\u212a', '\ufb02',
  '\uff27', '\u{1f600}', '\u0000', '\u0001', '\u0008', '\n', '\r', '\u000b', '\u001f', '\u007f', '\u0085', '\u009f', '\u0300', '\u200b'];

const mixed = (word) => [...word].map((c) => (chance(0.3) ? c.toLowerCase() : c)).join('');
function word() {
  let text = chance(0.5) ? mixed(pick(chance(0.4) ? NAMES : SUBS)) : some(1, 6, () => pick('abXY019_@%+=:,./-*?[]{}!~^$#&()<>|')).join('');
  if (chance(0.06)) text = text.slice(0, 2) + pick(ODD) + text.slice(2);
  if (chance(0.02)) text += 'z'.repeat(Math.floor(random() * 60));
  return text;
}

function command() {
  if (chance(0.02)) return pick([1, null, true, ['GET', 'x'], { a: 1 }, '', '  \t ', `GET ${'a'.repeat(4090 + Math.floor(random() * 10))}`,
    `GET ${'\u00e9'.repeat(2045 + Math.floor(random() * 5))}`, some(63, 66, () => 'a').join(' ')]);
  const words = some(1, 6, word);
  if (chance(0.8)) words[0] = mixed(pick(NAMES));
  return (chance(0.05) ? ' ' : '') + words.join(chance(0.1) ? pick(['  ', '\t', ' \t']) : ' ') + (chance(0.05) ? '\t' : '');
}

const PARTS = ['GET', 'get', 'CONFIG', 'config', 'set', 'SET', 'XREAD', 'CLIENT', 'REPLY', 'OFF', 'sync', 'SYNC', 'REPLCONF', 'ACK',
  ' ', ' ', ' ', '.', '.*', '\\S+', '\\s', '[a-z]', '[^ ]+', '(', ')', '(?:', '(?<n>', '\\k<n>', '(?i:', '(?si:', '(?=', '(?!', '|',
  '?', '*', '+', '{0,2}', '{1}', '{', '^', '$', '\\', '\\\\', '\\|', '\\(', '[', ']', '-', '_', '1', ':', 'a', 'x', 'key', '\n', '<', '>'];
function rule(words) {
  const kind = random();
  if (kind < 0.45) return `regex(${some(1, 9, () => pick(PARTS)).join('')})`;
  if (kind < 0.55) return `regex(${words.join(' ')}${chance(0.5) ? '.*' : ''})`;
  if (kind < 0.6) return pick(['', 'regex()', 'regex((get|set) x)', 'regex(^(?:get|(?<v>del))? a)', 'regex(G(?i:et) x)']);
  const picked = words.map((w) => (chance(0.25) ? pick(['*', '\\*', 'other', '...']) : chance(0.3) ? w.toLowerCase() : w));
  if (chance(0.2)) picked.push('...');
  if (chance(0.1)) picked.pop();
  return picked.join(chance(0.1) ? '  ' : ' ');
}

const answer = (f) => {
  try {
    return { r: f() };
  } catch (err) {
    return { e: { message: err.message, short: err.short } };
  }
};

const lines = [];
for (let i = 0; i < Number(countText); i += 1) {
  const raw = JSON.stringify(command());
  const input = JSON.parse(raw);
  const read = answer(() => readCommand(input));
  const line = { raw, read };
  const given = read.r ?? (typeof input === 'string' ? input.split(/[ \t]+/).filter(Boolean).slice(0, 8) : ['GET']);
  if (given.length > 0) {
    const words = normalizeWords(given);
    const text = rule(chance(0.8) ? words : given);
    const named = chance(0.5) ? words.map(() => chance(0.7)) : words.map(() => true);
    if (chance(0.3)) named.length = Math.floor(random() * named.length);
    Object.assign(line, {
      given, words, rule: text, named,
      refusal: commandRefusal(given, words, named),
      plain: wordsRefusal(given, []),
      match: [0, 1, 2].map((way) => matchCommandNamed(words, text, way)),
      needs: regexRuleNeeds(text),
      small: regexRuleCase(text),
      found: regexRuleWord(text),
    });
  }
  lines.push(JSON.stringify(line));
}
const data = `${lines.join('\n')}\n`;
fs.writeFileSync(out, out.endsWith('.gz') ? zlib.gzipSync(data, { level: 9 }) : data);
