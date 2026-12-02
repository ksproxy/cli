# The postgres kind

A `postgres` target is a PostgreSQL database, reached with `psql`. The agent sends one statement with the `postgres_query` tool, and the word for `ksproxy check` is `pg`. What every service kind has in common is in [SERVICES.md](../SERVICES.md#what-every-service-kind-has-in-common), and the rule tokens are in [RULES.md](../RULES.md#rule-tokens). The [README](../../README.md#targets-and-rules) has the short version of every kind. What these kinds do not protect against is in [SERVICES.md](../SERVICES.md#what-these-kinds-do-not-protect-against).

**Contents**

- [Reference](#reference)
- [Examples](#examples)

## Reference

```json
{
  "postgres": [
    {
      "name": "shop-db",
      "host": "db.internal.example",
      "port": 5432,
      "database": "shop",
      "user": "agent_ro",
      "passwordEnv": "SHOP_DB_PASSWORD",
      "readOnly": true,
      "tls": "verify",
      "caFile": "~/certs/db-ca.pem",
      "description": "shop database, read only",
      "allow": ["select \\* from orders where id = *", "select count(\\*) from orders", "show server_version", "select ..."]
    }
  ]
}
```

`port` defaults to 5432. `host` is letters, digits, `.` and `-`, not starting with `-`. `database` and `user` are 1 to 63 letters, digits, `_`, `-` and `.`, not starting with `-`. `readOnly` is on unless you write `false`. `tls` and `caFile` are described under "TLS" below. `allow` is a list of statements.

- **TLS.** `tls` is `verify`, `require` or `prefer`. Left out, it is `prefer`, or `verify` when the target names a `caFile`. Written, `verify` and `require` work as below. TLS is your choice and is never required. (`host` cannot be a Unix socket or `::1`.)
  - **`verify`:** TLS is required, and the server's certificate must be signed by a trusted CA and name the host. psql gets `PGSSLMODE=verify-full` and `PGSSLROOTCERT` set to `caFile`, or to `system` for the CAs of this system. When an extra CA file is set and the target has no `caFile`, `PGSSLROOTCERT` is the bundle of the extra CAs instead (see [Trusting a proxy's CA](../SERVICES.md#trusting-a-proxys-ca)).
  - **`require`:** TLS is required, and the certificate is not checked, so anyone who can stand between this machine and the server can still read the connection. psql gets `PGSSLMODE=require`.
  - **`prefer`:** TLS when the server offers it, and no check of the certificate, so anyone who can stand between this machine and the server can read the connection and change it. It is the default, and it is the behaviour before `tls` existed. psql gets `PGSSLMODE=prefer`. To check the certificate, write `"tls": "verify"`: it is one word away.
- **`caFile`.** The CA certificate that a `verify` target trusts instead of the CAs of this system: an absolute path, or one that starts with `~/`. With `require` or `prefer` it is an inventory error, since nothing checks the certificate there. It must be a file that can be read when the target opens, or the target is `SKIPPED`. It is not a secret: ksproxy prints it only in the line `caFile <path> is not a file that can be read`, when the file cannot be read. Local targets are refused access to it, as to a kubeconfig, so that an agent cannot replace it.
- **The TLS check when the target opens.** For `verify` and `require`, `ksproxy start` and `ksproxy doctor` run `select 1` once, through the same client and settings as a call, with a time limit of 5 seconds. When TLS fails, the target is `SKIPPED` (`FAIL` in doctor) with a fixed reason: `the server's TLS certificate did not verify`, `the server does not offer TLS` or `this psql cannot use the system's CAs`. A line just before it gives the way out, such as `name the CA that signed it in "caFile", or set "tls" to "require" or "prefer" to skip the check`; that line is never cut to the width of the terminal. The reason about the certificate is given only for `verify`: with `require` nothing checks the certificate, so an error that names one, such as a client certificate that the server asks for, is not a TLS failure. A check that runs into its time limit or is stopped is never read as a TLS failure. Without a tunnel, any other failure, such as a wrong password or a server that is down, opens the target as before, and the first call shows it. Through a `tunnel`, the trial of the route runs the same `select 1` before the target opens: a `caFile` that cannot be read gives the same reason as without a tunnel, a TLS failure gives the same reasons and the same way-out line, and any other failed trial, such as a wrong password or a server that is down, skips the target at `start` (`FAIL` in doctor) with `the service did not answer through the tunnel: ...` (see [TUNNELS.md](../TUNNELS.md)).
- **The CAs of this system need psql 16.** libpq knows `PGSSLROOTCERT=system` from version 16 (psql 16 and later). With an older psql, a `verify` target without `caFile` is skipped with `this psql cannot use the system's CAs`: name the CA in `caFile`. This does not apply when an extra CA file is set: psql then reads the bundle of the extra CAs, which any psql can read.
- **Flag and label.** `ksproxy start --pg a,b`. Label `pg`.
- **Tunnel.** `tunnel` is allowed. `psql` connects to `127.0.0.1` and a loopback port of `start` (`PGHOSTADDR`), while `--host` stays the real name, so `"tls": "verify"` still checks the certificate against it. See [TUNNELS.md](../TUNNELS.md#what-each-kind-does).
- **Tool.** `postgres_query { target, query, timeout_seconds? }`.
- **Words and rules.** One statement is turned into words: an unquoted word is made lower case, a quoted string (`'...'`) or a quoted name (`"..."`) is one word as written, and each punctuation mark (`( ) , . = < > + - * /` and the others the reader knows) is a word of its own. One `;` at the very end is dropped. A rule is read the same way, where `*` is one value, `\*` is the SQL star, and `...` is the rest. Rules:
  - `select \* from orders where id = *` allows `select * from orders where id = 42` and `... where id = 'a1'`, and `... where id = -1`, and refuses `select password from orders where id = 42`, because only the star may stand where `\*` is, `... where id = id`, because a name is not a value, and `select * from orders where id = 1 or 1 = 1`, because the statement has more words.
  - `select count(\*) from orders` allows `select count(*) from orders` and refuses `select count(*) from orders where x = 1`. A table name is written into the rule: a `*` after `from` can never match, and `ksproxy start` and `ksproxy check` warn: `allow[N]: "*" after FROM, JOIN, INTO, UPDATE, TABLE or DESCRIBE matches one value, never a name, so this rule can never match; write the name, or use a regex(...) rule`. Use a `regex(...)` rule to allow several tables, such as `regex(select count\(\*\) from (orders|customers))`.
  - `select ...` allows any statement that starts with `select`. A fixed refusal or the read-only rule can still refuse it.
  - `regex(select (id|name) from users)` allows `select id from users` and `select name from users`. The pattern sees the lower-case words joined by single spaces, and a quoted string is one word as written.
  - A bare `*` right after `select` or `(` in a rule means one value, not the SQL star. `ksproxy start` and `ksproxy check` warn: `allow[N]: "*" matches one value here (a number or a quoted string); write \* for the SQL star`.
- **What one `*` matches.** One value of the statement, never a name. A value is exactly one of: a number, which is an optional `-` or `+`, digits, and an optional `.` with digits (`42`, `-1`, `+7`, `1.5`, `-0.25`; the reader splits `-1` and `1.5` into several words, and the `*` takes them all); or one string in single quotes (`'a1'`, `'it''s'`, with any text inside). Nothing else is a value: a name or a keyword (`id`, `null`, `true`, `all`, `default`, `current_user`), a word in double quotes or backticks, a punctuation mark, anything in brackets (`(select 1)`, `f(x)`), and a word that starts with a digit but is not only digits (`1e5`, `0x1F`, `1_000`). So `select \* from orders where id = *` refuses `... where id = id`, `... where id = null`, `... where id = 1 or 1 = 1` and `... limit all`. A sign is part of a number only at the start of the statement or after a punctuation mark that is not a closing bracket (`= -1`, `(-1`, `, -1`, `* -1`); after a name, a value, a string or `)` it is the minus sign, so the rule `select a *` refuses `select a - 1`. Where the words after a `*` could also be read as part of a number, the `*` takes the longest number and does not try a shorter one, so it never allows more than the rule says: `where a = * - 1` allows `where a = 5 - 1` and `where a = 5-1`, and `limit * . *` allows nothing, as `1.5` is one value. Write a name into the rule, or use a `regex(...)` rule.
- **A regex rule can match more than you mean.** Inside `regex(...)`, `.*` and `.+` also match spaces and quotes, so `regex(select \* from orders where name = '.*')` also allows `select * from orders where name = 'a' or name <> 'b'`. A negated class such as `[^ ]+` does the same when it does not leave out the quote. `ksproxy start` and `ksproxy check` warn when a regex rule repeats with no upper bound (`*`, `+`, `{n,}`) a part that can match a quote, or a space and other characters (`.`, `\S`, `\W`, `\D`, a class such as `[\s\S]` or `[a-z ]`, or a group that holds one, as in `(.)*` or `(?:.|x)+`), or holds a `[^...]` class without `'`. The check is simple and does not see everything: a repeat with a large upper bound (`.{0,1000}`) or a character written as a code (`\x27`) gives no warning. For one quoted string, write `'[^']*'`: `regex(select \* from orders where name = '[^']*')` allows `... where name = 'a b'` and refuses the statement above.
- **Fixed refusals** (the reader first, then the kind's list, then the read-only rule; none of them is reviewed):
  - the reader: a second statement, a comment (`--` or `/* */`), a backslash outside or inside a quoted string (with `standard_conforming_strings` off, the server would read a backslash in a string as an escape), `$` outside a quoted string (dollar quoting included), an escape string `E'...'` or `U&'...'`, any prefixed string, an unterminated quote, a control character, a character outside the SQL set, an empty statement, and a statement longer than 16384 bytes;
  - `COPY` with `PROGRAM` or with a quoted file name after `FROM` or `TO`;
  - `DO`, `LOAD`, `LISTEN`, `NOTIFY`, `UNLISTEN`, `CHECKPOINT` and `IMPORT` as the first word;
  - `CREATE`, `ALTER` or `DROP` of an extension, language, function, procedure, routine, aggregate, role, user, group, database, tablespace, server, subscription, publication, event, foreign object, operator, cast, conversion, transform, access method or system setting;
  - `SET` or `RESET` of the role, the authorization, the session authorization, the read-only settings or the transaction, also when the name is quoted (`set "role" = x`);
  - transaction and cursor control: `BEGIN`, `START`, `COMMIT`, `END`, `ROLLBACK`, `ABORT`, `SAVEPOINT`, `RELEASE`, `PREPARE`, `EXECUTE`, `DEALLOCATE`, `DECLARE`, `FETCH`, `MOVE`, `CLOSE`, `LOCK`;
  - a call of `pg_stat_file`, `lo_import`, `lo_export`, `lo_unlink`, `pg_terminate_backend`, `pg_cancel_backend`, `pg_reload_conf`, `pg_rotate_logfile`, `pg_execute_server_program`, `pg_logdir_ls`, `pg_promote`, `pg_switch_wal`, `pg_create_restore_point`, `pg_backup_start`, `pg_backup_stop`, `pg_start_backup`, `pg_stop_backup`, `pg_log_backend_memory_contexts`, `set_config`, `query_to_xml`, `query_to_xmlschema`, `query_to_xml_and_xmlschema`, `cursor_to_xml`, `cursor_to_xmlschema`, `ts_stat`, `ts_rewrite`, `pg_notify`, `connectby`, `xpath_table`, `schedule`, `schedule_in_database`, `unschedule` or `alter_job`, or of a function whose name starts with `pg_read_`, `pg_ls_`, `pg_file_`, `dblink`, `pg_background_` or `crosstab`, or of any function of the schema `cron` (`cron.schedule`). A function name is compared with and without its schema, so `pg_catalog.pg_read_file(...)` is refused too;
  - a call of `pg_sleep`, `pg_sleep_for` or `pg_sleep_until`, or of a function whose name starts with `pg_advisory_` or `pg_try_advisory_`;
  - on a read-only target: a first word `INSERT`, `UPDATE`, `DELETE`, `MERGE`, `TRUNCATE`, `CREATE`, `ALTER`, `DROP`, `GRANT`, `REVOKE`, `COMMENT`, `REFRESH`, `REINDEX`, `CLUSTER`, `CALL`, `REPLACE`, `RENAME`, `VACUUM`, `ANALYZE`, `REASSIGN`, `SECURITY`, `OPTIMIZE`, `REPAIR`, `CHECKSUM`, `CACHE` or `LOAD`; `INTO` followed by a name, as in `SELECT ... INTO new_table`, which makes a table; and a statement that starts with `WITH` or `EXPLAIN` and holds `INSERT`, `UPDATE`, `DELETE` or `MERGE`. `VACUUM` and `ANALYZE` are refused here because a read-only transaction does not stop them.
- **Never reviewed.** Every refusal above.
- **Installed on the machine.** `psql`, found on the `PATH` of `ksproxy start`; psql 16 or later for a `verify` target without `caFile`. The environment variable `KSPROXY_PSQL` may name another program.
- **Limits.** `psql` is started without a shell, in an empty private folder, with `--no-psqlrc`, `ON_ERROR_STOP=1`, `FETCH_COUNT=1000` (it reads 1000 rows at a time instead of holding the whole result) and the statement as one argument. The password is only in the program's environment, with `PGSSLMODE` and `PGSSLROOTCERT` (see "TLS"); no other `PG...` variable of the environment of `ksproxy start` reaches psql. The connection asks for `statement_timeout` set to the call's time limit in milliseconds and `standard_conforming_strings=on`, and, unless `readOnly` is `false`, `default_transaction_read_only=on`. A connection pooler can drop these startup settings without an error, so psql also sets them inside the session: with `--single-transaction`, every `--command` runs in one transaction, first `SET TRANSACTION READ ONLY` (unless `readOnly` is `false`), then `SET LOCAL statement_timeout = <ms>` and `SET LOCAL standard_conforming_strings = on`, and the agent's statement last. The connection time limit is 10 seconds. There is no row limit; when one stream grows past the output limit (256 KiB by default) plus a fixed margin of 32 KiB the program is stopped, and the reply shows each stream up to the output limit. A password inside a json, jsonb or array value of a row is also hidden as JSON writes it (a quote and a backslash escaped).
- **Every statement runs inside a transaction.** A statement that cannot run inside a transaction, such as `VACUUM`, `CREATE DATABASE` or `CREATE INDEX CONCURRENTLY`, is therefore not possible through this kind: it fails with an error from the server.

## Examples

One SQL statement per call, run with `psql`. In a rule, `*` is one value (a number or a quoted string, never a name), and `\*` is the SQL star, written `\\*` in the file. Left out, `tls` is `prefer` (TLS when the server offers it, no check of the certificate), and it is `verify` when the entry names a `caFile`, as in these examples: the connection uses TLS and checks the server's certificate against that CA. Write `"tls": "verify"` to check against the CAs of this system (see "TLS" under postgres in [the reference](#reference)).

**Read-only:** read orders.

```json
{
  "name": "shop-db",
  "host": "db.example.com",
  "database": "shop",
  "user": "agent_ro",
  "passwordEnv": "SHOP_DB_PASSWORD",
  "caFile": "~/certs/db-ca.pem",
  "description": "shop database, read only",
  "allow": [
    "select \\* from orders where id = *",
    "select count(\\*) from orders where status = *",
    "select id, status, total from orders where customer_id = * order by id desc limit 20"
  ]
}
```

- **Can do:** read one order, count the orders in one status, and list the last 20 orders of one customer.
- **Allowed:** `ksproxy check pg shop-db "select * from orders where id = 42"`
- **Refused:** `ksproxy check pg shop-db "update orders set status = 'paid' where id = 42"`: the target is read-only.
- **Safety:** `readOnly` is on unless you write `false`, so each statement runs in a read-only transaction. Still use a database user that can only read these tables.

**Read and write:** the status of one order may be changed.

```json
{
  "name": "shop-db-rw",
  "host": "db.example.com",
  "database": "shop",
  "user": "agent_rw",
  "passwordEnv": "SHOP_DB_RW_PASSWORD",
  "caFile": "~/certs/db-ca.pem",
  "readOnly": false,
  "description": "shop database, may change the status of an order",
  "allow": [
    "select \\* from orders where id = *",
    "update orders set status = 'shipped' where id = *",
    "update orders set status = 'cancelled' where id = *"
  ]
}
```

- **Can do:** read one order, and set the status of one order, chosen by its id, to `shipped` or `cancelled`.
- **Allowed:** `ksproxy check pg shop-db-rw "update orders set status = 'shipped' where id = 42"`
- **Refused:** `ksproxy check pg shop-db-rw "update orders set status = 'shipped'"`: without `where id = ...` no rule matches, so a change of every row is refused.
- **Safety:** `"readOnly": false` turns off the read-only transaction for every statement of this target. Give `agent_rw` only `SELECT` on `orders` and `UPDATE` of its `status` column.

**Behind a server:** the read-only target of this kind, for a database that only `bastion1` can reach.

```json
{
  "name": "shop-db-via",
  "host": "10.0.0.5",
  "database": "shop",
  "user": "agent_ro",
  "passwordEnv": "SHOP_DB_PASSWORD",
  "tls": "verify",
  "caFile": "~/certs/db-ca.pem",
  "tunnel": {
    "host": "bastion1"
  },
  "description": "shop database through bastion1, read only",
  "allow": [
    "select \\* from orders where id = *"
  ]
}
```

`psql` connects to a loopback port of `start`, and the certificate is still checked against `10.0.0.5`, the name the target writes. See [TUNNELS.md](../TUNNELS.md).
