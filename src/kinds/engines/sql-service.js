import fs from 'node:fs';
import path from 'node:path';
import {
  decideNamed, describeAllow, fieldWarnings, isRegexRule, markedWith, readerTrace,
} from '../../rules/allowlist.js';
import { statementPlaces } from '../../rules/spans.js';
import { blockRefusal, blockWarnings, describeBlock } from '../../rules/block.js';
import {
  InventoryError, absolutePath, checkAllow, checkBlock, checkInteger, checkKeys, checkReview, checkSecretVariable,
} from '../../inventory/checks.js';
import { REVIEWED } from '../shared.js';
import { resolveProgram } from '../command/index.js';
import { runClient } from './command.js';
import { DOCTOR_MAX_BYTES, clientVerdict, hiddenOf } from './doctor.js';
import { openRelay } from './relay.js';
import { namedAddress, withConnection } from './sql-connection.js';
import {
  calledFunction, heldStart, judgeFindings, matchStatementRule, namedStatementWords, plainName, readStatement, ruleStatement, splitRule,
  sqlBlockRuleWarnings, sqlRuleWarnings, statementTokens,
} from './sql.js';

// What postgres and mysql share: the inventory fields, the session, the decision and running the client. A kind
// gives its names, its dialect, its fixed refusals, how its client is called and its notes, and may choose what CHOICES
// holds.

const BASE_KEYS = ['name', 'host', 'port', 'database', 'user', 'passwordEnv', 'readOnly', 'tls', 'caFile', 'description', 'allow', 'block', 'review'];
const HOST = /^[A-Za-z0-9][A-Za-z0-9.-]*$/;
const MAX_HOST = 253;
const DB_NAME = /^[A-Za-z0-9_.][A-Za-z0-9_.-]{0,62}$/;
// The time limit of the question at open (the version, and the TLS check); one that ends at it opens the target.
const TLS_CHECK_MS = 5000;
// The warning for a read-only target on a server that takes the read-only setting and writes all the same.
export const NOT_HELD = 'this server does not hold read-only: use an account that may only read';
// What the clients print when TLS fails: libpq older than 16 reads PGSSLROOTCERT=system as a file name; psql, the
// MariaDB client and the MySQL client each say the server does not support TLS; every check of a certificate names it.
const OLD_LIBPQ = /root certificate file "system" does not exist/;
const NO_TLS = /does not support SSL|does not support it|doesn't support it/i;
const BAD_CERT = /certificate/i;
// First words that change data, the schema or the server's statistics, in postgres or in mysql; refused on a
// read-only target before the rules. A word of one dialect only is not a statement in the other. Some servers that speak
// these protocols have their own: RESTORE and DENY of CrateDB, BATCH (of DML), RECOVER, SPLIT and DISTRIBUTE of TiDB,
// REVERT of Vitess.
const WRITE_WORDS = [
  'insert', 'update', 'delete', 'merge', 'truncate', 'create', 'alter', 'drop', 'grant', 'revoke', 'comment', 'refresh',
  'reindex', 'cluster', 'call', 'replace', 'rename', 'vacuum', 'analyze', 'reassign', 'security', 'optimize', 'repair',
  'checksum', 'cache', 'load', 'restore', 'deny', 'batch', 'recover', 'split', 'distribute', 'revert',
];
// What a rule for a statement that a read-only target refuses needs.
export const READ_ONLY_NEEDS = 'set "readOnly": false on the target';
// A statement that starts with one of these can hold a statement that writes; DESC and DESCRIBE are EXPLAIN in mysql,
// and COPY runs the statement in its brackets.
const WRAPPERS = ['with', 'explain', 'desc', 'describe', 'trace', 'vexplain', 'copy'];
// REPLACE writes without INTO in mysql; followed by "(" it is the function. EXPLAIN ANALYZE runs CREATE TABLE AS.
const NESTED_WRITES = ['insert', 'update', 'delete', 'merge', 'replace', 'create'];
// TRACE of TiDB and VEXPLAIN of Vitess run the statement they hold, after their own options; one that starts so reads.
const RUNNERS = ['trace', 'vexplain'];
// The functions that take or set a value of a sequence, and the words that cannot stand between NEXT and VALUES
// (sequenceWord).
const SEQUENCE_FUNCTIONS = ['nextval', 'setval'];
const NOT_BETWEEN = [',', '(', ')', 'from'];
const READ_HEADS = ['select', 'with', 'values', 'table', '('];
// The words that start a statement, read or not, after the options of a runner.
const HEADS = [...READ_HEADS, ...WRITE_WORDS, ...NESTED_WRITES, 'set', 'do', 'call', 'show', 'kill', 'admin'];

// What a kind may choose, each with the value that postgres and mysql take. versionQuery: the question at open.
// doctorQuery: the statement of the doctor check.
// serverIn(stdout): the server's name in its answer, or undefined; without it, spec.serverOf of the second line.
// databaseKey: the field that holds the database, checked by checkDatabase(value, at). checkUser(value, at): the check
// of the user name, of the entry and of userEnv. tls: the modes it takes, and
// the mode of an entry that names none, byDefault, or withCaFile when it names a caFile. readOnlySetting: false for a
// server that has no read-only setting at all. errorText({ exitCode, stdout, stderr }): the text of a failed run that
// says why, for the TLS failures and the doctor check. writing(words, dialect): the word that writes, which a read-only
// target refuses, or undefined. textLine(target): the line of the agent notes about the text of a statement.
// openFailure(result, target): { error, wayOut } for a failed run whose reason the kind knows, or null; it goes before
// the TLS failures, also for a tls with which none of those is looked for. atOpen(ask, target): what the kind asks the
// database, after the question at open, of a target that opens; ask(statement, timeoutMs) runs one statement as that
// question does and gives the result of the run, of a run that could not be made too (exitCode null). What atOpen gives
// is kept on the opened entry and on its record as kept, where decide finds it in target.kept. A reconnect asks again.
const CHOICES = {
  versionQuery: 'select version()',
  doctorQuery: 'select 1',
  databaseKey: 'database',
  checkDatabase: (value, at) => checkDbName(value, at),
  checkUser: (value, at) => checkDbName(value, at),
  tls: { modes: ['verify', 'require', 'prefer'], byDefault: 'prefer', withCaFile: 'verify' },
  readOnlySetting: true,
  errorText: (result) => result.stderr,
  writing: (words, dialect) => firstWriting(words, dialect),
  openFailure: () => null,
  atOpen: undefined,
  textLine: () => '- One statement of plain SQL: a `;` only at the very end, no comments, no backslash, no `$`, no prefixed strings such as `E\'...\'`. Quote a string with single quotes and double a quote inside it.',
};
// The values of tls with which no TLS failure is looked for: prefer checks nothing, and off, which a kind may give an
// entry that names none, uses no TLS.
const UNCHECKED_TLS = ['prefer', 'off'];

// '"a"', '"a" or "b"', '"a", "b" or "c"'.
const oneOf = (words) => {
  const quoted = words.map((word) => `"${word}"`);
  return quoted.length === 1 ? quoted[0] : `${quoted.slice(0, -1).join(', ')} or ${quoted.at(-1)}`;
};

export function checkDbHost(value, where) {
  if (typeof value !== 'string' || value.length > MAX_HOST || !HOST.test(value)) {
    throw new InventoryError(`${where}: host: must be a host name or address of letters, digits, "." and "-", at most ${MAX_HOST} characters, not starting with "-"`);
  }
  return value;
}

export function checkDbName(value, at) {
  if (typeof value !== 'string' || !DB_NAME.test(value)) {
    throw new InventoryError(`${at}: must be 1 to 63 letters, digits, "_", "-" and ".", not starting with "-"`);
  }
  return value;
}

// readOnly of an entry: true when absent. The sqlite kind uses it too.
export function checkReadOnly(value, where) {
  if (value === undefined) return true;
  if (typeof value !== 'boolean') throw new InventoryError(`${where}: readOnly: must be true or false`);
  return value;
}

// TLS is the owner's choice, never required: left out, it is the default of the kind (for postgres and mysql prefer,
// TLS when the server offers it, no check), and another default when the entry names a caFile (verify, which alone
// uses it).
function checkTls(entry, where, tls) {
  if (entry.tls === undefined) return entry.caFile === undefined ? tls.byDefault : tls.withCaFile;
  if (!tls.modes.includes(entry.tls)) throw new InventoryError(`${where}: tls: must be ${oneOf(tls.modes)}`);
  return entry.tls;
}

// The CA file a verify target trusts: absolute or after ~/, expanded and normalised; null when left out. With require
// or prefer nothing checks the certificate, so the file would do nothing there.
function checkCaFile(entry, tls, where) {
  if (entry.caFile === undefined) return null;
  const file = path.resolve(absolutePath(entry.caFile, `${where}: caFile`));
  if (tls !== 'verify') throw new InventoryError(`${where}: caFile: is used only with "tls": "verify"; this target has "tls": "${tls}"`);
  return file;
}

const caFileError = (file) => `caFile ${file} is not a file that can be read`;

function isReadableFile(file) {
  try {
    fs.accessSync(file, fs.constants.R_OK);
    return fs.statSync(file).isFile();
  } catch {
    return false;
  }
}

// The text in lower case without the names of the target (host, user, database) that hold the word certificate and are
// longer than it, taken out as plain text, the longest first: a host such as certificate-db.internal must not look like
// a word of the client. Every other name stays, so that a short name such as a or cert, or a name that is exactly the
// word, cannot break a real failure.
function withoutNames(text, target, databaseKey) {
  const names = [target.host, target.user, target[databaseKey]]
    .filter((name) => typeof name === 'string' && BAD_CERT.test(name) && name.length > 'certificate'.length);
  return names.sort((a, b) => b.length - a.length)
    .reduce((rest, name) => rest.split(name.toLowerCase()).join(''), text.toLowerCase());
}

// The bundle of the extra CAs that a target uses: bundle, the path that start or doctor wrote, for a verify target
// without a caFile of its own; null for every other target, and when there is no bundle (null, or not given), so that
// such a target gets exactly what it got before.
function bundleOf(target, bundle) {
  return target.tls === 'verify' && target.caFile === null && typeof bundle === 'string' ? bundle : null;
}

// The host a certificate was checked against, in a way out: never its name, since no host is shown; for a host from a
// connection string the name of the variable, for one from a portforward entry (forward, its name) the "to" of that
// entry, else the field "host" of the target.
function checkedHost(target, forward) {
  if (target.uriEnv !== undefined) return `the host in ${target.uriEnv}`;
  return forward === undefined ? 'the "host" of this target' : `the host in "to" of portforward ${forward}`;
}

// The way out of a certificate that did not verify, by what it was checked against: the CA in caFile, the bundle of
// the extra CAs, or the system's CAs. It names a way to skip the check only with the modes, of those of the kind, that
// check no certificate.
function certificateWayOut(target, caBundle, forward, modes) {
  const host = checkedHost(target, forward);
  const skipping = ['require', 'prefer'].filter((mode) => modes.includes(mode));
  const skip = skipping.length === 0 ? null : `set "tls" to ${oneOf(skipping)} to skip the check`;
  if (target.caFile !== null) {
    return `the certificate was checked against the CA in "caFile" and ${host}; check that "caFile" names the CA that signed it, and that the certificate names this host`;
  }
  if (caBundle !== null) {
    return `the certificate was checked against the CAs that Node trusts, the extra CAs and ${host}; check that "extraCaFiles" or --extra-ca-file names the CA that signed it, ${skip === null ? 'or name it in "caFile"' : `name it in "caFile", or ${skip}`}`;
  }
  return `the certificate was checked against the system's CAs and ${host}; name the CA that signed it in "caFile"${skip === null ? '' : `, or ${skip}`}`;
}

// The failure of a server that offers no TLS, in the form of tlsFailure.
function noTlsFailure(target, modes) {
  const without = modes.includes('prefer') ? '; set "tls" to "prefer" to connect without it' : '';
  return { error: 'the server does not offer TLS', wayOut: `"tls" is "${target.tls}", which needs TLS${without}` };
}

// Why a failed TLS check skips the target, from the client's standard error: { error, wayOut }, or null when the
// failure is not about TLS. error is the short reason of the SKIPPED line; wayOut names the fields that fix it, and
// the extra CAs when the client got their bundle, caBundle; forward is the name of the portforward entry of the target,
// which the tunnel carries, or not given. A text that names a certificate counts only for verify: with require nothing
// checks one, so such a text (a client certificate the server asks for, for example) is not a TLS failure. The word is
// looked for only after the names of the target that hold the word and are longer than it (host, user, database) were
// taken out of the text, so that a host such as certificate-db.internal is not one. databaseKey: the field of the
// database; modes: the values of tls of the kind, which alone a way out names.
export function tlsFailure(text, target, caBundle = null, forward = undefined, {
  databaseKey = CHOICES.databaseKey, modes = CHOICES.tls.modes,
} = {}) {
  if (OLD_LIBPQ.test(text)) {
    return { error: 'this psql cannot use the system\'s CAs', wayOut: 'using the system\'s CAs needs libpq 16 or later; name the CA that signed the server\'s certificate in "caFile"' };
  }
  if (NO_TLS.test(text)) return noTlsFailure(target, modes);
  if (target.tls !== 'verify' || !BAD_CERT.test(withoutNames(text, target, databaseKey))) return null;
  return { error: 'the server\'s TLS certificate did not verify', wayOut: certificateWayOut(target, caBundle, forward, modes) };
}

// Whether a run of the client failed because a connection pooler refused the startup options (PGOPTIONS):
// spec.startupRefused says so of its text. A kind without it, a run that passed, and a run that ran into the time limit
// or was stopped never do: the text of those is never read.
const startupRefused = (spec, result) => spec.startupRefused !== undefined && result.exitCode !== 0 && !result.timedOut
  && spec.startupRefused(result.stderr);

// One run of the client as invoke, the invocation of the kind, makes it: fixedArgs, words, childEnv, folderPaths, input
// and files, with the variables of spec.programEnv(folder), folder being the one of the program behind its links; what
// the invocation gives wins over them. A target for which spec.relay says so gets a relay of the run (openRelay), whose
// host and port invoke is given, and which is closed with the run; it connects to the tunnel when there is one, checks
// no certificate for tls require, and counts in the time limit. A relay that fails gives the result of a client that
// failed, and nothing starts. The result is the one of runClient as the kind reads it (asRead).
async function runMade(spec, target, program, invoke, {
  tunnel, timeoutMs, signal, ...options
}) {
  const started = Date.now();
  const relay = spec.relay?.(target) === true ? await openRelay({
    address: tunnel ?? { host: target.host, port: target.port },
    name: target.host,
    checked: target.tls !== 'require',
    caFile: target.caFile,
    secondHandshake: spec.secondHandshake,
    timeoutMs,
    signal,
  }) : null;
  if (relay !== null && relay.port === undefined) return relayFailure(relay, target, spec.tls.modes);
  try {
    const {
      fixedArgs, words, childEnv, folderPaths, input, files,
    } = invoke(relay === null ? {} : { relay: { host: relay.host, port: relay.port } });
    const result = await runClient({
      program,
      fixedArgs,
      words,
      childEnv: { ...spec.programEnv?.(folderOf(program)), ...childEnv },
      folderPaths,
      input,
      files,
      timeoutMs: relay === null ? timeoutMs : Math.max(1, timeoutMs - (Date.now() - started)),
      signal,
      ...options,
    });
    return asRead(spec, result);
  } finally {
    await relay?.close();
  }
}

// The result of a run whose relay could not be opened: the reason as the error output, or the time limit. For a server
// that offers no TLS (noTls of the relay) the reason is that of noTlsFailure with its way out, and noTls says so.
function relayFailure({ error = '', noTls = false }, target, modes) {
  const failure = noTls ? noTlsFailure(target, modes) : null;
  return {
    exitCode: error === '' ? null : 1, stdout: '', stderr: failure === null ? error : `${failure.error}; ${failure.wayOut}`, timedOut: error === '', truncated: false, noTls,
  };
}

// Why a failed run of the question at open or of the doctor check is a failure of TLS, or null: a relay that found no
// TLS says so itself; else tlsFailure reads the error text of the kind, for a target whose TLS is checked.
function failedTls(spec, result, target, caBundle, forward) {
  if (result.noTls === true) return noTlsFailure(target, spec.tls.modes);
  return UNCHECKED_TLS.includes(target.tls) ? null : tlsFailure(spec.errorText(result), target, caBundle, forward, namedBy(spec));
}

// The result of a run as the kind reads it. A run that finished (the client ended on its own, not at the time limit, a
// stop or the output limit) gets the verdict of spec.passed on its exit code and both streams, as the client printed
// them: the exit code is then 0 for a run that passed, and else the client's own, or 1 where that was 0. Then
// spec.cleanStdout gives the output that is shown, of every run.
function asRead(spec, result) {
  const {
    exitCode, stdout, stderr, timedOut, truncated,
  } = result;
  const finished = exitCode !== null && !timedOut && !truncated;
  let code = exitCode;
  if (spec.passed !== undefined && finished) code = spec.passed({ exitCode, stdout, stderr }) ? 0 : exitCode || 1;
  return { ...result, exitCode: code, stdout: spec.cleanStdout === undefined ? stdout : spec.cleanStdout(stdout) };
}

// The folder of a program, behind its links; of its path as it is when it cannot be found.
function folderOf(program) {
  try {
    return path.dirname(fs.realpathSync(program));
  } catch {
    return path.dirname(program);
  }
}

// One statement run through the client and the settings of a call, as the questions at open are (probe: true).
function runQuestion(spec, target, program, statement, {
  env, secrets, signal, tunnel, caBundle, timeoutMs, startupOptions,
}) {
  const invoke = (relay) => spec.invocation(target, statement, {
    password: secrets[target.passwordEnv], timeoutMs, tunnel, caBundle, probe: true, startupOptions, ...relay,
  });
  return runMade(spec, target, program, invoke, {
    env, tunnel, timeoutMs, maxBytes: DOCTOR_MAX_BYTES, signal,
  });
}

// What the kind asks at open (atOpen), or undefined for a kind without it. A run that cannot be made gives the result of
// a client that did not run.
async function keptAtOpen(spec, target, program, ctx) {
  if (spec.atOpen === undefined) return undefined;
  const ask = async (statement, timeoutMs) => {
    try {
      return await runQuestion(spec, target, program, statement, { ...ctx, timeoutMs });
    } catch {
      return {
        exitCode: null, stdout: '', stderr: '', timedOut: false, truncated: false,
      };
    }
  };
  return spec.atOpen(ask, target);
}

// The question at open, asked once for every tls mode: spec.versionQuery through the client and the settings of a
// call (probe: true, so that psql reads the answer without a cursor), with the bundle caBundle or null. It is the TLS
// check of verify and require too. When a pooler refuses the startup options (startupRefused), it is asked once more
// without them, and learned says so: { startupOptions: false }, which every later call of the open target keeps; the
// settings inside the transaction stay on both tries. Gives { failure, server, learned }: failure is what tlsFailure
// gives for the failed check of the last try, else null; server is what spec.serverOf reads in the answer, or
// undefined; learned is {} or { startupOptions: false }. A failure that is not about TLS, a client that could not run
// at all (its folder cannot be made), the time limit and a stop give neither failure nor server, so the target opens as
// before: the text of a client that ran into the time limit or was stopped is never read.
async function askServer(spec, target, program, {
  env, secrets, signal, tunnel, caBundle,
}) {
  const ask = (startupOptions) => runQuestion(spec, target, program, spec.versionQuery, {
    env, secrets, signal, tunnel, caBundle, timeoutMs: TLS_CHECK_MS, startupOptions,
  });
  let learned = {};
  let result;
  try {
    result = await ask(true);
    if (startupRefused(spec, result)) {
      learned = { startupOptions: false };
      result = await ask(false);
    }
  } catch {
    return { failure: null, server: undefined, learned };
  }
  if (result.timedOut) return { failure: null, server: undefined, learned };
  if (result.exitCode === 0) return { failure: null, server: serverIn(spec, result.stdout), learned };
  return { failure: failureOf(spec, result, target, caBundle, tunnel), server: undefined, learned };
}

// Why a failed run skips the target: the failure that the kind names (openFailure), else that of TLS, or null.
function failureOf(spec, result, target, caBundle, tunnel) {
  return spec.openFailure(result, target) ?? failedTls(spec, result, target, caBundle, tunnel?.forward);
}

// What tlsFailure takes of the kind.
const namedBy = (spec) => ({ databaseKey: spec.databaseKey, modes: spec.tls.modes });

// The server's name in the answer to the question at open: what the kind reads in the whole answer, else what
// spec.serverOf reads in its second line, which follows the name of the column.
function serverIn(spec, stdout) {
  return spec.serverIn === undefined ? spec.serverOf((stdout.split('\n')[1] ?? '').trim()) : spec.serverIn(stdout);
}

// What open learned about the client and the server and every call needs: the mysql family and the server, when known.
const learnedOf = (opened) => ({
  ...(opened.family === undefined ? {} : { family: opened.family }), ...(opened.server === undefined ? {} : { server: opened.server }),
  ...(opened.kept === undefined ? {} : { kept: opened.kept }),
});

// What the doctor check needs and the opened entry may lack: the trial of a tunnelled target runs before open, so the
// entry has no program and no family. Finds them as open does: { program, learned } (learned holds the family, or
// nothing), { error } when the program cannot be found or the caFile cannot be read (the text of open, never a way
// out), or { error, wayOut } when the family cannot be learned or does not fit the TLS mode; clientFamily is told
// whether the entry has a tunnel. An entry that open made has both, and nothing runs or is checked again.
async function clientOf(spec, opened, ctx) {
  let { program } = opened;
  const { target } = opened;
  if (program === undefined) {
    const resolved = resolveProgram(spec.program(target, ctx.env), ctx.env);
    if (resolved.error !== undefined) return { error: resolved.error };
    ({ program } = resolved);
    if (target.caFile !== null && !isReadableFile(target.caFile)) return { error: caFileError(target.caFile) };
  }
  if (opened.family !== undefined || spec.clientFamily === undefined) {
    return { program, learned: learnedOf(opened) };
  }
  const learned = await spec.clientFamily(target, program, { ...ctx, tunnel: opened.tunnel });
  return learned.error === undefined ? { program, learned } : learned;
}

// The TLS of the opening line: the mode, then with caFile for a target that names one, or with the extra CAs for one
// that uses their bundle, caBundle.
function tlsText(target, caBundle) {
  if (target.caFile !== null) return `TLS ${target.tls} with caFile`;
  return caBundle === null ? `TLS ${target.tls}` : `TLS ${target.tls} with the extra CAs`;
}

// A list of rules, never "any", each word rule split by the SQL reader. The sqlite kind uses it too.
export function checkSqlAllow(entry, where, noun, dialect) {
  if (entry.allow === 'any') {
    throw new InventoryError(`${where}: allow: "any" is not supported for ${noun}s; list the statements`);
  }
  const allow = checkAllow(entry, where, { any: false });
  allow.forEach((rule, i) => {
    if (isRegexRule(rule)) return;
    try {
      splitRule(rule, dialect);
    } catch (err) {
      throw new InventoryError(`${where}: allow[${i}]: ${err.message}`);
    }
  });
  return allow;
}

// The block list of a target of a SQL kind: checkBlock, then each word rule split by the SQL reader, as checkSqlAllow
// splits an allow rule, so that a rule the reader refuses is an inventory error and never a rule that matches nothing.
// The sqlite kind uses it too.
export function checkSqlBlock(entry, where, dialect) {
  const block = checkBlock(entry, where);
  block.forEach((rule, i) => {
    if (isRegexRule(rule)) return;
    try {
      splitRule(rule, dialect);
    } catch (err) {
      throw new InventoryError(`${where}: block[${i}]: ${err.message}`);
    }
  });
  return block;
}

// The refusal of the first block rule of the target that matches the words of a statement, or null. The words are those
// that an allow rule sees: a regex rule is tried on them joined by single spaces (blockRefusal), a word rule through
// matchStatementRule, where * is one value. Every decide of a SQL kind calls it right after its reader and its form
// checks. The sqlite kind uses it too.
export function blockedStatement(words, target, dialect) {
  return blockRefusal(words, target.block, (args, rule) => matchStatementRule(args, rule, dialect), (args, rule) => namedStatementWords(args, rule, dialect));
}

// The warnings of the block list of a target: the word rules that block less than they seem to or nothing
// (sqlBlockRuleWarnings), then those of blockWarnings: a slow block pattern, and an allow rule that a block rule makes
// dead, judged on statementTokens, where a * covers only a *. None for a target without a list. The sqlite kind uses it
// too.
export function blockRuleWarnings(target, dialect) {
  if (!Array.isArray(target.block)) return [];
  return [
    ...sqlBlockRuleWarnings(target.block, dialect),
    ...blockWarnings(target.allow, target.block, (rule) => statementTokens(rule, dialect)),
  ];
}

// The line of the agent notes for a block list that is not empty, or none. The sqlite kind uses it too.
export function blockedLine(target) {
  return Array.isArray(target.block) && target.block.length > 0
    ? [`- Blocked statements: ${describeBlock(target.block)} (refused whatever is allowed, and never sent to a reviewer)`]
    : [];
}

// Whether a read-only target refuses the words: a first word that writes, into followed by a name, which makes a new
// table (into followed by @ fills a mysql variable), a runner whose statement does not start as a read (or that holds
// none), or a wrapper that holds a write.
export function writesData(words) {
  if (WRITE_WORDS.includes(words[0])) return true;
  if (words.some((word, i) => word === 'into' && words[i + 1] !== '@')) return true;
  if (RUNNERS.includes(words[0]) && !READ_HEADS.includes(words.slice(1).find((word) => HEADS.includes(word)))) return true;
  return WRAPPERS.includes(words[0]) && words.some((word, i) => NESTED_WRITES.includes(word) && !(word === 'replace' && words[i + 1] === '('));
}

// The decision of a SQL kind on the words of a statement, after its reader, through decideNamed: for each rule that
// matches, and for each way of matching it, the findings of the kind's fixed lists (found) that the way does not pass,
// then read-only, where writing(words) gives the word that writes, or undefined. A way that names every word a finding
// tests passes it. { decision, passed }: passed holds the findings that the way which allowed the statement passed, else
// none, so that what the run needs (runOf, -safe) comes from the same way as the decision.
export function decideStatement(words, target, {
  found, writing, dialect,
}) {
  let passed = [];
  const check = (args, named) => {
    const judged = judgeFindings(found, named);
    passed = judged.passed;
    if (judged.refusal !== null) return judged.refusal;
    const word = target.readOnly === false ? undefined : writing(words);
    if (word === undefined) return null;
    return { reason: `"${word}" can change data or the schema, and this target is read-only`, short: 'read-only target', needs: READ_ONLY_NEEDS };
  };
  const decision = decideNamed(words, target.allow, check, (args, rule, way) => namedStatementWords(args, rule, dialect, way));
  return { decision, passed: decision.allowed ? passed : [] };
}

// The warnings of the word rules of a target that its fields stop: the simplest statement of each rule (ruleStatement),
// decided by that rule alone, refused with needs. findings(words, text) gives the findings of the kind.
export function statementFieldWarnings(target, { findings, writing, dialect }) {
  return fieldWarnings(target.allow, (_words, rule) => {
    const words = ruleStatement(splitRule(rule, dialect));
    return decideStatement(words, { ...target, allow: [rule] }, {
      found: findings(words, words.join(' ')), writing, dialect,
    }).decision;
  });
}

// What takes or sets a value of a sequence, which writes, and which TiDB and Vitess do in a read-only transaction all
// the same: a call of nextval or setval, also with its schema, quoted or with spaces before the bracket (MariaDB,
// TiDB, PostgreSQL). In mysql also NEXT VALUE FOR (MariaDB, TiDB) or FROM (Vitess); NEXT n VALUES, with one to three
// words between NEXT and VALUES and no comma, bracket or FROM among them (Vitess: NEXT 1000 VALUES FROM s); and
// .nextval after a name, also quoted (MariaDB in Oracle mode). In postgres these are a column, an alias or a VALUES
// list, and its read-only transaction stops what sets a sequence. The word that the refusal names: the function, next
// or nextval; or undefined. PREVIOUS VALUE FOR, lastval and currval only read, and pass. Each word is looked at once,
// and the words after NEXT only up to VALUES, so the time grows with the length of the statement.
function sequenceWord(words, dialect) {
  const called = calledFunction(words, SEQUENCE_FUNCTIONS, []);
  if (called !== undefined || dialect !== 'mysql') return called;
  for (const [i, word] of words.entries()) {
    if (word === 'next') {
      if (words[i + 1] === 'value' && ['for', 'from'].includes(words[i + 2])) return word;
      const end = words.slice(i + 2, i + 5).indexOf('values');
      if (end !== -1 && !words.slice(i + 1, i + 2 + end).some((between) => NOT_BETWEEN.includes(between))) return word;
    }
    if (words[i - 1] === '.' && plainName(word) === 'nextval') return 'nextval';
  }
  return undefined;
}

// The word of a statement that writes, for a read-only target of postgres or mysql, or undefined. SET STATEMENT ... FOR
// (heldStart) writes when the settings before FOR take a value of a sequence, or the statement after FOR writes,
// judged as a statement of its own, which gives its own word. One whose FOR cannot be found for certain gives set
// when a word follows a FOR, since that word may start a statement that writes; with no word after a FOR nothing can
// run, and a rule such as set statement ..., whose simplest statement has none, gets no warning. Any other statement
// gives its first word when writesData says that it writes, else the word of sequenceWord.
function firstWriting(words, dialect) {
  const held = heldStart(words);
  if (held === -1) return writesData(words) ? words[0] : sequenceWord(words, dialect);
  if (held !== null) return sequenceWord(words.slice(0, held), dialect) ?? firstWriting(words.slice(held), dialect);
  return words.some((word, i) => word === 'for' && i < words.length - 1) ? words[0] : undefined;
}

function address(target, databaseKey) {
  const named = namedAddress(target, databaseKey);
  if (named !== null) return named;
  return `${target.user}@${target.host}:${target.port}/${target[databaseKey]}`;
}

// spec: key, flag, label, word, noun, countNoun, title, dialect, defaultPort, sample, extraKeys, extra(entry, where),
// findings(words), the findings of the fixed lists (judgeFindings), program(target, env), invocation(target, statement,
// { password, timeoutMs, tunnel, caBundle, run, probe, startupOptions }), where run is what the decision of a call gave
// runOf (an empty object for every other run), probe is true for the question at open and startupOptions is false when
// the client must send no startup options, serverOf(value), the name of the server
// that the answer to select version() gives, or undefined, notHolding, the servers that take the read-only setting and
// write all the same, notes, tool, and optionally runOf(passed), what a call that passed these findings needs at its
// run, startupRefused(text), whether the text of a failed run says that a connection pooler refused the startup
// options, clientFamily(target, program, ctx), which gives { family } or { error, wayOut } before the
// TLS check, doctorAdvice(target, program, result, ctx), a fixed text that the doctor check adds for the owner, or null
// and tunnelProblem(target). The invocation puts the loopback address and port of the tunnel (when it is given)
// where the client connects, and without one it is what it was before; it may give input, the text of the standard
// input of the client, and files, private files of the folder of the call (runClient). A kind whose client gets the
// password in such a text or file gives writtenForms(password), the password as it is written there, which is hidden as
// the password is. passed({ exitCode, stdout, stderr }) says whether a finished run passed, and cleanStdout(stdout) gives
// the output that is shown (asRead). relay(target) says that the client of this target cannot check a certificate: the
// invocation then gets relay, the host and port of a relay of the run, where the client connects without TLS (runMade).
// secondHandshake(bytes) is for a server that asks the relay for a second TLS handshake (openRelay).
// programEnv(folder) gives variables of the client that point into the folder of the program. CHOICES
// holds the other choices. A kind with no tunnelProblem takes verify through a tunnel. caBundle is the path of the
// bundle of the extra CAs, which holds the default CAs of the process, the system's CAs and the extra ones, and which
// the client trusts when the target names no caFile, or null: then the invocation is what it was before.
export function sqlServiceKind(given) {
  const spec = { ...CHOICES, ...given };
  const { key, dialect, databaseKey } = spec;
  const baseKeys = BASE_KEYS.map((name) => (name === 'database' ? databaseKey : name));
  // The password as a reply can show it, and as the script or a file of the client holds it.
  const forms = (password) => [...spec.printedForms(password), ...(spec.writtenForms?.(password) ?? [])];
  const findings = (words) => spec.findings(words);
  const writing = (words) => spec.writing(words, dialect);
  const runOf = spec.runOf ?? (() => ({}));
  return withConnection({
    key,
    flag: spec.flag,
    label: spec.label,
    glyph: spec.glyph,
    word: spec.word,
    noun: spec.noun,
    countNoun: spec.countNoun,
    brokered: true,
    // The client is a program, so a tunnel is a loopback listener; the service is the target's own host and port.
    tunnelListener: true,
    tunnelTo(target) {
      const port = target.port ?? spec.defaultPort;
      return target.host.includes(':') ? `[${target.host}]:${port}` : `${target.host}:${port}`;
    },
    ...(spec.tunnelProblem === undefined ? {} : { tunnelProblem: spec.tunnelProblem }),
    sample: spec.sample,
    validate(entry, where, { reviewers }) {
      checkKeys(entry, [...baseKeys, ...spec.extraKeys], where);
      const host = checkDbHost(entry.host, where);
      const port = checkInteger(entry.port, spec.defaultPort, 1, 65535, `${where}: port`);
      const database = spec.checkDatabase(entry[databaseKey], `${where}: ${databaseKey}`);
      const user = spec.checkUser(entry.user, `${where}: user`);
      const passwordEnv = checkSecretVariable(entry.passwordEnv, `${where}: passwordEnv`, 'the password');
      const readOnly = checkReadOnly(entry.readOnly, where);
      const tls = checkTls(entry, where, spec.tls);
      const caFile = checkCaFile(entry, tls, where);
      const allow = checkSqlAllow(entry, where, spec.noun, dialect);
      const block = checkSqlBlock(entry, where, dialect);
      return {
        kind: key,
        name: entry.name,
        host,
        port,
        [databaseKey]: database,
        user,
        passwordEnv,
        readOnly,
        tls,
        caFile,
        ...spec.extra(entry, where),
        description: entry.description ?? '',
        allow,
        block,
        ...checkReview(entry, where, reviewers, allow, { programs: false }),
      };
    },
    secrets(target) {
      return { env: [target.passwordEnv], files: [] };
    },
    // The password as a reply of this client can show it when that is not the password as it is, from the kind's
    // printedForms, and as its script or files write it (writtenForms); the core hides these forms with the password.
    hiddenForms(target, secrets) {
      return forms(secrets[target.passwordEnv]);
    },
    // The CA files, which no local target may reach, so that no agent can replace one. The entries of another
    // inventory file come here as they are written; otherSecretFiles keeps the texts that are paths.
    secretFiles(targets) {
      return targets.map((target) => target.caFile).filter((file) => typeof file === 'string');
    },
    ruleWarnings(target) {
      return [
        ...sqlRuleWarnings(target.allow, dialect), ...statementFieldWarnings(target, { findings, writing, dialect }),
        ...blockRuleWarnings(target, dialect),
      ];
    },
    // ctx is the context of open, with extraCaBundle when start or doctor wrote the bundle of the extra CAs.
    openingMessage(target, ctx = {}) {
      // Nothing of TLS for a target that uses none.
      const tls = target.tls === 'off' ? '' : `, ${tlsText(target, bundleOf(target, ctx.extraCaBundle))}`;
      return `${address(target, databaseKey)}, ${target.readOnly === false ? 'read-write' : 'read-only'}${tls}`;
    },
    // The program and what the kind learns about its client, for every mode, then the question at open (askServer)
    // once: the server, and for verify and require the TLS check, with the bundle of the extra CAs for a target that
    // uses it, which the extras keep for every call and the doctor check, as they keep startupOptions false when a
    // pooler refused the startup options, until the next open or reconnect. prefer checks no TLS. A failure skips the
    // target, and the way out is said on a line of its own, which is never cut. A read-only target on a server of
    // spec.notHolding opens with the warning NOT_HELD, a WARN line of start and doctor that no agent sees.
    async open(target, ctx) {
      const resolved = resolveProgram(spec.program(target, ctx.env), ctx.env);
      if (resolved.error !== undefined) return { ok: false, error: resolved.error };
      const { program } = resolved;
      if (target.caFile !== null && !isReadableFile(target.caFile)) {
        return { ok: false, error: caFileError(target.caFile) };
      }
      const caBundle = bundleOf(target, ctx.extraCaBundle);
      const learned = spec.clientFamily === undefined ? {} : await spec.clientFamily(target, program, ctx);
      const asked = learned.error === undefined
        ? await askServer(spec, { ...target, ...learned }, program, { ...ctx, caBundle })
        : { failure: learned };
      if (asked.failure !== null) {
        ctx.say(asked.failure.wayOut);
        return { ok: false, error: asked.failure.error };
      }
      const kept = await keptAtOpen(spec, { ...target, ...learned }, program, { ...ctx, caBundle, startupOptions: asked.learned.startupOptions !== false });
      const server = asked.server === undefined ? {} : { server: asked.server };
      const warned = target.readOnly !== false && spec.notHolding.includes(asked.server);
      return {
        ok: true,
        extras: {
          program, ...(caBundle === null ? {} : { caBundle }), ...learned, ...server, ...asked.learned, ...(kept === undefined ? {} : { kept }),
        },
        ...(warned ? { notes: [NOT_HELD] } : {}),
      };
    },
    // The target as start recorded it; an empty block list is left out, as on the other kinds.
    record(opened, { reviewed }) {
      const { review, block, ...target } = opened.target;
      return {
        ...target, ...(block?.length > 0 ? { block } : {}), program: opened.program, ...learnedOf(opened), state: 'up', ...(reviewed ? { review: true } : {}),
      };
    },
    downMessage() {
      return 'the call service is not answering';
    },
    backMessage: 'the call service is back',
    // The reader first, then the block list (blockedStatement), whose refusal is never reviewed. Then for each rule that
    // matches, the fixed lists that it does not pass and read-only; none of their refusals is reviewed. An allowed call
    // carries in run what its run needs (runOf), when it needs something; a blocked one never has run.
    decide(target, input) {
      let words;
      try {
        words = readStatement(input, dialect);
      } catch (err) {
        return markedWith({ allowed: false, reason: err.message, short: err.short }, () => readerTrace(err));
      }
      const blocked = blockedStatement(words, target, dialect);
      if (blocked !== null) return blocked;
      const { decision, passed } = decideStatement(words, target, { found: findings(words), writing, dialect });
      const run = runOf(passed);
      return { ...decision, ...(Object.keys(run).length === 0 ? {} : { run }), argv: words };
    },
    // The places of the words of a statement in the statement as the log keeps it, whole.
    wordPlaces: (text) => statementPlaces(text, dialect),
    // The statement the agent sent, as one argument; the password only in the child's environment; the tunnel and the
    // bundle of the extra CAs of the opened entry, none when it has none, and no startup options when its open learned
    // that the pooler refuses them; what the decision said the run needs, which a call that a reviewer allowed never
    // has. A call is never tried a second time.
    perform(target, decision, {
      env, secrets, timeoutMs, maxBytes, signal, input, opened,
    }) {
      const invoke = (relay) => spec.invocation(target, input, {
        password: secrets[target.passwordEnv],
        timeoutMs,
        tunnel: opened?.tunnel,
        caBundle: opened?.caBundle ?? null,
        run: decision.run ?? {},
        startupOptions: opened?.startupOptions !== false,
        ...relay,
      });
      return runMade(spec, target, target.program, invoke, {
        env, tunnel: opened?.tunnel, timeoutMs, maxBytes, signal,
      });
    },
    // The doctor check: spec.doctorQuery (select 1) through the same client and invocation as a call, through the tunnel when the entry has
    // one, and without the startup options when open learned that the pooler refuses them; when it did not and the
    // pooler refuses them (startupRefused), the query runs once more without them, as at open. The program and the
    // family come from open, or are found here for the entry of the trial, which has none.
    // A failure that open's TLS check would name, or a family that open would refuse, gives open's reason as detail
    // and its way out as wayOut, so that the trial of a tunnelled target says what an untunnelled one says. A client
    // that ran into the time limit or was stopped gets the usual verdict. Any other result gets the kind's doctorAdvice,
    // a fixed text for the owner, after the detail; the trial of a tunnelled target at start runs this check too, so its
    // SKIPPED line can show the text, where the kind's advice does not need what only open learns. The bundle of the
    // extra CAs is the one open kept, or for the entry of the trial, which open has not seen, the one of
    // ctx.extraCaBundle.
    async doctor(opened, ctx) {
      const { secrets, timeoutMs, signal } = ctx;
      const client = await clientOf(spec, opened, ctx);
      if (client.error !== undefined) {
        return { ok: false, detail: client.error, ...(client.wayOut === undefined ? {} : { wayOut: client.wayOut }) };
      }
      const target = { ...opened.target, ...client.learned };
      const caBundle = opened.caBundle ?? bundleOf(target, ctx.extraCaBundle);
      const check = (startupOptions) => {
        const invoke = (relay) => spec.invocation(target, spec.doctorQuery, {
          password: secrets[target.passwordEnv], timeoutMs, tunnel: opened.tunnel, caBundle, startupOptions, ...relay,
        });
        return runMade(spec, target, client.program, invoke, {
          env: ctx.env, tunnel: opened.tunnel, timeoutMs, maxBytes: DOCTOR_MAX_BYTES, signal,
        });
      };
      const startupOptions = opened.startupOptions !== false;
      const first = await check(startupOptions);
      const result = startupOptions && startupRefused(spec, first) ? await check(false) : first;
      const failure = result.exitCode === 0 || result.timedOut ? null : failureOf(spec, result, target, caBundle, opened.tunnel);
      if (failure !== null) return { ok: false, detail: failure.error, wayOut: failure.wayOut };
      const verdict = clientVerdict({ ...result, stderr: spec.errorText(result) }, {
        name: spec.word, describe: () => `${spec.doctorQuery} answered`, hidden: hiddenOf(secrets, forms(secrets[target.passwordEnv])), signal,
      });
      const advised = spec.doctorAdvice !== undefined && !result.timedOut && !signal.aborted;
      const advice = advised ? await spec.doctorAdvice(target, client.program, result, ctx) : null;
      return advice === null ? verdict : { ...verdict, detail: `${verdict.detail}; ${advice}` };
    },
    toolBullet: `- \`${spec.tool.name} { target, query, timeout_seconds? }\` - run one allowlisted SQL statement on a ${spec.title} target.`,
    cutHint: 'fewer columns, a WHERE and a LIMIT, or count(*) first',
    agentSection(target) {
      const lines = [
        `### ${spec.title} target \`${target.name}\`${target.description ? ` - ${target.description}` : ''}`,
        '',
        `- Tool: \`${spec.tool.name}\` with \`target: "${target.name}"\` and one SQL statement in \`query\`.`,
        `- Allowed statements: ${describeAllow(target.allow)}`,
        ...blockedLine(target),
        spec.textLine(target),
        '- In a rule, `*` is one value: a number such as `42`, `-1` or `1.5`, or one string in single quotes; never a name, a keyword such as `null`, or anything in brackets. `\\*` is the SQL star and `...` is the rest. Keywords and names are compared in lower case; a quoted string or name must match as written.',
        target.readOnly === false
          ? '- The user allowed changes on this target.'
          : `- Read-only: ${spec.readOnlySetting ? 'the statement runs in a read-only transaction, and ' : ''}a statement that changes data or the schema is refused.`,
        ...spec.notes,
        '- The output stops at the output limit. The rights of the database user are the real limit of what a statement can do.',
      ];
      if (target.review === true) lines.push(REVIEWED);
      return lines.join('\n');
    },
    tool: {
      name: spec.tool.name,
      nameKey: 'target',
      detailKey: 'query',
      detailIsArray: false,
      definition: {
        name: spec.tool.name,
        description: `Run one SQL statement on a ${spec.title} target the user opened. The statement is checked against the target's allowlist and logged; one statement only, without comments.`,
        inputSchema: {
          type: 'object',
          required: ['target', 'query'],
          additionalProperties: false,
          properties: {
            target: { type: 'string', description: 'Target name from list_targets' },
            query: { type: 'string', description: 'One SQL statement' },
            timeout_seconds: { type: 'integer', minimum: 1, maximum: 600, default: 60 },
          },
        },
      },
    },
  }, spec);
}
