import {
  AllowError, allowWarnings, decideNamed, describeAllow, fieldWarnings, isRegexRule, markedWith, matchNamed, readerTrace, validateRule,
} from '../../rules/allowlist.js';
import { blockRefusal, blockWarnings, describeBlock } from '../../rules/block.js';
import {
  InventoryError, checkAllow, checkBlock, checkKeys, checkReview, checkSecretVariable, isObject,
} from '../../inventory/checks.js';
import { mongoshBin } from '../../inventory/paths.js';
import { clip } from '../../cli/text.js';
import { REVIEWED, jsonForms } from '../shared.js';
import { resolveProgram } from '../command/index.js';
import { runClient } from '../engines/command.js';
import { DOCTOR_MAX_BYTES, clientVerdict, hiddenOf, shown } from '../engines/doctor.js';
import { hideSecrets } from '../engines/http.js';
import {
  FORBIDDEN_KEYS, FORBIDDEN_STAGES, JOIN_STAGES, PROTOCOL_KEYS, RESULT_LIMIT, WRITE_COMMANDS, WRITING_KEYS, boundCommand, closedRefusal, judgeCommand,
  passwordParts, readCommand, serviceAddress, throughTunnel,
} from './document.js';
import { CLIENT_ARGS } from './script.js';
import { ICONS } from '../icons.js';

const MONGODB_KEYS = ['name', 'uriEnv', 'database', 'writes', 'joins', 'description', 'allow', 'block', 'review'];
const DATABASE_BAD = /[/\\. "$*<>:|?\p{Cc}]/u;
const MAX_DATABASE = 63;
const URI_SCHEMES = ['mongodb://', 'mongodb+srv://'];
const CONTROL_CHAR = /\p{Cc}/u;
const WRITE_NOT_REVIEWED = 'a command outside the read list runs only when a rule allows it';
const JOIN_NOT_REVIEWED = 'it reads other collections through $lookup, $graphLookup or $unionWith, which the reviewer cannot see';
const code = (items) => items.map((item) => `\`${item}\``).join(', ');
// A list written with commas, its last two joined by and.
const and = (text) => text.replace(/, (?=[^,]*$)/, ' and ');
// The ending of a rule that names a key or a stage of the document: +key:NAME.
const ENDING = '+key:';
// A regex block rule that looks for an ending: its text holds \+key: or [+]key:, in any letter case.
const REGEX_ENDING = /\\\+key:|\[\+\]key:/i;
// The names an ending may give: each one opens only that key or stage.
const ENDING_NAMES = [...FORBIDDEN_KEYS, ...FORBIDDEN_STAGES];
const WRITES_NEEDED = 'set "writes": true on the target';
const ENDING_EXAMPLE = 'for example "aggregate orders +key:$out"';

function checkDatabase(value, where) {
  const ok = typeof value === 'string' && value.length >= 1 && [...value].length <= MAX_DATABASE && !DATABASE_BAD.test(value);
  if (!ok) {
    throw new InventoryError(`${where}: database: must be 1 to ${MAX_DATABASE} characters without / \\ . " $ * < > : | ?, spaces or control characters`);
  }
  return value;
}

// writes and joins: false when absent.
function checkFlag(value, where, key) {
  if (value === undefined) return false;
  if (typeof value !== 'boolean') throw new InventoryError(`${where}: ${key}: must be true or false`);
  return value;
}

// A rule as { words, endings }: words is the rule without its endings, which the match sees, and endings the NAMEs of
// its endings +key:NAME, which take no part in the match. A rule that starts with regex( has no endings: it is all
// words, so an ending after a pattern fails as a regex rule that is not the whole rule.
function ruleEndings(rule) {
  if (typeof rule !== 'string' || rule.trim().startsWith('regex(')) return { words: rule, endings: [] };
  const tokens = rule.trim().split(/\s+/);
  const first = tokens.findIndex((token) => token.startsWith(ENDING));
  if (first === -1) return { words: rule, endings: [] };
  return { words: tokens.slice(0, first).join(' '), endings: tokens.slice(first).map((token) => token.slice(ENDING.length)) };
}

// What is wrong with the endings of a word rule, or null: a word that starts with + and key: in other letters, an
// ending before a word, an empty NAME, a join stage, a NAME that is not on ENDING_NAMES, the same NAME twice.
function endingProblem(rule) {
  const { words, endings } = ruleEndings(rule);
  const tokens = rule.trim().split(/\s+/);
  const misspelt = tokens.find((token) => token.toLowerCase().startsWith(ENDING) && !token.startsWith(ENDING));
  if (misspelt !== undefined && !rule.trim().startsWith('regex(')) return `an ending is written +key:NAME, not ${misspelt}`;
  if (endings.length === 0) return null;
  if (words === '' || tokens.slice(tokens.length - endings.length).some((token) => !token.startsWith(ENDING))) {
    return `an ending +key:NAME must come after the words of the rule, ${ENDING_EXAMPLE}`;
  }
  if (endings.includes('')) return `an ending +key:NAME needs a key name, ${ENDING_EXAMPLE}`;
  const join = endings.find((name) => JOIN_STAGES.includes(name));
  if (join !== undefined) return `the stage ${join} is opened by the field "joins": true of the target, not by an ending +key:NAME`;
  const unknown = endings.find((name) => !ENDING_NAMES.includes(name));
  if (unknown !== undefined) return `the NAME of an ending +key:NAME must be one of ${ENDING_NAMES.join(', ')}, written exactly; not ${unknown}`;
  const twice = endings.find((name, i) => endings.indexOf(name) !== i);
  return twice === undefined ? null : `the ending +key:${twice} is written twice; write each +key:NAME once`;
}

// allow: not "any"; each rule with right endings, and its words a rule as checkAllow checks it.
function checkMongoAllow(entry, where) {
  if (entry.allow === 'any') {
    throw new InventoryError(`${where}: allow: "any" is not supported for mongodb targets; list the commands`);
  }
  if (!Array.isArray(entry.allow)) return checkAllow(entry, where, { any: false });
  entry.allow.forEach((rule, i) => {
    try {
      const problem = typeof rule === 'string' ? endingProblem(rule) : null;
      if (problem !== null) throw new Error(problem);
      validateRule(ruleEndings(rule).words);
    } catch (err) {
      throw new InventoryError(`${where}: allow[${i}]: ${err.message}`);
    }
  });
  return [...entry.allow];
}

// block: the rules as checkBlock checks them, and no word rule with an ending: an ending is part of a rule, never of the
// words of a command. A word rule with a word that starts with +key: in any letter case, the rule split on white space
// as the matcher splits it, is refused. A regex rule is all words and is not refused: see keyWarning.
function checkMongoBlock(entry, where) {
  const block = checkBlock(entry, where);
  block.forEach((rule, i) => {
    if (!isRegexRule(rule) && rule.trim().split(/\s+/).some((word) => word.toLowerCase().startsWith(ENDING))) throw new InventoryError(`${where}: block[${i}]: a block rule takes no ending: it blocks the command whatever comes with it`);
  });
  return block;
}

// The warning of a block rule that is a regex rule looking for +key:, or null: an ending is part of a rule, never of the
// words of a command, so the part of such a pattern that looks for it matches only a collection whose name holds it.
// Only the two spellings of REGEX_ENDING are seen.
function keyWarning(rule, i) {
  if (!isRegexRule(rule) || !REGEX_ENDING.test(rule)) return null;
  return `block[${i}]: this pattern looks for +key, which is part of a rule and never of the words of a command; the part that looks for +key: matches only a collection whose name holds it`;
}

// matchNamed of the words of the rule, without its endings, for one way of matching.
const matchMongo = (args, rule, way) => matchNamed(args, ruleEndings(rule).words, way);

// The refusal of the judged command under one rule, or null; rule null names nothing.
function refusalUnder(judged, target, named, rule) {
  return closedRefusal(judged, target, named, rule === null ? [] : ruleEndings(rule).endings);
}

// The connection string as start read it: a mongodb:// or mongodb+srv:// string without control characters. The
// message names the variable, never the value.
function uriProblem(target, secrets) {
  const value = secrets[target.uriEnv];
  if (URI_SCHEMES.some((scheme) => value.startsWith(scheme)) && !CONTROL_CHAR.test(value)) return null;
  return `${target.uriEnv} does not hold a connection string that starts with mongodb:// or mongodb+srv://`;
}

// Why an unmatched command is not sent to the reviewer, who sees only the words, or null.
function notReviewedWhy({ write, joins }) {
  if (write) return WRITE_NOT_REVIEWED;
  return joins ? JOIN_NOT_REVIEWED : null;
}

// The tokens of an allow rule for the cover test: the words of a word rule without its endings, none for a regex rule.
const wordTokens = (rule) => (isRegexRule(rule) ? null : ruleEndings(rule).words.split(/\s+/).filter(Boolean));

// The index N of a warning that starts with allow[N].
const ruleIndex = (warning) => Number(/^allow\[(\d+)\]/.exec(warning)[1]);

// The warnings of the endings +key:$out and +key:$merge on a target without writes, which never open anything.
function deadEndings(target) {
  if (target.writes) return [];
  return target.allow.flatMap((rule, i) => ruleEndings(rule).endings.filter((name) => WRITING_KEYS.includes(name))
    .map((name) => `allow[${i}]: the ending +key:${name} never opens anything: ${WRITES_NEEDED}`));
}

// The simplest document of the words of a rule's sample: {} for no words (the rule ...), which the reader refuses;
// else the command with the collection, or 1, as its value, an empty pipeline for aggregate, and explain holding the
// document of the words after it.
function sampleDocument([name, ...rest]) {
  if (name === undefined) return {};
  if (name === 'explain' && rest.length > 0) return { explain: sampleDocument(rest) };
  return { [name]: rest[0] ?? 1, ...(name === 'aggregate' ? { pipeline: [] } : {}) };
}

// The reader and the checks of the shape, then the rules: a rule that matches allows the command when closedRefusal
// finds nothing that the rule leaves closed. A refusal of the reader or of a closed thing has no unmatched, so no
// reviewer sees it.
function decideMongo(target, input) {
  let judged;
  try {
    judged = judgeCommand(readCommand(input));
  } catch (err) {
    return markedWith({ allowed: false, reason: err.message, short: err.short }, () => readerTrace(err));
  }
  const blocked = blockRefusal(judged.words, target.block);
  if (blocked !== null) return blocked;
  const check = (args, named, rule) => refusalUnder(judged, target, named, rule);
  const decision = { ...decideNamed(judged.words, target.allow, check, matchMongo), argv: judged.words };
  const why = notReviewedWhy(judged);
  return decision.unmatched !== true || why === null ? decision : { ...decision, notReviewed: why };
}

// tunnelTo: the one host of the connection string, for the tunnel's last server, or { error } with a refusal that
// holds no part of the string.
function tunnelToMongo(target, secrets) {
  const problem = uriProblem(target, secrets);
  return problem === null ? serviceAddress(secrets[target.uriEnv]) : { error: problem };
}

// The connection string mongosh gets: the secret as it is without a tunnel, else throughTunnel with the loopback
// address of the tunnel.
function clientUri(tunnel, uri) {
  return tunnel === undefined ? uri : throughTunnel(uri, `${tunnel.host}:${tunnel.port}`);
}

// What a call through a tunnel hides itself, with the core's texts: the core does not know the rewritten string or the
// loopback address, which mongosh can print in an error. The secret values and forms are hidden in the same step, so
// that taking out the address can never split one of them.
function tunnelHidden(target, secrets, uri, tunnel) {
  return [...hiddenOf(secrets, hiddenForms(target, secrets)), uri, ...jsonForms([uri]), `${tunnel.host}:${tunnel.port}`];
}

// The refusal of the judged command under the rule of the decision, or null: decideNamed with that rule alone when it
// is a rule of the target, so that every way of it is tried as decide tried them, else with no rule (a decision after
// review). An unmatched answer means that nothing in the command is closed.
function runRefusal(judged, target, rule) {
  const check = (args, named, tried) => refusalUnder(judged, target, named, tried);
  const decision = decideNamed(judged.words, target.allow.includes(rule) ? [rule] : [], check, matchMongo);
  return decision.allowed || decision.unmatched ? null : decision;
}

// The read commands that read data or collections, and so go by the read preference of the connection string. The
// other commands of the read list ask about one server (serverStatus, ping, hello, buildInfo and the like) and stay on
// the primary, as the doctor check does.
const DATA_READS = ['find', 'aggregate', 'count', 'distinct', 'listCollections', 'listIndexes', 'collStats', 'dbStats'];

// Whether a judged command goes by the read preference of the connection string: a command of DATA_READS (the one
// inside explain) without $out or $merge, which write. ksproxy decides it, never the agent, and the document is not
// changed for it; everything else goes to the primary.
const isRead = (judged) => DATA_READS.includes(judged.name) && !judged.keys.some((key) => WRITING_KEYS.includes(key));

// Runs one allowed call. The input is read and judged again (a decision after review keeps only the words), with the
// rule that allowed it, and that judged copy is bounded and sent as data in the client's environment, with the fixed
// arguments. Without a tunnel the result is the client's as it is; with one, tunnelHidden is hidden in both streams.
async function performMongo(target, decision, {
  env, secrets, timeoutMs, maxBytes, signal, input, opened,
}) {
  const document = readCommand(input);
  const judged = judgeCommand(document);
  const refusal = runRefusal(judged, target, decision.rule);
  if (refusal !== null) throw new AllowError(refusal.reason, refusal.short);
  const read = isRead(judged);
  boundCommand(document, timeoutMs);
  const tunnel = opened?.tunnel;
  const uri = clientUri(tunnel, secrets[target.uriEnv]);
  const result = await runClient({
    program: target.program,
    fixedArgs: CLIENT_ARGS,
    env,
    childEnv: {
      MGO_URI: uri, MGO_DB: target.database, MGO_DOC: JSON.stringify(document), ...(read ? { MGO_READ: '1' } : {}),
    },
    homeInWorkFolder: true,
    timeoutMs,
    maxBytes,
    signal,
  });
  if (tunnel === undefined) return result;
  const hidden = tunnelHidden(target, secrets, uri, tunnel);
  return { ...result, stdout: hideSecrets(result.stdout, hidden), stderr: hideSecrets(result.stderr, hidden) };
}

// The passwords inside the connection string, as written and decoded, and each of them and the whole string as the
// reply shows a value: the fixed script prints extended JSON, which escapes a quote, a backslash and the control
// characters. The core hides them with the whole string.
function hiddenForms(target, secrets) {
  const parts = passwordParts(secrets[target.uriEnv]);
  return [...parts, ...jsonForms([secrets[target.uriEnv], ...parts])];
}

// How long open waits for the answer to its one question, buildInfo, in milliseconds.
const ASK_MS = 5000;
const FERRET_NOTE = 'this server is FerretDB, which does not enforce the roles of its users: it does not hold read-only, and the rules of ksproxy are the only guard of this target';
const FERRET_KEY = 'ferretdb';

// Whether the text of a buildInfo reply names FerretDB: a JSON document with a top-level key that starts with ferretdb
// in any letter case (ferretdb in FerretDB 2, ferretdbVersion in FerretDB 1). MongoDB has no such key.
function isFerret(text) {
  try {
    const reply = JSON.parse(text);
    return isObject(reply) && Object.keys(reply).some((key) => key.toLowerCase().startsWith(FERRET_KEY));
  } catch {
    return false;
  }
}

// The notes of open for a read-only target: FERRET_NOTE when the server answers buildInfo as FerretDB, which takes a
// read-only user and writes all the same. The question runs once, through the same client and fixed script as a
// call, within ASK_MS; when it fails or throws, or the server is not FerretDB, there is no note and the target opens as
// before.
// The note goes to the owner (start and doctor), never to the agent.
async function ferretNotes(target, program, {
  env, secrets, tunnel, signal = new AbortController().signal,
}) {
  if (target.writes) return [];
  try {
    const result = await runClient({
      program,
      fixedArgs: CLIENT_ARGS,
      env,
      childEnv: { MGO_URI: clientUri(tunnel, secrets[target.uriEnv]), MGO_DB: target.database, MGO_DOC: JSON.stringify({ buildInfo: 1 }) },
      homeInWorkFolder: true,
      timeoutMs: ASK_MS,
      maxBytes: DOCTOR_MAX_BYTES,
      signal,
    });
    return result.exitCode === 0 && isFerret(result.stdout) ? [FERRET_NOTE] : [];
  } catch {
    return [];
  }
}

// The program of the check: the one open resolved, or, in the trial of a tunnel, which runs before open, the one open
// would resolve.
function programOf(opened, env) {
  return opened.program === undefined ? resolveProgram(mongoshBin(env), env) : { program: opened.program };
}

// The doctor check: the ping command through the same client and fixed script as a call, never a command of the agent,
// through the tunnel when the entry has one. Its detail is always a fixed text of clientVerdict.
async function doctorMongo(opened, {
  env, secrets, timeoutMs, signal,
}) {
  const { target } = opened;
  const hidden = hiddenOf(secrets, hiddenForms(target, secrets));
  const resolved = programOf(opened, env);
  if (resolved.error !== undefined) return { ok: false, detail: shown(resolved.error, hidden) };
  const result = await runClient({
    program: resolved.program,
    fixedArgs: CLIENT_ARGS,
    env,
    childEnv: { MGO_URI: clientUri(opened.tunnel, secrets[target.uriEnv]), MGO_DB: target.database, MGO_DOC: JSON.stringify({ ping: 1 }) },
    homeInWorkFolder: true,
    timeoutMs,
    maxBytes: DOCTOR_MAX_BYTES,
    signal,
  });
  return clientVerdict(result, {
    name: 'mongosh',
    describe: (text) => (JSON.parse(text).ok === 1 ? 'ping answered' : null),
    hidden,
    signal,
  });
}

function agentLines(target) {
  return [
    `- Tool: \`mongodb_command\` with \`target: "${target.name}"\` and \`command\`: one JSON document in MongoDB's command format, the command name as its first key, for example \`{"find": "orders", "filter": {"status": "open"}, "limit": 10}\`. It runs against the database \`${target.database}\`. Values such as ObjectId and dates are written in Extended JSON: \`{"$oid": "..."}\`, \`{"$date": "..."}\`.`,
    `- Allowed commands: ${describeAllow(target.allow)}`,
    ...(target.block?.length > 0 ? [`- Blocked commands: ${describeBlock(target.block)} (refused whatever is allowed, and never sent to a reviewer)`] : []),
    '- A rule sees the command name and, when its value is a string, the collection: `find orders`, `aggregate orders`, `listCollections`. For `explain` it sees `explain` and the words of the command inside it.',
    target.writes
      ? `- Writes: the commands that change data (${WRITE_COMMANDS.join(', ')}) run when a rule allows them, and are never sent to the reviewer. Every other command outside the read list (eval, mapReduce, getMore, killCursors, applyOps, bulkWrite, renameCollection, deleteIndexes, the user, role, replica set and server administration commands) runs only when a rule names its command word.`
      : `- Writes are off: only the read and diagnostic commands (find, aggregate, count, distinct, the list and stats commands, ping, hello, explain) run on this target, when a rule allows them. The commands that change data (${WRITE_COMMANDS.join(', ')}) and every other command do not run on this target, also when a rule names them.`,
    `- Refused unless the rule that allows the command names them with an ending, such as \`find orders +key:$where\`: the keys ${and(code(FORBIDDEN_KEYS))} and the stages ${and(code(FORBIDDEN_STAGES))} anywhere in the document. ${target.writes ? '`$out` and `$merge` write to the collection that they name, also in another database.' : '`$out` and `$merge` write to a collection and do not run on this target.'}`,
    `- The client sets the database, the session and the transaction: a top-level key that starts with \`$\`, and ${and(code(PROTOCOL_KEYS))}, are refused.`,
    `- Results are bounded: \`find\` returns at most ${RESULT_LIMIT} documents in one batch (a smaller \`limit\` is kept), \`aggregate\` returns its first batch of at most ${RESULT_LIMIT}, \`getMore\` returns a batch of at most ${RESULT_LIMIT}. An open cursor is closed, or, when the close fails or another server of the set answers it, left to end on the server by itself; a line on stderr says more results exist; narrow the filter or use \`skip\` to see more. find, aggregate, count, distinct, listCollections, collStats and dbStats stop on the server just before the call's time limit, and so does the command inside explain.`,
    target.joins
      ? '- `$lookup`, `$graphLookup` and `$unionWith` read other collections than the one the rules see; a command that uses them is never sent to the reviewer.'
      : '- `$lookup`, `$graphLookup` and `$unionWith` are refused on this target, because they read collections other than the one the rules see. So is `create` with `viewOn` or `pipeline`, which makes a view over another collection.',
  ];
}

// The mongodb kind: a database reached with mongosh inside ksproxy start, which holds the connection string. The
// agent's document is data: mongosh runs only the fixed script.
export default {
  key: 'mongodb',
  flag: 'mongo',
  label: 'mgo',
  glyph: ICONS.mgo,
  word: 'mongodb',
  noun: 'mongodb target',
  countNoun: 'mongodb target(s)',
  brokered: true,
  sample: [{
    name: 'orders-db',
    uriEnv: 'ORDERS_MONGO_URI',
    database: 'shop',
    description: 'orders, read only',
    joins: false,
    allow: ['find orders', 'count *', 'aggregate orders', 'listCollections'],
  }],
  validate(entry, where, { reviewers }) {
    checkKeys(entry, MONGODB_KEYS, where);
    const uriEnv = checkSecretVariable(entry.uriEnv, `${where}: uriEnv`, 'the connection string');
    const database = checkDatabase(entry.database, where);
    const writes = checkFlag(entry.writes, where, 'writes');
    const joins = checkFlag(entry.joins, where, 'joins');
    const allow = checkMongoAllow(entry, where);
    const block = checkMongoBlock(entry, where);
    return {
      kind: 'mongodb',
      name: entry.name,
      uriEnv,
      database,
      writes,
      joins,
      description: entry.description ?? '',
      allow,
      block,
      ...checkReview(entry, where, reviewers, allow, { programs: false }),
    };
  },
  secrets(target) {
    return { env: [target.uriEnv], files: [] };
  },
  openingMessage(target) {
    return `database ${target.database}, connection string from ${target.uriEnv}, ${target.writes ? 'writes allowed by rule' : 'read only'}`;
  },
  async open(target, ctx) {
    const { env, secrets } = ctx;
    const problem = uriProblem(target, secrets);
    if (problem !== null) return { ok: false, error: problem };
    const resolved = resolveProgram(mongoshBin(env), env);
    if (resolved.error !== undefined) return { ok: false, error: resolved.error };
    const notes = await ferretNotes(target, resolved.program, ctx);
    // A stop asked while the question ran: the target is not opened, as start stops.
    if (ctx.signal?.aborted === true) return { ok: false, error: 'stopped' };
    return notes.length === 0 ? { ok: true, extras: { program: resolved.program } } : { ok: true, extras: { program: resolved.program }, notes };
  },
  record(opened, { reviewed }) {
    const { target } = opened;
    return {
      kind: 'mongodb',
      name: target.name,
      description: target.description,
      allow: target.allow,
      ...(target.block?.length > 0 ? { block: target.block } : {}),
      database: target.database,
      uriEnv: target.uriEnv,
      writes: target.writes,
      joins: target.joins,
      program: opened.program,
      state: 'up',
      ...(reviewed ? { review: true } : {}),
    };
  },
  downMessage() {
    return 'the call service is not answering';
  },
  backMessage: 'the call service is back',
  decide: decideMongo,
  perform: performMongo,
  // The slow regex rules, each word rule that a field stops (its simplest command, decided under that rule alone), and
  // each ending of WRITING_KEYS on a target without writes, and each rule that a block rule makes dead, in the order of
  // the rules: for one rule in that order. The slow block rules come first. A field is judged without the block list.
  ruleWarnings(target) {
    const decideSample = (words, _rule, i) => decideMongo({ ...target, block: [], allow: [target.allow[i]] }, { command: sampleDocument(words) });
    const blockWarning = blockWarnings(target.allow, target.block, wordTokens);
    const slow = (warning) => warning.startsWith('block[');
    const ofBlock = (warning) => Number(/^block\[(\d+)\]/.exec(warning)[1]);
    const keys = (target.block ?? []).flatMap((rule, i) => keyWarning(rule, i) ?? []);
    const warnings = [
      ...allowWarnings(target.allow), ...fieldWarnings(target.allow.map((rule) => ruleEndings(rule).words), decideSample), ...deadEndings(target),
      ...blockWarning.filter((warning) => !slow(warning)),
    ];
    return [...[...blockWarning.filter(slow), ...keys].sort((a, b) => ofBlock(a) - ofBlock(b)), ...warnings.sort((a, b) => ruleIndex(a) - ruleIndex(b))];
  },
  doctor: doctorMongo,
  hiddenForms,
  // Through a tunnel mongosh gets a loopback port of start, and the connection string with its host list replaced.
  tunnelListener: true,
  // What open would refuse in these values, before it connects anywhere, as its text, which names the source and never a
  // value: for ksproxy validate.
  valueProblem: uriProblem,
  tunnelTo: tunnelToMongo,
  // ksproxy check mongo NAME DOCUMENT: the words joined into one JSON document; text that is not JSON is passed on
  // as a string, which the reader refuses.
  checkInput(words) {
    const text = words.join(' ');
    try {
      return { command: JSON.parse(text) };
    } catch {
      return { command: text };
    }
  },
  toolBullet: '- `mongodb_command { target, command, timeout_seconds? }` - run one allowlisted command document on a mongodb target.',
  cutHint: 'a filter, a projection and a limit; page with _id greater than the last one',
  agentSection(target) {
    const lines = [`### mongodb target \`${target.name}\`${target.description ? ` - ${target.description}` : ''}`, '', ...agentLines(target)];
    if (target.review === true) lines.push(REVIEWED);
    return lines.join('\n');
  },
  tool: {
    name: 'mongodb_command',
    nameKey: 'target',
    detailKey: 'request',
    detailIsArray: false,
    detailShape: 'object',
    // The call as the audit entry records it: the command name and the collection. Never the filter, the pipeline or
    // any other value.
    auditedDetail(detail) {
      const document = isObject(detail.command) ? detail.command : {};
      const [name] = Object.keys(document);
      const value = document[name];
      return {
        command: name === undefined ? null : clip(name, 64),
        collection: typeof value === 'string' ? clip(value, 128) : null,
      };
    },
    detailText(recorded) {
      if (typeof recorded.command !== 'string') return '(invalid)';
      return typeof recorded.collection === 'string' ? `${recorded.command} ${recorded.collection}` : recorded.command;
    },
    definition: {
      name: 'mongodb_command',
      description: 'Run one command on a mongodb target the user opened. The user fixed the server, the credential and the database; give one JSON document in MongoDB\'s command format, the command name first, for example {"find": "orders", "filter": {"status": "open"}}. Each command is checked against the target\'s allowlist and logged; results are bounded.',
      inputSchema: {
        type: 'object',
        required: ['target', 'command'],
        additionalProperties: false,
        properties: {
          target: { type: 'string', description: 'Target name from list_targets' },
          command: { type: 'object', description: 'One command document, the command name as its first key, for example {"count": "orders", "query": {"status": "open"}}' },
          timeout_seconds: { type: 'integer', minimum: 1, maximum: 600, default: 60 },
        },
      },
    },
  },
};
