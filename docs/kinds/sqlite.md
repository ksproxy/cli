# The sqlite kind

Let the agent run one SQL statement at a time on a SQLite file, with `sqlite3` and the `sqlite_query` tool. The word for `ksproxy check` is `sqlite`. Shared fields and tokens: [SERVICES.md](../SERVICES.md#what-every-service-kind-has-in-common) and [RULES.md](../RULES.md#rule-tokens). All kinds in short: [README](../../README.md#targets-and-rules). What these kinds do not protect against: [SERVICES.md](../SERVICES.md#what-these-kinds-do-not-protect-against).

**Contents**

- [In short](#in-short)
- [Set it up](#set-it-up)
- [The fields](#the-fields)
- [How a statement arrives](#how-a-statement-arrives)
- [Refused unless a rule names it](#refused-unless-a-rule-names-it)
- [The program](#the-program)
- [A file on this machine](#a-file-on-this-machine)
- [A file on a server](#a-file-on-a-server)
- [What you take on](#what-you-take-on)
- [Limits](#limits)
- [Block rules](#block-rules)
- [Examples](#examples)

## In short

- **One statement per call.** The reader cuts it into words, a rule must allow it, and `sqlite3` reads it on standard input.
- **Read-only by default.** `sqlite3` opens the file with `-readonly`. Write `"readOnly": false` to let a rule allow a named write.
- **No secret.** No credential, no host, no TLS, no extra CA file.
- **The statement is never changed.** ksproxy adds no `BEGIN`, `COMMIT`, `;` or newline.
- **Fixed refusals.** Dot commands, `ATTACH`, `VACUUM`, a `PRAGMA` with a value and file functions need a rule that names them: [Refused unless a rule names it](#refused-unless-a-rule-names-it).

> [!IMPORTANT]
> Rules match words, not meaning. The rights of the user that runs `sqlite3` are the real limit: [Limits](#limits).

<details>
<summary>Small details, word for word</summary>

- **No secret.** The kind has no credential, no host and no TLS: no `credentials`, no hidden value and no extra CA file.
- **The statement is never changed.** ksproxy adds no `BEGIN`, no `COMMIT`, no `;` and no newline around it. `sqlite3` runs a last statement that has no `;` when its input ends.
- **`file`.** It cannot be a `file:` address or `:memory:`, and it never starts with `-`.
- **`readOnly`.** A missing file is created by `sqlite3` on a read-write target and is an error on a read-only one.
- **Statement size.** On this machine the whole statement is written to the pipe before it is closed.

</details>

## Set it up

1. Add the file under `sqlite` in `~/.config/ksproxy/inventory.json`:

   ```json
   {
     "targets": {
       "sqlite": [
         { "name": "shop-file", "file": "/srv/shop/data.db", "allow": ["select count(\\*) from orders"] }
       ]
     }
   }
   ```

2. Test a rule, nothing is opened: `ksproxy check sqlite shop-file "select count(*) from orders"`
3. Check the target: `ksproxy doctor shop-file`
4. Open it: `ksproxy start` asks which targets, `ksproxy start --all` opens all.

> [!TIP]
> `ksproxy init` writes no `sqlite` target. Ready entries to copy: [Examples](#examples).

## The fields

| Field | Takes |
|---|---|
| `file` | An absolute path of letters, digits, `_`, `.`, `/` and `-`, with no `..` part. Never a `file:` address, `:memory:` or a name that starts with `-`. |
| `readOnly` | On unless you write `false`. A missing file is created on a read-write target and is an error on a read-only one. |
| `allow` | A list of statements. `"any"` is an error. Words: `*` is one value, `\*` the SQL star, `...` the rest ([how a rule is read](../SQL-KINDS.md#how-a-statement-becomes-words)). |
| `block` | Optional. Rules that refuse a statement whatever `allow` holds. [Block rules](#block-rules) |
| `review` | Optional. As for every kind ([MODEL-REVIEW.md](../MODEL-REVIEW.md)). |
| `description` | Optional. Shown to the agent. |
| `tunnel` | Optional. The file is on the last server of the route: [A file on a server](#a-file-on-a-server). |

- **Flag.** None. `ksproxy check` takes the key (`ksproxy check sqlite shop-file select 1`), `ksproxy doctor` the target name.
- **Label.** `sqlt`. **Tool.** `sqlite_query { target, query, timeout_seconds? }`.

## How a statement arrives

1. **Read.** The statement is cut into words with the quotes of SQLite ([How a statement becomes words](../SQL-KINDS.md#how-a-statement-becomes-words)).
2. **Block.** A `block` rule that matches refuses it ([Block rules](#block-rules)).
3. **Fixed refusals.** An item of [the list below](#refused-unless-a-rule-names-it) needs a rule that names it ([order](../SQL-KINDS.md#fixed-refusals)).
4. **Match** the words against `allow`. A statement no rule matches may go to a reviewer.
5. **Run** in `sqlite3`.

The quotes of SQLite:

- **A string** is `'...'`; a blob `X'..'` is one word.
- **A name** is `"..."`, `` `...` `` or `[...]`. A `[...]` name ends at the first `]`, so a `]]` inside is refused.
- **`*` in a rule** is one value, never a name ([What a value is](../SQL-KINDS.md#what-a-value-is)). One `;` at the very end is dropped.
- **Warnings** are those of every SQL kind ([Regex rules](../SQL-KINDS.md#regex-rules)).

> [!IMPORTANT]
> **A single-quoted text is a value only.** SQLite reads `'...'` as a name where its grammar wants one: `select * from 'users'` reads the table `users`. The reader refuses it there. Write the name in `"..."`, backticks or `[...]`.

> [!IMPORTANT]
> **The reader refuses, before any rule and never reviewed:** a parameter (`@`, `:`, `#`), a line of only `go` or `/`, a prefixed string other than `X'..'`, a number that touches a word (`1union`), a statement over 16384 bytes, and the shared refusals (a second statement, a comment, a backslash, `$`, an unterminated quote, a control character, an empty statement).

<details>
<summary>The reader's refusals, word for word</summary>

- **The reader refuses** (before any rule, never reviewed): a second statement, also on the same line, since `sqlite3` runs both statements of `select 1; select 2;`; a comment (`--` or `/* */`); a backslash; `$`; a parameter, written with `@`, `:` or `#` (SQLite takes such a name up to the next `)` or blank, and a quote inside would hide a second statement from the reader); a line of only `go` or `/`, which the `sqlite3` client takes as the end of a statement, in any letter case and also inside a quoted string; a prefixed string other than `X'..'`; a number that touches a word (`1union`, `?1union`), with `a number that touches a word is not allowed (1union): write a space after the number, or, when it is a name, quote it with "...", backticks or [...]` (SQLite refuses most of them itself, but reads a keyword right after a numbered parameter); a single-quoted text where SQLite reads a name (see below); an unterminated quote; a control character; a character outside the SQL set; an empty statement; and a statement longer than 16384 bytes.

</details>

<details>
<summary>Where a single-quoted text is refused, and where it stays a value</summary>

- **A single-quoted text is a value only.** SQLite reads `'...'` as a name wherever its grammar wants a name: `select * from 'users'` reads the table `users`, `insert into notes('done') values (1)` writes the column `done`, `update 'users' set ...` changes the table `users`, and `select 1 'n'` names the column `n`. So a `*` in a rule, which takes a quoted string, could take a table or a column there. The reader refuses a single-quoted text wherever SQLite reads it as a name, but in the one place below that it cannot tell apart, with the reason `a single-quoted text is allowed only where sqlite reads a value: here sqlite reads it as a name, such as a table, a column or an alias, or refuses it; quote a name with "...", backticks or [...]` (`string as name` in the log). It is refused: after `from`, `join`, `into`, `update`, `table`, `index`, `view`, `trigger`, `exists` (`if not exists`, `if exists`), `as` (an alias, a type in `cast`, a common table), `collate`, `in` without brackets, `indexed by`, `using`, `over`, `window`, `savepoint`, `release`, `to` (`rename to`, `rename column ... to`, `rollback to`), `rename`, `column`, `add`, `drop column`, `transaction`, `pragma`, `reindex`, `analyze`, `vacuum` (the schema), `constraint`, `references`, `with` and `recursive`; next to a `.`; right before `(`; as an item of the column list of `insert into t(...)` and `replace into t(...)`, of `using (...)`, `references t(...)`, `foreign key (...)`, `update ... set (...)`, a view or a common table; as the column before `=` in a `set` list, also in `on conflict ... do update set`; in the definitions of `create table` (the column and its type); as a column alone in `primary key (...)` (also before `autoincrement`), `unique (...)` and `create index ... on t(...)`, also in a bracket of its own (`(('b'))`, `(('b') collate nocase)`), whose brackets SQLite drops; in a bracket of tables (right after `from` or `join`, after a comma of `from`, or right after `(` inside such a bracket), right after `(` and after a comma until a clause word other than `from`, `set`, `with` or `window` starts a query there (`from ('users')`, `from t, ('users')`, `from (t, 'users')` and `join ('users') on 1` read the table `users`, while `from (select 'a', 'b')` and `from (values ('a'))` keep their values); after a comma of `from`, `set`, `with` or `window`, also of a `with` that starts a query inside `insert`; as the first word inside `over (...)` or a window definition; and right after a value or a name, where SQLite reads an alias (`select 1 'x'`, `select * from users 'u'`). A text in any other place is refused too, though SQLite would refuse it there anyway; a few texts that the reader keeps are refused by SQLite itself, and nothing runs: `on conflict('id')` (below), a text after a bracket that is not closed (`incomplete input`), and a text after a word such as `like` used as a name where SQLite allows no alias (`insert into like 'x' values (1)`). It stays allowed as a value: after an operator, after `select`, `distinct`, `all`, `where`, `having`, `on`, `and`, `or`, `not`, `is`, `between`, `case`, `when`, `then`, `else`, `limit`, `default`, `returning`, `escape`, `is distinct from` and `vacuum into`; after `like`, `glob`, `regexp`, `match`, `offset`, `by` (`order by`, `group by`, `partition by`) and `rows`, `range` or `groups` of a window, where they are keywords (SQLite also takes each of these words as a column or table name, so `select like 'x' from t` names the column `like` and is refused, while `select a like 'x' from t` compares; after `in`, `collate`, `as` or the `over` of a window, and right after a `.`, such a word is a table, a column, a collation, a type or a window, so `select 1 in like 'x'`, `cast(1 as like 'x')` and `select t.like 'x' from t` are refused); right after `(` or after a comma in a bracket of values (`values ('a', 'b')`, `in ('a')`, `upper('a')`, `pragma table_info('users')`, an index expression such as `(('x') || body)`); and in all of `attach` and `detach`, which have an item of their own below. `on conflict('id')` is not a name place: SQLite reads an expression there and refuses the statement. Write a name in `"..."`, backticks or `[...]`. A rule that itself holds a single-quoted text where SQLite reads a name, such as `select \* from 'orders' where id = *` or `select count(\*) 'n' from orders`, can never match, and gets the warning `allow[N]: a single-quoted text in this rule stands where sqlite reads a name (a table, a column or an alias), and the reader refuses a statement with it, so this rule can never match; quote the name with "...", backticks or [...]`. One place cannot be told apart: the arguments of `create virtual table ... using MODULE(...)`, which the module reads its own way (`fts5('a')` makes the column `a`, and `content = 'users'` names the table `users`). The reader keeps them, and a `*` there gets the warning `allow[N]: "*" in the brackets after USING of CREATE VIRTUAL TABLE matches one value, but the module reads its arguments its own way and may take a quoted text there as a name (fts5 reads content = 'users' as a table); write each argument, or use a regex(...) rule`.

</details>

## Refused unless a rule names it

Each item needs a rule that writes out every word it tests, at its place ([how a rule names a word](../SQL-KINDS.md#fixed-refusals)). `*`, `...` and an unwritten part of a pattern name nothing.

| Item | The rule must write |
|---|---|
| A line that starts with `.`: a command of the `sqlite3` client | The `.` and the name of the command: `.tables` passes `.tables` |
| `attach`, `detach` | The word |
| `vacuum`, with or without `into` | The word |
| `pragma` with `=` or `(` after it | `pragma` and each `=` or `(`. Write the name of the pragma too. |
| A call of `load_extension`, `readfile`, `writefile`, `edit`, `fts3_tokenizer`, `zipfile_cds` or `realpath` | The name, also with a schema (`main.readfile`) |
| The names `fsdir`, `zipfile`, `sqlite_dbpage`, `sqlite_dbdata`, `sqlite_dbptr`, `bytecode`, `tables_used`, `sha3_query`, `sha1_query` and `pragma_optimize` | Each name, wherever it stands, a string value too |
| Read-only target only: a write word, `INTO` followed by a name, a `WITH` or `EXPLAIN` that holds a write, a call of `optimize` | Nothing: set `"readOnly": false` on the target |

> [!IMPORTANT]
> **Never reviewed.** A reviewer never lifts a refusal of this list. `-safe` is lifted for exactly the calls whose rule passed one of these items, and stays for every other call, a reviewed one too.

> [!WARNING]
> **A pragma rule must name the pragma.** The check tests `pragma` and its `=` or `(`, not the name of the pragma: a regex rule that writes `pragma` and `=` but leaves the name open, such as `regex(pragma [a-z_]+ = .*)`, opens every pragma with a value, `writable_schema` too. Write the name of the pragma into the rule.

- **A dot command is one line.** A dot line plus any other line is refused for every rule.
- **`PRAGMA name` alone** usually reads a setting and is not refused, but a rule must still name it.
- **The table form** of a read-only pragma is a table: `select * from pragma_table_info('orders')`.
- **A read-only target** refuses a write word, and a rule only they match gets a warning (texts in the fold below).

Every module and function of `sqlite3` was judged once: does it touch files, run SQL given as text, write outside the database or load code? The list, with reasons: [LOGIC.md](../LOGIC.md#the-judged-modules-and-functions).

<details>
<summary>The items one by one, word for word</summary>

- **Refused unless a rule names it** (after the reader, for each rule that matches; a reviewer never lifts them, and none is reviewed). Each item below is passed by a rule that writes out every word the item tests, at the place where the statement has it, as for every SQL kind ([Fixed refusals](../SQL-KINDS.md#fixed-refusals)): a word of the rule other than `*` and `...` took it, or a `regex(...)` rule writes it and needs it there. A word that `*` or `...` took, or a part of a pattern that is not written out, names nothing, so a statement that only such rules match is refused as before:
  - a line whose first character after blanks is `.`, which is a command of the `sqlite3` client and not SQL. `-safe` is not enough: on `sqlite3` 3.50.4, `.trace FILE` passes `-safe` and creates the file. The check reads every line of the text as written, also a line inside a quoted string. It tests the `.` and the word after it, the name of the command, so `. tables` passes `.tables`, and `. ...` or `regex(\. .*)` passes no command; a `.` that starts a line inside a quoted string is no word, and no rule names it. A dot command is one line, and `sqlite3` reads the rest of the line as its arguments: a statement that has a dot line and any other line is refused for every rule, with `a line that starts with "." is a command of the sqlite3 client, which is one line: a statement that holds one may hold no other line`. So `. tables ...` covers the arguments of that one command and never SQL on another line, which the read-only check (it looks at the first word) and `-safe` would not see. `-readonly` still opens the file read-only, so a dot command that writes to the database file, such as `.import`, fails on a read-only target, but it does not stop a named `.shell` or `.output`;
  - `ATTACH` and `DETACH`, which open or close another database file (each unquoted word `attach` or `detach`);
  - `VACUUM`, with or without `INTO`, which rewrites the file or writes a new one (each unquoted word `vacuum`);
  - a `PRAGMA` with `=` or `(` after the word `pragma` (`pragma writable_schema = 1`, `pragma journal_mode(wal)`, and also `pragma table_info(orders)`), since such a pragma can change the database or how `sqlite3` reads it. It tests the word `pragma` and each `=` or `(` after it: `pragma table_info(orders)` passes `pragma table_info(orders)`, and `pragma table_info(*)` passes `pragma table_info('orders')`, but not `pragma table_info(orders)`, as a `*` takes a value and never a name. The check tests `pragma` and its `=` or `(`, not the name of the pragma: a regex rule that writes `pragma` and `=` but leaves the name open, such as `regex(pragma [a-z_]+ = .*)`, opens every pragma with a value, `writable_schema` too. Write the name of the pragma into the rule. (A word rule such as `pragma * = *` never matches: a `*` takes a value, the name of a pragma is not one, and the reader refuses a single-quoted text after `pragma`.) `PRAGMA name` alone, which usually reads a setting, is not refused (a rule must still name it; `pragma optimize`, `pragma wal_checkpoint` and `pragma incremental_vacuum` act without a value, and on a read-only target `-readonly` stops their writes), and the table form of a pragma that only reads is a table that a statement can use: `select * from pragma_table_info('orders')`;
  - a call of `load_extension`, `readfile`, `writefile`, `edit`, `fts3_tokenizer`, `zipfile_cds` or `realpath`, also with a schema (`main.readfile`) and with the name in any quotes or letter case (each call tests the name). `-safe` blocks most of these too, so there are two locks;
  - the names `fsdir`, `zipfile`, `sqlite_dbpage`, `sqlite_dbdata`, `sqlite_dbptr`, `bytecode`, `tables_used`, `sha3_query`, `sha1_query` and `pragma_optimize`, wherever they stand: as a table, as a function, in quotes, in a view or in a subquery. A table function takes its arguments through hidden columns as well, so `select name, data from fsdir where path = 'FILE'` needs no brackets and reads a file past `-safe`. `bytecode`, `tables_used`, `sha3_query` and `sha1_query` run or prepare SQL given as text, which the reader and the rules never see. `pragma_optimize` can run `ANALYZE`. Each word that is one of these names is an item of its own, a string value too: `select \* from t where note = 'fsdir'` passes `... where note = 'fsdir'`, while `select ...`, or a `*` where the string stands, does not;
  - on a read-only target only (the field `readOnly`, which a rule does not open; the refusal says `"update" can change data or the schema, and this target is read-only`, for the first word of the statement, and a word rule that only such statements match gets the warning `allow[N]: this rule never allows anything: set "readOnly": false on the target`): the write words, as for every SQL kind (a first word `INSERT`, `UPDATE`, `DELETE`, `REPLACE`, `CREATE`, `ALTER`, `DROP` and the others of that list; `INTO` followed by a name; `WITH` or `EXPLAIN` that holds a write), and a call of `optimize`, which merges a full-text index.

- **Never reviewed.** Every refusal above.

- **The one-line refusal of a dot command:** `a line that starts with "." is a command of the sqlite3 client, which is one line: a statement that holds one may hold no other line`.
- **The read-only refusal and warning:** `"update" can change data or the schema, and this target is read-only` (the word is the first word of the statement), and a word rule that only such statements match gets the warning `allow[N]: this rule never allows anything: set "readOnly": false on the target`.

</details>

## The program

1. `sqlite3` is started without a shell, in an empty private folder with `HOME` set to it.
2. The command is `sqlite3 -init /dev/null -safe -bail -batch -readonly FILE`.
3. The statement goes to `sqlite3` on standard input, never on the command line.

| Flag | What it does |
|---|---|
| `-init /dev/null` | Stops `sqlite3` from reading a `.sqliterc`. |
| `-safe` | Blocks most client commands that run programs or reach files, and most file functions. Left out only for a call whose rule passed an item of [the list above](#refused-unless-a-rule-names-it). |
| `-bail` | Stops at the first error. |
| `-batch` | No prompt. |
| `-readonly` | The library refuses every write (`attempt to write a readonly database`). Left out when the target says `"readOnly": false`. |

- **Which program.** `sqlite3` on the `PATH` of `ksproxy start`. `KSPROXY_SQLITE3` may name another.
- **Version.** 3.37 or later (`-safe` came with 3.37). `ksproxy start` checks it with `sqlite3 -init /dev/null --version`.
- **Installed.** On this machine for a local file, on the server for a file on a server.
- **Output.** List mode, the default. **Checks.** `select 1` is the check of `ksproxy doctor` and the health check.

<details>
<summary>The version check on a server, word for word</summary>

- **On a server,** `doctor` and the trial at `start` first run `sqlite3 -init /dev/null --version` there. They say `sqlite3 was not found on the server` (when the first line of the shell's error names `sqlite3` and says `not found`) or `sqlite3 3.37 or later is needed for -safe (found VERSION)` when it fails. Any other failure, such as `ssh` missing on a jump server, is shown by its first line.

</details>

> [!WARNING]
> **`-safe` is not enough.** On `sqlite3` 3.50.4 and 3.51.0 a dot command such as `.trace FILE` passes it and creates the file, and the table functions `fsdir` and `zipfile` read files and zip members past it, even with `-readonly`. The raw pages of the file and the functions that run SQL given as text are other ways past it. The refusals above are ksproxy's own, in front of the rules; `-safe` and `-readonly` are second locks behind them.

- **Read-only.** A read-only target gets `-readonly` and the write words are refused before the rules. `"readOnly": false` lets a rule allow a named write. That is the only difference.

## A file on this machine

The file goes through a guard when the target opens, on every call, and once more right before `sqlite3` starts.

> [!IMPORTANT]
> **ksproxy's own files are off limits.** The guard refuses ksproxy's state and configuration folders and every file that ksproxy keeps from local targets, checking the file as written and its real path. A file swapped for a link after `start` is refused at the next call. If another inventory file cannot be read, no file of this machine opens, as for a `local` target.

- **The reason.** `ksproxy's own files are off limits` (`ksproxy files` in the log).
- **A refused file.** The target is `DOWN` with the guard's reason (on the terminal of `start` with `-v`). A reconnect does not change this, also after the file is fixed: stop `start` and start it again.
- **`ksproxy check`** runs the same guard, without the `--tls-key` file of `ksproxy expose` and the `--extra-ca-file` files.

Other texts (`file cannot be resolved: FILE`, `select 1 did not answer`) are in the fold below.

<details>
<summary>The guard in full</summary>

- **A file on this machine.** The file goes through a guard that refuses ksproxy's own files (its state and configuration folders) and every file that ksproxy keeps from local targets: the kubeconfig of a `kubernetes` target, the client configuration file of a `kafka` target, the `caFile` of a `postgres`, `mysql`, `oracle`, `cassandra` or `mssql` target, the extra CA files of every inventory and of `--extra-ca-file`, and, while `ksproxy expose` runs, the file of its `--tls-key`. Both the file as written and its real path are checked, in both directions: the file may not be one of these paths, lie inside one, or hold one. A link that cannot be resolved is refused too, with the reason `file cannot be resolved: FILE`. The guard runs when the target opens, on every call, and once more right before `sqlite3` starts, since a review can wait between the decision and the run; a file swapped for a link after `start` is refused at the next call, and `sqlite3` does not run. A refused file gives the reason `ksproxy's own files are off limits` (`ksproxy files` in the log). If another inventory file cannot be read, no file of this machine opens, as for a `local` target. A reconnect does not change this, also after that file is fixed: stop `start` and start it again. The target is `DOWN` while the guard refuses its file, and the `DOWN` line gives the guard's reason, such as `ksproxy's own files are off limits`; when `select 1` fails it says `select 1 did not answer`. Without `-v`, the terminal of `start` shows `DOWN` alone ([the log](../COMMANDS.md#the-log)). `ksproxy check` runs the same guard, with the files of every inventory file, and refuses a statement for a file that `start` would refuse; it has no `--listen` and no `--extra-ca-file`, so it does not know those two files.

</details>

## A file on a server

With `"tunnel": { "host": "bastion1" }`, `sqlite3` runs on the last server of the route, over the shared ssh connection of the first server, and reads the file there.

- **Nothing of this machine is reached**, no guard applies, and `ksproxy check` decides on the statement only.
- **The command** holds only `sqlite3`, the fixed flags and the file, each checked as plain characters. The statement goes on standard input.
- **The server must have** `sqlite3` 3.37 or later.
- **Route, limits, checks at `start`:** "A client on a server" in [TUNNELS.md](../TUNNELS.md#a-client-on-a-server).

> [!IMPORTANT]
> **A file on a server is read-only only.** `"readOnly": false` together with a `tunnel` is an inventory error: a statement cut short on its way to the server would still run, because `sqlite3` runs the part of its input that it received.

## What you take on

> [!WARNING]
> `sqlite3` runs with your account, here or on the server of a `tunnel`. A rule that names a dot command such as `.shell`, `.system` or `.read`, `attach`, or a file function such as `readfile`, `writefile` or `fsdir`, lets the agent run a program or read and write files with that account, without `-safe`. Name only what you would type yourself.

## Limits

- **Time and output.** As for every kind. Past the output limit (256 KiB by default) plus 32 KiB the program is stopped, and the reply shows each stream up to the limit.
- **Statement size.** At most 16384 bytes.
- **Rows.** No row limit.

> [!IMPORTANT]
> **The rights of the file are the real limit.** `-readonly` and the refusals are locks of ksproxy. For a read-only target, give the user that runs `sqlite3` read access to the file only. For a read-write target, give write access to the file and its folder (SQLite makes a journal file there), and keep other databases out of that folder.

## Block rules

`block` refuses a statement whatever `allow` holds, also with `review`. A blocked statement is never sent to the reviewer. What a block rule sees, errors and warnings: [Block rules](../SQL-KINDS.md#block-rules) and [RULES.md](../RULES.md#block-rules).

```json
{
  "name": "shop-file-rw",
  "file": "/srv/shop/data.db",
  "readOnly": false,
  "allow": ["select ...", "update orders set status = * where id = *"],
  "block": ["select \\* ...", "regex(.*password.*)"]
}
```

Here `ksproxy check sqlite shop-file-rw "select * from orders"` is refused with `blocked for this target by the rule block[0]: select \* ...`, and `ksproxy check sqlite shop-file-rw "select id, password from customers"` with the rule `block[1]`, while `select id from orders` is allowed by `select ...`.

What is specific to sqlite:

- **Before the list.** The guard of a local file and the one line of a dot command come first.
- **Quotes.** A name in a rule may be `"..."`, backticks or `[...]`.
- **Warnings.** Besides the shared ones, a block word rule gets the two warnings of this kind (texts [above](#how-a-statement-arrives)).
- **A long statement.** A `regex(...)` block rule blocks every statement whose words, joined by single spaces, are longer than 1000 characters ([RULES.md](../RULES.md#block-rules)). A statement may hold 16384 bytes, so one such rule refuses every long `insert`. A word rule is tried on any length.
- **Fields.** `readOnly` and the read-only file are not changed by `block`.

> [!IMPORTANT]
> A narrow `allow` is the main guard: `block` is a list of words. To keep a table safe, write `regex(.*orders.*)`: [What a block rule does not see](../SQL-KINDS.md#what-a-block-rule-does-not-see).

<details>
<summary>What a block rule does not see: the forms of sqlite only</summary>

The forms of every SQL kind are in [What a block rule does not see](../SQL-KINDS.md#what-a-block-rule-does-not-see). These exist in sqlite. The forms below are examples, not every form; each is pinned by a test:

- **A statement inside another.** `delete ...` does not block `insert or replace into orders ...`, which deletes the row it replaces. What a trigger does is not seen either.
- **A quoted name against a bare one.** `"orders"`, `` `orders` `` and `[orders]` are each one word with their quotes, so `drop table orders` does not block `drop table [orders]`. Write each form, or a `regex(...)` rule such as `regex(drop table .?orders.?)`.
- **A name with its schema.** `main.orders` is three words, `main`, `.` and `orders`, so `delete from orders ...` does not block `delete from main.orders`. `regex(delete from (\S+ \. )?orders( .*)?)` blocks both (in the file, each backslash is written twice).
- **The letter case of a name.** A bare name is in lower case in the rule and in the statement, so `delete from orders ...` blocks `DELETE FROM Orders`. A quoted name keeps its case: `[Orders]` is another word than `orders` and `[orders]`. A `regex(...)` rule sees the words in lower case, so a pattern with capitals, such as `regex(.*ORDERS.*)`, never matches a bare word, and `ksproxy start` and `ksproxy check` warn for it.
- **`*` and what it does not take.** `*` is one value: a number such as `42`, `-1` or `1.5`, a string in single quotes, or a blob such as `x'00ff'`. It never takes a name, a keyword such as `null`, anything in brackets, or a word such as `0x1f`. So `delete from orders where id = *` blocks `... where id = 5` and `... where id = -1`, but not `... where id = id`, `... where id = (1)` or `... where id = 1 or 1 = 1`, nor the other ways to write a number: `.5`, `1.`, `-(1)` and `1e0`.
- **What the words do not hold.** What a trigger or a view does inside the file, an attached database that a bare name may mean, and the rights of the user that runs `sqlite3` on the file.
- **A table kept safe.** `regex(.*orders.*)` blocks every read of the table (`select * from orders`), a name that holds the word (`orders_archive`) and a string (`'orders'`). A quoted name keeps its letter case, so it does not see `[Orders]` or `"Orders"`, which sqlite reads as the same table; `regex(.*[Oo][Rr][Dd][Ee][Rr][Ss].*)` sees the name in any letter case. Neither sees a view or a trigger that reaches the table without naming it. And `block` is a second guard: the main guards are `readOnly` and a narrow `allow`, with the rights on the file under them.

</details>

## Examples

`sqlite3` 3.37 or later reads the file, here or on the last server of a `tunnel`. No secret. One statement per call, no comment.

**Read-only:** read the orders of a shop.

```json
{
  "name": "shop-file",
  "file": "/srv/shop/shop.db",
  "description": "shop data, read only",
  "allow": ["select count(\\*) from orders", "select \\* from orders where id = *", "select \\* from pragma_table_info('orders')"]
}
```

- **Can do:** count the orders, read one order by id, and list the columns of `orders`.
- **Allowed:** `ksproxy check sqlite shop-file "select * from orders where id = 7"`
- **Allowed:** `ksproxy check sqlite shop-file "select * from pragma_table_info('orders')"`
- **Refused:** `ksproxy check sqlite shop-file "select readfile('/srv/shop/notes.txt')"`: a function that reads or writes files is refused, and no rule of this target names it.
- **Refused:** `ksproxy check sqlite shop-file ".trace /srv/shop/trace.txt"`: a line that starts with `.` is a command of the `sqlite3` client, and no rule of this target names it.
- **Refused:** `ksproxy check sqlite shop-file "select * from 'orders' where id = 7"`: a single-quoted text is a value only, and here sqlite would read a table. Write `"orders"`.
- **Safety:** `sqlite3` opens the file read-only, and the fixed refusals come before the rules.

**Read and write:** notes may be marked done.

```json
{
  "name": "notes-file",
  "file": "/srv/notes/notes.db",
  "readOnly": false,
  "description": "notes, may mark a note done",
  "allow": ["select \\* from notes where id = *", "update notes set done = 1 where id = *"]
}
```

- **Can do:** read one note, and mark it done.
- **Allowed:** `ksproxy check sqlite notes-file "update notes set done = 1 where id = 7"`
- **Refused:** `ksproxy check sqlite notes-file "delete from notes where id = 7"`: no rule allows `delete`.
- **Refused:** `ksproxy check sqlite notes-file "update notes set done = 1"`: the rule needs `where id = *`, so it never marks every note.
- **Safety:** only a file on this machine can be written: `"readOnly": false` with a `tunnel` is refused. Give the user that runs `sqlite3` write access to this file and its folder (SQLite makes a journal file there), and keep other databases out of that folder.

**Another example:** a file on a server, `web1`. The target is read-only.

```json
{
  "name": "shop-file-web1",
  "file": "/srv/shop/data.db",
  "tunnel": {
    "host": "web1"
  },
  "description": "shop data on web1, read only",
  "allow": ["select count(\\*) from orders", "select \\* from orders where id = *"]
}
```

- **Can do:** count the orders and read one by id, with `sqlite3` 3.37 or later on `web1`.
- **Allowed:** `ksproxy check sqlite shop-file-web1 "select count(*) from orders"`
- **Refused:** `ksproxy check sqlite shop-file-web1 "attach database '/srv/shop/other.db' as other"`: `attach` opens another file, and no rule names it.
- **Safety:** nothing of this machine is read. See "A client on a server" in [TUNNELS.md](../TUNNELS.md#a-client-on-a-server).

**Another example:** the agent may look at the schema, and nothing else.

```json
{
  "name": "shop-schema",
  "file": "/srv/shop/data.db",
  "description": "shop schema, read only",
  "allow": [".tables", ".schema orders", "pragma table_info(orders)", "pragma index_list(orders)"]
}
```

- **Can do:** list the tables, show how `orders` is made, and list its columns and indexes.
- **Allowed:** `ksproxy check sqlite shop-schema ".tables"`
- **Allowed:** `ksproxy check sqlite shop-schema "pragma table_info(orders)"`
- **Refused:** `ksproxy check sqlite shop-schema ".shell ls"`: the rules name `.tables` and `.schema` only.
- **Refused:** `ksproxy check sqlite shop-schema "pragma writable_schema = 1"`: a pragma with a value can change the database, and no rule names it.
- **Safety:** the rule names the pragma, its `(` and its name: `pragma table_info(orders)` opens that one pragma only.

**Another example:** the agent may read any column but the password, and never the whole row.

```json
{
  "name": "crm-file",
  "file": "/srv/crm/crm.db",
  "description": "customer data, read only, no passwords",
  "allow": ["select ..."],
  "block": ["select \\* ...", "regex(.*password.*)", "regex(.*sqlite_master.*)"]
}
```

- **Can do:** run any `select` on the file that names its columns.
- **Allowed:** `ksproxy check sqlite crm-file "select id, name from customers where id = 7"`
- **Refused:** `ksproxy check sqlite crm-file "select * from customers"`: `block[0]` refuses the SQL star.
- **Refused:** `ksproxy check sqlite crm-file "select id, password from customers"`: `block[1]` sees the word `password` anywhere.
- **Refused:** `ksproxy check sqlite crm-file "select readfile('/srv/crm/notes.txt')"`: `select ...` names no file function, so the fixed refusal stands.
- **Safety:** `block` is a list of words, so a narrow `allow` is the main guard ([Block rules](#block-rules)).

**Another example:** a log table that the agent may only append to.

```json
{
  "name": "audit-file",
  "file": "/srv/audit/audit.db",
  "readOnly": false,
  "description": "audit log, may add a line",
  "allow": ["insert into audit_log(who, what) values ('bot', *)", "select \\* from audit_log where id = *"]
}
```

- **Can do:** add one line from `bot` to `audit_log` and read one line by id.
- **Allowed:** `ksproxy check sqlite audit-file "insert into audit_log(who, what) values ('bot', 'started')"`
- **Refused:** `ksproxy check sqlite audit-file "delete from audit_log"`: no rule allows `delete`.
- **Refused:** `ksproxy check sqlite audit-file "insert into audit_log(who, what) values ('bot', (select 1))"`: `*` takes a value, never a query.
- **Safety:** give the user that runs `sqlite3` write access to the file and its folder only. The rules cannot undo a line that was added.
