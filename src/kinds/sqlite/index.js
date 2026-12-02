import path from 'node:path';
import { decide, describeAllow } from '../../allowlist.js';
import { InventoryError, checkKeys, checkReview } from '../../checks.js';
import { sqlite3Bin } from '../../paths.js';
import { REVIEWED } from '../shared.js';
import { resolveProgram } from '../command/index.js';
import {
  isInside, protectedPaths, realish, sessionProtected,
} from '../local/folder.js';
import { runClient } from '../engines/command.js';
import { DOCTOR_MAX_BYTES, shown, stopped } from '../engines/doctor.js';
import { checkReadOnly, checkSqlAllow, writesData } from '../engines/sql-service.js';
import {
  calledFunction, matchStatementRule, plainName, readStatement, sqlRuleWarnings,
} from '../engines/sql.js';

// The sqlite kind: a SQLite database file, on this machine or on the last server of a route (tunnelRuns), read by the
// sqlite3 client with fixed arguments. The agent's statement goes to sqlite3 on standard input only, exactly as
// written; no command line ever holds a word of it. There is no credential.

const KEY = 'sqlite';
const DIALECT = 'sqlite';
const NOUN = 'sqlite target';
const TOOL = 'sqlite_query';
const KEYS = ['name', 'file', 'readOnly', 'description', 'allow', 'review'];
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
const LINES = /[\r\n]/;
const DOT_LINE = /^[ \t]*\./;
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
// the file. Nothing else: the statement is the input.
export function sqliteArgs(target) {
  return [...FIXED_ARGS, ...(target.readOnly === false ? [] : ['-readonly']), target.file];
}

// The words of a run on a server: sqlite3, then its arguments. Each comes from the kind or the inventory.
export function remoteWords(target) {
  return [REMOTE_PROGRAM, ...sqliteArgs(target)];
}

// The name a word gives, in lower case, without its quotes of any kind: also single quotes, since sqlite takes a string
// where only a name can stand (from 'sqlite_master' reads the table).
function nameIn(word) {
  return word.startsWith("'") ? word.slice(1, -1).replaceAll("''", "'").toLowerCase() : plainName(word);
}

// Whether a PRAGMA in the words has a value: "=" or "(" after the word pragma.
function setsPragma(words) {
  const at = words.indexOf('pragma');
  return at !== -1 && words.slice(at + 1).some((word) => word === '=' || word === '(');
}

// The refusal no rule, regex rule, reviewer or check can override, or null. text is the statement as written, words
// what the reader made of it. A line that starts with "." is a command of the client, which -safe alone does not
// stop: on sqlite3 3.50.4 .trace FILE passes -safe and creates the file. A word counts only unquoted: "attach" is a name.
export function sqliteRefusal(text, words) {
  if (text.split(LINES).some((line) => DOT_LINE.test(line))) {
    return { reason: 'a line that starts with "." is a command of the sqlite3 client, not SQL', short: 'dot command' };
  }
  const other = words.find((word) => word === 'attach' || word === 'detach');
  if (other !== undefined) return { reason: `"${other}" opens or closes another database file`, short: 'attach' };
  if (words.includes('vacuum')) {
    return { reason: '"vacuum" rewrites the database file, and VACUUM INTO writes a new file', short: 'vacuum' };
  }
  if (setsPragma(words)) {
    return {
      reason: 'a PRAGMA with a value, after "=" or in brackets, can change the database or how sqlite3 reads it; PRAGMA NAME alone is left to the rules',
      short: 'pragma',
    };
  }
  const called = calledFunction(words, FILE_FUNCTIONS, []);
  if (called !== undefined) {
    return { reason: `the function ${called} reads or writes files, or loads code, on the machine where sqlite3 runs`, short: 'file function' };
  }
  const named = words.map(nameIn).find((name) => ANYWHERE.has(name));
  if (named === undefined) return null;
  const short = ANYWHERE.get(named);
  return { reason: ANYWHERE_WHY[short](named), short };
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
  env, timeoutMs, maxBytes, signal,
}) {
  if (opened.tunnel !== undefined) {
    const result = await opened.tunnel.run(remoteWords(target), {
      input, timeoutMs, maxBytes, signal,
    });
    return result.timedOut ? { ...result, stderr: '' } : result;
  }
  return runClient({
    program: opened.program, fixedArgs: sqliteArgs(target), input, env, homeInWorkFolder: true, timeoutMs, maxBytes, signal,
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

const match = (words, rule) => matchStatementRule(words, rule, DIALECT);

// The word that makes a statement write, or undefined: its first word when writesData says it writes, else a call of
// one of WRITE_FUNCTIONS, with its schema when it has one.
function writeWord(words) {
  if (writesData(words)) return words[0];
  return calledFunction(words, WRITE_FUNCTIONS, []);
}

export default {
  key: KEY,
  label: 'sqlt',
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
  hint(target) {
    return target.description ? `${target.file} - ${target.description}` : target.file;
  },
  validate(entry, where, { reviewers }) {
    checkKeys(entry, KEYS, where);
    const file = checkFile(entry.file, where);
    const readOnly = checkReadOnly(entry.readOnly, where);
    const allow = checkSqlAllow(entry, where, NOUN, DIALECT);
    return {
      kind: KEY,
      name: entry.name,
      file,
      readOnly,
      description: entry.description ?? '',
      allow,
      ...checkReview(entry, where, reviewers, allow, { programs: false }),
    };
  },
  ruleWarnings(target) {
    return sqlRuleWarnings(target.allow, DIALECT);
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
  record(opened, { env, secretFiles, reviewed }) {
    const { review, ...target } = opened.target;
    const here = opened.tunnel === undefined ? { program: opened.program, protected: sessionProtected(secretFiles, env) } : { onServer: true };
    return {
      ...target, ...here, state: 'up', ...(reviewed ? { review: true } : {}),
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
  // a link since. Then the reader, the fixed refusals and read-only before the rules; none of their refusals is reviewed.
  decide(target, input, env) {
    if (target.onServer !== true) {
      const guarded = localProblem(target, env);
      if (guarded !== null) return { allowed: false, ...guarded };
    }
    let words;
    try {
      words = readStatement(input, DIALECT);
    } catch (err) {
      return { allowed: false, reason: err.message, short: err.short };
    }
    const fixed = sqliteRefusal(input, words);
    if (fixed !== null) return { allowed: false, ...fixed };
    const writing = target.readOnly === false ? undefined : writeWord(words);
    if (writing !== undefined) {
      return { allowed: false, reason: `"${writing}" can change data or the schema, and this target is read-only`, short: 'read-only target' };
    }
    return { ...decide(words, target.allow, match), argv: words };
  },
  // The statement the agent sent, as its input; after a review it is the same text that the reader read. A file of this
  // machine is guarded once more right before the run, since a review can wait between decide and here: a problem
  // gives exit code 1 and its text, and sqlite3 does not run.
  async perform(target, decision, {
    env, timeoutMs, maxBytes, signal, input, opened,
  }) {
    if (opened.tunnel === undefined) {
      const guarded = localProblem(target, env);
      if (guarded !== null) return { exitCode: 1, stdout: '', stderr: `${guarded.reason}; sqlite3 did not run` };
    }
    return runSqlite(target, opened, input, {
      env, timeoutMs, maxBytes, signal,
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
      '- One statement of plain SQL: a `;` only at the very end, no comments, no backslash, no `$`, no parameter such as `@x`, `:x` or `#x`, and no line that starts with `.`. Quote a string with single quotes and double a quote inside it; quote a name with double quotes, backticks or square brackets. A single-quoted text is a value only: where sqlite would read it as a name (`from \'users\'`, `insert into t(\'a\')`, an alias such as `select 1 \'n\'`) it is refused.',
      '- In a rule, `*` is one value: a number such as `42`, `-1` or `1.5`, or one string in single quotes; never a name, a keyword such as `null`, or anything in brackets. `\\*` is the SQL star and `...` is the rest. Keywords and names are compared in lower case; a quoted string or name must match as written.',
      target.readOnly === false
        ? '- The user allowed changes on this target.'
        : '- Read-only: sqlite3 opens the file read-only, and a statement that changes data or the schema is refused.',
      `- Never allowed, whatever the rules: a line that starts with \`.\` (a command of the sqlite3 client), ATTACH and DETACH, VACUUM, a PRAGMA with a value (after \`=\` or in brackets; \`PRAGMA name\` alone is left to the rules: most such pragmas read a setting, but \`optimize\`, \`wal_checkpoint\` and \`incremental_vacuum\` act), the functions ${FILE_FUNCTIONS.join(', ')}, and the names ${[...ANYWHERE.keys()].join(', ')} as a table or a function, wherever they stand.`,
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
