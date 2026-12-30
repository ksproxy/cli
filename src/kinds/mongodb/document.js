import { AllowError } from '../../rules/allowlist.js';
import { sayText } from '../../texts/say.js';
import { clip } from '../../cli/text.js';

// The command document of the mongodb kind: the strict reader, the closed things that only a rule that names them
// opens, the words the rules see, the bounds set before a document is sent, and the password parts of a connection
// string.

export const MAX_DOCUMENT_BYTES = 65536;
export const MAX_DEPTH = 20;
export const RESULT_LIMIT = 100;

// The commands that only read. explain is judged by the command inside it.
export const READ_COMMANDS = [
  'find', 'aggregate', 'count', 'distinct', 'listCollections', 'listIndexes', 'listDatabases', 'collStats', 'dbStats',
  'serverStatus', 'ping', 'hello', 'isMaster', 'buildInfo', 'connectionStatus', 'hostInfo', 'whatsmyuri', 'explain',
];
// The commands that change data. They run only on a target with "writes": true, and only when a rule allows them;
// a spelling of one in other letters needs writes too. Every other command outside the read list needs writes and a
// rule that names it.
export const WRITE_COMMANDS = ['insert', 'update', 'delete', 'findAndModify', 'createIndexes', 'dropIndexes', 'create', 'drop'];
const WRITE_LOWER = WRITE_COMMANDS.map((name) => name.toLowerCase());

// Refused unless the target sets "writes": true and a rule names the command word, compared without regard to case,
// and every command that starts with replSet.
export const NEVER_COMMANDS = [
  'eval', 'mapReduce', 'mapreduce', 'shutdown', 'fsync', 'replSetReconfig', 'createUser', 'updateUser', 'dropUser', 'dropAllUsersFromDatabase',
  'grantRolesToUser', 'revokeRolesFromUser', 'createRole', 'updateRole', 'dropRole', 'dropAllRolesFromDatabase',
  'grantPrivilegesToRole', 'revokePrivilegesFromRole', 'setParameter', 'getParameter', 'setFeatureCompatibilityVersion',
  'dropDatabase', 'killOp', 'killSessions', 'killAllSessions', 'killCursors', 'getMore', 'logRotate', 'compact',
  'repairDatabase', 'copydb', 'clone', 'applyOps', 'getLog', 'getCmdLineOpts', 'connPoolSync', 'authenticate', 'logout',
  'saslStart', 'saslContinue',
];
const NEVER_LOWER = NEVER_COMMANDS.map((name) => name.toLowerCase());
const REPLICA_PREFIX = 'replset';

// Keys refused at any depth, compared exactly, unless the rule that allows the command names each one with an ending
// +key:NAME: server-side JavaScript, writes from a pipeline, and the Extended JSON form of JavaScript code. The stages
// are opened in the same way.
export const FORBIDDEN_KEYS = ['$where', '$function', '$accumulator', '$out', '$merge', '$code', '$scope'];
export const FORBIDDEN_STAGES = ['$currentOp', '$listSessions', '$listLocalSessions', '$changeStream'];
// The keys of FORBIDDEN_KEYS that write to a collection: they also need "writes": true on the target.
export const WRITING_KEYS = ['$out', '$merge'];
// Stages that read collections other than the one the rules see: refused unless the target sets "joins": true, then
// left to the rules, never to the reviewer. No ending opens them.
export const JOIN_STAGES = ['$lookup', '$graphLookup', '$unionWith'];
// The keys of create that make a view over another collection: refused unless the target sets "joins": true. So is
// the key viewOn at any depth of a command that is neither on the read list nor on WRITE_COMMANDS (collMod, applyOps):
// in those it is a field, as before.
export const VIEW_KEYS = ['viewOn', 'pipeline'];
const VIEW_ON = ['viewOn'];
// Top-level keys the client sets itself, with every top-level key that starts with $.
export const PROTOCOL_KEYS = ['lsid', 'txnNumber', 'autocommit', 'startTransaction'];
const TIMED_COMMANDS = ['find', 'aggregate', 'count', 'distinct', 'listCollections', 'collStats', 'dbStats'];

const WRITES_NEEDED = sayText('ruleWritesOn');
const JOINS_NEEDED = sayText('ruleJoinsOn');
const NOT_NAMED = 'no rule of this target names it';
const COMMAND_NAME = /^[A-Za-z][A-Za-z0-9_]{0,63}$/;
const RESERVED_NAMES = ['constructor', 'prototype'];
const COLLECTION = /^[^\s\p{Cc}]{1,255}$/u;
// The keys of a number in Extended JSON: getMore takes the id of a cursor as { $numberLong }.
const NUMBER_KEYS = ['$numberLong', '$numberInt', '$numberDouble', '$numberDecimal'];
const SCHEME = /^[^/]+:\/\//;
const HOST_END = /[?#]/;
const PASSWORD_OPTION = /[?&]([^=&#]*password)=([^&#]*)/gi;
const MECHANISM_OPTION = /[?&]authMechanismProperties=([^&#]*)/gi;
const SECRET_PROPERTY = /(token|password)$/i;

function isPlainObject(value) {
  if (value === null || typeof value !== 'object' || Array.isArray(value)) return false;
  const proto = Object.getPrototypeOf(value);
  return proto === Object.prototype || proto === null;
}

// A copy of a JSON value, keys in the same order, refusing what JSON cannot hold, a container deeper than MAX_DEPTH,
// a key named __proto__ and a key with a NUL.
function copyValue(value, depth) {
  if (Array.isArray(value) || isPlainObject(value)) {
    if (depth > MAX_DEPTH) throw new AllowError(`the command nests deeper than ${MAX_DEPTH} levels`, 'nested too deep');
    if (Array.isArray(value)) return value.map((item) => copyValue(item, depth + 1));
    const out = {};
    for (const key of Object.keys(value)) {
      if (key === '__proto__') throw new AllowError('the key __proto__ is not accepted', 'bad key');
      if (key.includes('\u0000')) throw new AllowError('a key holds a NUL character', 'bad key');
      out[key] = copyValue(value[key], depth + 1);
    }
    return out;
  }
  const scalar = value === null || typeof value === 'string' || typeof value === 'boolean' || Number.isFinite(value);
  if (!scalar) throw new AllowError('the command holds a value that is not JSON', 'not JSON');
  return value;
}

// The first key of a command document: its command name.
function commandName(document) {
  const [name] = Object.keys(document);
  if (name === undefined) throw new AllowError('the command document is empty: its first key names the command', 'empty command');
  if (!COMMAND_NAME.test(name)) {
    throw new AllowError('the command name must be a letter followed by up to 63 letters, digits and _', 'bad command name');
  }
  if (RESERVED_NAMES.includes(name)) throw new AllowError(`the command name ${name} is not accepted`, 'bad command name');
  return name;
}

// A key that makes an object a value of its own type: one of Extended JSON other than those of a number, or _bsontype,
// by which older drivers know such a value.
const isTypeKey = (key) => key === '_bsontype' || (key.startsWith('$') && !NUMBER_KEYS.includes(key));

// The words of one command: its name, and the collection when the name's value is a string. A value in Extended JSON
// other than a number is refused.
function wordsOf(document, name) {
  const value = document[name];
  if (isPlainObject(value) && Object.keys(value).some(isTypeKey)) {
    throw new AllowError(`the value of ${name} must be the name of the collection as a text, or a number`, 'bad collection name');
  }
  if (typeof value !== 'string') return [name];
  if (!COLLECTION.test(value)) {
    throw new AllowError('the collection name must be 1 to 255 characters without spaces or control characters', 'bad collection name');
  }
  return [name, value];
}

// The strict reader. input is the call: { command } and nothing else. Returns a copy of the document, which is what
// is judged, bounded and sent. Throws AllowError.
export function readCommand(input) {
  const extra = Object.keys(input).find((key) => key !== 'command');
  if (extra !== undefined) {
    throw new AllowError(`unknown argument ${JSON.stringify(clip(extra, 64))}: give target, command and timeout_seconds only`, 'unknown argument');
  }
  if (!isPlainObject(input.command)) {
    throw new AllowError('command must be one JSON object in the database\'s command format, for example {"find": "orders", "filter": {"status": "open"}}', 'not an object');
  }
  const document = copyValue(input.command, 1);
  if (Buffer.byteLength(JSON.stringify(document)) > MAX_DOCUMENT_BYTES) {
    throw new AllowError('the command is larger than 64 KiB', 'command too large');
  }
  commandName(document);
  return document;
}

// Every key of the list anywhere in a value, each once, in the order a walk of the value meets them: keys in order,
// each before its own value.
function keysFrom(value, list, found = []) {
  if (Array.isArray(value)) {
    for (const item of value) keysFrom(item, list, found);
  } else if (isPlainObject(value)) {
    for (const [key, inner] of Object.entries(value)) {
      if (list.includes(key) && !found.includes(key)) found.push(key);
      keysFrom(inner, list, found);
    }
  }
  return found;
}

// The refusal of a command by its name, or null. named: whether the rule names the command word. A command outside the
// read list needs writes; a command of the never list or on no list also needs a rule that names it. A refusal that
// only writes would lift carries needs.
function commandRefusal(name, named, writes) {
  const lower = name.toLowerCase();
  const notRead = { reason: `the command ${name} is not a read command, and this target does not allow writes`, short: 'not a read command' };
  if (NEVER_LOWER.includes(lower) || lower.startsWith(REPLICA_PREFIX)) {
    if (!named) {
      const need = writes ? '' : 'it needs "writes": true on the target, and ';
      return { reason: `the command ${name} is not allowed here: ${need}${NOT_NAMED}`, short: 'command never allowed' };
    }
    return writes ? null : { ...notRead, needs: WRITES_NEEDED };
  }
  if (READ_COMMANDS.includes(name)) return null;
  if (!writes) return WRITE_LOWER.includes(lower) || named ? { ...notRead, needs: WRITES_NEEDED } : notRead;
  if (WRITE_COMMANDS.includes(name) || named) return null;
  return {
    reason: `the command ${name} is neither a read command nor one of the commands that change data (${WRITE_COMMANDS.join(', ')}), and ${NOT_NAMED}`,
    short: 'command not allowed',
  };
}

function checkPipeline(pipeline) {
  if (!Array.isArray(pipeline)) throw new AllowError('aggregate needs a pipeline: a list of stages', 'bad pipeline');
  for (const stage of pipeline) {
    if (!isPlainObject(stage) || Object.keys(stage).length !== 1) {
      throw new AllowError('each stage of the pipeline must be an object with exactly one key, the stage name', 'bad pipeline');
    }
  }
}

// A top-level key the client sets itself: the database, the session or the transaction of the command.
function checkProtocolKeys(document) {
  const key = Object.keys(document).find((name) => name.startsWith('$') || PROTOCOL_KEYS.includes(name));
  if (key !== undefined) {
    throw new AllowError(`the key ${key} is not allowed at the top of a command: the client sets the database, the session and the transaction`, 'protocol key');
  }
}

// The key of VIEW_KEYS of a create, in any letter case of create, or undefined: a later find on the view reads the
// collection it is made on, which the rules of the create never saw.
function viewKey(document, name) {
  return name.toLowerCase() === 'create' ? VIEW_KEYS.find((key) => Object.hasOwn(document, key)) : undefined;
}

// One command, or the command inside explain: { words, name, at, view }. name is the command that is judged (the one
// inside explain), at its place in the words.
function judgeOne(document, insideExplain) {
  const name = commandName(document);
  if (name === 'explain') {
    if (insideExplain) throw new AllowError('explain may not hold another explain', 'bad explain');
    if (!isPlainObject(document.explain)) {
      throw new AllowError('explain must hold one command document, for example {"explain": {"find": "orders"}}', 'bad explain');
    }
    checkProtocolKeys(document);
    const inner = judgeOne(document.explain, true);
    return { ...inner, words: ['explain', ...inner.words], at: 1 };
  }
  checkProtocolKeys(document);
  const words = wordsOf(document, name);
  if (name === 'aggregate') checkPipeline(document.pipeline);
  return {
    words, name, at: 0, view: viewKey(document, name),
  };
}

// The reader's checks of the shape, which no rule opens, and what the rules decide on. Returns { words, name, at,
// view, viewOfCreate, write, keys, stages, join, joins }: view the key of a view that create makes, else viewOn when
// it stands at any depth of a command on neither list, viewOfCreate whether create made it; keys and stages are those of FORBIDDEN_KEYS and
// FORBIDDEN_STAGES anywhere, join the first stage of JOIN_STAGES anywhere and joins whether there is one, write whether
// the command is one of WRITE_COMMANDS. Throws AllowError for a shape that is refused whatever the
// rules say.
export function judgeCommand(document) {
  const judged = judgeOne(document, false);
  const [join] = keysFrom(document, JOIN_STAGES);
  const listed = READ_COMMANDS.includes(judged.name) || WRITE_COMMANDS.includes(judged.name);
  const [viewOn] = listed ? [] : keysFrom(document, VIEW_ON);
  return {
    ...judged,
    view: judged.view ?? viewOn,
    viewOfCreate: judged.view !== undefined,
    write: WRITE_COMMANDS.includes(judged.name),
    keys: keysFrom(document, FORBIDDEN_KEYS),
    stages: keysFrom(document, FORBIDDEN_STAGES),
    join,
    joins: join !== undefined,
  };
}

// The closed things of a judged command that the matching rule does not open, as one refusal { reason, short, needs? },
// or null. target: { writes, joins }. named: one boolean per word, true when the rule names it. endings: the names
// of the rule's endings +key:NAME. In order: a key, then a stage that no ending names; the command by commandRefusal;
// a key of WRITING_KEYS without writes; a view and a join stage without joins. With nothing named, the refusal is the
// one of every rule.
export function closedRefusal(judged, { writes, joins }, named, endings) {
  const key = judged.keys.find((name) => !endings.includes(name));
  if (key !== undefined) {
    return { reason: `the key ${key} is not allowed here: it runs JavaScript on the server or writes to a collection, and ${NOT_NAMED}`, short: 'forbidden key' };
  }
  const stage = judged.stages.find((name) => !endings.includes(name));
  if (stage !== undefined) return { reason: `the stage ${stage} is not allowed here: ${NOT_NAMED}`, short: 'forbidden stage' };
  const command = commandRefusal(judged.name, named[judged.at] === true, writes);
  if (command !== null) return command;
  const writing = judged.keys.find((name) => WRITING_KEYS.includes(name));
  if (writing !== undefined && !writes) {
    return { reason: `the key ${writing} writes to a collection, and this target does not allow writes`, short: 'forbidden key', needs: WRITES_NEEDED };
  }
  if (judged.view !== undefined && joins !== true) {
    return {
      reason: `the key ${judged.view}${judged.viewOfCreate ? ' of create' : ''} makes a view that reads another collection than the one the rules see, and this target does not set "joins": true`,
      short: 'view refused',
      needs: JOINS_NEEDED,
    };
  }
  if (judged.joins && joins !== true) {
    return {
      reason: `the stage ${judged.join} reads collections other than the one the rules see, and this target does not set "joins": true`,
      short: 'join stage',
      needs: JOINS_NEEDED,
    };
  }
  return null;
}

const ownLimit = (value, most) => Number.isInteger(value) && value >= 1 && value <= most;

// The bounds, set on the judged copy after the decision: find returns one batch of at most RESULT_LIMIT documents,
// aggregate its first batch of at most RESULT_LIMIT, getMore a batch of at most RESULT_LIMIT, and the timed commands
// stop on the server just before the call's time limit. The command inside explain is bounded the same way. Any other
// command is sent as it is. Returns the same document.
export function boundCommand(document, timeoutMs) {
  const [name] = Object.keys(document);
  if (name === 'explain') boundCommand(document.explain, timeoutMs);
  if (name === 'find') {
    const limit = ownLimit(document.limit, RESULT_LIMIT) ? document.limit : RESULT_LIMIT;
    Object.assign(document, { limit, batchSize: limit, singleBatch: true });
  }
  if (name === 'aggregate') document.cursor = { batchSize: RESULT_LIMIT };
  if (name === 'getMore' && !ownLimit(document.batchSize, RESULT_LIMIT)) document.batchSize = RESULT_LIMIT;
  if (TIMED_COMMANDS.includes(name)) {
    const most = Math.max(1, timeoutMs - 1000);
    if (!ownLimit(document.maxTimeMS, most - 1)) document.maxTimeMS = most;
  }
  return document;
}

// A value as written and percent-decoded; twice as written when the decoding fails.
function bothForms(raw) {
  try {
    return [raw, decodeURIComponent(raw)];
  } catch {
    return [raw, raw];
  }
}

// The values of the entries of an authMechanismProperties option, NAME:VALUE separated by commas, whose name ends in
// TOKEN or PASSWORD in any case (AWS_SESSION_TOKEN). A comma or a colon may be written as %2C or %3A; a value keeps
// any later colon.
function secretProperties(raw) {
  return raw.split(/,|%2C/i).flatMap((entry) => {
    const at = entry.search(/:|%3A/i);
    if (at === -1 || !SECRET_PROPERTY.test(entry.slice(0, at))) return [];
    return [entry.slice(at + (entry[at] === ':' ? 1 : 3))];
  });
}

// The pieces of a connection string, as text, by one rule: after the scheme, the host part runs to the first ? or #;
// the user information is the host part before its last @, so a raw / in the password is kept; the host list runs
// from that @ to the first /, and the path from that /. auth is the user information with its @, or '' without one;
// query is the text between ? and #, or null without a ?; fragment is the text from #, or ''. null without a scheme.
// Joined again in this order they give the string back unchanged.
export function uriPieces(uri) {
  const scheme = SCHEME.exec(uri);
  if (scheme === null) return null;
  const rest = uri.slice(scheme[0].length);
  const end = rest.search(HOST_END);
  const hostPart = end === -1 ? rest : rest.slice(0, end);
  const after = hostPart.slice(hostPart.lastIndexOf('@') + 1);
  const slash = after.indexOf('/');
  const tail = end === -1 ? '' : rest.slice(end);
  const hash = tail.indexOf('#');
  return {
    scheme: scheme[0],
    auth: hostPart.slice(0, hostPart.length - after.length),
    hosts: slash === -1 ? after : after.slice(0, slash),
    path: slash === -1 ? '' : after.slice(slash),
    query: tail.startsWith('?') ? tail.slice(1, hash === -1 ? tail.length : hash) : null,
    fragment: hash === -1 ? '' : tail.slice(hash),
  };
}

// The name of each option of a query as the driver reads it (URLSearchParams: + is a space, percent-decoded, a bad
// escape kept as written), lower-cased as the driver compares names. A spelling in other letters or in percent escapes
// is the same name.
const optionNames = (query) => (query === null ? [] : [...new URLSearchParams(query).keys()].map((name) => name.toLowerCase()));

export const MONGO_PORT = 27017;
// How long mongosh waits for the server through a tunnel, in milliseconds: the driver's own default. mongosh itself
// waits only 2000 ms when every host is 127.0.0.1 or localhost and the string names no wait.
export const TUNNEL_SELECTION_MS = 30000;
// The refusals of a connection string through a tunnel. No text holds any part of the string.
export const TUNNEL_REFUSALS = Object.freeze({
  srv: 'a mongodb+srv:// connection string cannot be used through a tunnel: the driver finds its hosts in DNS',
  at: 'the connection string has an @ that is not percent-encoded (%40) other than the one before its host',
  slash: 'the user name or the password of the connection string has a / that is not percent-encoded (%2F)',
  noHost: 'the connection string names no host',
  several: 'the connection string names several hosts; a tunnel reaches one',
  socket: 'the host of the connection string is a socket file or is percent-encoded',
  tls: 'the connection string has a TLS option (tls, ssl, or a name that starts with tls or ssl): through a tunnel the driver cannot check the certificate against the real host',
  loadBalanced: 'the connection string has the option loadBalanced, which cannot be used through a tunnel',
  proxy: 'the connection string has a proxy option (a name that starts with proxy), which would send the connection past the tunnel',
});

// The address of the service through a tunnel: the one host of the connection string, with port 27017 when it names
// none ([v6]:port for an IPv6 host), or { error } with a refusal. The string has passed uriProblem.
export function serviceAddress(uri) {
  if (uri.startsWith('mongodb+srv://')) return { error: TUNNEL_REFUSALS.srv };
  const pieces = uriPieces(uri);
  if (uri.split('@').length - 1 > (pieces.auth === '' ? 0 : 1)) return { error: TUNNEL_REFUSALS.at };
  if (pieces.auth.includes('/')) return { error: TUNNEL_REFUSALS.slash };
  const { hosts } = pieces;
  if (hosts === '') return { error: TUNNEL_REFUSALS.noHost };
  if (hosts.includes(',')) return { error: TUNNEL_REFUSALS.several };
  if (hosts.includes('%') || hosts.toLowerCase().endsWith('.sock')) return { error: TUNNEL_REFUSALS.socket };
  const names = optionNames(pieces.query);
  if (names.some((name) => name.startsWith('tls') || name.startsWith('ssl'))) return { error: TUNNEL_REFUSALS.tls };
  if (names.includes('loadbalanced')) return { error: TUNNEL_REFUSALS.loadBalanced };
  if (names.some((name) => name.startsWith('proxy'))) return { error: TUNNEL_REFUSALS.proxy };
  const close = hosts.startsWith('[') ? hosts.indexOf(']') : -1;
  return hosts.includes(':', close + 1) ? hosts : `${hosts}:${MONGO_PORT}`;
}

// The connection string that mongosh gets through a tunnel, made as text: the host list replaced by address, a / when
// there is no path, every directConnection option taken out (any spelling of the name, as optionNames reads it) and
// directConnection=true added as the last option, before the fragment. When no kept option is serverSelectionTimeoutMS
// (any spelling, even with an empty value), serverSelectionTimeoutMS=TUNNEL_SELECTION_MS is added just before it:
// mongosh would wait only 2 s for a string whose host is 127.0.0.1. Empty options are dropped. The user information,
// the path, every other option and the fragment are kept as written: nothing is decoded and written again.
export function throughTunnel(uri, address) {
  const {
    scheme, auth, path, query, fragment,
  } = uriPieces(uri);
  const kept = query === null ? [] : query.split('&').filter((piece) => piece !== '' && optionNames(piece)[0] !== 'directconnection');
  const wait = kept.some((piece) => optionNames(piece)[0] === 'serverselectiontimeoutms') ? [] : [`serverSelectionTimeoutMS=${TUNNEL_SELECTION_MS}`];
  return `${scheme}${auth}${address}${path === '' ? '/' : path}?${[...kept, ...wait, 'directConnection=true'].join('&')}${fragment}`;
}

// The secrets of a connection string, each as written and percent-decoded: the password of the user information,
// which ends at the last @ before the first ? or #, so a raw / in the password is kept; the value of every option
// whose name ends in password, in any case; and the secret entries of authMechanismProperties. None when there is none.
export function passwordParts(uri) {
  const pieces = uriPieces(uri);
  if (pieces === null) return [];
  const userInfo = pieces.auth.slice(0, -1);
  const colon = userInfo.indexOf(':');
  const password = colon === -1 ? '' : userInfo.slice(colon + 1);
  const options = [...uri.matchAll(PASSWORD_OPTION)].map((match) => match[2]);
  const properties = [...uri.matchAll(MECHANISM_OPTION)].flatMap((match) => secretProperties(match[1]));
  return [password, ...options, ...properties].filter((value) => value !== '').flatMap(bothForms);
}
