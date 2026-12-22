# 5. PostgreSQL without `psql`, as an alpha

> **Dropped by the owner on 2026-12-22. Do not build this.** His words: "Use the client programs"; building the clients anew "would be more risk". A `postgres` target keeps using `psql`. No code was written. The rest of this page stays as a record only.

Read `HANDOFF-CLOUD.md` first; its sections 3 and 4 bind here. Read `4-mysql-client.md` too: this item does the same for a second client, and only the differences stand here. Branch `builtin-pg`, from the branch of item 4 (or from `origin/main` when it is merged).

**Goal:** a `postgres` target works with nothing to install but ksproxy itself. The connection is made by the npm package `pg`, which comes inside the ksproxy package, in an exact version.

**Ask the owner first** (pieces 1 and 2 do not wait for it):

1. Old logins. `md5` and plain text are not answered by the built-in client, and `psql` stays for them, since a false server can simply ask for them and then guess or read the password. Proposal: keep it so.
2. Own release or together with item 4? Proposal: the next alpha, `-alpha.2`.

**Models:** Sonnet for pieces 1, 3, 4 and 5. Opus for piece 2 (it holds the password and reads the bytes of a server that may be false) and for the reviews.

## What is known about `pg`

Looked up on npm and read in its source on 2026-12-16, version 8.23.1 (of 2026-09-30). Look again before you begin, and take the newest version that is at least 7 days old or fixes a security fault.

| Fact | What follows |
| --- | --- |
| MIT, about 115.8 million downloads a week, no install script | it fits the owner's wish for a well-known package |
| It needs `pg-pool`, `pg-types`, `pg-protocol`, `pg-connection-string`, `pgpass`, and through them `pg-int8`, `postgres-array`, `postgres-bytea`, `postgres-date`, `postgres-interval`, `split2` and perhaps more. `pg-cloudflare` is optional, `pg-native` an optional peer. | All go on the fixed list and are shipped inside, with their licences. `pg-native` is never installed. Leave `pg-cloudflare` out if `pg` starts without it. |
| An option that is missing is read from the `PG*` variables of the environment, and a missing password from the owner's own password file (`pgpass`) | Every option is set by hand. The environment of the helper has no `PG*` name, the helper may not read the home folder, and a target without a value never reaches `pg`. A test proves that neither is used. |
| `queryMode: 'extended'` sends a statement as `Parse`, `Bind`, `Describe`, `Execute`, `Sync` | Always set. The server itself then refuses a second statement. Without it, a plain text may hold several. |
| `enableChannelBinding: true` uses `SCRAM-SHA-256-PLUS` when the server offers it | Set over TLS. |
| `pg` answers `md5` and plain text by itself, and no option switches it off. Both go through the events `authenticationMD5Password` and `authenticationCleartextPassword` of its connection. | Closed around the package: the helper ends the connection before an answer is sent. This is the most important test of this item: the stand-in server asks for each, and gets no byte of the password or of its hash. |
| With `ssl` on and a server that has none, it fails with `The server does not support SSL connections` | That is right for `require` and `verify`. For `prefer` the helper connects again without TLS, only after exactly this answer, never after a handshake that failed. |
| `host` goes to `tls.connect` and, when it is a name, into `servername` | `verify` through a tunnel needs the real name there, while the socket goes to a port on 127.0.0.1: open the socket yourself and give it as `stream`. |
| A value is turned into a JavaScript value by `types` | Give `types` that return the text as the server sent it, and `rowMode: 'array'`, since two columns may have one name. |
| `copy ... to stdout`: its data is dropped without a word. Copying in is refused by the package. | Read the `copyData` events of the connection and print them as `psql` does, or refuse such a statement on this way with a clear text. Never an empty answer with exit code 0. |
| Rows are kept in memory unless a `row` listener reads them | Read row by row, with the output limit of the helper. |

## The connection

In this order, each step after the answer of the one before:

1. TLS as the target says it, then the login, with the settings that `psqlInvocation` (`src/kinds/postgres/index.js`) puts into the startup options today. A pooler that refuses startup options is handled as today (0.17.0 learns this when the target opens).
2. `client_encoding` is `UTF8`. The call goes on only when the server reports it.
3. `BEGIN`; on a read-only target `SET TRANSACTION READ ONLY`; the time limit of the server; `standard_conforming_strings`. The same statements as `psqlInvocation` sends, so compare with it. Without their OK, the agent's statement is never sent.
4. The agent's statement exactly as written, alone.
5. `COMMIT`, or `ROLLBACK` after an error. Exit code 0 only after the answer `COMMIT`. Any other answer, or a lost connection, is a failure that says that the change may not be saved.

**Login:** SCRAM only. The proof of the server is always checked: a server that says "welcome" before it gave its proof ends the call.

**The answer** is printed as `psql` prints it through ksproxy today: names first, a bar between fields, values as they are, nothing for no value; `ERROR:  ...` with `DETAIL`, `HINT` and `CONTEXT` on stderr, and notices too; `at character N` in place of the line with the caret. Exit code 1 for the statement, 2 for the connection or the login, 3 for a `COMMIT` that failed.

**CrateDB, QuestDB, CockroachDB and other relatives** speak this protocol too. 0.17.0 asks the server for its version when a target opens and treats some of them in a special way. Keep that for both ways. What you did not try on a real server, the document says.

## Pieces

1. **The package:** as piece 1 of item 4, with the same tests for the fixed list, exact versions, no install script, and an install without a network.
2. **The client in the helper:** a second client beside MySQL, chosen by the kind in the request. Only the helper imports `pg`. A stand-in server for the tests, as item 4 has one: messages cut at every byte, wrong lengths, random bytes, more than one byte after the TLS question, a wrong proof, a welcome too early, a number of rounds outside 4,096 to 1,000,000, each `COPY` answer, notices and errors at each place, a `COMMIT` that answers `ROLLBACK`, a connection lost during `COMMIT`, another encoding than `UTF8`.
3. **The kind:** the new field `"client"` with `"psql"` or `"builtin"`.
   - Without the field: `psql` when it is found, as today. When it is not found, the built-in client, as item 4 does it for `mysql`. `ksproxy doctor` and `ksproxy check` say which one is used.
   - Everything in front of the connection stays the same for both ways, in the same order: the reader of the statement, the block list, the fixed refusals, read-only, the review, the log, the hiding.
   - The question at open (`askServer`) goes through the helper.
   - A target through a `tunnel` or a `portforward`, with `uriEnv` and with `userEnv`, works as with the program.
   - Nothing changes for a target whose `psql` is found: the same output, files and exit codes.
4. **Real servers:** the PostgreSQL of the e2e, with the nine points of item 4 translated (logins, TLS modes, read-only, one statement, files, results value by value, limits, encoding, no credential anywhere). Then the same statements through both ways; remove or write down each difference. Add one target with `"client": "builtin"` to the e2e. Another image (PgBouncer, CockroachDB) needs the owner's yes.
5. **Documents:** `docs/kinds/postgres.md`, `SECURITY.md`, `docs/LOGIC.md`, `README.md`, the site, `CHANGELOG.md`.

## Done when

- The suite passes as a normal user with 100% coverage, but for the tests that fail on `origin/main` in the container too.
- `scripts/e2e.sh` passes once on the final commit.
- One Opus review of the whole branch, also as an attacker who owns the server and as one who owns a package, leaves no Critical or Important finding open.
- The report names the versions of all packages inside and the size of the ksproxy package before and after.
