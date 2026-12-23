# The mysql kind

Run one SQL statement at a time on a MySQL or MariaDB database, through the `mysql` or `mariadb` client. The agent uses the `mysql_query` tool. The word for `ksproxy check` is `mysql`. Shared parts: [SERVICES.md](../SERVICES.md#what-every-service-kind-has-in-common), [RULES.md](../RULES.md#rule-tokens), [SQL-KINDS.md](../SQL-KINDS.md), and [what no rule protects against](../SERVICES.md#what-these-kinds-do-not-protect-against).

**Contents**

- [In short](#in-short)
- [Set it up](#set-it-up)
- [The fields](#the-fields)
- [The question when the target opens](#the-question-when-the-target-opens)
- [TLS](#tls)
- [How a statement arrives](#how-a-statement-arrives)
- [What you take on](#what-you-take-on)
- [Limits and the time limit](#limits-and-the-time-limit)
- [A connection string and a user name from variables](#a-connection-string-and-a-user-name-from-variables)
- [Block rules](#block-rules)
- [Examples](#examples)

## In short

- **One statement per call.** `mysql_query { target, query, timeout_seconds? }`. ksproxy cuts it into words and matches them against `allow` ([how](../SQL-KINDS.md#how-a-statement-becomes-words)).
- **Read-only by default.** The session runs `SET SESSION TRANSACTION READ ONLY` unless you write `"readOnly": false`.
- **At most 1000 rows** per result (`sql_select_limit`).
- **Your client.** `mysql` or `mariadb` runs here. The password is only in its environment.
- **Flag and label.** `ksproxy start --mysql a,b`. Label `my`.

> [!WARNING]
> Use a database user with `SELECT` rights only. Rules match words, not meaning: the rights of the user are the real boundary.

## Set it up

1. Add the database under `mysql` in `~/.config/ksproxy/inventory.json`:

   ```json
   {
     "targets": {
       "mysql": [
         {
           "name": "crm-db",
           "host": "crm-db.internal.example",
           "port": 3306,
           "database": "crm",
           "credentials": { "user": "agent_ro", "password": { "from": "secret", "key": "CRM_DB_PASSWORD" } },
           "client": "mysql",
           "readOnly": true,
           "caFile": "~/certs/db-ca.pem",
           "description": "crm database, read only",
           "allow": ["show tables", "describe customers", "select \\* from customers where id = *"]
         }
       ]
     }
   }
   ```

2. Remember the password, hidden ([SECRETS.md](../SECRETS.md#set-it-up)): `ksproxy secrets set CRM_DB_PASSWORD`
3. Test a rule. Nothing is opened: `ksproxy check mysql crm-db "describe customers"`
4. Check the connection: `ksproxy doctor --mysql crm-db`
5. Open it: `ksproxy start --mysql crm-db`

> [!TIP]
> Ready entries to copy: [Examples](#examples).

## The fields

| Field | Takes |
|---|---|
| `host` | Letters, digits, `.` and `-`; at most 253 characters; may not start with `-`. Not with `credentials.uri`. |
| `port` | 1 to 65535. Default 3306. |
| `database` | 1 to 63 letters, digits, `_`, `-` and `.`, not starting with `-`. |
| `credentials` | The login: the keys below. |
| `client` | `mysql` (default) or `mariadb`: the program to run. Another value is an error: `client: must be "mysql" or "mariadb"`. |
| `readOnly` | On unless you write `false`. |
| `tls`, `caFile` | [TLS](#tls). |
| `tunnel`, `portforward` | Below. |
| `allow`, `block`, `review` | Rules that allow, [rules that refuse](#block-rules), and the reviewer for what no rule matches ([MODEL-REVIEW.md](../MODEL-REVIEW.md)). |
| `description` | Optional text for the agent. |

| Key of `credentials` | Takes |
|---|---|
| `user` | The user name as plain text (1 to 63 letters, digits, `_`, `-` and `.`, not starting with `-`), or a source. |
| `password` | A source: the password. |
| `uri` | A source: the whole connection string ([below](#a-connection-string-and-a-user-name-from-variables)). |

- **Sources.** A source is `{ "from": "secret", "key": "NAME" }`, or `env`, `file` or `bash`: [the four sources](../SECRETS.md#the-four-sources).
- **Old fields.** `user`, `passwordEnv`, `userEnv` and `uriEnv` still work, with a warning, until 1.0: [The old fields](../SECRETS.md#the-old-fields).
- **Tunnel login.** The ssh password and key of a `tunnel` go in `tunnel.credentials` ([SECRETS.md](../SECRETS.md#the-keys-of-each-kind)).
- **Tunnel.** The client connects to `127.0.0.1` and a loopback port of `start`, over TCP. See [TUNNELS.md](../TUNNELS.md#what-each-kind-does).
- **Port forward.** `portforward` replaces `host`, `port` and `tunnel`: they come from its `to` ([TUNNELS.md](../PORTFORWARDS.md#in-short)).
- **Installed.** The `client` program must be on the `PATH` of `ksproxy start`. `KSPROXY_MYSQL` may name another.

> [!IMPORTANT]
> Through a tunnel, `"tls": "verify"` and a `caFile` (which makes `verify` the default) are refused in the inventory. The client checks the certificate against `127.0.0.1`. `prefer`, the default without `caFile`, works.

<details>
<summary>The refusal text, and what each client needs</summary>

- **The text of the tunnel refusal:** `"tls": "verify" cannot be used through a tunnel, because the MySQL and MariaDB clients check the certificate's name against the address they connect to, which is 127.0.0.1 there; write "tls": "prefer" instead and leave out "caFile", which only "verify" uses`.
- **Versions:** for `verify` and `require` the MySQL client 5.7.11 or later, and for `verify` any MariaDB client.

</details>

## The question when the target opens

`ksproxy start` and `ksproxy doctor` run `select version()` once. The answer names the server (`-TiDB-`, `-Vitess`, `-MariaDB`) and picks its [time limit](#limits-and-the-time-limit).

> [!IMPORTANT]
> A read-only target on TiDB or Vitess gets the WARN line `this server does not hold read-only: use an account that may only read`. They take `SET SESSION TRANSACTION READ ONLY` and write all the same.

<details>
<summary>TiDB and Vitess in detail</summary>

- **TiDB** takes `SET SESSION TRANSACTION READ ONLY` only with `tidb_enable_noop_functions` on, and then writes all the same.
- **Vitess** takes it and writes.
- **With the setting off, TiDB** refuses every call of a read-only target with `noop implementation`. `ksproxy doctor` then names `tidb_enable_noop_functions` and says that TiDB, once it is on, writes all the same, so the account must be one that may only read.
- **A Vitess whose `mysql-server-version` was set without `-Vitess` is not recognised.**

</details>

## TLS

`tls` is `verify`, `require` or `prefer`. Default `prefer`, or `verify` with a `caFile`. The question at open also checks `verify` and `require`, as for [postgres](postgres.md#the-question-when-the-target-opens). `prefer` runs no check.

The `client` program may be either client (on Debian and Ubuntu, `mysql` is MariaDB's). ksproxy runs it with `--version` and picks the options by the answer.

| `tls` | MySQL client gets | MariaDB client gets |
|---|---|---|
| `verify` | `--ssl-mode=VERIFY_IDENTITY` | `--ssl --ssl-verify-server-cert` |
| `require` | `--ssl-mode=REQUIRED` | refused (see below) |
| `prefer` | no TLS option: TLS when the server offers it | `--ssl --skip-ssl-verify-server-cert` |
| `caFile` | `--ssl-ca=FILE` | `--ssl-ca=FILE` |

- **`require` with the MariaDB client** is refused: the MariaDB client requires TLS only when it checks the certificate, and otherwise goes on in plain text when the server offers no TLS. The target is `SKIPPED` with `the MariaDB client cannot require TLS without a check`. Write `verify` (with `caFile`) or `prefer`.
- **`prefer` on MariaDB** uses TLS when the server offers it, with no check of the certificate, and plain text when the server offers none.
- **Without `caFile`,** both clients use the CAs of this system ([Trusting a proxy's CA](../SERVICES.md#trusting-a-proxys-ca)).

> [!WARNING]
> `verify` without `caFile` on a MariaDB client of 11.4 or later: when it cannot check the certificate against the CAs of this system, it still accepts it if the server proves that it knows the password. That checks neither the CA nor the host name. Name the CA in `caFile`.

<details>
<summary>Texts and details of the client check</summary>

- **`prefer` on MariaDB** uses TLS when the server offers it, with no check of the certificate, and plain text when the server offers none.
- **When the program cannot say its version,** the target is `SKIPPED` with `could not run PROGRAM --version`. For `prefer` the way-out line is `ksproxy reads the version of the client to choose its TLS options; check that PROGRAM runs`, and for `verify` and `require` it also says `or set "tls" to "prefer"`.
- **MariaDB `require` through a `tunnel`:** refused too, but `verify` cannot be used there, so the way-out line is `set "tls" to "prefer": through a tunnel "verify" cannot be used, and the MariaDB client cannot require TLS without a check`.
- **Why `prefer` gets options on MariaDB.** A MariaDB client of 11.4 or later without a TLS option requires TLS and checks the certificate, so it could not connect to a server without TLS.
- **`verify` without `caFile` on MariaDB 11.4 or later:** the acceptance after the password proof is MariaDB's own check. With a CA file (`caFile`, or the bundle of the extra CAs when one is set) that client refuses a certificate the CA did not sign, whatever the password.
- **The MySQL options need MySQL 5.7.11 or later.**

</details>

## How a statement arrives

The order of the decisions, the words of a statement and what one `*` matches are the same for every SQL kind: [SQL-KINDS.md](../SQL-KINDS.md#how-a-statement-becomes-words). Here is what is MySQL only.

- **Quotes.** `'...'` and `"..."` are strings, `` `...` `` is a quoted name. `"id"` is a name only with `ANSI_QUOTES`.
- **`show tables`, `describe customers`** allow exactly that statement. A `*` after `describe` never matches.
- **The SQL star:** write `\*` in the rule, and `\\*` in the file. ``select \* from customers where id = *`` allows `select * from customers where id = 7`.

### What the reader refuses

On top of the [common refusals](../SQL-KINDS.md#how-a-statement-becomes-words), the reader refuses these, whatever the rules say:

- **A `#` comment and a `/*! ... */` comment.**
- **A line break in a statement that starts with a word of the mysql client** (list below).
- **A line that starts with `delimiter`,** also in a quoted text: on a later line, write a space before the word.
- **A number that touches a word,** such as `2fa_codes`.
- **A `[` outside quotes.**

> [!IMPORTANT]
> **A name such as `2fa_codes` or `3d_models` needs backticks,** in a statement and in a rule: ``select \* from `2fa_codes` where id = *``. A name with `_` right after the digits (`2024_sales`) or one that starts with a letter (`t1`, `utf8mb4`) needs none.

<details>
<summary>The reader in detail, with its texts</summary>

- **The texts.** `a statement that starts with a word of the mysql client ("WORD") is one line: write it without a line break`; `a line of a mysql statement may not start with "delimiter": the mysql client reads such a line in its own way; write a space before it`; `a number that touches a word is not allowed (2fa_codes): write a space after the number, or, when it is a name, quote it with backticks`; `"[" is not allowed outside a quoted text: a MariaDB server with MSSQL in its sql_mode reads [...] as one quoted name; write a name in backticks`.
- **The line break.** The client reads such a word as its own command at the start of a line when no statement is pending, and the rest of the line as its arguments, so a statement that starts with a word of the mysql client is one line, and no rule opens a second line after it. In a statement that starts with another word, such a word at the start of a later line is a word of that statement, as before (`select a,` and then a line `status from t`). A later line may not start with `delimiter`, in any letter case, also in a quoted text and as the start of a longer name (`delimiter_id`): a space or a tab before the word, or backticks around a name, is enough. The first line may not start with it either when another line follows. A line ends at LF or CR; a form feed and the other control characters, a `;` before the end (`use shop; drop table orders`) and a backslash (`\G`) are refused anyway.
- **A number that touches a word** (`number touches a word` in the log). MySQL and MariaDB end a number with a `.` or an exponent before the letters after it, and read a keyword there. Digits with letters right after them are a plain name for them, but ksproxy refuses these too, so a name such as `2fa_codes` or `3d_models` needs backticks. A rule of the inventory with such a name and no quotes is an error at the start, with the same text after `allow[N]: ` or `block[N]: `. A `regex(...)` rule gets no error: one that writes such a name without backticks matches only when the pattern also lets the quotes through, so look through yours. A block rule of that kind gets a [warning](#block-rules).
- **A `[` outside quotes** (`square bracket` in the log). In that mode `[...]` is a quoted name with any character in it, a quote or a word such as `for` too, so ksproxy would read other words than the server. No statement of MySQL, MariaDB, TiDB or Vitess needs one: a JSON path (`'$[0]'`), a vector and a pattern stand in quotes, and these pass. A word rule of the inventory with a `[` outside quotes is an error at the start, with the same text after `allow[N]: ` or `block[N]: `.
- **`"id"`:** a string by default, but a name when the server runs with `ANSI_QUOTES`. A regex rule with `.*`, `.+` or a `[^...]` class without `'` gets the usual [warning](../SQL-KINDS.md#regex-rules); write `'[^']*'` for one quoted string.

</details>

### Fixed refusals

None of these is reviewed. They come after the block list ([Fixed refusals](../SQL-KINDS.md#fixed-refusals)). A rule passes one only if it writes out every word it tests, in place.

- **Client words** as the first word (`use`, `system`, `source`, `tee`, `status`, ...).
- **`LOAD DATA`, `LOAD XML`,** and the word `local`.
- **Server files:** `INTO OUTFILE`, `INTO DUMPFILE`, `DATA DIRECTORY`, `INDEX DIRECTORY`.
- **Server commands and transactions:** `FLUSH`, `KILL`, `GRANT`, `SHUTDOWN`, `BEGIN`, `COMMIT`, `LOCK`, `PREPARE` and more.
- **`SET`** of `GLOBAL`, `PASSWORD`, `TRANSACTION`, `ROLE`, the time limits and more, and **`SET STATEMENT`**.
- **Server objects:** `CREATE`, `ALTER`, `DROP`, `RENAME` of a user, role, function, procedure, event, trigger and more.
- **Functions:** `load_file`, `sys_exec`, `sleep`, `benchmark`, and the lock and wait functions.

<details>
<summary>The exact words of each item</summary>

| Refused | The words it tests |
|---|---|
| A word of the mysql client | The first word: `system`, `source`, `delimiter`, `tee`, `notee`, `pager`, `nopager`, `edit`, `use`, `connect`, `charset`, `warnings`, `nowarning`, `prompt`, `rehash`, `status`, `help`, `quit`, `exit`, `go`, `ego`, `print`, `resetconnection`, `query_attributes`, `ssl_session_data_print`, `clear`, `costs`, `sandbox`, `?`. The rule `use shop` passes `use`. |
| Load | `LOAD DATA` and `LOAD XML`: `load` and `data` or `xml`, and the word `local` when the statement has it before `infile`. |
| Server files | `INTO OUTFILE`, `INTO DUMPFILE`, `DATA DIRECTORY` and `INDEX DIRECTORY` (both words of each pair). |
| Server commands | As the first word: `HANDLER`, `INSTALL`, `UNINSTALL`, `SHUTDOWN`, `RESTART`, `RESET`, `PURGE`, `CHANGE`, `START`, `STOP`, `KILL`, `FLUSH`, `GRANT`, `REVOKE`, `CLONE`, `BINLOG`, `IMPORT`, and of TiDB `BACKUP`, `RESTORE`, `FLASHBACK`, `ADMIN`, `CANCEL`, `TRAFFIC`, `PLAN`, `QUERY`, `RECOMMEND`. The rule `flush tables` passes `flush`. |
| Transactions | `BEGIN`, `COMMIT`, `ROLLBACK`, `SAVEPOINT`, `RELEASE`, `LOCK`, `UNLOCK`, `PREPARE`, `EXECUTE`, `DEALLOCATE`, `XA`. |
| `SET` of a setting | `set` and one of `GLOBAL`, `PERSIST`, `PERSIST_ONLY`, `PASSWORD`, `TRANSACTION`, `TRANSACTION_READ_ONLY`, `TX_READ_ONLY`, `ROLE` (also `SET DEFAULT ROLE`), `MAX_EXECUTION_TIME`, `MAX_STATEMENT_TIME`, or of TiDB `CONFIG` and `BINDING`. Also as a quoted name: ``set `transaction_read_only` = 0``. |
| `SET STATEMENT` | MariaDB and Percona Server: the settings before `FOR`, and the statement after it. See below. |
| Server objects | `CREATE`, `ALTER`, `DROP` or `RENAME` (the verb and the word of the object) of a user, role, function, procedure, event, trigger, server, tablespace, logfile, instance or resource. Also after a `DEFINER`, with or without brackets (`create definer = current_user() procedure p() ...`). |
| File and program functions | A call of `load_file`, `sys_exec`, `sys_eval`, `sys_get` or `sys_set` (each call tests the name of the function). |
| Waiting functions | A call of `sleep`, `benchmark`, `get_lock`, `release_lock`, `release_all_locks`, `is_free_lock`, `is_used_lock`, `master_pos_wait`, `source_pos_wait`, `wait_for_executed_gtid_set` or `wait_until_sql_thread_after_gtids`. So `select sleep(3600)` and `do sleep(3600)` are refused unless a rule names `sleep` there (`select sleep(*)`). |

</details>

> [!NOTE]
> **A user variable is no setting.** `set @role = 1` and `set @config = 1` pass, while `@@` (`set @@global.x = 1`) names a setting.

<details>
<summary>SET STATEMENT, and the read-only target in full</summary>

- **`SET STATEMENT name = value FOR statement`** (MariaDB, Percona Server): the settings before `FOR` are judged as those of `SET`, and the statement after `FOR` as a statement of its own, by every item of this list and by the read-only rule, so `set statement sql_mode = '' for kill 5` is refused as `kill 5` is, also under the rules `set ...` and `set statement sql_mode = * for ...`, and passes under `set statement sql_mode = * for kill *`. When its `FOR` cannot be found for certain (a bracket before it, `NEXT VALUE FOR` or `PREVIOUS VALUE FOR` in a value, a variable or a column named `for`, or a name that starts with `for.`, no `FOR`, or nothing after it that begins a statement), it is refused unless a rule writes out every word of the statement, and a read-only target refuses it all the same when a word follows a `FOR`.
- **On a read-only target** (the field `readOnly`, which a rule does not open; the refusal says `"update" can change data or the schema, and this target is read-only`, with the way out `set "readOnly": false on the target`, and a word rule that only such statements match gets the warning `allow[N]: this rule never allows anything: set "readOnly": false on the target`):
  - the same first words and the same `INTO` as for [postgres](postgres.md#what-a-read-only-target-also-refuses);
  - a `WITH`, `EXPLAIN`, `DESC` or `DESCRIBE` that holds a write, also `EXPLAIN ANALYZE UPDATE (t) ...`;
  - `BATCH`, `RECOVER`, `SPLIT` and `DISTRIBUTE` (TiDB) and `REVERT` (Vitess);
  - a `TRACE` (TiDB) or `VEXPLAIN` (Vitess) whose statement does not start with `SELECT`, `WITH`, `VALUES`, `TABLE` or a bracket, since both run it (`OPTIMIZE`, `REPAIR`, `ANALYZE`, `CHECKSUM`, `CACHE INDEX` and `LOAD INDEX` are refused here, because a read-only transaction does not stop them);
  - `INTO @name` fills a user variable and is not refused;
  - `SET STATEMENT ... FOR` is judged by the statement after `FOR`, and by its settings for a value of a sequence: `set statement sql_mode = '' for delete from t` is refused as `delete`;
  - what takes or sets a value of a sequence is refused too, since TiDB and Vitess do it in a read-only transaction: a call of `nextval` or `setval` (also with a schema, quoted, or with a space before the bracket), `NEXT VALUE FOR`, `NEXT VALUE FROM` and `NEXT 1000 VALUES FROM` (Vitess), and `s.nextval`, also quoted (MariaDB in Oracle mode). `PREVIOUS VALUE FOR` and `lastval` only read and pass.

</details>

## What you take on

> [!WARNING]
> **Some client words act on THIS machine, with your account.** A client word reads the rest of its line as arguments, so a rule such as `use ...` lets the agent choose them. A rule that names one of these gives the agent your account here for that word:
>
> - `system` runs a program here.
> - `source` reads a file here.
> - `tee` and `pager` write a file here or run a program here.
> - `edit` acts here too.
> - `connect` logs in again with the password of this target, at the host the agent names if the rule leaves it open.
> - `load data local` makes the client read a file of this machine and send it to the server.

> [!IMPORTANT]
> **`--local-infile=1` only for one call.** Only a call whose rule passed `LOAD DATA` with `local` gets it. The client then sends the file the server asks for, so trust the server too.

Most other items act on the database server. Never write a rule that opens a word you do not want the agent to have.

## Limits and the time limit

- **Rows.** The session sets `sql_select_limit` to 1000 rows and, unless `readOnly` is `false`, `SET SESSION TRANSACTION READ ONLY`.
- **Statement size.** At most 16384 bytes.
- **Output.** Past the output limit (256 KiB by default) plus 32 KiB, the program is stopped.
- **The time limit of the call** stops the client. ksproxy also sets it on the server for the session of the call:
  - **MariaDB 10.1 and later:** `max_statement_time`, in seconds.
  - **MySQL 5.7.8 and later, Percona Server and TiDB:** `max_execution_time`, in milliseconds.
  - **No setting** for an unknown or older server, and for Vitess. A smaller limit of the owner stays.
- **The agent cannot lift the limit:** `SET` of `max_execution_time` or `max_statement_time`, also `SET STATEMENT ... FOR`, is refused unless a rule names it.

> [!WARNING]
> **A statement the server limit does not cover may go on there** after the client is stopped. On MySQL and Percona Server `max_execution_time` covers only a `SELECT` that reads. Use a user that may only read, with a time limit of its own on the server.

> [!WARNING]
> **A long write can be left partly changed.** On MariaDB, and on a TiDB older than 6.4.0, the limit also stops a long write of a `"readOnly": false` target. InnoDB rolls it back. On a MariaDB table without transactions (MyISAM, Aria) the rows changed before the limit stay changed. Give such a write a long enough `timeout_seconds`, or run it outside ksproxy.

<details>
<summary>What each server's limit covers, and the options in detail</summary>

- **Output.** The reply shows each stream up to the limit.
- **The statement itself** is never changed or wrapped. The limit of MariaDB 10.1 and later stops every statement.
- **A smaller limit** that the owner set on the server or the account stays.
- **Fixed options.** `--no-defaults`, `--batch`, `--quick`, `--default-character-set=utf8mb4`, `--local-infile=0`, `--connect-timeout=10`, the [TLS options](#tls), and the statement as one argument.
- **MySQL and Percona Server:** `max_execution_time` covers only a `SELECT` that reads: not `DO`, not a `SELECT` that calls a function that changes data, not the statements inside a stored program, and not `INSERT ... SELECT` or `CREATE ... SELECT`.
- **TiDB 6.4.0 and later:** it covers only a statement that reads; on an older TiDB every statement. On MariaDB it covers every statement, so none goes on there.
- **Each server refuses the other's name,** so a server that the question did not recognise (also an older MySQL or MariaDB, or a version with a name ksproxy does not know) gets no setting, as before; Vitess gets none either, since it takes the name but does not pass it on.
- **A write that stays partly changed** is as when the statement fails in the middle for any other reason: the rest do not change.
- **`--default-character-set=utf8mb4`** makes the client read the statement as UTF-8 whatever the locale of `ksproxy start`; under a GBK, GB18030 or Big5 locale the client could otherwise read a backtick as part of the character before it.
- **`--local-infile=0`** stops the client from sending a file of this machine to the server (`--local-infile=1` only for a call described under [What you take on](#what-you-take-on)). **`--quick`** makes it print rows as they come instead of holding the whole result in memory.
- **The password** is only in the program's environment. `MYSQL_TEST_LOGIN_FILE` names a file in the call's empty private folder that does not exist, so a login file (`~/.mylogin.cnf`), which the MySQL client reads even with `--no-defaults`, cannot replace the password.
- **A password with a backslash, a tab, a newline or a NUL** is also hidden as the client writes it in batch mode (a backslash and a letter), and as it shows inside a JSON text of a row.

</details>

## A connection string and a user name from variables

The user name, the password or the whole string comes from a source, such as a command ([SECRETS.md](../SECRETS.md#a-secret-from-a-command)). The ways to write it, the refusals and what is hidden: [the shared part](../SQL-KINDS.md#a-connection-string-and-a-user-name-from-variables). Refused forms and what the string can never set: [postgres](postgres.md#a-connection-string-and-a-user-name-from-variables). MySQL only:

```json
{ "name": "crm-db", "credentials": { "uri": { "from": "secret", "key": "CRM_DB_URI" } }, "allow": ["show tables", "describe customers"] }
```

```json
{
  "name": "crm-db",
  "host": "db1.example.com",
  "database": "crm",
  "credentials": { "user": { "from": "secret", "key": "CRM_DB_USER" }, "password": { "from": "secret", "key": "CRM_DB_PASSWORD" } },
  "allow": ["show tables", "describe customers"]
}
```

- **The forms that are read.** `mysql://`, `mariadb://` and `mysql2://` (Rails); `mysql+DRIVER://` with `pymysql`, `mysqldb`, `mysqlconnector`, `aiomysql` or `asyncmy`; `jdbc:mysql://` and `jdbc:mariadb://`, where the user and the password may stand in `?user=` and `&password=`.
- **Port and client.** `port` is 3306 when the string names none. The string does not choose `client`.
- **`localhost` is refused** in a string without a `tunnel` or a `portforward` (`secret CRM_DB_URI names no server that ksproxy can use`). The client takes it as a socket file. Write `127.0.0.1`.
- **`tls` of the entry is the only switch.** A string that asks for more than the entry gives, when the entry names no `tls`, skips the target.

<details>
<summary>The TLS texts of a string, and the spellings that are read</summary>

- **`localhost` through a `tunnel`** is kept: the client connects to the loopback address of the tunnel with `--protocol=TCP`, and the route goes to `localhost` and the port of the string as the last server of the route sees them, as for a written `"host": "localhost"` with a tunnel. A written `"host": "localhost"` is kept as before.
- **`channel_binding`, `require_auth` and `gssencmode` are not used.** They are PostgreSQL options, and a string that holds them gets the note `not used`.
- **The reason for `localhost`:** the client takes `localhost` as the local socket file and drops the port, and a string never names a socket; any letter case and a trailing dot are refused too.
- **The TLS texts.** The client is not known when the string is read, so the texts after the `;` are fixed by the client and the tunnel:
- **`require`:** `asks for TLS; set "tls": "require" (the MariaDB client needs "verify")`. With `"client": "mariadb"` the text asks for `verify` in place, since the MariaDB client cannot require TLS without a check.
- **`require` through a tunnel:** `asks for TLS; set "tls": "require", or "prefer" with the MariaDB client`.
- **`verify` through a tunnel:** `asks for TLS; a checked certificate is not possible through a tunnel; name "tls": "require" or "prefer" to accept less`. This is the rule of a written entry, which refuses `verify` and `caFile` with a tunnel.
- **The spellings.** `ssl-mode=REQUIRED`, `VERIFY_CA` and `VERIFY_IDENTITY`, `sslmode`, `ssl=true`, `tls=skip-verify`, `useSSL` and `sslMode` of the `jdbc:` drivers and the other spellings are read and compared as `postgres` reads its options: a TLS option is one whose name holds `ssl`, `tls`, `cert`, `keystore` or `truststore`, or a key store or trust store option of the `jdbc:` drivers.
- **How they are read.** `ssl=true` and `tls=true` ask for `verify`, `tls=skip-verify` for `require`, and `useSSL=true` for `verify`: drivers differ in what these switches do, and ksproxy takes the stricter reading, so that it never checks less than the program the string was written for.
- **`trustServerCertificate`** lowers `useSSL=true` to `require` only in a `mariadb://` or `jdbc:mariadb` string, and only when each of its values is `true` or `1` in exactly this spelling; any other value, such as `yes` or `TRUE`, leaves `verify`.
- **A value that cannot be read, or a client certificate, is refused.**
- **A driver word** such as `srv` in `mysql+srv://` is refused, since it means another server than the one written there.
- **At a reconnect and through a tunnel** it is the same as for `postgres`: a new string can name another server, `ksproxy reconnect` says so (`now connects to another server (credentials.uri (secret CRM_DB_URI) changed)`), and the route goes to the host of the string. With a `portforward`, the server of the string must be the `to` of the port forward.

</details>

## Block rules

`block` is a list of rules, written like `allow`. A statement one of them matches is refused, whatever `allow` holds, also with `review`: it never goes to the reviewer. What a rule sees, the order, errors and warnings: [Block rules](../SQL-KINDS.md#block-rules) and [RULES.md](../RULES.md#block-rules).

```json
{
  "name": "crm-db-rw",
  "host": "crm-db.example.com",
  "database": "crm",
  "credentials": { "user": "agent_rw", "password": { "from": "secret", "key": "CRM_DB_RW_PASSWORD" } },
  "readOnly": false,
  "allow": ["select ...", "update customers set status = * where id = *"],
  "block": ["select \\* ...", "regex(.*password.*)"]
}
```

Here `ksproxy check mysql crm-db-rw "select * from customers"` is refused with `blocked for this target by the rule block[0]: select \* ...`, and `ksproxy check mysql crm-db-rw "select id, password from customers"` with the rule `block[1]`, while `select id from customers` is allowed by `select ...`.

- **A blocked statement** gets `blocked for this target by the rule block[N]: RULE`, short reason `blocked`, in a call and in `ksproxy check`. The client does not run.
- **Quotes.** A double-quoted text is a string, a name is in backticks. With `ANSI_QUOTES`, `drop table orders ...` does not see `drop table "orders"`.
- **A name that starts with digits** is written in backticks in a word rule; a `regex(...)` rule writes ``["`]?`` on both sides of it, or `.*`.
- **A comment** is refused by the reader before any rule.

> [!WARNING]
> A block rule is a list of words, so it is only as strong as `allow` is narrow. Block a table with a `regex(...)` rule in lower case, such as `regex(.*orders.*)`, and keep `readOnly` and a narrow `allow` as the main guards. The rights of the database user are under them.

<details>
<summary>What a block rule does not see: forms of MySQL and MariaDB only</summary>

The forms that are the same in every dialect are in [SQL-KINDS.md](../SQL-KINDS.md#what-a-block-rule-does-not-see). Each of these is pinned by a test.

- **An optional or extra word, and a list of names.** `delete from orders ...` does not block `delete low_priority from orders`, `delete ignore from orders` or `delete orders from orders`. `drop table orders ...` does not block `drop temporary table orders`, and `truncate orders ...` does not block `truncate table orders`.
- **A statement inside another.** `delete ...` does not block `with x as (select 1) delete from orders`, nor `call archive_orders()`, a procedure that deletes, nor `replace into orders ...`, which deletes the row it replaces. `update ...` does not block `insert into orders (id) values (1) on duplicate key update status = 'x'`, which updates a row. A function or a trigger that changes data is not seen either. To block a word wherever it stands among the words, write `regex(.*delete.*)`; that also blocks a word that holds it, such as `deleted_at`, and a string such as `'delete'`. For the word alone, write `regex((.* )?delete( .*)?)`.
- **A quoted name against a bare one.** `` `orders` `` is one word with its backticks, so `drop table orders` does not block `` drop table `orders` ``. On a server with `ANSI_QUOTES`, `"orders"` is a name too, and `drop table orders ...` does not block `drop table "orders"`. Write each form, or a `regex(...)` rule such as `` regex(drop table [`"]?orders[`"]?) ``.
- **The letter case of a name.** A name in backticks keeps its case: `` `Orders` `` is another word than `orders`. A `regex(...)` rule sees the words in lower case, so a pattern with capitals, such as `regex(.*ORDERS.*)`, never matches a bare word, and `ksproxy start` and `ksproxy check` warn for it.
- **A comment and white space.** A statement with a comment (`--`, `#`, `/* */` or `/*! */`) never runs, since the reader refuses it before any rule.
- **A number as a value.** `*` is one value: it does not take `0x1f`. `delete from orders where id = *` blocks `... where id = 5` and `... where id = -1`, but not `... where id = id`, `... where id = (1)` or `... where id = 1 or 1 = 1`, nor the other ways to write a number: `.5`, `1.`, `-(1)` and `1e0`.
- **A table kept safe.** `regex(.*orders.*)` blocks each example above that names `orders`. It also blocks more: every read of the table (`select * from orders`), a name that holds the word (`orders_archive`) and a string (`'orders'`). A quoted name keeps its letter case, so it does not see `` `Orders` ``, which a server where the letter case of a table name does not count reads as the same table; `regex(.*[Oo][Rr][Dd][Ee][Rr][Ss].*)` sees the name in any letter case. Neither sees a procedure, a view or a trigger that reaches the table without naming it.

</details>

## Examples

A MySQL or MariaDB database, through the `mysql` or `mariadb` client. A result holds at most 1000 rows.

**Read-only:** read customers.

```json
{
  "name": "crm-db",
  "host": "crm-db.example.com",
  "database": "crm",
  "credentials": { "user": "agent_ro", "password": { "from": "secret", "key": "CRM_DB_PASSWORD" } },
  "caFile": "~/certs/db-ca.pem",
  "description": "crm database, read only",
  "allow": ["show tables", "describe customers", "select \\* from customers where id = *"]
}
```

- **Can do:** list the tables, see the columns of `customers`, and read one customer by id.
- **Allowed:** `ksproxy check mysql crm-db "select * from customers where id = 7"`
- **Refused:** `ksproxy check mysql crm-db "select * from customers where id = 7 or 1 = 1"`: the statement has more words than the rule.
- **Safety:** use a user with `SELECT` rights only. The server stops a plain `SELECT` at the time limit, but another statement may go on there, so a user that may only read, with a time limit of its own on the server, is the real guard.

**Read and write:** tickets may be assigned and closed.

```json
{
  "name": "crm-db-rw",
  "host": "crm-db.example.com",
  "database": "crm",
  "credentials": { "user": "agent_rw", "password": { "from": "secret", "key": "CRM_DB_RW_PASSWORD" } },
  "caFile": "~/certs/db-ca.pem",
  "client": "mariadb",
  "readOnly": false,
  "description": "crm database, may assign and close tickets",
  "allow": [
    "select \\* from tickets where id = *",
    "update tickets set assignee = * where id = *",
    "update tickets set status = 'closed' where id = *"
  ]
}
```

- **Can do:** read one ticket, set its assignee, or close it.
- **Allowed:** `ksproxy check mysql crm-db-rw "update tickets set assignee = 'ops-team' where id = 7"`
- **Refused:** `ksproxy check mysql crm-db-rw "delete from tickets where id = 7"`: no rule allows `delete`.
- **Safety:** give `agent_rw` only `SELECT` and `UPDATE` of the `assignee` and `status` columns of `tickets`. `"client": "mariadb"` runs the `mariadb` program instead of `mysql`.

**Another example:** a MariaDB server, checked certificate, any read.

```json
{
  "name": "crm-maria",
  "host": "crm-db.example.com",
  "database": "crm",
  "credentials": { "user": "agent_ro", "password": { "from": "secret", "key": "CRM_DB_PASSWORD" } },
  "client": "mariadb",
  "tls": "verify",
  "caFile": "~/certs/db-ca.pem",
  "description": "crm database on MariaDB, checked certificate, read only",
  "allow": ["show tables", "select ...", "explain ..."]
}
```

- **Can do:** list the tables, run any `select`, and `explain` a read. With `"client": "mariadb"` only `verify` or `prefer` can be written: `require` skips the target.
- **Allowed:** `ksproxy check mysql crm-maria "explain select * from customers where id = 7"`
- **Refused:** `ksproxy check mysql crm-maria "select sleep(3600)"`: `...` names no function, so a waiting function is refused.
- **Refused:** `ksproxy check mysql crm-maria "select * into outfile '/tmp/x' from customers"`: `INTO OUTFILE` writes a file on the database server.
- **Refused:** `ksproxy check mysql crm-maria "explain delete from customers where id = 7"`: the target is read-only, and `explain` holds a write.
- **Safety:** with `verify` and a `caFile`, the CA and the host name are checked. Without a `caFile` a MariaDB client of 11.4 or later may accept a certificate on the password proof alone.

**Another example:** the whole connection string is remembered, and nothing about the server is in the file.

```json
{
  "name": "crm-uri",
  "credentials": { "uri": { "from": "secret", "key": "CRM_DB_URI" } },
  "description": "crm database, address and login from the string CRM_DB_URI",
  "allow": ["show tables", "describe customers", "select count(\\*) from customers"]
}
```

- **Can do:** list the tables, see the columns of `customers`, and count its rows. The string holds the server, the user, the password and the database, so ksproxy hides all of them.
- **Allowed:** `ksproxy check mysql crm-uri "select count(*) from customers"`
- **Refused:** `ksproxy check mysql crm-uri "select * from customers"`: no rule allows reading the rows.
- **Safety:** write `127.0.0.1` in the string, not `localhost`, which is refused without a tunnel. Write `@ : / ? # % & +` in a user name or password as `%40 %3A %2F %3F %23 %25 %26 %2B`.

**Another example:** a block rule keeps two columns out of reach, and one write.

```json
{
  "name": "crm-guard",
  "host": "crm-db.example.com",
  "database": "crm",
  "credentials": { "user": "agent_rw", "password": { "from": "secret", "key": "CRM_DB_RW_PASSWORD" } },
  "readOnly": false,
  "description": "crm database, reads and updates, but no email, password or status",
  "allow": ["select ...", "update customers set ..."],
  "block": ["update customers set status ...", "select \\* ...", "regex(.*(email|password).*)"]
}
```

- **Can do:** read named columns but not `email` or `password`, and update the other columns of `customers`, but not `status`. `select *` is blocked, since it would bring `email` and `password`.
- **Allowed:** `ksproxy check mysql crm-guard "update customers set name = 'x' where id = 7"`
- **Refused:** `ksproxy check mysql crm-guard "update customers set status = 'closed' where id = 7"`: `block[0]` refuses it, whatever `allow` holds.
- **Refused:** `ksproxy check mysql crm-guard "select email from customers"`: `block[2]` sees the word `email` anywhere.
- **Safety:** `update customers set name = 'x', status = 'closed' ...` is not seen by `block[0]`, which sees `status` only right after `set`; the `regex(...)` rule is the wider form. Keep the real limit in the rights of the user ([Block rules](#block-rules)).

**Another example:** a database that only `bastion1` can reach.

```json
{
  "name": "crm-via",
  "host": "192.0.2.5",
  "database": "crm",
  "credentials": { "user": "agent_ro", "password": { "from": "secret", "key": "CRM_DB_PASSWORD" } },
  "tls": "prefer",
  "tunnel": {
    "host": "bastion1"
  },
  "description": "crm database through bastion1, read only",
  "allow": ["show tables", "describe customers", "select \\* from customers where id = *"]
}
```

- **Can do:** the same reads as the first example, through `bastion1` ([TUNNELS.md](../TUNNELS.md)). The client connects to a loopback port of `start`.
- **Allowed:** `ksproxy check mysql crm-via "select * from customers where id = 7"`
- **Refused:** `ksproxy check mysql crm-via "select * from customers"`: the rule needs `where id = *`.
- **Safety:** `"tls": "verify"`, and a `caFile`, are refused with a tunnel, because the client checks the certificate against `127.0.0.1`.
