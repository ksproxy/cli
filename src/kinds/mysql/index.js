import { InventoryError } from '../../inventory/checks.js';
import { mysqlBin } from '../../inventory/paths.js';
import { jsonForms } from '../shared.js';
import { runClient } from '../engines/command.js';
import { sqlServiceKind } from '../engines/sql-service.js';
import {
  MYSQL_CLIENT_WORDS, calledFunctions, headWords, heldStart, pairsAt, plainName, withFirst,
} from '../engines/sql.js';
import { ICONS } from '../icons.js';

const TUNNEL_VERIFY = '"tls": "verify" cannot be used through a tunnel, because the MySQL and MariaDB clients check the certificate\'s name against the address they connect to, which is 127.0.0.1 there; write "tls": "prefer" instead and leave out "caFile", which only "verify" uses';
const MARIADB_WAY = 'set "tls" to "verify" (with "caFile" when this system does not trust the CA), or to "prefer"';
const MARIADB_TUNNEL_WAY = 'set "tls" to "prefer": through a tunnel "verify" cannot be used, and the MariaDB client cannot require TLS without a check';
const CLIENTS = ['mysql', 'mariadb'];
const ROW_LIMIT = 1000;
const VERSION_MS = 5000;
const VERSION_MAX_BYTES = 4096;
const OBJECT_VERBS = ['create', 'alter', 'drop', 'rename'];
// Objects that run code, hold rights or change the server.
const SERVER_OBJECTS = [
  'user', 'role', 'function', 'procedure', 'event', 'trigger', 'server', 'tablespace', 'logfile', 'instance', 'resource',
];
// TiDB has its own: BACKUP and RESTORE with external storage, FLASHBACK, ADMIN, CANCEL of a job, TRAFFIC, PLAN REPLAYER,
// QUERY WATCH and RECOMMEND INDEX.
const SERVER_COMMANDS = [
  'handler', 'install', 'uninstall', 'shutdown', 'restart', 'reset', 'purge', 'change', 'start', 'stop', 'kill', 'flush',
  'grant', 'revoke', 'clone', 'binlog', 'import', 'backup', 'restore', 'flashback', 'admin', 'cancel', 'traffic', 'plan',
  'query', 'recommend',
];
const TRANSACTION_WORDS = [
  'begin', 'commit', 'rollback', 'savepoint', 'release', 'lock', 'unlock', 'prepare', 'execute', 'deallocate', 'xa',
];
// CONFIG and BINDING of TiDB change the cluster; ROLE changes the roles of the account (SET DEFAULT ROLE too).
// The time limit of the server too, so that the agent cannot lift it for its statement (SET STATEMENT ... FOR).
const SETTING_WORDS = [
  'global', 'persist', 'persist_only', 'password', 'transaction', 'transaction_read_only', 'tx_read_only', 'config', 'binding', 'role',
  'max_execution_time', 'max_statement_time',
];
const SERVER_FUNCTIONS = ['load_file', 'sys_exec', 'sys_eval', 'sys_get', 'sys_set'];
// Functions that wait, repeat work or take a lock; the server may go on with them after the client is stopped.
const WAIT_FUNCTIONS = [
  'sleep', 'benchmark', 'get_lock', 'release_lock', 'release_all_locks', 'is_free_lock', 'is_used_lock', 'master_pos_wait',
  'source_pos_wait', 'wait_for_executed_gtid_set', 'wait_until_sql_thread_after_gtids',
];

// LOAD DATA or LOAD XML: LOAD, DATA or XML, and the word LOCAL when it comes before INFILE, where the grammar puts it
// (LOAD DATA [LOW_PRIORITY | CONCURRENT] LOCAL INFILE); localFile says that the client reads a file of this machine.
function loadFinding(words) {
  const [first, second] = words;
  if (first !== 'load' || (second !== 'data' && second !== 'xml')) return [];
  const local = [2, 3].find((i) => words[i] === 'local');
  return [{
    at: local === undefined ? [0, 1] : [0, 1, local],
    reason: 'LOAD DATA and LOAD XML read a file on the database server or on this machine',
    short: 'load data',
    ...(local === undefined ? {} : { localFile: true }),
  }];
}

const SETTING = 'changing a global setting, a password, the transaction or the read-only setting is not allowed: no rule of this target names it';
const UNSURE_HELD = 'SET STATEMENT runs the statement after FOR, and its FOR cannot be found for certain here: no rule of this target writes out every word';

// SET of a global setting, a password, the transaction, read-only or the time limit: SET and each such word. A word
// right after one @ names a user variable (@role, @config), which is no setting of the server; after @@ it is one.
const settingFindings = (words) => words
  .flatMap((word, i) => (SETTING_WORDS.includes(plainName(word)) && !(words[i - 1] === '@' && words[i - 2] !== '@') ? [[0, i]] : []))
  .map((at) => ({ at, reason: SETTING, short: 'server setting' }));

// What the fixed lists find in the words, in their order (judgeFindings). SET STATEMENT ... FOR (heldStart): the
// settings before FOR as those of SET, then the findings of the statement after FOR, as a statement of its own, at
// its indexes in the words; one whose FOR cannot be found for certain is one finding that tests every word. Any other
// statement: statementFindings.
export function mysqlFindings(words) {
  const held = heldStart(words);
  if (held === null) return [{ at: words.map((_word, i) => i), reason: UNSURE_HELD, short: 'set statement' }];
  if (held === -1) return statementFindings(words);
  return [
    ...settingFindings(words.slice(0, held)),
    ...mysqlFindings(words.slice(held)).map((finding) => ({ ...finding, at: finding.at.map((i) => i + held) })),
  ];
}

// The findings of one statement: a first word of the mysql client (the reader lets a statement that starts with one
// through only when it is one line), LOAD DATA,
// INTO OUTFILE or DUMPFILE and DATA or INDEX DIRECTORY (both words), a first word that acts on the server or controls
// the transaction, SET of a global setting, a password, the transaction or read-only (SET and the word), CREATE, ALTER,
// DROP or RENAME of a server object (the verb and the object word), and each call of a function that reads files or
// runs a program, then each that waits, repeats work or locks.
function statementFindings(words) {
  const [first] = words;
  const serverFile = 'INTO OUTFILE, INTO DUMPFILE and DATA or INDEX DIRECTORY write files on the database server';
  return [
    ...(MYSQL_CLIENT_WORDS.includes(first) ? [{ at: [0], reason: `"${first}" is a command of the mysql client, not SQL`, short: 'client command' }] : []),
    ...loadFinding(words),
    ...[...pairsAt(words, ['into'], ['outfile', 'dumpfile']), ...pairsAt(words, ['data', 'index'], ['directory'])]
      .map((at) => ({ at, reason: serverFile, short: 'server file' })),
    ...(SERVER_COMMANDS.includes(first) ? [{ at: [0], reason: `"${first}" acts on the server, its rights or its replication`, short: 'server command' }] : []),
    ...(TRANSACTION_WORDS.includes(first)
      ? [{ at: [0], reason: `"${first}" controls the transaction or runs a prepared statement; each statement runs on its own`, short: 'transaction control' }] : []),
    ...(first === 'set' ? settingFindings(words) : []),
    ...(OBJECT_VERBS.includes(first) ? withFirst(headWords(words), (word) => SERVER_OBJECTS.includes(word)) : [])
      .map((at) => ({ at, reason: `"${first}" of this object can run code, change rights or change the server`, short: 'server object' })),
    ...calledFunctions(words, SERVER_FUNCTIONS, []).map(({ name, at }) => ({
      at, reason: `the function ${name} reads server files or runs a program`, short: 'server function',
    })),
    ...calledFunctions(words, WAIT_FUNCTIONS, []).map(({ name, at }) => ({
      at, reason: `the function ${name} waits, repeats work or takes a lock on the server, and the time limit may not stop it there`, short: 'waiting function',
    })),
  ];
}


// What a call needs at its run: the client may read a file of this machine only when the rule that allowed the call
// passed LOAD DATA with the word LOCAL.
export function mysqlRunOf(passed) {
  return passed.some((finding) => finding.localFile === true) ? { localInfile: true } : {};
}

// Both clients check the certificate's name against --host, which is the loopback address through a tunnel, so verify
// could never pass; the text names the way out.
export function mysqlTunnelProblem(target) {
  return target.tls === 'verify' ? TUNNEL_VERIFY : null;
}

function checkClient(entry, where) {
  if (entry.client === undefined) return { client: 'mysql' };
  if (!CLIENTS.includes(entry.client)) throw new InventoryError(`${where}: client: must be "mysql" or "mariadb"`);
  return { client: entry.client };
}

// Which client the program is, for its TLS options: the MariaDB client says MariaDB in its version, whatever its name
// (the mysql of Debian is the MariaDB client), and any other is the MySQL client. Gives { family }, or { error, wayOut }.
// The MariaDB client has no option that requires TLS without checking the certificate, so require is refused there;
// through a tunnel (ctx.tunnel is given) verify cannot be used either, so that way out names only prefer. A prefer
// target needs the family too, so its way out when the version cannot be read does not name prefer.
export async function clientFamily(target, program, { env, signal, tunnel }) {
  const result = await runClient({
    program, words: ['--version'], env, timeoutMs: VERSION_MS, maxBytes: VERSION_MAX_BYTES, signal,
  });
  if (result.exitCode !== 0) {
    const runs = `ksproxy reads the version of the client to choose its TLS options; check that ${program} runs`;
    return {
      error: `could not run ${program} --version`,
      wayOut: target.tls === 'prefer' ? runs : `${runs}, or set "tls" to "prefer"`,
    };
  }
  const family = result.stdout.includes('MariaDB') ? 'mariadb' : 'mysql';
  if (family === 'mariadb' && target.tls === 'require') {
    return {
      error: 'the MariaDB client cannot require TLS without a check',
      wayOut: tunnel === undefined ? MARIADB_WAY : MARIADB_TUNNEL_WAY,
    };
  }
  return { family };
}

// The TLS options of a call. For prefer the MySQL client gets none: it then uses TLS when the server offers it. The
// MariaDB client gets TLS without a check, which goes on in plain text when the server offers no TLS: from 11.4 that
// client requires TLS and checks the certificate when it gets no TLS option. The MariaDB client checks the
// certificate and the host name with --ssl-verify-server-cert, the MySQL client with --ssl-mode=VERIFY_IDENTITY;
// both read the CA file from --ssl-ca: the caFile of the target, else the bundle of the extra CAs (caBundle), which
// holds the default CAs of the process, the system's CAs and the extra ones, else none and the client takes the CAs
// of this system. open never lets require reach the MariaDB client.
function tlsArgs(target, caBundle) {
  if (target.tls === 'prefer') return target.family === 'mariadb' ? ['--ssl', '--skip-ssl-verify-server-cert'] : [];
  const file = target.caFile ?? caBundle ?? null;
  const ca = file === null ? [] : [`--ssl-ca=${file}`];
  if (target.family === 'mariadb') return ['--ssl', '--ssl-verify-server-cert', ...ca];
  return [`--ssl-mode=${target.tls === 'verify' ? 'VERIFY_IDENTITY' : 'REQUIRED'}`, ...ca];
}

// The server that the answer to select version() names, which starts with a version number: MariaDB, TiDB and Vitess
// write their name after it (11.4.2-MariaDB, 8.0.11-TiDB-v8.5.0, 8.4.6-Vitess), MySQL and Percona Server none, or only
// a build mark (8.4.6-log, 8.0.36-28, 8.0.39-0ubuntu0.22.04.1). Any other answer names none, and so do MySQL before
// 5.7.8 and MariaDB before 10.1, which do not know the time limit of serverLimit.
export function mysqlServer(value) {
  if (/-MariaDB/i.test(value)) return atLeast(value.match(/(\d+)\.(\d+)\.\d+-MariaDB/i), [10, 1, 0]) ? 'mariadb' : undefined;
  if (/^\d+\.\d+\.\d+-TiDB-/i.test(value)) return 'tidb';
  if (/^\d+\.\d+\.\d+-Vitess/i.test(value)) return 'vitess';
  const mysql = value.match(/^(\d+)\.(\d+)\.(\d+)((-(\d[\w.~+]*|log|debug|valgrind|commercial|enterprise))*)$/i);
  return atLeast(mysql, [5, 7, 8]) ? 'mysql' : undefined;
}

// Whether the version in the groups 1 to 3 of a match, the third 0 when not matched, is the least one or later.
function atLeast(match, least) {
  if (match === null) return false;
  const version = [1, 2, 3].map((i) => Number(match[i] ?? 0));
  const at = version.findIndex((part, i) => part !== least[i]);
  return at === -1 || version[at] > least[at];
}

const NOOP = 'TiDB takes SET SESSION TRANSACTION READ ONLY only with tidb_enable_noop_functions on, and then writes all the same: use an account that may only read';

// The advice of the doctor check when TiDB refused SET SESSION TRANSACTION READ ONLY: its answer says "noop implementation".
const noopAdvice = (target, program, result) => (target.readOnly !== false && result.exitCode !== 0 && /noop implementation/i.test(result.stderr) ? NOOP : null);

// The time limit of the server, a session setting, by the server that the question at open named: MariaDB knows
// max_statement_time, in seconds, for every statement; MySQL, Percona Server and TiDB know max_execution_time, in
// milliseconds, which stops only a SELECT on MySQL and Percona Server, only a statement that reads on TiDB 6.4.0 and
// later, and every statement on an older TiDB. Each refuses the other's name, and a refused setting would stop every call,
// so a server that is not known gets none, as before; so does Vitess, which takes the name and does not pass it on.
// The setting keeps a smaller limit that the owner set on the server or the account; 0 there means none. On MySQL the
// LEAST (and so the IF) of an unsigned variable and a number is a DECIMAL, which max_execution_time refuses (ERROR 1232), so it is cast to
// an integer; max_statement_time is a double and takes the number as it is.
function serverLimit(server, timeoutMs) {
  const least = (name, value) => `IF(@@${name}=0,${value},LEAST(@@${name},${value}))`;
  if (timeoutMs === undefined) return [];
  if (server === 'mariadb') return [`SET SESSION max_statement_time=${least('max_statement_time', timeoutMs / 1000)}`];
  return server === 'mysql' || server === 'tidb' ? [`SET SESSION max_execution_time=CAST(${least('max_execution_time', timeoutMs)} AS UNSIGNED)`] : [];
}

// The client with fixed options, the statement glued to --execute= as one argument, the password in the environment.
// utf8mb4 keeps the client from reading a backtick as part of a multi-byte character of the machine's locale; the
// login file named inside the empty working folder does not exist, so no stored login replaces the password.
// Through a tunnel the client connects to the tunnel's loopback address and port over TCP, never a socket. caBundle is
// the bundle of the extra CAs, or null, for tlsArgs. The client reads no file of this machine for LOAD DATA LOCAL
// (--local-infile=0), but in the run of a call whose decision said localInfile (mysqlRunOf). The server gets the time
// limit of the call too (serverLimit); the statement is never changed or wrapped.
export function mysqlInvocation(target, statement, {
  password, timeoutMs, tunnel, caBundle, run = {},
}) {
  const init = [
    `SET SESSION sql_select_limit=${ROW_LIMIT}`, ...serverLimit(target.server, timeoutMs),
    ...(target.readOnly === false ? [] : ['SET SESSION TRANSACTION READ ONLY']),
  ];
  return {
    fixedArgs: [
      '--no-defaults', '--batch', '--quick', '--default-character-set=utf8mb4', `--local-infile=${run.localInfile === true ? 1 : 0}`, '--connect-timeout=10',
      ...(tunnel === undefined
        ? [`--host=${target.host}`, `--port=${target.port}`]
        : [`--host=${tunnel.host}`, `--port=${tunnel.port}`, '--protocol=TCP']),
      `--database=${target.database}`, `--user=${target.user}`,
      ...tlsArgs(target, caBundle), `--init-command=${init.join('; ')}`,
    ],
    words: [`--execute=${statement}`],
    childEnv: { MYSQL_PWD: password },
    folderPaths: { MYSQL_TEST_LOGIN_FILE: 'no-login-file.cnf' },
  };
}

// A value as the client prints it in batch mode, where that is not the value itself: a backslash, a tab, a newline and
// a NUL are written as a backslash and a letter. The value is taken as it is, and as JSON writes it (jsonForms), for a
// row that holds it inside a JSON text: the server writes the JSON, then the client doubles its backslashes. A
// password in a row that a call reads is shown in one of these forms, which the core hides with the password.
const BATCH_ESCAPES = {
  '\\': '\\\\', '\t': '\\t', '\n': '\\n', '\0': '\\0',
};
export function batchForms(value) {
  const printed = [value, ...jsonForms([value])].map((text) => text.replace(/[\\\t\n\0]/g, (char) => BATCH_ESCAPES[char]));
  return [...new Set(printed)].filter((form) => form !== value);
}

export default sqlServiceKind({
  key: 'mysql',
  flag: 'mysql',
  label: 'my',
  glyph: ICONS.my,
  word: 'mysql',
  noun: 'mysql target',
  countNoun: 'mysql target(s)',
  title: 'MySQL',
  dialect: 'mysql',
  defaultPort: 3306,
  sample: [{
    name: 'crm-db',
    host: 'crm-db.internal',
    port: 3306,
    database: 'crm',
    user: 'agent_ro',
    passwordEnv: 'CRM_DB_PASSWORD',
    client: 'mysql',
    description: 'crm database, read-only',
    allow: ['show tables', 'describe customers', 'select \\* from customers where id = *'],
  }],
  extraKeys: ['client'],
  extra: checkClient,
  findings: mysqlFindings,
  runOf: mysqlRunOf,
  program: (target, env) => mysqlBin(env, target.client),
  invocation: mysqlInvocation,
  serverOf: mysqlServer,
  notHolding: ['tidb', 'vitess'],
  doctorAdvice: noopAdvice,
  printedForms: batchForms,
  clientFamily,
  tunnelProblem: mysqlTunnelProblem,
  notes: [
    '- Double quotes make a string here; quote a name with backticks. A backslash is refused inside a string too, and `#` starts a comment.',
    `- At most ${ROW_LIMIT} rows per result. LOAD DATA, INTO OUTFILE and INTO DUMPFILE, commands of the mysql client, server commands, global settings, users and other server objects, transaction control, LOAD_FILE, and SLEEP, BENCHMARK and the lock and wait functions: refused unless a rule of this target writes out the word that does it; a word that \`*\` or \`...\` matched, or a part of a regex that is not written out, does not count. The time limit stops the client, and on most servers it also stops a SELECT at the server (on MariaDB every statement); another statement may go on at the server until it ends.`,
  ],
  tool: { name: 'mysql_query' },
});
