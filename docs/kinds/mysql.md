# The mysql kind

A `mysql` target is a MySQL or MariaDB database, reached with the `mysql` or `mariadb` client. The agent sends one statement with the `mysql_query` tool, and the word for `ksproxy check` is `mysql`. What every service kind has in common is in [SERVICES.md](../SERVICES.md#what-every-service-kind-has-in-common), and the rule tokens are in [RULES.md](../RULES.md#rule-tokens). The [README](../../README.md#targets-and-rules) has the short version of every kind. What these kinds do not protect against is in [SERVICES.md](../SERVICES.md#what-these-kinds-do-not-protect-against).

**Contents**

- [Reference](#reference)
- [Examples](#examples)

## Reference

MySQL and MariaDB.

```json
{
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
```

The fields are those of `postgres`, with the default `port` 3306 and one more: `client` is `mysql` (the default) or `mariadb`, and it names the program to run.

- **TLS.** `tls` and `caFile` work as for `postgres`, with the same defaults (`prefer`, or `verify` with a `caFile`) and the same check when the target opens. The program that `client` names can be either client: on Debian and Ubuntu, `mysql` is the MariaDB client. So for every `tls` mode, ksproxy first runs the program with `--version` when the target opens, and picks the options by what it says. When the program cannot say its version, the target is `SKIPPED` with `could not run PROGRAM --version`. For `prefer` the way-out line is `ksproxy reads the version of the client to choose its TLS options; check that PROGRAM runs`, and for `verify` and `require` it also says `or set "tls" to "prefer"`.
  - **The MySQL client:** `--ssl-mode=VERIFY_IDENTITY` for `verify`, `--ssl-mode=REQUIRED` for `require`, and `--ssl-ca=FILE` for `caFile`. These need MySQL 5.7.11 or later.
  - **The MariaDB client:** `--ssl --ssl-verify-server-cert` for `verify`, and `--ssl-ca=FILE` for `caFile`. `require` is refused: the MariaDB client requires TLS only when it checks the certificate, and otherwise goes on in plain text when the server offers no TLS. Such a target is `SKIPPED` with `the MariaDB client cannot require TLS without a check`; write `verify` (with `caFile`) or `prefer`. Through a `tunnel` it is refused too, but `verify` cannot be used there, so the way-out line is `set "tls" to "prefer": through a tunnel "verify" cannot be used, and the MariaDB client cannot require TLS without a check`.
  - **`prefer`:** the MySQL client gets no TLS option, and uses TLS when the server offers it. The MariaDB client gets `--ssl --skip-ssl-verify-server-cert`: it uses TLS when the server offers it, without a check of the certificate, and plain text when the server offers no TLS. A MariaDB client of 11.4 or later needs these options, because without a TLS option it requires TLS and checks the certificate, so it could not connect to a server without TLS. `prefer` runs no TLS check when the target opens.
  - **`verify` without `caFile` on a MariaDB client of 11.4 or later:** when that client cannot check the certificate against the CAs of this system, it still accepts the certificate when the server proves that it knows the password. This is MariaDB's own check, and it does not check the CA or the host name. Name the CA in `caFile` to have the CA and the host name checked: with a CA file (`caFile`, or the bundle of the extra CAs when one is set) that client refuses a certificate the CA did not sign, whatever the password.
  - **Without `caFile`,** both clients use the CAs of this system, as their TLS library finds them. When an extra CA file is set and the target is `verify`, they use the bundle of the extra CAs through `--ssl-ca` instead (see [Trusting a proxy's CA](../SERVICES.md#trusting-a-proxys-ca)).
- **Flag and label.** `ksproxy start --mysql a,b`. Label `my`.
- **Tunnel.** `tunnel` is allowed. The client connects to `127.0.0.1` and a loopback port of `start` over TCP. `"tls": "verify"`, and a `caFile`, which makes `verify` the default, are refused in the inventory with a reason, because the client checks the certificate against `127.0.0.1`; `prefer` (the default without `caFile`) works. See [TUNNELS.md](../TUNNELS.md#what-each-kind-does).
- **Tool.** `mysql_query { target, query, timeout_seconds? }`.
- **Words and rules.** As for `postgres`, with the quotes of MySQL: `'...'` and `"..."` are strings, and `` `...` `` is a quoted name. Rules:
  - `show tables` allows exactly that statement.
  - `describe customers` allows exactly that statement. A `*` after `describe` can never match, as a table name is not a value.
  - `select \* from customers where id = *` allows `select * from customers where id = 7`. Write `\*` for the SQL star in the rule, and `\\*` in the file.
  - The warning for a bare `*` after `select` or `(` is the same as for `postgres`.
- **What one `*` matches, and regex rules.** The same as for `postgres`: one value, a number or one string in single quotes, never a name, so `where id = *` allows `where id = -1` and refuses `where id = id`. A quoted name in backticks (`` `id` ``) is not a value, and neither is `"id"`, which is a string by default but a name when the server runs with `ANSI_QUOTES`. A regex rule with `.*`, `.+` or a `[^...]` class without `'` gets the same warning; write `'[^']*'` for one quoted string.
- **Fixed refusals** (none is reviewed):
  - the reader: what the `postgres` reader refuses, with the quotes of MySQL, and also a `#` comment, a `/*! ... */` comment, and a first word that the `mysql` client takes as its own command (`system`, `source`, `delimiter`, `tee`, `notee`, `pager`, `nopager`, `edit`, `use`, `connect`, `charset`, `warnings`, `nowarning`, `prompt`, `rehash`, `status`, `help`, `quit`, `exit`, `go`, `ego`, `print`, `resetconnection`, `query_attributes`, `ssl_session_data_print`, `clear`, `?`);
  - `LOAD DATA` and `LOAD XML`;
  - `INTO OUTFILE`, `INTO DUMPFILE`, and `DATA DIRECTORY` or `INDEX DIRECTORY`;
  - `HANDLER`, `INSTALL`, `UNINSTALL`, `SHUTDOWN`, `RESTART`, `RESET`, `PURGE`, `CHANGE`, `START`, `STOP`, `KILL`, `FLUSH`, `GRANT`, `REVOKE`, `CLONE`, `BINLOG` and `IMPORT` as the first word;
  - transaction control and prepared statements: `BEGIN`, `COMMIT`, `ROLLBACK`, `SAVEPOINT`, `RELEASE`, `LOCK`, `UNLOCK`, `PREPARE`, `EXECUTE`, `DEALLOCATE`, `XA`;
  - `SET` with `GLOBAL`, `PERSIST`, `PERSIST_ONLY`, `PASSWORD`, `TRANSACTION`, `TRANSACTION_READ_ONLY` or `TX_READ_ONLY`, also as a quoted name (``set `transaction_read_only` = 0``);
  - `CREATE`, `ALTER`, `DROP` or `RENAME` of a user, role, function, procedure, event, trigger, server, tablespace, logfile, instance or resource;
  - a call of `load_file`, `sys_exec`, `sys_eval`, `sys_get` or `sys_set`;
  - a call of `sleep`, `benchmark`, `get_lock`, `release_lock`, `release_all_locks`, `is_free_lock`, `is_used_lock`, `master_pos_wait`, `source_pos_wait`, `wait_for_executed_gtid_set` or `wait_until_sql_thread_after_gtids`, so `select sleep(3600)` and `do sleep(3600)` are refused;
  - on a read-only target: the same first words and the same `INTO` as for `postgres` (`OPTIMIZE`, `REPAIR`, `ANALYZE`, `CHECKSUM`, `CACHE INDEX` and `LOAD INDEX` are refused here, because a read-only transaction does not stop them). `INTO @name` fills a user variable and is not refused.
- **Never reviewed.** Every refusal above.
- **Installed on the machine.** `mysql` or `mariadb`, as `client` says, found on the `PATH` of `ksproxy start`; for `verify` and `require` the MySQL client 5.7.11 or later, and for `verify` any MariaDB client. `KSPROXY_MYSQL` may name another program.
- **Limits.** The client runs with `--no-defaults`, `--batch`, `--quick`, `--default-character-set=utf8mb4`, `--local-infile=0` and `--connect-timeout=10`, the TLS options (see "TLS"), and the statement as one argument. `--default-character-set=utf8mb4` makes the client read the statement as UTF-8 whatever the locale of `ksproxy start`; under a GBK, GB18030 or Big5 locale the client could otherwise read a backtick as part of the character before it. `--local-infile=0` stops the client from sending a file of this machine to the server, and `--quick` makes it print rows as they come instead of holding the whole result in memory. The password is only in the program's environment. `MYSQL_TEST_LOGIN_FILE` names a file in the call's empty private folder that does not exist, so a login file (`~/.mylogin.cnf`), which the MySQL client reads even with `--no-defaults`, cannot replace the password. The session sets `sql_select_limit` to 1000 rows and, unless `readOnly` is `false`, `SET SESSION TRANSACTION READ ONLY`. The statement is at most 16384 bytes. When one stream grows past the output limit (256 KiB by default) plus a fixed margin of 32 KiB the program is stopped, and the reply shows each stream up to the output limit. A password with a backslash, a tab, a newline or a NUL is also hidden as the client writes it in batch mode (a backslash and a letter), and as it shows inside a JSON text of a row.
- **The time limit stops the client, not necessarily the query.** ksproxy sets no time limit on the server, because the setting has another name on each server family and an unknown name would stop every connection. When the call's time limit stops the client, the server may go on with the statement until it ends; the functions that can wait without end are refused above. To limit the time on the server, set it there yourself: `max_execution_time` on MySQL (in milliseconds, for `SELECT`, as a global setting), or `max_statement_time` on MariaDB (in seconds; `ALTER USER ... WITH MAX_STATEMENT_TIME n` sets it for the one account).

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
- **Safety:** use a user with `SELECT` rights only. The time limit stops the client, not always the statement on the server, so set a time limit on the server too.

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
