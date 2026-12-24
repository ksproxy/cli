# The oracle kind

Run one SQL statement at a time on an Oracle database, through `sqlplus` of Oracle Instant Client. The agent uses the `oracle_query` tool. The word for `ksproxy check` is `oracle`. Shared parts: [SERVICES.md](../SERVICES.md#what-every-service-kind-has-in-common), [RULES.md](../RULES.md#rule-tokens), [SQL-KINDS.md](../SQL-KINDS.md), and [what no rule protects against](../SERVICES.md#what-these-kinds-do-not-protect-against).

**Contents**

- [In short](#in-short)
- [Set it up](#set-it-up)
- [The fields](#the-fields)
- [The connection](#the-connection)
- [The question when the target opens](#the-question-when-the-target-opens)
- [How a statement arrives](#how-a-statement-arrives)
- [What you take on](#what-you-take-on)
- [The answer and its limits](#the-answer-and-its-limits)
- [Block rules](#block-rules)
- [Examples](#examples)

## In short

- **One statement per call.** `oracle_query { target, query, timeout_seconds? }`. ksproxy cuts it into words and matches them against `allow` ([how](../SQL-KINDS.md#how-a-statement-becomes-words)).
- **Read-only by default.** Only `SELECT` and `WITH` run, inside `SET TRANSACTION READ ONLY`, unless you write `"readOnly": false`.
- **Your client.** `sqlplus` runs here. The login and the statement go on its standard input, never on a command line.
- **TLS is optional.** `tls` or a `caFile` makes ksproxy connect with TLS itself, to a TCPS listener. Without them the connection is plain.
- **No flag of its own.** `ksproxy start` asks which targets to open, or use `--all`. Label `ora`.

> [!WARNING]
> Use a database user with read rights only. Rules match words, not meaning: the rights of the user are the real boundary.

## Set it up

1. Install Oracle Instant Client: the "Basic" or "Basic Light" package and the "SQL\*Plus" package, in one folder. On Linux `sqlplus` also needs the `libaio` library (`libaio1`; Ubuntu 24.04 has `libaio1t64`, which also needs a link named `libaio.so.1` beside `sqlplus`).
2. Name the program when `sqlplus` is not on the `PATH`:

   ```sh
   export KSPROXY_SQLPLUS=/opt/instantclient_23_26/sqlplus
   ```

3. Add the database under `oracle` in `~/.config/ksproxy/inventory.json`:

   ```json
   {
     "targets": {
       "oracle": [
         {
           "name": "erp-db",
           "host": "db1.example.com",
           "port": 1521,
           "service": "ERPPDB1",
           "credentials": { "user": "agent_ro", "password": { "from": "secret", "key": "ERP_DB_PASSWORD" } },
           "readOnly": true,
           "description": "erp database, read only",
           "allow": ["select \\* from orders where order_id = *"]
         }
       ]
     }
   }
   ```

4. Remember the password, hidden ([SECRETS.md](../SECRETS.md#set-it-up)): `ksproxy secrets set ERP_DB_PASSWORD`
5. Test a rule. Nothing is opened: `ksproxy check oracle erp-db "select * from orders where order_id = 7"`
6. Check the connection: `ksproxy doctor erp-db`
7. Open it: `ksproxy start --all`, or `ksproxy start` and pick it.

> [!TIP]
> Ready entries to copy: [Examples](#examples).

## The fields

| Field | Takes |
|---|---|
| `host` | Letters, digits, `.` and `-`; at most 253 characters; may not start with `-`. |
| `port` | 1 to 65535. Default 1521. |
| `service` | The service name of the database: 1 to 128 letters, digits, `_`, `-` and `.`, starting with a letter or a digit. Not a SID. |
| `credentials` | The login: the keys below. |
| `readOnly` | On unless you write `false`. |
| `tls`, `caFile` | [TLS](#the-connection): `require` or `verify`, and the CA of a `verify`. |
| `tunnel`, `portforward` | Below. |
| `allow`, `block`, `review` | Rules that allow, [rules that refuse](#block-rules), and the reviewer for what no rule matches ([MODEL-REVIEW.md](../MODEL-REVIEW.md)). |
| `description` | Optional text for the agent. |

| Key of `credentials` | Takes |
|---|---|
| `user` | The user name as plain text, or a source: 1 to 128 letters, digits, `_`, `-`, `.`, `$` and `#`, not starting with `-`, `$` or `#`. Or such characters in double quotes. |
| `password` | A source: the password. |

- **Sources.** A source is `{ "from": "secret", "key": "NAME" }`, or `env`, `file` or `bash`: [the four sources](../SECRETS.md#the-four-sources).
- **Old fields.** `user`, `passwordEnv` and `userEnv` still work, with a warning, until 1.0: [The old fields](../SECRETS.md#the-old-fields).
- **No connection string.** There is no `credentials.uri`.
- **Letter case.** `sqlplus` reads a name in any letter case, so `agent_ro` is `AGENT_RO`, and `C##AGENT` is a common user. A name that was created in quotes, such as `"app_ro"`, is written with the quotes: `"user": "\"app_ro\""` in the file.
- **Tunnel.** `sqlplus` connects to `127.0.0.1` and a loopback port of `start`. See [TUNNELS.md](../TUNNELS.md#what-each-kind-does).
- **Port forward.** `portforward` replaces `host`, `port` and `tunnel`: they come from its `to` ([TUNNELS.md](../PORTFORWARDS.md#in-short)).

> [!IMPORTANT]
> A password with a double quote, a line end or a NUL, or over 1024 bytes, is refused when the target opens.

<details>
<summary>The refusal texts</summary>

- **A password `sqlplus` cannot take:** `SKIPPED` with `sqlplus cannot take this password`, and the way out `change the password of the user: sqlplus takes none with a double quote, a line end or a NUL, or over 1024 bytes`.

</details>

## The connection

The connect text is `//HOST:PORT/SERVICE:dedicated`.

| `tls` | The connection | The check of the certificate |
|---|---|---|
| left out | plain | none |
| `require` | TLS, to the TCPS port of the listener | none |
| `verify` | TLS, to the TCPS port of the listener | the CA and the host name; the default with a `caFile` |

ksproxy makes the TLS connection itself, and `sqlplus` speaks plain TCP to a port of this machine that lives as long as the call. The server process of an Oracle listener asks for a second TLS handshake on the same connection, and ksproxy makes it with the same check as the first.

```json
{
  "name": "erp-tls",
  "host": "db1.example.com",
  "port": 2484,
  "service": "ERPPDB1",
  "credentials": { "user": "agent_ro", "password": { "from": "secret", "key": "ERP_DB_PASSWORD" } },
  "caFile": "~/certs/db-ca.pem",
  "allow": ["select \\* from orders where order_id = *"]
}
```

> [!WARNING]
> Without `tls` the connection is plain. The login is protected by Oracle's own login protocol, but the statements and the rows travel unencrypted. Use `tls`, or a `tunnel`, when the way to the server is not your own network.

- **`:dedicated`** keeps a shared server from sending the client to another address, past a tunnel.
- **Never plain by accident.** With `tls`, a server that does not speak TLS, or does not finish the second handshake, fails the call.
- **No redirect.** With `tls`, ksproxy ends the connection when the listener answers with a redirect, which would lead `sqlplus` to another address without TLS.
- **The wrong port.** A `tls` target on the plain port, such as 1521, opens, and each call fails with `Client network socket disconnected before secure TLS connection was established`: the listener only closes, which does not prove that it has no TLS.
- **No wallet.** `sqlplus` takes only an Oracle wallet, not a CA file, so the client of ksproxy checks the certificate.
- **A client certificate** is not supported: the listener must not ask for one.
- **Some certificates and old servers are refused,** such as a host name only in the common name (CN): [the list](../SERVICES.md#trusting-a-proxys-ca).

<details>
<summary>When ksproxy makes the second handshake</summary>

- **Only for one packet:** the 8 bytes `00 08 00 00 0b 08 00 00` (a TNS RESEND with the TLS flag).
- **Only at one point:** as the first bytes the server sends on the connection, after the client sent something.
- **Once.** A second such packet ends the connection, and so does that packet in another form, or a REDIRECT, which would lead `sqlplus` around ksproxy.
- **Nothing that `sqlplus` or a statement sends can start it.** Later bytes are passed on unread.

</details>

## The question when the target opens

`ksproxy start` and `ksproxy doctor` run `select banner from v$version` once. `ksproxy start` then asks for the character set and the [characters that it reads as a quote](#characters-that-the-database-reads-as-a-quote). A user that may only connect can run it. `ksproxy doctor` checks with `select 1 from dual` and names the `ORA-` code of a failure, such as `authentication failed; ORA-01017`.

```sh
ksproxy doctor erp-db
```

## How a statement arrives

The order of the decisions, the words of a statement and what one `*` matches are the same for every SQL kind: [SQL-KINDS.md](../SQL-KINDS.md#how-a-statement-becomes-words). Here is what is Oracle only.

- **Quotes.** `'...'` is a string, `"..."` is a name. A doubled quote inside a name is refused.
- **`$` and `#`** may stand inside a name, such as `v$session` or `serial#`.
- **One line.** A statement is one line of at most 4000 bytes, with its `;`.
- **Refused by the reader:** `q'[...]'` and other prefixed strings, comments, a line break, a `-` at the end, and a PL/SQL block.
- **First words.** Only a statement that `sqlplus` sends to the database runs: `select`, `with`, `insert`, `update`, `delete`, `merge`, `create`, `alter`, `drop`, `truncate`, `grant`, `revoke`, `commit`, `rollback`, `savepoint`, `set transaction`, `set role`, `set constraint`, `explain`, `lock`, `comment`, `analyze`, `rename`, `audit`, `noaudit`, `associate`, `disassociate`, `flashback`, `purge`, `call`, `validate` and `(`. A command of `sqlplus`, such as `host`, `describe` or `spool`, is refused whatever the rules say.

```sh
ksproxy check oracle erp-db "select serial# from v$session"
```

<details>
<summary>The refusal texts</summary>

- **Another first word:** `"WORD" does not start a statement that sqlplus sends to the database` (`client command` in the log).
- **A long statement:** `an oracle statement is at most 4000 bytes with its ";", and this one is N: sqlplus cannot read a longer line` (`statement too long`).

</details>

### Characters that the database reads as a quote

A database whose character set is not Unicode turns some characters into `'` or `"` when it reads a statement. `U+FF07` is one on `WE8MSWIN1252`.

- **Asked at open.** ksproxy asks the database which characters those are. `ksproxy reconnect` asks again.
- **Refused on every target.** A statement with one of them is refused, wherever it stands, before `sqlplus` starts.
- **No answer.** When the database could not be asked, every character outside ASCII is refused.
- **Unicode databases.** With `AL32UTF8` or `UTF8` no character is read as a quote, and nothing is refused.
- **`ksproxy check`** does not connect, so it decides by the rules only. It adds a `note:` line for a statement with a character outside ASCII.

```sh
ksproxy check oracle erp-db "select 'a＇' from dual"
```

<details>
<summary>The refusal texts and the note</summary>

- **A character read as a quote:** `the character U+FF07 is not allowed: the database has the character set WE8MSWIN1252 and reads it as a quote` (`character not allowed` in the log).
- **No answer from the database:** `a character outside ASCII is not allowed: ksproxy could not ask the database which characters it reads as a quote`.
- **The note of `ksproxy check`:** `note: ksproxy check does not connect, so it cannot tell whether the database reads a character outside ASCII as a quote; a running ksproxy refuses one that it does`.

</details>

### What a read-only target refuses

No rule opens these on a read-only target. Set `"readOnly": false` for them.

- **Another first word** than `SELECT` or `WITH`, also `(`.
- **`FOR UPDATE`,** anywhere outside quotes: it locks rows.
- **`WITH FUNCTION` and `WITH PROCEDURE`:** PL/SQL that the statement brings with it.
- **`NEXTVAL` of a sequence,** also as `"NEXTVAL"`: Oracle advances a sequence also in a read-only transaction. `CURRVAL` passes.

```sh
ksproxy check oracle erp-db "select * from orders for update"
```

That line says `DENIED: "for update" can change data or the schema, and this target is read-only`.

## What you take on

> [!WARNING]
> **Read-only is not the whole guard.** A `SELECT` can call a function of the database. A function with its own transaction writes all the same, and so does a job that it starts, and such a function may take a `NEXTVAL` that ksproxy does not see. Give the agent a user that may only read, and no more `EXECUTE` rights than it needs.

> [!WARNING]
> **No time limit on the server.** The time limit of a call ends `sqlplus`. A statement that waits or works may go on in the database. Set a resource limit on the user.

- **A target that is not read-only** commits a statement that passed. A statement that failed is rolled back.
- **The program of your choice** runs as you, with your password on its standard input. Name only a `sqlplus` you trust.

## The answer and its limits

The answer is CSV: a line of column names, then one line for each row. A value is in double quotes, a quote in it is doubled, and it may run over several lines. A count such as `7 rows selected.` follows six or more rows.

- **Dates** come as `24-DEC-26`. For the whole date, ask with `to_char(made, 'YYYY-MM-DD')`.
- **A `CLOB`** is cut at 32000 characters.
- **Output.** Past the output limit (256 KiB by default) plus 32 KiB, the program is stopped.
- **A failed call** has a nonzero exit code, and the answer holds the `ORA-` or `SP2-` error of `sqlplus`.

```sh
ksproxy check oracle erp-db "select to_char(made, 'YYYY-MM-DD') from orders where order_id = 7"
```

<details>
<summary>How a run is made</summary>

- **The command** is `sqlplus -S -L -R 3 /nolog`. `-R 3` turns off the commands of `sqlplus` that reach this machine.
- **TLS** is made by ksproxy, not by `sqlplus`.
- **The folder.** `HOME`, `TMPDIR`, `TNS_ADMIN` and the working folder are one new private folder, removed after the call. It holds only a `sqlnet.ora` that ksproxy writes.
- **The variables.** `LD_LIBRARY_PATH` (macOS: `DYLD_LIBRARY_PATH`) is the folder of the program, and `NLS_LANG` is `AMERICAN_AMERICA.AL32UTF8`.
- **The settings** are sent before `CONNECT` and again after it, since `glogin.sql` of the program's folder runs after each `CONNECT`.
- **A run passed** only when `sqlplus` ended with 0, printed a random mark after the statement, and no line outside a value starts with `SP2-`.

</details>

## Block rules

`block` is a list of rules, written like `allow`. A statement one of them matches is refused, whatever `allow` holds, also with `review`: it never goes to the reviewer. What a rule sees, the order, errors and warnings: [Block rules](../SQL-KINDS.md#block-rules) and [RULES.md](../RULES.md#block-rules).

```json
{
  "name": "erp-guard",
  "host": "db1.example.com",
  "service": "ERPPDB1",
  "credentials": { "user": "agent_ro", "password": { "from": "secret", "key": "ERP_DB_PASSWORD" } },
  "allow": ["select ..."],
  "block": ["regex(.*salary.*)"]
}
```

Here `ksproxy check oracle erp-guard "select salary from staff"` is refused with `blocked for this target by the rule block[0]: regex(.*salary.*)`.

## Examples

An Oracle database, through `sqlplus`.

**Read-only:** read orders.

```json
{
  "name": "erp-db",
  "host": "db1.example.com",
  "service": "ERPPDB1",
  "credentials": { "user": "agent_ro", "password": { "from": "secret", "key": "ERP_DB_PASSWORD" } },
  "description": "erp database, read only",
  "allow": ["select \\* from orders where order_id = *", "select count(\\*) from orders"]
}
```

- **Can do:** read one order by id, and count the orders.
- **Allowed:** `ksproxy check oracle erp-db "select * from orders where order_id = 7"`
- **Refused:** `ksproxy check oracle erp-db "select * from orders where order_id = 7 or 1 = 1"`: the statement has more words than the rule.
- **Safety:** give `agent_ro` only `CREATE SESSION` and `SELECT` on the tables it needs.

**Read and write:** tickets may be assigned.

```json
{
  "name": "erp-rw",
  "host": "db1.example.com",
  "service": "ERPPDB1",
  "credentials": { "user": "agent_rw", "password": { "from": "secret", "key": "ERP_DB_RW_PASSWORD" } },
  "readOnly": false,
  "description": "erp database, may assign tickets",
  "allow": ["select \\* from tickets where id = *", "update tickets set assignee = * where id = *"]
}
```

- **Can do:** read one ticket and set its assignee. The change is committed.
- **Allowed:** `ksproxy check oracle erp-rw "update tickets set assignee = 'ops-team' where id = 7"`
- **Refused:** `ksproxy check oracle erp-rw "delete from tickets where id = 7"`: no rule allows `delete`.
- **Safety:** give `agent_rw` only `SELECT` and `UPDATE` of the `assignee` column of `tickets`.

**Another example:** the dictionary views of Oracle, through a server.

```json
{
  "name": "erp-views",
  "host": "192.0.2.5",
  "service": "ERPPDB1",
  "credentials": { "user": "agent_ro", "password": { "from": "secret", "key": "ERP_DB_PASSWORD" } },
  "tunnel": { "host": "bastion1" },
  "allow": ["select table_name from user_tables", "select serial# from v$session where username = *"]
}
```

- **Can do:** list the tables of the user, and see the sessions of one user.
- **Allowed:** `ksproxy check oracle erp-views "select table_name from user_tables"`
- **Refused:** `ksproxy check oracle erp-views "describe orders"`: `describe` is a command of `sqlplus`.
- **Safety:** the sessions view needs a right on the server that shows the sessions of everyone.
