# The cassandra kind

Run one CQL statement at a time on a Cassandra or ScyllaDB cluster, through Cassandra's `cqlsh` client. The agent uses the `cassandra_query` tool. The word for `ksproxy check` is `cassandra`. Shared parts: [SERVICES.md](../SERVICES.md#what-every-service-kind-has-in-common), [RULES.md](../RULES.md#rule-tokens), [SQL-KINDS.md](../SQL-KINDS.md), and [what no rule protects against](../SERVICES.md#what-these-kinds-do-not-protect-against).

**Contents**

- [In short](#in-short)
- [Set it up](#set-it-up)
- [The fields](#the-fields)
- [The program](#the-program)
- [The question when the target opens](#the-question-when-the-target-opens)
- [TLS](#tls)
- [How a statement arrives](#how-a-statement-arrives)
- [What you take on](#what-you-take-on)
- [Limits and the time limit](#limits-and-the-time-limit)
- [Block rules](#block-rules)
- [Examples](#examples)

## In short

- **One statement per call.** `cassandra_query { target, query, timeout_seconds? }`. ksproxy cuts it into words and matches them against `allow` ([how](../SQL-KINDS.md#how-a-statement-becomes-words)). The statement is one line.
- **Read-only by default.** CQL has no read-only setting, so a read-only target takes only a statement whose first word is `SELECT`, `LIST`, `DESCRIBE` or `DESC`, unless you write `"readOnly": false`.
- **Your client.** Cassandra's `cqlsh` runs here. The password is only in a private file of the call.
- **No flag.** `ksproxy start` asks which targets to open, or `--all` or `--project NAME`. Label `cass`.

> [!WARNING]
> Use a role with `SELECT` rights only. Rules match words, not meaning: the rights of the role are the real boundary.

## Set it up

1. Add the cluster under `cassandra` in `~/.config/ksproxy/inventory.json`:

   ```json
   {
     "targets": {
       "cassandra": [
         {
           "name": "events-db",
           "host": "events-db.internal.example",
           "keyspace": "events",
           "credentials": { "user": "agent_ro", "password": { "from": "secret", "key": "EVENTS_DB_PASSWORD" } },
           "caFile": "~/certs/db-ca.pem",
           "description": "events keyspace, read only",
           "allow": ["describe tables", "select \\* from clicks where day = *"]
         }
       ]
     }
   }
   ```

2. Remember the password, hidden ([SECRETS.md](../SECRETS.md#set-it-up)): `ksproxy secrets set EVENTS_DB_PASSWORD`
3. Test a rule. Nothing is opened: `ksproxy check cassandra events-db "describe tables"`
4. Check the connection: `ksproxy doctor events-db`
5. Open it: `ksproxy start --all`, or pick it in `ksproxy start`.

> [!TIP]
> Ready entries to copy: [Examples](#examples).

## The fields

| Field | Takes |
|---|---|
| `host` | Letters, digits, `.` and `-`; at most 253 characters; may not start with `-`. |
| `port` | 1 to 65535. Default 9042. |
| `keyspace` | Optional: 1 to 63 letters, digits, `_`, `-` and `.`, not starting with `-`. Without it a statement names a table as `keyspace.table`, in its rules too. |
| `credentials` | `user` and `password`: the login. |
| `readOnly` | On unless you write `false`. |
| `tls`, `caFile` | [TLS](#tls). |
| `tunnel`, `portforward` | Below. |
| `allow`, `block`, `review` | Rules that allow, [rules that refuse](#block-rules), and the reviewer for what no rule matches ([MODEL-REVIEW.md](../MODEL-REVIEW.md)). |
| `description` | Optional text for the agent. |

- **Sources.** `user` is plain text or a source, and `password` a source: `{ "from": "secret", "key": "NAME" }`, or `env`, `file` or `bash`: [the four sources](../SECRETS.md#the-four-sources). There is no `credentials.uri`.
- **Tunnel.** `cqlsh` connects to a loopback port of `start`, which goes to `host` and `port` through the route ([TUNNELS.md](../TUNNELS.md#what-each-kind-does)).
- **Port forward.** `portforward` replaces `host`, `port` and `tunnel`: they come from its `to` ([TUNNELS.md](../PORTFORWARDS.md#in-short)).

## The program

- **Which.** `cqlsh` of Apache Cassandra must be on the `PATH` of `ksproxy start`; `KSPROXY_CQLSH` may name another. It comes with Cassandra, or as the package `cqlsh` from PyPI (Python 3.10 or later). Use it for ScyllaDB too: `scylla-cqlsh` is refused when the target opens.
- **Install it in a venv or with `pipx`.** ksproxy gives `cqlsh` an empty home folder, so a `cqlsh` that finds its own files through your home folder (`pip install --user`) does not run.
- **The credentials file** lives in a private folder for the time of the call; if ksproxy is killed during a call it stays until the next `start`, which removes it.
- **How it runs.** Fixed options, the statement on its standard input with one `;`, the login in a private file of the call, and its home folder empty and private. It reads no `cqlshrc` of yours and writes no history. It talks to the one address of the call and to no other node of the cluster.

<details>
<summary>The refusal texts</summary>

- `this cqlsh is not the one of Apache Cassandra: its --help has no --disable-history`
- `could not run PROGRAM --help`
- `the password starts or ends with a space or holds a line end, which the credentials file of cqlsh cannot hold`

</details>

## The question when the target opens

`ksproxy start` and `ksproxy doctor` run `select release_version from system.local` once. With `verify` or `require` this is the TLS check too.

## TLS

| `tls` | The connection |
|---|---|
| left out | Plain. With a `caFile`, `verify`. |
| `require` | Encrypted. The certificate is not checked. |
| `verify` | Encrypted, and the CA and the host name of the certificate are checked: the CA of `caFile`, else the CAs of this system and of [extra CA files](../SERVICES.md#trusting-a-proxys-ca). |

- **ksproxy makes the TLS connection itself** and `cqlsh` talks plain to a local port of ksproxy for the length of the call. Like the port of a [tunnel](../TUNNELS.md), that port takes a connection of any program of this machine while the call runs.
- **Some certificates and old servers are refused,** such as a host name only in the common name (CN): [the list](../SERVICES.md#trusting-a-proxys-ca).
- **Through a tunnel** `verify` works: the name checked is `host`, not the loopback address.
- **Another value,** such as `prefer`, is an inventory error: `tls: must be "verify" or "require"`.
- **The server** needs `client_encryption_options` on in its `cassandra.yaml` for `require` and `verify`.

## How a statement arrives

The order of the decisions, the words of a statement and what one `*` matches are the same for every SQL kind: [SQL-KINDS.md](../SQL-KINDS.md#how-a-statement-becomes-words). Here is what is CQL only.

- **Quotes.** `'...'` and `$$...$$` are strings, `"..."` is a quoted name. A `uuid` and a blob such as `0x00ff` are one value each.
- **One line, no comment.** A statement holds no line break, no `--`, `//` or `/* */` comment, and a `;` only at its end. A `BEGIN BATCH` statement ends with `APPLY BATCH`.
- **First word.** A word of letters. The commands of `cqlsh` itself are always refused, on every target, whatever the rules say: `CAPTURE`, `CLEAR`, `CLS`, `COPY`, `DEBUG`, `ELAPSED`, `EXIT`, `QUIT`, `EXPAND`, `HELP`, `?`, `HISTORY`, `LOGIN`, `PAGING`, `SERIAL`, `CONSISTENCY`, `SHOW`, `SOURCE`, `TRACING`, `UNICODE`, `USE`. `COPY`, `SOURCE` and `CAPTURE` read and write files of this machine, and `DEBUG` opens a debugger.
- **Read-only.** On a read-only target the first word is `SELECT`, `LIST`, `DESCRIBE` or `DESC`. A batch is a write.

<details>
<summary>Texts of the refusals</summary>

- `"copy" is a command of cqlsh, not CQL`
- `a cql statement must start with a word of letters`
- `"insert" can change data or the schema, and this target is read-only`

</details>

## What you take on

- **On ScyllaDB `DESCRIBE` does not run.** Tried with ScyllaDB 2026.4 and `cqlsh` 6.2.2: the call ends with a warning of `cqlsh` in place of an answer. `SELECT`, `LIST ROLES`, TLS and a refused write work there.
- **A role that may only read** can still change its own password, and `DESCRIBE` shows the schema to every login.
- **No row limit.** `cqlsh` prints every page of a result, up to the output limit. Use `LIMIT`.
- **A statement may go on at the server** after the client is stopped.

## Limits and the time limit

The time limit of a call is `timeout_seconds` (60 by default, 600 at most); `cqlsh` gets it as its request timeout, and is stopped at it. The server has time limits of its own (`read_request_timeout` and others in `cassandra.yaml`). The output is cut at 256 KiB per stream, or `maxOutputKiB`.

## Block rules

`block` refuses a statement whatever `allow` holds, also with `review`. A blocked statement is never sent to the reviewer. What a block rule sees, errors and warnings: [Block rules](../SQL-KINDS.md#block-rules) and [RULES.md](../RULES.md#block-rules).

```json
{
  "name": "events-guard",
  "host": "events-db.internal.example",
  "keyspace": "events",
  "credentials": { "user": "agent_rw", "password": { "from": "secret", "key": "EVENTS_RW_PASSWORD" } },
  "readOnly": false,
  "allow": ["select ...", "update clicks set seen = * where day = *"],
  "block": ["select \\* from secrets ...", "regex(.*password.*)"]
}
```

Here `ksproxy check cassandra events-guard "select * from secrets"` is refused with `blocked for this target by the rule block[0]: select \* from secrets ...`, while `select n from clicks` is allowed by `select ...`.

- **A name with its keyspace** is three words: `secrets` and `events.secrets` need a rule each.
- **A quoted name** keeps its letter case and its quotes: `"Clicks"` is another word than `clicks`.

## Examples

One statement per call, on one line, with no comment.

**Read-only:** read the clicks of a day.

```json
{
  "name": "events-db",
  "host": "events-db.internal.example",
  "keyspace": "events",
  "credentials": { "user": "agent_ro", "password": { "from": "secret", "key": "EVENTS_DB_PASSWORD" } },
  "description": "events keyspace, read only",
  "allow": ["describe tables", "select \\* from clicks where day = *"]
}
```

- **Can do:** list the tables, and read the clicks of one day.
- **Allowed:** `ksproxy check cassandra events-db "describe tables"`
- **Allowed:** `ksproxy check cassandra events-db "select * from clicks where day = '2026-12-24'"`
- **Refused:** `ksproxy check cassandra events-db "select * from clicks"`: the rule needs `where day = *`.
- **Refused:** `ksproxy check cassandra events-db "delete from clicks where day = '2026-12-24'"`: the target is read-only.
- **Refused:** `ksproxy check cassandra events-db "copy clicks to 'clicks.csv'"`: a command of `cqlsh`.
- **Safety:** give the role only `SELECT` on the keyspace.

**Read and write:** clicks may be marked seen.

```json
{
  "name": "events-rw",
  "host": "events-db.internal.example",
  "keyspace": "events",
  "credentials": { "user": "agent_rw", "password": { "from": "secret", "key": "EVENTS_RW_PASSWORD" } },
  "readOnly": false,
  "tls": "require",
  "description": "events keyspace, may mark a click seen",
  "allow": ["select \\* from clicks where day = *", "update clicks set seen = true where day = * and n = *"]
}
```

- **Can do:** read the clicks of a day, and mark one seen.
- **Allowed:** `ksproxy check cassandra events-rw "update clicks set seen = true where day = '2026-12-24' and n = 1"`
- **Refused:** `ksproxy check cassandra events-rw "update clicks set seen = false where day = '2026-12-24' and n = 1"`: the rule writes `true`.
- **Safety:** `"tls": "require"` encrypts but does not check the certificate. Name the CA in `caFile` to check it.

**Another example:** a cluster that only `bastion1` can reach, checked against its CA.

```json
{
  "name": "events-via",
  "host": "192.0.2.5",
  "keyspace": "events",
  "credentials": { "user": "agent_ro", "password": { "from": "secret", "key": "EVENTS_DB_PASSWORD" } },
  "caFile": "~/certs/db-ca.pem",
  "tunnel": {
    "host": "bastion1"
  },
  "description": "events keyspace through bastion1, read only",
  "allow": ["select \\* from clicks where day = *"]
}
```

- **Can do:** read the clicks of one day, through `bastion1` ([TUNNELS.md](../TUNNELS.md)).
- **Allowed:** `ksproxy check cassandra events-via "select * from clicks where day = '2026-12-24'"`
- **Refused:** `ksproxy check cassandra events-via "select * from clicks"`: the rule needs `where day = *`.
- **Safety:** the certificate must name `192.0.2.5`, the `host` of the entry.
