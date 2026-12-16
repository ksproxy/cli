import { psqlBin } from '../../paths.js';
import { jsonForms } from '../shared.js';
import { sqlServiceKind } from '../engines/sql-service.js';
import {
  calledFunctions, headWords, plainName, withFirst,
} from '../engines/sql.js';

const OBJECT_VERBS = ['create', 'alter', 'drop'];
// Objects that run code, hold rights, reach outside the database or change the server.
const SERVER_OBJECTS = [
  'extension', 'language', 'function', 'procedure', 'routine', 'aggregate', 'role', 'user', 'group', 'database', 'tablespace',
  'server', 'subscription', 'publication', 'event', 'foreign', 'operator', 'cast', 'conversion', 'transform', 'access', 'system',
];
const SERVER_COMMANDS = ['do', 'load', 'listen', 'notify', 'unlisten', 'checkpoint', 'import'];
const SETTING_WORDS = [
  'role', 'authorization', 'session_authorization', 'default_transaction_read_only', 'transaction_read_only', 'characteristics',
  'transaction',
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
// The sslmode of libpq for each value of tls: verify-full checks the CA and the host name.
const SSL_MODES = { verify: 'verify-full', require: 'require', prefer: 'prefer' };

// Where COPY names a program (the word program) or a quoted file (from or to and the quoted name): COPY, and those words.
function copiedFiles(words) {
  const at = [];
  for (const [i, word] of words.entries()) {
    if (word === 'program') at.push([0, i]);
    if ((word === 'from' || word === 'to') && words[i + 1]?.startsWith("'")) at.push([0, i, i + 1]);
  }
  return at;
}

// What the fixed lists find in the words, in their order (judgeFindings): COPY with a program or a quoted file, a
// first word that runs code on the server, CREATE, ALTER or DROP of a server object (the verb and the object word), SET
// or RESET of the role, the transaction or read-only (the verb and the setting word), transaction control, and each
// call of a function that reads files, runs SQL given as text or acts on the server, then each that waits or locks.
export function postgresFindings(words) {
  const [first] = words;
  const copy = 'COPY with a file or a program reads or writes files, or runs a program, on the database server';
  return [
    ...(first === 'copy' ? copiedFiles(words) : []).map((at) => ({ at, reason: copy, short: 'copy with a file or program' })),
    ...(SERVER_COMMANDS.includes(first) ? [{ at: [0], reason: `"${first}" runs code or acts on the server outside one query`, short: 'server command' }] : []),
    ...(OBJECT_VERBS.includes(first) ? withFirst(headWords(words), (word) => SERVER_OBJECTS.includes(word)) : [])
      .map((at) => ({ at, reason: `"${first}" of this object can run code, change rights or reach outside the database`, short: 'server object' })),
    ...(first === 'set' || first === 'reset' ? withFirst(words, (word) => SETTING_WORDS.includes(plainName(word))) : [])
      .map((at) => ({ at, reason: 'changing the role, the transaction or the read-only setting is not allowed: no rule of this target names it', short: 'role or read-only setting' })),
    ...(TRANSACTION_WORDS.includes(first) ? [{ at: [0], reason: `"${first}" controls the transaction or a cursor; each statement runs on its own`, short: 'transaction control' }] : []),
    ...calledFunctions(words, SERVER_FUNCTIONS, FUNCTION_PREFIXES).map(({ name, at }) => ({
      at, reason: `the function ${name} reads or writes server files, runs SQL given as text, or acts on the server`, short: 'server function',
    })),
    ...calledFunctions(words, WAIT_FUNCTIONS, WAIT_PREFIXES).map(({ name, at }) => ({
      at, reason: `the function ${name} waits or takes a lock on the server`, short: 'waiting function',
    })),
  ];
}


// psql with fixed options, the statement as the one argument after the last --command, the password in the
// environment. The settings ride on the startup options and are set again inside the one transaction that wraps
// every --command, because a connection pooler may drop the startup options without an error. TLS is set in the
// environment too: PGSSLMODE, and for verify PGSSLROOTCERT, the CA file, else the bundle of the extra CAs (caBundle),
// which holds the default CAs of the process, the system's CAs and the extra ones, else system for the CAs of this
// system. Through a tunnel the port is the tunnel's and PGHOSTADDR is its loopback address, while --host stays the
// real name, which libpq checks the certificate against.
export function psqlInvocation(target, statement, {
  password, timeoutMs, tunnel, caBundle,
}) {
  const readOnly = target.readOnly !== false;
  const options = [
    ...(readOnly ? ['-c default_transaction_read_only=on'] : []),
    `-c statement_timeout=${timeoutMs}`,
    '-c standard_conforming_strings=on',
  ];
  const settings = [
    ...(readOnly ? ['SET TRANSACTION READ ONLY'] : []),
    `SET LOCAL statement_timeout = ${timeoutMs}`,
    'SET LOCAL standard_conforming_strings = on',
  ];
  return {
    fixedArgs: [
      '--no-psqlrc', '--quiet', '--no-align', '--set', 'ON_ERROR_STOP=1', '--set', 'FETCH_COUNT=1000', '--pset', 'footer=off',
      '--single-transaction', '--host', target.host, '--port', String(tunnel === undefined ? target.port : tunnel.port), '--dbname', target.database,
      '--username', target.user, '--no-password', ...settings.flatMap((setting) => ['--command', setting]), '--command',
    ],
    words: [statement],
    childEnv: {
      PGPASSWORD: password,
      PGCONNECT_TIMEOUT: '10',
      PGAPPNAME: 'ksproxy',
      PGOPTIONS: options.join(' '),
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

export default sqlServiceKind({
  key: 'postgres',
  flag: 'pg',
  label: 'pg',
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
  checksCertificate: true,
  // psql prints a text value as it is, but the server writes a json, jsonb or array value with a quote and a backslash
  // escaped: the password as JSON writes it covers those.
  printedForms: (password) => jsonForms([password]),
  notes: [
    '- Each statement runs inside one transaction, so a statement that cannot run in a transaction, such as VACUUM or CREATE DATABASE, fails.',
    '- COPY with a file or a program, DO, LOAD, LISTEN and NOTIFY, extensions, functions, roles and other server objects, changing the role or the read-only setting, transaction control, functions that read server files or run SQL given as text, pg_sleep and the advisory locks: refused unless a rule of this target writes out the word that does it; a word that `*` or `...` matched, or a part of a regex that is not written out, does not count.',
  ],
  tool: { name: 'postgres_query' },
});
