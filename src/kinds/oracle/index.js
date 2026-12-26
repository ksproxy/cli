import { randomBytes } from 'node:crypto';
import { AllowError, markedWith, readerTrace } from '../../rules/allowlist.js';
import { InventoryError } from '../../inventory/checks.js';
import { sqlplusBin } from '../../inventory/paths.js';
import { jsonForms } from '../shared.js';
import {
  sqlServiceKind, writesData,
} from '../engines/sql-service.js';
import {
  ORACLE_LINE_BYTES, ORACLE_SERVER_STARTS, forUpdateAt, inlineRoutineAt, sequenceNextAt,
} from '../engines/sql.js';
import { ICONS } from '../icons.js';

// Oracle through sqlplus of the Instant Client. sqlplus reads everything on its standard input, so neither the password
// nor the statement is on a command line. sqlplus takes no CA file, only an Oracle wallet, so with tls ksproxy makes the
// TLS connection itself and sqlplus speaks plain TCP to the relay of the run.

const DIALECT = 'oracle';
const SERVICE = /^[A-Za-z0-9][A-Za-z0-9_.-]{0,127}$/;
// A user name goes unquoted into the CONNECT line, or as it is written when it is in double quotes. Oracle takes an
// unquoted name in upper case, so a name that was quoted at CREATE USER, such as "app_ro", needs the quotes here too.
// "$" and "#" stand in names of Oracle (C##NAME is a common user); no other sign has a meaning on that line kept out.
const USER = /^(?:[A-Za-z0-9_.][A-Za-z0-9_.$#-]{0,127}|"[A-Za-z0-9_.$#-]{1,128}")$/;
const MAX_PASSWORD_BYTES = 1024;
const BAD_PASSWORD = /["\r\n\0]/;
// The settings of a call, sent before CONNECT and again after it: glogin.sql of the program's folder runs after each
// CONNECT and can change any of them.
const SETTINGS = [
  'SET DEFINE OFF', 'SET CMDSEP OFF', 'SET SQLTERMINATOR ";"', 'SET MARKUP CSV ON QUOTE ON', 'SET NUMWIDTH 50', 'SET NUMFORMAT TM9', 'SET LONG 32000',
  'SET LONGCHUNKSIZE 32000', 'SET TAB OFF', 'SET PAGESIZE 0', 'SET TRIMOUT ON', 'SET FEEDBACK 6',
];
// Without the feedback, so that no "Transaction set." stands before the rows.
const READ_ONLY = ['SET FEEDBACK OFF', 'SET TRANSACTION READ ONLY;', 'SET FEEDBACK 6'];
// Read in place of the sqlnet.ora of any installation: names as host:port/service only, and no trace files.
const SQLNET = 'NAMES.DIRECTORY_PATH=(EZCONNECT)\nDIAG_ADR_ENABLED=OFF\n';
const MARK = 'ksproxy-done-';
const MARK_LINE = /^ksproxy-done-[0-9a-f]{32}$/;
const MARK_AT_END = /(^|\n)ksproxy-done-[0-9a-f]{32}\r?\n?\s*$/;
const SERVER_CODE = /ORA-\d{5}/;

// A database whose character set is not Unicode turns some characters into a quote when it reads a statement, so that a
// quoted text can end in another place than ksproxy sees. The server is asked at open which they are: its character set
// (a row CS...) and each code point from 128 on that it turns into ' or " (a row Q...), a character above U+FFFF as
// its two halves. A database with AL32UTF8 or UTF8 is asked for none. unistr takes the code point whatever the national
// character set is.
const ASCII_END = 128;
const CODE_POINTS = 0x110000 - ASCII_END;
const UNICODE_SETS = "('AL32UTF8', 'UTF8')";
const CHARACTER_SET = "from nls_database_parameters where parameter = 'NLS_CHARACTERSET'";
const HIGH = "to_char(case when n < 65536 then n else 55296 + trunc((n - 65536) / 1024) end, 'FM0XXX')";
const LOW = "case when n >= 65536 then '\\' || to_char(56320 + mod(n - 65536, 1024), 'FM0XXX') end";
const QUOTE_QUESTION = `select 'CS' || value ${CHARACTER_SET} union all select 'Q' || n from `
  + `(select level + ${ASCII_END - 1} n from dual connect by level <= case when (select value ${CHARACTER_SET}) in ${UNICODE_SETS} then 1 else ${CODE_POINTS} end) `
  + `where n not between 55296 and 57343 and (select value ${CHARACTER_SET}) not in ${UNICODE_SETS} `
  + `and instr(translate(to_char(unistr('\\' || ${HIGH} || ${LOW})), '"', ''''), '''') > 0`;
const QUESTION_MS = 15000;
const NOT_ASCII = /[^\0-\x7f]/u;
const CHECK_NOTE = 'note: ksproxy check does not connect, so it cannot tell whether the database reads a character outside ASCII as a quote; a running ksproxy refuses one that it does';

// The answer of the database to QUOTE_QUESTION: { characterSet, quotes } or { unknown: true }.
async function quoteCharacters(ask) {
  const { exitCode, stdout, truncated } = await ask(QUOTE_QUESTION, QUESTION_MS);
  const characterSet = /^"CS([A-Za-z0-9]+)"$/m.exec(stdout)?.[1];
  if (exitCode !== 0 || truncated || characterSet === undefined) return { unknown: true };
  return { characterSet, quotes: [...stdout.matchAll(/^"Q(\d+)"$/gm)].map((match) => Number(match[1])) };
}

// The refusal of a character that the database reads as a quote, wherever it stands in the statement; when the database
// could not say which those are, of every character outside ASCII. A target that was never opened (ksproxy check) has no
// answer and no state, and is not judged here. Gives an AllowError, or null.
function characterRefusal(target, statement) {
  if (target.kept === undefined && target.state === undefined) return null;
  const { quotes, characterSet } = target.kept ?? {};
  let at = 0;
  for (const character of statement) {
    const code = character.codePointAt(0);
    if (code >= ASCII_END && quotes === undefined) {
      return new AllowError('a character outside ASCII is not allowed: ksproxy could not ask the database which characters it reads as a quote', 'character not allowed', at);
    }
    if (quotes?.includes(code)) {
      const name = `U+${code.toString(16).toUpperCase().padStart(4, '0')}`;
      return new AllowError(`the character ${name} is not allowed: the database has the character set ${characterSet} and reads it as a quote`, 'character not allowed', at);
    }
    at += character.length;
  }
  return null;
}

// The statement as sqlplus gets it: one line that ends with one ";".
const statementLine = (statement) => `${statement.trim().replace(/;$/, '').trimEnd()};`;

const startsOnServer = (words) => ORACLE_SERVER_STARTS.some((start) => start.every((word, i) => words[i] === word));

// The word by which a statement writes or locks, for a read-only target, or undefined: any first word but SELECT and
// WITH, then FOR UPDATE, a function or procedure written after WITH, NEXTVAL of a sequence, which moves it in a
// read-only transaction too, and what writesData finds. A statement that
// sqlplus keeps for itself is refused before, on every target.
function oracleWriting(words) {
  if (!startsOnServer(words)) return undefined;
  if (words[0] !== 'select' && words[0] !== 'with') return words[0];
  if (forUpdateAt(words).length > 0) return 'for update';
  const [routine] = inlineRoutineAt(words);
  if (routine !== undefined) return `with ${words[routine[1]]}`;
  if (sequenceNextAt(words).length > 0) return 'nextval';
  return writesData(words) ? words[0] : undefined;
}

// What sqlplus would not run as it is read, on every target and whatever the rules say: a first word of its own, and a
// line that is too long for it, which it drops or cuts. Gives an AllowError, or null.
function sqlplusRefusal(words, statement) {
  if (!startsOnServer(words)) {
    return new AllowError(`"${words[0]}" does not start a statement that sqlplus sends to the database`, 'client command');
  }
  const bytes = Buffer.byteLength(statementLine(statement));
  if (bytes <= ORACLE_LINE_BYTES) return null;
  return new AllowError(`an oracle statement is at most ${ORACLE_LINE_BYTES} bytes with its ";", and this one is ${bytes}: sqlplus cannot read a longer line`, 'statement too long');
}

// The variable that lets sqlplus of the Instant Client find its libraries, which stand in the folder of the program.
export function oracleProgramEnv(folder, platform = process.platform) {
  return { [platform === 'darwin' ? 'DYLD_LIBRARY_PATH' : 'LD_LIBRARY_PATH']: folder };
}

// The RESEND packet by which the server process of a TCPS listener asks for a second TLS handshake on the same
// connection: 8 bytes, type 11, with the flag 8 and everything else 0.
const RESEND_TLS = Buffer.from('000800000b080000', 'hex');
const TYPE_REDIRECT = 5;
const TYPE_RESEND = 11;
const TLS_AGAIN_FLAG = 8;

// What the relay does with the first bytes of a TLS session of the server (openRelay): a second handshake only for that
// exact packet. A RESEND with the flag in any other form ends the connection, and so does a REDIRECT, which would send
// sqlplus to another address, around the relay and without TLS. Anything else is passed on.
export function oracleSecondHandshake(bytes) {
  if (bytes.length < RESEND_TLS.length) return 'wait';
  const type = bytes[4];
  if (type === TYPE_REDIRECT) return 'refuse';
  if (type !== TYPE_RESEND || (bytes[5] & TLS_AGAIN_FLAG) === 0) return 'pass';
  return bytes.equals(RESEND_TLS) ? 'again' : 'refuse';
}

// The whole run on the standard input. A failed statement or a failed CONNECT ends sqlplus at once, so that no later
// line is read as something else (after an expired password it would read them as a new one). The mark, new for each
// run, is printed only when sqlplus got as far as the statement (oraclePassed). HOME, TMPDIR and TNS_ADMIN are the
// private folder of the call, which holds only sqlnet.ora. With tls sqlplus connects to the relay of the run, else
// through a tunnel to its loopback address;
// ":dedicated" keeps the server from sending the client to another address.
export function oracleInvocation(target, statement, { password, tunnel, relay }) {
  const { host, port } = relay ?? tunnel ?? target;
  const readOnly = target.readOnly !== false;
  const input = [
    'WHENEVER SQLERROR EXIT FAILURE ROLLBACK',
    'WHENEVER OSERROR EXIT FAILURE ROLLBACK',
    ...SETTINGS,
    `CONNECT ${target.user}/"${password}"@//${host}:${port}/${target.service}:dedicated`,
    ...SETTINGS,
    ...(readOnly ? READ_ONLY : []),
    statementLine(statement),
    `PROMPT ${MARK}${randomBytes(16).toString('hex')}`,
    readOnly ? 'EXIT ROLLBACK' : 'EXIT COMMIT',
    '',
  ].join('\n');
  return {
    fixedArgs: ['-S', '-L', '-R', '3', '/nolog'],
    words: [],
    childEnv: { NLS_LANG: 'AMERICAN_AMERICA.AL32UTF8' },
    folderPaths: { HOME: '.', TMPDIR: '.', TNS_ADMIN: '.' },
    input,
    files: { 'sqlnet.ora': SQLNET },
  };
}

// A run passed when sqlplus ended with 0, the mark is the last line and no line outside a quoted value starts with
// SP2-: an error of sqlplus itself ends with exit code 0. The output is CSV, where every value is in double quotes, a
// quote in one is doubled, and a value may run over several lines.
export function oraclePassed({ exitCode, stdout }) {
  if (exitCode !== 0) return false;
  let quoted = false;
  let last = '';
  for (const line of stdout.split(/\r?\n/)) {
    if (!quoted && line.startsWith('SP2-')) return false;
    if (!quoted && line !== '') last = line;
    else if (quoted) last = '';
    if (line.split('"').length % 2 === 0) quoted = !quoted;
  }
  return !quoted && MARK_LINE.test(last);
}

// The output without the mark at its end and without the empty lines at its start.
export function oracleCleanStdout(stdout) {
  return stdout.replace(MARK_AT_END, '$1').replace(/^\n+/, '');
}

// Refuses, when the target opens, a password that the CONNECT line cannot hold.
function passwordProblem(target, program, { secrets }) {
  const password = secrets[target.passwordEnv];
  if (!BAD_PASSWORD.test(password) && Buffer.byteLength(password) <= MAX_PASSWORD_BYTES) return {};
  return {
    error: 'sqlplus cannot take this password',
    wayOut: `change the password of the user: sqlplus takes none with a double quote, a line end or a NUL, or over ${MAX_PASSWORD_BYTES} bytes`,
  };
}

// The text of a failed run that says why: sqlplus prints its errors on standard output, ksproxy's relay on standard error.
const errorText = ({ stdout, stderr }) => stderr || stdout;

// The ORA- code of a failed check, added to the detail of the doctor check.
const serverCode = (target, program, result) => (result.exitCode === 0 ? null : SERVER_CODE.exec(result.stdout)?.[0] ?? null);

function checkUser(value, at) {
  if (typeof value !== 'string' || !USER.test(value)) {
    throw new InventoryError(`${at}: must be 1 to 128 letters, digits, "_", "-", ".", "$" and "#", not starting with "-", "$" or "#", or such characters in double quotes`);
  }
  return value;
}

function checkService(value, at) {
  if (typeof value !== 'string' || !SERVICE.test(value)) {
    throw new InventoryError(`${at}: must be 1 to 128 letters, digits, "_", "-" and ".", starting with a letter or a digit`);
  }
  return value;
}

const base = sqlServiceKind({
  key: 'oracle',
  label: 'ora',
  glyph: ICONS.ora,
  word: 'oracle',
  noun: 'oracle target',
  countNoun: 'oracle target(s)',
  title: 'Oracle',
  dialect: DIALECT,
  defaultPort: 1521,
  sample: [{
    name: 'erp-db',
    host: 'erp-db.internal',
    port: 1521,
    service: 'ERPPDB1',
    user: 'agent_ro',
    passwordEnv: 'ERP_DB_PASSWORD',
    description: 'erp database, read-only',
    allow: ['select \\* from orders where order_id = *', 'select status from orders where order_id = *'],
  }],
  extraKeys: [],
  extra: () => ({}),
  databaseKey: 'service',
  checkDatabase: checkService,
  checkUser,
  // Left out is a plain connection, "off", which an entry cannot write.
  tls: { modes: ['verify', 'require'], byDefault: 'off', withCaFile: 'verify' },
  relay: (target) => target.tls !== 'off',
  secondHandshake: oracleSecondHandshake,
  findings: () => [],
  writing: oracleWriting,
  errorText,
  program: (target, env) => sqlplusBin(env),
  programEnv: oracleProgramEnv,
  invocation: oracleInvocation,
  versionQuery: 'select banner from v$version',
  serverIn: (stdout) => (/^"Oracle /m.test(stdout) ? 'oracle' : undefined),
  doctorQuery: 'select 1 from dual',
  doctorAdvice: serverCode,
  clientFamily: passwordProblem,
  atOpen: quoteCharacters,
  passed: oraclePassed,
  cleanStdout: oracleCleanStdout,
  notHolding: [],
  printedForms: (password) => jsonForms([password]),
  textLine: () => '- One statement of plain SQL on one line: a `;` only at the very end, no comments, no backslash outside a quoted text, no prefixed strings such as `q\'[...]\'`. Quote a string with single quotes and double a quote inside it. `$` and `#` may stand inside a name (`v$session`).',
  notes: [
    `- Oracle: the line is at most ${ORACLE_LINE_BYTES} bytes with its \`;\`. Only a statement that sqlplus sends to the database runs: no PL/SQL block and no command of sqlplus such as DESCRIBE. A read-only target takes SELECT and WITH only, without FOR UPDATE and without NEXTVAL.`,
    '- The result is CSV with a line of column names; a value may run over several lines.',
  ],
  tool: { name: 'oracle_query' },
});

export default {
  ...base,
  // As the shared kind decides, then the refusals of a character and of sqlplus, for a statement that the reader and the
  // block list passed.
  decide(target, input) {
    const decision = base.decide(target, input);
    if (decision.argv === undefined) return decision;
    const refusal = characterRefusal(target, input) ?? sqlplusRefusal(decision.argv, input);
    return refusal === null ? decision : markedWith({ allowed: false, reason: refusal.message, short: refusal.short }, () => readerTrace(refusal));
  },
  // ksproxy check decides without the database, and says so for a statement where that matters.
  checkExtra(target, decision) {
    return decision.argv.some((word) => NOT_ASCII.test(word)) ? [CHECK_NOTE] : [];
  },
};
