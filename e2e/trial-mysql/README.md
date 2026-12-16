# Trial of the built-in MySQL client on real servers

These scripts try the built-in MySQL client, the helper process `src/kinds/engines/builtin-client.js`, on MySQL 8.4 and
MariaDB 11.4. They run the helper as a call of the `mysql` kind runs it: through `runClient`, with the request as JSON
on its stdin. They compare its answers with those of the programs `mysql` and `mariadb`, run with the options of the
`mysql` kind. They are not part of `npm test` or `scripts/e2e.sh`.

## What it needs

- Linux with Docker. The scripts reach the servers by their addresses on a Docker network, which Docker Desktop does
  not offer to the host.
- Node 24, `openssl`, and the images `mysql:8.4` and `mariadb:11.4`.
- `/proc`, for the part of point 9 that looks at the helper while it runs.

## Start and remove

```bash
e2e/trial-mysql/setup.sh
```

It makes, in `$TRIAL_DIR` (by default `ksproxy-trial-mysql` in the temporary folder):

- two CAs;
- certificates for `db.trial.test`: one from the first CA, an expired one, and one from the second CA for a false
  server in the middle;
- the RSA keys of `caching_sha2_password` for MariaDB.

Then it starts these containers on the network `trialnet`, which is internal: no port is open to the outside.

| Container | What it is |
|---|---|
| `tr-my` | MySQL 8.4 with TLS; its default character set is latin1 |
| `tr-my-exp` | the same with an expired certificate |
| `tr-my-notls` | the same without TLS |
| `tr-ma` | MariaDB 11.4 with TLS; default latin1, and it ignores the character set of the login |
| `tr-ma-exp` | the same with an expired certificate |
| `tr-ma-notls` | the same without TLS |
| `tr-ma-plain` | MariaDB 11.4 with its own defaults |
| `tr-cli-mysql`, `tr-cli-mariadb` | the programs `mysql` and `mariadb` |

The root password of each server is random and kept only in the environment of its container. `data.sql` is loaded
into each server.

```bash
e2e/trial-mysql/cleanup.sh
```

It removes the containers with their volumes, the network and `$TRIAL_DIR`. The images stay. If you set `TRIAL_DIR`,
give the same value to `setup.sh`, the scripts and `cleanup.sh`.

## Run

Run each script on its own, in any order:

```bash
node e2e/trial-mysql/1-login.mjs
```

```bash
node e2e/trial-mysql/2-tls.mjs
```

```bash
node e2e/trial-mysql/3-4-5-read-only-one-statement-files.mjs
```

```bash
node e2e/trial-mysql/6-compare.mjs
```

```bash
node e2e/trial-mysql/7-limits.mjs
```

```bash
node e2e/trial-mysql/8-9-latin1-credentials.mjs
```

Each script starts by making the users of the trial again on every running server. Their passwords are new at each
run, kept only in memory, and passed to no program as an argument. The users are:

- `sha2_user` (`caching_sha2_password`) and `native_user` (`mysql_native_password`);
- `sha256_user` on MySQL and `ed_user` (`ed25519`) on MariaDB;
- `expired_user`, `uni_user` (a password outside ASCII) and `empty_user` (an empty password);
- `file_user`, with the FILE privilege.

A script prints one JSON line for each case, with the exit code, the output and the error of the helper. Its last line
counts the passwords of the run found in its output, and must say `"found":0`. `6-compare.mjs` prints a table instead,
and writes every answer to `compare.json` in `$TRIAL_DIR`.

`record.mjs <server> <user> [password]` records the packets of one login through a relay, as hex. For example,
`node e2e/trial-mysql/record.mjs tr-ma-notls sha2_user` shows that MariaDB asks for the long form (`01 04`). A
recording with made-up values in place of the real ones makes a test of the stand-in in `test/`.

## What each point should give

| Point | MySQL 8.4 | MariaDB 11.4 |
|---|---|---|
| 1 Login | passes over TLS; without TLS the long form is refused until a login by hand fills the cache | passes over TLS; without TLS a `caching_sha2_password` user never logs in |
| 2 TLS | every mode behaves as designed | the same |
| 3 Read-only | ERROR 1792 for writes, with the gaps below | the same |
| 4 One statement | a second statement is ERROR 1064 | the same |
| 5 Files | ERROR 3948; a request for a file gets nothing | ERROR 4166; a request for a file gets nothing |
| 6 Answers | as the programs, with the differences below | the same |
| 7 Limits | output, time, 16 MiB and lost connection as below | the same |
| 8 latin1 | as the programs | right, where the programs print `?` |
| 9 Credentials | no password in arguments, environment or output | the same |

### 1 Login (`1-login.mjs`)

- `caching_sha2_password` over TLS, with `prefer`, `require` or `verify`, with an empty or a filled cache: exit 0.
- Without TLS (`tr-*-notls`) the long form is refused: "the server asked for the password itself (the long form of
  caching_sha2_password), which the built-in client sends only over TLS, and this server offers no TLS; ...".
  - On MySQL, once `mysql --get-server-public-key` has logged in, the cache is filled. The helper then logs in, and the
    TLS check gives `{"result":"ok"}`.
  - MariaDB keeps no cache and asks for the long form at every login, also after the program logged in.
- `mysql_native_password`, with and without TLS: exit 0.
- A wrong password: "the server refused the user or the password". Without TLS, a `caching_sha2_password` user on
  MySQL gets the long-form text instead.
- A user that does not exist: both servers pick a method by the name of the user.
  - MySQL: refused, the long form, or "the server asks for the login method sha256_password, ...; use the program, or
    check the user: ...".
  - MariaDB: refused, the long form, or "the server asks for the login method client_ed25519, ...; use the program".
- `sha256_password` (MySQL) and `ed25519` (MariaDB): the text of a method that the client does not speak.
- An expired password.
  - MySQL: "the password of the user has expired; set a new one with the program (ALTER USER), then give that one to
    ksproxy".
  - MariaDB: the login passes, and the statement gets `ERROR 1820 ... You must SET PASSWORD before executing this
    statement`, as with the programs.
- A password outside ASCII: exit 0 over TLS. Without TLS, MySQL gives the long form (its default method is
  `caching_sha2_password`); MariaDB gives exit 0 (`mysql_native_password`).
- An empty password: exit 0. A database that does not exist: "the user may not use the database".

### 2 TLS (`2-tls.mjs`)

Each case runs with a statement and as the TLS check (statement null).

- `disable`: "the request to the built-in client is not valid"; the `mysql` kind has no such mode.
- `prefer`: TLS whenever the server offers it, whatever its certificate; without it, a plain connection and exit 0.
- `require`: TLS without checking the certificate. A server without TLS gives "the server does not offer TLS"; the
  check gives `noTls`.
- `verify` with the right CA and name: exit 0.
  - A wrong CA, a wrong name, an expired certificate, no `caFile`, or the address as the name: "the server's TLS
    certificate did not verify"; the check gives `certificate`.
  - A server without TLS: "the server does not offer TLS"; the check gives `noTls`.
  - A `caFile` that does not exist: "the CA file could not be read".
- A false server in the middle, with a certificate for the right name from the other CA:
  - `verify` sends it no byte over TLS.
  - `require` and `prefer` against the greeting of MySQL send it the password: this is the known limit of these modes.
  - Against the greeting of MariaDB (`mysql_native_password`), the request for the long form is refused ("a message of
    the login was not expected"), and the password is not sent.

### 3, 4 and 5 (`3-4-5-read-only-one-statement-files.mjs`)

- ERROR 1792 (read-only transaction) for:
  - `insert`, `update`, `delete`, `replace`, `drop`, `truncate`, `alter`, `rename`, `optimize`;
  - `create` of a table, a temporary table, a database, a view, an index or a user;
  - `lock tables`, `grant`, and `load data infile` by `file_user`.
- What the session alone does not stop. The reader of the kind refuses these on a read-only target.
  - `analyze table`: MariaDB says OK; MySQL gives exit 0 with an error row in the result.
  - `select ... into outfile` by `file_user` writes the file on both. `into dumpfile` fails on the rows, but leaves its
    file.
  - `call sneaky()`, a procedure that sets READ WRITE and inserts a row: the row is written on both. The second call
    fails on the duplicate key.
  - `set session transaction read write`, `start transaction read write` and `transaction_read_only = 0` are accepted;
    in one statement they change nothing.
- The check line after these: 4 rows in `w` (one by `sneaky`), `victim` keeps its row, no new user, no new database.
- One statement only: `select 1; drop table victim` and the like give ERROR 1064, and `victim` keeps its row. A `;` at
  the end and comments are accepted.
- `load data local infile` against the real servers: ERROR 3948 (MySQL), ERROR 4166 (MariaDB), nothing is loaded.
- A stand-in that asks for `/etc/passwd`: "the server asked for a file of this machine; the built-in client sends none",
  and 0 bytes are sent after the request.

### 6 Answers next to the programs (`6-compare.mjs`)

Every case is `same` for both programs, but for these differences, each wanted:

- `name with tab and newline` and `null in json`: the helper escapes the names of columns, as it does values.
- The `mariadb` program writes the statement between two lines of dashes before an error. This differs in the four
  error cases.
- `empty statement` and `backslash G`: the programs read these as their own commands; the helper sends them, and the
  server gives an error. The reader of the kind refuses both before.
- `show warnings in same call`: the `mysql` program shows a warning of its own.
- `character sets of the session`, and the collation on `tr-ma-plain`: the helper gets the collation of the program of
  that server.
- On `tr-ma`, which ignores the character set of the login:
  - `all types`, `json only` and `character sets of the session`: the helper is in UTF-8. So is `show tables`, once
    `8-9-latin1-credentials.mjs` has made a table with a name outside ASCII.
  - The programs get latin1, and print `?` for what latin1 does not hold.

### 7 Limits (`7-limits.mjs`)

- An output limit of 1000 bytes in the middle of a row: the output stops at exactly 1000 bytes, `truncated` is true.
- A time limit of 3 s in `select sleep(60)`: exit 143 after 3 s. The statement keeps running on the server, as with
  the program.
- The connection killed, or the container of the server killed, in the middle of the rows: the rows so far, then "the
  server closed the connection", exit 1.
- A row of 17 MB: "the answer of the server could not be read: a message is larger than 16777216 bytes". The programs
  give ERROR 2020 (`mysql`) or 2013 (`mariadb`).
- A row just under 16 MiB: exit 0. A statement of 17 MB: "the statement is longer than 16 MiB".
- `select n from seq`: 1000 rows, the `sql_select_limit` of the session.

### 8 and 9 (`8-9-latin1-credentials.mjs`)

- On `tr-ma` the helper gives `char_length('é😀日本')` 4 and the bytes `C3A9F09F9880`. The programs give 12 and other
  bytes, and they read text written by the helper as `?`.
- On MySQL 8.4 all three are the same: MySQL 8.4 has no way to ignore the character set of the login.
- Names outside ASCII and with backticks: right on both.
- `/proc` of the helper during a call:
  - its arguments are `node`, `--disable-sigusr1` and the path of `builtin-client.js`;
  - its environment holds only `PATH`, `HOME` and `TMPDIR`;
  - no password is in either.
