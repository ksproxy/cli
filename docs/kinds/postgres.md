# The postgres kind

Let the agent run one SQL statement at a time on a PostgreSQL database, through `psql`. The agent uses the `postgres_query` tool. The word for `ksproxy check` is `pg`. The text that postgres shares with mysql and sqlite is in [SQL-KINDS.md](../SQL-KINDS.md). Shared fields and rule tokens: [RULES.md](../RULES.md#rule-tokens), [SERVICES.md](../SERVICES.md#what-every-service-kind-has-in-common). What these kinds do not protect against: [SERVICES.md](../SERVICES.md#what-these-kinds-do-not-protect-against).

**Contents**

- [In short](#in-short)
- [Set it up](#set-it-up)
- [The fields](#the-fields)
- [TLS](#tls)
- [The question when the target opens](#the-question-when-the-target-opens)
- [How a statement arrives](#how-a-statement-arrives)
- [The psql client and its limits](#the-psql-client-and-its-limits)
- [A connection string and a user name from variables](#a-connection-string-and-a-user-name-from-variables)
- [Block rules](#block-rules)
- [Examples](#examples)

## In short

- **One statement per call.** ksproxy cuts it into words ([how](../SQL-KINDS.md#how-a-statement-becomes-words)), matches them against `allow`, and refuses what no rule allows.
- **Read-only by default.** Each statement runs in a read-only transaction unless you write `"readOnly": false`.
- **Fixed refusals.** Some statements are refused whatever the rules say ([the list](#the-fixed-refusals-of-postgres)), and never reviewed.
- **Rules match words, not meaning.** The rights of the database user are the real boundary.

> [!WARNING]
> Use a database user that can only read what the agent needs. A rule such as `select ...` is wide, and the rights of the user are what stops a change.

## Set it up

1. Add the database under `postgres` in `~/.config/ksproxy/inventory.json`:

   ```json
   {
     "targets": {
       "postgres": [
         {
           "name": "shop-db",
           "host": "db.example.com",
           "database": "shop",
           "credentials": { "user": "agent_ro", "password": { "from": "secret", "key": "SHOP_DB_PASSWORD" } },
           "tls": "verify",
           "allow": ["select count(\\*) from orders"]
         }
       ]
     }
   }
   ```

2. Remember the password, hidden ([SECRETS.md](../SECRETS.md#set-it-up)): `ksproxy secrets set SHOP_DB_PASSWORD`
3. Test a rule. Nothing is opened: `ksproxy check pg shop-db "select count(*) from orders"`
4. Check the connection: `ksproxy doctor --pg shop-db`
5. Open it: `ksproxy start --pg shop-db`

> [!TIP]
> Ready entries to copy: [Examples](#examples). With no login in the file at all, see [A connection string and a user name from variables](#a-connection-string-and-a-user-name-from-variables).

## The fields

| Field | Takes |
|---|---|
| `host` | Letters, digits, `.` and `-`, not starting with `-`. Not a Unix socket and not `::1`. |
| `port` | Optional. Default 5432. |
| `database` | 1 to 63 letters, digits, `_`, `-` and `.`, not starting with `-`. |
| `credentials` | The login: the keys below. |
| `readOnly` | On unless you write `false`. |
| `tls`, `caFile` | [TLS](#tls). |
| `tunnel` | Optional. `psql` connects to `127.0.0.1` and a loopback port of `start` (`PGHOSTADDR`), while `--host` stays the real name, so `"tls": "verify"` still checks the certificate against it. See [TUNNELS.md](../TUNNELS.md#what-each-kind-does). |
| `portforward` | Takes the place of `host`, `port` and `tunnel`: the host and port come from the `to` of the port forward. See [TUNNELS.md](../PORTFORWARDS.md#in-short). |
| `allow` | A list of statements ([how a rule reads](../SQL-KINDS.md#how-a-statement-becomes-words)). |
| `block` | Rules that refuse: [Block rules](#block-rules). |

| Key of `credentials` | Takes |
|---|---|
| `user` | The user name as plain text (1 to 63 letters, digits, `_`, `-` and `.`, not starting with `-`), or a source. |
| `password` | A source: the password. |
| `uri` | A source: the whole connection string ([below](#a-connection-string-and-a-user-name-from-variables)). |

- **Sources.** A source is `{ "from": "secret", "key": "NAME" }`, or `env`, `file` or `bash`: [the four sources](../SECRETS.md#the-four-sources).
- **Old fields.** `user`, `passwordEnv`, `userEnv` and `uriEnv` still work, with a warning, until 1.0: [The old fields](../SECRETS.md#the-old-fields).
- **Tunnel login.** The ssh password and key of a `tunnel` go in `tunnel.credentials` ([SECRETS.md](../SECRETS.md#the-keys-of-each-kind)).
- **Flag and label.** `ksproxy start --pg a,b`. Label `pg`.
- **Tool.** `postgres_query { target, query, timeout_seconds? }`.

## TLS

`tls` is `verify`, `require` or `prefer`. Left out, it is `prefer`, or `verify` when the target names a `caFile`. TLS is your choice and is never required.

| `tls` | What it does | `psql` gets |
|---|---|---|
| `verify` | TLS is required, and the server's certificate must be signed by a trusted CA and name the host. | `PGSSLMODE=verify-full` and `PGSSLROOTCERT` set to `caFile`, or to `system` for the CAs of this system |
| `require` | TLS is required, and the certificate is not checked. | `PGSSLMODE=require` |
| `prefer` | TLS when the server offers it, and no check of the certificate. It is the default. | `PGSSLMODE=prefer` |

> [!WARNING]
> With `require`, anyone who can stand between this machine and the server can still read the connection. With `prefer`, they can read it and change it. To check the certificate, write `"tls": "verify"`: it is one word away.

- **`caFile`.** The CA certificate that a `verify` target trusts instead of the CAs of this system: an absolute path, or one that starts with `~/`. With `require` or `prefer` it is an inventory error, since nothing checks the certificate there.
- **It must be readable** when the target opens, or the target is `SKIPPED`. It is not a secret: ksproxy prints it only in the line `"caFile" is not a file that can be read: "<path>"`, when the file cannot be read.
- **The CAs of this system need psql 16.** libpq knows `PGSSLROOTCERT=system` from version 16 (psql 16 and later). With an older psql, a `verify` target without `caFile` is skipped with `this psql cannot use the system's CAs`: name the CA in `caFile`.

> [!IMPORTANT]
> Local targets are refused access to the `caFile`, as to a kubeconfig, so that an agent cannot replace it.

<details>
<summary>The same, in full: extra CA files and the bundle</summary>

- **`verify`:** When an extra CA file is set and the target has no `caFile`, `PGSSLROOTCERT` is the bundle of the extra CAs instead (see [Trusting a proxy's CA](../SERVICES.md#trusting-a-proxys-ca)).
- **`prefer`:** TLS when the server offers it, and no check of the certificate, so anyone who can stand between this machine and the server can read the connection and change it. It is the default, and it is the behaviour before `tls` existed. psql gets `PGSSLMODE=prefer`. To check the certificate, write `"tls": "verify"`: it is one word away.
- **`require`:** TLS is required, and the certificate is not checked, so anyone who can stand between this machine and the server can still read the connection. psql gets `PGSSLMODE=require`.
- **The CAs of this system need psql 16.** This does not apply when an extra CA file is set: psql then reads the bundle of the extra CAs, which any psql can read.

</details>

## The question when the target opens

For every `tls` mode, `ksproxy start` and `ksproxy doctor` run `select version()` once, through the same client and settings as a call, with a time limit of 5 seconds. The answer names the server.

> [!WARNING]
> A read-only target on CrateDB or QuestDB gets the WARN line `this server does not hold read-only; use an account that can only read`. These servers take `SET TRANSACTION READ ONLY` and write all the same, so the fixed refusals below are the only guard there. Only you see this line, at `start` and `doctor`; the agent never does.

- **No answer.** When the question fails or the answer names no server, the target opens as before, without the line.
- **TLS failure.** For `verify` and `require` the same question is the TLS check. When TLS fails, the target is `SKIPPED` (`FAIL` in doctor) with one of these fixed reasons:
  - `the server's TLS certificate did not verify`
  - `the server does not offer TLS`
  - `this psql cannot use the system's CAs`
- **The way out** is a line just before the reason, such as `name the CA that signed it in "caFile", or set "tls" to "require" or "prefer" to skip the check`. It is never cut to the width of the terminal.
- **Other failures** without a tunnel (a wrong password, a server that is down) open the target as before, and the first call shows it. Through a `tunnel` they skip it (below). A check that runs into its time limit or is stopped is never read as a TLS failure.

<details>
<summary>The rare cases: the certificate reason, and a tunnel</summary>

- **The reason about the certificate** is given only for `verify`: with `require` nothing checks the certificate, so an error that names one, such as a client certificate that the server asks for, is not a TLS failure.
- **Through a `tunnel`,** the trial of the route runs `select 1` before the target opens: a `caFile` that cannot be read gives the same reason as without a tunnel, a TLS failure gives the same reasons and the same way-out line, and any other failed trial, such as a wrong password or a server that is down, skips the target at `start` (`FAIL` in doctor) with `the server did not answer through the tunnel: ...` (see [TUNNELS.md](../TUNNELS.md)).

</details>

## How a statement arrives

The agent sends one statement. ksproxy turns it into words and matches them against your rules: [how a statement becomes words](../SQL-KINDS.md#how-a-statement-becomes-words), [what a `*` matches](../SQL-KINDS.md#what-a-value-is), [regex rules](../SQL-KINDS.md#regex-rules), and [the order of the decisions](../SQL-KINDS.md#fixed-refusals).

- **Quotes in postgres.** A string is `'...'` and a name is `"..."`. Each is one word, as written.
- **A rule that names a function.** `regex(select pg_sleep \( \d+ \))` names `pg_sleep`; `regex(select .*)` names only `select`.

```json
{
  "name": "shop-db",
  "host": "db.example.com",
  "database": "shop",
  "credentials": { "user": "agent_ro", "password": { "from": "secret", "key": "SHOP_DB_PASSWORD" } },
  "allow": ["select \\* from orders where id = *", "select count(\\*) from orders", "show server_version", "select ..."]
}
```

- `select * from orders where id = 42` is allowed by the first rule, `show server_version` by the third.
- `select ...` allows any statement that starts with `select`, but a fixed refusal or the read-only rule can still refuse it: `...` names none of the words it takes.

### What the reader refuses

The reader refuses these whatever the rules say:

- a second statement, and a comment (`--` or `/* */`)
- a backslash, outside or inside a quoted string (with `standard_conforming_strings` off, the server would read a backslash in a string as an escape)
- `$` outside a quoted string (dollar quoting included), an escape string `E'...'` or `U&'...'`, and any prefixed string
- a number that touches a word (below), an unterminated quote, a control character, a character outside the SQL set, and an empty statement
- a statement longer than 16384 bytes

<details>
<summary>A number that touches a word</summary>

**A number that touches a word** is refused with `a number that touches a word is refused: "1union": write a space after the number, or, when it is a name, quote it with "..."` (`number touches a word` in the log). PostgreSQL before 15, and servers built on it, end the number and read the word as a keyword, also after a `.` or an exponent. Write a space: `select 1 union select 2`. A name that starts with a digit needs quotes, as in PostgreSQL itself, and so does an import id of QuestDB (`copy '55ca24e5ba328050' cancel`). Whole numbers (`1.5e-3`, `0x1F`, `1_000`), one letter alone after a number (`sample by 1h` of QuestDB) and digits with `_` after them pass. A rule with such a number or name is an inventory error with the same text, after `allow[N]: ` or `block[N]: `; a `regex(...)` rule gets no error: one that writes such a name without quotes matches only when the pattern also lets the quotes through. A block rule of that kind gets a [warning](../SQL-KINDS.md#block-rules).

</details>

### The fixed refusals of postgres

> [!IMPORTANT]
> These are refused when no rule of yours names them, and never reviewed. A rule that writes out every word the item tests lets one through ([how a rule names a word](../SQL-KINDS.md#fixed-refusals)). `*`, `...` and an unwritten part of a regex name nothing.

| Refused | What |
|---|---|
| `COPY` | With a program, a file or a job (an import of QuestDB). |
| First word | `DO`, `LOAD`, `LISTEN`, `NOTIFY` and other commands that run code or act on the server. |
| `CREATE`, `ALTER`, `DROP` | Of an extension, function, role, user, database, server and other objects that run code or hold rights. |
| `SET`, `RESET` | Of the role, the authorization, the read-only settings or the transaction. |
| Transaction and cursor control | `BEGIN`, `COMMIT`, `PREPARE`, `FETCH` and the rest, as the first word. |
| Functions | Those that read or write server files, run SQL given as text or act on the server, such as `pg_read_file`, `lo_import`, `dblink` and `cron.schedule`; and those that wait or lock, such as `pg_sleep` and `pg_advisory_`. |

<details>
<summary>The full lists, word for word</summary>

| Refused | What |
|---|---|
| `COPY` | With `PROGRAM`, with a quoted file name after `FROM` or `TO`, or, outside brackets, with anything after `FROM` or `TO` but `STDIN` or `STDOUT` (CrateDB: `copy t to directory '/x'`, or a URI written as an expression or an array). Also `COPY` with `CANCEL` or a quoted job id, which cancels an import on QuestDB. |
| First word | `DO`, `LOAD`, `LISTEN`, `NOTIFY`, `UNLISTEN`, `CHECKPOINT` and `IMPORT`; `KILL` (CrateDB); `CANCEL`, `BACKUP` and `SNAPSHOT` (QuestDB); `ADD` and `REMOVE` (a user of a group) and `ASSUME` and `EXIT` (a service account) of QuestDB Enterprise. |
| `CREATE`, `ALTER`, `DROP` | Of an extension, language, function, procedure, routine, aggregate, role, user, group, database, tablespace, server, subscription, publication, event, foreign object, operator, cast, conversion, transform, access method or system setting, and of a service account of QuestDB Enterprise. |
| `SET`, `RESET` | Of the role, the authorization, the session authorization, the read-only settings or the transaction, and `SET GLOBAL` or `RESET GLOBAL` (CrateDB), also when the name is quoted (`set "role" = x`). |
| Transaction and cursor control | As the first word: `BEGIN`, `START`, `COMMIT`, `END`, `ROLLBACK`, `ABORT`, `SAVEPOINT`, `RELEASE`, `PREPARE`, `EXECUTE`, `DEALLOCATE`, `DECLARE`, `FETCH`, `MOVE`, `CLOSE`, `LOCK`. |
| Functions that act on the server | A call of `pg_stat_file`, `lo_import`, `lo_export`, `lo_unlink`, `pg_terminate_backend`, `pg_cancel_backend`, `pg_reload_conf`, `pg_rotate_logfile`, `pg_execute_server_program`, `pg_logdir_ls`, `pg_promote`, `pg_switch_wal`, `pg_create_restore_point`, `pg_backup_start`, `pg_backup_stop`, `pg_start_backup`, `pg_stop_backup`, `pg_log_backend_memory_contexts`, `set_config`, `query_to_xml`, `query_to_xmlschema`, `query_to_xml_and_xmlschema`, `cursor_to_xml`, `cursor_to_xmlschema`, `ts_stat`, `ts_rewrite`, `pg_notify`, `connectby`, `xpath_table`, `schedule`, `schedule_in_database`, `unschedule` or `alter_job`, or of a function whose name starts with `pg_read_`, `pg_ls_`, `pg_file_`, `dblink`, `pg_background_` or `crosstab`, or of any function of the schema `cron` (`cron.schedule`). |
| Functions that wait | A call of `pg_sleep`, `pg_sleep_for` or `pg_sleep_until`, or of a function whose name starts with `pg_advisory_` or `pg_try_advisory_`. |

</details>

- **A function name is compared with and without its schema,** so `pg_catalog.pg_read_file(...)` is refused too.
- **A name of the list after a dot counts as a call,** also when it is a column, a table or a view: `t.pg_sleep`, `app.dblink_hosts` and `reports.crosstab_sales` need a rule that names them. `schedule` and the view `pg_file_settings` do not.
- **A rule can name one,** but each statement still runs in a transaction of its own, so a `BEGIN` ends with the call.

<details>
<summary>What each item tests, with an example</summary>

Each call is an item of its own, which tests the name of the function, and its schema too when only the name with its schema is on the list (`cron.anything`). The words are compared as the rules compare them: an unquoted word in lower case, a quoted word as written. A regex rule sees the words joined by single spaces, so it names a function when it writes the name as a word of its own: `regex(select pg_sleep \( \d+ \))` names `pg_sleep`, and `regex(select .*)` names only `select`.

- **`COPY`** tests `copy` with `program`, or `copy` with `from` or `to` and the word after it: `copy orders to '/tmp/x'` passes it, `copy orders to *` does not.
- **The first word** is the only word tested: `listen orders` passes it.
- **`CREATE`, `ALTER`, `DROP`** test the verb and the word of the object: `create extension ...` passes `create extension dblink`, `create ...` does not. For a service account of QuestDB Enterprise they test the verb, then `service account`: `create table service (account int)` passes.
- **`SET` and `RESET`** test the verb and each such word: `set role appuser` passes it.
- **A wait function** is tested by its name: `select pg_sleep(*)` passes `select pg_sleep(1)`, `select ...` does not.

</details>

### What a read-only target also refuses

On a read-only target the field `readOnly` decides, and a rule does not open it: `ksproxy check` says `"update" can change data or the schema, and this target is read-only`. A word rule that only such statements match gets the warning `allow[N]: this rule never allows anything: set "readOnly": false on the target` at `ksproxy start` and `ksproxy check` ([the mechanics](../SQL-KINDS.md#fixed-refusals)). What it refuses:

- **Writes:** `INSERT`, `UPDATE`, `DELETE`, `MERGE`, `TRUNCATE`, `CREATE`, `ALTER`, `DROP`, `GRANT`, `REVOKE` and the other first words that change data or rights.
- **`SELECT ... INTO new_table`,** which makes a table, and a `WITH`, `EXPLAIN` or `COPY` statement that holds a write.
- **`VACUUM` and `ANALYZE`,** because a read-only transaction does not stop them.
- **`nextval` and `setval`.** `currval` and `lastval` only read and pass.

<details>
<summary>The read-only list, word for word</summary>

- **A first word:** `INSERT`, `UPDATE`, `DELETE`, `MERGE`, `TRUNCATE`, `CREATE`, `ALTER`, `DROP`, `GRANT`, `REVOKE`, `COMMENT`, `REFRESH`, `REINDEX`, `CLUSTER`, `CALL`, `REPLACE`, `RENAME`, `VACUUM`, `ANALYZE`, `REASSIGN`, `SECURITY`, `OPTIMIZE`, `REPAIR`, `CHECKSUM`, `CACHE` or `LOAD`, and `RESTORE` or `DENY` (CrateDB).
- **`INTO` followed by a name,** as in `SELECT ... INTO new_table`, which makes a table.
- **A statement** that starts with `WITH`, `EXPLAIN` or `COPY` (in `mysql` also `DESC` or `DESCRIBE`) and holds `INSERT`, `UPDATE`, `DELETE`, `MERGE` or `CREATE`, or `REPLACE` not followed by a bracket (`REPLACE(` is the function).
- **`VACUUM` and `ANALYZE`** are refused here because a read-only transaction does not stop them.
- **`nextval` and `setval`** are refused too, also with a schema, quoted or with a space before the bracket (PostgreSQL's read-only transaction stops it as well). `currval` and `lastval` only read and pass.

</details>

## The psql client and its limits

> [!WARNING]
> **What you take on.** The things of the fixed list act on the database server, not on this machine. A rule that names `copy ... program`, `pg_read_file` or `create extension` lets the agent do that on the server with the rights of the database user. `copy orders to program *` lets the agent choose the program that the server runs. psql runs no command of this machine for them.

> [!IMPORTANT]
> **Every statement runs inside a transaction.** A statement that cannot run inside a transaction, such as `VACUUM`, `CREATE DATABASE` or `CREATE INDEX CONCURRENTLY`, is therefore not possible through this kind: it fails with an error from the server, also when a rule allows it. `--single-transaction` stays for every call.

- **Installed on the machine:** `psql`, found on the `PATH` of `ksproxy start`. The variable `KSPROXY_PSQL` may name another program.
  - psql 16 or later for a `verify` target without `caFile`.
  - psql 17 or later for CrateDB and QuestDB, since an older psql reads a result through a cursor, which QuestDB refuses and CrateDB reads whole. `ksproxy doctor` says so on such a server when the psql here is older.
- **How psql starts:** without a shell, in an empty private folder, with `--no-psqlrc`, `ON_ERROR_STOP=1`, `FETCH_COUNT=1000` (it reads 1000 rows at a time instead of holding the whole result) and the statement as one argument.
- **The password** is only in the program's environment, with `PGSSLMODE` and `PGSSLROOTCERT` (see [TLS](#tls)). No other `PG...` variable of the environment of `ksproxy start` reaches psql.
- **The settings of the connection:** it asks for `standard_conforming_strings=on` and, unless `readOnly` is `false`, `default_transaction_read_only=on`. It does not ask for `statement_timeout`.
- **The time limit of the connection** is 10 seconds.
- **No row limit.** When one stream grows past the output limit (256 KiB by default) plus a fixed margin of 32 KiB the program is stopped, and the reply shows each stream up to the output limit.
- **A password inside a json, jsonb or array value** of a row is also hidden as JSON writes it (a quote and a backslash escaped).

<details>
<summary>PgBouncer, connection poolers and the settings inside the session</summary>

- **`statement_timeout` is no startup setting,** because PgBouncer refuses that startup setting and with it every call; only when the target opened on QuestDB, which takes the time limit only as a startup setting, does it ask for it too, with the same value as below.
- **PgBouncer before 1.20** refuses the startup settings as a whole, and later versions each setting that they do not track: when the question at open, or the check of `doctor`, fails with `unsupported startup parameter`, it is asked once more without them, and every call of the target goes without them until the next open or `ksproxy reconnect`; no other error does this.
- **A connection pooler can also drop the startup settings without an error,** so psql sets them, and the time limit, inside the session: with `--single-transaction`, every `--command` runs in one transaction, first `SET TRANSACTION READ ONLY` (unless `readOnly` is `false`), then `SET LOCAL statement_timeout = <ms>`, the call's time limit less 1 second, or half of it when that is more (a call of 1 second gets 500 ms; never 0, which means no limit), so that the server usually stops a slow statement first and says why, and `SET LOCAL standard_conforming_strings = on`, and the agent's statement last.

</details>

## A connection string and a user name from variables

The inventory can hold no login at all: the user name, the password or the whole connection string comes from a source. The three ways to write it, the refusals of the entry, what is hidden, the reconnect and the tunnel are in [the shared text](../SQL-KINDS.md#a-connection-string-and-a-user-name-from-variables). This section holds what is postgres only.

```json
{ "name": "shop-db", "credentials": { "uri": { "from": "secret", "key": "SHOP_DB_URI" } }, "tls": "require", "allow": ["select count(\\*) from orders"] }
```

With `postgres://agent_ro:PASSWORD@db1.example.com:5432/shop?sslmode=require` remembered as `SHOP_DB_URI`.

- **The forms that are read:**
  - `postgres://` and `postgresql://` (Heroku, Neon, Supabase, Render, DigitalOcean, Aiven, Prisma, Rails, Django and others).
  - `postgresql+psycopg2://` and the other drivers `psycopg`, `psycopg2`, `asyncpg` and `pg8000` after a `+` (any other word after a `+` is refused).
  - `jdbc:postgresql://`, where the user and the password may stand in `?user=` and `&password=` (a login in both places is refused, and in any other string these two options are refused).
- **The server** is a name and an optional port, 1 to 65535. The user, password and database are decoded from `%40`-style escapes; a user with a dot (`postgres.abcdef`) is fine.
- **The user name is not hidden** on `postgres`, so that a user `shop` does not turn `shop_orders` into `[hidden]_orders`; `ksproxy doctor` still hides it on your screen.

> [!IMPORTANT]
> **The forms that are refused:** several servers (`secret SHOP_DB_URI names several servers; ksproxy connects to one`), a socket file, an IPv6 address (as a written `host`), a raw `@`, `/`, `?`, `#` or a bare `%` in a user name or password, a control character, a space at either end, and a string over 8 KiB. Nothing is guessed: write the signs as escapes.

<details>
<summary>The forms that are left for later</summary>

The forms that are left for later are the `host=... dbname=...` form, the `.NET` form (`Server=...;User ID=...`), a Go form (`user:pass@tcp(...)`) and JSON; they give `secret SHOP_DB_URI holds a connection string in a form that ksproxy does not read; use a URL, or "host" with "userEnv" and "passwordEnv"`. The text names the old fields: write `credentials.user` and `credentials.password`.

</details>

### Options after the `?`

- **Refused:** an option that would change the server, the login or the database (`host`, `hostaddr`, `port`, `user`, `password`, `dbname`, `service`, `passfile`, `options` and others): `secret SHOP_DB_URI sets the option "host", which ksproxy does not take from a string`.
- **Kept:** the TLS options, `channel_binding`, `require_auth` and `gssencmode=require` follow below.
- **Not used:** every other option, for example `schema`, `connection_limit`, `application_name`, `connect_timeout`, `sslsni`, `sslcompression` and `gsslib`. `start` shows a note that names the ones it knows and counts the rest, such as `secret SHOP_DB_URI: not used: schema, connection_limit and 1 more`. A name it does not know is never printed, because in a broken string it could be a piece of the password.

### TLS in the string

`tls` of the entry stays the only switch. A string never raises TLS by itself, since the `OPENING` line and the warnings are made before a secret is read.

| The string says | It asks for |
|---|---|
| `sslmode=require` and the other yes values | `require` |
| `verify-ca`, `verify-full`, `ssl=true` (or `tls=true`) in any string, `sslrootcert=system` | `verify` |
| a certificate file in `sslrootcert` | `verify` and a `caFile` |
| `disable`, `allow`, `prefer`, no option | nothing |
| a value ksproxy cannot read, or a client certificate (`sslcert`, `sslkey`) | refused: `secret SHOP_DB_URI sets a TLS option that ksproxy cannot read; name "tls" on the target` |

- **Skipped with the way out.** When the TLS options ask for more than the entry gives, and the entry does not name `tls`, the target is skipped: `secret SHOP_DB_URI asks for TLS; set "tls": "require" on the target, or name "tls" yourself to accept less`.
- **An entry that names `tls` wins,** also with less than the string asks for: you wrote it on purpose, and the TLS options of the string are then not used. A `caFile` of the entry without `tls` is `verify` already.

<details>
<summary>Which options count as TLS options, and why `ssl=true` means `verify`</summary>

The TLS options of the string are every option whose name holds `ssl`, `tls`, `cert`, `keystore` or `truststore`, such as `verifyServerCertificate`, and the key store and trust store options of the `jdbc:` drivers; but not `sslsni`, `sslcompression` and `gsslib`, which ask for no TLS. Drivers differ in what `ssl=true` does, and ksproxy takes the stricter reading, so that it never checks less than the program the string was written for.

</details>

### `channel_binding`, `require_auth` and `gssencmode`

- **`channel_binding=require`** (Neon adds it to each string) is kept and makes the login stricter. `prefer` and `disable` are not used; any other value is refused.
- **`require_auth`** is kept when it lists only methods that ksproxy knows (`require_auth=scram-sha-256`, `require_auth=!password,!md5`). It only makes the login stricter. Any other value is refused.
- **`gssencmode=require`** is refused, in any letter case. `prefer`, `disable` and the other values are not used.

<details>
<summary>The three options, word for word</summary>

- **`channel_binding=require`** (Neon adds it to each string) is kept: `psql` gets `PGCHANNELBINDING=require`, which only makes the login stricter, also through a tunnel. A proxy that replaces certificates (`extraCaFiles`) makes the login fail, as it should. `prefer` and `disable` are not used, and any other value is refused.
- **`require_auth`** is kept when it lists only methods that ksproxy knows: `password`, `md5`, `gss`, `sspi`, `scram-sha-256` and `none`, comma-separated, each once, with a `!` in front of all of them or of none (`require_auth=scram-sha-256`, `require_auth=!password,!md5`). `psql` then gets `PGREQUIREAUTH` with that list, which only makes the login stricter: `psql` refuses a server that asks for another method, so the password is never sent in a way the string did not allow. An empty value is not used. Any other value, another letter case, or the option twice is refused: `secret SHOP_DB_URI sets the option require_auth to a value that ksproxy does not know; list "password", "md5", "gss", "sspi", "scram-sha-256" or "none", each once, with a "!" in front of all of them or of none`.
- **`gssencmode=require`** is refused, in any letter case: `secret SHOP_DB_URI sets the option gssencmode to "require", which ksproxy does not take from a string; for an encrypted connection set "tls" on the target`. ksproxy does not pass `gssencmode` on, so without the refusal `psql` could connect without the encryption that the string asks for. `prefer`, `disable` and the other values are not used.

</details>

> [!WARNING]
> **A `psql` before version 13 ignores `PGCHANNELBINDING` without a word,** and **a `psql` before version 16 ignores `PGREQUIREAUTH` without a word.** With such a client the login is not stricter. Check `psql --version` when you rely on either.

<details>
<summary>What is hidden: the options that hold a secret</summary>

The whole string, the password as written and decoded, and the forms of both that the client may print are hidden in every answer. So are the values of the options that hold another secret, at any length, as written and decoded: `sslpassword`, `trustCertificateKeyStorePassword`, `clientCertificateKeyStorePassword`, `keyStorePassword`, `trustStorePassword` and `password1` to `password3`, in any letter case and with `_` or `-` in the name, and with a raw `+` also read as a space. None of them is used, and only its name may appear in the note `not used`. `passwordCharacterEncoding` holds no secret and is not hidden. The host, port, user and database of a string are never written to `session.json`, the audit log, the `OPENING` line, `AGENT.md` or `list_targets`, which name the source only (`connection string from secret SHOP_DB_URI`). A message of `psql` itself may still name them to the agent, as it does for a written address.

</details>

## Block rules

`block` is a list of rules that refuse a statement whatever `allow` holds, also on a target with `review`: it is never sent to the reviewer. What a block rule sees, when it is tried, its errors and its warnings are the same for the three SQL kinds: [SQL-KINDS.md](../SQL-KINDS.md#block-rules).

```json
{
  "name": "shop-db-rw",
  "host": "db.example.com",
  "database": "shop",
  "credentials": { "user": "agent_rw", "password": { "from": "secret", "key": "SHOP_DB_RW_PASSWORD" } },
  "readOnly": false,
  "allow": ["select ...", "update orders set status = * where id = *"],
  "block": ["select \\* ...", "regex(.*password.*)"]
}
```

Here `ksproxy check pg shop-db-rw "select * from orders"` is refused with `refused for this target by the rule block[0]: select \* ...`, and `ksproxy check pg shop-db-rw "select id, password from customers"` with the rule `block[1]`, while `select id from orders` is allowed by `select ...`.

- **A long statement.** A statement may be up to 16384 bytes, so one `regex(...)` block rule refuses every long `insert`: it blocks every statement whose words, joined by single spaces, are longer than 1000 characters (see [RULES.md](../RULES.md#block-rules)). A word rule is tried on a statement of any length.
- **Fields.** `readOnly` and the read-only transaction are not changed: a blocked statement is refused before them, and any other statement is decided as without the list.

> [!WARNING]
> A block rule is a list of words, so it is only as strong as `allow` is narrow. With a wide `allow`, the same thing can often be done in a form that the block rule does not see ([the forms that every SQL kind shares](../SQL-KINDS.md#what-a-block-rule-does-not-see)). To keep a table safe, block its name anywhere: `regex(.*orders.*)`. The main guards are `readOnly`, a narrow `allow`, and the rights of the database user.

<details>
<summary>What a block rule does not see</summary>

The forms below are examples of what only postgres has; each is pinned by a test:

- **An optional or extra word, and a list of names.** `delete from orders ...` does not block `delete from only orders`. `truncate orders ...` does not block `truncate table orders`, and `truncate table orders ...` does not block `truncate orders`. `drop table orders ...` does not block `drop table if exists orders`, nor `drop table customers, orders`.
- **A statement inside another.** `delete ...` does not block `with x as (delete from orders returning id) select * from x`, nor `explain analyze delete from orders`, which runs the delete, nor `merge into orders using x on true when matched then delete`, nor `copy (delete from orders returning id) to stdout`, nor `create table x as with d as (delete from orders returning *) select * from d`. A function that changes data, such as `select archive_orders()`, is not seen either; to block one, write its name alone, without the bracket: `regex(.*archive_orders.*)`. To block a word wherever it stands among the words, write `regex(.*delete.*)`; that also blocks a word that holds it, such as `deleted_at`, and a string such as `'delete'`. For the word alone, write `regex((.* )?delete( .*)?)`.
- **A quoted name against a bare one.** `"orders"` is one word with its quotes, so `drop table orders` does not block `drop table "orders"`. Write both forms, or a `regex(...)` rule such as `regex(drop table "?orders"?)`.
- **A name with its schema.** `public.orders` is three words, `public`, `.` and `orders`, so `delete from orders ...` does not block `delete from public.orders`. `regex(delete from (\S+ \. )?orders( .*)?)` blocks both (in the file, each backslash is written twice).
- **The letter case of a name.** A bare name is in lower case in the rule and in the statement, so `delete from orders ...` blocks `DELETE FROM Orders`. A quoted name keeps its case: `"Orders"` is another word than `orders` and `"orders"`.
- **`*` and what it does not take.** `delete from orders where id = *` blocks `... where id = 5` and `... where id = -1`, but not `... where id = id`, `... where id = (1)` or `... where id = 1 or 1 = 1`, nor the other ways to write a number: `... where id = '1'::int`, `.5`, `1.`, `-(1)` and `1e0`. SQL has no flags; to block whatever follows, end the rule with `...`, as in `delete from orders where id = ...`.
- **What the words do not hold.** The schema that `search_path` picks for a bare name, what a view, a trigger, a rule or a function does on the server, and the rights of the database user. Only those rights stop what a statement does there.
- **Keeping a table safe.** `regex(.*orders.*)` blocks each example above that names `orders`. It also blocks more: every read of the table (`select * from orders`), a name that holds the word (`orders_archive`) and a string (`'orders'`). It does not see a function, a view or a trigger that reaches the table without naming it.

</details>

## Examples

One SQL statement per call. `*` is one value and `\*` is the SQL star, written `\\*` in the file ([what a value is](../SQL-KINDS.md#what-a-value-is)). The first two entries name a `caFile`, so `tls` is `verify` ([TLS](#tls)).

**Read-only:** read orders.

```json
{
  "name": "shop-db",
  "host": "db.example.com",
  "database": "shop",
  "credentials": { "user": "agent_ro", "password": { "from": "secret", "key": "SHOP_DB_PASSWORD" } },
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
  "credentials": { "user": "agent_rw", "password": { "from": "secret", "key": "SHOP_DB_RW_PASSWORD" } },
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

**Another example:** a reporting entry whose whole login is one remembered connection string, read-only, with counts on two tables.

```json
{
  "name": "reports-db",
  "credentials": { "uri": { "from": "secret", "key": "REPORTS_DB_URI" } },
  "tls": "require",
  "description": "reports database from one connection string, read only",
  "allow": [
    "regex(select count \\( \\* \\) from (orders|customers))",
    "select status, count(\\*) from orders group by status"
  ]
}
```

- **Can do:** count the rows of `orders` or of `customers`, and count the orders in each status. The server, the user and the password are in the string `REPORTS_DB_URI`, never in the file.
- **Allowed:** `ksproxy check pg reports-db "select count(*) from customers"`
- **Refused:** `ksproxy check pg reports-db "select count(*) from payments"`: the regex names two tables (its words are joined by single spaces, so it writes `count \( \* \)`), and `payments` is not one of them.
- **Safety:** take the string from a place that only you write to: whoever controls it chooses the server that gets the password ([the shared text](../SQL-KINDS.md#a-connection-string-and-a-user-name-from-variables)).

**Another example:** a read-and-write entry with a block rule that keeps one table out of reach.

```json
{
  "name": "orders-guarded",
  "host": "db.example.com",
  "database": "shop",
  "credentials": { "user": "agent_rw", "password": { "from": "secret", "key": "SHOP_DB_RW_PASSWORD" } },
  "readOnly": false,
  "description": "orders may be read and updated, customers are blocked",
  "allow": ["select ...", "update orders set status = * where id = *"],
  "block": ["regex(.*customers.*)"]
}
```

- **Can do:** any `select`, and the status of one order by its id, but nothing that names `customers`.
- **Allowed:** `ksproxy check pg orders-guarded "select id from orders where id = 7"`
- **Refused:** `ksproxy check pg orders-guarded "select id from customers"`: `block[0]` sees the word `customers`, though `select ...` allows the statement.
- **Refused:** `ksproxy check pg orders-guarded "select pg_read_file('/tmp/x')"`: a wide `select ...` still meets the fixed refusals.
- **Safety:** a block rule only sees words. It does not see a view or a function that reaches `customers` without naming it, so give the database user no rights on that table.

**Another example:** the user name from a variable and the password from a command, with a wide `allow`.

```json
{
  "name": "crm-db",
  "host": "db1.example.com",
  "database": "crm",
  "credentials": {
    "user": { "from": "env", "key": "CRM_DB_USER" },
    "password": { "from": "bash", "args": "pass show shop/crm" }
  },
  "tls": "verify",
  "description": "crm database, login from a variable and a command, read only",
  "allow": ["select ..."]
}
```

- **Can do:** any `select`, on a login that is not in the file. The command is your password manager ([SECRETS.md](../SECRETS.md#a-secret-from-a-command)).
- **Allowed:** `ksproxy check pg crm-db "select id, name from accounts limit 5"`
- **Refused:** `ksproxy check pg crm-db "select pg_sleep(30)"`: `select ...` names none of the words of the function call, so the fixed refusal for waiting functions stands.
- **Refused:** `ksproxy check pg crm-db "delete from accounts"`: the target is read-only, and no rule allows it.
- **Safety:** `credentials.user` is not a place for a password: a source with a name such as `CRM_DB_PASSWORD` there is refused.

**Another example:** the read-only target of this kind, for a database that only `bastion1` can reach.

```json
{
  "name": "shop-db-via",
  "host": "10.0.0.5",
  "database": "shop",
  "credentials": { "user": "agent_ro", "password": { "from": "secret", "key": "SHOP_DB_PASSWORD" } },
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

- **Can do:** read one order, on a database that only `bastion1` reaches. `psql` connects to a loopback port of `start`, and the certificate is still checked against `10.0.0.5`, the name the target writes.
- **Allowed:** `ksproxy check pg shop-db-via "select * from orders where id = 42"`
- **Refused:** `ksproxy check pg shop-db-via "select * from orders"`: no rule allows a read without `where id = ...`.
- **Safety:** the tunnel only changes the route, not the rules. See [TUNNELS.md](../TUNNELS.md).
