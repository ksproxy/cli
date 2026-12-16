# The postgres kind

A `postgres` target is a PostgreSQL database, reached with `psql`. The agent sends one statement with the `postgres_query` tool, and the word for `ksproxy check` is `pg`. What every service kind has in common is in [SERVICES.md](../SERVICES.md#what-every-service-kind-has-in-common), and the rule tokens are in [RULES.md](../RULES.md#rule-tokens). The [README](../../README.md#targets-and-rules) has the short version of every kind. What these kinds do not protect against is in [SERVICES.md](../SERVICES.md#what-these-kinds-do-not-protect-against).

**Contents**

- [Reference](#reference)
- [Block rules](#block-rules)
- [Examples](#examples)

## Reference

```json
{
  "targets": {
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
}
```

`port` defaults to 5432. `host` is letters, digits, `.` and `-`, not starting with `-`. `database` and `user` are 1 to 63 letters, digits, `_`, `-` and `.`, not starting with `-`. `readOnly` is on unless you write `false`. `tls` and `caFile` are described under "TLS" below. `allow` is a list of statements. `block` is a list of rules that refuse, described under [Block rules](#block-rules).

- **TLS.** `tls` is `verify`, `require` or `prefer`. Left out, it is `prefer`, or `verify` when the target names a `caFile`. Written, `verify` and `require` work as below. TLS is your choice and is never required. (`host` cannot be a Unix socket or `::1`.)
  - **`verify`:** TLS is required, and the server's certificate must be signed by a trusted CA and name the host. psql gets `PGSSLMODE=verify-full` and `PGSSLROOTCERT` set to `caFile`, or to `system` for the CAs of this system. When an extra CA file is set and the target has no `caFile`, `PGSSLROOTCERT` is the bundle of the extra CAs instead (see [Trusting a proxy's CA](../SERVICES.md#trusting-a-proxys-ca)).
  - **`require`:** TLS is required, and the certificate is not checked, so anyone who can stand between this machine and the server can still read the connection. psql gets `PGSSLMODE=require`.
  - **`prefer`:** TLS when the server offers it, and no check of the certificate, so anyone who can stand between this machine and the server can read the connection and change it. It is the default, and it is the behaviour before `tls` existed. psql gets `PGSSLMODE=prefer`. To check the certificate, write `"tls": "verify"`: it is one word away.
- **`caFile`.** The CA certificate that a `verify` target trusts instead of the CAs of this system: an absolute path, or one that starts with `~/`. With `require` or `prefer` it is an inventory error, since nothing checks the certificate there. It must be a file that can be read when the target opens, or the target is `SKIPPED`. It is not a secret: ksproxy prints it only in the line `caFile <path> is not a file that can be read`, when the file cannot be read. Local targets are refused access to it, as to a kubeconfig, so that an agent cannot replace it.
- **The question when the target opens.** For every `tls` mode, `ksproxy start` and `ksproxy doctor` run `select version()` once, through the same client and settings as a call, with a time limit of 5 seconds. The answer names the server. A read-only target on CrateDB or QuestDB gets the WARN line `this server does not hold read-only: use an account that may only read`: these servers take `SET TRANSACTION READ ONLY` and write all the same, so the fixed refusals below are the only guard there. Only you see this line, at `start` and `doctor`; the agent never does. When the question fails or the answer names no server, the target opens as before, without the line. For `verify` and `require` the same question is the TLS check. When TLS fails, the target is `SKIPPED` (`FAIL` in doctor) with a fixed reason: `the server's TLS certificate did not verify`, `the server does not offer TLS` or `this psql cannot use the system's CAs`. A line just before it gives the way out, such as `name the CA that signed it in "caFile", or set "tls" to "require" or "prefer" to skip the check`; that line is never cut to the width of the terminal. The reason about the certificate is given only for `verify`: with `require` nothing checks the certificate, so an error that names one, such as a client certificate that the server asks for, is not a TLS failure. A check that runs into its time limit or is stopped is never read as a TLS failure. Without a tunnel, any other failure, such as a wrong password or a server that is down, opens the target as before, and the first call shows it. Through a `tunnel`, the trial of the route runs `select 1` before the target opens: a `caFile` that cannot be read gives the same reason as without a tunnel, a TLS failure gives the same reasons and the same way-out line, and any other failed trial, such as a wrong password or a server that is down, skips the target at `start` (`FAIL` in doctor) with `the service did not answer through the tunnel: ...` (see [TUNNELS.md](../TUNNELS.md)).
- **The CAs of this system need psql 16.** libpq knows `PGSSLROOTCERT=system` from version 16 (psql 16 and later). With an older psql, a `verify` target without `caFile` is skipped with `this psql cannot use the system's CAs`: name the CA in `caFile`. This does not apply when an extra CA file is set: psql then reads the bundle of the extra CAs, which any psql can read.
- **Flag and label.** `ksproxy start --pg a,b`. Label `pg`.
- **Tunnel.** `tunnel` is allowed. `psql` connects to `127.0.0.1` and a loopback port of `start` (`PGHOSTADDR`), while `--host` stays the real name, so `"tls": "verify"` still checks the certificate against it. See [TUNNELS.md](../TUNNELS.md#what-each-kind-does).
- **Port forward.** `portforward` takes the place of `host`, `port` and `tunnel`: the host and port come from the `to` of the port forward. See [TUNNELS.md](../TUNNELS.md#the-portforwards-section).
- **Tool.** `postgres_query { target, query, timeout_seconds? }`.
- **Words and rules.** One statement is turned into words: an unquoted word is made lower case, a quoted string (`'...'`) or a quoted name (`"..."`) is one word as written, and each punctuation mark (`( ) , . = < > + - * /` and the others the reader knows) is a word of its own. One `;` at the very end is dropped. A rule is read the same way, where `*` is one value, `\*` is the SQL star, and `...` is the rest. Rules:
  - `select \* from orders where id = *` allows `select * from orders where id = 42` and `... where id = 'a1'`, and `... where id = -1`, and refuses `select password from orders where id = 42`, because only the star may stand where `\*` is, `... where id = id`, because a name is not a value, and `select * from orders where id = 1 or 1 = 1`, because the statement has more words.
  - `select count(\*) from orders` allows `select count(*) from orders` and refuses `select count(*) from orders where x = 1`. A table name is written into the rule: a `*` after `from` can never match, and `ksproxy start` and `ksproxy check` warn: `allow[N]: "*" after FROM, JOIN, INTO, UPDATE, TABLE or DESCRIBE matches one value, never a name, so this rule can never match; write the name, or use a regex(...) rule`. Use a `regex(...)` rule to allow several tables, such as `regex(select count\(\*\) from (orders|customers))`.
  - `select ...` allows any statement that starts with `select`. A fixed refusal or the read-only rule can still refuse it: `...` names none of the words it takes.
  - `regex(select (id|name) from users)` allows `select id from users` and `select name from users`. The pattern sees the lower-case words joined by single spaces, and a quoted string is one word as written.
  - A bare `*` right after `select` or `(` in a rule means one value, not the SQL star. `ksproxy start` and `ksproxy check` warn: `allow[N]: "*" matches one value here (a number or a quoted string); write \* for the SQL star`.
- **What one `*` matches.** One value of the statement, never a name. A value is exactly one of: a number, which is an optional `-` or `+`, digits, and an optional `.` with digits (`42`, `-1`, `+7`, `1.5`, `-0.25`; the reader splits `-1` and `1.5` into several words, and the `*` takes them all); or one string in single quotes (`'a1'`, `'it''s'`, with any text inside). Nothing else is a value: a name or a keyword (`id`, `null`, `true`, `all`, `default`, `current_user`), a word in double quotes or backticks, a punctuation mark, anything in brackets (`(select 1)`, `f(x)`), and a word that starts with a digit but is not only digits (`1e5`, `0x1F`, `1_000`). So `select \* from orders where id = *` refuses `... where id = id`, `... where id = null`, `... where id = 1 or 1 = 1` and `... limit all`. A sign is part of a number only at the start of the statement or after a punctuation mark that is not a closing bracket (`= -1`, `(-1`, `, -1`, `* -1`); after a name, a value, a string or `)` it is the minus sign, so the rule `select a *` refuses `select a - 1`. Where the words after a `*` could also be read as part of a number, the `*` takes the longest number and does not try a shorter one, so it never allows more than the rule says: `where a = * - 1` allows `where a = 5 - 1` and `where a = 5-1`, and `limit * . *` allows nothing, as `1.5` is one value. Write a name into the rule, or use a `regex(...)` rule.
- **A regex rule can match more than you mean.** Inside `regex(...)`, `.*` and `.+` also match spaces and quotes, so `regex(select \* from orders where name = '.*')` also allows `select * from orders where name = 'a' or name <> 'b'`. A negated class such as `[^ ]+` does the same when it does not leave out the quote. `ksproxy start` and `ksproxy check` warn when a regex rule repeats with no upper bound (`*`, `+`, `{n,}`) a part that can match a quote, or a space and other characters (`.`, `\S`, `\W`, `\D`, a class such as `[\s\S]` or `[a-z ]`, or a group that holds one, as in `(.)*` or `(?:.|x)+`), or holds a `[^...]` class without `'`. The check is simple and does not see everything: a repeat with a large upper bound (`.{0,1000}`) or a character written as a code (`\x27`) gives no warning. For one quoted string, write `'[^']*'`: `regex(select \* from orders where name = '[^']*')` allows `... where name = 'a b'` and refuses the statement above.
- **Fixed refusals** (the reader first, then the block list of [Block rules](#block-rules), then, for each rule that matches, the kind's list and the read-only rule; none of them is reviewed). The reader refuses whatever the rules say. Each item of the kind's list is passed by a rule that writes out every word that the item tests, at the place where the statement has it: a word of the rule other than `*` and `...` took it, or for a `regex(...)` rule, the pattern writes the word and needs it there. A word that `*` or `...` took, or a part of a pattern that is not written out, names nothing, so a statement that only such rules match is refused as before. The words are compared as the rules compare them: an unquoted word in lower case, a quoted word as written. A regex rule sees the words joined by single spaces, so it names a function when it writes the name as a word of its own: `regex(select pg_sleep \( \d+ \))` names `pg_sleep`, and `regex(select .*)` names only `select`. When no rule allows the statement, the refusal of the first rule that matched is given; when no rule matched at all, the first item of the list, or the read-only rule, refuses it as before, else it is not on the allowlist:
  - the reader: a second statement, a comment (`--` or `/* */`), a backslash outside or inside a quoted string (with `standard_conforming_strings` off, the server would read a backslash in a string as an escape), `$` outside a quoted string (dollar quoting included), an escape string `E'...'` or `U&'...'`, any prefixed string, a number that touches a word (below), an unterminated quote, a control character, a character outside the SQL set, an empty statement, and a statement longer than 16384 bytes;
    - **A number that touches a word** is refused with `a number that touches a word is not allowed (1union): write a space after the number, or, when it is a name, quote it with "..."` (`number touches a word` in the log). PostgreSQL before 15, and servers built on it, end the number and read the word as a keyword, also after a `.` or an exponent. Write a space: `select 1 union select 2`. A name that starts with a digit needs quotes, as in PostgreSQL itself, and so does an import id of QuestDB (`copy '55ca24e5ba328050' cancel`). Whole numbers (`1.5e-3`, `0x1F`, `1_000`), one letter alone after a number (`sample by 1h` of QuestDB) and digits with `_` after them pass. A rule with such a number or name is an inventory error with the same text, after `allow[N]: ` or `block[N]: `; a `regex(...)` rule gets no error: one that writes such a name without quotes matches only when the pattern also lets the quotes through. A block rule of that kind gets a [warning](#block-rules);
  - `COPY` with `PROGRAM`, with a quoted file name after `FROM` or `TO`, or, outside brackets, with anything after `FROM` or `TO` but `STDIN` or `STDOUT` (CrateDB: `copy t to directory '/x'`, or a URI written as an expression or an array); and `COPY` with `CANCEL` or a quoted job id, which cancels an import on QuestDB (it tests `copy` with `program`, or `copy` with `from` or `to` and the word after it: `copy orders to '/tmp/x'` passes it, `copy orders to *` does not);
  - `DO`, `LOAD`, `LISTEN`, `NOTIFY`, `UNLISTEN`, `CHECKPOINT` and `IMPORT`, and `KILL` (CrateDB), `CANCEL`, `BACKUP` and `SNAPSHOT` (QuestDB), and `ADD` and `REMOVE` (a user of a group) and `ASSUME` and `EXIT` (a service account) of QuestDB Enterprise as the first word (it tests the first word: `listen orders` passes it);
  - `CREATE`, `ALTER` or `DROP` (the verb and the word of the object: `create extension ...` passes `create extension dblink`, `create ...` does not) of an extension, language, function, procedure, routine, aggregate, role, user, group, database, tablespace, server, subscription, publication, event, foreign object, operator, cast, conversion, transform, access method or system setting, and of a service account of QuestDB Enterprise (the verb, then `service account`: `create table service (account int)` passes);
  - `SET` or `RESET` of the role, the authorization, the session authorization, the read-only settings or the transaction, and `SET GLOBAL` or `RESET GLOBAL` (CrateDB), also when the name is quoted (`set "role" = x`) (the verb and each such word: `set role appuser` passes it);
  - transaction and cursor control as the first word: `BEGIN`, `START`, `COMMIT`, `END`, `ROLLBACK`, `ABORT`, `SAVEPOINT`, `RELEASE`, `PREPARE`, `EXECUTE`, `DEALLOCATE`, `DECLARE`, `FETCH`, `MOVE`, `CLOSE`, `LOCK`. A rule can name one, but each statement still runs in a transaction of its own, so a `BEGIN` ends with the call;
  - a call of `pg_stat_file`, `lo_import`, `lo_export`, `lo_unlink`, `pg_terminate_backend`, `pg_cancel_backend`, `pg_reload_conf`, `pg_rotate_logfile`, `pg_execute_server_program`, `pg_logdir_ls`, `pg_promote`, `pg_switch_wal`, `pg_create_restore_point`, `pg_backup_start`, `pg_backup_stop`, `pg_start_backup`, `pg_stop_backup`, `pg_log_backend_memory_contexts`, `set_config`, `query_to_xml`, `query_to_xmlschema`, `query_to_xml_and_xmlschema`, `cursor_to_xml`, `cursor_to_xmlschema`, `ts_stat`, `ts_rewrite`, `pg_notify`, `connectby`, `xpath_table`, `schedule`, `schedule_in_database`, `unschedule` or `alter_job`, or of a function whose name starts with `pg_read_`, `pg_ls_`, `pg_file_`, `dblink`, `pg_background_` or `crosstab`, or of any function of the schema `cron` (`cron.schedule`). A function name is compared with and without its schema, so `pg_catalog.pg_read_file(...)` is refused too. Each call is an item of its own, which tests the name of the function, and its schema too when only the name with its schema is on the list (`cron.anything`);
  - a call of `pg_sleep`, `pg_sleep_for` or `pg_sleep_until`, or of a function whose name starts with `pg_advisory_` or `pg_try_advisory_` (the name: `select pg_sleep(*)` passes `select pg_sleep(1)`, `select ...` does not);
  - on a read-only target (this is the field `readOnly`, which a rule does not open: the refusal says `set "readOnly": false on the target`, and a word rule that only such statements match gets the warning `allow[N]: this rule never allows anything: set "readOnly": false on the target` at `ksproxy start` and `ksproxy check`): a first word `INSERT`, `UPDATE`, `DELETE`, `MERGE`, `TRUNCATE`, `CREATE`, `ALTER`, `DROP`, `GRANT`, `REVOKE`, `COMMENT`, `REFRESH`, `REINDEX`, `CLUSTER`, `CALL`, `REPLACE`, `RENAME`, `VACUUM`, `ANALYZE`, `REASSIGN`, `SECURITY`, `OPTIMIZE`, `REPAIR`, `CHECKSUM`, `CACHE` or `LOAD`, and `RESTORE` or `DENY` (CrateDB); `INTO` followed by a name, as in `SELECT ... INTO new_table`, which makes a table; and a statement that starts with `WITH`, `EXPLAIN` or `COPY` (in `mysql` also `DESC` or `DESCRIBE`) and holds `INSERT`, `UPDATE`, `DELETE`, `MERGE` or `CREATE`, or `REPLACE` not followed by a bracket (`REPLACE(` is the function). `VACUUM` and `ANALYZE` are refused here because a read-only transaction does not stop them. A call of `nextval` or `setval`, also with a schema, quoted or with a space before the bracket, is refused too (PostgreSQL's read-only transaction stops it as well); `currval` and `lastval` only read and pass.
- **Never reviewed.** Every refusal above.
- **What you take on.** The things of the list act on the database server, not on this machine: a rule that names `copy ... program`, `pg_read_file` or `create extension` lets the agent do that on the server with the rights of the database user. `copy orders to program *` lets the agent choose the program that the server runs. psql runs no command of this machine for them.
- **Installed on the machine.** `psql`, found on the `PATH` of `ksproxy start`; psql 16 or later for a `verify` target without `caFile`; psql 17 or later for CrateDB and QuestDB, since an older psql reads a result through a cursor, which QuestDB refuses and CrateDB reads whole. `ksproxy doctor` says so on such a server when the psql here is older. The environment variable `KSPROXY_PSQL` may name another program.
- **Limits.** `psql` is started without a shell, in an empty private folder, with `--no-psqlrc`, `ON_ERROR_STOP=1`, `FETCH_COUNT=1000` (it reads 1000 rows at a time instead of holding the whole result) and the statement as one argument. The password is only in the program's environment, with `PGSSLMODE` and `PGSSLROOTCERT` (see "TLS"); no other `PG...` variable of the environment of `ksproxy start` reaches psql. The connection asks for `standard_conforming_strings=on` and, unless `readOnly` is `false`, `default_transaction_read_only=on`. It does not ask for `statement_timeout`, because PgBouncer refuses that startup setting and with it every call; only when the target opened on QuestDB, which takes the time limit only as a startup setting, does it ask for it too, with the same value as below. PgBouncer before 1.20 refuses the startup settings as a whole, and later versions each setting that they do not track: when the question at open, or the check of `doctor`, fails with `unsupported startup parameter`, it is asked once more without them, and every call of the target goes without them until the next open or `ksproxy reconnect`; no other error does this. A connection pooler can also drop the startup settings without an error, so psql sets them, and the time limit, inside the session: with `--single-transaction`, every `--command` runs in one transaction, first `SET TRANSACTION READ ONLY` (unless `readOnly` is `false`), then `SET LOCAL statement_timeout = <ms>`, the call's time limit less 1 second, or half of it when that is more (a call of 1 second gets 500 ms; never 0, which means no limit), so that the server usually stops a slow statement first and says why, and `SET LOCAL standard_conforming_strings = on`, and the agent's statement last. The connection time limit is 10 seconds. There is no row limit; when one stream grows past the output limit (256 KiB by default) plus a fixed margin of 32 KiB the program is stopped, and the reply shows each stream up to the output limit. A password inside a json, jsonb or array value of a row is also hidden as JSON writes it (a quote and a backslash escaped).
- **Every statement runs inside a transaction.** A statement that cannot run inside a transaction, such as `VACUUM`, `CREATE DATABASE` or `CREATE INDEX CONCURRENTLY`, is therefore not possible through this kind: it fails with an error from the server, also when a rule allows it. `--single-transaction` stays for every call.

### A connection string and a user name from variables

The inventory can hold no login at all. The user name, the password or the whole connection string comes from a variable, and a variable can come from a command of your password manager (see [SECRETS.md](../SECRETS.md#a-secret-from-a-command)). The three ways to write it:

```json
{ "name": "shop-db", "uriEnv": "SHOP_DB_URI", "allow": ["select count(\\*) from orders"] }
```

```json
{
  "name": "crm-db",
  "host": "db1.example.test",
  "database": "crm",
  "userEnv": "CRM_DB_USER",
  "passwordEnv": "CRM_DB_PASSWORD",
  "allow": ["select count(\\*) from orders"]
}
```

```json
{
  "name": "erp-db",
  "uriEnv": "ERP_DB_URL",
  "userEnv": "ERP_DB_USER",
  "passwordEnv": "ERP_DB_PASSWORD",
  "allow": ["select count(\\*) from orders"]
}
```

The first holds everything in one string. The second keeps the address in the file and the login in two variables. The third is for a string with no login in it, such as a `jdbc:` one. `ksproxy check` and `start` refuse the entry when:

- it has `uriEnv` and `host` (`give uriEnv or host, not both`): the string names the server, so `host` and `port` are not written next to it;
- it has `user` and `userEnv` (`give user or userEnv, not both`), or neither with `host`;
- it has `user` or `userEnv` next to `uriEnv` and no `passwordEnv`, because the password in a string belongs to the user in the string;
- one variable stands in two of `uriEnv`, `userEnv` and `passwordEnv`, since the password would then be shown as the user name;
- the name in `userEnv` has `PASS`, `PASSWORD`, `PWD`, `SECRET` or `TOKEN` as one of its parts between `_` (`userEnv: SHOP_DB_PASSWORD is named like a password; a password belongs in passwordEnv, and userEnv names the variable of the user name`), so that a password swapped into `userEnv` never goes to `psql` as the user name.

With `uriEnv`, `database` may be left out: the string names it. A part that the entry writes wins over the string's own part, but the string's own part is checked all the same. ksproxy cannot read a string before the secret is read, so the rest is checked when the target opens, and a string that is wrong skips the target. The texts name the variable and never a part of the string, for example `SHOP_DB_URI names no user; the target needs "user" or "userEnv", and "passwordEnv"`, `SHOP_DB_URI holds no password; add "passwordEnv" to the target`, `SHOP_DB_URI names no database; add "database" to the target` and `SHOP_DB_URI cannot be read as a connection string; write @ : / ? # % & and + in a user name or password as %40 %3A %2F %3F %23 %25 %26 %2B`. A password that is empty counts as none: without a password `psql` would look in your `~/.pgpass`, and a string that names another server could get a password that was never meant for it.

- **The forms that are read.** `postgres://` and `postgresql://` (Heroku, Neon, Supabase, Render, DigitalOcean, Aiven, Prisma, Rails, Django and others); `postgresql+psycopg2://` and the other drivers `psycopg`, `psycopg2`, `asyncpg` and `pg8000` after a `+` (any other word after a `+` is refused); `jdbc:postgresql://`, where the user and the password may stand in `?user=` and `&password=` (a login in both places is refused, and in any other string these two options are refused). The server is a name and an optional port, 1 to 65535. The user, password and database are decoded from `%40`-style escapes; a user with a dot (`postgres.abcdef`) is fine.
- **The forms that are refused.** Several servers (`SHOP_DB_URI names several servers; ksproxy connects to one`), a socket file, an IPv6 address (as a written `host`), a raw `@`, `/`, `?`, `#` or a bare `%` in a user name or password, a control character, a space at either end, and a string over 8 KiB. Nothing is guessed: write the signs as escapes. The forms that are left for later are the `host=... dbname=...` form, the `.NET` form (`Server=...;User ID=...`), a Go form (`user:pass@tcp(...)`) and JSON; they give `SHOP_DB_URI holds a connection string in a form that ksproxy does not read; use a URL, or "host" with "userEnv" and "passwordEnv"`.
- **Every part is checked** with the check of the field that is written: the host and port as `host` and `port`, the user and the database as `user` and `database`. So a database of a string such as `x host=evil` never reaches `psql --dbname`.
- **Options after the `?`.** An option that would change the server, the login or the database (`host`, `hostaddr`, `port`, `user`, `password`, `dbname`, `service`, `passfile`, `options` and others) is refused: `SHOP_DB_URI sets the option host, which ksproxy does not take from a string`. The TLS options, `channel_binding`, `require_auth` and `gssencmode=require` follow below. Every other option is not used, for example `schema`, `connection_limit`, `application_name`, `connect_timeout`, `sslsni`, `sslcompression` and `gsslib`. `start` shows a note that names the ones it knows and counts the rest, such as `SHOP_DB_URI: not used: schema, connection_limit and 1 more`. A name it does not know is never printed, because in a broken string it could be a piece of the password.
- **TLS.** `tls` of the entry stays the only switch. A string never raises TLS by itself, since the `OPENING` line and the warnings are made before a secret is read. When the TLS options of the string (every option whose name holds `ssl`, `tls`, `cert`, `keystore` or `truststore`, such as `verifyServerCertificate`, and the key store and trust store options of the `jdbc:` drivers; but not `sslsni`, `sslcompression` and `gsslib`, which ask for no TLS) ask for more than the entry gives, and the entry does not name `tls`, the target is skipped with the way out, such as `SHOP_DB_URI asks for TLS; set "tls": "require" on the target, or name "tls" yourself to accept less`. `sslmode=require` and the other yes values ask for `require`; `verify-ca`, `verify-full`, `ssl=true` (or `tls=true`) in any string, and `sslrootcert=system` ask for `verify`: drivers differ in what `ssl=true` does, and ksproxy takes the stricter reading, so that it never checks less than the program the string was written for; a certificate file in `sslrootcert` asks for `verify` and a `caFile`. `disable`, `allow`, `prefer` and no option ask for nothing. A value that ksproxy cannot read, or a client certificate (`sslcert`, `sslkey`), is refused: `SHOP_DB_URI sets a TLS option that ksproxy cannot read; name "tls" on the target`. An entry that names `tls` wins, also with less than the string asks for: you wrote it on purpose, and the TLS options of the string are then not used. A `caFile` of the entry without `tls` is `verify` already.
- **`channel_binding=require`** (Neon adds it to each string) is kept: `psql` gets `PGCHANNELBINDING=require`, which only makes the login stricter, also through a tunnel. A proxy that replaces certificates (`extraCaFiles`) makes the login fail, as it should. `prefer` and `disable` are not used, and any other value is refused. **A `psql` before version 13 ignores `PGCHANNELBINDING` without a word**, so with such a client the login is not stricter; check `psql --version` when you rely on it.
- **`require_auth`** is kept when it lists only methods that ksproxy knows: `password`, `md5`, `gss`, `sspi`, `scram-sha-256` and `none`, comma-separated, each once, with a `!` in front of all of them or of none (`require_auth=scram-sha-256`, `require_auth=!password,!md5`). `psql` then gets `PGREQUIREAUTH` with that list, which only makes the login stricter: `psql` refuses a server that asks for another method, so the password is never sent in a way the string did not allow. An empty value is not used. Any other value, another letter case, or the option twice is refused: `SHOP_DB_URI sets the option require_auth to a value that ksproxy does not know; list password, md5, gss, sspi, scram-sha-256 or none, each once, with a "!" in front of all of them or of none`. **A `psql` before version 16 ignores `PGREQUIREAUTH` without a word**, as an old one ignores `PGCHANNELBINDING`.
- **`gssencmode=require`** is refused, in any letter case: `SHOP_DB_URI sets the option gssencmode to require, which ksproxy does not take from a string; for an encrypted connection set "tls" on the target`. ksproxy does not pass `gssencmode` on, so without the refusal `psql` could connect without the encryption that the string asks for. `prefer`, `disable` and the other values are not used.
- **What is hidden.** The whole string, the password as written and decoded, and the forms of both that the client may print are hidden in every answer. So are the values of the options that hold another secret, at any length, as written and decoded: `sslpassword`, `trustCertificateKeyStorePassword`, `clientCertificateKeyStorePassword`, `keyStorePassword`, `trustStorePassword` and `password1` to `password3`, in any letter case and with `_` or `-` in the name, and with a raw `+` also read as a space. None of them is used, and only its name may appear in the note `not used`. `passwordCharacterEncoding` holds no secret and is not hidden. The user name from `userEnv` or from a string is not hidden on `postgres`, so that a user `shop` does not turn `shop_orders` into `[hidden]_orders`; `ksproxy doctor` still hides it on your screen. The host, port, user and database of a string are never written to `session.json`, the audit log, the `OPENING` line, `AGENT.md` or `list_targets`, which name the variable only (`connection string from SHOP_DB_URI`). A message of `psql` itself may still name them to the agent, as it does for a written address.
- **At a reconnect** the command of the variable runs again, so a new string can name another server. `ksproxy reconnect` then says `now connects to another server (SHOP_DB_URI changed)` after the kind and the name, and never names the server.
- **Tunnel.** The route goes to the host of the string. The string is read when the target opens, so a string that does not make a connection skips the target before a tunnel is made. With a `portforward`, the server of the string must be the `to` of the port forward. See [TUNNELS.md](../TUNNELS.md#what-each-kind-does).

**Mind that** whoever controls the string chooses the server that gets the password of `passwordEnv`: a string that names another host sends the password there. Take the string from a place that only you write to. A `userEnv` named like a password is refused (see above). If you still swap `userEnv` and `passwordEnv` by mistake, with names that do not show it, the password goes to `psql` as the user name, on its command line and in its error, and the error is not hidden. See [SECURITY.md](../../SECURITY.md).

## Block rules

`block` is a list of rules, written like the rules of `allow`. A statement that one of them matches is refused, whatever `allow` holds, also on a target with `review`: it is never sent to the reviewer. Without `block`, or with `[]`, every statement is decided as before. What is the same for every kind is in [RULES.md](../RULES.md#block-rules).

```json
{
  "name": "shop-db-rw",
  "host": "db.example.com",
  "database": "shop",
  "user": "agent_rw",
  "passwordEnv": "SHOP_DB_RW_PASSWORD",
  "readOnly": false,
  "allow": ["select ...", "update orders set status = * where id = *"],
  "block": ["select \\* ...", "regex(.*password.*)"]
}
```

Here `ksproxy check pg shop-db-rw "select * from orders"` is refused with `blocked for this target by the rule block[0]: select \* ...`, and `ksproxy check pg shop-db-rw "select id, password from customers"` with the rule `block[1]`, while `select id from orders` is allowed by `select ...`.

- **What a block rule sees.** The same words as an `allow` rule, matched the same way: the statement as the reader reads it, with an unquoted word in lower case, a quoted string or name as one word as written, and each punctuation mark as a word of its own. In a word rule, `*` is one value, `\*` the SQL star and `...` the rest. A `regex(...)` rule sees the words joined by single spaces; there `.` also matches a line break. A block rule names nothing: it only refuses.
- **When.** The reader comes first: a statement that it refuses, such as one with a comment or a second statement, gets the text of the reader. Then the block list. Then the fixed refusals, read-only and the rules, as without the list. So a blocked statement gets `blocked for this target by the rule block[N]: RULE`, with the short reason `blocked`, in a call of a session and in `ksproxy check` alike, and the client does not run.
- **Errors.** A word rule that the reader refuses, such as one with a comment, a backslash or a `$`, is an inventory error, `block[N]: ` and the text of the reader, as for an `allow` rule: such a rule could never match.
- **Warnings.** `ksproxy start` and `ksproxy check` warn for a block word rule with a bare `*` right after `select` or `(` (`block[N]: "*" matches one value here (a number or a quoted string); write \* for the SQL star`) or a `*` where only a name can stand (`block[N]: "*" after FROM, JOIN, INTO, UPDATE, TABLE or DESCRIBE matches one value, never a name, so this rule can never match; write the name, or use a regex(...) rule`). They also warn for a slow pattern, and for an `allow` rule that a block rule makes useless, only when that is sure: for two rules with the same text, or for two word rules where the block rule has the same words as the `allow` rule (in lower case, with any white space), or its first words and then `...`. A `*` of a block rule takes only a value, so it counts only where the `allow` rule has a `*` too; the block rule `select *` blocks `select 1`, but the `allow` rule `select 1` gets no such warning from it.
- **The warning for capitals.** A `regex(...)` block rule with a capital letter gets `block[N]: the statement is matched in lower case outside quotes, so the capital letters of this pattern match only inside a quoted text; write the words in lower case`. The reader makes every word outside quotes lower case, and a pattern is matched with the letter case it writes, so `regex(DELETE FROM orders.*)` blocks nothing: `DELETE FROM orders` is read as `delete from orders`. It is a warning, not an error, because a capital can still match a quoted text, such as `'SECRET'`. A capital counts when the pattern writes it as a letter (`D`, `\x44`, an escaped letter such as `\P` or `\A`, which a pattern without flags matches as that letter), or in a class that holds it and not its small letter (`[A-Z]`, not `[A-Za-z]`). It does not count in a quoted part that the pattern writes (from `'` or `"` to the next one, ended by `|` too), in a group that turns off the letter case such as `(?i:...)`, in a class that starts with `^`, and in `\S`, `\W`, `\D` and `\B`, which are not letters. The check may warn for a pattern that is right, and it may miss a capital that never matches: for example a letter written as an octal code, such as `\101`, or a capital after a quote that the pattern writes inside a look-ahead or a look-behind, or in a group taken `{0}` times, such as `regex((?!')DELETE .*)`, which the check reads as the start of a quoted part.
- **The warning for a name that starts with a digit.** The reader takes a name such as `2fa_codes` only in quotes, so a `regex(...)` block rule that writes it without them gets `block[N]: this pattern writes a name that starts with digits and then letters, which a statement can hold only in quotes; write the quotes, or a class that holds them, right beside the name; with ".*" on both sides it needs no change`. `regex(select .* from 2fa_codes.*)` does not see a `select` from that table. Write `"2fa_codes"` with its quotes, or `"?` on both sides of it. It is a warning, not an error, and it also comes for `regex(.*2fa_codes.*)`, which sees the name in quotes and needs no change. Digits in a class or a count (`[0-9a-f]`, `\d`, `{2}`), in a quoted part that the pattern writes (from `'` or `"` to the next one), a whole number (`0xff`, `1h`), digits with `_` after them (`2024_sales`), and digits right after a letter or a class get none. The check looks at what stands before the name, not after it.
- **A long statement.** A `regex(...)` block rule blocks every statement whose words, joined by single spaces, are longer than 1000 characters, because a pattern is not tried on a longer one (see [RULES.md](../RULES.md#block-rules)). A statement may be up to 16384 bytes, so one `regex(...)` block rule refuses every long `insert`. A word rule is tried on a statement of any length.
- **Fields.** `readOnly` and the read-only transaction are not changed: a blocked statement is refused before them, and any other statement is decided as without the list.

### What a block rule does not see

A block rule is a list of words, so it is only as strong as `allow` is narrow. It matches the words of the statement as written, and SQL has many ways to write the same thing. With a wide `allow`, the same thing can often be done in a form that the block rule does not see. The forms below are examples, not every form; each is pinned by a test:

- **An optional or extra word, and a list of names.** `delete from orders ...` does not block `delete from only orders`. `truncate orders ...` does not block `truncate table orders`, and `truncate table orders ...` does not block `truncate orders`. `drop table orders ...` does not block `drop table if exists orders`, nor `drop table customers, orders`.
- **A statement inside another.** `delete ...` does not block `with x as (delete from orders returning id) select * from x`, nor `explain analyze delete from orders`, which runs the delete, nor `merge into orders using x on true when matched then delete`, nor `copy (delete from orders returning id) to stdout`, nor `create table x as with d as (delete from orders returning *) select * from d`. A function that changes data, such as `select archive_orders()`, is not seen either. To block a word wherever it stands among the words, write `regex(.*delete.*)`; that also blocks a word that holds it, such as `deleted_at`, and a string such as `'delete'`. For the word alone, write `regex((.* )?delete( .*)?)`.
- **A quoted name against a bare one.** `"orders"` is one word with its quotes, so `drop table orders` does not block `drop table "orders"`. Write both forms, or a `regex(...)` rule such as `regex(drop table "?orders"?)`.
- **A name with its schema.** `public.orders` is three words, `public`, `.` and `orders`, so `delete from orders ...` does not block `delete from public.orders`. `regex(delete from (\S+ \. )?orders( .*)?)` blocks both (in the file, each backslash is written twice).
- **The letter case of a name.** A bare name is in lower case in the rule and in the statement, so `delete from orders ...` blocks `DELETE FROM Orders`. A quoted name keeps its case: `"Orders"` is another word than `orders` and `"orders"`. A `regex(...)` rule sees the words in lower case, so a pattern with capitals, such as `regex(.*ORDERS.*)`, never matches a bare word, and `ksproxy start` and `ksproxy check` warn for it.
- **A comment and white space.** A statement with a comment is refused by the reader before any rule, so it never runs. White space between words is not part of the words: `delete   from` on two lines with `orders` is the same as `delete from orders`, for a word rule and for a `regex(...)` rule.
- **`*` and what it does not take.** `*` is one value: a number such as `42`, `-1` or `1.5`, or one string in single quotes. It never takes a name, a keyword such as `null`, anything in brackets, or a word such as `0x1f`. So `delete from orders where id = *` blocks `... where id = 5` and `... where id = -1`, but not `... where id = id`, `... where id = (1)` or `... where id = 1 or 1 = 1`, nor the other ways to write a number: `... where id = '1'::int`, `.5`, `1.`, `-(1)` and `1e0`. SQL has no flags; to block whatever follows, end the rule with `...`, as in `delete from orders where id = ...`.
- **Inside a quoted word.** A quoted string is one word and may hold spaces and line breaks. A word rule must write the same string; `regex(.*drop table.*)` also sees `'drop table'` inside a string. Inside quotes the letter case is as written, so `regex(.*secret.*)` does not see `'SECRET'`. A `.` of a pattern is one UTF-16 unit, so a character outside the first plane of Unicode, such as an emoji, takes two: `regex(select '.')` does not see `select '😀'`. The reader gives no empty word, and no word with a space at its start or end outside quotes.
- **What the words do not hold.** The schema that `search_path` picks for a bare name, what a view, a trigger, a rule or a function does on the server, and the rights of the database user. Only those rights stop what a statement does there.

To keep a table safe, block it by a `regex(...)` rule in lower case that looks for its name anywhere: `regex(.*orders.*)` blocks each example above that names `orders`. It also blocks more: every read of the table (`select * from orders`), a name that holds the word (`orders_archive`) and a string (`'orders'`). It does not see a function, a view or a trigger that reaches the table without naming it. And `block` is a second guard: the main guards are `readOnly` and a narrow `allow`, with the rights of the database user under them.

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
