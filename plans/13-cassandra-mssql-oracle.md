# 13. Three new kinds: `cassandra`, `mssql`, `oracle`

**PLAN ONLY, NOT STARTED.** The owner asked for the plan on 2026-12-24: "let plan for cassandra mssql oracle". He has not said to start. Start a part only when he says to start that part. Read `HANDOFF-CLOUD.md` first; its rules bind here.

This plan replaces the parts of `6-new-kinds.md` on these three kinds. ClickHouse and Trino stay in plan 6.

**Goal:** an agent runs one statement at a time on Cassandra or ScyllaDB, on SQL Server or Azure SQL, and on Oracle, under the owner's `allow` and `block` rules, read-only by default, with the password never in the agent's hands. As `postgres` and `mysql` work today.

**STARTED on 2026-12-24, in the Node version of today.** The owner paused Rust ("let handoff rust and pause") and said: "then plan for my requests then start parrallel". So the kinds are built in `src/`; the table of Rust files below is for the later port. In Node the same changes go to `src/kinds/engines/sql.js` (the dialects), `src/kinds/engines/sql-service.js` (the shared kind), `src/kinds/cassandra/`, `src/kinds/mssql/`, `src/kinds/oracle/`, `src/kinds/index.js`, `src/paths.js`, the start table, the web page and the documents, as plan 6 names them. Started first: the trial of `cqlsh`, the three dialect readers (Opus), the shared code. SQL Server and Oracle servers wait for the owner's yes to their licences.

## What is decided already (do not ask again)

- **The client programs, not packages** (the owner, 2026-12-22: "Use the client programs"). The user installs `cqlsh`, `sqlcmd` or `sqlplus`.
- **A path the user gives must work** (the owner: "make sure we still suport the client from path that user provided"): `KSPROXY_CQLSH`, `KSPROXY_SQLCMD`, `KSPROXY_SQLPLUS`, as `KSPROXY_PSQL` today.
- **A maintained program** (the owner: "make sure you choose the correct package to install, dont blindy shoose the unmaintained one"). Looked up again on 2026-12-24, in the registries and in the sources of the programs:

| Kind | Program | Newest release | Licence | Notes |
| --- | --- | --- | --- | --- |
| `cassandra` | `cqlsh`, which comes with Cassandra (5.0.9 is the newest 5.0; 6.0 is an alpha) | `cqlsh` 6.2.2 on PyPI, 2026-04-16 | Apache 2.0 | The PyPI package is a repackaging by volunteers, of the same code. Needs Python 3.10 or newer |
| `cassandra` on ScyllaDB | `scylla-cqlsh` | 6.1.4, 2026-12-15 | Apache 2.0 | By ScyllaDB. Needs Python 3.12 or newer. It can check the host name of a certificate; Cassandra's cannot |
| `mssql` | Microsoft's `sqlcmd`, the Go version | 1.11.0, 2026-11-18 | MIT | 1.10.0 or newer is needed: it has `--server-name`, made for a connection through a tunnel |
| `mssql` | Microsoft's `sqlcmd`, the ODBC version (`mssql-tools18`) | look it up at the start | Microsoft's own | Another program of the same name, with other options. The trial says whether the alpha takes it or refuses it with a fixed text |
| `oracle` | `sqlplus` of Oracle Instant Client | 23.26 | Oracle's own free terms | Needs the "Basic" or "Basic Light" package beside it. Linux x86-64 and arm64, macOS arm64, Windows |

Not taken: `mssql-cli` (last release 2020), Oracle's SQLcl (another program, needs Java).

## What the owner must say before a part starts

Nothing here is asked for now. It is the list for the day he says start.

1. **Test images** (compressed size for Linux x86-64, read from the registries on 2026-12-24):

   | Image | Size | From |
   | --- | --- | --- |
   | `cassandra:5.0` | 168 MB | Docker Hub, official image |
   | `scylladb/scylla` | 280 MB | Docker Hub, by ScyllaDB |
   | `mcr.microsoft.com/mssql/server:2022-latest` | 485 MB | Microsoft. x86-64 only |
   | `gvenzl/oracle-free:slim` | 854 MB | Docker Hub, by an Oracle employee; holds Oracle Database Free |

2. **The client programs for the tests.** Each is a package that is not on the accepted list: `cqlsh` and `scylla-cqlsh` from PyPI, `sqlcmd` from the releases of `microsoft/go-sqlcmd` on GitHub, Oracle Instant Client with SQL*Plus. Oracle's download host is not on the allowed hosts of this environment: he allows it, or the tests take Oracle's own image of the Instant Client.
3. **Three licences that only he can accept:** Microsoft's for the SQL Server image, Oracle's for what is in `gvenzl/oracle-free`, Oracle's for the Instant Client. Without his yes that kind waits; the other two go on.
4. **When:** after the Rust release (plan 10, step 5), or the trials now and the code after it. The code cannot join the branch `rust` before step 5: three more kinds change the list of kinds, `ksproxy init` and the help text, and step 4 compares those with the Node version.

## No rule and no notice that he did not ask for

The owner, 2026-12-23: "dont overcomplicate the safety, if I dont ask dont add". So this plan sorts what plan 6 listed:

- **In the plan: what `readOnly` means.** On a read-only target the first word must be on a short list, as on `postgres`.
- **In the plan: the client program's own commands.** They run on the owner's machine, not in the database: `!!` of `sqlcmd` starts a shell, `SOURCE` of `cqlsh` reads a local file, `HOST` of `sqlplus` starts a program. "Nothing an agent can run may widen its access" (an existing rule).
- **Only with his yes: the fixed list of Oracle packages** that reach files or the network from the database server (`UTL_FILE`, `UTL_HTTP` and the others of plan 6). Without it, his `allow` and `block` rules and the rights of the account decide.
- **Out: the two new warnings** that plan 6 had for `mssql` (the login can write; two statements cannot be told from one). The facts stand in the page of the kind.

## For the user

**PREVIEW, NOT BUILT.** The names: inventory key, label in the log, tool, word of `ksproxy check`:

| Kind | Label | Tool | Client | Default port |
| --- | --- | --- | --- | --- |
| `cassandra` | `cass` | `cassandra_query` | `cqlsh` or `KSPROXY_CQLSH` | 9042 |
| `mssql` | `ms` | `mssql_query` | `sqlcmd` or `KSPROXY_SQLCMD` | 1433 |
| `oracle` | `ora` | `oracle_query` | `sqlplus` or `KSPROXY_SQLPLUS` | 1521 |

No flag of their own for `start`: the picker, `--all` and `--project` choose them, and `ksproxy expose default/cassandra/NAME` works as for every kind.

```json
{
  "targets": {
    "cassandra": [
      {
        "name": "events-db",
        "host": "db1.internal.example.com",
        "keyspace": "events",
        "credentials": { "user": "agent_ro", "password": { "from": "secret", "key": "EVENTS_DB_PASSWORD" } },
        "caFile": "~/certs/db-ca.pem",
        "allow": ["select * from events.clicks where day = *", "describe table events.clicks"]
      }
    ],
    "mssql": [
      {
        "name": "crm-db",
        "host": "db2.internal.example.com",
        "database": "crm",
        "credentials": { "user": "agent_ro", "password": { "from": "secret", "key": "CRM_DB_PASSWORD" } },
        "tunnel": { "host": "bastion1.example.com" },
        "allow": ["select * from dbo.customers where id = *"]
      }
    ],
    "oracle": [
      {
        "name": "erp-db",
        "host": "db3.internal.example.com",
        "service": "ERPPDB1",
        "credentials": { "user": "agent_ro", "password": { "from": "secret", "key": "ERP_DB_PASSWORD" } },
        "allow": ["select * from orders where order_id = *"]
      }
    ]
  }
}
```

```text
$ ksproxy check cassandra events-db "select * from events.clicks where day = '2026-12-24'"
ALLOWED by rule: select * from events.clicks where day = *
$ ksproxy check mssql crm-db "delete from dbo.customers"
DENIED: this target is read-only: the statement must start with SELECT or WITH
```

The agent calls `cassandra_query { target, query, timeout_seconds? }`, and the same for the other two.

**Fields beside those of `postgres`:** `keyspace` in place of `database` (cassandra), `service` in place of `database` (oracle), `walletFolder` (oracle: the folder of Oracle's own certificate files). The login is `credentials.user` and `credentials.password`; no `uri`.

## How a call runs

Read in the sources of the programs on 2026-12-24. Each line marked **prove** is a question for the trial; a "no" changes the plan, and the owner hears it first.

### `cassandra`

- **The run:** `cqlsh --cqlshrc FILE --credentials FILE --no-color --disable-history --connect-timeout 5 --request-timeout N [--ssl] [-k KEYSPACE] -e STATEMENT HOST PORT`. Both files are written new for each call, private, in the private folder of the call, and removed after it.
- **The password** stands only in the credentials file. `cqlsh` ignores a file that others can read. A password that such a file cannot hold (it starts or ends with a space, or has a line end) is refused before anything opens.
- **Only the host of the entry is used.** `cqlsh` talks to that one address and to no other node that the cluster names. So a tunnel works. **Prove** through a tunnel.
- **TLS:** `--ssl`, and ksproxy sets `SSL_CERTFILE` and `SSL_VALIDATE` for every call; they win over any file. `cqlsh` has no "try TLS, else plain", and it checks a certificate only against a CA file, never against the CAs of the machine. So: no `tls` and no `caFile` is a plain connection; `"tls": "require"` is TLS without a check; `caFile` makes it `verify`. `"tls": "prefer"` is an inventory error for this kind.
- **The name in the certificate** is not compared by Cassandra's `cqlsh`. `scylla-cqlsh` can (`SSL_CHECK_HOSTNAME`). **Prove** both with a certificate of a wrong name, and decide then what `verify` promises and whether it works through a tunnel.
- **The question when the target opens:** `select release_version from system.local` (`select 1` is no CQL).
- **Read-only:** CQL has no read-only setting for a session. The first word must be `SELECT`, or `LIST`, `DESCRIBE`, `DESC` where a rule allows it. A batch is a write.
- **Refused as the first word, always:** the commands of `cqlsh` itself: `CAPTURE`, `CLEAR`, `CLS`, `COPY`, `DEBUG`, `ELAPSED`, `EXIT`, `QUIT`, `EXPAND`, `HELP`, `?`, `HISTORY`, `LOGIN`, `PAGING`, `SERIAL`, `CONSISTENCY`, `SHOW`, `SOURCE`, `TRACING`, `UNICODE`, `USE`. `COPY`, `SOURCE` and `CAPTURE` read and write files of this machine; `DEBUG` opens Python's debugger.
- **The reader:** texts in `'...'` and `$$...$$`, names in `"..."`, and three kinds of comment (`--`, `//`, `/* */`), all refused as today.
- **Prove:** login right and wrong, what a refused login prints, the limits of rows and bytes, on Cassandra and on ScyllaDB.

### `mssql`

- **The run:** `sqlcmd -S tcp:HOST,PORT -U USER -d DATABASE -x -X1 -b -l 5 -t N -Q STATEMENT`, with the password in `SQLCMDPASSWORD` of the program's environment, never on the command line. `HOME` is the empty private folder, so no saved settings of `sqlcmd` are read.
- **`-x`** turns the variables of `sqlcmd` off: `$(NAME)` stays text. **`-X1`** turns `ED` and `!!` off.
- **Through a tunnel:** `-S tcp:127.0.0.1,LOCALPORT --server-name HOST`. The program dials the tunnel and uses the real name for the login and for the check of the certificate. So `"tls": "verify"` works through a tunnel for this kind, which `postgres` and `mysql` cannot do. Every dial goes to the tunnel, also when the server sends the client on to another host (the "Redirect" of Azure). **Prove** with a server behind a tunnel; the redirect cannot be tried in a container, and the page says so.
- **TLS:** `-N` and `-C` from the `tls` of the target. `sqlcmd` has no option for a CA file. **Prove** how a private CA reaches it on Linux and on macOS (`SSL_CERT_FILE`, or `-J` with the server's own certificate); if it cannot on macOS, `caFile` is refused there with a clear text.
- **T-SQL needs no `;` between two statements:** `select name from shop.items delete from shop.items` is two. So on a read-only target the first word is `SELECT` or `WITH`, and a word that begins a statement is refused at any place outside quotes (the list of plan 6: `insert`, `update`, `delete`, `merge`, `into`, `exec`, and the others). A column of such a name is written `[use]`.
- **No read-only setting holds here either.** The page says: give the agent a login that has only `db_datareader`.
- **Refused as the first word, always:** the commands of `sqlcmd` itself: every word that starts with `:`, and `!!`, `GO`, `EXIT`, `QUIT`, `RESET`, `ED`, `ON ERROR`. `:r` reads a file of this machine, `:out` writes one, `:connect` goes to another server, `EXIT(...)` runs a query.
- **The question when the target opens:** `select @@version`.
- **Prove:** that `'$(SQLCMDPASSWORD)'` comes back as it is; how a value with a line end prints; what the program sends before the login is safe; the ODBC version.

### `oracle`

- **The run:** `sqlplus -S -L -R 3 /nolog` in the empty private folder, without `SQLPATH`, `ORACLE_PATH` and `TWO_TASK`. Everything else goes in on standard input, so neither the password nor the statement is on a command line.
- **On standard input, in this order:** `WHENEVER SQLERROR EXIT FAILURE`; fixed settings with `SET DEFINE OFF`; `connect`; the fixed settings again (the file `glogin.sql` of the installation runs after each `connect`); the read-only line; the statement; its end (nothing when it ends with `;`, else a line with `/`); `EXIT ROLLBACK`, or `EXIT COMMIT` on a read-write target.
- **`-R 3`** turns off the commands of `sqlplus` that reach this machine: `HOST`, `EDIT`, `SPOOL`, `START`, `@`, `@@`, `GET`, `SAVE`, `STORE`. **Prove** that version 23.26 still has it and what it leaves on.
- **The libraries.** `sqlplus` of the Instant Client needs the folder of its libraries in `LD_LIBRARY_PATH` (macOS: `DYLD_LIBRARY_PATH`), which ksproxy does not pass on today. ksproxy sets it to the folder of the program that the owner named. **Prove** on Linux and macOS.
- **Read-only:** `SET TRANSACTION READ ONLY` before the statement, and the first word `SELECT` or `WITH`. Refused at any place outside quotes: `FOR UPDATE`, and `FUNCTION` and `PROCEDURE` written inline after `WITH`. The transaction setting alone is not enough: a statement that changes a table's layout ends it first.
- **One line** of at most 2,000 characters, no `-` at its end (`sqlplus` joins the next line to it). A password with `"`, a line end or a control character is refused before anything opens.
- **`$` and `#` are signs of a name** (`v$session`). `q'[...]'` is refused, as today.
- **TLS:** `tls` and `walletFolder`; the folder is protected from `local` targets as key files are.
- **The question when the target opens:** `select banner from v$version`. **Prove** that an account with only `CREATE SESSION` may ask it; else `select 1 from dual`.
- **Prove:** what a failed login prints and that nothing runs after it; wide columns; the forms in which the password could come back; a listener that sends the client to another host.

## Where the code goes

| File of the branch `rust` | Change |
| --- | --- |
| `rust/crates/sql/src/engines/sql/reader.rs`, `words.rs`, `patterns.rs`, `rules.rs` | Three more values of `Dialect`: `Cql`, `Tsql`, `Oracle`, with their quotes, comments and signs of a name |
| `rust/crates/sql/src/engines/sql_service/kind.rs` | The question at open comes from the kind (today the fixed `select version()`). The fields `keyspace` and `service`. A kind may ask for the statement on standard input. The values of `tls` that a kind takes |
| `rust/crates/sql/src/cassandra.rs`, `mssql.rs`, `oracle.rs` | New: one `SqlKind` each: the run, the fixed lists, the server names, the forms of the password |
| `rust/crates/base/src/paths.rs` | `cqlsh_bin`, `sqlcmd_bin`, `sqlplus_bin` beside `psql_bin` |
| `rust/crates/base/src/command.rs` | The library folder for `sqlplus` |
| `rust/crates/base/src/credentials.rs` | The keys of `credentials` of the three kinds |
| `rust/crates/kinds/src/lib.rs` | Three lines in `all()` |
| `rust/crates/start/src/rule_tester.rs`, `rust/crates/web/src/fields.rs` | The list of kinds and the fields that the page shows |
| `docs/kinds/cassandra.md`, `mssql.md`, `oracle.md`; `docs/SQL-KINDS.md`, `docs/WORKS-WITH.md`, `README.md`, `site/index.html`, `docs/LOGIC.md`, `CHANGELOG.md` | The documents. The site needs a preview for the owner |
| `scripts/e2e.sh`, `.github/workflows/e2e.yml` | The three servers as a job of their own: SQL Server and Oracle need 2 GB of memory each |

## Order and sessions

```mermaid
flowchart LR
    T["Trials: 3 sessions"] --> S["Shared code"]
    S --> C["cassandra"]
    S --> M["mssql"]
    S --> O["oracle"]
    C --> A["Attack and review"]
    M --> A
    O --> A
    A --> R["Alpha release"]
```

1. **Trials, three sessions at once (Sonnet).** One per program, against the real server in a container. Each answers its **prove** lines with the commands and their output, and writes no ksproxy code. Needs points 1 to 3 of the owner's list.
2. **Shared code, one session (Sonnet builds, Opus writes the three dialect readers).** The table above without the three kind files. The reader must cut a text exactly as the server and the client program do: 200 texts per dialect, each compared with the real program.
3. **The three kinds, three sessions at once (Sonnet).** Each owns its kind file, its page and its e2e target, and touches no shared file. Test first, every line covered.
4. **Attack, three Opus sessions at once,** each against one kind on the real server: reach a file or a program of this machine, another server, a write on a read-only target, the password.
5. **One Opus review of the whole branch.** Then the main session joins it into `rust`, and CI runs once, on that join.
6. **Release as an alpha** only with the owner's yes: the three kinds are marked alpha in the documents until he says otherwise.

Each session gets the commit rules of `HANDOFF-CLOUD.md` in its first message, and its model is named in the call that starts it.

## Done means

- The suite passes with every line covered, also in the Mac copy and as a user who is not root.
- Each kind has its page under `docs/kinds/`, its line in `docs/WORKS-WITH.md`, `README.md` and the site, an example, and a target in the e2e.
- `scripts/e2e.sh` passes once on the final commit.
- Every **prove** line has its answer in the page of the kind or in a test.
- The attack and the review leave no Critical or Important finding open.

## What the trials of 2026-12-24 changed

Measured in nested sessions against real servers in containers. Where this section and the text above differ, this section holds.

### cassandra (Cassandra 5.0.9, ScyllaDB 2026.4; cqlsh 6.2.2, scylla-cqlsh 6.1.4)

- **One program only: Cassandra's `cqlsh`,** also for ScyllaDB. `scylla-cqlsh` sends the login to a second port of the host (19042) that the entry does not name, and has no `--disable-history`. `--version` prints the same in both; `--help` tells them apart (`--disable-history`).
- **TLS is done by ksproxy itself** (the owner: "ksproxy checks TLS"). `cqlsh` 6.2.2 does not check the server's certificate, whatever is set. ksproxy opens the TLS connection, checks CA and host name, and `cqlsh` talks plain to a local port of ksproxy for the length of the call.
- **`tls` of a cassandra target** (the owner on 2026-12-24: "yes, build it like that"): left out is a plain connection; `"require"` is encrypted without a check of the certificate; `"verify"` checks CA and host name and is the default when `caFile` is set. ksproxy makes the connection in each TLS case.
- **The statement goes on standard input,** not `-e`: one line, one `;` added, then the input is closed. Never a second line. With `-e` an unclosed quote runs nothing and exits 0.
- **Refused by the reader:** any `;` outside quotes (a command of `cqlsh` after a `;` runs), comments, an unclosed quote or `$$`, NUL, a first word that is not ASCII letters.
- `HOME` is the private folder of the call: `cqlsh` moves the history file of the real home.
- A password with a line end or with a space at either end, and a user name with `%`, are refused when the target opens.
- Exit codes: 0 fine; 1 connection, login, keyspace; 2 statement. The line `WARNING: cqlsh was built against` is dropped from the output.
- The question at open: `select release_version from system.local`. ScyllaDB is known by the column `supported_features` of `system.local`.
- For the document: a role with only SELECT can still change its own password; `DESCRIBE` shows the schema to every login.

### mssql (SQL Server 2022; go-sqlcmd 1.11.0)

- **No `-X1` and no `-t`.** `-X1` makes `sqlcmd` ignore the password variable; `-t` ends with exit code 0.
- **The run:** `sqlcmd -S tcp:HOST,PORT -U USER -d DB -x -b -l 5 -N true [-C] [--server-name HOST] -k 1 -s 0x1F -i FILE`. The file is private and holds the statement, `GO`, a `print` of a random marker, `GO`. A call passed when the exit code is 0 and the last line is the marker. ksproxy keeps its own time limit and ends the program.
- **Environment:** `HOME` is an empty private folder (a `sqlconfig` file of the real home would replace the password), the user and password variables, `SSL_CERT_FILE` for `caFile`. No other variable of `sqlcmd`.
- **`tls`:** `verify` is `-N true`; `require` is `-N true -C`. Nothing weaker: without `-N` the rows travel unencrypted and a server without TLS gets the password.
- `-x` is needed: without it `$(NAME)` reads the environment of the program.
- **Refused by the reader:** a line end of any kind, a byte order mark, non-ASCII outside quotes, and at the start `:`, `!!`, `EXIT`, `QUIT`, `GO`, `RESET`, `ED`, `ON ERROR`.
- **To decide when the kind is built:** the width option. `-y 0` gives whole values and right binary but no column names; `-y 8000 -W` gives names, cuts at 8000 and prints binary wrongly.
- The program is known by `Version: v1.11.0` in `--version`; at least 1.10.0.
- For the document: two statements run with or without `;`; a server that sends the client to another address is followed; a login with read rights can lock tables, make temporary tables and change its own password.

### oracle (Oracle Free 23.26.4; sqlplus of Instant Client 23.26.2)

- **A statement line is at most 4000 bytes, with its terminator.** sqlplus drops a line of 4999 bytes with exit code 0, and cuts a line over 14999 bytes and reads the rest as a new line of its own, also inside a quoted value. The kind refuses the longer text before the run.
- **The fixed `SET` lines are sent again after `CONNECT`,** with `SET CMDSEP OFF`, `DEFINE OFF`, `SQLTERMINATOR ";"`: the file `glogin.sql` of the program folder runs after each `CONNECT`, also with `-R 3`, and can undo them.
- **`WHENEVER SQLERROR EXIT FAILURE ROLLBACK` and the same for `OSERROR`, before `CONNECT`.** Without it an expired password makes sqlplus read the next input lines as a new password. `EXIT` and the end of input commit.
- **Exit code 0 is no proof.** Errors of sqlplus itself (`SP2-`) end with 0. After the statement comes `PROMPT` with a random mark; a call passed when the mark is there and no line outside a quoted value starts with `SP2-`.
- **First words:** only those that sqlplus sends to the server (select, with, insert, update, delete, merge, create, alter, drop, truncate, grant, revoke, commit, rollback, savepoint, set transaction, set role, set constraint, explain, lock, comment, analyze, rename, audit, noaudit, associate, disassociate, flashback, purge, call, validate). A PL/SQL block cannot run on one line.
- **The connect text is `//HOST:PORT/SERVICE:dedicated`.** Without `:dedicated` a shared server sent the client to another address, past a tunnel. A password with `"`, a line end, NUL or over 1024 bytes is refused when the target opens; it goes in double quotes.
- **Folders and files:** `HOME`, `TMPDIR` and the working folder are private and empty; `TNS_ADMIN` holds a `sqlnet.ora` that ksproxy writes (sqlplus also reads `.sqlnet.ora` and `.tnsnames.ora` of the home). `NLS_LANG=AMERICAN_AMERICA.AL32UTF8`, `LD_LIBRARY_PATH` to the program folder.
- **Output:** `SET MARKUP CSV ON QUOTE ON`, `NUMWIDTH 50`, `NUMFORMAT TM9`, `LONG 32000`, `LONGCHUNKSIZE 32000`, `TAB OFF`, `PAGESIZE 0`, `TRIMOUT ON`. A CLOB is cut at 32000 characters.
- **TLS:** sqlplus takes no PEM file of a CA, only a wallet. So `tls` is done by ksproxy itself, as for `cassandra`: to prove in the build that the listener answers a client that speaks through ksproxy's TLS connection. If it does not, `tls` waits and the owner is told.
- **For the document:** `SET TRANSACTION READ ONLY` does not stop a function with its own transaction, a scheduler job, or DDL; the rights of the login are the limit. There is no time limit on the server; a call that waits can go on after the program is ended. A login with read rights can lock a table and change its own password.
- No fixed list of refused packages or words (`dbms_`, `utl_`): the owner did not ask for one.
- The program needs `libaio` on the machine; it is known by `Release 23.26.2.0.0` in `sqlplus -V`.
