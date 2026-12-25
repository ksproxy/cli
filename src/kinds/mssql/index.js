import { sqlcmdBin } from '../../inventory/paths.js';
import { jsonForms } from '../shared.js';
import { runClient } from '../engines/command.js';
import { sqlServiceKind } from '../engines/sql-service.js';
import {
  SQLCMD_COMMANDS, firstInBrackets, readStatement,
} from '../engines/sql.js';
import { cleanStdout, newMarker, passed } from './marker.js';
import { secondStatements, statementsAt } from './statements.js';
import { ICONS } from '../icons.js';

const DIALECT = 'tsql';
// The first version of Microsoft's Go sqlcmd with --server-name, which a connection through a tunnel needs.
const LEAST_VERSION = [1, 10, 0];
const VERSION_MS = 5000;
const VERSION_MAX_BYTES = 4096;
const WRONG_PROGRAM = 'this sqlcmd is not Microsoft\'s Go sqlcmd 1.10.0 or newer';
const WRONG_PROGRAM_WAY = 'install Microsoft\'s sqlcmd (the Go version) 1.10.0 or newer, or name it in KSPROXY_SQLCMD';
const FILE = 'query.sql';
// A name in the working folder of the call that holds nothing.
const NO_CERTS = 'no-certs';
// The column separator, the character itself: sqlcmd takes the first character of what -s gets, so "0x1F" would be "0".
const SEPARATOR = '\u001f';
const READ_STARTS = ['select', 'with'];
// The options of sqlcmd for each tls: -N true encrypts and checks the certificate unless -C is there.
const TLS_ARGS = { off: ['-N', 'disable'], require: ['-N', 'true', '-C'], verify: ['-N', 'true'] };

// Whether the answer to --version is that of a Go sqlcmd of LEAST_VERSION or newer. The ODBC sqlcmd has no --version.
export function sqlcmdVersion(text) {
  const found = /^Version: v(\d+)\.(\d+)\.(\d+)/m.exec(text);
  if (found === null) return false;
  const version = found.slice(1).map(Number);
  const at = version.findIndex((part, i) => part !== LEAST_VERSION[i]);
  return at === -1 || version[at] > LEAST_VERSION[at];
}

// Any other sqlcmd is refused when the target opens. It runs, as every run of sqlcmd, with the working folder as HOME.
async function checkProgram(target, program, { env, signal }) {
  const result = await runClient({
    program, words: ['--version'], env, folderPaths: { HOME: '.' }, timeoutMs: VERSION_MS, maxBytes: VERSION_MAX_BYTES, signal,
  });
  return result.exitCode === 0 && sqlcmdVersion(result.stdout) ? {} : { error: WRONG_PROGRAM, wayOut: WRONG_PROGRAM_WAY };
}

// The server that the answer to select @@version names.
export function mssqlServer(value) {
  if (value.startsWith('Microsoft SQL Azure')) return 'azure';
  return value.startsWith('Microsoft SQL Server') ? 'sqlserver' : undefined;
}

// sqlcmd with fixed options. The statement stands alone on the first line of a private file, so that nothing of it is on
// a command line; the file then ends the batch and prints a marker (marker.js). -x turns the variables of sqlcmd off.
// TLS_ARGS gives the encryption of the tls of the target. HOME is the working folder, so that no saved
// settings of sqlcmd are read, which would replace the password. Through a tunnel sqlcmd dials the tunnel and logs in
// and checks the certificate under the real name (--server-name). SSL_CERT_FILE names the CA file of the target, else
// the bundle of the extra CAs.
export function sqlcmdInvocation(target, statement, { password, tunnel, caBundle }) {
  const { host, port } = tunnel ?? target;
  const ca = target.tls === 'verify' ? target.caFile ?? caBundle ?? null : null;
  return {
    fixedArgs: [
      '-S', `tcp:${host},${port}`, '-U', target.user, '-d', target.database, '-x', '-b', '-l', '5',
      ...TLS_ARGS[target.tls], ...(tunnel === undefined ? [] : ['--server-name', target.host]),
      '-k', '1', '-s', SEPARATOR, '-y', '0', '-i', FILE,
    ],
    words: [],
    childEnv: { SQLCMDUSER: target.user, SQLCMDPASSWORD: password, ...(ca === null ? {} : { SSL_CERT_FILE: ca }) },
    // Go reads the folders of the system beside SSL_CERT_FILE; with a caFile they are one that holds nothing.
    folderPaths: { HOME: '.', ...(target.caFile === null ? {} : { SSL_CERT_DIR: NO_CERTS }) },
    files: { [FILE]: `${statement}\nGO\nprint N'${newMarker()}'\nGO\n` },
  };
}

const XML_ENTITIES = {
  '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;',
};

// A password in a row, where that is not the password as it is: -k 1 prints a space for a control character, FOR JSON
// writes it as JSON with a "/" as "\/", and FOR XML writes its own entities.
export function mssqlPrintedForms(password) {
  const spaced = password.replace(/[\u0000-\u001f\u007f]/g, ' ');
  const json = jsonForms([password]);
  const forms = [spaced, ...json, ...json.map((form) => form.replaceAll('/', '\\/')), password.replace(/[&<>"]/g, (sign) => XML_ENTITIES[sign])];
  return [...new Set(forms)].filter((form) => form !== password);
}

// The commands of sqlcmd that the words start with, as the text names them, or undefined. sqlcmd runs them on this
// machine, so no rule opens them.
function clientCommand(words) {
  const command = SQLCMD_COMMANDS.find((starts) => starts.every((word, i) => words[i] === word));
  return command === undefined ? undefined : command.join(command[0] === '!' ? '' : ' ');
}

// SQL Server has no read-only setting, and T-SQL needs no ";" between two statements. So on a read-only target a text
// starts with SELECT or WITH, also in brackets, and holds, outside quotes, no word that can begin another statement.
// The word that the refusal names, or undefined.
export function mssqlWriting(words) {
  const first = firstInBrackets(words) ?? words[0];
  if (!READ_STARTS.includes(first)) return first;
  const [at] = statementsAt(words);
  return at === undefined ? undefined : words[at[0]];
}

const TEXT_LINE = '- One line of T-SQL: no comments, a `;` only at the very end. Quote a string with `\'...\'` or `N\'...\'` and double a quote inside it; quote a name with `[...]` or `"..."`.';
const READ_ONLY_LINE = '- On this target a statement starts with SELECT or WITH and holds, outside quotes, no word that can begin a T-SQL statement, such as INSERT, EXEC, SET or FETCH; write a column of such a name as `[name]`.';
const NOTES = [
  '- A command of sqlcmd at the start of a statement (`:`, `!!`, GO, EXIT, QUIT, RESET, ED, ON ERROR) is refused.',
  '- A result has no column names, and its columns are separated by the character U+001F.',
];

// The line of the agent notes about the text of a statement, and for a read-only target what it refuses.
const textLine = (target) => (target.readOnly === false ? TEXT_LINE : `${TEXT_LINE}\n${READ_ONLY_LINE}`);

const DETAIL_CHARS = 200;

// What a failed doctor check says after its verdict: the first line that sqlcmd printed, which holds the reason of the
// server, without control characters, cut to DETAIL_CHARS, and with every secret hidden, a user from a variable too.
function failureLine(target, program, result, { secrets }) {
  if (result.exitCode === 0) return null;
  const hidden = Object.values(secrets).flatMap((value) => [value, ...mssqlPrintedForms(value)]).filter((value) => value !== '');
  const whole = hidden.reduce((text, value) => text.replaceAll(value, '[hidden]'), `${result.stderr}${result.stdout}`);
  const line = whole.split('\n').map((part) => part.replace(/[\u0000-\u001f\u007f-\u009f]/g, '').trim()).find((part) => part !== '');
  return line === undefined ? null : line.slice(0, DETAIL_CHARS);
}

// What sqlcmd 1.11.0 prints: a server that demands encryption and gets a login without it starts a handshake that fails,
// as "cannot read handshake packet: EOF" or with "connection reset by peer"; with -N disable sqlcmd makes no handshake
// otherwise. A server without encryption, asked for it. A server that refuses the user or the password.
const HANDSHAKE_FAILED = 'TLS Handshake failed';
const NOT_ENCRYPTING = 'server does not support encryption';
const LOGIN_FAILED = /Login failed for user .*\(18456\)/;
const ENCRYPTION_DEMANDED = { error: 'the server demands encryption', wayOut: 'set "tls" to "require", or to "verify" with "caFile"' };

// The errors of sqlcmd stand on its standard output, so the text of a failed run is both streams. A refused login is
// named in the words that the doctor check knows.
export function sqlcmdErrorText({ stdout, stderr }) {
  const text = `${stderr}${stdout}`;
  return LOGIN_FAILED.test(text) ? `authentication failed\n${text}` : text;
}

// Why a target is skipped that asks for no TLS of a server that demands it, or for TLS of a server without it; null for
// every other failure.
export function sqlcmdFailure(result, target) {
  if (target.tls === 'off') return result.stdout.includes(HANDSHAKE_FAILED) ? ENCRYPTION_DEMANDED : null;
  return result.stdout.includes(NOT_ENCRYPTING) ? { error: 'the server does not offer TLS', wayOut: `"tls" is "${target.tls}", which needs TLS` } : null;
}

// The fixed list of the kind: a statement word that can start a second statement, which a rule passes only by writing
// it out.
export function mssqlFindings(words) {
  return secondStatements(words).map((at) => ({
    at, reason: `"${at.map((i) => words[i]).join(' ')}" can start a second statement, and no rule of this target names it`, short: 'second statement',
  }));
}

const kind = sqlServiceKind({
  key: 'mssql',
  label: 'ms',
  glyph: ICONS.ms,
  word: 'mssql',
  noun: 'mssql target',
  countNoun: 'mssql target(s)',
  title: 'SQL Server',
  dialect: DIALECT,
  defaultPort: 1433,
  sample: [{
    name: 'invoices-db',
    host: 'sql.internal',
    port: 1433,
    database: 'invoices',
    user: 'agent_ro',
    passwordEnv: 'INVOICES_DB_PASSWORD',
    description: 'invoices database, read-only',
    allow: ['select \\* from dbo.invoices where id = *', 'select count(\\*) from dbo.invoices'],
  }],
  extraKeys: [],
  extra: () => ({}),
  findings: mssqlFindings,
  program: (target, env) => sqlcmdBin(env),
  clientFamily: checkProgram,
  invocation: sqlcmdInvocation,
  versionQuery: 'select @@version',
  serverIn: mssqlServer,
  // "off" is what an entry without tls and caFile gets; it is no value that an entry can write.
  tls: { modes: ['verify', 'require'], byDefault: 'off', withCaFile: 'verify' },
  readOnlySetting: false,
  passed,
  cleanStdout,
  notHolding: [],
  printedForms: mssqlPrintedForms,
  notes: NOTES,
  writing: mssqlWriting,
  errorText: sqlcmdErrorText,
  openFailure: sqlcmdFailure,
  doctorAdvice: failureLine,
  textLine,
  tool: { name: 'mssql_query' },
});

// The decision of the shared kind, after one of its own: a command of sqlcmd is refused before any rule. A statement
// that the reader refuses goes to the shared kind, which says why.
function decide(target, input) {
  let command;
  try {
    command = clientCommand(readStatement(input, DIALECT));
  } catch {
    command = undefined;
  }
  if (command !== undefined) return { allowed: false, reason: `"${command}" is a command of sqlcmd, not SQL`, short: 'client command' };
  return kind.decide(target, input);
}

// On macOS sqlcmd reads no CA file: it checks a certificate against the keychain, so a caFile would not keep it from
// trusting another CA. A target with one is refused there, at open and wherever ksproxy says what open would refuse.
const MAC_CA_FILE = '"caFile" does not work for mssql on macOS: sqlcmd trusts the CAs of the keychain there; add the CA to the keychain and leave out "caFile"';

export const macCaFileProblem = (target, platform) => (platform === 'darwin' && target.caFile !== null ? MAC_CA_FILE : null);

// Nor does sqlcmd get the bundle of the extra CAs there, so that no text of the kind names them.
const reaching = (ctx, platform) => (platform === 'darwin' ? { ...ctx, extraCaBundle: null } : ctx);

// A way out of the shared kind that names caFile, which a target on macOS cannot have, said for the keychain.
const macWayOut = (wayOut) => wayOut.replace('name the CA that signed it in "caFile"', 'add the CA that signed it to the keychain').replace(', or to "verify" with "caFile"', ', or to "verify"');

function openingMessage(target, ctx = {}, platform = process.platform) {
  return kind.openingMessage(target, reaching(ctx, platform));
}

async function open(target, ctx, platform = process.platform) {
  const problem = macCaFileProblem(target, platform);
  if (problem !== null) return { ok: false, error: problem };
  const say = platform === 'darwin' ? (line) => ctx.say(macWayOut(line)) : ctx.say;
  return kind.open(target, { ...reaching(ctx, platform), say });
}

async function doctor(opened, ctx, platform = process.platform) {
  const problem = macCaFileProblem(opened.target, platform);
  if (problem !== null) return { ok: false, detail: problem };
  const result = await kind.doctor(opened, reaching(ctx, platform));
  return platform !== 'darwin' || result.wayOut === undefined ? result : { ...result, wayOut: macWayOut(result.wayOut) };
}

// For ksproxy validate.
function valueProblem(target, secrets, options, platform = process.platform) {
  return macCaFileProblem(target, platform) ?? kind.valueProblem(target, secrets, options);
}

// For ksproxy check, which decides from the rules alone for every other target.
function forCheck(target, ctx, platform = process.platform) {
  const problem = macCaFileProblem(target, platform);
  return problem === null ? { target } : { refusal: problem };
}

export default {
  ...kind, decide, openingMessage, open, doctor, valueProblem, forCheck,
};
