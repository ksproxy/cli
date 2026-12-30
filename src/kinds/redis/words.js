import {
  AllowError, isRegexRule, matchNamed, regexSource,
} from '../../rules/allowlist.js';
import { sayText } from '../../texts/say.js';
import { clip } from '../../cli/text.js';

// The words of a redis command: the reader, the fixed refusals, and how a rule is matched. A fixed refusal opens for
// a rule that names its words, except the few that the transport needs (one reply for each command). The command
// name, and the subcommand of a command that has subcommands, are upper-cased in the command and in every word rule
// before matching; a regex(...) rule sees the command in that same form.

export const MAX_COMMAND_BYTES = 4096;
export const MAX_WORDS = 64;
const WORD_CHAR = /^[A-Za-z0-9_@%+=:,./\-*?[\]{}!~^$#&()<>|]$/;
// A control character, or half of a surrogate pair that UTF-8 cannot carry: refused in every word, named or not.
const CONTROL = /[\u0000-\u0008\u000a-\u001f\u007f-\u009f]|\p{Cs}/u;
const NAME_RE = /^[A-Za-z][A-Za-z0-9_-]*$/;
const PLAIN_WORDS = 'a redis command is plain words made of letters, digits and _ @ % + = : , . / - * ? [ ] { } ! ~ ^ $ # & ( ) < > |, '
  + 'and another character only in a word that a rule names; no rule of this target names it';
const NOT_NAMED = 'no rule of this target names it';
const WITH_SUBCOMMANDS = ['ACL', 'CLIENT', 'CLUSTER', 'COMMAND', 'CONFIG', 'FUNCTION', 'LATENCY', 'MEMORY', 'MODULE', 'OBJECT', 'PUBSUB',
  'SCRIPT', 'SLOWLOG', 'XGROUP', 'XINFO'];

const GROUPS = {
  code: { short: 'runs server code', why: 'it runs code on the server' },
  server: { short: 'server-wide command', why: 'it changes the whole server or all of its data' },
  blocking: { short: 'blocking command', why: 'it blocks or never returns' },
  connection: { short: 'connection command', why: 'ksproxy sets up the connection itself' },
};
// The commands that are refused unless a rule names the command name.
const NEVER = new Map(Object.entries({
  code: ['EVAL', 'EVALSHA', 'EVAL_RO', 'EVALSHA_RO', 'FCALL', 'FCALL_RO', 'FUNCTION', 'SCRIPT', 'MODULE', 'DEBUG', 'TFCALL', 'TFCALLASYNC',
    'TFUNCTION', 'PFDEBUG', 'PFSELFTEST'],
  server: ['SHUTDOWN', 'FLUSHALL', 'FLUSHDB', 'SWAPDB', 'REPLICAOF', 'SLAVEOF', 'FAILOVER', 'MIGRATE', 'RESTORE', 'RESTORE-ASKING', 'SAVE', 'BGSAVE',
    'BGREWRITEAOF', 'REPLCONF'],
  blocking: ['MONITOR', 'SUBSCRIBE', 'PSUBSCRIBE', 'SSUBSCRIBE', 'WAIT', 'WAITAOF', 'BLPOP', 'BRPOP', 'BLMOVE', 'BRPOPLPUSH',
    'BZPOPMIN', 'BZPOPMAX', 'BLMPOP', 'BZMPOP'],
  connection: ['AUTH', 'HELLO', 'RESET', 'QUIT', 'SELECT', 'MULTI', 'EXEC', 'WATCH', 'DISCARD'],
}).flatMap(([group, names]) => names.map((name) => [name, GROUPS[group]])));
// The commands allowed with one of these subcommands, and with another one only when a rule names it.
const ONLY = {
  CLUSTER: ['INFO', 'NODES', 'SLOTS', 'SHARDS', 'MYID'],
  CONFIG: ['GET'],
  ACL: ['WHOAMI'],
  CLIENT: ['INFO', 'ID', 'GETNAME'],
};
const BLOCKING_READS = ['XREAD', 'XREADGROUP'];
// A CONFIG GET argument that is a pattern, or a name that holds one of these, can return a credential of the server
// (requirepass, masterauth, masteruser, the TLS key passphrases). ksproxy hides only the values of the target's own
// secrets: requirepass is hidden only where it equals the target's password, so a target that logs in as another
// user, or whose password differs, shows the default user's password once a rule names CONFIG GET requirepass.
const CONFIG_PATTERN = /[*?[\\]/;
const CONFIG_SECRET_WORDS = ['pass', 'auth', 'masteruser'];
// The words after which the server sends no reply, or no reply that ksproxy can read: each call reads exactly one
// reply to the command, so these could only fail or wait until the time limit, whatever a rule says. A word rule that
// names one gets a warning at start and check, with needs.
const NO_REPLY = 'the server sends no reply to it';
const NO_REPLY_SHORT = 'no single reply';

// Only the ASCII letters a to z in capitals, as redis compares names: toUpperCase would turn some other letters into
// ASCII ones (the ligature U+FB02 into FL, U+017F into S, U+0131 into I), so that they would name a command word.
function asciiUpper(word) {
  return word.replace(/[a-z]+/g, (letters) => letters.toUpperCase());
}

function describeChar(ch) {
  const code = ch.codePointAt(0);
  if (code < 0x21 || code > 0x7e) return `U+${code.toString(16).toUpperCase().padStart(4, '0')}`;
  return `"${ch}"`;
}

const characterRefusal = (ch, why) => ({ reason: `character ${describeChar(ch)} is not allowed: ${why}`, short: `character ${describeChar(ch)} not allowed` });

// The words of the command as given, or AllowError(reason, short): a string of at most 4096 bytes, 1 to 64 words split
// on spaces and tabs, and no control character in any word. The other characters are wordsRefusal's.
export function readCommand(command) {
  if (typeof command !== 'string') throw new AllowError('command must be a string', 'invalid command');
  if (Buffer.byteLength(command) > MAX_COMMAND_BYTES) {
    throw new AllowError(`command is longer than ${MAX_COMMAND_BYTES} bytes`, 'command too long');
  }
  const words = command.split(/[ \t]+/).filter(Boolean);
  if (words.length === 0) throw new AllowError('command is empty', 'empty command');
  if (words.length > MAX_WORDS) throw new AllowError(`command has more than ${MAX_WORDS} words`, 'too many words');
  const control = CONTROL.exec(command);
  if (control !== null) {
    const { reason, short } = characterRefusal(control[0], 'a redis command cannot hold a control character, whatever the rules say');
    throw new AllowError(reason, short);
  }
  return words;
}

// null, or the refusal of a character outside the plain set in a word that no rule names, or of a first word that is
// not a command name. named[i] is true when the rule names word i; a missing entry counts as not named.
export function wordsRefusal(words, named = []) {
  const odd = words.find((word, i) => named[i] !== true && ![...word].every((c) => WORD_CHAR.test(c)));
  if (odd !== undefined) return characterRefusal([...odd].find((c) => !WORD_CHAR.test(c)), PLAIN_WORDS);
  if (!NAME_RE.test(words[0])) {
    return { reason: 'the first word must be a command name made of letters, digits, "_" and "-"', short: 'invalid command name' };
  }
  return null;
}

// The command name in capitals (ASCII letters only), and the subcommand too when the command has subcommands. Used on the words of a
// command and on the words of a word rule alike.
export function normalizeWords(words) {
  const out = [...words];
  out[0] = asciiUpper(out[0]);
  if (out.length > 1 && WITH_SUBCOMMANDS.includes(out[0])) out[1] = asciiUpper(out[1]);
  return out;
}

function listOf(names) {
  return names.length === 1 ? names[0] : `${names.slice(0, -1).join(', ')} and ${names[names.length - 1]}`;
}

// The first argument of CONFIG GET (words from index 2) that is a pattern or names a credential and that the rule does
// not open, in lower case, or undefined. A rule opens it when it names CONFIG, GET and that argument.
function configSecret(words, named) {
  const opened = (i) => named[0] === true && named[1] === true && named[i] === true;
  const index = words.findIndex((arg, i) => {
    const lower = arg.toLowerCase();
    return i >= 2 && !opened(i) && (CONFIG_PATTERN.test(lower) || CONFIG_SECRET_WORDS.some((word) => lower.includes(word)));
  });
  return index === -1 ? undefined : words[index].toLowerCase();
}

// The words, in capitals, that make the server send no single reply that ksproxy can read, or null: SYNC and PSYNC (a
// raw copy of the data, which the reader cannot read, after the first reply of PSYNC or in place of a reply of SYNC),
// CLIENT REPLY OFF and SKIP, and REPLCONF with ACK or GETACK (no reply at all).
function noReply(words) {
  const upper = words.map(asciiUpper);
  const found = (what, why) => ({ what, why, needs: sayText('redisUnread', { what }) });
  if (upper[0] === 'SYNC' || upper[0] === 'PSYNC') return found(upper[0], 'the server answers it with a raw copy of its data, not with a reply');
  if (upper[0] === 'CLIENT' && upper[1] === 'REPLY' && ['OFF', 'SKIP'].includes(upper[2])) return found(`CLIENT REPLY ${upper[2]}`, NO_REPLY);
  const ack = upper[0] === 'REPLCONF' ? upper.slice(1).find((word) => word === 'ACK' || word === 'GETACK') : undefined;
  return ack === undefined ? null : found(`REPLCONF ${ack}`, NO_REPLY);
}

// null, or { reason, short } when the command is refused whatever the rules say (noReply, with needs for the warning), or is a closed command that
// the rule does not open. named[i] is true when the rule names word i: a command of NEVER opens when its name is
// named, a subcommand outside ONLY when the name and the subcommand are, a CONFIG GET argument when CONFIG, GET and
// the argument are, and BLOCK of XREAD or XREADGROUP when the name and every BLOCK word are.
export function fixedRefusal(words, named = []) {
  const transport = noReply(words);
  if (transport !== null) {
    return {
      reason: `${transport.what} is never allowed on a redis target, whatever the rules say: ksproxy reads one reply to each command, and ${transport.why}`,
      short: NO_REPLY_SHORT,
      needs: transport.needs,
    };
  }
  const name = asciiUpper(words[0]);
  const closed = (what, why, short) => ({ reason: `${what} is not allowed here: ${why}, and ${NOT_NAMED}`, short });
  const group = NEVER.get(name);
  if (group !== undefined) return named[0] === true ? null : closed(name, group.why, group.short);
  const only = ONLY[name];
  if (only !== undefined) {
    const sub = words.length > 1 ? asciiUpper(words[1]) : null;
    if (sub === 'GET' && name === 'CONFIG') {
      const secret = configSecret(words, named);
      if (secret === undefined) return null;
      return closed(`CONFIG GET ${clip(secret, 40)}`, 'a pattern or a name that holds pass, auth or masteruser can return credentials', 'config pattern or credential refused');
    }
    if (sub !== null && only.includes(sub)) return null;
    if (named[0] === true && (sub === null || named[1] === true)) return null;
    const allowed = only.map((s) => `${name} ${s}`);
    return closed(sub === null ? `${name} without a subcommand` : `${name} ${sub}`, `of ${name} only ${listOf(allowed)} ${allowed.length === 1 ? 'is' : 'are'} open to every rule`, 'subcommand not allowed');
  }
  if (BLOCKING_READS.includes(name)) {
    const blocks = words.flatMap((word, i) => (asciiUpper(word) === 'BLOCK' ? [i] : []));
    if (blocks.length > 0 && !(named[0] === true && blocks.every((i) => named[i] === true))) {
      return closed(`${name} with BLOCK`, GROUPS.blocking.why, GROUPS.blocking.short);
    }
  }
  return null;
}

// The refusal of the words of a command (as given) and of its normalised words for what the rule names, or null.
export function commandRefusal(given, words, named = []) {
  return wordsRefusal(given, named) ?? fixedRefusal(words, named);
}

// null when the rule does not match the normalised words or has no such way of matching, else for each word whether
// way number way of the rule names it. A word rule (one way) is normalised the same way first, so the command name and
// the subcommand are named without regard to the case of a to z; a regex rule is tried on the normalised words joined
// by single spaces and names the words that the way writes, as they are. The shared matcher does the rest: * one
// word, ... the rest, \* a literal star word, a star inside a word literal.
export function matchCommandNamed(words, rule, way = 0) {
  if (isRegexRule(rule)) return matchNamed(words, rule, way);
  return matchNamed(words, normalizeWords(rule.trim().split(/\s+/)).join(' '), way);
}

// The whole words of the plain start of a regex rule, or null when that is not sure: no bar in the pattern, and no word, or an
// empty word, in the start. The plain start is letters, digits, "_", "-" and spaces up to the first other character; a word
// there is whole when a space follows it, or the end of the pattern. A last character with a quantifier after it does not
// count.
function plainStartWords(rule) {
  const source = regexSource(rule);
  if (source.includes('|')) return null;
  let plain = /^[A-Za-z0-9_ -]*/.exec(source)[0];
  if (/^[?*+{]/.test(source.slice(plain.length))) plain = plain.slice(0, -1);
  const pieces = plain.split(' ');
  const words = plain.length === source.length ? pieces : pieces.slice(0, -1);
  return words.length === 0 || words.includes('') ? null : words;
}

// The needs text of a regex rule that can never allow anything because every command it matches starts with words of
// the transport list, or null when that is not sure. Only the plain start of a pattern with no "|" counts (plainStartWords),
// and the command name and the subcommand must be written in capitals, as the pattern sees them.
export function regexRuleNeeds(rule) {
  if (!isRegexRule(rule)) return null;
  const words = plainStartWords(rule);
  if (words === null) return null;
  if (normalizeWords(words).some((word, i) => word !== words[i])) return null;
  const transport = noReply(words);
  return transport === null ? null : transport.needs;
}

// The alternatives of a pattern text at the top level, split at the bars outside a group, a class and an escape.
function topAlternatives(text) {
  const parts = [];
  let depth = 0;
  let inClass = false;
  let from = 0;
  for (let i = 0; i < text.length; i += 1) {
    const ch = text[i];
    if (ch === '\\') i += 1;
    else if (inClass) inClass = ch !== ']';
    else if (ch === '[') inClass = true;
    else if (ch === '(') depth += 1;
    else if (ch === ')') depth -= 1;
    else if (ch === '|' && depth === 0) {
      parts.push(text.slice(from, i));
      from = i + 1;
    }
  }
  parts.push(text.slice(from));
  return parts;
}

// The index of the bracket that closes the group that opens at the start of text (a pattern that compiles has one).
function groupEnd(text) {
  let depth = 0;
  let inClass = false;
  let i = 0;
  for (; i < text.length; i += 1) {
    const ch = text[i];
    if (ch === '\\') i += 1;
    else if (inClass) inClass = ch !== ']';
    else if (ch === '[') inClass = true;
    else if (ch === '(') depth += 1;
    else if (ch === ')' && (depth -= 1) === 0) break;
  }
  return i;
}

const OPTIONAL = /^(?:[?*]|\{0)/;
const PLAIN_GROUP = /^\((\?:|\?<[A-Za-z_][A-Za-z0-9_]*>)?/;

// True when every match of this alternative must begin with a literal letter a to z: after an optional ^, a letter that is
// not made optional, or a plain group (round, ?: or a name) that is not made optional and whose alternatives all do. A group
// of another kind ((?i: and the look-around groups) is not sure, so false.
function beginsSmall(alternative) {
  const text = alternative.startsWith('^') ? alternative.slice(1) : alternative;
  if (/^[a-z]/.test(text)) return !OPTIONAL.test(text.slice(1));
  const head = PLAIN_GROUP.exec(text);
  if (head === null || (head[1] === undefined && text[1] === '?')) return false;
  const end = groupEnd(text);
  if (OPTIONAL.test(text.slice(end + 1))) return false;
  return topAlternatives(text.slice(head[0].length, end)).every(beginsSmall);
}

// Whether a regex rule can never match because every command it matches would have to begin with a small letter a to z
// (every top-level alternative of the pattern begins with one, see beginsSmall), or because its plain start writes the
// command name, or the subcommand of a command that has subcommands, with such a letter: a regex rule sees both in capitals.
// True only when that is sure.
export function regexRuleCase(rule) {
  if (!isRegexRule(rule)) return false;
  if (topAlternatives(regexSource(rule)).every(beginsSmall)) return true;
  const words = plainStartWords(rule);
  if (words === null) return false;
  if (/[a-z]/.test(words[0])) return true;
  return WITH_SUBCOMMANDS.includes(words[0]) && words.length > 1 && /[a-z]/.test(words[1]);
}

// The everyday command names, used only for the warning of regexRuleWord, never for a decision.
const COMMON = ['GET', 'SET', 'DEL', 'MGET', 'MSET', 'KEYS', 'SCAN', 'TYPE', 'INFO', 'EXPIRE', 'TTL', 'INCR', 'DECR', 'HGET', 'HSET', 'HGETALL', 'HDEL',
  'LPUSH', 'RPUSH', 'LPOP', 'RPOP', 'LRANGE', 'SADD', 'SREM', 'SMEMBERS', 'ZADD', 'ZRANGE', 'ZREM', 'PUBLISH', 'SUBSCRIBE', 'FLUSHDB', 'FLUSHALL', 'EVAL',
  'UNLINK', 'RENAME', 'EXISTS', 'APPEND', 'GETDEL', 'PING', 'ECHO', 'SORT', 'TIME', 'DBSIZE'];
// The command names that the kind has lists for, and the everyday ones.
const KNOWN = new Set([...NEVER.keys(), ...Object.keys(ONLY), ...WITH_SUBCOMMANDS, ...BLOCKING_READS, 'SYNC', 'PSYNC', ...COMMON]);
// A flags group that turns the flag i on: letters with an i before the minus or the colon, as (?i: and (?si:.
const IGNORE_CASE = /\(\?[a-z]*i[a-z]*[-:]/;

// The first whole word in small letters that a regex rule writes and that is a command name of the kind, or null: a word is
// a run of letters, digits, "_" and "-". A reference to a group (\k<NAME>), an escape, the inside of a class and the name
// of a group ((?<NAME>) are skipped. Not looked at when the pattern, so read, holds a flags group that turns on i
// (IGNORE_CASE), and a word is not given when the pattern also writes it in capitals. Such a rule can match that word
// only as another word of the command, such as a key.
export function regexRuleWord(rule) {
  if (!isRegexRule(rule)) return null;
  const text = regexSource(rule).replace(/\\k<[^>]*>|\\./g, ' ').replace(/\[[^\]]*\]/g, ' ');
  if (IGNORE_CASE.test(text)) return null;
  const runs = text.replace(/\(\?<[A-Za-z_$][\w$]*>/g, '(').match(/[A-Za-z0-9_-]+/g) ?? [];
  return runs.find((run) => run === run.toLowerCase() && /[a-z]/.test(run) && KNOWN.has(run.toUpperCase()) && !runs.includes(run.toUpperCase())) ?? null;
}
