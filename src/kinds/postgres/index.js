import { psqlBin } from '../../inventory/paths.js';
import { jsonForms } from '../shared.js';
import { runClient } from '../engines/command.js';
import { sqlServiceKind } from '../engines/sql-service.js';
import {
  calledFunctions, headWords, plainName, withFirst,
} from '../engines/sql.js';
import { ICONS } from '../icons.js';

const OBJECT_VERBS = ['create', 'alter', 'drop'];
// Objects that run code, hold rights, reach outside the database or change the server.
const SERVER_OBJECTS = [
  'extension', 'language', 'function', 'procedure', 'routine', 'aggregate', 'role', 'user', 'group', 'database', 'tablespace',
  'server', 'subscription', 'publication', 'event', 'foreign', 'operator', 'cast', 'conversion', 'transform', 'access', 'system',
];
// KILL of CrateDB, CANCEL (a query), BACKUP and SNAPSHOT of QuestDB, and ADD and REMOVE (a user of a group), ASSUME and
// EXIT (a service account) of QuestDB Enterprise act on the server too.
const SERVER_COMMANDS = [
  'do', 'load', 'listen', 'notify', 'unlisten', 'checkpoint', 'import', 'kill', 'cancel', 'backup', 'snapshot', 'add', 'remove', 'assume',
  'exit',
];
// The words after COPY ... TO or FROM that are no file: the client's own streams, when the statement ends there or an
// option or "(" follows.
const COPY_STREAMS = ['stdin', 'stdout'];
const OPTION_WORD = /^[a-z_]/;
const SETTING_WORDS = [
  'role', 'authorization', 'session_authorization', 'default_transaction_read_only', 'transaction_read_only', 'characteristics',
  'transaction', 'global',
];
const TRANSACTION_WORDS = [
  'begin', 'start', 'commit', 'end', 'rollback', 'abort', 'savepoint', 'release', 'prepare', 'execute', 'deallocate', 'declare',
  'fetch', 'move', 'close', 'lock',
];
// Functions that read or write server files, run SQL given as text, reach other servers, or act on the server.
const SERVER_FUNCTIONS = [
  'pg_stat_file', 'lo_import', 'lo_export', 'lo_unlink', 'pg_terminate_backend', 'pg_cancel_backend', 'pg_reload_conf',
  'pg_rotate_logfile', 'pg_execute_server_program', 'pg_logdir_ls', 'pg_promote', 'pg_switch_wal', 'pg_create_restore_point',
  'pg_backup_start', 'pg_backup_stop', 'pg_start_backup', 'pg_stop_backup', 'pg_log_backend_memory_contexts', 'set_config',
  'query_to_xml', 'query_to_xmlschema', 'query_to_xml_and_xmlschema', 'cursor_to_xml', 'cursor_to_xmlschema', 'ts_stat',
  'ts_rewrite', 'pg_notify', 'connectby', 'xpath_table', 'schedule', 'schedule_in_database', 'unschedule', 'alter_job',
];
const FUNCTION_PREFIXES = ['pg_read_', 'pg_ls_', 'pg_file_', 'dblink', 'pg_background_', 'crosstab', 'cron.'];
// Functions that wait, or take a lock that outlives the statement.
const WAIT_FUNCTIONS = ['pg_sleep', 'pg_sleep_for', 'pg_sleep_until'];
const WAIT_PREFIXES = ['pg_advisory_', 'pg_try_advisory_'];
// Names of these lists that count as no call after a dot: schedule, a column of cron.job, and the view pg_file_settings.
const COLUMN_NAMES = ['schedule', 'pg_file_settings'];
// The sslmode of libpq for each value of tls: verify-full checks the CA and the host name.
const SSL_MODES = { verify: 'verify-full', require: 'require', prefer: 'prefer' };

// The indexes of the words inside a pair of brackets that is closed; an open bracket without its ")" holds nothing.
function bracketed(words) {
  const inside = new Set();
  const open = [];
  for (const [i, word] of words.entries()) {
    if (word === '(') open.push(i);
    if (word === ')' && open.length > 0) {
      for (let j = open.pop() + 1; j < i; j += 1) inside.add(j);
    }
  }
  return inside;
}

// Whether the word at i is stdin or stdout as a stream: the statement ends after it, or an option word or "(" follows.
function stream(words, i) {
  const after = words[i + 1];
  return COPY_STREAMS.includes(words[i]) && (after === undefined || after === '(' || OPTION_WORD.test(after));
}

// Where COPY names a program (the word program), a file, or a job: COPY, and those words. A file is a quoted name after
// from or to anywhere, and outside brackets anything after from or to but a stream, also nothing: CrateDB takes TO
// DIRECTORY, and any expression or array of them as the URI (concat(...), [...], ?). A job is the word cancel outside
// brackets, or a quoted text after COPY: QuestDB cancels an import with copy ID cancel.
function copiedFiles(words) {
  const at = words[1]?.startsWith("'") ? [[0, 1]] : [];
  const inside = bracketed(words);
  for (const [i, word] of words.entries()) {
    if (word === 'program' || (word === 'cancel' && !inside.has(i))) at.push([0, i]);
    else if ((word === 'from' || word === 'to') && (words[i + 1]?.startsWith("'") || (!inside.has(i) && !stream(words, i + 1)))) {
      at.push([0, i, i + 1]);
    }
  }
  return at;
}

// What the fixed lists find in the words, in their order (judgeFindings): COPY with a program or a quoted file, a
// first word that runs code on the server, CREATE, ALTER or DROP of a server object (the verb and the object word, or
// the verb and SERVICE ACCOUNT right after it, a service account of QuestDB Enterprise, which holds rights and tokens), SET
// or RESET of the role, the transaction or read-only (the verb and the setting word), transaction control, and each
// call of a function that reads files, runs SQL given as text or acts on the server, then each that waits or locks.
// A name of the lists after a dot counts as a call too.
export function postgresFindings(words) {
  const [first] = words;
  const copy = 'COPY with a file or a program reads or writes files, or runs a program, on the database server';
  return [
    ...(first === 'copy' ? copiedFiles(words) : []).map((at) => ({ at, reason: copy, short: 'copy with a file or program' })),
    ...(SERVER_COMMANDS.includes(first) ? [{ at: [0], reason: `"${first}" runs code or acts on the server outside one query`, short: 'server command' }] : []),
    ...(OBJECT_VERBS.includes(first)
      ? [...withFirst(headWords(words), (word) => SERVER_OBJECTS.includes(word)), ...(words[1] === 'service' && words[2] === 'account' ? [[0, 1, 2]] : [])]
      : [])
      .map((at) => ({ at, reason: `"${first}" of this object can run code, change rights or reach outside the database`, short: 'server object' })),
    ...(first === 'set' || first === 'reset' ? withFirst(words, (word) => SETTING_WORDS.includes(plainName(word))) : [])
      .map((at) => ({ at, reason: 'changing the role, the transaction or the read-only setting is not allowed: no rule of this target names it', short: 'role or read-only setting' })),
    ...(TRANSACTION_WORDS.includes(first) ? [{ at: [0], reason: `"${first}" controls the transaction or a cursor; each statement runs on its own`, short: 'transaction control' }] : []),
    ...calledFunctions(words, SERVER_FUNCTIONS, FUNCTION_PREFIXES, COLUMN_NAMES).map(({ name, at }) => ({
      at, reason: `the function ${name} reads or writes server files, runs SQL given as text, or acts on the server`, short: 'server function',
    })),
    ...calledFunctions(words, WAIT_FUNCTIONS, WAIT_PREFIXES, COLUMN_NAMES).map(({ name, at }) => ({
      at, reason: `the function ${name} waits or takes a lock on the server`, short: 'waiting function',
    })),
  ];
}


// The server that the answer to select version() names: CrateDB says CrateDB first, QuestDB says PostgreSQL 12.3 and
// QuestDB last, PostgreSQL itself says PostgreSQL and its version. Any other answer names none.
export function postgresServer(value) {
  if (/^CrateDB\b/.test(value)) return 'cratedb';
  if (/\bQuestDB$/.test(value)) return 'questdb';
  return /^PostgreSQL \d/.test(value) ? 'postgres' : undefined;
}

// psql with fixed options, the statement as the one argument after the last --command, the password in the
// environment. The settings ride on the startup options (PGOPTIONS) and are set again inside the one transaction that
// wraps every --command, because a connection pooler may drop the startup options without an error. PgBouncer refuses
// them instead unless it tracks each setting: startupOptions false, which open learns from its refusal (PGBOUNCER),
// leaves PGOPTIONS out, and the settings inside the transaction still hold every call. The time limit is set
// only inside it (SET LOCAL statement_timeout), on every path, since PgBouncer refuses statement_timeout as a startup
// option and then refuses every call; only on QuestDB, which open found and which takes the time limit only as a
// startup option, is it in PGOPTIONS too. It is 1 s below ours, or half of ours when that is more, so that the server
// usually stops the statement first and says why, and a short limit still leaves the statement time to run; it is
// never 0, which means no limit. TLS is set in the
// environment too: PGSSLMODE, and for verify PGSSLROOTCERT, the CA file, else the bundle of the extra CAs (caBundle),
// which holds the default CAs of the process, the system's CAs and the extra ones, else system for the CAs of this
// system. The question at open (probe) has no FETCH_COUNT: psql 16 reads a select through a cursor with it, which
// QuestDB refuses. Through a tunnel the port is the tunnel's and PGHOSTADDR is its loopback address, while --host stays the
// real name, which libpq checks the certificate against.
export function psqlInvocation(target, statement, {
  password, timeoutMs, tunnel, caBundle, probe = false, startupOptions = true,
}) {
  const readOnly = target.readOnly !== false;
  const serverLimit = Math.max(1, Math.floor(timeoutMs / 2), timeoutMs - 1000);
  const options = [
    ...(readOnly ? ['-c default_transaction_read_only=on'] : []),
    ...(target.server === 'questdb' ? [`-c statement_timeout=${serverLimit}`] : []),
    '-c standard_conforming_strings=on',
  ];
  const settings = [
    ...(readOnly ? ['SET TRANSACTION READ ONLY'] : []),
    `SET LOCAL statement_timeout = ${serverLimit}`,
    'SET LOCAL standard_conforming_strings = on',
  ];
  return {
    fixedArgs: [
      '--no-psqlrc', '--quiet', '--no-align', '--set', 'ON_ERROR_STOP=1', ...(probe ? [] : ['--set', 'FETCH_COUNT=1000']), '--pset', 'footer=off',
      '--single-transaction', '--host', target.host, '--port', String(tunnel === undefined ? target.port : tunnel.port), '--dbname', target.database,
      '--username', target.user, '--no-password', ...settings.flatMap((setting) => ['--command', setting]), '--command',
    ],
    words: [statement],
    childEnv: {
      PGPASSWORD: password,
      PGCONNECT_TIMEOUT: '10',
      PGAPPNAME: 'ksproxy',
      ...(startupOptions ? { PGOPTIONS: options.join(' ') } : {}),
      ...(tunnel === undefined ? {} : { PGHOSTADDR: tunnel.host }),
      PGSSLMODE: SSL_MODES[target.tls],
      ...(target.tls === 'verify' ? { PGSSLROOTCERT: target.caFile ?? caBundle ?? 'system' } : {}),
      // Only a target filled from a connection string with channel_binding=require, or with a require_auth of known
      // methods (see sql-connection.js).
      ...(target.channelBinding === 'require' ? { PGCHANNELBINDING: 'require' } : {}),
      ...(target.requireAuth === undefined ? {} : { PGREQUIREAUTH: target.requireAuth }),
    },
  };
}

// The refusal of PgBouncer when it does not take the startup options: "unsupported startup parameter: options" before
// 1.20, and "unsupported startup parameter in options: NAME" from 1.20 for a setting that it does not track.
const PGBOUNCER = 'unsupported startup parameter';

const PSQL_17 = 'use psql 17 or later: an older psql reads a select through a cursor, which this server refuses or reads whole';
const VERSION_MS = 5000;
const VERSION_MAX_BYTES = 4096;

// The advice of the doctor check on CrateDB and QuestDB: psql 16 and older read with FETCH_COUNT through a cursor,
// which QuestDB refuses and CrateDB reads whole; psql 17 reads in chunks without one. psql --version says
// "psql (PostgreSQL) 16.4"; a version that cannot be read gives no advice.
async function psqlAdvice(target, program, result, { env, signal }) {
  if (!['cratedb', 'questdb'].includes(target.server)) return null;
  const version = await runClient({
    program, words: ['--version'], env, timeoutMs: VERSION_MS, maxBytes: VERSION_MAX_BYTES, signal,
  });
  const major = version.exitCode === 0 ? /^psql \(PostgreSQL\) (\d+)/.exec(version.stdout)?.[1] : undefined;
  return major !== undefined && Number(major) < 17 ? PSQL_17 : null;
}

export default sqlServiceKind({
  key: 'postgres',
  flag: 'pg',
  label: 'pg',
  glyph: ICONS.pg,
  word: 'postgres',
  noun: 'postgres target',
  countNoun: 'postgres target(s)',
  title: 'PostgreSQL',
  dialect: 'postgres',
  defaultPort: 5432,
  sample: [{
    name: 'shop-db',
    host: 'db.internal',
    port: 5432,
    database: 'shop',
    user: 'agent_ro',
    passwordEnv: 'SHOP_DB_PASSWORD',
    description: 'shop database, read-only',
    allow: ['select \\* from orders where id = *', 'select count(\\*) from orders'],
  }],
  extraKeys: [],
  extra: () => ({}),
  findings: postgresFindings,
  program: (target, env) => psqlBin(env),
  invocation: psqlInvocation,
  serverOf: postgresServer,
  startupRefused: (text) => text.includes(PGBOUNCER),
  notHolding: ['cratedb', 'questdb'],
  doctorAdvice: psqlAdvice,
  // psql prints a text value as it is, but the server writes a json, jsonb or array value with a quote and a backslash
  // escaped: the password as JSON writes it covers those.
  printedForms: (password) => jsonForms([password]),
  notes: [
    '- Each statement runs inside one transaction, so a statement that cannot run in a transaction, such as VACUUM or CREATE DATABASE, fails.',
    '- COPY with a file, a directory or a program, DO, LOAD, LISTEN and NOTIFY, KILL, CANCEL, BACKUP and SNAPSHOT, ADD, REMOVE, ASSUME and EXIT, extensions, functions, roles and other server objects, changing the role or the read-only setting, transaction control, functions that read server files or run SQL given as text, pg_sleep and the advisory locks: refused unless a rule of this target writes out the word that does it; a word that `*` or `...` matched, or a part of a regex that is not written out, does not count.',
  ],
  tool: { name: 'postgres_query' },
});
