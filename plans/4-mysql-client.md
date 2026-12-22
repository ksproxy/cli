# 4. The built-in MySQL client, as an alpha

> **Dropped by the owner on 2026-12-22. Do not build this.** His words: "Use the client programs"; building the clients anew "would be more risk". A `mysql` target keeps using the program `mysql` or `mariadb`. The first piece is on `builtin-mysql2` (`a465262`), not merged. The rest of this page stays as a record only.

Read `HANDOFF-CLOUD.md` first; its sections 3 and 4 bind here. Branch `builtin-mysql2`, from `origin/main`.

A first version with a protocol reader of our own is on `origin/builtin-clients` (`0ae8dda`). It passed all nine points of a trial on real servers. Nothing in ksproxy uses it yet. The owner then chose a well-known npm package in place of our own reader.

**Ask the owner first:** nothing. `mysql2` and the two server images are allowed. The only addition to the inventory is the value `"client": "builtin"`.

**Models:** Sonnet for pieces 1, 3, 4 and 5. Opus for piece 2 (it holds the password and reads the bytes of a server that may be false) and for the reviews.

**Item 5 builds on this one:** keep the helper process, the fixed list of packages and the checks of the shipped package ready for a second client.

**Goal:** a `mysql` target works with nothing to install but ksproxy itself. The connection is made by `mysql2`, which comes inside the ksproxy package, in an exact version.

**Why:** today a `mysql` target needs the program `mysql` or `mariadb` on the owner's machine. The owner does not want to ask a user to install one. He wants a well-known, well-maintained package, and no harm from a later change by the package's owner. `mysql2` was chosen for that: about 4,400 stars, 28.7 million downloads a week, version 3 since January 2023.

## Piece 1: the package inside ksproxy

1. Put `"dependencies": { "mysql2": "3.26.5" }` into `package.json`, exact, no `^`, and commit `package-lock.json`.
   - Looked up on 2026-12-16: 3.26.2 to 3.26.5 hold security fixes. 3.26.6, 3.26.7 and 3.27.0 (one day old then) have none marked as such.
   - Read the change log again. When a later version has a security fix and is at least 7 days old, take it and say so.
2. Ship `mysql2` and everything it needs inside the ksproxy package (`bundleDependencies`), with their licences. An exact version of `mysql2` alone is not enough, since its own dependencies have ranges. If bundling cannot work, use `npm-shrinkwrap.json` and say why.
   - Expected, nine packages: `mysql2`, `aws-ssl-profiles`, `generate-function`, `iconv-lite`, `is-property`, `long` (Apache-2.0, the others MIT or to be checked), `lru.min`, `safer-buffer`, `sql-escaper`.
3. Prove it: `npm pack`, then install that file as a normal user in an empty home **with no network**. `ksproxy --version` and the built-in client must work. List what is in the package and its size.
   - `@types/node` is a peer of `mysql2` (types only) and must be neither installed nor shipped. npm installs peers by itself, so this can also break the install without a network. Solve it for the user's plain `npm install -g @ksproxy/cli`, not only for our own install.
4. None of these packages may run a script at install. A test reads `package-lock.json` and fails for an install script, for a package that is not on the fixed list of names, and for a `dependencies` entry that is not an exact version.
5. Places that do not expect a package yet:
   - `e2e/images/runner/Dockerfile` copies only `package.json`, `bin` and `src`, and its `.dockerignore` lets only listed paths through. Best: install the packed file there, so that the e2e tests what users get.
   - `scripts/release.sh` refuses a package that holds more than `bin/`, `src/` and four files.
   - `README.md`, "From a checkout" (`git clone`, `cd`, `npm link`): a checkout now needs the packages too, with `npm ci --ignore-scripts` before it.

## Piece 2: the client in the helper process

Take from `origin/builtin-clients`: `src/kinds/engines/builtin-client.js`, its tests, the stand-in server of the tests (`test/fixtures/mysql-server.js`, `test/fixtures/self-signed.js`) and its part of `docs/LOGIC.md`. That branch started at 0.16.0 and merged into 0.17.0 without a conflict in a trial. Take the files, not the history: some of its commits carry attribution lines.

The helper is one child process for each call. It gets the request, with the password, as JSON on standard input. It has fixed error texts and the time and output limits of `runClient`. It is a process of its own because a loop in a reader of server bytes would block every timer of `ksproxy start`.

Replace `mysql-wire.js` and `wire.js` by `mysql2`, and delete what nothing uses any more. The connection must behave as that version did:

1. **Other people's code gets as little as possible.**
   - Only the helper imports `mysql2`, never `ksproxy start` or another process. A test proves it.
   - The helper runs with Node's `--permission`: no writing, no child process, no worker, no add-on; reading only the ksproxy folder and what the CAs strictly need. `--allow-net` only where that Node knows the flag. Also `--disallow-code-generation-from-strings`.
   - ksproxy may be installed behind a symbolic link (nvm, a global install): the read permission must fit the real path.
   - Its environment holds only what it needs. It knows the password of one target only.
   - Say in your last message what a bad version of a package could still do.
2. **Options of `mysql2`:**
   - `disableEval: true`; `multipleStatements` off; `LOCAL_FILES` off and no `infileStreamFactory`; `enableCleartextPlugin` off; `allowPublicKeyRetrieval` off; compression, named placeholders and pipelining off.
   - `rowsAsArray`, since two columns may have one name. Every value is taken as the bytes the server sent, never as a JavaScript number or date. `charset` utf8mb4.
   - Set every option that matters for safety by hand; do not trust a default. No connection URL, no pool.
3. **Login:** `mysql_native_password` and `caching_sha2_password`, and `sha256_password` only over TLS. `mysql_clear_password` is never answered. The password itself never goes over a connection without TLS.
4. **TLS** `prefer`, `require` and `verify`, as the kind has them today.
   - `verify` checks the certificate against the real name of the server, also through a tunnel, where the socket goes to a port on 127.0.0.1: open the socket yourself, give it as `stream`, and give the real name as `host`.
   - It checks against `caFile`, else the bundle of the extra CAs, else the CAs of Node and of the system.
   - `prefer` goes on without TLS only when the server offers none, never after a handshake that failed.
5. **The session, in this order, each step after the OK of the one before:** `SET NAMES utf8mb4`; `SET SESSION sql_select_limit=1000`; on a read-only target `SET SESSION TRANSACTION READ ONLY`. Without its OK the statement is never sent. Then the agent's statement exactly as written, then the end.
6. **The answer** is printed as `mysql --batch` prints it: names first, tabs, `\\`, `\t`, `\n` and `\0` written out, `NULL`, errors as `ERROR 1146 (42S02) at line 1: ...` on stderr with exit code 1. Rows printed before a limit are given. Memory stays bounded when a server sends endless or huge data.
7. **No text of the server** in a login error, no stack, and no password in any output, argument, environment, file or error.

Use the hostile stand-in server and its tests for this too: packets cut at every byte, wrong lengths, random bytes, a request for a file, a change of the login method. When `mysql2` behaves worse than the old reader at one of them, close it around the package if you can; else write it down.

## Piece 3: connect it to the kind `mysql`

The code is in `src/kinds/mysql/index.js` and `src/kinds/engines/sql-service.js`.

1. `"client": "builtin"` uses it. `"client": "mysql"` and `"client": "mariadb"` mean the program, as today.
2. **Without the field:** the program when `mysql` or `mariadb` is found, as today. **When neither is found, the built-in client,** in place of skipping the target with `was not found on PATH`. `ksproxy doctor` and `ksproxy check` say which one is used. The table of `ksproxy start` keeps its columns.
3. Everything in front of the connection stays the same for both ways, in the same order: the reader of the statement, the block list, the fixed refusals, read-only, the review, the log, the hiding of the password.
   - A read-only session alone does not stop three things, so the reader must go on refusing them: `CALL` of a procedure that switches to read-write, `INTO OUTFILE`, and `ANALYZE` on MariaDB. Tests for all three with the built-in client.
4. The TLS check when a target opens uses the helper (a request without a statement). The time limit of that check (`TLS_CHECK_MS`, 5 seconds) and of the login (10 seconds) must not contradict each other.
5. After the output limit the old helper ends with the code so far, usually 0, where the program shows none and an error. Decide how a cut call is shown, the same for both ways.
6. Rules that name a word of the `mysql` program (`system`, `source` and so on) or `load data local` do nothing here: a warning, as for other rules without effect.
7. A target through a `tunnel` or a `portforward`, with `uriEnv` and with `userEnv`, works as with the program. `verify` through a tunnel works too, which the program cannot do.
8. Nothing changes for a target whose program is found: the same output, files and exit codes.

## Piece 4: real servers

The scripts of the first trial are on `origin/builtin-clients` in `e2e/trial-mysql/`, with a README that says how to run them and what each should give. Copy them to a folder outside the repository, adapt them, and do not commit them. Passwords, keys and certificates are made when a script runs.

The nine points, on MySQL 8.4 and MariaDB 11.4. The first version passed all of them:

1. **Login:** both methods, with an empty and a filled cache of the server. A wrong password and an unknown user give a text that sends the owner the right way. MySQL also names `sha256_password` for some users that do not exist. MariaDB keeps no cache for `caching_sha2_password`, so it asks for the long form at every login.
2. **TLS:** each mode, with a trusted, an unknown and a wrongly named certificate, also through a relay that stands for a tunnel.
3. **Read-only:** writes are refused by the server (error 1792).
4. **One statement:** a second one is refused by the server, and nothing runs.
5. **Files:** a server that asks for a local file gets 0 bytes.
6. **Results** like those of the programs, value by value. The programs do not escape column names, and the `mariadb` program prints the statement before an error.
7. **Limits:** output, time, 16 MiB, a connection that is cut.
8. **A latin1 server:** the client stays with UTF-8.
9. **No credential** in arguments, environment, errors, output or logs.

Then the same through the kind, with `ksproxy start` and an MCP call on made-up targets: with the program, with `"client": "builtin"`, and without any program on `PATH`. Compare the answers of both ways for the same statements. Remove or write down each difference.

Add one target with `"client": "builtin"` to group `a` of the e2e (MariaDB 11.4 is there already), with a read, a refused call and the leak check, and correct the check counts in `docs/DEVELOPMENT.md`.

## Piece 5: documents

- `docs/kinds/mysql.md`: how to choose, what differs, which logins work.
- `SECURITY.md`: which packages are inside, their exact versions, why, how they are kept apart, what a false server can win. With `prefer` and `require` the certificate is not checked, so a false server can get the password; only `verify` protects against this.
- `docs/LOGIC.md` with small Mermaid diagrams, and `CHANGELOG.md`.
- Every place that says ksproxy has no npm dependencies: `README.md` (two places), `docs/DEVELOPMENT.md` (two), `docs/RELEASING.md`, `site/index.html`. Search for others.

## Done when

- The suite passes as a normal user with 100% coverage, but for the tests that fail on `origin/main` in the container too.
- `scripts/e2e.sh` passes once on the final commit.
- One Opus review of the whole branch, also as an attacker who owns the server and as one who owns a package, leaves no Critical or Important finding open.

In the report name also the versions of all packages inside, the size of the ksproxy package before and after, and what differs from the old reader and from the programs. Then ask about the alpha (section 5 of `HANDOFF-CLOUD.md`).
