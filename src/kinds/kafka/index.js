import fs from 'node:fs';
import path from 'node:path';
import {
  allowWarnings, decideNamed, describeAllow, fieldWarnings, isRegexRule, markedWith, plainWordsRefusal, readerTrace, regexSource,
  splitCommand,
} from '../../rules/allowlist.js';
import { blockRefusal, blockWarnings, describeBlock } from '../../rules/block.js';
import { isSecretRef } from '../../secrets/secret-file.js';
import { readLimitedFile } from '../../inventory/trust.js';
import {
  InventoryError, absolutePath, checkAllow, checkBlock, checkKeys, checkReview,
} from '../../inventory/checks.js';
import { clip } from '../../cli/text.js';
import { REVIEWED } from '../shared.js';
import {
  PLAIN_WORDS, hasLookaround, matchNamedFlags, resolveProgram, withArgv,
} from '../command/index.js';
import { neverBlocksText, ruleWords } from '../command/block-words.js';
import { runClient } from '../engines/command.js';
import { DOCTOR_MAX_BYTES, clientVerdict, hiddenOf, shown } from '../engines/doctor.js';
import { ICONS } from '../icons.js';

const KAFKA_KEYS = ['name', 'bootstrap', 'clientConfig', 'binDir', 'writes', 'description', 'allow', 'block', 'review'];
const PROGRAMS = new Map([
  ['topics', 'kafka-topics'],
  ['groups', 'kafka-consumer-groups'],
  ['configs', 'kafka-configs'],
  ['acls', 'kafka-acls'],
  ['log-dirs', 'kafka-log-dirs'],
  ['broker-api-versions', 'kafka-broker-api-versions'],
]);
const FIRST_WORDS = [...PROGRAMS.keys()].join(', ');
// The most of a client file that is read for its password values.
const CLIENT_FILE_MAX_BYTES = 1024 * 1024;
const HOST_PORT = /^([A-Za-z0-9.][A-Za-z0-9.-]{0,252}):([1-9][0-9]{0,4})$/;
const MAX_PORT = 65535;
// The options of the Kafka clients whose value is a server, a file, a configuration or a property. A start of one of
// these names, even of one letter, is that option too, since a client takes any start of an option as that option.
const FIXED_OPTIONS = [
  'bootstrap-server', 'bootstrap-controller', 'broker-list', 'command-config', 'config', 'config-file', 'zookeeper', 'zk-tls-config-file',
  'admin.config', 'consumer.config', 'producer.config', 'consumer-property', 'producer-property', 'command-property', 'property',
  'producer-props', 'authorizer-properties', 'formatter-config', 'formatter-property', 'reader-property', 'add-config-file',
  'delete-config-file', 'offsets-file', 'offset-json-file', 'from-file', 'files', 'reassignment-json-file', 'topics-to-move-json-file',
  'path-to-json-file', 'truststore', 'keystore',
];
const FILE_LIKE = /file|config|propert|props/;
// An option that sets properties may take several values: every word after it up to the next word with "-".
const SEVERAL_VALUES = /propert|props/;
const WRITE_FLAGS = [
  'create', 'delete', 'alter', 'add', 'remove', 'add-config', 'delete-config', 'reset-offsets', 'delete-offsets', 'execute', 'partitions',
  'replication-factor', 'replica-assignment', 'force', 'delete-records', 'to-earliest', 'to-latest', 'to-offset', 'to-datetime',
  'to-current', 'shift-by', 'by-duration',
];
const FILE_LIKE_OK = ['entity-type', 'entity-name', 'entity-default', 'describe', 'all', ...WRITE_FLAGS];
// The whole options of the six clients whose names are starts of a name of FIXED_OPTIONS, each with the first word of
// the one client that has it: --consumer, --producer and --authorizer of kafka-acls, --broker of kafka-configs, --offsets
// of kafka-consumer-groups. For that client it is that option; for any other client it is a start of a fixed name.
const WHOLE_OPTIONS = new Map([['consumer', 'acls'], ['producer', 'acls'], ['authorizer', 'acls'], ['broker', 'configs'], ['offsets', 'groups']]);
// Options that Kafka clients share and that never carry a server, a file or a configuration. Such a name is that option,
// never a start of a fixed name (--topic is not taken for --topics-to-move-json-file), except for a client of
// NOT_EVERYDAY.
const EVERYDAY_OPTIONS = [
  'topic', 'group', 'partition', 'partitions', 'max-messages', 'from-beginning', 'timeout-ms', 'replication-factor', 'entity-name', 'entity-type',
  'formatter',
];
// The first word of a client that has no option of an everyday name but a fixed option that the name starts, with those
// names: kafka-reassign-partitions has no --topic and takes it as --topics-to-move-json-file.
const NOT_EVERYDAY = new Map([['reassign-partitions', ['topic']]]);
const NAME_FLAGS = ['--topic', '--group', '--entity-name', '--principal'];
const MIN_ABBREVIATION = 2;
const PATH_START = /^[/~.]/;
// A first word outside the table that a rule may name: ksproxy runs the client kafka-WORD for it.
const CLIENT_WORD = /^[a-z0-9][a-z0-9-]*$/;
const WRITES_NEEDED = 'set "writes": true on the target';
const FIRST_WORD_REASON = 'the first word of a kafka rule is a client name of small letters, digits and "-" that starts with a letter or a digit';
// The options that ksproxy gives to every client: they choose the server and the credentials file of the target.
const KSPROXY_OPTIONS = ['bootstrap-server', 'command-config'];
const CLIENT_NOT_PROGRAM = 'the first word of a kafka command is the client name without "kafka-", such as topics';
const NO_RULE = 'no rule of this target names it';
// The clients found at a call, for a first word that only a regex rule names, by the programs object of the target.
const lateClients = new WeakMap();

// The client program of a first word: from the table, else kafka-WORD.
const clientName = (word) => PROGRAMS.get(word) ?? `kafka-${word}`;

// A word that starts with "-" is an option: its name is the text after the dashes up to a "=", in lower case.
const optionName = (word) => (word.startsWith('-') ? word.toLowerCase().split('=')[0].replace(/^-+/, '') : null);

const refuse = (reason, short) => ({ allowed: false, reason, short });

// The first words outside the table that the word rules name, in rule order, once each: their clients are looked for
// when the target opens.
function namedFirstWords(allow) {
  const firsts = allow.filter((rule) => !isRegexRule(rule)).map((rule) => rule.trim().split(/\s+/)[0]);
  return [...new Set(firsts.filter((word) => CLIENT_WORD.test(word) && !PROGRAMS.has(word)))];
}

function checkBootstrap(value, where) {
  const entries = typeof value === 'string' ? value.split(',') : [];
  const valid = (entry) => {
    const match = HOST_PORT.exec(entry);
    return match !== null && Number(match[2]) <= MAX_PORT;
  };
  if (entries.length === 0 || !entries.every(valid)) {
    throw new InventoryError(`${where}: bootstrap: must be one or more host:port joined by commas (a host of letters, digits, dots and "-" that does not start with "-", and a port from 1 to 65535)`);
  }
  return value;
}

// An optional file or folder: absolute or after ~/, expanded and normalised; null when left out.
const optionalPath = (value, at) => (value === undefined ? null : path.resolve(absolutePath(value, at)));

function checkWrites(value, where) {
  if (value === undefined) return false;
  if (typeof value !== 'boolean') throw new InventoryError(`${where}: writes: must be true or false`);
  return value;
}

// A regex rule is matched as on a command target: a flag written inside a lookaround would count as written by the
// pattern, so such a rule is refused here.
function checkKafkaAllow(entry, where) {
  if (entry.allow === 'any') {
    throw new InventoryError(`${where}: allow: "any" is not supported for kafka targets; list the commands`);
  }
  const allow = checkAllow(entry, where, { any: false });
  allow.forEach((rule, i) => {
    if (isRegexRule(rule) && hasLookaround(regexSource(rule))) {
      throw new InventoryError(`${where}: allow[${i}]: a regex rule of a kafka target may not use a lookaround, (?= (?! (?<= or (?<!, because ksproxy could not tell which options the rule allows`);
    }
  });
  return allow;
}

function isRegularFile(file) {
  try {
    return fs.statSync(file).isFile();
  } catch {
    return false;
  }
}

// The client for a name: the bare name, then the name with .sh, in the folder or on the PATH of ksproxy start.
function findClient(name, binDir, env) {
  for (const file of [name, `${name}.sh`]) {
    const resolved = resolveProgram(binDir === null ? file : path.join(binDir, file), env);
    if (resolved.program !== undefined) return resolved.program;
  }
  return undefined;
}

// A text of a .properties file with its escapes read, as Java reads them.
const unescaped = (text) => text.replace(/\\(u[0-9a-fA-F]{4}|.)/g, (all, after) => (
  after.length > 1 ? String.fromCharCode(Number.parseInt(after.slice(1), 16)) : { t: '\t', n: '\n', r: '\r', f: '\f' }[after] ?? after
));

// Whether a line goes on in the next one: it ends with an odd number of "\".
function continued(line) {
  let at = line.length;
  while (line[at - 1] === '\\') at -= 1;
  return (line.length - at) % 2 === 1;
}

// The properties of a .properties text as Java reads them, each as [key, value as written]: comment lines left out,
// continued lines joined, the key up to the first "=", ":" or blank that no "\" stands before.
function properties(text) {
  const lines = text.split(/\r\n|\r|\n/);
  const found = [];
  const start = (line) => (line ?? '').replace(/^[ \t\f]+/, '');
  for (let i = 0; i < lines.length; i += 1) {
    let line = start(lines[i]);
    if (line === '' || line.startsWith('#') || line.startsWith('!')) continue;
    while (continued(line)) {
      i += 1;
      line = `${line.slice(0, -1)}${start(lines[i])}`;
    }
    const [, key, value] = /^((?:\\.|[^\\=: \t\f])*)[ \t\f]*[=:]?[ \t\f]*(.*)$/s.exec(line);
    found.push([unescaped(key), value]);
  }
  return found;
}

// The password values of a client file: of the properties whose name holds password, secret or token, and each quoted
// password of a JAAS line. Each as written and with its escapes read.
function propertySecrets(text) {
  const all = properties(text);
  const values = all.filter(([key]) => /password|secret|token/i.test(key)).flatMap(([, value]) => [value, unescaped(value)]);
  const quoted = all.flatMap(([, value]) => [...unescaped(value).matchAll(/(?:password|secret|token)\s*=\s*"((?:\\.|[^"\\])+)"/gi)])
    .flatMap(([, found]) => [found, unescaped(found)]);
  return [...new Set([...values, ...quoted].map((value) => value.trimEnd()).filter((value) => value !== ''))];
}

// propertySecrets of the client file at file: none without a file, or for one that cannot be read, which the client
// cannot use either.
function filePasswords(file) {
  if (file === null) return [];
  try {
    return propertySecrets(readLimitedFile(file, { maxBytes: CLIENT_FILE_MAX_BYTES }).toString('utf8'));
  } catch {
    return [];
  }
}

// What the target needs on this machine: { programs, missing } or { error }. programs maps a first word to a path.
function locate(target, env) {
  // One from a source is written when the target opens.
  if (target.clientConfig !== null && !isSecretRef(target.clientConfig) && !isRegularFile(target.clientConfig)) {
    return { error: `clientConfig ${target.clientConfig} is not a regular file that exists` };
  }
  const programs = {};
  const missing = [];
  const words = [...PROGRAMS.keys(), ...namedFirstWords(target.allow)];
  for (const word of words) {
    const found = findClient(clientName(word), target.binDir, env);
    if (found === undefined) missing.push(clientName(word));
    else programs[word] = found;
  }
  if (missing.length === words.length) {
    return { error: `none of the Kafka client programs was found ${target.binDir === null ? 'on PATH' : `in ${target.binDir}`}` };
  }
  return { programs, missing };
}

// An option that changes the server or the client configuration or names a file, a configuration or a property, and a
// start of a name of FIXED_OPTIONS, even of one letter, which a client takes as an abbreviation. Not a start: a name of
// EVERYDAY_OPTIONS but for a client of NOT_EVERYDAY that lists it, a whole option of WHOLE_OPTIONS for its own client, and, for the six clients of the table, whose
// options are known, a name of FILE_LIKE_OK and a write flag or its start: --del or --add-c is a write flag, which needs
// writes on and the rule's own place, and a client refuses an abbreviation that two of its options start with.
function isFixedOption(word, first) {
  const name = optionName(word);
  if (name === null || name === '') return false;
  if (FIXED_OPTIONS.some((fixed) => name.startsWith(fixed)) || (FILE_LIKE.test(name) && !FILE_LIKE_OK.includes(name))) return true;
  const everyday = EVERYDAY_OPTIONS.includes(name) && !(NOT_EVERYDAY.get(first) ?? []).includes(name);
  const whole = everyday || WHOLE_OPTIONS.get(name) === first
    || (PROGRAMS.has(first) && (isWriteFlag(word) || FILE_LIKE_OK.includes(name)));
  return !whole && FIXED_OPTIONS.some((fixed) => fixed.startsWith(name));
}

// Whether an option of the fixed list may take several values: its name, or a fixed name that it starts, sets properties.
function severalValues(word) {
  const name = optionName(word);
  return SEVERAL_VALUES.test(name) || FIXED_OPTIONS.some((fixed) => fixed.startsWith(name) && SEVERAL_VALUES.test(fixed));
}

// A write flag, or an abbreviation of one: a name of at least MIN_ABBREVIATION characters that starts a write flag.
// The list is for the six clients of the table only: no option that they read without writing starts a write flag, so
// an abbreviation can never slip past. A client outside the table needs writes whatever its flags.
function isWriteFlag(word) {
  const name = optionName(word);
  return name !== null && name.length >= MIN_ABBREVIATION && WRITE_FLAGS.some((flag) => flag.startsWith(name));
}

// The option of KSPROXY_OPTIONS that a word gives, in any form: the name, a name that starts with it (with "=" and a
// value too), or a start of it, which a client may take as an abbreviation. undefined for any other word.
function ksproxyOption(word) {
  const name = optionName(word);
  if (name === null || name === '') return undefined;
  return KSPROXY_OPTIONS.find((option) => name.startsWith(option) || option.startsWith(name));
}

const looksLikePath = (text) => text.includes('/') && (PATH_START.test(text) || text.split('/').includes('..'));

// A word, or the value after its "=", that points at a file on this machine. For a client of the table, a name that
// follows --topic, --group, --entity-name or --principal (or is written after one with "=") may hold a "/"; a client
// outside the table may read such an option as another, such as a file, so its value is judged as any other.
function isPathWord(word, i, words) {
  const [flag, ...value] = word.split('=');
  const names = PROGRAMS.has(words[0])
    && (NAME_FLAGS.includes(flag.toLowerCase()) || NAME_FLAGS.includes((words[i - 1] ?? '').toLowerCase()));
  return !names && (looksLikePath(word) || looksLikePath(value.join('=')));
}

// Whether the option of the fixed list at words[i] is opened by what one way names: the option and its values. The value
// is the next word, or a part of the option's own word after "="; an option that sets properties takes every word after
// it up to the next word that starts with "-". The option as the last word needs only itself. A value that the rule
// leaves open could send the client to a server or a file that the agent chooses.
function fixedOpen(words, named, i) {
  let end = i + 1;
  if (severalValues(words[i])) {
    while (end < words.length && !words[end].startsWith('-')) end += 1;
  } else if (!words[i].includes('=') && end < words.length) {
    end += 1;
  }
  return named[i] === true && named.slice(i + 1, end).every((one) => one === true);
}

// The needs of a fixed option that the rule names without its value; for an option that takes several values, the option
// without a value glued to it, of which every value must be written.
const valueNeeds = (word) => (severalValues(word)
  ? `write every value of "${word.split('=')[0]}" in the rule`
  : `write the value of "${word}" in the rule`);

// The checks of the words of a call that know what a rule names: null or a refusal. A word that the rule names passes
// the checks of plain characters, of the first word, of the fixed options, of paths and of argument files; a write flag
// needs writes on, and the refusal says so when a rule names it.
function wordsRefusal(target, words, named) {
  const plain = plainWordsRefusal(words, named);
  if (plain !== null) return plain;
  // An option that ksproxy sets is refused for every rule, so it is the reason before any other.
  const given = words.findIndex((word) => ksproxyOption(word) !== undefined);
  if (given !== -1) {
    const reason = `the option --${ksproxyOption(words[given])} is set by ksproxy for this target and cannot be given`;
    return { reason, short: 'set by ksproxy', ...(named[given] ? { needs: reason } : {}) };
  }
  const [first] = words;
  if (!PROGRAMS.has(first)) {
    if (named[0] !== true) {
      return { reason: `unknown kafka command "${clip(first, 64)}": the first word is not one of ${FIRST_WORDS}: ${NO_RULE}`, short: 'unknown kafka command' };
    }
    if (!CLIENT_WORD.test(first)) {
      return { reason: `unknown kafka command "${clip(first, 64)}": a first word that a rule names must start with a lower case letter or a digit and hold only lower case letters, digits and "-"`, short: 'unknown kafka command', needs: FIRST_WORD_REASON };
    }
  }
  const free = (test) => words.find((word, i) => named[i] !== true && test(word, i, words));
  const fixedAt = words.findIndex((word, i) => isFixedOption(word, first) && !fixedOpen(words, named, i));
  if (fixedAt !== -1) {
    const fixed = words[fixedAt];
    return {
      reason: `"${fixed}" changes the server or the client configuration, or names a file, a configuration or a property: a rule must write the option and its value`,
      short: 'fixed option refused',
      ...(named[fixedAt] ? { needs: valueNeeds(fixed) } : {}),
    };
  }
  const pathWord = free(isPathWord);
  if (pathWord !== undefined) {
    return { reason: `"${pathWord}" looks like a path on this machine, a word with a "/" that starts with "/", "~" or "." or holds a ".." part: ${NO_RULE}`, short: 'path refused' };
  }
  const argumentFile = free((word) => word.startsWith('@'));
  if (argumentFile !== undefined) {
    return { reason: `"${argumentFile}" looks like an argument file, a word that starts with "@": ${NO_RULE}`, short: 'path refused' };
  }
  // ksproxy does not know what a client outside the table does: even a consumer stores the position of its group and
  // may create a topic. So every such client needs writes.
  if (!PROGRAMS.has(first)) {
    if (target.writes) return null;
    return { reason: `the client ${clientName(first)} can change the cluster and writes are off for this target`, short: 'writes are off', needs: WRITES_NEEDED };
  }
  const write = words.findIndex(isWriteFlag);
  if (write !== -1 && !target.writes) {
    return { reason: `"${words[write]}" is a write flag and writes are off for this target`, short: 'writes are off', ...(named[write] ? { needs: WRITES_NEEDED } : {}) };
  }
  return null;
}

// A regex rule that is plain words with one space between them: each word written out (letters, digits, _ @ % = : , / -
// and an escaped dot, plus or minus) or \S+.
const PLAIN_TOKEN = /^(?:[A-Za-z0-9_@%=:,/-]|\\[.+-])+$/;
const OPEN_TOKEN = '\\S+';

// The warnings of the regex rules that never allow anything because they name an option of the fixed list and leave its
// value open: only a rule of plain words (PLAIN_TOKEN or OPEN_TOKEN) whose first word is written out, with an option
// that takes one value right before \S+. Every command such a rule matches has that option, named, and an open value.
// For any other pattern ksproxy cannot tell, and gives no warning.
function openValueWarnings(allow) {
  return allow.flatMap((rule, n) => {
    if (!isRegexRule(rule)) return [];
    const tokens = regexSource(rule).split(' ');
    if (tokens[0] === OPEN_TOKEN || !tokens.every((token) => token === OPEN_TOKEN || PLAIN_TOKEN.test(token))) return [];
    const words = tokens.map((token) => token.replace(/\\(.)/g, '$1'));
    const option = words.find((word, i) => i > 0 && tokens[i] !== OPEN_TOKEN && tokens[i + 1] === OPEN_TOKEN && !word.includes('=')
      && isFixedOption(word, words[0]) && ksproxyOption(word) === undefined && !severalValues(word));
    return option === undefined ? [] : [`allow[${n}]: this rule never allows anything: ${valueNeeds(option)}`];
  });
}

// The client of a first word, looked for at this call when only a regex rule names it; kept once found.
function lateClient(target, word, env) {
  let found = lateClients.get(target.programs);
  if (found === undefined) {
    found = new Map();
    lateClients.set(target.programs, found);
  }
  if (!found.has(word)) {
    const program = findClient(clientName(word), target.binDir, env);
    if (program !== undefined) found.set(word, program);
  }
  return found.get(word);
}

// The client that perform runs for a first word: the one of the target, else the one a call found, else looked up
// again, so that a copy of the target works too. Only own entries count: constructor or __proto__ is not a client.
function clientOf(target, word, env) {
  if (Object.hasOwn(target.programs, word)) return target.programs[word];
  return lateClients.get(target.programs)?.get(word) ?? findClient(clientName(word), target.binDir, env);
}

// A first word whose client is missing: null or the refusal. The six and the words that a word rule names were looked
// for when the target opened; any other was named by a regex rule and is looked for now.
function clientRefusal(target, word, env) {
  if (Object.hasOwn(target.programs, word)) return null;
  if (PROGRAMS.has(word) || namedFirstWords(target.allow).includes(word)) {
    return { reason: `the client ${clientName(word)} was not found when this target opened, so ${word} cannot be used`, short: 'client not found' };
  }
  if (lateClient(target, word, env) !== undefined) return null;
  return { reason: `the client ${clientName(word)} was not found, so ${word} cannot be used`, short: 'client not found' };
}

// A write flag of a client of the table that the rule does not name where it stands. When no rule matched: a wildcard
// never takes a flag, and a reviewer never allows a write. When a rule matched, the text test of the flag is not enough
// for a write flag: the way must name it, so that another alternative cannot turn a read into a write.
function writeRuleRefusal(words, named, rule) {
  const write = PROGRAMS.has(words[0]) ? words.find((word, i) => named[i] !== true && isWriteFlag(word)) : undefined;
  if (write === undefined) return null;
  if (rule === null) return { reason: `"${write}" needs a rule that names it: a wildcard or a reviewer cannot allow a write`, short: 'write needs a rule' };
  return { reason: `"${write}" is a write flag that the rule does not name where it stands: write it at that place of the rule`, short: 'write not named here' };
}

// The warning text for a word block rule by its first word, or null. A first word that is not a client name (small letters, digits
// and "-", the start a letter or a digit) can never be the first word of a command that runs. A client name that starts with
// "kafka-" is a program name written for a client: the rule only sees a command that would run the client kafka-kafka-WORD. A
// first word of * or ... is any word, and a regex rule is not judged.
function firstWordText(rule) {
  const [first] = ruleWords(rule);
  if (isRegexRule(rule) || first === '*' || first === '...') return null;
  const program = first.startsWith('kafka-');
  if (CLIENT_WORD.test(first)) {
    return program ? `this rule only sees a command that starts with "${first}", which would run the client ${clientName(first)}: ${CLIENT_NOT_PROGRAM}` : null;
  }
  return `this rule never blocks a command that runs: its first word "${first}" is not a client name (a client name is small letters, digits and "-", and starts with a letter or a digit)${program ? `; ${CLIENT_NOT_PROGRAM}` : ''}`;
}

// The warnings of the block rules that never block a command that runs, or that surely never match: [] for a rule that may.
function neverBlocks(block) {
  return block.flatMap((rule, i) => {
    const text = neverBlocksText(rule) ?? firstWordText(rule);
    return text === null ? [] : [`block[${i}]: ${text}`];
  });
}

const blockIndex = (warning) => Number(/^block\[(\d+)\]/.exec(warning)[1]);

function decideKafka(target, input, env) {
  let words;
  try {
    words = splitCommand(input);
  } catch (err) {
    return markedWith(refuse(err.message, err.short), () => readerTrace(err));
  }
  // The block list comes right after the words exist: a blocked command gets the block text, whatever else is wrong with it.
  const blocked = blockRefusal(words, target.block);
  if (blocked !== null) return blocked;
  const check = (args, named, rule) => wordsRefusal(target, args, named) ?? clientRefusal(target, args[0], env) ?? writeRuleRefusal(args, named, rule);
  return withArgv(decideNamed(words, target.allow, check, matchNamedFlags), words);
}

// The Kafka kind: the command-line clients the user installed, run by ksproxy start through the command engine.
// The first word picks the program from a fixed table; the server and the client configuration are the user's.
export default {
  key: 'kafka',
  flag: 'kafka',
  label: 'kfk',
  glyph: ICONS.kfk,
  word: 'kafka',
  noun: 'kafka target',
  countNoun: 'kafka target(s)',
  brokered: true,
  sample: [{
    name: 'kafka-prod',
    bootstrap: 'kafka.internal:9093',
    clientConfig: '~/secrets/kafka-client.properties',
    binDir: '/opt/kafka/bin',
    writes: false,
    description: 'production cluster, read only',
    allow: ['topics --list', 'topics --describe --topic *', 'groups --list', 'groups --describe --group *'],
  }],
  validate(entry, where, { reviewers }) {
    checkKeys(entry, KAFKA_KEYS, where);
    const bootstrap = checkBootstrap(entry.bootstrap, where);
    const clientConfig = optionalPath(entry.clientConfig, `${where}: clientConfig`);
    const binDir = optionalPath(entry.binDir, `${where}: binDir`);
    const writes = checkWrites(entry.writes, where);
    const allow = checkKafkaAllow(entry, where);
    const block = checkBlock(entry, where);
    return {
      kind: 'kafka',
      name: entry.name,
      bootstrap,
      clientConfig,
      binDir,
      writes,
      description: entry.description ?? '',
      allow,
      block,
      ...checkReview(entry, where, reviewers, allow, { programs: false }),
    };
  },
  // A client file from a source (src/secrets/credentials.js) is looked up as a secret.
  secrets(target) {
    return { env: [target.clientConfig].filter(isSecretRef), files: [] };
  },
  secretFiles(targets) {
    return targets.filter((target) => target.clientConfig !== null).map((target) => target.clientConfig);
  },
  openingMessage(target) {
    return `${target.bootstrap}, ${target.clientConfig === null ? 'no client configuration' : 'with a client configuration file'}, writes ${target.writes ? 'on' : 'off'}`;
  },
  // A client file from a source goes to a private file, whose path stands in the target of the opened entry, so that the
  // record and each call use it; start removes it with the target. privatePaths are hidden in every answer.
  open(target, { env, secrets, privateFiles }) {
    const found = locate(target, env);
    if (found.error !== undefined) return { ok: false, error: found.error };
    const extras = { programs: found.programs };
    if (isSecretRef(target.clientConfig)) {
      const made = privateFiles.place({
        target: target.name, key: 'clientConfig', value: target.clientConfig, secrets,
      });
      if (made.error !== undefined) return { ok: false, error: made.error };
      Object.assign(extras, { target: { ...target, clientConfig: made.path }, privatePaths: privateFiles.paths().filter((file) => file.endsWith(path.basename(made.path))) });
    }
    return {
      ok: true,
      extras,
      notes: found.missing.map((name) => `${name} was not found: calls that need it are refused`),
    };
  },
  // A client may name one property, not its whole line: the password values of the client file are hidden alone, such as
  // sasl.password and the password of sasl.jaas.config, whatever the source of the file. The file is read at each call,
  // as the client reads it.
  hiddenNow(opened) {
    return [...(opened?.privatePaths ?? []), ...filePasswords(opened?.target.clientConfig ?? null)];
  },
  record(opened, { reviewed }) {
    const { target } = opened;
    return {
      kind: 'kafka',
      name: target.name,
      description: target.description,
      allow: target.allow,
      ...(target.block?.length > 0 ? { block: target.block } : {}),
      bootstrap: target.bootstrap,
      clientConfig: target.clientConfig,
      writes: target.writes,
      binDir: target.binDir,
      programs: opened.programs,
      state: 'up',
      ...(reviewed ? { review: true } : {}),
    };
  },
  downMessage() {
    return 'the call service is not answering';
  },
  backMessage: 'the call service is back',
  decide: decideKafka,
  perform(target, decision, {
    env, timeoutMs, maxBytes, signal,
  }) {
    const [first, ...words] = decision.argv;
    const program = clientOf(target, first, env);
    if (program === undefined) {
      return {
        exitCode: null, stdout: '', stderr: `could not start the program: the client ${clientName(first)} was not found`, timedOut: false, truncated: false,
      };
    }
    const fixedArgs = ['--bootstrap-server', target.bootstrap, ...(target.clientConfig === null ? [] : ['--command-config', target.clientConfig])];
    return runClient({
      program, fixedArgs, words, env, timeoutMs, maxBytes, signal,
    });
  },
  // The doctor check: kafka-topics --list through the same client and fixed arguments as a call; the detail counts the lines.
  async doctor(opened, {
    env, secrets, timeoutMs, signal,
  }) {
    const { target, programs, privatePaths = [] } = opened;
    if (programs.topics === undefined) return { ok: false, detail: shown('kafka-topics was not found', hiddenOf(secrets, privatePaths)) };
    const result = await runClient({
      program: programs.topics,
      fixedArgs: ['--bootstrap-server', target.bootstrap, ...(target.clientConfig === null ? [] : ['--command-config', target.clientConfig])],
      words: ['--list'],
      env,
      timeoutMs,
      maxBytes: DOCTOR_MAX_BYTES,
      signal,
    });
    return clientVerdict(result, {
      name: 'kafka-topics',
      describe: (text) => {
        const count = text.split('\n').filter((line) => line.trim() !== '').length;
        return `${count} ${count === 1 ? 'topic' : 'topics'}`;
      },
      hidden: hiddenOf(secrets, [...privatePaths, ...filePasswords(target.clientConfig)]),
      signal,
    });
  },
  // The warnings of start and check: a slow pattern; a word rule that writes off stop, or that names an option of the fixed
  // list and leaves its value open, as its sample shows; such a regex rule where openValueWarnings can tell. The rule ...
  // gives an empty sample, which allows nothing to warn about.
  ruleWarnings(target) {
    const decideSample = (words, rule) => (words.length === 0
      ? { allowed: true }
      : decideNamed(words, [rule], (args, named) => wordsRefusal(target, args, named), matchNamedFlags));
    const block = blockWarnings(target.allow, target.block);
    const slow = block.filter((warning) => warning.startsWith('block['));
    const dead = block.filter((warning) => !warning.startsWith('block['));
    const first = [...slow, ...neverBlocks(target.block ?? [])].sort((a, b) => blockIndex(a) - blockIndex(b));
    return [
      ...first, ...allowWarnings(target.allow), ...fieldWarnings(target.allow, decideSample), ...openValueWarnings(target.allow), ...dead,
    ];
  },
  forCheck(target, { env }) {
    const found = locate(target, env);
    return found.error === undefined ? { target: { ...target, programs: found.programs } } : { refusal: found.error };
  },
  toolBullet: '- `kafka_exec { target, command, timeout_seconds? }` - run one allowlisted Kafka client command on a kafka target.',
  cutHint: 'a narrower command or option',
  agentSection(target) {
    const lines = [
      `### Kafka target \`${target.name}\`${target.description ? ` - ${target.description}` : ''}`,
      '',
      `- Tool: \`kafka_exec\` with \`target: "${target.name}"\`. The first word picks the client program: \`topics\` runs kafka-topics, \`groups\` kafka-consumer-groups, \`configs\` kafka-configs, \`acls\` kafka-acls, \`log-dirs\` kafka-log-dirs and \`broker-api-versions\` kafka-broker-api-versions. Any other first word is refused, unless a rule of this target writes it: then it runs the client kafka-WORD. Give the words that follow it.`,
      `- Allowed commands: ${describeAllow(target.allow)}`,
      ...(target.block?.length > 0 ? [`- Blocked commands: ${describeBlock(target.block)} (refused whatever is allowed, and never sent to a reviewer)`] : []),
      '- The user fixed the server address and the client configuration. ksproxy gives `--bootstrap-server` and, when the user set a client configuration, `--command-config` to every client, so those two are always refused. Other options whose value is a server, a file, a configuration or a property (`--zookeeper`, `--broker-list`, `--config`, `--consumer.config`, `--command-property`, `--producer-props` and the like, and any option whose name holds file, config, propert or props) are refused, unless a rule writes that option and its value. An option that sets properties, such as `--command-property` or `--producer-props`, takes every word after it up to the next word that starts with `-` as its values, and the rule must write each one. A start of such a name, even one letter, counts as that option, such as `--zoo` or `-z` for `--zookeeper`, and so does `--offset` (write it with its value, such as `--offset earliest`); not a start are the everyday options `--topic`, `--group`, `--partition`, `--partitions`, `--max-messages`, `--from-beginning`, `--timeout-ms`, `--replication-factor`, `--entity-name`, `--entity-type` and `--formatter` (but `--topic` of reassign-partitions, which has no such option and takes it as `--topics-to-move-json-file`), and, for the client that has it, `--broker` of configs, `--offsets` of groups and `--consumer`, `--producer` and `--authorizer` of acls; for the six clients of the table a start of a write flag, such as `--del`, is that write flag. A word that points at a file on this machine is refused, unless a rule writes that exact word.',
      `- Write flags (${WRITE_FLAGS.map((name) => `--${name}`).join(', ')}) are refused unless the user turned writes on for this target and a rule writes the flag at its place in the command, for the six clients above; writes are ${target.writes ? 'on' : 'off'} here. An abbreviation of a write flag, such as \`--del\`, counts as that flag.`,
      `- ${PLAIN_WORDS}`,
      '- `*` in a rule matches exactly one word and `...` any number of words, never a word that starts with `-`: a flag is allowed only where the user wrote it into a rule, or when the target has a reviewer and it approves a call that no rule matches (never one with a write flag).',
      '- The client runs in an empty folder of its own, removed afterwards, with a small environment. Its output stops at the output limit.',
      `- Messages are produced or consumed only by a client outside the table that a rule names, such as \`console-producer\` or \`console-consumer\`, and such a client runs only when writes are on: ksproxy does not know what it does, and even a consumer stores the position of its group on the cluster and may create a topic. Writes are ${target.writes ? 'on' : 'off'} here.`,
    ];
    if (target.review === true) lines.push(REVIEWED);
    return lines.join('\n');
  },
  tool: {
    name: 'kafka_exec',
    nameKey: 'target',
    detailKey: 'command',
    detailIsArray: false,
    definition: {
      name: 'kafka_exec',
      description: 'Run one Kafka command-line client command on a kafka target the user opened. The first word picks the client (topics, groups, configs, acls, log-dirs or broker-api-versions, or another that a rule names); the user fixed the server and the client configuration; give the words that follow, separated by spaces. Each command is checked against the target\'s allowlist and logged; shell syntax is not accepted.',
      inputSchema: {
        type: 'object',
        required: ['target', 'command'],
        additionalProperties: false,
        properties: {
          target: { type: 'string', description: 'Target name from list_targets' },
          command: { type: 'string', description: 'The first word (topics, groups, configs, acls, log-dirs or broker-api-versions, or another that a rule names) and the words after it, separated by spaces' },
          timeout_seconds: { type: 'integer', minimum: 1, maximum: 600, default: 60 },
        },
      },
    },
  },
};
