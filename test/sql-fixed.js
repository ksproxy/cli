// Every fixed refusal of the postgres and mysql kinds, as [statement, short text], for the unit and the session tests.

export const PG_FIXED = [
  ["COPY orders TO '/tmp/x'", 'copy with a file or program'],
  ["copy orders from '/etc/passwd'", 'copy with a file or program'],
  ["copy (select 1) to program 'id'", 'copy with a file or program'],
  ['copy orders to program', 'copy with a file or program'],
  // CrateDB: COPY TO DIRECTORY, and a URI that is any expression or an array of them, in any case and spacing.
  ...["copy t to directory '/x'", "COPY t TO DIRECTORY '/x'", "copy t to\n\t directory '/x'", 'copy t to "directory" \'/x\'',
    "copy t to directory concat('/', 'x')", "copy t where a = 1 to directory '/x'", "copy t partition (p = 1) to directory '/x'",
    'copy t to directory ?', "copy t from concat('file:///', 'x')", "copy t from ['file:///a', 'file:///b']", 'copy t from ?',
    "copy t (a, b) from ['/x'] with (shared = true)", "copy (select 1) to concat('/', 'x')", 'copy t to', 'copy t ) ) to directory \'/x\'',
    "copy (select * from t where a = (select b from u)) to directory '/x'", "copy t ( to directory '/x'", "copy t from stdin || '/x'",
    "copy t to stdout || '/x'", "copy 'a1b2' cancel", "copy '55ca24e5ba328050' cancel", 'COPY abc CANCEL', 'copy t from stdin where a is distinct from b']
    .map((text) => [text, 'copy with a file or program']),
  // CrateDB KILL, QuestDB CANCEL QUERY, BACKUP and SNAPSHOT.
  ...['kill all', 'KILL ALL', "kill 'a1b2c3d4-0000-0000-0000-000000000000'", 'cancel query 42', 'backup database', 'backup table t',
    'snapshot prepare'].map((text) => [text, 'server command']),
  // QuestDB Enterprise: ADD and REMOVE a user of a group, ASSUME and EXIT a service account.
  ...['add user u to g', 'ADD USER u TO g', 'remove user u from g', 'assume service account sa', 'Exit Service Account sa']
    .map((text) => [text, 'server command']),
  ['do $$x$$', 'dollar quote'],
  ["do 'begin null; end'", 'server command'],
  ["load 'plugin'", 'server command'],
  ['listen ch', 'server command'], ['notify ch', 'server command'], ['unlisten ch', 'server command'], ['checkpoint', 'server command'],
  ['import foreign schema s from server x into y', 'server command'],
  ...['extension', 'language', 'function', 'procedure', 'routine', 'aggregate', 'role', 'user', 'group', 'database', 'tablespace',
    'server', 'subscription', 'publication', 'event', 'foreign', 'operator', 'cast', 'conversion', 'transform', 'access']
    .flatMap((object) => ['create', 'alter', 'drop'].map((verb) => [`${verb} ${object} x`, 'server object'])),
  ["create or replace function f() returns int as 'select 1' language sql", 'server object'],
  ['create trusted procedural language x', 'server object'],
  ['create event trigger t on ddl_command_start execute function f()', 'server object'],
  ["alter system set x = 'y'", 'server object'],
  // QuestDB Enterprise: a service account, which holds rights and tokens.
  ...['create service account sa', "alter service account sa create token type rest with ttl '1d'", 'DROP SERVICE ACCOUNT sa']
    .map((text) => [text, 'server object']),
  ['set role admin', 'role or read-only setting'],
  ['SET SESSION AUTHORIZATION admin', 'role or read-only setting'],
  ['reset role', 'role or read-only setting'],
  ['set default_transaction_read_only = off', 'role or read-only setting'],
  ['set session transaction_read_only to off', 'role or read-only setting'],
  ['set local session_authorization = x', 'role or read-only setting'],
  ['reset default_transaction_read_only', 'role or read-only setting'],
  ['set session characteristics as transaction read write', 'role or read-only setting'],
  ['set transaction read write', 'role or read-only setting'],
  ...['begin', 'start transaction', 'commit', 'end', 'rollback', 'abort', 'savepoint s', 'release s', 'prepare p as select 1', 'execute p',
    'deallocate p', 'declare c cursor for select 1', 'fetch c', 'move c', 'close c', 'lock table t'].map((text) => [text, 'transaction control']),
  ...['pg_read_file', 'pg_read_binary_file', 'pg_ls_dir', 'pg_stat_file', 'lo_import', 'lo_export', 'lo_unlink', 'pg_terminate_backend',
    'pg_cancel_backend', 'pg_reload_conf', 'pg_rotate_logfile', 'dblink', 'dblink_exec', 'dblink_connect', 'pg_execute_server_program',
    'pg_ls_logdir', 'pg_ls_waldir', 'pg_file_write', 'pg_logdir_ls', 'pg_promote', 'pg_switch_wal', 'pg_create_restore_point', 'pg_backup_start',
    'pg_backup_stop', 'pg_start_backup', 'pg_stop_backup', 'pg_log_backend_memory_contexts', 'set_config', 'query_to_xml', 'query_to_xmlschema',
    'query_to_xml_and_xmlschema', 'cursor_to_xml', 'cursor_to_xmlschema', 'ts_stat']
    .map((name) => [`select ${name}('x')`, 'server function']),
  ['select * from pg_catalog."pg_read_file" (\'/etc/passwd\')', 'server function'],
  ['select "PG_LS_DIR"(\'.\')', 'server function'],
  ...['ts_rewrite', 'pg_notify', 'connectby', 'xpath_table', 'crosstab', 'crosstab2', 'pg_background_launch', 'pg_background_result',
    'schedule', 'schedule_in_database', 'unschedule', 'alter_job', 'cron.schedule', 'cron.anything', '"cron"."alter_job"']
    .map((name) => [`select ${name}('x')`, 'server function']),
  ...['pg_sleep', 'pg_sleep_for', 'pg_sleep_until', 'pg_catalog.pg_sleep', 'pg_advisory_lock', 'pg_advisory_lock_shared', 'pg_advisory_xact_lock',
    'pg_advisory_unlock_all', 'pg_try_advisory_lock'].map((name) => [`select ${name}(1)`, 'waiting function']),
  // A name of the list after a dot counts as a call too.
  ...['(a).pg_read_file', '(a).PG_READ_FILE as body', '(a) . "pg_ls_dir"', '((a)).pg_stat_file.size', '(a).ts_stat', '(a).dblink', '(a).crosstab',
    'a[1].pg_read_file', '(a).pg_promote', '(a).unschedule'].map((text) => [`select ${text}`, 'server function']),
  ['select x.pg_read_file from a as x', 'server function'],
  ['select * from t where (a).lo_import = 1', 'server function'],
  // A table or a view with such a name too, by the list or by a start of a name in it.
  ...['reports.crosstab_sales', 'app.dblink_hosts', 'app.pg_sleep_log l join app.pg_read_x'].map((text) => [`select * from ${text}`, 'server function']),
  ...['(a).pg_sleep', '(a)\n.\npg_sleep', '(a).pg_sleep_for', '(a).pg_advisory_lock', '(a)."pg_try_advisory_lock"',
    't.id.pg_advisory_xact_lock'].map((text) => [`select ${text} from t`, 'waiting function']),
  ['set "role" = \'postgres\'', 'role or read-only setting'],
  ['set "default_transaction_read_only" = off', 'role or read-only setting'],
  ['reset "ROLE"', 'role or read-only setting'],
  // CrateDB: SET GLOBAL and RESET GLOBAL change the settings of the cluster.
  ["set global persistent stats.enabled = false", 'role or read-only setting'],
  ["SET GLOBAL TRANSIENT \"cluster.routing.allocation.enable\" = 'none'", 'role or read-only setting'],
  ['reset global stats.enabled', 'role or read-only setting'],
];

export const MY_FIXED = [
  ["LOAD DATA INFILE '/etc/passwd' INTO TABLE t", 'load data'],
  ["load data local infile '/x' into table t", 'load data'],
  ["load xml infile '/x' into table t", 'load data'],
  ["select * from t into outfile '/tmp/x'", 'server file'],
  ["select 1 into dumpfile '/tmp/x'", 'server file'],
  ["table t into outfile '/tmp/x'", 'server file'],
  ["create table t (a int) data directory = '/tmp'", 'server file'],
  ["create table t (a int) index directory = '/tmp'", 'server file'],
  ...['handler t open', 'install plugin x soname \'x.so\'', 'uninstall plugin x', 'shutdown', 'restart', 'reset master', 'purge binary logs to x',
    'change master to x = 1', 'start slave', 'stop replica', 'kill 5', 'flush privileges', 'grant all on x to y', 'revoke all on x from y',
    "clone instance from u@h:3306 identified by 'p'", "binlog 'abc'", "import table from '/tmp/x.sdi'"].map((text) => [text, 'server command']),
  // TiDB: BACKUP and RESTORE with external storage, FLASHBACK, ADMIN, CANCEL of a job, TRAFFIC, PLAN REPLAYER, QUERY WATCH,
  // RECOMMEND INDEX.
  ...["backup database * to 's3://b/x'", "restore database * from 's3://b/x'", "flashback cluster to timestamp '2026-01-01 00:00:00'",
    'flashback table t', 'admin cleanup index t i', 'admin show ddl jobs', 'cancel import job 1', "traffic capture to '/tmp/x' duration = '1m'",
    'plan replayer dump explain analyze select 1', 'query watch add sql text exact to \'select 1\'', 'recommend index run']
    .map((text) => [text, 'server command']),
  ...['begin', 'commit', 'rollback', 'savepoint s', 'release savepoint s', 'lock tables t read', 'unlock tables', "prepare p from 'select 1'",
    'execute p', 'deallocate prepare p', "xa start 'x'"].map((text) => [text, 'transaction control']),
  ['set global max_connections = 1', 'server setting'],
  ['set @@global.max_connections = 1', 'server setting'],
  ['set @x = 1, global general_log = 1', 'server setting'],
  ['set persist x = 1', 'server setting'], ['set persist_only x = 1', 'server setting'], ['set @@persist.x = 1', 'server setting'],
  ["set password = 'x'", 'server setting'],
  ['set session transaction read write', 'server setting'],
  ['set transaction read write', 'server setting'],
  ['set transaction_read_only = 0', 'server setting'],
  ['set @@session.tx_read_only = 0', 'server setting'],
  ['set @role = 1, @@global.max_statement_time = 0', 'server setting'], ['set @@role = 1', 'server setting'], ['set @x = 1, role r', 'server setting'],
  ...['user', 'role', 'function', 'procedure', 'event', 'trigger', 'server', 'tablespace', 'logfile', 'instance', 'resource']
    .flatMap((object) => ['create', 'alter', 'drop'].map((verb) => [`${verb} ${object} x`, 'server object'])),
  ['create definer = root@localhost procedure p() select 1', 'server object'],
  ["create aggregate function f returns string soname 'x.so'", 'server object'],
  ['rename user a to b', 'server object'],
  ...['load_file', 'sys_exec', 'sys_eval', 'sys_get', 'sys_set'].map((name) => [`select ${name}('x')`, 'server function']),
  ["select `LOAD_FILE`('/etc/passwd')", 'server function'],
  ...['sleep', 'benchmark', 'get_lock', 'release_lock', 'release_all_locks', 'is_free_lock', 'is_used_lock', 'master_pos_wait', 'source_pos_wait',
    'wait_for_executed_gtid_set', 'wait_until_sql_thread_after_gtids', '`SLEEP`'].map((name) => [`select ${name}(1)`, 'waiting function']),
  ['do sleep(3600)', 'waiting function'],
  ["select benchmark(10000000000, md5('x'))", 'waiting function'],
  ['set `transaction_read_only` = 0', 'server setting'],
  ['set @@session.`TX_READ_ONLY` = 0', 'server setting'],
  // TiDB: SET CONFIG of TiKV, PD or TiDB, SET BINDING; MySQL and TiDB: SET ROLE and SET DEFAULT ROLE.
  ['set config tikv `split.qps-threshold` = 1000', 'server setting'], ['set binding disabled for select * from t', 'server setting'],
  ['set default role all to u', 'server setting'], ['set role all', 'server setting'],
  // MariaDB and Percona Server: SET STATEMENT ... FOR runs the statement after FOR, which is judged as a statement of its
  // own, in any case and spacing; the settings before FOR are judged as those of SET. One whose FOR cannot be found for
  // certain is refused: a bracket before it, NEXT VALUE FOR or PREVIOUS VALUE FOR, or no statement after it.
  ...["set statement sql_mode = '' for kill 5", "SET STATEMENT sql_mode='' FOR SHUTDOWN", "set statement sql_mode = '' for grant all on x to y",
    "set statement sql_mode = '' for flush tables", "set statement sql_mode = '' for install plugin x soname 'x.so'",
    "set statement sql_mode = '' for handler t open", "set statement a = 1, b = 'x' for kill 5", "set statement sql_mode = '' for\n\tkill 5"]
    .map((text) => [text, 'server command']),
  ["set statement sql_mode = '' for create user x", 'server object'],
  ["set statement sql_mode = '' for select load_file('/etc/passwd')", 'server function'],
  ["set statement sql_mode = '' for select sleep(100)", 'waiting function'],
  ["set statement sql_mode = '' for select 1 into outfile '/tmp/x'", 'server file'],
  ["set statement sql_mode = '' for load data infile '/x' into table t", 'load data'],
  ["set statement sql_mode = '' for begin", 'transaction control'],
  ["set statement sql_mode = '' for set global x = 1", 'server setting'],
  ['set statement max_statement_time = 0 for select 1', 'server setting'],
  ['set statement `MAX_STATEMENT_TIME` = 0 for select 1', 'server setting'],
  ...['set statement x = (1) for kill 5', 'set statement x = next value for s for kill 5', 'SET STATEMENT x = PREVIOUS VALUE FOR s FOR kill 5',
    'set statement x = 1', 'set statement x = 1 for', "set statement x = concat('a') for select 1", 'set statement x = 1 ) for kill 5']
    .map((text) => [text, 'set statement']),
];

// The texts of a failed TLS check at open: the short reason of the SKIPPED line, and the way out that open says on a
// line of its own, which is never cut to the width of the terminal.
export const TLS_TEXT = {
  CERT: 'the server\'s TLS certificate did not verify',
  NO_TLS: 'the server does not offer TLS',
  OLD_PSQL: 'this psql cannot use the system\'s CAs',
  MARIADB_REQUIRE: 'the MariaDB client cannot require TLS without a check',
  SYSTEM_WAY: `the certificate was checked against the system's CAs and the "host" of this target; name the CA that signed it in "caFile", or set "tls" to "require" or "prefer" to skip the check`,
  CA_WAY: `the certificate was checked against the CA in "caFile" and the "host" of this target; check that "caFile" names the CA that signed it, and that the certificate names this host`,
  BUNDLE_WAY: `the certificate was checked against the CAs that Node trusts, the extra CAs and the "host" of this target; check that "extraCaFiles" or --extra-ca-file names the CA that signed it, name it in "caFile", or set "tls" to "require" or "prefer" to skip the check`,
  NONE_WAY: (mode) => `"tls" is "${mode}", which needs TLS; set "tls" to "prefer" to connect without it`,
  OLD_WAY: 'using the system\'s CAs needs libpq 16 or later; name the CA that signed the server\'s certificate in "caFile"',
  MARIADB_WAY: 'set "tls" to "verify" (with "caFile" when this system does not trust the CA), or to "prefer"',
  MARIADB_TUNNEL_WAY: 'set "tls" to "prefer": through a tunnel "verify" cannot be used, and the MariaDB client cannot require TLS without a check',
  VERSION_WAY: (program) => `ksproxy reads the version of the client to choose its TLS options; check that ${program} runs, or set "tls" to "prefer"`,
  PREFER_VERSION_WAY: (program) => `ksproxy reads the version of the client to choose its TLS options; check that ${program} runs`,
};
