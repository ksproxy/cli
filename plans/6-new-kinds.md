# 6. New kinds: ClickHouse, Trino, Cassandra, SQL Server, Oracle, as an alpha

**2026-12-24: `cassandra`, `mssql` and `oracle` are planned anew in `13-cassandra-mssql-oracle.md`, for the Rust version. Read that file for these three; this one still holds ClickHouse and Trino.**

Read `HANDOFF-CLOUD.md` first; its sections 3 and 4 bind here. Branch `new-kinds`, from `origin/main`. No code exists yet.

**Goal:** an agent can query these five databases through ksproxy, with the same rules, read-only guard, log and hiding as `postgres` and `mysql` have.

## Ask the owner first

All in one message. ClickHouse and Trino need no answer but the one on their images, so begin with the shared code and these two.

1. **Decided on 2026-12-22, do not ask again: Cassandra, SQL Server and Oracle are reached by their client programs,** which the user installs (the owner: "Use the client programs"). No npm package. ClickHouse and Trino speak HTTP and need neither.

   So "choice b" and the points "With `cqlsh`", "With `sqlcmd`" and "With `sqlplus`" below hold. The points "With the package" are void.

   **Take a program that is maintained** (the owner, 2026-12-22: "make sure you choose the correct package to install"). Looked up that day; look again before you begin, and show him the result:

   | Kind | Program | Newest release found | To look at |
   | --- | --- | --- | --- |
   | `cassandra` | `cqlsh`, which comes with Cassandra; `scylla-cqlsh` for ScyllaDB | `scylla-cqlsh` 6.1.4 of 2026-12-15 | `cqlsh` on PyPI (6.2.2 of 2026-04-16) is a repackaging by volunteers |
   | `mssql` | Microsoft's `sqlcmd` | the Go version, 1.11.0 of 2026-11-18 | there is an ODBC version too, and Microsoft lists differences between them: try both. Not `mssql-cli`: its last release is of 2020 |
   | `oracle` | `sqlplus` | gets new commands in 26ai; no notice found that it is retired | Oracle's SQLcl is another program |

2. **The images** for the trials and the e2e: ClickHouse, Trino, Cassandra, ScyllaDB. Name each with its source and size.
3. **Two licences** that he must accept himself: Microsoft's for the image of SQL Server, and Oracle's own terms for what is in `gvenzl/oracle-free`. Without his yes, that kind waits.

**Models:** Sonnet for the entries, the connections, the trials, the e2e and the documents. Opus for the readers of the five dialects with their refusals (one missed word lets a write through), for the attack on each kind, and for the reviews.

## All five kinds

Each follows `postgres` and `sqlite`: inventory, rules on SQL words, fixed refusals before the rules, read-only by default, TLS the owner's choice, secrets hidden, `doctor`, tunnels, `block` and `review`. **ksproxy runs the statement as the agent wrote it or refuses it;** it never wraps or changes it.

| Kind | Label | Tool | Word in `sql.js` |
| --- | --- | --- | --- |
| `clickhouse` | `ch` | `clickhouse_query` | `clickhouse` |
| `trino` | `trn` | `trino_query` | `trino` |
| `cassandra` | `cass` | `cassandra_query` | `cql` |
| `mssql` | `ms` | `mssql_query` | `tsql` |
| `oracle` | `ora` | `oracle_query` | `oracle` |

1. **A list of allowed first words on a read-only target,** not only a list of refused ones: `SELECT`, `WITH`, and the words named below for each kind.
2. No comments, as in `src/kinds/engines/sql.js` today, with the signs of each dialect.
3. **No flag of their own:** their targets are chosen in the picker, with `--all` or with `--project`.
4. Each kind starts with a trial against a real server in a container. When a point under *to prove* comes out as "no", change this plan and tell the owner before any code of that kind.
5. **Only with a client program (choice b):** a text with `LF` or `CR` is refused (`write the statement on one line`), since such a client looks for its own commands and for the end of a statement at every line, also inside quotes.

**The reader must cut a text exactly as the server does.** When it is not sure, it refuses. Each dialect is compared with a real server: 200 texts with odd quotes, the words that ksproxy saw beside what the server ran.

### The shared code first

`src/kinds/engines/sql-service.js` carries the SQL kinds. Since this plan was written it got connection strings, `userEnv` and one question to the server at each open (`askServer`). Look at what is there before you add anything.

- The text of the question at open comes from the kind: `select 1` is no statement in CQL, and Oracle before 23 wants `from dual`.
- `agentSection` says `the statement runs in a read-only transaction`. Only where that is true.
- When a login may write on a read-only target, or the server does not hold read-only, the open says so in a warning, as 0.17.0 does it for some servers (`NOT_HELD`).
- The helpers for rules on SQL words are exported for the two kinds over HTTP: `http-service.js` judges method and path, it cannot carry SQL.
- `src/kinds/engines/http.js`: `send` gives status, type and body as one text and fixes `accept` and `content-type`; the two become a choice of the kind. No `caFile` for the kinds over HTTP: `extraCaFiles` does that.
- `src/kinds/engines/sql.js`: for each dialect the quotes, the backslash (`BACKSLASH_WHY`), comments, texts with a letter in front (`N'..'`, `U&'..'`), `PATTERN_QUOTES`; `patternCapitals` throws for a dialect that it does not know.
- For every kind: `src/kinds/index.js`, `src/paths.js` (only with a program), the table of `ksproxy start`, `ksproxy --interactive`, the web page (item 3), `docs/KINDS.md`, e2e, golden texts.

## `clickhouse`

The owner ordered this kind on 2026-12-16.

- **Entry:** `name`, `url`, `database`, `userEnv` or `user`, `passwordEnv` (may be missing: an account without a password exists), `readOnly`, `tunnel`, and the shared fields.
- **Way:** `POST /` with the statement as the body. ksproxy sets the query (`database`, `default_format=TabSeparatedWithNames`, `wait_end_of_query=1`, `readonly=1`, `max_execution_time`) and sends the login in `X-ClickHouse-User` and `X-ClickHouse-Key`, never in the address.
- **Read-only held by the server:** `readonly=1` refuses writes, changes of tables and `SET`. An account whose own profile is read-only refuses these settings with error 164. Only then they are left out, and only when `getSetting('readonly')` gives 1 or 2; else the target is skipped. With 2 it opens with a warning, since 2 is weaker.
- **First words, read-only:** `SELECT`, `WITH`, `SHOW`, `DESCRIBE`, `DESC`, `EXPLAIN`, `EXISTS`.
- **Always refused, unless a rule names the word:** `SETTINGS` inside a statement when the server does not hold `readonly=1`; `INTO OUTFILE`, `FROM INFILE`; as a table or as a plain function: `file`, `url`, `urlCluster`, `s3`, `s3Cluster`, `gcs`, `hdfs`, `azureBlobStorage`, `iceberg*`, `deltaLake*`, `remote`, `remoteSecure`, `cluster*`, `mysql`, `postgresql`, `redis`, `mongodb`, `sqlite`, `jdbc`, `odbc`, `executable`, `dictGet*`, `reverseDNSQuery`. `cluster` runs under `readonly=1`, so the server alone does not hold it.
- `//` and `# ` begin comments here: refused.
- **To prove:** the functions above under `readonly=1`; an error in the middle of an answer.

## `trino` (also Presto)

- **Entry:** `url`, `catalog` and `schema` (letters, digits, `_`, `-`), `user` or `userEnv`, `passwordEnv` or `tokenEnv`, `flavor` (`trino`, the default, or `presto` for the other header names), and the shared fields. A password or token over plain http is refused by the server; ksproxy warns.
- **Way:** `POST /v1/statement`, then `GET` the `nextUri` until it is gone, `DELETE` it at the time limit or when the agent leaves. **From `nextUri` only path and query are taken, and the path must start with `/v1/statement/`;** they go to the target's own address. So a server cannot lead ksproxy, and its login, to another host or to another path behind the same gateway. `GET` is tried again on `429`, `502`, `503` and `504`, `POST` only on `429` and `503`: after the other two the statement may have run already.
- The rows come as JSON and are printed as the other kinds print a table; the output limit ends the reading of pages.
- **First words, read-only:** `SELECT`, `WITH`, `VALUES`, `TABLE`, `SHOW`, `DESCRIBE`, `EXPLAIN`. `EXPLAIN ANALYZE` only before `SELECT` or `WITH`, since it runs the statement.
- **Always refused:** the table functions that pass SQL text to another database, `system.query` and `raw_query`, unless a rule names them: Trino does not check that text.
- **Read-only:** there is no switch for one request. The first words hold it, and the account: the documents show the rules of the server (`access-control`), and the open says in a warning that the account is the real lock.

## `cassandra` (also ScyllaDB)

- **First words, read-only:** `SELECT`, and `LIST` by rule. `DESCRIBE` and `DESC` too, as far as the server answers them itself.
- A batch (`BEGIN BATCH`) is a write.
- **With the package:** one connection for each call, in the helper process of item 4. Only the address of the entry is used, never one that the cluster names. No prepared statement and no value of its own: the text goes as it is.
- **With `cqlsh`:** its own commands are refused: `CAPTURE`, `CLEAR`, `CLS`, `COPY`, `DEBUG`, `ELAPSED`, `EXIT`, `QUIT`, `EXPAND`, `HELP`, `?`, `HISTORY`, `LOGIN`, `PAGING`, `SERIAL`, `CONSISTENCY`, `SHOW`, `SOURCE`, `TRACING`, `UNICODE`, `USE`. The password goes through a credentials file that a small `cqlshrc` names in `[auth_provider]`; both files private, in the private folder, removed after the call. `SSL_CERTFILE` and `SSL_VALIDATE` of the environment win over the file: ksproxy sets them or takes them out. It checks no host name, so `verify` through a tunnel stays refused.
- **To prove:** login, TLS with a wrong name in the certificate, and the limits, on Cassandra and on ScyllaDB.

## `mssql` (SQL Server, Azure SQL)

- **T-SQL needs no `;` between two statements:** `select name from shop.items delete from shop.items` is two. So on a read-only target the first word is `SELECT` or `WITH`, and a word that begins a statement is refused **at any place outside quotes**: insert, update, delete, merge, into, exec, execute, drop, create, alter, truncate, use, set, declare, begin, commit, rollback, save, shutdown, kill, dbcc, backup, restore, deny, grant, revoke, waitfor, enable, disable, throw, raiserror, print, if, while, goto, return, open, close, fetch, bulk, reconfigure, checkpoint, openrowset, openquery, opendatasource. A column with such a name is written `[use]`. With `"readOnly": false` two statements cannot be told from one; the open says so in a warning.
- **No transaction around the statement.** What is left beside the words: a login that has only `db_datareader`, which the documents name as the real lock. The open warns when the login can write.
- **With the package:** encryption and the check of the certificate are set by hand from the `tls` of the target. A server that sends the client to another host (routing, the "Redirect" of Azure) is not followed: that would leave the tunnel and take the login along.
- **With `sqlcmd`:** refused as the first word of the line: everything with `:` or `!!`, `GO` (also `GO 5`), `EXIT`, `QUIT`, `RESET`, `ED`, `ON ERROR`. `-x`, so that `$(NAME)` is no variable, with a test that `'$(SQLCMDPASSWORD)'` inside quotes comes back as it is. `-I`, so that `"..."` is a name and not a text.
- **To prove:** how values with a line end print; the redirect; what the program sends before the login is safe.

## `oracle`

- **Entry:** `host`, `port` (1521), `service` (letters, digits, `.`, `_`, `-`), `user` or `userEnv`, `passwordEnv`, `readOnly`, `tls`, `walletFolder` (the folder of Oracle's own certificates; protected from `local` targets as key files are), `tunnel`, and the shared fields.
- **First words, read-only:** `SELECT` or `WITH`. Refused at any place outside quotes: `SELECT ... FOR UPDATE`, and inline `FUNCTION` and `PROCEDURE` after `WITH`.
- **Read-only:** `SET TRANSACTION READ ONLY` as a statement of its own before the agent's. A function called in a `SELECT` can still write on its own: the real lock is an account with `CREATE SESSION` and `SELECT` only, and the documents say so.
- **Always refused:** packages that reach files, the network or jobs: `UTL_FILE`, `UTL_HTTP`, `UTL_TCP`, `UTL_SMTP`, `UTL_INADDR`, `DBMS_SCHEDULER`, `DBMS_JOB`, `DBMS_JAVA`, `DBMS_SQL`, `DBMS_XMLGEN`, `DBMS_XMLQUERY`, `DBMS_XSLPROCESSOR`, `DBMS_LDAP`, `DBMS_CLOUD`, `DBMS_PIPE`, `DBMS_LOB`, `BFILENAME`, `APEX_WEB_SERVICE`, `HTTPURITYPE`, `DBURITYPE`, `XDBURITYPE`, inline `EXTERNAL (...)` tables, and names with `@` (a link to another database).
- `$` and `#` are signs of a name in this dialect (`v$session`). `q'[...]'` is refused, as today.
- **With the package:** thin mode only; no automatic commit, and at the end a rollback, or a commit with `"readOnly": false`; the agent's text goes as it is. A listener that sends the client to another host (`REDIRECT`) is not followed out of the tunnel.
- **With `sqlplus`:** `sqlplus -S -L -R 3 /nolog` in an empty private folder, without `SQLPATH`, `ORACLE_PATH` and `TWO_TASK`. On standard input, in this order: `WHENEVER SQLERROR EXIT FAILURE`, fixed settings with `SET DEFINE OFF`, `connect`, **the fixed settings again** (`glogin.sql` runs after each `connect`), the read-only line, the statement, its end, `EXIT ROLLBACK` (read-write: `EXIT COMMIT`). When the agent's text ends with `;`, nothing is added; when it does not, a line with `/` follows. One line of at most 2,000 characters, no `-` at its end. A password with `"`, a line end or a control character is refused with a clear text.
- **To prove:** what a failed login gives; that nothing runs after it; wide columns; the forms in which the password could come back; the redirect.

## Order

```mermaid
flowchart LR
    S["Shared code"] --> T["trino"] --> C["clickhouse"]
    S --> P["Trials of the programs"] --> A["cassandra"] --> M["mssql"] --> O["oracle"]
    C --> E["Review and alpha"]
    O --> E
```

The two rows may run at the same time, each in its own worktree. Both touch `sql.js`: the second to finish brings them together. When an answer of the owner is missing, finish the other kinds and tell him which one waits.

**The attack, for each kind.** One Opus agent tries to run what is refused, against the real server in its container: two statements with and without `;`, a line end inside quotes, commands of the client, odd quotes, wide and invisible signs, functions that reach files or the network, a write inside a `SELECT`, a server that sends the client elsewhere. What the server's own log shows as run is compared with what ksproxy allowed.

## Done when

- The suite passes as a normal user with 100% coverage, but for the tests that fail on `origin/main` in the container too.
- Each kind has its page under `docs/kinds/`, its line in `docs/WORKS-WITH.md`, `README.md` and the site, an example, and a target in the e2e (as far as the owner allowed the image).
- `scripts/e2e.sh` passes once on the final commit.
- The attack and one Opus review of the whole branch leave no Critical or Important finding open.
