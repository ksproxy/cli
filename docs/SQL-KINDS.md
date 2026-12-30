# The SQL kinds

What `postgres`, `mysql`, `oracle`, `sqlite`, `cassandra` and `mssql` share: how a statement is read, what a rule can say, and what no rule can open. The kinds: [postgres](kinds/postgres.md), [mysql](kinds/mysql.md), [oracle](kinds/oracle.md), [sqlite](kinds/sqlite.md), [cassandra](kinds/cassandra.md), [mssql](kinds/mssql.md). Rule tokens of every kind: [RULES.md](RULES.md#rule-tokens).

**Contents**

- [In short](#in-short)
- [How a statement becomes words](#how-a-statement-becomes-words)
- [The other dialects](#the-other-dialects)
- [What a value is](#what-a-value-is)
- [Regex rules](#regex-rules)
- [Fixed refusals](#fixed-refusals)
- [A connection string and a user name from variables](#a-connection-string-and-a-user-name-from-variables)
- [Block rules](#block-rules)
- [What a block rule does not see](#what-a-block-rule-does-not-see)

## In short

- **One statement per call.** ksproxy cuts it into words, matches them against `allow`, and refuses what no rule allows.
- **Rules match words, not meaning.** The rights of the database user are the real boundary.
- **Fixed refusals come first.** Some statements need a rule that names them. A reviewer never lifts them.
- **Same rules, six dialects.** Only the quotes, the client and the lists of fixed refusals differ.

| | `postgres` | `mysql` | `oracle` | `sqlite` | `cassandra` | `mssql` |
|---|---|---|---|---|---|---|
| Word for `ksproxy check` | `pg` | `mysql` | `oracle` | `sqlite` | `cassandra` | `mssql` |
| Tool | `postgres_query` | `mysql_query` | `oracle_query` | `sqlite_query` | `cassandra_query` | `mssql_query` |
| Client | `psql` | `mysql` or `mariadb` | `sqlplus` | `sqlite3` | `cqlsh` | Go `sqlcmd` |
| A string | `'...'` | `'...'` and `"..."` | `'...'` and `N'...'` | `'...'` | `'...'` and `$$...$$` | `'...'` and `N'...'` |
| A quoted name | `"..."` | `` `...` `` (`"..."` with `ANSI_QUOTES`) | `"..."` | `"..."`, `` `...` `` or `[...]` | `"..."` | `[...]` or `"..."` |

> [!WARNING]
> A rule opens what its words say, and no more. Give the database user only the rights the agent needs. A rule is the second guard, not the first.

[oracle](kinds/oracle.md), [cassandra](kinds/cassandra.md) and [mssql](kinds/mssql.md) share the reader, the rules and the block rules, each with its own dialect; what differs, such as the read-only refusal and the one line, is on their pages. Everything below holds for `postgres`, `mysql` and `sqlite` ("the three kinds"), unless a row or a bullet names a kind. What belongs to one kind is on its page.

## How a statement becomes words

The reader turns the statement into words, then the rules look at the words. A rule is read the same way.

- **Lower case.** An unquoted word is made lower case.
- **Quotes.** A quoted string (`'...'`) or a quoted name is one word, as written.
- **Punctuation.** Each mark (`( ) , . = < > + - * /` and the others the reader knows) is a word of its own.
- **The end.** One `;` at the very end is dropped.

| In a rule | Means |
|---|---|
| `*` | One value: [What a value is](#what-a-value-is) |
| `\*` | The SQL star. In the JSON file write `\\*`. |
| `...` | The rest of the statement. It names none of the words it takes, so a fixed refusal can still refuse it. |
| `regex(...)` | A pattern on the words joined by single spaces: [Regex rules](#regex-rules) |

**Example.** The rule `select \* from orders where id = *`:

- **Allowed:** `ksproxy check pg app-db "SELECT * FROM Orders WHERE id = 42;"`: the case and the last `;` do not matter.
- **Refused:** `ksproxy check pg app-db "select * from orders where id = 42 or 1 = 1"`: the statement has more words than the rule.
- **Refused:** `ksproxy check pg app-db "select password from orders where id = 42"`: only the star may stand where `\*` is.

> [!IMPORTANT]
> The reader refuses these before any rule, and nothing runs. A rule that holds one is an inventory error.

The reader refuses: a second statement, a comment, a backslash, a `$` outside a string, a prefixed string such as `E'...'`, an unterminated quote, a control character, a character outside the SQL set, an empty statement, a statement over 16384 bytes, and a number that touches a word.

<details>
<summary>The exact text of each refusal</summary>

| The reader refuses | Text (`postgres`) |
|---|---|
| A second statement | `only one statement is allowed: ";" may only end it` |
| A comment (`--`, `/* */`) | `a comment is not allowed in a postgres statement` (`mysql` or `sqlite` instead of `postgres`) |
| A backslash outside a string | `a backslash is not allowed outside a quoted string: the database client reads it as its own command` |
| `$` outside a string | `"$" is not allowed outside a quoted string` |
| A prefixed string such as `E'...'` | `an escape string (E'...') is not allowed: write a plain quoted string` |
| An unterminated quote | `the quote ' is not closed` |
| A control character | `the statement contains a control character` |
| A character outside the SQL set | `character U+00E9 is not allowed outside a quoted text` |
| An empty statement | `the statement is empty` |
| A statement over 16384 bytes | `the statement is longer than 16384 bytes` |
| A number that touches a word | see below |

Also refused: a backslash inside a string. `postgres` and `mysql` read it as an escape. `sqlite` reads it as a plain character, but then a rule could not tell which is meant.

**A number that touches a word, and the texts of each kind**

A number that touches a word (`1union`) is refused. The log says `number touches a word`. A name that starts with a digit needs quotes.

| Kind | Text |
|---|---|
| `postgres` | `a number that touches a word is not allowed (1union): write a space after the number, or, when it is a name, quote it with "..."` |
| `mysql` | `a number that touches a word is not allowed (2fa_codes): write a space after the number, or, when it is a name, quote it with backticks` |
| `sqlite` | `a number that touches a word is not allowed (1union): write a space after the number, or, when it is a name, quote it with "...", backticks or [...]` |

- **Rules.** A word rule with such a number or name is an inventory error with the same text, after `allow[N]: ` or `block[N]: `.
- **`regex(...)` rules.** They get no error. A pattern that writes such a name without quotes matches only when it also lets the quotes through.
- **Block rules.** One of that kind gets a [warning](#block-rules).
- **Comments.** The comment texts name the kind (`a comment is not allowed in a mysql statement`). `mysql` also refuses `#` and `/*! ... */`, with `a comment is not allowed; mysql runs the text of a /*! comment as SQL`.
- **Backslash in a string.** `postgres`: `a backslash inside a quoted text is not allowed: postgres reads it as an escape when standard_conforming_strings is off`. `mysql`: `a backslash inside a quoted text is not allowed: mysql reads it as an escape`. `sqlite`: `a backslash inside a quoted text is not allowed: sqlite reads it as a plain character, but postgres and mysql read it as an escape, so a rule could not tell which is meant`.

</details>

## The other dialects

The reader also knows the dialects below. `cql` is that of the [cassandra kind](kinds/cassandra.md), `oracle` that of the [oracle kind](kinds/oracle.md) and `tsql` that of the [mssql kind](kinds/mssql.md).

| | `cql` | `tsql` | `oracle` |
|---|---|---|---|
| Server and client | Cassandra, `cqlsh` | SQL Server, `sqlcmd` | Oracle, `sqlplus` |
| A string | `'...'` and `$$...$$` | `'...'` and `N'...'` | `'...'` and `N'...'` |
| A quoted name | `"..."` | `[...]` and `"..."` | `"..."` |
| Other signs of a name | none | `@`, `#` and `$` | `#` and `$`, not as the first |
| Comments, all refused | `--`, `//` and `/* */` | `--` and `/* */` | `--` and `/* */` |
| Other values for `*` | A uuid and a blob (`0x00ff`) | none | none |

- **Example, `cql`.** `SELECT Name FROM shop.users WHERE id = 0x00FF` becomes the words `select name from shop . users where id = 0x00ff`.
- **Example, `tsql`.** `SELECT [Name] FROM dbo.Users WHERE id = @id` becomes the words `select [Name] from dbo . users where id = @id`.
- **Example, `oracle`.** `SELECT Name FROM Users@other WHERE id = 1` becomes the words `select name from users @ other where id = 1`.
- **Numbers.** No letter, digit or other sign of a name may touch a number: `2024_sales` needs quotes.
- **Backslash.** Inside a quoted text it is a plain character: `'DOMAIN\user'`.
- **One line.** A statement is one line, inside a quoted text too. The refusal is `a cql statement is one line: write it without a line break` (`a tsql statement` or `an oracle statement` for the others).
- **Length, `oracle`.** `sqlplus` drops or cuts a long line, so a statement with its `;` may have at most 4000 bytes.
- **Batches, `cql`.** Write a batch without `;` inside, up to `APPLY BATCH`. The refusal is `a statement that starts with BEGIN must end with APPLY BATCH: cqlsh waits for the end of the batch and runs nothing`.
- **Uuids.** Write a space between a `-` and a uuid. The refusal is `a "-" right before a uuid is not allowed: the server may read the sign and the first digits as one number; write a space between them`.
- **Refused in `oracle` only:**

| The statement | Text |
|---|---|
| Starts a block of PL/SQL | `a PL/SQL block (BEGIN, DECLARE, CREATE of a procedure, function, type, trigger, package, library or Java source, WITH FUNCTION or WITH PROCEDURE) is not allowed: sqlplus runs one only after a line with "/", so nothing would run` |
| Ends with `-` | `an oracle statement may not end with "-": sqlplus reads such a line as one that goes on` |
| Has `$` or `#` outside a name | `"$" is allowed only inside a name or a quoted text` |
| Has `""` in a quoted name | `a '""' inside a name in double quotes is not allowed: oracle has no escape for a double quote in a name` |

> [!IMPORTANT]
> T-SQL needs no `;` between two statements. Two selects in one `tsql` text are one call, and a rule sees the whole text. So `select 1 ...` also allows `select 1 select 2`, and the server runs both. A first word that is no keyword runs a stored procedure without `exec`: `selec 1` calls `selec`.

## What a value is

One `*` in a rule matches one value of the statement, never a name. A value is exactly one of:

1. **A number.** An optional `-` or `+`, digits, and an optional `.` with digits: `42`, `-1`, `+7`, `1.5`, `-0.25`. The reader splits `-1` and `1.5` into several words, and the `*` takes them all.
2. **A string.** One string in single quotes, with any text inside: `'a1'`, `'it''s'`.
3. **A blob (`sqlite` only).** A blob literal such as `x'00ff'`.

Nothing else is a value:

- **Names and keywords:** `id`, `null`, `true`, `all`, `default`, `current_user`.
- **Quoted names:** a word in double quotes (`"id"`), or in backticks (`` `id` ``). In `mysql`, `"id"` is a string by default, and a name when the server runs with `ANSI_QUOTES`.
- **Punctuation and brackets:** `(select 1)`, `f(x)`.
- **Odd numbers:** a word that starts with a digit but is not only digits (`1e5`, `0x1F`, `1_000`).

**Example.** The rule `select \* from orders where id = *` (the only rule of the target):

- **Allowed:** `ksproxy check pg app-db "select * from orders where id = -1"`
- **Allowed:** `ksproxy check pg app-db "select * from orders where id = 'it''s'"`
- **Refused:** `ksproxy check pg app-db "select * from orders where id = id"`: a name is not a value.
- **Refused:** `ksproxy check pg app-db "select * from orders where id = null"`: `null` is a keyword.
- **Refused:** `ksproxy check pg app-db "select * from orders where id = 1e5"`: not only digits.
- **Refused:** `ksproxy check pg app-db "select * from orders where id = (select 1)"`: a bracket is not a value.

### Signs and the longest number

A sign belongs to a number only after a punctuation mark. The `*` takes the longest number, so it never allows more than the rule says.

<details>
<summary>The rules for a sign, and an example</summary>

- **A sign** is part of a number only at the start of the statement, or after a punctuation mark that is not a closing bracket (`= -1`, `(-1`, `, -1`, `* -1`). After a name, a value, a string or `)` it is the minus sign.
- **The longest number.** Where the words after a `*` could also be read as part of a number, the `*` takes the longest number and does not try a shorter one. So it never allows more than the rule says.

**Example.** With the rules `select a *` and `select \* from t where a = * - 1`:

- **Allowed:** `ksproxy check pg app-db "select * from t where a = 5 - 1"`, and also `... where a = 5-1`.
- **Refused:** `ksproxy check pg app-db "select a - 1"`: after a name, `-` is the minus sign, not part of a number.

A rule `limit * . *` allows nothing, as `1.5` is one value.

</details>

### Two warnings for `*`

`ksproxy start` and `ksproxy check` warn for a word rule that has a bare `*` right after `select` or `(`, or a `*` where only a name can stand.

> [!TIP]
> A table name is written into the rule. To allow several tables use a `regex(...)` rule, such as `regex(select count \( \* \) from (orders|customers))`.

<details>
<summary>The texts of the two warnings</summary>

- **A bare `*` right after `select` or `(`:** `allow[N]: "*" matches one value here (a number or a quoted string); write \* for the SQL star`
- **A `*` where only a name can stand:** after `FROM`, `JOIN`, `INTO`, `UPDATE`, `TABLE` or `DESCRIBE`, so the rule can never match: `allow[N]: "*" after FROM, JOIN, INTO, UPDATE, TABLE or DESCRIBE matches one value, never a name, so this rule can never match; write the name, or use a regex(...) rule`

In `mysql`, `describe customers` allows exactly that statement, and a `*` after `describe` never matches.

</details>

## Regex rules

`regex(...)` is for what a word rule cannot say. The pattern sees the lower-case words joined by single spaces. A quoted string is one word as written.

**Example.** `regex(select (id|name) from users)`:

- **Allowed:** `ksproxy check pg app-db "select name from users"`
- **Refused:** `ksproxy check pg app-db "select email from users"`

Write each punctuation mark as a word of its own, with the spaces: `select count ( * ) from orders` is the text the pattern sees, so write `count \( \* \)`.

> [!WARNING]
> A regex rule can match more than you mean. Inside `regex(...)`, `.*` and `.+` also match spaces and quotes.

**Example.** `regex(select \* from orders where name = '.*')` also allows `select * from orders where name = 'a' or name <> 'b'`. For one quoted string write `'[^']*'`. The rule `regex(select \* from orders where name = '[^']*')`:

- **Allowed:** `ksproxy check pg app-db "select * from orders where name = 'a b'"`
- **Refused:** `ksproxy check pg app-db "select * from orders where name = 'a' or name <> 'b'"`

- **Warning.** `ksproxy start` and `ksproxy check` warn when a regex rule repeats, with no upper bound, a part that can match a quote or a space.
- **Limit.** A pattern is not tried on words longer than 1000 characters: [RULES.md](RULES.md#block-rules).

<details>
<summary>What the warning sees, and what it misses</summary>

A negated class such as `[^ ]+` also matches more than you mean when it does not leave out the quote. A `[^...]` class without `'` gets the same warning. The warning also covers `{n,}`.

The warning is for a repeat with no upper bound of a part that can match a quote, or a space and other characters (`.`, `\S`, `\W`, `\D`, a class such as `[\s\S]` or `[a-z ]`, or a group that holds one, as in `(.)*` or `(?:.|x)+`), or that holds a `[^...]` class without `'`. The check is simple and does not see everything: a repeat with a large upper bound (`.{0,1000}`) or a character written as a code (`\x27`) gives no warning.

The full text: `allow[N]: this pattern can match more than one word: a part that can match a quote, or a space and other characters (".", "\S", "\W", "[\s\S]", "[a-z ]" or a group holding one), repeated with no upper bound ("*", "+", "{n,}"), and a "[^...]" class that does not leave out ', also match spaces and quotes, so '.*' can match a string and the SQL after it; write '[^']*' for one quoted string`

A slow pattern gets another warning: `block[N]: this pattern can be very slow on some inputs` (`allow[N]` for an allow rule).

</details>

## Fixed refusals

ksproxy refuses some statements whatever the rules say. They act on the server or on this machine, not on the data. The lists are on the kind pages: [postgres](kinds/postgres.md), [mysql](kinds/mysql.md), [sqlite](kinds/sqlite.md).

> [!IMPORTANT]
> No fixed refusal is ever reviewed. A reviewer never lifts one. The reader refuses first, then the [block list](#block-rules), then each rule that matches is tried against the kind's list and the read-only rule.

1. **The reader.** A statement it refuses never reaches a rule: [How a statement becomes words](#how-a-statement-becomes-words).
2. **The block list.** A match is refused: [Block rules](#block-rules).
3. **The kind's list and the read-only rule**, for each rule that matches.

<details>
<summary>Which refusal is shown</summary>

When no rule allows the statement, the refusal of the first rule that matched is given. When no rule matched at all, the first item of the list, or the read-only rule, refuses it. Otherwise it is `not on the allowlist for this target`.

</details>

### How a rule names an item

A rule passes an item of a list only when it writes out every word the item tests, at the place where the statement has it. A word that `*` or `...` took is not named, and a statement that only such rules match is refused.

<details>
<summary>What counts as named</summary>

- **Named:** a word of the rule other than `*` and `...` took it. For a `regex(...)` rule, the pattern writes the word and needs it there.
- **Not named:** a word that `*` or `...` took, or a part of a pattern that is not written out. A statement that only such rules match is refused.
- **Compared as the rules compare:** an unquoted word in lower case, a quoted word as written.
- **A regex names a function** when it writes the name as a word of its own.

</details>

**Example.** On a `postgres` target with `"readOnly": false`:

- **Allowed:** `ksproxy check pg ops-db "set role appuser"`, under the rule `set role ...`: the rule writes `set` and `role`.
- **Refused:** `ksproxy check pg ops-db "set role appuser"`, under the rule `set ...`: `changing the role, the transaction or the read-only setting is not allowed: no rule of this target names it`.
- **Refused:** `ksproxy check pg ops-db "select pg_sleep(1)"`, under the rule `select ...`: `the function pg_sleep waits or takes a lock on the server`.
- **Allowed:** `ksproxy check pg ops-db "select pg_sleep(3)"`, under the rule `regex(select pg_sleep \( \d+ \))`: it names `pg_sleep`.
- **Refused:** `ksproxy check pg ops-db "select pg_sleep(3)"`, under the rule `regex(select .*)`: it names only `select`.

<details>
<summary>The same in mysql and sqlite</summary>

The same in `mysql`: `select sleep(*)` allows `select sleep(3600)`, and `select ...` does not. In `sqlite`: `attach ...` allows `attach 'x' as y`, and `select ...` does not.

</details>

### Read-only

`readOnly` is on unless you write `false`. A rule does not open it.

- **The refusal.** A write statement is refused, and the way out is `set "readOnly": false on the target`.
- **The warning.** A word rule that only write statements match gets a warning at `ksproxy start` and `ksproxy check`.

<details>
<summary>The texts, and which statements are writes</summary>

- **The refusal.** `"update" can change data or the schema, and this target is read-only`. The way out is `set "readOnly": false on the target`.
- **The warning.** A word rule that only such statements match gets, at `ksproxy start` and `ksproxy check`: `allow[N]: this rule never allows anything: set "readOnly": false on the target`
- **Which statements.** The write words of each kind: a first word such as `INSERT`, `UPDATE`, `DELETE`, `CREATE`, `DROP`, `INTO` followed by a name, and a `WITH` or `EXPLAIN` that holds a write. The lists are on the kind pages.

</details>

**Example.** The rules `update orders set status = * where id = *` and `select ...` on a read-only target:

- **Allowed:** `ksproxy check pg shop-db "select 1"`
- **Refused:** `ksproxy check pg shop-db "update orders set status = 'paid' where id = 1"`: the target is read-only.

> [!IMPORTANT]
> Set `"readOnly": false` only for a target that must change data. Give the database user only the rights it needs.

### What you take on

> [!WARNING]
> A rule that names an item lets the agent do that with the rights of the account. The refusals are ksproxy's own; only those rights stop what the statement does.
>
> - **`postgres`:** the items act on the server, not on this machine.
> - **`mysql`:** the client words `system`, `source`, `tee`, `pager`, `edit`, `connect` and `load data local` act on this machine, with your account.
> - **`sqlite`:** dot commands such as `.shell`, `.system` and `.read`, `attach`, and file functions act on this machine, with your account.
>
> Name only what you would type yourself.

<details>
<summary>What each kind lets the agent do</summary>

- **`postgres`:** the items act on the database server, not on this machine. A rule that names `copy ... program`, `pg_read_file` or `create extension` lets the agent do that on the server with the rights of the database user. `copy orders to program *` lets the agent choose the program that the server runs. `psql` runs no command of this machine for them.
- **`mysql`:** most items act on the database server. A client word reads the rest of its line as its arguments, so a rule such as `use ...` lets the agent choose them. Some items act on this machine, with your account: the client words `system` (runs a program here), `source` (reads a file here), `tee` and `pager` (write a file here or run a program here), `edit`, `connect` (logs in again with the password of this target, at the host that the agent names when the rule leaves the host open), and `load data local`, which makes the client read a file of this machine and send it to the server. A rule that names one of them gives the agent your account on this machine for that word. For a call whose rule passed `LOAD DATA` with the word `local`, and for no other call, the client runs with `--local-infile=1`. While it is on, the client sends the file that the server asks for, so trust the server as well.
- **`sqlite`:** `sqlite3` runs on this machine (or on the server of a `tunnel`) with your account there. A rule that names a dot command such as `.shell`, `.system` or `.read`, `attach`, or a file function such as `readfile`, `writefile` or `fsdir`, lets the agent run a program or read and write files there with that account. Such a call runs without `-safe`. Name only what you would type yourself.

</details>

## A connection string and a user name from variables

For `postgres` and `mysql`. `oracle`, `cassandra` and `mssql` take no connection string, but their `user` and `password` can come from a source too, and `sqlite` has no login. The user name, the password or the whole connection string can come from a source, even from a command of your password manager: [SECRETS.md](SECRETS.md#a-secret-from-a-command). The URL forms and the options of each kind are on its page.

**The three ways to write it** (`postgres`; the keys are the same in `mysql`):

1. **One string** holds everything:

   ```json
   { "name": "shop-db", "credentials": { "uri": { "from": "secret", "key": "SHOP_DB_URI" } }, "allow": ["select count(\\*) from orders"] }
   ```

2. **The address in the file,** the login from two sources:

   ```json
   {
     "name": "crm-db",
     "host": "db1.example.com",
     "database": "crm",
     "credentials": { "user": { "from": "secret", "key": "CRM_DB_USER" }, "password": { "from": "secret", "key": "CRM_DB_PASSWORD" } },
     "allow": ["select count(\\*) from orders"]
   }
   ```

3. **A string with no login in it,** such as a `jdbc:` one:

   ```json
   {
     "name": "erp-db",
     "credentials": { "uri": { "from": "secret", "key": "ERP_DB_URL" }, "user": { "from": "secret", "key": "ERP_DB_USER" }, "password": { "from": "secret", "key": "ERP_DB_PASSWORD" } },
     "allow": ["select count(\\*) from orders"]
   }
   ```

In `mysql` the same entry reads `{ "name": "crm-db", "credentials": { "uri": { "from": "secret", "key": "CRM_DB_URI" } }, "allow": ["show tables", "describe customers"] }`.

**Old fields:** `user`, `userEnv`, `passwordEnv` and `uriEnv` still work, with a warning, until 1.0: [The old fields](SECRETS.md#the-old-fields).

> [!IMPORTANT]
> Whoever controls the string chooses the server that gets the password of `credentials.password`. A string that names another host sends the password there. Take the string from a place that only you write to.

### What ksproxy refuses

`ksproxy check` and `start` refuse an entry that gives `credentials.uri` and `host`, `user` and `credentials.user`, or one source twice, or a `credentials.user` named like a password, or `credentials.uri` with a user and no `credentials.password`.

<details>
<summary>The exact text of each refusal</summary>

`ksproxy check` and `start` refuse the entry when:

| The entry | Text |
|---|---|
| has `credentials.uri` and `host` | `give credentials.uri or host, not both` (the string names the server) |
| has `user` and `credentials.user` | `give user or credentials.user, not both` |
| has `host` and neither of them | `user: must be 1 to 63 letters, digits, "_", "-" and ".", not starting with "-"` |
| has a user next to `credentials.uri`, and no `credentials.password` | `credentials.user next to credentials.uri needs credentials.password; the password in the string belongs to the user in the string` |
| has one source in two of `uri`, `user`, `password` | `credentials.user: names the same variable as credentials.password; the user name and the password each need a variable of their own` |
| has `credentials.user` named like a password | `credentials.user: SHOP_DB_PASSWORD is named like a password; a password belongs in credentials.password, and credentials.user names the variable of the user name` |

- **Named like a password:** the name has `PASS`, `PASSWORD`, `PWD`, `SECRET` or `TOKEN` as one of its parts between `_`. So a password swapped into `credentials.user` by such a name is stopped. Only the names of `secret` and `env` sources are read for this, so a `user` from `bash` or `file` is not checked by name. The same `bash` line or `file` path as the password is refused; another line or file that gives the password is not noticed, and it is then sent as the user name, not hidden.
- **Why one source twice is refused:** the password would then be shown as the user name. For `uri` and `password` the text is `credentials.uri: names the same variable as credentials.password; the connection string and the password each need a variable of their own`.

</details>

> [!WARNING]
> If you swap the sources of `credentials.user` and `credentials.password` by mistake, with names that do not show it, the password goes to the client as the user name, on its command line and in its error. The error is not hidden. See [SECURITY.md](../SECURITY.md).

### What is checked when the target opens

ksproxy cannot read a string before the secret is read. So the string is checked when the target opens, and a string that is wrong skips the target.

- **Every part is checked** like the field of the same name (`host`, `port`, `user`, `database`). So a database such as `x host=evil` never reaches the client.
- **The texts name the source and never a part of the string.** It is `secret NAME`, `env NAME`, `file (uri)` or `bash (uri)`; for an old field, the variable alone.

<details>
<summary>Which part wins</summary>

- **`database`** may be left out with `credentials.uri`: the string names it.
- **A part you write wins** over the string's own part, but the string's own part is checked all the same.
- **Every part is checked** with the check of the field that is written: the host and port as `host` and `port`, the user and the database as `user` and `database`. So a database such as `x host=evil` never reaches the client.

</details>

<details>
<summary>The texts of a string that is wrong</summary>

- `secret SHOP_DB_URI names no user; the target needs "user" or "userEnv", and "passwordEnv"`
- `secret SHOP_DB_URI holds no password; add "passwordEnv" to the target`
- `secret SHOP_DB_URI names no database; add "database" to the target`
- `secret SHOP_DB_URI cannot be read as a connection string; write @ : / ? # % & and + in a user name or password as %40 %3A %2F %3F %23 %25 %26 %2B`
- `secret SHOP_DB_URI names several servers; ksproxy connects to one`
- `secret SHOP_DB_URI holds a connection string in a form that ksproxy does not read; use a URL, or "host" with "userEnv" and "passwordEnv"`
- `secret SHOP_DB_URI sets the option host, which ksproxy does not take from a string`

Where these texts say `userEnv` and `passwordEnv`, write `credentials.user` and `credentials.password`.

</details>

### What is hidden

> [!IMPORTANT]
> The whole string and the password are hidden in every answer, as written and decoded. The host, port, user and database of a string are never written to `session.json`, the audit log, the `OPENING` line, `AGENT.md` or `list_targets`. They name the source only (`connection string from secret SHOP_DB_URI`).

A message of the client itself may still name them to the agent, as it does for a written address.

<details>
<summary>What is hidden, in full</summary>

- **In every answer:** the whole string, the password as written and decoded, and the forms of both that the client may print.
- **Options that hold another secret** (`sslpassword`, `trustCertificateKeyStorePassword`, `clientCertificateKeyStorePassword`, `keyStorePassword`, `trustStorePassword`, `password1` to `password3`): their values, at any length, as written and decoded, in any letter case, with `_` or `-` in the name, and with a raw `+` also read as a space. None is used, and only its name may appear in the note `not used`.
- **Not hidden:** `passwordCharacterEncoding`, which holds no secret. The user name from `credentials.user` or from a string is not hidden on `postgres`, so that a user `shop` does not turn `shop_orders` into `[hidden]_orders`. `ksproxy doctor` still hides it on your screen.
- **Never written** to `session.json`, the audit log, the `OPENING` line, `AGENT.md` or `list_targets`: the host, port, user and database of a string. They name the source only (`connection string from secret SHOP_DB_URI`).

</details>

### Reconnect, tunnel and port forward

- **At a reconnect** the source is read again (a command runs again), so a new string can name another server. `ksproxy reconnect` then says `now connects to another server (credentials.uri (secret SHOP_DB_URI) changed)` and never names the server.
- **Tunnel.** The route goes to the host of the string: [TUNNELS.md](TUNNELS.md#what-each-kind-does).
- **Port forward.** The server of the string must be the `to` of the port forward.

<details>
<summary>More on reconnect and tunnel</summary>

- **At a reconnect** the source is read again (a command runs again), so a new string can name another server. `ksproxy reconnect` then says `now connects to another server (credentials.uri (secret SHOP_DB_URI) changed)` after the kind and the name, and never names the server.
- **Tunnel.** The route goes to the host of the string. The string is read when the target opens, so a string that does not make a connection skips the target before a tunnel is made. See [TUNNELS.md](TUNNELS.md#what-each-kind-does).
- **Port forward.** With a `portforward`, the server of the string must be the `to` of the port forward.

</details>

> [!IMPORTANT]
> **An empty password counts as none.** Without a password `psql` would look in your `~/.pgpass`, and a string that names another server could get a password that was never meant for it.

## Block rules

`block` is a list of rules, written like the rules of `allow`. A statement that one of them matches is refused, whatever `allow` holds. Without `block`, or with `[]`, every statement is decided as before. What is the same for every kind is in [RULES.md](RULES.md#block-rules).

> [!IMPORTANT]
> A blocked statement is never sent to the reviewer, also on a target with `review`.

**Example.** Everything may be read, but not with `*` and not a column with `password` in it:

```json
{
  "name": "app-db-rw",
  "host": "db.example.com",
  "database": "app",
  "credentials": { "user": "agent_rw", "password": { "from": "secret", "key": "APP_DB_RW_PASSWORD" } },
  "readOnly": false,
  "allow": ["select ...", "update orders set status = * where id = *"],
  "block": ["select \\* ...", "regex(.*password.*)"]
}
```

- **Refused:** `ksproxy check pg app-db-rw "select * from orders"`: `blocked for this target by the rule block[0]: select \* ...`
- **Refused:** `ksproxy check pg app-db-rw "select id, password from customers"`: `blocked for this target by the rule block[1]: regex(.*password.*)`
- **Allowed:** `ksproxy check pg app-db-rw "select id from orders"`: `select ...` allows it.
- **Refused:** `ksproxy check pg app-db-rw "select 1 -- x"`: `a comment is not allowed in a postgres statement`. The reader comes before the block list.

### What a block rule sees and when

- **Same words as `allow`:** a block rule is matched the same way. A regex block rule sees the words joined by single spaces, and `.` also matches a line break.
- **A block rule names nothing.** It only refuses.
- **The order:** the reader, then the block list, then the fixed refusals, read-only and the rules.
- **The refusal:** `blocked for this target by the rule block[N]: RULE`. The client does not run.

> [!NOTE]
> A `regex(...)` block rule blocks every statement longer than 1000 characters in words: `blocked for this target: the command is longer than 1000 characters, so the rule block[0] regex(insert.*) counts as matching`.

<details>
<summary>More on what a block rule sees</summary>

- **The words of an `allow` rule,** matched the same way: the statement as the reader reads it. In a word rule `*` is one value, `\*` the SQL star and `...` the rest.
- **A regex block rule** sees the words joined by single spaces. There `.` also matches a line break.
- **A block rule names nothing.** It only refuses.
- **The order:** the reader, then the block list, then the fixed refusals, read-only and the rules, as without the list.
- **The refusal:** `blocked for this target by the rule block[N]: RULE`, with the short reason `blocked`. A call of a session and `ksproxy check` give the same text. The client does not run.
- **Fields.** `readOnly` and the read-only transaction (for `sqlite` the read-only file) are not changed. A blocked statement is refused before them, and any other statement is decided as without the list.
- **A long statement.** A `regex(...)` block rule blocks every statement whose words, joined by single spaces, are longer than 1000 characters, because a pattern is not tried on a longer one ([RULES.md](RULES.md#block-rules)). A statement may be up to 16384 bytes, so one `regex(...)` block rule refuses every long `insert`. A word rule is tried on a statement of any length.
- **The long-statement text:** `blocked for this target: the command is longer than 1000 characters, so the rule block[0] regex(insert.*) counts as matching`.
- **Per kind:** `mysql` reads `"orders"` as a string, and as a name on a server with `ANSI_QUOTES`. `sqlite` takes a name in `"..."`, backticks or `[...]`. For `sqlite`, the guard of a file of this machine and the one line of a dot command come before the block list too.

</details>

### Errors and warnings

A word rule the reader refuses is an inventory error. A slow pattern, a useless `allow` rule and the two warnings for `*` also warn.

<details>
<summary>The errors and warnings in full</summary>

- **Errors.** A word rule that the reader refuses, such as one with a comment, a backslash or a `$`, is an inventory error: `block[N]: ` and the text of the reader, as for an `allow` rule. Such a rule could never match.
- **The two warnings for `*`** of [What a value is](#what-a-value-is) come with `block[N]: ` instead of `allow[N]: `.
- **A slow pattern** and **an `allow` rule that a block rule makes useless** also warn, the second only when that is sure: for two rules with the same text, or for two word rules where the block rule has the same words as the `allow` rule (in lower case, with any white space), or its first words and then `...`. A `*` of a block rule takes only a value, so it counts only where the `allow` rule has a `*` too. The block rule `select *` blocks `select 1`, but the `allow` rule `select 1` gets no such warning from it. The text: `allow[N]: this rule never allows anything: block[M] refuses every command it matches`.
- **`sqlite` only:** a block rule gets also the two warnings of the `sqlite` rules: a `*` in the arguments of a virtual table, and a single-quoted text where `sqlite` reads a name.

</details>

### The warning for capitals

A `regex(...)` block rule with a capital letter gets a warning: the statement is matched in lower case outside quotes, so write the words in lower case.

**Example.** `regex(DELETE FROM orders.*)` blocks nothing: `DELETE FROM orders` is read as `delete from orders`. Write `regex(delete from orders.*)`.

<details>
<summary>The warning text, and what counts as a capital</summary>

The text: `block[N]: the statement is matched in lower case outside quotes, so the capital letters of this pattern match only inside a quoted text; write the words in lower case`.

The reader makes every word outside quotes lower case, and a pattern is matched with the letter case it writes. It is a warning, not an error, because a capital can still match a quoted text, such as `'SECRET'`.

- **A capital counts** when the pattern writes it as a letter (`D`, `\x44`, an escaped letter such as `\P` or `\A`, which a pattern without flags matches as that letter), or in a class that holds it and not its small letter (`[A-Z]`, not `[A-Za-z]`).
- **It does not count** in a quoted part that the pattern writes (from the quote to the next one, ended by `|` too), in a group that turns off the letter case such as `(?i:...)`, in a class that starts with `^`, and in `\S`, `\W`, `\D` and `\B`, which are not letters.
- **The quotes of a quoted part:** `postgres` `'` and `"`. `mysql` `'`, `"` and a backtick. `sqlite` `'`, `"` and a backtick, and from `\[` to `]`.
- **What the check misses:** it may warn for a pattern that is right, and it may miss a capital that never matches. For example a letter written as an octal code, such as `\101`, or a capital after a quote that the pattern writes inside a look-ahead or a look-behind, or in a group taken `{0}` times, such as `regex((?!')DELETE .*)`, which the check reads as the start of a quoted part.

</details>

### The warning for a name that starts with a digit

The reader takes a name such as `2fa_codes` only in quotes. A `regex(...)` block rule that writes it without them gets a warning.

**Example.** `regex(select .* from 2fa_codes.*)` does not see `select * from "2fa_codes"`. Write `regex(select .* from "?2fa_codes"?.*)` (`postgres`), which blocks it.

- **The class that holds the quotes:** `"?` for `postgres`, ``["`]?`` for `mysql` and `sqlite`. For `mysql` the quote of the name is the backtick.

<details>
<summary>The warning text, and when it comes</summary>

The text: `block[N]: this pattern writes a name that starts with digits and then letters, which a statement can hold only in quotes; write the quotes, or a class that holds them, right beside the name; with ".*" on both sides it needs no change`.

- **It also comes** for `regex(.*2fa_codes.*)`, which sees the name in quotes and needs no change.
- **No warning for:** digits in a class or a count (`[0-9a-f]`, `\d`, `{2}`), in a quoted part that the pattern writes (from `'`, `"` or a backtick to the next one, or, in sqlite, from `[` to `]`), a whole number (`0xff`, `1h`), digits with `_` after them (`2024_sales`), and digits right after a letter or a class.
- **The check looks** at what stands before the name, not after it.

</details>

## What a block rule does not see

A block rule is a list of words, so it is only as strong as `allow` is narrow. With a wide `allow`, the same thing can often be done in a form that the block rule does not see. The forms below are examples, not every form. Each is pinned by a test.

> [!WARNING]
> `block` is a second guard. The main guards are `readOnly` and a narrow `allow`, with the rights of the database user under them.

| Form | The rule | Does not block |
|---|---|---|
| An optional word | `drop table orders ...` | `drop table if exists orders` (all three kinds) |
| | `delete from orders ...` | `delete from only orders` (`postgres`), `delete low_priority from orders`, `delete ignore from orders` (`mysql`) |
| | `truncate orders ...` | `truncate table orders` (`postgres`, `mysql`) |
| A list of names | `drop table orders ...` | `drop table customers, orders` (`postgres`) |
| Another statement type | `delete ...` | `with x as (select 1) delete from orders` (`mysql`, `sqlite`) |
| A name with its schema | `delete from orders ...` | `delete from public.orders` (`postgres`), `delete from shop.orders` (`mysql`), `delete from main.orders` (`sqlite`) |
| A quoted name | `drop table orders ...` | `drop table "orders"` (`postgres`), ``drop table `orders` `` (`mysql`), `drop table [orders]` (`sqlite`) |

<details>
<summary>A statement inside another, and more forms of each kind</summary>

- **`postgres`:** `delete ...` does not block `with x as (delete from orders returning id) select * from x`, nor `explain analyze delete from orders`, which runs the delete, nor `merge into orders using x on true when matched then delete`, nor `copy (delete from orders returning id) to stdout`, nor `create table x as with d as (delete from orders returning *) select * from d`. A function that changes data, such as `select archive_orders()`, is not seen either. `truncate orders ...` does not block `truncate table orders`, and `truncate table orders ...` does not block `truncate orders`.
- **`mysql`:** `delete ...` does not block `with x as (select 1) delete from orders`, nor `call archive_orders()`, a procedure that deletes, nor `replace into orders ...`, which deletes the row it replaces. `update ...` does not block `insert into orders (id) values (1) on duplicate key update status = 'x'`, which updates a row. `delete from orders ...` does not block `delete orders from orders`. `drop table orders ...` does not block `drop temporary table orders`. A function or a trigger that changes data is not seen either.
- **`sqlite`:** `delete ...` does not block `with x as (select 1) delete from orders`, nor `insert or replace into orders ...`, which deletes the row it replaces. What a trigger does is not seen either.

</details>

To block a word wherever it stands among the words, write `regex(.*delete.*)`. It also blocks a word that holds it, such as `deleted_at`, and a string such as `'delete'`. For the word alone, write `regex((.* )?delete( .*)?)`.

### The same thing in another form

- **A quoted name against a bare one.** `"orders"` is one word with its quotes, so `drop table orders` does not block `drop table "orders"`. Write each form, or one pattern:
  - `postgres`: `regex(drop table "?orders"?)`
  - `mysql`: ``regex(drop table [`"]?orders[`"]?)``
  - `sqlite`: `regex(drop table .?orders.?)`
- **A name with its schema or database.** `regex(delete from (\S+ \. )?orders( .*)?)` blocks both `delete from orders` and `delete from public.orders`.
- **`*` takes only a value.** To block whatever follows, end the rule with `...`, as in `delete from orders where id = ...`.

<details>
<summary>The same things in full</summary>

- **A quoted name against a bare one.** `"orders"` is one word with its quotes, so `drop table orders` does not block `drop table "orders"`. Write each form, or one pattern as above.
- **A name with its schema or database.** `public.orders` is three words, `public`, `.` and `orders`. `regex(delete from (\S+ \. )?orders( .*)?)` blocks both (in the file, each backslash is written twice).
- **The letter case of a name.** A bare name is in lower case in the rule and in the statement, so `delete from orders ...` blocks `DELETE FROM Orders`. A quoted name keeps its case: `"Orders"` (`mysql`: `` `Orders` ``, `sqlite`: `[Orders]`) is another word than `orders`. A `regex(...)` rule sees the words in lower case, so a pattern with capitals, such as `regex(.*ORDERS.*)`, never matches a bare word, and `ksproxy start` and `ksproxy check` warn for it.
- **A comment and white space.** A statement with a comment is refused by the reader before any rule, so it never runs. White space between words is not part of the words: `delete   from` on two lines with `orders` is the same as `delete from orders`, for a word rule and for a `regex(...)` rule.
- **`*` and what it does not take.** `*` is one value (a number, or a string in single quotes; in `sqlite` also a blob such as `x'00ff'`). It never takes a name, a keyword such as `null`, anything in brackets, or a word such as `0x1f`. So `delete from orders where id = *` blocks `... where id = 5` and `... where id = -1`, but not `... where id = id`, `... where id = (1)` or `... where id = 1 or 1 = 1`, nor the other ways to write a number: `.5`, `1.`, `-(1)` and `1e0`. In `postgres` also `... where id = '1'::int`. SQL has no flags. To block whatever follows, end the rule with `...`, as in `delete from orders where id = ...`.
- **Inside a quoted word.** A quoted string is one word and may hold spaces and line breaks. A word rule must write the same string. `regex(.*drop table.*)` also sees `'drop table'` inside a string. Inside quotes the letter case is as written, so `regex(.*secret.*)` does not see `'SECRET'`. A `.` of a pattern is one UTF-16 unit, so a character outside the first plane of Unicode, such as an emoji, takes two: `regex(select '.')` does not see `select '😀'`. The reader gives no empty word, and no word with a space at its start or end outside quotes.

</details>

**Example.** The block rule `delete from orders where id = *`, with `delete ...` in `allow`:

- **Refused:** `ksproxy check pg ledger-db "delete from orders where id = -1"`: `*` takes `-1`.
- **Allowed:** `ksproxy check pg ledger-db "delete from orders where id = id"`: a name is not a value. End the rule with `...` to block it.

### What the words do not hold

- **`postgres`:** the schema that `search_path` picks for a bare name, what a view, a trigger, a rule or a function does on the server, and the rights of the database user.
- **`mysql`:** the database of the target, which a bare name means, what a view, a trigger, a procedure or a function does on the server, and the rights of the database user.
- **`sqlite`:** what a trigger or a view does inside the file, an attached database that a bare name may mean, and the rights of the user that runs `sqlite3` on the file.

Only those rights stop what a statement does there.

### Keep a table safe

Block it by a `regex(...)` rule in lower case that looks for its name anywhere: `regex(.*orders.*)` blocks each example above that names `orders`.

- **Refused:** `ksproxy check pg ledger-db "select * from orders_archive"`: it also blocks a name that holds the word.
- **Refused:** `ksproxy check pg ledger-db "select 'orders'"`: and a string.
- **Allowed:** `ksproxy check pg ledger-db "select 1"`

It also blocks every read of the table (`select * from orders`). It does not see a function, a view, a trigger or a procedure that reaches the table without naming it.

<details>
<summary>Quoted names and letter case</summary>

A quoted name keeps its letter case, so it does not see `` `Orders` `` (`mysql`), or `[Orders]` and `"Orders"` (`sqlite`), which a server where the letter case of a table name does not count reads as the same table. `regex(.*[Oo][Rr][Dd][Ee][Rr][Ss].*)` sees the name in any letter case.

</details>
