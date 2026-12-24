import { sqlcmdBin } from '../../paths.js';
import { markedWith, readerTrace } from '../../allowlist.js';
import { jsonForms } from '../shared.js';
import { runClient } from '../engines/command.js';
import {
  blockRuleWarnings, blockedStatement, decideStatement, sqlServiceKind, statementFieldWarnings,
} from '../engines/sql-service.js';
import {
  SQLCMD_COMMANDS, firstInBrackets, readStatement, sqlRuleWarnings, tsqlStatementsAt,
} from '../engines/sql.js';
import { cleanStdout, newMarker, passed } from './marker.js';

const DIALECT = 'tsql';
// The first version of Microsoft's Go sqlcmd with --server-name, which a connection through a tunnel needs.
const LEAST_VERSION = [1, 10, 0];
const VERSION_MS = 5000;
const VERSION_MAX_BYTES = 4096;
const WRONG_PROGRAM = 'this sqlcmd is not Microsoft\'s Go sqlcmd 1.10.0 or newer';
const WRONG_PROGRAM_WAY = 'install Microsoft\'s sqlcmd (the Go version) 1.10.0 or newer, or name it in KSPROXY_SQLCMD';
const FILE = 'query.sql';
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
      '-k', '1', '-s', '0x1F', '-y', '0', '-i', FILE,
    ],
    words: [],
    childEnv: { SQLCMDUSER: target.user, SQLCMDPASSWORD: password, ...(ca === null ? {} : { SSL_CERT_FILE: ca }) },
    folderPaths: { HOME: '.' },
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
  const [at] = tsqlStatementsAt(words);
  return at === undefined ? undefined : words[at[0]];
}

const NO_FINDINGS = () => [];

const kind = sqlServiceKind({
  key: 'mssql',
  label: 'ms',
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
  findings: NO_FINDINGS,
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
  notes: [],
  tool: { name: 'mssql_query' },
});

// The decision of the shared kind, with two differences: a command of sqlcmd is refused before any rule, and what
// writes is mssqlWriting.
function decide(target, input) {
  let words;
  try {
    words = readStatement(input, DIALECT);
  } catch (err) {
    return markedWith({ allowed: false, reason: err.message, short: err.short }, () => readerTrace(err));
  }
  const command = clientCommand(words);
  if (command !== undefined) return { allowed: false, reason: `"${command}" is a command of sqlcmd, not SQL`, short: 'client command' };
  const blocked = blockedStatement(words, target, DIALECT);
  if (blocked !== null) return blocked;
  const { decision } = decideStatement(words, target, { found: NO_FINDINGS(), writing: mssqlWriting, dialect: DIALECT });
  return { ...decision, argv: words };
}

function ruleWarnings(target) {
  return [
    ...sqlRuleWarnings(target.allow, DIALECT),
    ...statementFieldWarnings(target, { findings: NO_FINDINGS, writing: mssqlWriting, dialect: DIALECT }),
    ...blockRuleWarnings(target, DIALECT),
  ];
}

// The line of the shared kind about the text of a statement speaks of another SQL, so T-SQL has its own.
const SHARED_TEXT_LINE = '- One statement of plain SQL:';
const TEXT_LINE = '- One line of T-SQL: no comments, a `;` only at the very end. Quote a string with `\'...\'` or `N\'...\'` and double a quote inside it; quote a name with `[...]` or `"..."`.';
const READ_ONLY_LINE = '- On this target a statement starts with SELECT or WITH and holds, outside quotes, no word that can begin a T-SQL statement, such as INSERT, EXEC, SET or FETCH; write a column of such a name as `[name]`.';
const NOTES = [
  '- A command of sqlcmd at the start of a statement (`:`, `!!`, GO, EXIT, QUIT, RESET, ED, ON ERROR) is refused.',
  '- A result has no column names, and its columns are separated by the character U+001F.',
];

function agentSection(target) {
  const own = [...(target.readOnly === false ? [] : [READ_ONLY_LINE]), ...NOTES];
  return kind.agentSection(target).split('\n').flatMap((line) => {
    if (line.startsWith(SHARED_TEXT_LINE)) return [TEXT_LINE];
    return line.startsWith('- The output stops') ? [...own, line] : [line];
  }).join('\n');
}

export default {
  ...kind, decide, ruleWarnings, agentSection,
};
