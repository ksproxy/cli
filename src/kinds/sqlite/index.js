import path from 'node:path';
import { describeAllow, markedWith, readerTrace } from '../../rules/allowlist.js';
import { statementPlaces } from '../../rules/spans.js';
import { InventoryError, checkKeys, checkReview } from '../../inventory/checks.js';
import { sqlite3Bin } from '../../inventory/paths.js';
import { REVIEWED } from '../shared.js';
import { resolveProgram } from '../command/index.js';
import {
  isInside, protectedPaths, realish, sessionProtected,
} from '../local/folder.js';
import { runClient } from '../engines/command.js';
import { DOCTOR_MAX_BYTES, shown, stopped } from '../engines/doctor.js';
import {
  blockRuleWarnings, blockedLine, blockedStatement, checkReadOnly, checkSqlAllow, checkSqlBlock, decideStatement,
  statementFieldWarnings, writesData,
} from '../engines/sql-service.js';
import {
  LINE_ENDS, calledFunction, calledFunctions, plainName, readStatement, sqlRuleWarnings, wordStarts,
} from '../engines/sql.js';
import { ICONS } from '../icons.js';

// The sqlite kind: a SQLite database file, on this machine or on the last server of a route (tunnelRuns), read by the
// sqlite3 client with fixed arguments. The agent's statement goes to sqlite3 on standard input only, exactly as
// written; no command line ever holds a word of it. There is no credential.

const KEY = 'sqlite';
const DIALECT = 'sqlite';
const NOUN = 'sqlite target';
const TOOL = 'sqlite_query';
const KEYS = ['name', 'file', 'readOnly', 'description', 'allow', 'block', 'review'];
// An absolute path of plain characters: each shell on the way to a server reads it as it is written.
const FILE = /^\/[A-Za-z0-9_./-]*$/;
export const FIXED_ARGS = ['-init', '/dev/null', '-safe', '-bail', '-batch'];
// -init /dev/null comes first here too: sqlite3 reads ~/.sqliterc before it prints its version.
const VERSION_ARGS = ['-init', '/dev/null', '--version'];
// The name of the client on a server, the first word of every run there.
const REMOTE_PROGRAM = 'sqlite3';
const VERSION_MS = 5000;
const VERSION_MAX_BYTES = 4096;
const PROBE_MS = 10000;
const CHECK = 'select 1';
// The first word of what sqlite3 --version prints: 3.45.1 2024-01-30 ...
const VERSION = /^(\d+)\.(\d+)(?:\.\d+)*(?=\s|$)/;
// The exit code of a shell that did not find the program.
const NOT_FOUND = 127;
// The "." that starts a line, after blanks: the dot of a command of the sqlite3 client.
const DOT_AT = /(?:^|[\r\n])[ \t]*\./g;
const DOT_LINE = /(?:^|[\r\n])[ \t]*\./;
// A command of the sqlite3 client is one line; a statement with one and a second line is refused for every rule.
export const DOT_COMMAND_LINE = 'a line that starts with "." is a command of the sqlite3 client, which is one line: a statement that holds one may hold no other line';
// Functions of sqlite3 without a table form that read or write files, run a program or load code, refused when
// called. -safe blocks them too.
export const FILE_FUNCTIONS = ['load_extension', 'readfile', 'writefile', 'edit', 'fts3_tokenizer', 'zipfile_cds', 'realpath'];
// Names refused wherever they stand, in any quotes and any letter case, each with its short text. A table function
// takes its arguments through hidden columns as well (from fsdir where path = 'FILE'), so it needs no brackets: fsdir
// lists folders and reads files and zipfile reads and writes zip files, both past -safe; sqlite_dbpage, sqlite_dbdata
// and sqlite_dbptr read, or write, the raw pages of the database file. bytecode and tables_used prepare a statement
// given as text, which takes effect for some pragmas, and sha3_query and sha1_query run one: the reader never sees it.
// pragma_optimize is the table form of PRAGMA optimize, which can run ANALYZE and write the statistics tables.
export const ANYWHERE = new Map([
  ['fsdir', 'file function'], ['zipfile', 'file function'], ['sqlite_dbpage', 'file function'],
  ['sqlite_dbdata', 'file function'], ['sqlite_dbptr', 'file function'], ['bytecode', 'query function'],
  ['tables_used', 'query function'], ['sha3_query', 'query function'], ['sha1_query', 'query function'],
  ['pragma_optimize', 'pragma'],
]);
const ANYWHERE_WHY = {
  'file function': (name) => `${name} reads or writes files, or the raw pages of the database file`,
  'query function': (name) => `${name} runs or prepares SQL given as text, which these checks and the rules never see`,
  pragma: (name) => `${name} runs a PRAGMA that can write to the database`,
};
// Functions that write inside the database from a select: optimize merges a full-text index. On a read-only target a
// call of one counts as a write.
const WRITE_FUNCTIONS = ['optimize'];
export const OWN_FILES = "ksproxy's own files are off limits";
export const NOT_ON_SERVER = 'sqlite3 was not found on the server';
export const READ_WRITE_TUNNEL = '"readOnly": false cannot be used through a tunnel: a statement cut short on its way to the server would still run, so a file on a server is read-only';

// The file of an entry: an absolute path of letters, digits and _ . / -, without a ".." part.
export function checkFile(value, where) {
  if (typeof value !== 'string' || !FILE.test(value)) {
    throw new InventoryError(`${where}: file: must be an absolute path of letters, digits, "_", ".", "/" and "-"`);
  }
  if (value.split('/').includes('..')) throw new InventoryError(`${where}: file: must not have a ".." part`);
  return value;
}

// The arguments of sqlite3 after its name: the fixed words, -readonly unless the target says "readOnly": false, then
// the file. Nothing else: the statement is the input. run is what the decision of the call said its run needs: with
// withoutSafe the fixed words leave out -safe.
export function sqliteArgs(target, run = {}) {
  const fixed = run.withoutSafe === true ? FIXED_ARGS.filter((arg) => arg !== '-safe') : FIXED_ARGS;
  return [...fixed, ...(target.readOnly === false ? [] : ['-readonly']), target.file];
}

// The words of a run on a server: sqlite3, then its arguments. Each comes from the kind or the inventory.
export function remoteWords(target, run = {}) {
  return [REMOTE_PROGRAM, ...sqliteArgs(target, run)];
}

// The name a word gives, in lower case, without its quotes of any kind: also single quotes, since sqlite takes a string
// where only a name can stand (from 'sqlite_master' reads the table).
function nameIn(word) {
  return word.startsWith("'") ? word.slice(1, -1).replaceAll("''", "'").toLowerCase() : plainName(word);
}

// The indexes [the word pragma, "=" or "("] of each "=" or "(" after the first word pragma: a PRAGMA with a value.
function pragmaValues(words) {
  const at = words.indexOf('pragma');
  if (at === -1) return [];
  return words.flatMap((word, i) => (i > at && (word === '=' || word === '(') ? [[at, i]] : []));
}

// The indexes of each line that starts with ".": the "." and the word after it, the name of the command. A "." that is
// no word of its own, inside a quoted text, gets [-1], which no rule names.
function dotLines(text, words) {
  const starts = wordStarts(text, DIALECT);
  return [...text.matchAll(DOT_AT)].map((found) => {
    const at = starts.indexOf(found.index + found[0].length - 1);
    return at === -1 || at >= words.length ? [-1] : [at, at + 1];
  });
}

// What the fixed lists find, in their order (judgeFindings). text is the statement as written, words what the reader
// made of it. A line that starts with "." is a command of the client, which -safe alone does not stop: on sqlite3
// 3.50.4 .trace FILE passes -safe and creates the file. Then each unquoted word attach or detach and vacuum ("attach" is
// a name), a PRAGMA with a value (the word pragma and its "=" or "("), each call of a file function, and each word that
// is a name of ANYWHERE, in any quotes, a string value too.
export function sqliteFindings(text, words) {
  const pragma = 'a PRAGMA with a value, after "=" or in brackets, can change the database or how sqlite3 reads it; PRAGMA NAME alone is left to the rules';
  return [
    ...dotLines(text, words).map((at) => ({ at, reason: 'a line that starts with "." is a command of the sqlite3 client, not SQL', short: 'dot command' })),
    ...words.flatMap((word, i) => (word === 'attach' || word === 'detach'
      ? [{ at: [i], reason: `"${word}" opens or closes another database file`, short: 'attach' }] : [])),
    ...words.flatMap((word, i) => (word === 'vacuum'
      ? [{ at: [i], reason: '"vacuum" rewrites the database file, and VACUUM INTO writes a new file', short: 'vacuum' }] : [])),
    ...pragmaValues(words).map((at) => ({ at, reason: pragma, short: 'pragma' })),
    ...calledFunctions(words, FILE_FUNCTIONS, []).map(({ name, at }) => ({
      at, reason: `the function ${name} reads or writes files, or loads code, on the machine where sqlite3 runs`, short: 'file function',
    })),
    ...words.flatMap((word, i) => {
      const name = nameIn(word);
      return ANYWHERE.has(name) ? [{ at: [i], reason: ANYWHERE_WHY[ANYWHERE.get(name)](name), short: ANYWHERE.get(name) }] : [];
    }),
  ];
}

// The form rule of a dot command, which no rule opens: a text with a line that starts with "." holds no line break, so
// that a rule for the command (". tables ...") covers the arguments of that one command and no SQL on another line,
// which the read-only check and -safe would not see. null, or the refusal.
export function dotCommandLine(text) {
  return DOT_LINE.test(text) && LINE_ENDS.test(text) ? { reason: DOT_COMMAND_LINE, short: 'dot command' } : null;
}

// The paths that a file on this machine may not reach: ksproxy's own folders, and the list protected, which
// sessionProtected gives (every kubeconfig and secret file of any inventory, with those folders), as written and by
// real path.
export function guardOf(protectedList, env) {
  return protectedPaths({ protected: protectedList }, env);
}

// Why a file on this machine may not be read, as { reason, short }, or null: a link that cannot be resolved, or a file
// that is, lies inside or holds one of the guarded paths, as written or by its real path. The text is the local
// guard's. open checks it, and decide, perform and probe again, so a file swapped for a link after open is refused.
export function fileProblem(file, guarded) {
  const real = realish(file);
  if (real === null) return { reason: `file cannot be resolved: ${file}`, short: 'unresolvable file' };
  const resolved = path.resolve(file);
  const touches = (p) => isInside(resolved, p) || isInside(real, p) || isInside(p, real);
  return guarded.some(touches) ? { reason: OWN_FILES, short: 'ksproxy files' } : null;
}

// The guard of a target whose file is on this machine, after open: the protected list of its record, or an empty list
// for a target without one (the inventory target of ksproxy check), as the local kind does; ksproxy's own folders are
// always in it.
function localProblem(target, env) {
  return fileProblem(target.file, guardOf(Array.isArray(target.protected) ? target.protected : [], env));
}

// The version that sqlite3 --version printed first, as text and numbers, or null.
function versionOf(stdout) {
  const match = VERSION.exec(stdout.trim());
  return match === null ? null : { text: match[0], major: Number(match[1]), minor: Number(match[2]) };
}

// -safe came with sqlite3 3.37.
const newEnough = (version) => version.major > 3 || (version.major === 3 && version.minor >= 37);

// The first line that a failed run wrote to stderr, cleaned and short, or its exit code when it wrote nothing.
function failureText(result, what) {
  const line = shown(result.stderr.trim().split('\n')[0], []);
  return line === '' ? `${what} exited with code ${result.exitCode}` : line;
}

// Whether the first line of a run's stderr says that the shell did not find sqlite3: it names sqlite3 and says "not
// found", as bash, dash and zsh do. A sqlite3 that cannot load its libraries also ends with 127, but says neither.
const sqliteNotFound = (stderr) => {
  const line = stderr.split('\n')[0];
  return line.includes(REMOTE_PROGRAM) && line.includes('not found');
};

// Why the version check fails, or null when sqlite3 is 3.37 or later. remote: the run was on a server, where a shell
// that ends with code 127 and says on its first line that sqlite3 was not found did not find it. Any other code 127
// there is another program's, such as ssh missing on a jump server, or sqlite3's own: its first line is shown.
export function versionProblem(result, { remote, signal }) {
  if (result.timedOut) return `the version check of sqlite3 ${stopped(signal)}`;
  if (remote && result.exitCode === NOT_FOUND && sqliteNotFound(result.stderr)) return NOT_ON_SERVER;
  if (result.exitCode !== 0) return failureText(result, 'sqlite3 --version');
  const found = versionOf(result.stdout);
  if (found !== null && newEnough(found)) return null;
  return `sqlite3 3.37 or later is needed for -safe (found ${found === null ? 'no version' : found.text})`;
}

// One run of sqlite3 with input on its standard input: on the server through tunnel.run when the entry has a tunnel,
// else here through runClient, with the program that open found, in an empty private folder with HOME in it. A run on
// a server that the time limit or the signal stopped gets an empty stderr: its stderr is then the fixed text of a
// failed route, and the first line of the answer already says that the time limit stopped it.
async function runSqlite(target, opened, input, {
  env, timeoutMs, maxBytes, signal, run = {},
}) {
  if (opened.tunnel !== undefined) {
    const result = await opened.tunnel.run(remoteWords(target, run), {
      input, timeoutMs, maxBytes, signal,
    });
    return result.timedOut ? { ...result, stderr: '' } : result;
  }
  return runClient({
    program: opened.program, fixedArgs: sqliteArgs(target, run), input, env, homeInWorkFolder: true, timeoutMs, maxBytes, signal,
  });
}

// The verdict of select 1: it must print 1.
function checkVerdict(result, signal) {
  if (result.timedOut) return { ok: false, detail: stopped(signal) };
  if (result.exitCode !== 0) return { ok: false, detail: failureText(result, 'sqlite3') };
  return result.stdout.trim() === '1'
    ? { ok: true, detail: 'select 1 answered' }
    : { ok: false, detail: 'sqlite3 gave an answer that was not as expected' };
}

// The word that makes a statement write, or undefined: its first word when writesData says it writes, else a call of
// one of WRITE_FUNCTIONS, with its schema when it has one.
function writeWord(words) {
  if (writesData(words)) return words[0];
  return calledFunction(words, WRITE_FUNCTIONS, []);
}

export default {
  key: KEY,
  label: 'sqlt',
  glyph: ICONS.sqlt,
  word: 'sqlite',
  noun: NOUN,
  countNoun: 'sqlite target(s)',
  brokered: true,
  // The client runs on the last server of the route; the route only carries the run.
  tunnelRuns: true,
  tunnelProblem(target) {
    return target.readOnly === false ? READ_WRITE_TUNNEL : null;
  },
  // ksproxy init writes no sqlite target.
  sample: [],
  validate(entry, where, { reviewers }) {
    checkKeys(entry, KEYS, where);
    const file = checkFile(entry.file, where);
    const readOnly = checkReadOnly(entry.readOnly, where);
    const allow = checkSqlAllow(entry, where, NOUN, DIALECT);
    const block = checkSqlBlock(entry, where, DIALECT);
    return {
      kind: KEY,
      name: entry.name,
      file,
      readOnly,
      description: entry.description ?? '',
      allow,
      block,
      ...checkReview(entry, where, reviewers, allow, { programs: false }),
    };
  },
  ruleWarnings(target) {
    return [
      ...sqlRuleWarnings(target.allow, DIALECT),
      ...statementFieldWarnings(target, { findings: (words, text) => sqliteFindings(text, words), writing: writeWord, dialect: DIALECT }),
      ...blockRuleWarnings(target, DIALECT),
    ];
  },
  openingMessage(target) {
    return `${target.file}, ${target.readOnly === false ? 'read-write' : 'read-only'}`;
  },
  // On a server the trial has run the doctor check (the version, then select 1) before open, and nothing of this
  // machine is reached. Here: the guard of the file, the program, and its version.
  async open(target, ctx) {
    if (ctx.tunnel !== undefined) return { ok: true, extras: {} };
    if (ctx.secretFilesProblem) return { ok: false, error: ctx.secretFilesProblem };
    const guarded = fileProblem(target.file, guardOf(sessionProtected(ctx.secretFiles, ctx.env), ctx.env));
    if (guarded !== null) return { ok: false, error: guarded.reason };
    const resolved = resolveProgram(sqlite3Bin(ctx.env), ctx.env);
    if (resolved.error !== undefined) return { ok: false, error: resolved.error };
    const version = await runClient({
      program: resolved.program, words: VERSION_ARGS, env: ctx.env, homeInWorkFolder: true, timeoutMs: VERSION_MS, maxBytes: VERSION_MAX_BYTES, signal: ctx.signal,
    });
    const problem = versionProblem(version, { remote: false, signal: ctx.signal });
    return problem === null ? { ok: true, extras: { program: resolved.program } } : { ok: false, error: problem };
  },
  // A file on this machine keeps the protected list, as a local target does, so that each call checks the file again;
  // a file on a server has neither a program nor the list, and says onServer, the one target that decide does not guard.
  // The target as start recorded it; an empty block list is left out, as on the other kinds.
  record(opened, { env, secretFiles, reviewed }) {
    const { review, block, ...target } = opened.target;
    const here = opened.tunnel === undefined ? { program: opened.program, protected: sessionProtected(secretFiles, env) } : { onServer: true };
    return {
      ...target, ...(block?.length > 0 ? { block } : {}), ...here, state: 'up', ...(reviewed ? { review: true } : {}),
    };
  },
  // ksproxy check has no session: it decides as start would. A file on a server is marked onServer, as record marks
  // it, and a file here gets the protected list that record gives it.
  forCheck(target, {
    env, secretFiles, secretFilesProblem, route,
  }) {
    if (route !== null) return { target: { ...target, onServer: true } };
    if (secretFilesProblem) return { refusal: secretFilesProblem };
    return { target: { ...target, protected: sessionProtected(secretFiles, env) } };
  },
  // The state of probe: 'down' when select 1 failed, else the guard's reason for a file here.
  downMessage(target, state) {
    return state === 'down' ? 'select 1 did not answer' : state;
  },
  backMessage: 'select 1 answers again',
  // The guard of the file first, as open ran it, for every target but one recorded onServer: the file may have become
  // a link since. Then the reader and the one line of a dot command, then the block list (blockedStatement), and for
  // each rule that matches the fixed lists that it does not pass and read-only; none of their refusals is reviewed. A
  // call whose rule passed one of the fixed lists runs without -safe: its decision says so in run; a blocked one never.
  decide(target, input, env) {
    if (target.onServer !== true) {
      const guarded = localProblem(target, env);
      if (guarded !== null) return { allowed: false, ...guarded };
    }
    let words;
    try {
      words = readStatement(input, DIALECT);
    } catch (err) {
      return markedWith({ allowed: false, reason: err.message, short: err.short }, () => readerTrace(err));
    }
    const form = dotCommandLine(input);
    if (form !== null) return { allowed: false, ...form };
    const blocked = blockedStatement(words, target, DIALECT);
    if (blocked !== null) return blocked;
    const { decision, passed } = decideStatement(words, target, { found: sqliteFindings(input, words), writing: writeWord, dialect: DIALECT });
    return { ...decision, ...(passed.length > 0 ? { run: { withoutSafe: true } } : {}), argv: words };
  },
  // The places of the words of a statement in the statement as the log keeps it, whole.
  wordPlaces: (text) => statementPlaces(text, DIALECT),
  // The statement the agent sent, as its input; after a review it is the same text that the reader read. A file of this
  // machine is guarded once more right before the run, since a review can wait between decide and here: a problem
  // gives exit code 1 and its text, and sqlite3 does not run. -safe is left out only when the decision says so; a call
  // that a reviewer allowed never does.
  async perform(target, decision, {
    env, timeoutMs, maxBytes, signal, input, opened,
  }) {
    if (opened.tunnel === undefined) {
      const guarded = localProblem(target, env);
      if (guarded !== null) return { exitCode: 1, stdout: '', stderr: `${guarded.reason}; sqlite3 did not run` };
    }
    return runSqlite(target, opened, input, {
      env, timeoutMs, maxBytes, signal, run: decision.run,
    });
  },
  // select 1; a file of this machine that the guard refuses is down with the guard's reason as its state, which the
  // DOWN line gives, and sqlite3 does not run on it.
  async probe(target, { env, opened }) {
    if (opened.tunnel === undefined) {
      const guarded = localProblem(target, env);
      if (guarded !== null) return guarded.reason;
    }
    const result = await runSqlite(target, opened, CHECK, { env, timeoutMs: PROBE_MS, maxBytes: DOCTOR_MAX_BYTES });
    return result.exitCode === 0 ? 'up' : 'down';
  },
  // The doctor check, also the trial of a target on a server, which runs before open: there sqlite3 -init /dev/null
  // --version first, then select 1; here select 1 through the program that open found and checked.
  async doctor(opened, { env, timeoutMs, signal }) {
    if (opened.tunnel !== undefined) {
      const version = await opened.tunnel.run([REMOTE_PROGRAM, ...VERSION_ARGS], { timeoutMs, maxBytes: DOCTOR_MAX_BYTES, signal });
      const problem = versionProblem(version, { remote: true, signal });
      if (problem !== null) return { ok: false, detail: problem };
    }
    const result = await runSqlite(opened.target, opened, CHECK, {
      env, timeoutMs, maxBytes: DOCTOR_MAX_BYTES, signal,
    });
    return checkVerdict(result, signal);
  },
  toolBullet: `- \`${TOOL} { target, query, timeout_seconds? }\` - run one allowlisted SQL statement on a SQLite target.`,
  cutHint: 'fewer columns, a WHERE and a LIMIT, or count(*) first',
  agentSection(target) {
    const lines = [
      `### SQLite target \`${target.name}\`${target.description ? ` - ${target.description}` : ''}`,
      '',
      `- Tool: \`${TOOL}\` with \`target: "${target.name}"\` and one SQL statement in \`query\`.`,
      `- Allowed statements: ${describeAllow(target.allow)}`,
      ...blockedLine(target),
      '- One statement of plain SQL: a `;` only at the very end, no comments, no backslash, no `$`, no parameter such as `@x`, `:x` or `#x`, and no line that starts with `.`. Quote a string with single quotes and double a quote inside it; quote a name with double quotes, backticks or square brackets. A single-quoted text is a value only: where sqlite would read it as a name (`from \'users\'`, `insert into t(\'a\')`, an alias such as `select 1 \'n\'`) it is refused.',
      '- In a rule, `*` is one value: a number such as `42`, `-1` or `1.5`, or one string in single quotes; never a name, a keyword such as `null`, or anything in brackets. `\\*` is the SQL star and `...` is the rest. Keywords and names are compared in lower case; a quoted string or name must match as written.',
      target.readOnly === false
        ? '- The user allowed changes on this target.'
        : '- Read-only: sqlite3 opens the file read-only, and a statement that changes data or the schema is refused.',
      `- A line that starts with \`.\` (a command of the sqlite3 client), ATTACH and DETACH, VACUUM, a PRAGMA with a value (after \`=\` or in brackets; \`PRAGMA name\` alone is left to the rules: most such pragmas read a setting, but \`optimize\`, \`wal_checkpoint\` and \`incremental_vacuum\` act), the functions ${FILE_FUNCTIONS.join(', ')}, and the names ${[...ANYWHERE.keys()].join(', ')} wherever they stand: refused unless a rule of this target writes out the word that does it; a word that \`*\` or \`...\` matched, or a part of a regex that is not written out, does not count.`,
      '- The output stops at the output limit. The rights of the user that runs sqlite3 on the file are the real limit of what a statement can do.',
    ];
    if (target.review === true) lines.push(REVIEWED);
    return lines.join('\n');
  },
  tool: {
    name: TOOL,
    nameKey: 'target',
    detailKey: 'query',
    detailIsArray: false,
    definition: {
      name: TOOL,
      description: 'Run one SQL statement on a SQLite database file the user opened. The statement is checked against the target\'s allowlist and logged; one statement only, without comments.',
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
};
