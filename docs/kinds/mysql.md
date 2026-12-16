# The mysql kind

A `mysql` target is a MySQL or MariaDB database, reached with the `mysql` or `mariadb` client. The agent sends one statement with the `mysql_query` tool, and the word for `ksproxy check` is `mysql`. What every service kind has in common is in [SERVICES.md](../SERVICES.md#what-every-service-kind-has-in-common), and the rule tokens are in [RULES.md](../RULES.md#rule-tokens). The [README](../../README.md#targets-and-rules) has the short version of every kind. What these kinds do not protect against is in [SERVICES.md](../SERVICES.md#what-these-kinds-do-not-protect-against).

**Contents**

- [Reference](#reference)
- [Block rules](#block-rules)
- [Examples](#examples)

## Reference

MySQL and MariaDB.

```json
{
  "targets": {
    "mysql": [
      {
        "name": "crm-db",
        "host": "crm-db.internal.example",
        "port": 3306,
        "database": "crm",
        "user": "agent_ro",
        "passwordEnv": "CRM_DB_PASSWORD",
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

The fields are those of `postgres`, with the default `port` 3306 and one more: `client` is `mysql` (the default) or `mariadb`, and it names the program to run.

- **The question when the target opens.** As for `postgres`, `select version()` once, for every `tls` mode. A read-only target on TiDB or Vitess gets the WARN line `this server does not hold read-only: use an account that may only read`: TiDB takes `SET SESSION TRANSACTION READ ONLY` only with `tidb_enable_noop_functions` on, and then writes all the same; Vitess takes it and writes. With the setting off, TiDB refuses every call of a read-only target with `noop implementation`; `ksproxy doctor` then names `tidb_enable_noop_functions` and says that TiDB, once it is on, writes all the same, so the account must be one that may only read. ksproxy reads the name in the answer: `-TiDB-`, `-Vitess` and `-MariaDB`. A Vitess whose `mysql-server-version` was set without `-Vitess` is not recognised.
- **TLS.** `tls` and `caFile` work as for `postgres`, with the same defaults (`prefer`, or `verify` with a `caFile`) and the same check when the target opens. The program that `client` names can be either client: on Debian and Ubuntu, `mysql` is the MariaDB client. So for every `tls` mode, ksproxy first runs the program with `--version` when the target opens, and picks the options by what it says. When the program cannot say its version, the target is `SKIPPED` with `could not run PROGRAM --version`. For `prefer` the way-out line is `ksproxy reads the version of the client to choose its TLS options; check that PROGRAM runs`, and for `verify` and `require` it also says `or set "tls" to "prefer"`.
  - **The MySQL client:** `--ssl-mode=VERIFY_IDENTITY` for `verify`, `--ssl-mode=REQUIRED` for `require`, and `--ssl-ca=FILE` for `caFile`. These need MySQL 5.7.11 or later.
  - **The MariaDB client:** `--ssl --ssl-verify-server-cert` for `verify`, and `--ssl-ca=FILE` for `caFile`. `require` is refused: the MariaDB client requires TLS only when it checks the certificate, and otherwise goes on in plain text when the server offers no TLS. Such a target is `SKIPPED` with `the MariaDB client cannot require TLS without a check`; write `verify` (with `caFile`) or `prefer`. Through a `tunnel` it is refused too, but `verify` cannot be used there, so the way-out line is `set "tls" to "prefer": through a tunnel "verify" cannot be used, and the MariaDB client cannot require TLS without a check`.
  - **`prefer`:** the MySQL client gets no TLS option, and uses TLS when the server offers it. The MariaDB client gets `--ssl --skip-ssl-verify-server-cert`: it uses TLS when the server offers it, without a check of the certificate, and plain text when the server offers no TLS. A MariaDB client of 11.4 or later needs these options, because without a TLS option it requires TLS and checks the certificate, so it could not connect to a server without TLS. `prefer` runs no TLS check when the target opens.
  - **`verify` without `caFile` on a MariaDB client of 11.4 or later:** when that client cannot check the certificate against the CAs of this system, it still accepts the certificate when the server proves that it knows the password. This is MariaDB's own check, and it does not check the CA or the host name. Name the CA in `caFile` to have the CA and the host name checked: with a CA file (`caFile`, or the bundle of the extra CAs when one is set) that client refuses a certificate the CA did not sign, whatever the password.
  - **Without `caFile`,** both clients use the CAs of this system, as their TLS library finds them. When an extra CA file is set and the target is `verify`, they use the bundle of the extra CAs through `--ssl-ca` instead (see [Trusting a proxy's CA](../SERVICES.md#trusting-a-proxys-ca)).
- **Flag and label.** `ksproxy start --mysql a,b`. Label `my`.
- **Tunnel.** `tunnel` is allowed. The client connects to `127.0.0.1` and a loopback port of `start` over TCP. `"tls": "verify"`, and a `caFile`, which makes `verify` the default, are refused in the inventory with a reason, because the client checks the certificate against `127.0.0.1`; `prefer` (the default without `caFile`) works. See [TUNNELS.md](../TUNNELS.md#what-each-kind-does).
- **Port forward.** `portforward` takes the place of `host`, `port` and `tunnel`: the host and port come from the `to` of the port forward. See [TUNNELS.md](../TUNNELS.md#the-portforwards-section).
- **Tool.** `mysql_query { target, query, timeout_seconds? }`.
- **Words and rules.** As for `postgres`, with the quotes of MySQL: `'...'` and `"..."` are strings, and `` `...` `` is a quoted name. Rules:
  - `show tables` allows exactly that statement.
  - `describe customers` allows exactly that statement. A `*` after `describe` can never match, as a table name is not a value.
  - `select \* from customers where id = *` allows `select * from customers where id = 7`. Write `\*` for the SQL star in the rule, and `\\*` in the file.
  - The warning for a bare `*` after `select` or `(` is the same as for `postgres`.
- **What one `*` matches, and regex rules.** The same as for `postgres`: one value, a number or one string in single quotes, never a name, so `where id = *` allows `where id = -1` and refuses `where id = id`. A quoted name in backticks (`` `id` ``) is not a value, and neither is `"id"`, which is a string by default but a name when the server runs with `ANSI_QUOTES`. A regex rule with `.*`, `.+` or a `[^...]` class without `'` gets the same warning; write `'[^']*'` for one quoted string.
- **Fixed refusals** (none is reviewed). They come after the block list of [Block rules](#block-rules), and they are judged as for `postgres`: the reader refuses whatever the rules say, and each item of the kind's list is passed by a rule that writes out every word the item tests, at the place where the statement has it; a word that `*` or `...` took, or a part of a regex that is not written out, names nothing.
  - the reader: what the `postgres` reader refuses, with the quotes of MySQL, and also a `#` comment, a `/*! ... */` comment, and a line break in a statement that starts with a word of the `mysql` client (the list below), with `a statement that starts with a word of the mysql client ("WORD") is one line: write it without a line break`. The client reads such a word as its own command at the start of a line when no statement is pending, and the rest of the line as its arguments, so a statement that starts with a word of the mysql client is one line, and no rule opens a second line after it. In a statement that starts with another word, such a word at the start of a later line is a word of that statement, as before (`select a,` and then a line `status from t`). A line ends at LF or CR; a form feed and the other control characters, a `;` before the end (`use shop; drop table orders`) and a backslash (`\G`) are refused anyway;
    - **A number that touches a word** is refused, as for `postgres`, with `a number that touches a word is not allowed (2fa_codes): write a space after the number, or, when it is a name, quote it with backticks` (`number touches a word` in the log). MySQL and MariaDB end a number with a `.` or an exponent before the letters after it, and read a keyword there. Digits with letters right after them are a plain name for them, but ksproxy refuses these too, so **a name such as `2fa_codes` or `3d_models` needs backticks**, in a statement and in a rule: ``select \* from `2fa_codes` where id = *``. A name with `_` right after the digits (`2024_sales`) and a name that starts with a letter (`t1`, `utf8mb4`) need none. A rule of the inventory with such a name and no quotes is an error at the start, with the same text after `allow[N]: ` or `block[N]: `; a `regex(...)` rule gets no error: one that writes such a name without backticks matches only when the pattern also lets the quotes through, so look through yours. A block rule of that kind gets a [warning](#block-rules);
    - **A `[` outside quotes** is refused with `"[" is not allowed outside a quoted text: a MariaDB server with MSSQL in its sql_mode reads [...] as one quoted name; write a name in backticks` (`square bracket` in the log). In that mode `[...]` is a quoted name with any character in it, a quote or a word such as `for` too, so ksproxy would read other words than the server. No statement of MySQL, MariaDB, TiDB or Vitess needs one: a JSON path (`'$[0]'`), a vector and a pattern stand in quotes, and these pass. A word rule of the inventory with a `[` outside quotes is an error at the start, with the same text after `allow[N]: ` or `block[N]: `;
  - a first word that the `mysql` client takes as its own command (`system`, `source`, `delimiter`, `tee`, `notee`, `pager`, `nopager`, `edit`, `use`, `connect`, `charset`, `warnings`, `nowarning`, `prompt`, `rehash`, `status`, `help`, `quit`, `exit`, `go`, `ego`, `print`, `resetconnection`, `query_attributes`, `ssl_session_data_print`, `clear`, `?`) (the first word: `use shop` passes it);
  - `LOAD DATA` and `LOAD XML` (`load` and `data` or `xml`, and the word `local` when the statement has it before `infile`);
  - `INTO OUTFILE`, `INTO DUMPFILE`, and `DATA DIRECTORY` or `INDEX DIRECTORY` (both words of each pair);
  - `HANDLER`, `INSTALL`, `UNINSTALL`, `SHUTDOWN`, `RESTART`, `RESET`, `PURGE`, `CHANGE`, `START`, `STOP`, `KILL`, `FLUSH`, `GRANT`, `REVOKE`, `CLONE`, `BINLOG` and `IMPORT`, and of TiDB `BACKUP`, `RESTORE`, `FLASHBACK`, `ADMIN`, `CANCEL`, `TRAFFIC`, `PLAN`, `QUERY` and `RECOMMEND`, as the first word (`flush tables` passes it);
  - transaction control and prepared statements: `BEGIN`, `COMMIT`, `ROLLBACK`, `SAVEPOINT`, `RELEASE`, `LOCK`, `UNLOCK`, `PREPARE`, `EXECUTE`, `DEALLOCATE`, `XA`;
  - `SET` with `GLOBAL`, `PERSIST`, `PERSIST_ONLY`, `PASSWORD`, `TRANSACTION`, `TRANSACTION_READ_ONLY`, `TX_READ_ONLY`, `ROLE` (also `SET DEFAULT ROLE`), `MAX_EXECUTION_TIME`, `MAX_STATEMENT_TIME`, or TiDB's `CONFIG` and `BINDING`, also as a quoted name (``set `transaction_read_only` = 0``) (`set` and each such word); a user variable of such a name, as `set @role = 1` or `set @config = 1`, is no setting and passes, while `@@` (`set @@global.x = 1`) names a setting;
  - `SET STATEMENT name = value FOR statement` (MariaDB, Percona Server): the settings before `FOR` are judged as those of `SET`, and the statement after `FOR` as a statement of its own, by every item of this list and by the read-only rule, so `set statement sql_mode = '' for kill 5` is refused as `kill 5` is, also under the rules `set ...` and `set statement sql_mode = * for ...`, and passes under `set statement sql_mode = * for kill *`. When its `FOR` cannot be found for certain (a bracket before it, `NEXT VALUE FOR` or `PREVIOUS VALUE FOR` in a value, a variable or a column named `for`, or a name that starts with `for.`, no `FOR`, or nothing after it that begins a statement), it is refused unless a rule writes out every word of the statement, and a read-only target refuses it all the same when a word follows a `FOR`;
  - `CREATE`, `ALTER`, `DROP` or `RENAME` (the verb and the word of the object) of a user, role, function, procedure, event, trigger, server, tablespace, logfile, instance or resource, also after a `DEFINER`, with or without brackets (`create definer = current_user() procedure p() ...`);
  - a call of `load_file`, `sys_exec`, `sys_eval`, `sys_get` or `sys_set` (each call tests the name of the function);
  - a call of `sleep`, `benchmark`, `get_lock`, `release_lock`, `release_all_locks`, `is_free_lock`, `is_used_lock`, `master_pos_wait`, `source_pos_wait`, `wait_for_executed_gtid_set` or `wait_until_sql_thread_after_gtids`, so `select sleep(3600)` and `do sleep(3600)` are refused unless a rule names `sleep` there (`select sleep(*)`);
  - on a read-only target (the field `readOnly`, which a rule does not open; the refusal says `set "readOnly": false on the target`, and a word rule that only such statements match gets the warning `allow[N]: this rule never allows anything: set "readOnly": false on the target`): the same first words and the same `INTO` as for `postgres`; a `WITH`, `EXPLAIN`, `DESC` or `DESCRIBE` that holds a write, also `EXPLAIN ANALYZE UPDATE (t) ...`; and `BATCH`, `RECOVER`, `SPLIT` and `DISTRIBUTE` (TiDB) and `REVERT` (Vitess); a `TRACE` (TiDB) or `VEXPLAIN` (Vitess) whose statement does not start with `SELECT`, `WITH`, `VALUES`, `TABLE` or a bracket, since both run it (`OPTIMIZE`, `REPAIR`, `ANALYZE`, `CHECKSUM`, `CACHE INDEX` and `LOAD INDEX` are refused here, because a read-only transaction does not stop them). `INTO @name` fills a user variable and is not refused. `SET STATEMENT ... FOR` is judged by the statement after `FOR`, and by its settings for a value of a sequence: `set statement sql_mode = '' for delete from t` is refused as `delete`. What takes or sets a value of a sequence is refused too, since TiDB and Vitess do it in a read-only transaction: a call of `nextval` or `setval` (also with a schema, quoted, or with a space before the bracket), `NEXT VALUE FOR`, `NEXT VALUE FROM` and `NEXT 1000 VALUES FROM` (Vitess), and `s.nextval`, also quoted (MariaDB in Oracle mode); `PREVIOUS VALUE FOR` and `lastval` only read and pass.
- **Never reviewed.** Every refusal above.
- **What you take on.** Most items act on the database server. A client word reads the rest of its line as its arguments, so a rule such as `use ...` lets the agent choose them. Some items act on THIS machine, with your account: the client words `system` (runs a program here), `source` (reads a file here), `tee` and `pager` (write a file here or run a program here), `edit`, `connect` (logs in again with the password of this target, at the host that the agent names when the rule leaves the host open), and `load data local`, which makes the client read a file of this machine and send it to the server. A rule that names one of them gives the agent your account on this machine for that word. For a call whose rule passed `LOAD DATA` with the word `local`, and for no other call, the client runs with `--local-infile=1`; while it is on, the client sends the file that the server asks for, so trust the server as well.
- **Installed on the machine.** `mysql` or `mariadb`, as `client` says, found on the `PATH` of `ksproxy start`; for `verify` and `require` the MySQL client 5.7.11 or later, and for `verify` any MariaDB client. `KSPROXY_MYSQL` may name another program.
- **Limits.** The client runs with `--no-defaults`, `--batch`, `--quick`, `--default-character-set=utf8mb4`, `--local-infile=0` (`--local-infile=1` only for a call described under "What you take on") and `--connect-timeout=10`, the TLS options (see "TLS"), and the statement as one argument. `--default-character-set=utf8mb4` makes the client read the statement as UTF-8 whatever the locale of `ksproxy start`; under a GBK, GB18030 or Big5 locale the client could otherwise read a backtick as part of the character before it. `--local-infile=0` stops the client from sending a file of this machine to the server, and `--quick` makes it print rows as they come instead of holding the whole result in memory. The password is only in the program's environment. `MYSQL_TEST_LOGIN_FILE` names a file in the call's empty private folder that does not exist, so a login file (`~/.mylogin.cnf`), which the MySQL client reads even with `--no-defaults`, cannot replace the password. The session sets `sql_select_limit` to 1000 rows and, unless `readOnly` is `false`, `SET SESSION TRANSACTION READ ONLY`. The statement is at most 16384 bytes. When one stream grows past the output limit (256 KiB by default) plus a fixed margin of 32 KiB the program is stopped, and the reply shows each stream up to the output limit. A password with a backslash, a tab, a newline or a NUL is also hidden as the client writes it in batch mode (a backslash and a letter), and as it shows inside a JSON text of a row.
- **The time limit on the server.** The call's time limit stops the client, and ksproxy also sets it on the server for the session of the call, by the name the server knows, which the question at open found: `max_statement_time` in seconds on MariaDB 10.1 and later, which stops every statement, and `max_execution_time` in milliseconds on MySQL 5.7.8 and later, Percona Server and TiDB. A smaller limit that the owner set on the server or the account stays. Each server refuses the other's name, so a server that the question did not recognise (also an older MySQL or MariaDB, or a version with a name ksproxy does not know) gets no setting, as before; Vitess gets none either, since it takes the name but does not pass it on. The statement itself is never changed or wrapped. On MySQL and Percona Server `max_execution_time` covers only a `SELECT` that reads: not `DO`, not a `SELECT` that calls a function that changes data, not the statements inside a stored program, and not `INSERT ... SELECT` or `CREATE ... SELECT`; on TiDB 6.4.0 and later it covers only a statement that reads, and on an older TiDB every statement. A statement that it does not cover (on MariaDB: none) may go on at the server after the client is stopped; the functions that can wait without end are refused above unless a rule names them. On MariaDB, and on a TiDB older than 6.4.0, the limit also stops a long write of a target with `"readOnly": false` at the server, not only the client: on a table with transactions, such as InnoDB, the server rolls the statement back and nothing of it stays, but on a MariaDB table without transactions (MyISAM, Aria) the rows that it changed before the limit stay changed and the rest do not, so such a table can be left partly changed, as when the statement fails in the middle for any other reason. Give such a write a `timeout_seconds` long enough, or run it outside ksproxy. The agent cannot lift the limit for its statement: `SET` of `max_execution_time` or `max_statement_time`, also `SET STATEMENT ... FOR`, is refused unless a rule names the setting.

### A connection string and a user name from variables

`uriEnv` and `userEnv` work as for `postgres`: the user name, the password or the whole connection string comes from a variable, and a variable can come from a command (see [SECRETS.md](../SECRETS.md#a-secret-from-a-command)). The rules of the entry, the checks of every part, the texts, what is hidden and what the string can never set are the same as in [postgres](postgres.md#a-connection-string-and-a-user-name-from-variables), with these differences:

```json
{ "name": "crm-db", "uriEnv": "CRM_DB_URI", "allow": ["show tables", "describe customers"] }
```

```json
{
  "name": "crm-db",
  "host": "db1.example.test",
  "database": "crm",
  "userEnv": "CRM_DB_USER",
  "passwordEnv": "CRM_DB_PASSWORD",
  "allow": ["show tables", "describe customers"]
}
```

- **The forms that are read.** `mysql://`, `mariadb://` and `mysql2://` (Rails); `mysql+pymysql://` and the other drivers `pymysql`, `mysqldb`, `mysqlconnector`, `aiomysql` and `asyncmy` after a `+` (a word such as `srv` in `mysql+srv://` is refused, since it means another server than the one written there); `jdbc:mysql://` and `jdbc:mariadb://`, where the user and the password may stand in `?user=` and `&password=`. `port` is 3306 when the string names none, and `client` is still written in the entry: the string does not choose the client.
- **TLS.** As for `postgres`, `tls` of the entry is the only switch, and a string that asks for more than the entry gives, when the entry does not name `tls`, skips the target. The client is not known when the string is read, so the texts after the `;` are fixed by the client and the tunnel:
  - `require`: `asks for TLS; set "tls": "require" (the MariaDB client needs "verify")`. With `"client": "mariadb"` the text asks for `verify` in place, since the MariaDB client cannot require TLS without a check.
  - `require` through a tunnel: `asks for TLS; set "tls": "require", or "prefer" with the MariaDB client`.
  - `verify` through a tunnel: `asks for TLS; a checked certificate is not possible through a tunnel; name "tls": "require" or "prefer" to accept less`. This is the rule of a written entry, which refuses `verify` and `caFile` with a tunnel.
  - `ssl-mode=REQUIRED`, `VERIFY_CA` and `VERIFY_IDENTITY`, `sslmode`, `ssl=true`, `tls=skip-verify`, `useSSL` and `sslMode` of the `jdbc:` drivers and the other spellings are read and compared as `postgres` reads its options: a TLS option is one whose name holds `ssl`, `tls`, `cert`, `keystore` or `truststore`, or a key store or trust store option of the `jdbc:` drivers. `ssl=true` and `tls=true` ask for `verify`, `tls=skip-verify` for `require`, and `useSSL=true` for `verify`: drivers differ in what these switches do, and ksproxy takes the stricter reading, so that it never checks less than the program the string was written for. Only in a `mariadb://` or `jdbc:mariadb` string does `trustServerCertificate` lower `useSSL=true` to `require`, and only when each of its values is `true` or `1` in exactly this spelling; any other value, such as `yes` or `TRUE`, leaves `verify`. A value that cannot be read, or a client certificate, is refused.
- **`localhost` is refused in a string without a `tunnel` or a `portforward`**, in any letter case and with a trailing dot too: `CRM_DB_URI names no server that ksproxy can use`. The `mysql` client takes the host `localhost` as the local socket file and drops the port, and a string never names a socket. Write `127.0.0.1` in the string. **Through a `tunnel` it is kept:** the client then connects to the loopback address of the tunnel with `--protocol=TCP`, and the route goes to `localhost` and the port of the string as the last server of the route sees them, as for a written `"host": "localhost"` with a tunnel. A written `"host": "localhost"` is kept as before.
- **`channel_binding`, `require_auth` and `gssencmode` are not used** on `mysql`: they are PostgreSQL options, and a string that holds them gets the note `not used`.
- **At a reconnect and through a tunnel** it is the same as for `postgres`: a new string can name another server, `ksproxy reconnect` says so (`now connects to another server (CRM_DB_URI changed)`), and the route goes to the host of the string. With a `portforward`, the server of the string must be the `to` of the port forward.

## Block rules

`block` is a list of rules, written like the rules of `allow`. A statement that one of them matches is refused, whatever `allow` holds, also on a target with `review`: it is never sent to the reviewer. Without `block`, or with `[]`, every statement is decided as before. What is the same for every kind is in [RULES.md](../RULES.md#block-rules).

```json
{
  "name": "crm-db-rw",
  "host": "crm-db.example.com",
  "database": "crm",
  "user": "agent_rw",
  "passwordEnv": "CRM_DB_RW_PASSWORD",
  "readOnly": false,
  "allow": ["select ...", "update customers set status = * where id = *"],
  "block": ["select \\* ...", "regex(.*password.*)"]
}
```

Here `ksproxy check mysql crm-db-rw "select * from customers"` is refused with `blocked for this target by the rule block[0]: select \* ...`, and `ksproxy check mysql crm-db-rw "select id, password from customers"` with the rule `block[1]`, while `select id from customers` is allowed by `select ...`.

- **What a block rule sees.** The same words as an `allow` rule, matched the same way: the statement as the reader reads it, with an unquoted word in lower case, a quoted string or name as one word as written, and each punctuation mark as a word of its own. In a word rule, `*` is one value, `\*` the SQL star and `...` the rest. A `regex(...)` rule sees the words joined by single spaces; there `.` also matches a line break. A block rule names nothing: it only refuses. A double-quoted text is a string by default, and a name is quoted with backticks; but on a server that runs with `ANSI_QUOTES`, `"orders"` is a name, as said under [Reference](#reference), and `drop table orders ...` does not see `drop table "orders"` there.
- **When.** The reader comes first: a statement that it refuses, such as one with a comment or a second statement, gets the text of the reader. Then the block list. Then the fixed refusals, read-only and the rules, as without the list. So a blocked statement gets `blocked for this target by the rule block[N]: RULE`, with the short reason `blocked`, in a call of a session and in `ksproxy check` alike, and the client does not run.
- **Errors.** A word rule that the reader refuses, such as one with a comment, a backslash or a `$`, is an inventory error, `block[N]: ` and the text of the reader, as for an `allow` rule: such a rule could never match.
- **Warnings.** `ksproxy start` and `ksproxy check` warn for a block word rule with a bare `*` right after `select` or `(` (`block[N]: "*" matches one value here (a number or a quoted string); write \* for the SQL star`) or a `*` where only a name can stand (`block[N]: "*" after FROM, JOIN, INTO, UPDATE, TABLE or DESCRIBE matches one value, never a name, so this rule can never match; write the name, or use a regex(...) rule`). They also warn for a slow pattern, and for an `allow` rule that a block rule makes useless, only when that is sure: for two rules with the same text, or for two word rules where the block rule has the same words as the `allow` rule (in lower case, with any white space), or its first words and then `...`. A `*` of a block rule takes only a value, so it counts only where the `allow` rule has a `*` too; the block rule `select *` blocks `select 1`, but the `allow` rule `select 1` gets no such warning from it.
- **The warning for capitals.** A `regex(...)` block rule with a capital letter gets `block[N]: the statement is matched in lower case outside quotes, so the capital letters of this pattern match only inside a quoted text; write the words in lower case`. The reader makes every word outside quotes lower case, and a pattern is matched with the letter case it writes, so `regex(DELETE FROM orders.*)` blocks nothing: `DELETE FROM orders` is read as `delete from orders`. It is a warning, not an error, because a capital can still match a quoted text, such as `'SECRET'`. A capital counts when the pattern writes it as a letter (`D`, `\x44`, an escaped letter such as `\P` or `\A`, which a pattern without flags matches as that letter), or in a class that holds it and not its small letter (`[A-Z]`, not `[A-Za-z]`). It does not count in a quoted part that the pattern writes (from `'`, `"` or a backtick to the next one, ended by `|` too), in a group that turns off the letter case such as `(?i:...)`, in a class that starts with `^`, and in `\S`, `\W`, `\D` and `\B`, which are not letters. The check may warn for a pattern that is right, and it may miss a capital that never matches: for example a letter written as an octal code, such as `\101`, or a capital after a quote that the pattern writes inside a look-ahead or a look-behind, or in a group taken `{0}` times, such as `regex((?!')DELETE .*)`, which the check reads as the start of a quoted part.
- **The warning for a name that starts with a digit.** The reader takes a name such as `2fa_codes` only in quotes, so a `regex(...)` block rule that writes it without them gets `block[N]: this pattern writes a name that starts with digits and then letters, which a statement can hold only in quotes; write the quotes, or a class that holds them, right beside the name; with ".*" on both sides it needs no change`. `regex(select .* from 2fa_codes.*)` does not see a `select` from that table. Write `` `2fa_codes` `` with its quotes, or a class such as ``["`]?`` on both sides of it. It is a warning, not an error, and it also comes for `regex(.*2fa_codes.*)`, which sees the name in quotes and needs no change. Digits in a class or a count (`[0-9a-f]`, `\d`, `{2}`), in a quoted part that the pattern writes (from `'`, `"` or a backtick to the next one), a whole number (`0xff`, `1h`), digits with `_` after them (`2024_sales`), and digits right after a letter or a class get none. The check looks at what stands before the name, not after it.
- **A long statement.** A `regex(...)` block rule blocks every statement whose words, joined by single spaces, are longer than 1000 characters, because a pattern is not tried on a longer one (see [RULES.md](../RULES.md#block-rules)). A statement may be up to 16384 bytes, so one `regex(...)` block rule refuses every long `insert`. A word rule is tried on a statement of any length.
- **Fields.** `readOnly` and the read-only transaction are not changed: a blocked statement is refused before them, and any other statement is decided as without the list.

### What a block rule does not see

A block rule is a list of words, so it is only as strong as `allow` is narrow. It matches the words of the statement as written, and SQL has many ways to write the same thing. With a wide `allow`, the same thing can often be done in a form that the block rule does not see. The forms below are examples, not every form; each is pinned by a test:

- **An optional or extra word, and a list of names.** `delete from orders ...` does not block `delete low_priority from orders`, `delete ignore from orders` or `delete orders from orders`. `drop table orders ...` does not block `drop temporary table orders`, and `truncate orders ...` does not block `truncate table orders`.
- **A statement inside another.** `delete ...` does not block `with x as (select 1) delete from orders`, nor `call archive_orders()`, a procedure that deletes, nor `replace into orders ...`, which deletes the row it replaces. `update ...` does not block `insert into orders (id) values (1) on duplicate key update status = 'x'`, which updates a row. A function or a trigger that changes data is not seen either. To block a word wherever it stands among the words, write `regex(.*delete.*)`; that also blocks a word that holds it, such as `deleted_at`, and a string such as `'delete'`. For the word alone, write `regex((.* )?delete( .*)?)`.
- **A quoted name against a bare one.** `` `orders` `` is one word with its backticks, so `drop table orders` does not block `` drop table `orders` ``. On a server with `ANSI_QUOTES`, `"orders"` is a name too, and `drop table orders ...` does not block `drop table "orders"`. Write each form, or a `regex(...)` rule such as `` regex(drop table [`"]?orders[`"]?) ``.
- **A name with its database.** `shop.orders` is three words, `shop`, `.` and `orders`, so `delete from orders ...` does not block `delete from shop.orders`. `regex(delete from (\S+ \. )?orders( .*)?)` blocks both (in the file, each backslash is written twice).
- **The letter case of a name.** A bare name is in lower case in the rule and in the statement, so `delete from orders ...` blocks `DELETE FROM Orders`. A name in backticks keeps its case: `` `Orders` `` is another word than `orders`. A `regex(...)` rule sees the words in lower case, so a pattern with capitals, such as `regex(.*ORDERS.*)`, never matches a bare word, and `ksproxy start` and `ksproxy check` warn for it.
- **A comment and white space.** A statement with a comment (`--`, `#`, `/* */` or `/*! */`) is refused by the reader before any rule, so it never runs. White space between words is not part of the words: `delete   from` on two lines with `orders` is the same as `delete from orders`, for a word rule and for a `regex(...)` rule.
- **`*` and what it does not take.** `*` is one value: a number such as `42`, `-1` or `1.5`, or one string in single quotes. It never takes a name, a keyword such as `null`, anything in brackets, or a word such as `0x1f`. So `delete from orders where id = *` blocks `... where id = 5` and `... where id = -1`, but not `... where id = id`, `... where id = (1)` or `... where id = 1 or 1 = 1`, nor the other ways to write a number: `.5`, `1.`, `-(1)` and `1e0`. SQL has no flags; to block whatever follows, end the rule with `...`, as in `delete from orders where id = ...`.
- **Inside a quoted word.** A quoted string is one word and may hold spaces and line breaks. A word rule must write the same string; `regex(.*drop table.*)` also sees `'drop table'` inside a string. Inside quotes the letter case is as written, so `regex(.*secret.*)` does not see `'SECRET'`. A `.` of a pattern is one UTF-16 unit, so a character outside the first plane of Unicode, such as an emoji, takes two: `regex(select '.')` does not see `select '😀'`. The reader gives no empty word, and no word with a space at its start or end outside quotes.
- **What the words do not hold.** The database of the target, which a bare name means, what a view, a trigger, a procedure or a function does on the server, and the rights of the database user. Only those rights stop what a statement does there.

To keep a table safe, block it by a `regex(...)` rule in lower case that looks for its name anywhere: `regex(.*orders.*)` blocks each example above that names `orders`. It also blocks more: every read of the table (`select * from orders`), a name that holds the word (`orders_archive`) and a string (`'orders'`). A quoted name keeps its letter case, so it does not see `` `Orders` ``, which a server where the letter case of a table name does not count reads as the same table; `regex(.*(?i:orders).*)` sees the name in any letter case. Neither sees a procedure, a view or a trigger that reaches the table without naming it. And `block` is a second guard: the main guards are `readOnly` and a narrow `allow`, with the rights of the database user under them.

## Examples

MySQL and MariaDB, through the `mysql` or `mariadb` client. Rules, TLS and `caFile` work as for `postgres`. A result holds at most 1,000 rows.

**Read-only:** read customers.

```json
{
  "name": "crm-db",
  "host": "crm-db.example.com",
  "database": "crm",
  "user": "agent_ro",
  "passwordEnv": "CRM_DB_PASSWORD",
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
  "user": "agent_rw",
  "passwordEnv": "CRM_DB_RW_PASSWORD",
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

**Behind a server:** the read-only target of this kind, for a server that only `bastion1` can reach.

```json
{
  "name": "crm-db-via",
  "host": "10.0.0.5",
  "database": "crm",
  "user": "agent_ro",
  "passwordEnv": "CRM_DB_PASSWORD",
  "tls": "prefer",
  "tunnel": {
    "host": "bastion1"
  },
  "description": "crm database through bastion1, read only",
  "allow": [
    "show tables",
    "describe customers",
    "select \\* from customers where id = *"
  ]
}
```

The client connects to a loopback port of `start`. `"tls": "verify"`, and a `caFile`, are refused with a tunnel, because the client checks the certificate against `127.0.0.1`. See [TUNNELS.md](../TUNNELS.md).
