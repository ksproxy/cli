# The mssql kind

Run one statement at a time on SQL Server or Azure SQL, through Microsoft's `sqlcmd`. The agent uses the `mssql_query` tool. The word for `ksproxy check` is `mssql`. Shared parts: [SERVICES.md](../SERVICES.md#what-every-service-kind-has-in-common), [RULES.md](../RULES.md#rule-tokens), [SQL-KINDS.md](../SQL-KINDS.md), and [what no rule protects against](../SERVICES.md#what-these-kinds-do-not-protect-against).

**Contents**

- [In short](#in-short)
- [Set it up](#set-it-up)
- [The fields](#the-fields)
- [The question when the target opens](#the-question-when-the-target-opens)
- [TLS](#tls)
- [How a statement arrives](#how-a-statement-arrives)
- [What you take on](#what-you-take-on)
- [Limits and the time limit](#limits-and-the-time-limit)
- [Block rules](#block-rules)
- [Examples](#examples)

## In short

- **One call, one line.** `mssql_query { target, query, timeout_seconds? }`. ksproxy cuts the line into words and matches them against `allow` ([how](../SQL-KINDS.md#how-a-statement-becomes-words)).
- **Read-only by default.** A text must start with `SELECT` or `WITH` and hold no word that can begin a statement, unless you write `"readOnly": false`.
- **No column names.** A result holds whole values, its columns separated by the character U+001F.
- **Your client.** Microsoft's Go `sqlcmd` 1.10.0 or newer runs here. The password is only in its environment.
- **No flag, label `ms`.** Choose it in the picker or with `--all`.

> [!WARNING]
> Give the agent a login that may only read, such as a member of `db_datareader`. SQL Server has no read-only setting for a session: rules match words, not meaning.

## Set it up

1. Install [Microsoft's `sqlcmd`](https://github.com/microsoft/go-sqlcmd), the Go version.
2. Add the database under `mssql` in `~/.config/ksproxy/inventory.json`:

   ```json
   {
     "targets": {
       "mssql": [
         {
           "name": "crm-db",
           "host": "db1.example.com",
           "database": "crm",
           "credentials": { "user": "agent_ro", "password": { "from": "secret", "key": "CRM_DB_PASSWORD" } },
           "tls": "verify",
           "description": "crm database, read only",
           "allow": ["select \\* from dbo.customers where id = *"]
         }
       ]
     }
   }
   ```

3. Remember the password, hidden ([SECRETS.md](../SECRETS.md#set-it-up)): `ksproxy secrets set CRM_DB_PASSWORD`
4. Test a rule. Nothing is opened: `ksproxy check mssql crm-db "select * from dbo.customers where id = 7"`
5. Open it: `ksproxy start --all`

## The fields

| Field | Takes |
|---|---|
| `host` | Letters, digits, `.` and `-`; at most 253 characters; may not start with `-`. A named instance (`db1\name`) or a port after a comma is refused: write `port`. |
| `port` | 1 to 65535. Default 1433. |
| `database` | 1 to 63 letters, digits, `_`, `-` and `.`, not starting with `-`. |
| `credentials` | The login: the keys below. |
| `readOnly` | On unless you write `false`. |
| `tls`, `caFile` | [TLS](#tls). |
| `tunnel`, `portforward` | Below. |
| `allow`, `block`, `review` | Rules that allow, [rules that refuse](#block-rules), and the reviewer for what no rule matches ([MODEL-REVIEW.md](../MODEL-REVIEW.md)). |
| `description` | Optional text for the agent. |

| Key of `credentials` | Takes |
|---|---|
| `user` | The user name as plain text (1 to 63 letters, digits, `_`, `-` and `.`, not starting with `-`), or a source. |
| `password` | A source: the password. |

- **Sources.** A source is `{ "from": "secret", "key": "NAME" }`, or `env`, `file` or `bash`: [the four sources](../SECRETS.md#the-four-sources).
- **No connection string.** `credentials.uri` is not a field of this kind.
- **Tunnel.** `sqlcmd` connects to `127.0.0.1` and a loopback port of `start`, and logs in under the name in `host`. See [TUNNELS.md](../TUNNELS.md#what-each-kind-does).
- **Port forward.** `portforward` replaces `host`, `port` and `tunnel`: they come from its `to` ([TUNNELS.md](../PORTFORWARDS.md#in-short)).
- **Installed.** `sqlcmd` must be on the `PATH` of `ksproxy start`. `KSPROXY_SQLCMD` may name another.

## The question when the target opens

`ksproxy start` and `ksproxy doctor` first run `sqlcmd --version`, then `select @@version` once.

> [!IMPORTANT]
> Only Microsoft's Go `sqlcmd` 1.10.0 or newer is taken. Any other, the ODBC `sqlcmd` of `mssql-tools18` too, leaves the target `SKIPPED`.

<details>
<summary>The exact texts</summary>

- **The reason:** `this sqlcmd is not Microsoft's Go sqlcmd 1.10.0 or newer`
- **The way out:** `install Microsoft's sqlcmd (the Go version) 1.10.0 or newer, or name it in KSPROXY_SQLCMD`

</details>

A failed `ksproxy doctor` check adds the first line that `sqlcmd` printed, such as `mssql: Login failed for user 'agent_ro'. (18456)`.

## TLS

TLS is your choice. Write `tls` or `caFile` to have it.

| The entry has | `sqlcmd` gets | The connection |
|---|---|---|
| no `tls`, no `caFile` | `-N disable` | no TLS |
| `"tls": "require"` | `-N true -C` | encrypted, certificate not checked |
| `"tls": "verify"`, or a `caFile` | `-N true` | encrypted, CA and host name checked |

- **No other value.** There is no `prefer`.
- **A server that demands encryption** skips a target without TLS: `the server demands encryption`, with the way out `set "tls" to "require", or to "verify" with "caFile"` (on macOS `set "tls" to "require", or to "verify"`).
- **Without TLS** the password and the rows are not encrypted on the way.
- **A server without encryption** skips a target with `require` or `verify`: `the server does not offer TLS`.
- **`caFile`** names the CA, and makes `verify` the default. On Linux it is used instead of the CAs of this system.
- **On macOS `caFile` does not work.** `sqlcmd` 1.11.0 has no option for a CA file (its `-J` takes the certificate of the server itself), and on macOS it checks a certificate against the CAs of the keychain. Add the CA to the keychain, leave out `caFile` and write `"tls": "verify"`.
- **On macOS the extra CAs** of `extraCaFiles` do not reach `sqlcmd` either: add them to the keychain.
- **`verify` without `caFile`** uses the CAs of this system ([Trusting a proxy's CA](../SERVICES.md#trusting-a-proxys-ca)).
- **Through a tunnel,** `verify` checks the name in `host`, not `127.0.0.1`.

<details>
<summary>The refusal of `caFile` on macOS</summary>

`"caFile" does not work for mssql on macOS: sqlcmd trusts the CAs of the keychain there; add the CA to the keychain and leave out "caFile"`. The target is `SKIPPED`, and `ksproxy doctor`, `ksproxy validate` and `ksproxy check` say the same.

</details>

## How a statement arrives

The order of the decisions, the words of a statement and what one `*` matches are the same for every SQL kind: [SQL-KINDS.md](../SQL-KINDS.md#how-a-statement-becomes-words). Here is what is SQL Server only.

- **One line.** No line break, also inside a quoted text.
- **Quotes.** `'...'` and `N'...'` are strings. `[...]` and `"..."` are quoted names.
- **Variables of `sqlcmd` are off.** `$(NAME)` reaches the server as it stands.

> [!IMPORTANT]
> T-SQL needs no `;` between two statements. A word that can start a second statement needs a rule that names it ([below](#a-second-statement)). A second `SELECT` needs none.

### A second statement

A word that can begin a statement, found after the first word, passes only when a rule of the target writes that word out. `...` does not open it. This holds on every target.

```text
$ ksproxy check mssql crm-db-rw "update dbo.tickets set assignee = 'ops' where id = 7"
ALLOWED by rule: update ...
$ ksproxy check mssql crm-db-rw "update dbo.tickets set assignee = 'ops' drop table dbo.tickets"
DENIED: "drop" can start a second statement, and no rule of this target names it
```

Here `crm-db-rw` allows `update ...`. Its `SET` belongs to the `UPDATE`, so the first statement runs.

- **A column named like such a word** is written in brackets: `update dbo.shops set [open] = 1`.
- **A second `SELECT` passes,** since it cannot be told from a subquery. So `select * from dbo.a ...` also allows `select * from dbo.a select * from dbo.b`.
- **The words are those** of the [list below](#what-a-read-only-target-refuses), without `NEXT VALUE FOR`.
- **Hints pass:** `option (use hint (...))`, `option (use plan ...)` and `merge join`.
- **The body** of a new procedure, function or trigger is written out in the rule, as is `backup ... to disk`.

<details>
<summary>The words that belong to a first statement</summary>

| The statement | These words pass with it |
|---|---|
| `update` | the first `set`, but none of `update statistics`; the `into` of its `output` list |
| `insert` | the first `into`; the `into` of its `output` list |
| `delete` | the `into` of its `output` list |
| `merge` | `into`; `update`, `insert` and `delete` right after the `then` of a `when` clause; the `set` of that `update` |
| `select` | `into`, before any other `select` |
| `with` | the `insert`, `update`, `delete` or `merge` after the list, and its words |
| `create table`, `alter table` | `delete` and `update` after `on`, and the `set` after them |
| `alter table` | the `add`, `drop`, `alter`, `enable` or `disable` right after the name; `set (...)`; `if` in `drop column if exists` and `drop constraint if exists`; `add` or `drop` of a column property, such as `persisted` |
| `alter database` | the `set` right after the name, or after `scoped configuration` (`for secondary`) |
| `alter role`, `alter server role` | `add` or `drop` before `member` |
| `create or alter` | `alter`, before `view`, `procedure`, `function` or `trigger` |
| `drop` | `if`, in `if exists` right after the kind of object |
| `grant`, `revoke`, `deny` | the permissions before `on`, `to` or `from` |

`exec` is a word of no statement: a rule writes it out, also after `insert into`. A rule that allows `exec` or `sp_executesql` with `...` lets the text inside run as SQL, whatever it holds.

</details>

### What the reader refuses

On top of the [common refusals](../SQL-KINDS.md#how-a-statement-becomes-words), a command of `sqlcmd` at the start of a statement is refused, whatever the rules say: `:`, `!!`, `EXIT`, `QUIT`, `GO`, `RESET`, `ED` and `ON ERROR`. These run on this machine.

<details>
<summary>The exact text</summary>

`"exit" is a command of sqlcmd, not SQL`, with the command in the quotes; short reason `client command`.

</details>

### What a read-only target refuses

A text must start with `SELECT` or `WITH`, also inside brackets. It may not hold, outside quotes, a word that can begin another statement, wherever it stands.

```text
$ ksproxy check mssql crm-db "select * from dbo.customers where id = 7 delete from dbo.customers"
DENIED: "delete" can change data or the schema, and this target is read-only
```

- **A column of such a name** is written `[open]`, `[set]`.
- **Paging passes:** `offset 10 rows fetch next 5 rows only`. Every other `FETCH` is refused.
- **`NEXT VALUE FOR`** moves a sequence, so it is refused too.

<details>
<summary>The words</summary>

`insert`, `update`, `delete`, `merge`, `into`, `exec`, `execute`, `drop`, `create`, `alter`, `truncate`, `use`, `set`, `declare`, `begin`, `commit`, `rollback`, `save`, `shutdown`, `kill`, `dbcc`, `backup`, `restore`, `deny`, `grant`, `revoke`, `waitfor`, `enable`, `disable`, `throw`, `raiserror`, `print`, `if`, `while`, `goto`, `return`, `open`, `close`, `fetch`, `bulk`, `reconfigure`, `checkpoint`, `openrowset`, `openquery`, `opendatasource`, `writetext`, `updatetext`, `send`, `receive`, `setuser`, `dump`, `load`, `add`, `revert`, `deallocate`, `disk`, `next value for`; and the pairs `end conversation`, `get conversation`, `move conversation`, `rename object`, `rename database`, `{call`.

</details>

## What you take on

> [!WARNING]
> **The rights of the login are the limit.** A login with read rights can still lock tables, make temporary tables and change its own password.

> [!WARNING]
> **The server can send the client to another address,** as Azure SQL does. `sqlcmd` follows it. Through a tunnel every connection goes to the tunnel.

## Limits and the time limit

- **Statement size.** At most 16384 bytes.
- **Output.** Past the output limit (256 KiB by default) plus 32 KiB, the program is stopped.
- **Values** come back whole. Binary prints as `0x...` and `NULL` as `NULL`. A tab, a line end or another ASCII control character in a value prints as a space. Characters such as U+0085 print as they are.
- **Time.** The time limit of the call ends `sqlcmd`. ksproxy sets no limit on the server.
- **The run.** `sqlcmd` reads the statement from a private file of the call, never from its command line. Its `HOME` is the empty folder of the call, so no saved settings are read.
- **After `kill -9`** of ksproxy the folder of a running call, with the statement and no password, stays until the next `ksproxy start`.

## Block rules

`block` is a list of rules, written like `allow`. A statement one of them matches is refused, whatever `allow` holds, also with `review`. What a rule sees, the order, errors and warnings: [Block rules](../SQL-KINDS.md#block-rules) and [RULES.md](../RULES.md#block-rules).

```json
{
  "name": "crm-db-rw",
  "host": "db1.example.com",
  "database": "crm",
  "credentials": { "user": "agent_rw", "password": { "from": "secret", "key": "CRM_DB_RW_PASSWORD" } },
  "readOnly": false,
  "allow": ["select ...", "update dbo.customers set status = * where id = *"],
  "block": ["regex(.*password.*)"]
}
```

Here `ksproxy check mssql crm-db-rw "select password from dbo.customers"` is refused with `blocked for this target by the rule block[0]: regex(.*password.*)`.

## Examples

A SQL Server database, through `sqlcmd`.

**Read-only:** read customers.

```json
{
  "name": "crm-db",
  "host": "db1.example.com",
  "database": "crm",
  "credentials": { "user": "agent_ro", "password": { "from": "secret", "key": "CRM_DB_PASSWORD" } },
  "tls": "verify",
  "description": "crm database, read only",
  "allow": ["select \\* from dbo.customers where id = *", "select count(\\*) from dbo.customers"]
}
```

- **Can do:** read one customer by id, and count the rows.
- **Allowed:** `ksproxy check mssql crm-db "select * from dbo.customers where id = 7"`
- **Refused:** `ksproxy check mssql crm-db "select * from dbo.customers where id = 7 or 1 = 1"`: the statement has more words than the rule.
- **Refused:** `ksproxy check mssql crm-db "delete from dbo.customers"`: the target is read-only.
- **Safety:** use a login that is only a member of `db_datareader`.

**Read and write:** tickets may be assigned.

```json
{
  "name": "crm-db-rw",
  "host": "db1.example.com",
  "database": "crm",
  "credentials": { "user": "agent_rw", "password": { "from": "secret", "key": "CRM_DB_RW_PASSWORD" } },
  "tls": "verify",
  "readOnly": false,
  "description": "crm database, may assign tickets",
  "allow": ["select \\* from dbo.tickets where id = *", "update dbo.tickets set assignee = * where id = *"]
}
```

- **Can do:** read one ticket and set its assignee.
- **Allowed:** `ksproxy check mssql crm-db-rw "update dbo.tickets set assignee = 'ops-team' where id = 7"`
- **Refused:** `ksproxy check mssql crm-db-rw "delete from dbo.tickets where id = 7"`: no rule allows `delete`.
- **Safety:** grant `agent_rw` only `SELECT` and `UPDATE` of the `assignee` column of `dbo.tickets`.

**Another example:** a database that only `bastion1` can reach.

```json
{
  "name": "crm-via",
  "host": "db2.example.com",
  "database": "crm",
  "credentials": { "user": "agent_ro", "password": { "from": "secret", "key": "CRM_DB_PASSWORD" } },
  "tls": "verify",
  "tunnel": { "host": "bastion1" },
  "description": "crm database through bastion1, read only",
  "allow": ["select \\* from dbo.customers where id = *"]
}
```

- **Can do:** the same read, through `bastion1` ([TUNNELS.md](../TUNNELS.md)). The certificate is checked against `db2.example.com`.
- **Allowed:** `ksproxy check mssql crm-via "select * from dbo.customers where id = 7"`
- **Refused:** `ksproxy check mssql crm-via "exit"`: a command of `sqlcmd`.
- **Safety:** use a login that may only read.
