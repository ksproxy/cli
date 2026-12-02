# The sqlite kind

A `sqlite` target is a SQLite database file, read with `sqlite3` on this machine or on a server. The agent sends one statement with the `sqlite_query` tool, and the word for `ksproxy check` is `sqlite`. What every service kind has in common is in [SERVICES.md](../SERVICES.md#what-every-service-kind-has-in-common), and the rule tokens are in [RULES.md](../RULES.md#rule-tokens). The [README](../../README.md#targets-and-rules) has the short version of every kind. What these kinds do not protect against is in [SERVICES.md](../SERVICES.md#what-these-kinds-do-not-protect-against).

**Contents**

- [Reference](#reference)
- [Examples](#examples)

## Reference

A SQLite database file, read with the `sqlite3` client. The file is on this machine, or on the last server of a `tunnel` route. There is no credential, no host and no TLS: the kind has no `passwordEnv`, hides no secret value and uses no extra CA file.

```json
{
  "sqlite": [
    {
      "name": "shop-file",
      "file": "/srv/shop/data.db",
      "readOnly": true,
      "description": "shop data, read only",
      "allow": ["select count(\\*) from orders", "select \\* from orders where id = *", "select \\* from pragma_table_info('orders')"]
    }
  ]
}
```

`file` is an absolute path of letters, digits, `_`, `.`, `/` and `-`, without a `..` part. It cannot be a `file:` address or `:memory:`, and it never starts with `-`. `readOnly` is on unless you write `false`. `allow` is a list of statements; `"any"` is an error. `review` works as for `postgres`. A missing file is created by `sqlite3` on a read-write target and is an error on a read-only one.

- **Flag and label.** The kind has no flag. `ksproxy start` with no flag asks which targets to open, and `ksproxy start --all` opens every target. `ksproxy check` names the kind by its key (`ksproxy check sqlite shop-file select 1`); `ksproxy doctor` takes the target name (`ksproxy doctor shop-file`). Label `sqlt`. `ksproxy init` writes no `sqlite` target.
- **Tool.** `sqlite_query { target, query, timeout_seconds? }`.
- **The client and its flags.** `sqlite3` is started without a shell, in an empty private folder with `HOME` set to it, as `sqlite3 -init /dev/null -safe -bail -batch -readonly FILE`. `-readonly` is left out when the target says `"readOnly": false`. `-init /dev/null` stops `sqlite3` from reading a `.sqliterc`. `-safe` blocks most of the commands of the client that run programs or reach files, and most of the file functions. `-bail` stops at the first error. The statement goes to `sqlite3` on standard input, never on the command line. The program is `sqlite3` on the `PATH` of `ksproxy start`, and `KSPROXY_SQLITE3` may name another program. It must be version 3.37 or later, since `-safe` came with 3.37; `ksproxy start` checks it with `sqlite3 -init /dev/null --version` when the target opens.
- **The statement is never changed.** The text that the agent sends is the text that `sqlite3` reads. ksproxy adds no `BEGIN`, no `COMMIT`, no `;` and no newline around it. `sqlite3` runs a last statement that has no `;` when its input ends.
- **Words and rules.** One statement is turned into words as for `postgres`, with the quotes of SQLite: `'...'` is a string, a blob literal `X'..'` is one word, and a name is written in `"..."`, in `` `...` `` or in `[...]`. A name in square brackets ends at the first `]`, so a `]]` inside is refused. A rule is read the same way: `*` is one value (a number, a quoted string or a blob literal, never a name), `\*` is the SQL star, and `...` is the rest. One `;` at the very end is dropped. The warnings for a bare `*`, for a `*` after `from` and for a wide `regex(...)` rule are those of `postgres`.
- **A single-quoted text is a value only.** SQLite reads `'...'` as a name wherever its grammar wants a name: `select * from 'users'` reads the table `users`, `insert into notes('done') values (1)` writes the column `done`, `update 'users' set ...` changes the table `users`, and `select 1 'n'` names the column `n`. So a `*` in a rule, which takes a quoted string, could take a table or a column there. The reader refuses a single-quoted text wherever SQLite reads it as a name, but in the two places below that it cannot tell apart, with the reason `a single-quoted text is allowed only where sqlite reads a value: here sqlite reads it as a name, such as a table, a column or an alias, or refuses it; quote a name with "...", backticks or [...]` (`string as name` in the log). It is refused: after `from`, `join`, `into`, `update`, `table`, `index`, `view`, `trigger`, `exists` (`if not exists`, `if exists`), `as` (an alias, a type in `cast`, a common table), `collate`, `in` without brackets, `indexed by`, `using`, `over`, `window`, `savepoint`, `release`, `to` (`rename to`, `rename column ... to`, `rollback to`), `rename`, `column`, `add`, `drop column`, `transaction`, `pragma`, `reindex`, `analyze`, `vacuum` (the schema), `constraint`, `references`, `with` and `recursive`; next to a `.`; right before `(`; as an item of the column list of `insert into t(...)` and `replace into t(...)`, of `using (...)`, `references t(...)`, `foreign key (...)`, `update ... set (...)`, a view or a common table; as the column before `=` in a `set` list, also in `on conflict ... do update set`; in the definitions of `create table` (the column and its type); as a column alone in `primary key (...)` (also before `autoincrement`), `unique (...)` and `create index ... on t(...)`, also in a bracket of its own (`(('b'))`, `(('b') collate nocase)`), whose brackets SQLite drops; in a bracket of tables (right after `from` or `join`, after a comma of `from`, or right after `(` inside such a bracket), right after `(` and after a comma until a clause word other than `from`, `set`, `with` or `window` starts a query there (`from ('users')`, `from t, ('users')`, `from (t, 'users')` and `join ('users') on 1` read the table `users`, while `from (select 'a', 'b')` and `from (values ('a'))` keep their values); after a comma of `from`, `set`, `with` or `window`, also of a `with` that starts a query inside `insert`; as the first word inside `over (...)` or a window definition; and right after a value or a name, where SQLite reads an alias (`select 1 'x'`, `select * from users 'u'`). A text in any other place is refused too, though SQLite would refuse it there anyway; a few texts that the reader keeps are refused by SQLite itself, and nothing runs: `on conflict('id')` (below), a text after a bracket that is not closed (`incomplete input`), and a text after a word such as `like` used as a name where SQLite allows no alias (`insert into like 'x' values (1)`). It stays allowed as a value: after an operator, after `select`, `distinct`, `all`, `where`, `having`, `on`, `and`, `or`, `not`, `is`, `between`, `case`, `when`, `then`, `else`, `limit`, `default`, `returning`, `escape`, `is distinct from` and `vacuum into`; after `like`, `glob`, `regexp`, `match`, `offset`, `by` (`order by`, `group by`, `partition by`) and `rows`, `range` or `groups` of a window, where they are keywords (SQLite also takes each of these words as a column or table name, so `select like 'x' from t` names the column `like` and is refused, while `select a like 'x' from t` compares; after `in`, `collate`, `as` or the `over` of a window, and right after a `.`, such a word is a table, a column, a collation, a type or a window, so `select 1 in like 'x'`, `cast(1 as like 'x')` and `select t.like 'x' from t` are refused); right after `(` or after a comma in a bracket of values (`values ('a', 'b')`, `in ('a')`, `upper('a')`, `pragma table_info('users')`, an index expression such as `(('x') || body)`); and in all of `attach` and `detach`, which are refused on their own. `on conflict('id')` is not a name place: SQLite reads an expression there and refuses the statement. Write a name in `"..."`, backticks or `[...]`. A rule that itself holds a single-quoted text where SQLite reads a name, such as `select \* from 'orders' where id = *` or `select count(\*) 'n' from orders`, can never match, and gets the warning `allow[N]: a single-quoted text in this rule stands where sqlite reads a name (a table, a column or an alias), and the reader refuses a statement with it, so this rule can never match; quote the name with "...", backticks or [...]`. Two places cannot be told apart. The first is the arguments of `create virtual table ... using MODULE(...)`, which the module reads its own way (`fts5('a')` makes the column `a`, and `content = 'users'` names the table `users`). The reader keeps them, and a `*` there gets the warning `allow[N]: "*" in the brackets after USING of CREATE VIRTUAL TABLE matches one value, but the module reads its arguments its own way and may take a quoted text there as a name (fts5 reads content = 'users' as a table); write each argument, or use a regex(...) rule`. The second is rare: the reader takes a `with` that is followed by `recursive` as the start of a WITH clause. So for a table that is literally named `with`, given the alias `recursive` without `as`, in a FROM list (`select * from with recursive, orders, ('users')`), a single-quoted text in a bracket after one or more other tables of the list is read as a value, while SQLite reads it as a table name (here the table `users`). It matters only for a rule that holds the words `with recursive` and, after one or more other tables, a `*` in a bracket; do not write such a rule.
- **The reader refuses** (before any rule, never reviewed): a second statement, also on the same line, since `sqlite3` runs both statements of `select 1; select 2;`; a comment (`--` or `/* */`); a backslash; `$`; a parameter, written with `@`, `:` or `#` (SQLite takes such a name up to the next `)` or blank, and a quote inside would hide a second statement from the reader); a line of only `go` or `/`, which the `sqlite3` client takes as the end of a statement, in any letter case and also inside a quoted string; a prefixed string other than `X'..'`; a single-quoted text where SQLite reads a name (see above); an unterminated quote; a control character; a character outside the SQL set; an empty statement; and a statement longer than 16384 bytes.
- **Always refused** (after the reader, before the rules; no rule, `regex(...)` rule, reviewer or `ksproxy check` lifts them):
  - a line whose first character after blanks is `.`, which is a command of the `sqlite3` client and not SQL. `-safe` is not enough: on `sqlite3` 3.50.4, `.trace FILE` passes `-safe` and creates the file. The check reads every line of the text as written, also a line inside a quoted string;
  - `ATTACH` and `DETACH`, which open or close another database file;
  - `VACUUM`, with or without `INTO`, which rewrites the file or writes a new one;
  - a `PRAGMA` with `=` or `(` after the word `pragma` (`pragma writable_schema = 1`, `pragma journal_mode(wal)`, and also `pragma table_info(orders)`), since such a pragma can change the database or how `sqlite3` reads it. `PRAGMA name` alone, which usually reads a setting, is not refused (a rule must still name it; `pragma optimize`, `pragma wal_checkpoint` and `pragma incremental_vacuum` act without a value, and on a read-only target `-readonly` stops their writes), and the table form of a pragma that only reads is a table that a statement can use: `select * from pragma_table_info('orders')`;
  - a call of `load_extension`, `readfile`, `writefile`, `edit`, `fts3_tokenizer`, `zipfile_cds` or `realpath`, also with a schema (`main.readfile`) and with the name in any quotes or letter case. `-safe` blocks most of these too, so there are two locks;
  - the names `fsdir`, `zipfile`, `sqlite_dbpage`, `sqlite_dbdata`, `sqlite_dbptr`, `bytecode`, `tables_used`, `sha3_query`, `sha1_query` and `pragma_optimize`, wherever they stand: as a table, as a function, in quotes, in a view or in a subquery. A table function takes its arguments through hidden columns as well, so `select name, data from fsdir where path = 'FILE'` needs no brackets and reads a file past `-safe`. `bytecode`, `tables_used`, `sha3_query` and `sha1_query` run or prepare SQL given as text, which the reader and the rules never see. `pragma_optimize` can run `ANALYZE`;
  - on a read-only target only: the write words, as for `postgres` (a first word `INSERT`, `UPDATE`, `DELETE`, `REPLACE`, `CREATE`, `ALTER`, `DROP` and the others of that list; `INTO` followed by a name; `WITH` or `EXPLAIN` that holds a write), and a call of `optimize`, which merges a full-text index.

  Every module and function of `sqlite3` was judged once, by one question: does it touch files, run SQL given as text, write outside the database or load code? The list of what is refused and what is allowed, with the reason for each, is in [LOGIC.md](../LOGIC.md#the-judged-modules-and-functions).
- **Why `-safe` is not enough.** `-safe` stops some commands and functions, not all of them. On `sqlite3` 3.50.4 and 3.51.0 a dot-command such as `.trace FILE` passes it and creates the file, and the table functions `fsdir` and `zipfile` read files and zip members past it, even with `-readonly`. The raw pages of the database file and the functions that run SQL given as text are other ways past it. The refusals above are therefore ksproxy's own, in front of the rules; `-safe` and `-readonly` are second locks behind them.
- **Read-only.** A read-only target gets `-readonly`, which makes the library refuse every write (`attempt to write a readonly database`), and the write words are refused before the rules. A target with `"readOnly": false` lets a rule allow a named write. It is the only difference.
- **A file on this machine.** The file goes through a guard that refuses ksproxy's own files (its state and configuration folders) and every file that ksproxy keeps from local targets: the kubeconfig of a `kubernetes` target, the client configuration file of a `kafka` target, the `caFile` of a `postgres` or `mysql` target, the extra CA files of every inventory and of `--extra-ca-file`, and the TLS key file of `--listen`. Both the file as written and its real path are checked, in both directions: the file may not be one of these paths, lie inside one, or hold one. A link that cannot be resolved is refused too, with the reason `file cannot be resolved: FILE`. The guard runs when the target opens, on every call, and once more right before `sqlite3` starts, since a review can wait between the decision and the run; a file swapped for a link after `start` is refused at the next call, and `sqlite3` does not run. A refused file gives the reason `ksproxy's own files are off limits` (`ksproxy files` in the log). If another inventory file cannot be read, no file of this machine opens, as for a `local` target. The target is `DOWN` while the guard refuses its file, and the `DOWN` line gives the guard's reason, such as `ksproxy's own files are off limits`; when `select 1` fails it says `select 1 did not answer`. `ksproxy check` runs the same guard, with the files of every inventory file, and refuses a statement for a file that `start` would refuse; it has no `--listen` and no `--extra-ca-file`, so it does not know those two files.
- **A file on a server.** With `"tunnel": { "host": "bastion1" }`, `sqlite3` runs on the last server of the route, over the shared ssh connection of the first server, and reads the file there. Nothing of this machine is reached and no guard applies. `ksproxy check` applies no guard of this machine to such a file either: it decides on the statement only, as a call does. The command on the server holds only words of the kind and the inventory (`sqlite3`, the fixed flags above and the file), each checked as plain characters; the statement goes on standard input. The server must have `sqlite3` 3.37 or later. `"readOnly": false` together with a `tunnel` is an inventory error: a statement cut short on its way to the server would still run, because `sqlite3` runs the part of its input that it received. So a file on a server is read-only only. See "A client on a server" in [TUNNELS.md](../TUNNELS.md#a-client-on-a-server) for the route, the limits and the checks at `start`.
- **Never reviewed.** Every refusal above.
- **Checks.** `select 1` is the check of `ksproxy doctor` and the health check. On a server, `doctor` and the trial at `start` first run `sqlite3 -init /dev/null --version` there, and say `sqlite3 was not found on the server` (when the first line of the shell's error names `sqlite3` and says `not found`) or `sqlite3 3.37 or later is needed for -safe (found VERSION)` when it fails. Any other failure, such as `ssh` missing on a jump server, is shown by its first line.
- **Installed on the machine.** `sqlite3` 3.37 or later for a file on this machine, found on the `PATH` of `ksproxy start`; for a file on a server, on that server.
- **Limits.** The time limit and the output limit are those of every kind. The statement is at most 16384 bytes. `sqlite3` prints in its list mode, the default. There is no row limit. When one stream grows past the output limit (256 KiB by default) plus a fixed margin of 32 KiB the program is stopped, and the reply shows each stream up to the output limit. On this machine the whole statement is written to the pipe before it is closed.
- **The rights of the file are the real limit.** `-readonly` and the refusals are locks of ksproxy. For a read-only target, give the user that runs `sqlite3` read access to the file only. For a read-write target, give it write access to the file and to its folder (SQLite makes a journal file next to the file), and keep other databases out of that folder.

## Examples

A SQLite database file, read by the `sqlite3` client, version 3.37 or later, on this machine or on the last server of a `tunnel` route. There is no secret. The statement reaches `sqlite3` on its standard input, never on a command line, and exactly as the agent wrote it: ksproxy adds no `BEGIN` or `COMMIT`. The kind has no flag, so the word after `check` is `sqlite`. One statement per call, with no comment. Rules work as for `postgres`, with the quotes of SQLite.

**Read-only:** read the orders of a shop.

```json
{
  "name": "shop-file",
  "file": "/srv/shop/shop.db",
  "description": "shop data, read only",
  "allow": ["select count(\\*) from orders", "select \\* from orders where id = *"]
}
```

- **Can do:** count the orders, and read one order by id.
- **Allowed:** `ksproxy check sqlite shop-file "select * from orders where id = 7"`
- **Refused:** `ksproxy check sqlite shop-file "select readfile('/srv/shop/notes.txt')"`: a function that reads or writes files is never allowed.
- **Refused:** `ksproxy check sqlite shop-file ".trace /srv/shop/trace.txt"`: a line that starts with `.` is a command of the `sqlite3` client, and no rule can allow it.
- **Safety:** `sqlite3` opens the file read-only. A line that starts with `.`, ATTACH, VACUUM, a PRAGMA with a value and the functions that reach files are refused before the rules.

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
- **Safety:** only a file on this machine can be written: a file on a server is always read-only, and `"readOnly": false` with a `tunnel` is refused. Give the user that runs `sqlite3` write access to this file and to its folder (SQLite makes a journal file next to it), and keep other databases out of that folder.

**Behind a server:** the read-only target of this kind, for a file that is on `web1`.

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

`sqlite3` runs on `web1`, with the statement on standard input, and `web1` must have version 3.37 or later. Nothing of this machine is read. See "A client on a server" in [TUNNELS.md](../TUNNELS.md#a-client-on-a-server).
