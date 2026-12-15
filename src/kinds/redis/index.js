import net from 'node:net';
import {
  AllowError, allowWarnings, decideNamed, describeAllow, fieldWarnings, isRegexRule, matchRule,
} from '../../allowlist.js';
import { blockRefusal, blockWarnings, describeBlock } from '../../block.js';
import {
  InventoryError, checkAllow, checkBlock, checkInteger, checkKeys, checkReview, checkSecretVariable,
} from '../../checks.js';
import { REVIEWED } from '../shared.js';
import { DOCTOR_MAX_BYTES, hiddenOf, respVerdict } from '../engines/doctor.js';
import { escapeText, exchange, streamConnector } from '../engines/resp.js';
import {
  commandRefusal, matchCommandNamed, normalizeWords, readCommand, regexRuleCase, regexRuleNeeds, regexRuleWord,
} from './words.js';
import { withUri } from './connection.js';

const REDIS_KEYS = ['name', 'host', 'port', 'tls', 'db', 'userEnv', 'passwordEnv', 'description', 'allow', 'block', 'review'];
// The warning of a regex block rule whose plain start writes the command name or the subcommand in small letters.
const CASE_WARNING = 'this pattern writes the command name or the subcommand in small letters, but a regex rule sees them in capitals, so it never matches';
const HOSTNAME_RE = /^[A-Za-z0-9][A-Za-z0-9.-]{0,252}$/;

export function checkHostName(value, where) {
  if (typeof value === 'string' && (net.isIP(value) !== 0 || HOSTNAME_RE.test(value))) return value;
  throw new InventoryError(`${where}: host: must be a host name or an IP address`);
}

function checkTls(value, where) {
  if (value === undefined) return false;
  if (typeof value !== 'boolean') throw new InventoryError(`${where}: tls: must be true or false`);
  return value;
}

// The two variable names, each null when absent; a user name needs a password.
function checkCredentials(entry, where) {
  const passwordEnv = entry.passwordEnv === undefined ? null : checkSecretVariable(entry.passwordEnv, `${where}: passwordEnv`, 'the password');
  if (entry.userEnv === undefined) return { userEnv: null, passwordEnv };
  const userEnv = checkSecretVariable(entry.userEnv, `${where}: userEnv`, 'the user name');
  if (passwordEnv === null) throw new InventoryError(`${where}: userEnv: needs passwordEnv as well`);
  return { userEnv, passwordEnv };
}

function authText(target) {
  if (target.passwordEnv === null) return 'no password';
  if (target.userEnv === null) return `password from ${target.passwordEnv}`;
  return `user from ${target.userEnv} and password from ${target.passwordEnv}`;
}

// The plain matcher of a block rule: matchRule of the base on the rule with its command name and subcommand in capitals,
// as the words of the command are. A regex rule is never given to it: blockRefusal tries that itself, on the same words.
const matchBlock = (args, rule) => matchRule(args, normalizeWords(rule.trim().split(/\s+/)).join(' '));

// The tokens of a word rule for the cover test, in capitals as the matcher sees them; none for a regex rule.
const wordTokens = (rule) => (isRegexRule(rule) ? null : normalizeWords(rule.trim().split(/\s+/)));

// The warnings of one block rule that are the kind's own, in this order: a regex rule that can never match because of small
// letters (regexRuleCase), or else one that writes a command name in small letters (regexRuleWord), and a word rule with a star
// inside a longer word, which is a plain character there; the word is quoted as it is matched (the command name and the
// subcommand in capitals). An allow rule gets no warning for such a star.
function ownBlockWarnings(rule, i) {
  const word = regexRuleWord(rule);
  const star = isRegexRule(rule) ? undefined : normalizeWords(rule.trim().split(/\s+/)).find((token) => token.includes('*') && token !== '*' && token !== '\\*');
  const lines = [];
  if (regexRuleCase(rule)) lines.push(CASE_WARNING);
  else if (word !== null) lines.push(`this pattern writes "${word}", a command name, in small letters: a regex rule sees the command name in capitals (${word.toUpperCase()}), so this matches ${word} only as another word, such as a key`);
  if (star !== undefined) {
    const ending = star.endsWith('*') ? `write a regex(...) rule for every word that starts with ${star.slice(0, -1)}` : 'write a regex(...) rule for a pattern';
    lines.push(`the star in "${star}" is a plain character here, so this rule matches only the word ${star}; ${ending}`);
  }
  return lines.map((line) => `block[${i}]: ${line}`);
}

// The words of the command as given and normalised, or the refusal of the reader, as a decision.
function judged(input) {
  try {
    const given = readCommand(input);
    return { given, words: normalizeWords(given) };
  } catch (err) {
    return { refusal: { allowed: false, reason: err.message, short: err.short } };
  }
}

// The refusal of the command at the call, or null. A call that a rule of the list allowed is judged again by
// decideNamed with only that rule, so that every way of matching that decide tried is tried again, whatever the text
// of the rule ("review" and "any" are word rules there too). A call that the reviewer approved (its decision holds the
// command, which only the core's review step sets) or that "any" allowed (the target's allow is not a list) names
// nothing: only a closed command is refused.
function recheck(target, decision, given, words) {
  const check = (args, named) => commandRefusal(given, args, named);
  const byRule = decision.command === undefined && Array.isArray(target.allow) && target.allow.includes(decision.rule);
  if (!byRule) return check(words, []);
  const again = decideNamed(words, [decision.rule], check, matchCommandNamed);
  return again.allowed ? null : again;
}

// What exchange needs for one connection of this target: the target's own settings, the credentials, and, behind a
// tunnel, the connect hook that takes the tunnel's stream as the socket. Without a tunnel there is no hook, so the
// connection is the direct one it always was.
function connection(target, secrets, tunnel) {
  return {
    host: target.host,
    port: target.port,
    tls: target.tls,
    db: target.db,
    user: target.userEnv === null ? undefined : secrets[target.userEnv],
    password: target.passwordEnv === null ? undefined : secrets[target.passwordEnv],
    ...(tunnel === undefined ? {} : { connect: streamConnector(tunnel) }),
  };
}

// The redis kind: ksproxy start speaks the Redis protocol itself through the resp engine and holds the password. withUri
// adds uriEnv, the connection string from a variable (connection.js).
export default withUri({
  key: 'redis',
  flag: 'redis',
  label: 'rds',
  word: 'redis',
  noun: 'redis target',
  countNoun: 'redis target(s)',
  brokered: true,
  sample: [{
    name: 'cache',
    host: 'cache.internal',
    port: 6379,
    passwordEnv: 'REDIS_PASSWORD',
    description: 'cache, read only',
    allow: ['GET *', 'TTL *', 'HGETALL *', 'KEYS user:*', 'INFO ...'],
  }],
  hint(target) {
    const at = `${target.host}:${target.port}`;
    return target.description ? `${at} - ${target.description}` : at;
  },
  validate(entry, where, { reviewers }) {
    checkKeys(entry, REDIS_KEYS, where);
    const host = checkHostName(entry.host, where);
    const port = checkInteger(entry.port, 6379, 1, 65535, `${where}: port`);
    const tls = checkTls(entry.tls, where);
    const db = checkInteger(entry.db, 0, 0, 65535, `${where}: db`);
    const credentials = checkCredentials(entry, where);
    const allow = checkAllow(entry, where);
    const block = checkBlock(entry, where);
    return {
      kind: 'redis',
      name: entry.name,
      host,
      port,
      tls,
      db,
      ...credentials,
      description: entry.description ?? '',
      allow,
      block,
      ...checkReview(entry, where, reviewers, allow, { programs: false }),
    };
  },
  secrets(target) {
    const users = target.userEnv === null ? {} : { users: [target.userEnv] };
    return { env: [target.userEnv, target.passwordEnv].filter((name) => name !== null), files: [], ...users };
  },
  openingMessage(target) {
    const tls = target.tls ? ' over TLS' : '';
    const db = target.db === 0 ? '' : `, database ${target.db}`;
    return `${target.host}:${target.port}${tls}${db}, ${authText(target)}`;
  },
  // The service address for the tunnel: the target's own host and port, an IPv6 host in brackets.
  tunnelTo(target) {
    return `${target.host.includes(':') ? `[${target.host}]` : target.host}:${target.port}`;
  },
  // With tls the certificate is always checked, against the real host, with the system's authorities.
  tunnelChecksCertificate(target) {
    return target.tls === true;
  },
  open() {
    return { ok: true, extras: {} };
  },
  record(opened, { reviewed }) {
    const { target } = opened;
    return {
      kind: 'redis',
      name: target.name,
      description: target.description,
      allow: target.allow,
      ...(target.block?.length > 0 ? { block: target.block } : {}),
      host: target.host,
      port: target.port,
      tls: target.tls,
      db: target.db,
      userEnv: target.userEnv,
      passwordEnv: target.passwordEnv,
      state: 'up',
      ...(reviewed ? { review: true } : {}),
    };
  },
  downMessage() {
    return 'the call service is not answering';
  },
  backMessage: 'the call service is back',
  // The warnings of start and check: those of every rule, and a rule that names a command of the transport list, which
  // loads but never allows anything: a word rule whose sample is refused with needs (the rule ... has no words: no
  // warning), and a regex rule whose plain start writes such a command (regexRuleNeeds). The rule warnings are in the
  // order of the rules, the slow patterns of allowWarnings among them.
  ruleWarnings(target) {
    const sample = (words, rule) => (words.length === 0 ? { allowed: true } : this.decide({ allow: [rule] }, words.join(' ')));
    const regexes = (Array.isArray(target.allow) ? target.allow : []).flatMap((rule, i) => {
      const needs = regexRuleNeeds(rule);
      return needs === null ? [] : [`allow[${i}]: this rule never allows anything: ${needs}`];
    });
    const index = (warning) => Number(/^allow\[(\d+)\]/.exec(warning)[1]);
    const fromBlock = blockWarnings(target.allow, target.block, wordTokens);
    const ofBlock = (warning) => warning.startsWith('block[');
    const cases = (target.block ?? []).flatMap(ownBlockWarnings);
    const blockIndex = (warning) => Number(/^block\[(\d+)\]/.exec(warning)[1]);
    const first = [...fromBlock.filter(ofBlock), ...cases].sort((a, b) => blockIndex(a) - blockIndex(b));
    const rest = [...allowWarnings(target.allow), ...fieldWarnings(target.allow, sample), ...regexes, ...fromBlock.filter((warning) => !ofBlock(warning))];
    return [...first, ...rest.sort((a, b) => index(a) - index(b))];
  },
  // The rules in order: a rule that matches but leaves a closed thing unnamed is passed over, and with no rule that
  // allows the command, a fixed refusal (never reviewed) comes before "not on the allowlist".
  decide(target, input) {
    const { given, words, refusal } = judged(input);
    if (refusal !== undefined) return refusal;
    const blocked = blockRefusal(words, target.block, matchBlock);
    if (blocked !== null) return blocked;
    const decision = decideNamed(words, target.allow, (args, named) => commandRefusal(given, args, named), matchCommandNamed);
    return decision.allowed || decision.unmatched ? { ...decision, argv: words } : decision;
  },
  // The command is read and checked again with the rule that allowed it, so that no path (a reviewer's approval
  // included, which names nothing) can send what decide would refuse; a refusal here throws, which the core turns
  // into a refusal.
  async perform(target, decision, {
    secrets, timeoutMs, maxBytes, signal, input, opened,
  }) {
    const given = readCommand(input);
    const words = normalizeWords(given);
    const blocked = blockRefusal(words, target.block, matchBlock);
    if (blocked !== null) throw new AllowError(blocked.reason, blocked.short);
    const refused = recheck(target, decision, given, words);
    if (refused !== null) throw new AllowError(refused.reason, refused.short);
    return exchange({
      ...connection(target, secrets, opened?.tunnel),
      words,
      timeoutMs,
      maxBytes,
      signal,
    });
  },
  // The user name and the password as a reply shows them inside a string, escaped; the core hides them with the values.
  hiddenForms(target, secrets) {
    return Object.values(secrets).map(escapeText);
  },
  // The doctor check: PING through the same exchange as a call, never a command of the agent.
  async doctor(opened, { secrets, timeoutMs, signal }) {
    const { target } = opened;
    const result = await exchange({
      ...connection(target, secrets, opened.tunnel),
      words: ['PING'],
      timeoutMs,
      maxBytes: DOCTOR_MAX_BYTES,
      signal,
    });
    return respVerdict(result, { hidden: hiddenOf(secrets, Object.values(secrets).map(escapeText)), signal });
  },
  toolBullet: '- `redis_command { target, command, timeout_seconds? }` - run one Redis command on a redis target.',
  cutHint: 'SCAN with COUNT, or a narrower key pattern',
  agentSection(target) {
    const lines = [
      `### redis target \`${target.name}\`${target.description ? ` - ${target.description}` : ''}`,
      '',
      `- Tool: \`redis_command\` with \`target: "${target.name}"\`. Give one command as plain words, for example \`GET user:42\`. The user fixed the server, the database and the credential.`,
      `- Allowed commands: ${describeAllow(target.allow)}`,
      ...(target.block?.length > 0 ? [`- Blocked commands: ${describeBlock(target.block)} (refused whatever is allowed, and never sent to a reviewer)`] : []),
    ];
    const named = target.allow !== 'any';
    if (named) {
      lines.push('- The command name, and the subcommand of CONFIG, CLIENT, ACL, CLUSTER and the like, are compared without regard to the case of the letters a to z; every other word exactly. `*` matches one word that does not start with "-", `...` the rest, and a star inside a word is literal.');
    }
    lines.push(
      named
        ? '- A word may hold letters, digits and `_ @ % + = : , . / - * ? [ ] { } ! ~ ^ $ # & ( ) < > |`; a value with a space cannot be sent. A word that a rule names as it is written may hold other characters too, but no control character; a word rule cannot write a space character other than the space (U+00A0, U+1680, U+2000 to U+200A, U+2028, U+2029, U+202F, U+205F, U+3000, U+FEFF), so only a regex rule can name a word that holds one.'
        : '- A word may hold letters, digits and `_ @ % + = : , . / - * ? [ ] { } ! ~ ^ $ # & ( ) < > |`; a value with a space, a quote or a backslash cannot be sent.',
      `- ${named ? 'Refused unless a rule names the word (the command name, the subcommand too for CONFIG, ACL, CLIENT and CLUSTER, BLOCK too for XREAD, the argument too for CONFIG GET); `*`, `...` and a part of a regex that does not write the word name nothing' : 'Refused on this target'}: scripts and functions (EVAL, FCALL, FUNCTION, SCRIPT, TFCALL, TFUNCTION), MODULE, DEBUG, commands that change the whole server (FLUSHALL, FLUSHDB, SHUTDOWN, SAVE, RESTORE, replication), commands that block or never return (MONITOR, SUBSCRIBE, blocking pops, XREAD with BLOCK, WAIT), connection commands (AUTH, HELLO, SELECT, MULTI and the like), CONFIG, ACL, CLIENT and CLUSTER except their read-only forms, and CONFIG GET with a pattern (\`*\`, \`?\`, \`[\`) or with a name that holds \`pass\`, \`auth\` or \`masteruser\`, because those return credentials.`,
      '- Never allowed, whatever the rules say: SYNC, PSYNC, CLIENT REPLY OFF and SKIP, and REPLCONF ACK and GETACK, because ksproxy reads one reply to each command and the server sends none that it can read to these.',
      '- The reply is shown as the usual client shows it: strings in double quotes with special characters escaped, (integer) N, (nil), numbered lists.',
    );
    if (target.review) lines.push(REVIEWED);
    return lines.join('\n');
  },
  tool: {
    name: 'redis_command',
    nameKey: 'target',
    detailKey: 'command',
    detailIsArray: false,
    definition: {
      name: 'redis_command',
      description: 'Run one Redis command on a redis target the user opened. The user fixed the server and the credential; give the command as plain words, for example "GET user:42". Each command is checked against the target\'s allowlist and logged.',
      inputSchema: {
        type: 'object',
        required: ['target', 'command'],
        additionalProperties: false,
        properties: {
          target: { type: 'string', description: 'Target name from list_targets' },
          command: { type: 'string', description: 'One Redis command as plain words separated by spaces, at most 4096 bytes and 64 words; a quote or a backslash only in a word that a rule names' },
          timeout_seconds: { type: 'integer', minimum: 1, maximum: 600, default: 60 },
        },
      },
    },
  },
}, checkHostName);
