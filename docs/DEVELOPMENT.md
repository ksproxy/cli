# Development: build, tests and coverage

How to build ksproxy, what must pass before a push, where the code is, and how the end-to-end tests run.

```
cd rust
cargo test --workspace --locked --no-fail-fast
```

**Contents**

- [Build](#build)
- [The checks before a push](#the-checks-before-a-push)
- [The layout](#the-layout)
- [The Node version](#the-node-version)
- [Coverage](#coverage)
- [Stand-in programs](#stand-in-programs)
- [End-to-end tests](#end-to-end-tests)
- [Writing the docs](#writing-the-docs)

## Build

ksproxy is written in Rust, in `rust/`. You need [rustup](https://rustup.rs), which takes the version that `rust/rust-toolchain.toml` names, and a C compiler. The tests also need Node.js 24, as their stand-in programs are written in it.

```
cd rust
cargo build --release --locked -p ksproxy
```

The static Linux program, as a release holds it:

```
sudo apt-get install -y musl-tools
rustup target add x86_64-unknown-linux-musl
cargo build --release --locked --target x86_64-unknown-linux-musl -p ksproxy
```

- **Run cargo in `rust/`.** Its `.cargo/config.toml` sets `AWS_LC_SYS_USE_SYSTEM=0`, so that the build never links a library of the build machine.
- **`rust/Cargo.lock` is committed.** `--locked` fails a build that would change it.

## The checks before a push

All must pass, each in `rust/`:

1. **Format:** `cargo fmt --check`
2. **Lint:** `cargo clippy --workspace --all-targets --locked -- -D warnings`
3. **Tests, as root:** `cargo test --workspace --locked --no-fail-fast`
4. **Tests, as another user, as CI runs them:** the same command with `CI=true`, on a copy of the tree that this user owns.
5. **Tests in the folders of a Mac** (needs root):

   ```
   ./mac-tmp.sh cargo test --workspace --locked --no-fail-fast
   ```

6. **Tests in another time zone:** the same command as step 3 with `TZ=Etc/GMT-14`.

More, where it fits:

- **Code for macOS only:** `./mac-check.sh` runs `clippy` for both Mac targets on Linux. It says nothing about C code.
- **Licences and advisories:** `cargo deny check`, with `rust/deny.toml`.
- **The test files of the Node version that start ksproxy,** against a built program: `rust/tools/node-tests.sh rust/target/release/ksproxy`, from the root of the tree. Its expected failures are listed in the script.

> [!IMPORTANT]
> **The Mac copy is not a Mac.** Before a release the macOS job runs on GitHub: `git push origin rust:rust-mac-check`. It runs on a push to that branch or when it is started by hand ([RELEASING.md](RELEASING.md#rustyml)).

## The layout

- The complete logic, module by module, is drawn as Mermaid diagrams in [LOGIC.md](LOGIC.md).
- **Writing a message?** Read [LANGUAGE.md](LANGUAGE.md) first. `test/language.test.js` fails on a text that uses a word that page says not to use.
- Each crate is `ksp-NAME` in `rust/crates/NAME/`, and `ksproxy` is the program. What the crates share is in [rust/INTERFACES.md](../rust/INTERFACES.md).
- Where the program answers otherwise than the Node version is listed in [rust/DIFFERENCES.md](../rust/DIFFERENCES.md).

| Folder in `rust/crates/` | What it holds |
|---|---|
| `base` | what every part uses: rules, checks, paths, sessions, the audit log, HTTP and TLS, shared engines |
| `ssh`, `kube`, `local`, `http`, `sql`, `data`, `mcpkind` | the kinds of target |
| `kinds` | the ordered list of kinds |
| `secrets`, `inventory` | the store and the sources of secrets; the inventory files |
| `wire` | the sockets, the log files, the listener and the reviewer |
| `agent` | `ksproxy mcp`, the tools and `AGENT.md` |
| `start`, `commands`, `screen`, `web` | `start`, the other commands, `start -i`, the web page |
| `ksproxy` | the entry of the program |
| `session-tests` | tests that need several parts at once |

The files that the browser loads are in `src/web/page/` and are built into the program.

`rust/answers/` holds what the functions of the Node version got and gave while its tests ran. The Rust tests hold the program to them; `rust/tools/record.sh` records them again. Never edit them by hand.

## The Node version

The Node version in `src/`, `bin/` and `test/` is still in the tree.

`test/logic-docs.test.js` fails when a module or an exported function is missing from [LOGIC.md](LOGIC.md). Each kind of target is one folder, and the core walks the list of kinds. How to add a kind is in [KINDS.md](KINDS.md).

```
src/kinds/index.js          the ordered list of kinds
src/kinds/*.js              beside the list: the kinds of the owner (own.js), shared helpers and the icons
src/kinds/<name>/index.js   one kind: ssh, kubernetes, local or one of the service kinds
src/kinds/<name>/*.js       the mechanics of that kind (master.js, cluster.js, folder.js)
src/kinds/engines/*.js      what several kinds share, such as http, command, sql, connection-string, tunnel and doctor
src/cli/*.js                the command line: the entry, the commands, doctor, validate and the terminal
src/inventory/*.js          the inventory and the projects: read, check, paths and trust
src/rules/*.js              what a call may do: allowlist, block, review and the rules history
src/secrets/*.js            credentials, the keychain, the store and the secrets command
src/server/*.js             the MCP server, the tools, the session and the network listener
src/start/*.js              ksproxy start; start-live.js holds the ids of its rows and the STARTED rows that become their result
src/start/screen/*.js       the screen of ksproxy start --interactive (see START-INTERACTIVE.md)
src/log/*.js                the audit log: write, follow, format and read
src/ports/*.js              port forwards and the ports of the owner
src/web/*.js                the web page of ksproxy start --view: process, server and state (see WEB-PAGE.md)
src/web/page/*              the files that the browser loads
src/ssh-askpass.js          the ssh password helper; a running start keeps this path
src/start-screen/icons.ttf  the font of the icons; a running start reads it at this path
test/fixtures/kind-echo.js  a test-only kind, the smallest example
test/fixtures/kind-again.js a test-only brokered kind for the tests of a target that is connected again (see below)
```

```
npm test
```

- **The documents have tests there.** `npm test` checks `LOGIC.md`, the contents lists and the examples of the pages.

## Coverage

- **Rust has no coverage gate yet:** it needs a tool that is not installed.
- **Node: no dependencies to install.** `package.json` has none, and tests use only `node:test` and `node:assert/strict`.
- **Node: coverage must stay at 100%.** `npm test` runs `node --test` with Node's built-in coverage over `src/` and `bin/`, and it fails when line, branch or function coverage is below 100%. A change that adds code needs tests that reach it.
- **Finding missed lines.** Run the suite with the coverage report and read the "uncovered lines" column. Quote the globs so Node, not the shell, expands them:

  ```
  node --import ./test/guard.js --test --experimental-test-coverage --test-coverage-include='src/**' --test-coverage-include='bin/**' 'test/*.test.js'
  ```

- **Finding missed branches.** Branch gaps do not show up in that column. A file below 100% in "branch %" has an untested `if`, `?:`, `??` or `catch`, so read the code around its other lines. For a per-branch listing, add `--test-reporter=lcov --test-reporter-destination=coverage.lcov` and look for `BRDA` entries that end in `,0`.
- **Most tests call the code in the test's own process,** so the coverage counts. `start` and `main` take an optional last argument (a process-like object, and for `start` also the checkbox, the health probe and the close time limits), which the tests use to drive signals, streams and timers; the defaults are the real ones.
- **Only `bin/ksproxy.js` runs in a child process,** and its coverage reaches the report because those tests pass `NODE_V8_COVERAGE` through to the child.

## Stand-in programs

No test of `npm test` contacts a real server or cluster. `ssh` and `kubectl` are replaced through `KSPROXY_SSH` and `KSPROXY_KUBECTL` with the stubs in `test/fixtures/`. The service kinds have stand-ins too: `fake-psql.js`, `fake-mysql.js`, `fake-mongosh.js`, `fake-client.js`, `fake-kafka.js` and `fake-cqlsh.js` for the client programs, `fake-sqlish.js` for the choices of a kind on `sql-service.js`, `resp-server.js` for Redis, `mcp-server.js` for an MCP server, `self-signed.js` for the TLS tests, and `fake-security.js` and `fake-secret-tool.js` for the keychain programs of the store, through `KSPROXY_SECURITY` and `KSPROXY_SECRET_TOOL`, so that no test reaches a real keychain. The keychain stand-ins keep their items in the JSON file that `FAKE_KEYCHAIN_FILE` names and append each call's arguments and standard input to `FAKE_KEYCHAIN_LOG`, which is how a test shows that the key of the store is never an argument; `FAKE_KEYCHAIN_MODE=unreachable` makes them answer as a keychain that cannot be reached (`security` exits 36, `secret-tool` exits 1 with a message). The first four stubs are:

| Stub | What it does |
|---|---|
| `fake-ssh.js` | Creates and removes the control socket file and answers `-O check` and `-O exit`. It prints `ran <name> <command>` for an exec, and `fail` and `slow` commands give exit 3 and a 10 second wait. `KSPROXY_FAKE_SSH_CHECK_MS` delays each `-O check` answer, and `KSPROXY_FAKE_SSH_TRACE` appends `begin` and `end` to a file around it, which the health-check test uses to show that two checks never overlap. `KSPROXY_FAKE_SSH_CHECK_FAIL_ONCE` names a file: a `-O check` of the host written in it removes the file and fails once, with the socket left as it is. `KSPROXY_FAKE_SSH_MASTER_PROCESS=1` makes `-M` leave a process of its own for the shared connection, as `ssh -f` does: it runs until it is killed (or for 10 minutes at most, so that a failed test leaves nothing for good), its command line holds `ControlPath=SOCKET`, and the socket file holds its pid. When the socket file holds a pid, `-O check` also writes `Master running (pid=N)` on stderr, as ssh does, and `-O exit` sends that pid SIGTERM before it removes the file. `KSPROXY_FAKE_SSH_EXIT_HANG=1` makes `-O exit` never end by itself, as when the exit request does not get through on a very busy machine. Without these two settings the fake does what it always did. |
| `fake-kubectl.js` | Listens on the `--port` given to `proxy` and answers every request with `KSPROXY_FAKE_KUBECTL_STATUS` (default 200). The proxy of a start with the host option `screen` runs in a process group of its own, which the end of a test run does not reach, so it ends by itself after 10 minutes: a test that fails never leaves it behind for good. `KSPROXY_FAKE_KUBECTL_BROWSER` names a file: the proxy then starts a program in its group, as a login opens a browser, and adds its pid to that file. For any other call it prints its arguments as JSON. |
| `fake-ssh-nostay.js` | Opens a master without leaving a socket, so `-O check` fails. |
| `fake-ssh-flood.js` | Prints 300000 bytes. |

- **A brokered test kind that can be steered.** `test/fixtures/kind-again.js` gives `againKind(key)`, a brokered kind named after a key of at most 4 characters, built on `liveKind` of `kind-live.js`, and `againControl`, which a test sets and reads. A target has `tokenEnv`, `needs: true` (its open fails with `the token was refused` unless the token is `againControl.good`, `good-value` by default) and `review`. `againControl.slow` is a `Set` of target names: the next open of each name waits for `againControl.letOpen()` or for its signal (it records the name in `aborted` and fails with `stopped`). `againControl.holdCalls` makes a call wait for `letCalls()` or for its signal (the name goes to `cutCalls`), `holdProbes` makes a probe wait for `letProbes()`. A held probe or call waits once, until it is released, its signal fires or `againControl.waitMs` (20000) passed, so that a test that forgets to release leaves nothing running. `probe` is the answer of a probe, `up` by default. `opened`, `closed`, `probes` and `calls` hold `{ name, nonce }`, and `secretLengths` the length of each token a target got, never a value. `againControl.reset()` empties it all and lets every waiting open, call and probe go on.
- **A stand-in for the screen of `start --interactive`.** `screen-start.js` runs `start` inside its own process with a stand-in for the host option `screen`, and `test/kube-group.test.js` starts it in a process group of its own: a SIGINT to that group stands for a Ctrl-C at the terminal, and the proxy of its cluster must not get it. It says on stdout the pid of the proxy, `ready`, `sigint` and the exit code of `start`; `stop` on its stdin stops the start, and the argument `fail-at-up` makes the start fail as soon as its cluster is up.
- **A list of tools that changes.** `mcp-server.js` takes the option `toolsFile`, a file that holds a list of tool definitions (as `tools` does): each `tools/list` reads the list from that file again, so that a test rewrites the file while the server runs. It wins over `tools`.
- **No test touches your home folder.** Each test passes its own environment with `KSPROXY_CONFIG_DIR` and `KSPROXY_STATE_DIR` pointing into a fresh directory under `/tmp`. `test/guard.js` makes sure of it. It gives the process of every test file an empty home folder, and stand-ins for the keychain programs. A test file that uses one of them by mistake fails. `npm test` loads the guard with `--import ./test/guard.js`. Give that option too when you run one test file that imports neither `temp.js` nor `start-helpers.js`.
- **Who can change the inventory.** `inspectFiles` of `src/inventory/inventory-access.js` takes its file system and the user id as arguments, so `test/inventory-access.test.js` tests the owner, the mode, the sticky bit and the links with stand-ins (a test cannot change the owner of a real file), and a few tests use real files. `test/guard.js` sets the umask of every test process to 022, so that a machine with a umask of 002 does not make every test inventory group-writable and refused.
- **Real programs in temporary folders.** The local-target tests run real programs (`cat`, `ls`, `env` and small node scripts) in temporary folders.
- **The browser login on loopback only.** `mcp-server.js` also holds the servers of the browser login of a remote MCP server, each on `127.0.0.1` at a free port in the test's own process. `startHttpStandIn({ oauth: { authServer, accept, resourceMetadata, challenge } })` answers each request to `/mcp` without a bearer token that `accept(token)` takes with `401` (or `403` for `insufficient_scope`) and a `WWW-Authenticate: Bearer resource_metadata="..."` header, and serves its resource metadata, which names `authServer`. `startAuthStandIn(options)` is the authorization server: its metadata at the well-known place of its issuer (which may have a path), `/register`, `/authorize` (a `302` back to the redirect address with `code`, `state` and `iss`), `/token` (a code once, with its S256 proof; a refresh token once, with a new one at each renewal; `refuse` answers `invalid_grant`) and `/revoke`, with a `log` of every request and its form, and `issued()`, every token it gave, for the tests that look for a token where it must not be. Every request of these tests goes through `loopbackFetch`, which throws for any host but `127.0.0.1` and never follows a redirect, as its guard sees the first address only: a caller that asks for `redirect: 'manual'` gets the redirect itself, and any other request that gets one fails. So a test of the login never reaches another machine. `playUser(address, { change })` stands in for the browser: it asks the authorization address with `redirect: 'manual'`, reads its `Location` itself, lets the test change the address it is sent back to, and calls it, so that no test opens a browser. A test that runs `start` or `doctor` with an `oauth` target sets `connectors.fetch` of the `mcp` kind to `loopbackFetch` and gives `host.openBrowser` (`playUser`, or a stand-in that records the address), so that no test starts the real `open` or `xdg-open`; `test/mcp-oauth-start.test.js` holds these tests.

## End-to-end tests

The end-to-end tests run ksproxy against real programs and real servers, each in its own Docker container. They are not part of `npm test` or of its coverage, and they add no npm dependency.

```
scripts/e2e.sh
```

With the Rust program in place of `node bin/ksproxy.js`, after the static build of [Build](#build) (on arm64 with the `aarch64` target):

```
E2E_PROGRAM=rust/target/x86_64-unknown-linux-musl/release/ksproxy scripts/e2e.sh
```

- **What they cover.** The `ssh`, `postgres`, `mysql`, `sqlite`, `redis`, `mongodb`, `rabbitmq`, `http`, `elasticsearch`, `kafka`, `command`, `mcp` and `kubernetes` entries of the kind pages (listed in [EXAMPLES.md](EXAMPLES.md)) with their allowed and refused calls, sent through `ksproxy mcp` as an agent sends them; `jumps` to a server that only the first server reaches; a local MCP server through a pinned `npx`, and a remote one over https with a bearer token; `ksproxy expose`, called from a second container with the token, a wrong token and none; `ksproxy doctor`, and that neither `start` nor `doctor` leaves a process behind; the TLS of the `postgres` and `mysql` targets: each call uses TLS with the certificate checked against `caFile`, the server logs show TLS for every login of those targets, also the one of the `mysql` target on `prefer`, which gets `--ssl --skip-ssl-verify-server-cert`, and in a project of their own, targets that write `"tls": "verify"` without `caFile` are skipped by `start` and fail in `doctor` with the reason of [kinds/postgres.md](kinds/postgres.md), except a `require` target of psql, which works, and a target with neither `tls` nor `caFile` opens with `TLS prefer` and passes `doctor`; an answer past the output limit: a long seeded log on `web1` read with `tail` gives its total size, the cut marker and its last line, and a large `postgres` result says that psql was stopped at the limit, with the hint of the kind; and that no secret of the run appears in an answer, the audit log, the session folder or the terminal of `start`.
- **Headers and the scheme word.** `gf-wide` (`http`, on the Grafana stand-in) sends `Authorization: Token <value>` (`auth.scheme` with `tokenEnv`), two `secretHeaders` (`X-Team-Key`, `X-Org-Key`) and one plain `headers` entry (`X-Tenant`). The stand-in answers `GET /api/wide` with 200 only when all four are right, says what it saw (never a value), and logs the same facts. The tests show that it saw each of them right, that a server that sends the three values back gets them as `[hidden]`, that `list_targets` shows none, and that no other target sent these headers. `gateway-mcp` (a remote `mcp` target, no login) sends the key in `secretHeaders` as `X-Gateway-Key` and the plain header `X-Client-Name`; the front of the remote server (`e2e/setup/mcp-remote.js`) lets in a request with that key in place of the bearer token, drops it before it passes the request on, and logs one line per request (never a value) to `/httplog/mcp-requests.log`. The tests show that every request of `gateway-mcp` had the key and the plain header, came with the `Host` `mcp-remote:8443`, and was let in, that `everything-net` sent neither, and that the leak check looks for the four new values (the token, both keys and the gateway key) in every place it already covers.
- **Connection strings and user names from variables.** `shop-db-uri` and `pg-tunnel-uri` (`postgres`), `crm-db-uri` (`mysql`) and `cache-uri` (`redis`, over `rediss://`) take their whole connection string from a variable (`uriEnv`), and `shop-db-user` and `crm-db-user` take the user name from a variable (`userEnv`). Each answers a read, and `shop-db-uri`, `crm-db-uri` and `cache-uri` also refuse a call. The user name of `shop-db-user` is shown, not `[hidden]`, and `pg-tunnel-uri` reaches `inner-db` through the tunnel below. See [SECRETS.md](SECRETS.md#the-keys-of-each-kind).
- **Both forms of the inventory.** The inventory of group `b` has its kinds under `"targets"`, as `ksproxy init` writes them, and those of groups `a` and `c` have them at the top level (group `d` writes `"targets"` too), so that a run uses both.
- **The `credentials` object.** A project of its own, `creds`, in each group (`e2e/driver/credentials.js`): a k3s kubeconfig, an OpenSSH key and a Kafka client file from the store, from `bash` and from a `file`; a PostgreSQL user from `env` and its password from the store or `bash`; `doctor`, `validate`, and a `start` killed with `kill -9`, then a new one.
- **Cassandra.** Group `a` has `cassandra:5.0` with password login and TLS beside plain connections, and `cqlsh` of Apache Cassandra from PyPI in the runner: a read, the refusals of a write and of a command of `cqlsh`, a write that the server refuses for the login and one that it takes, a plain target without `keyspace`, `require`, and `verify` with `caFile`. A project of its own, `cass`, shows that a wrong CA and a wrong host name are refused by `doctor` and `start`, and reads through a `tunnel` with `verify` (`e2e/driver/cassandra.js`).
- **Oracle.** In group `d`, Oracle Database Free with `sqlplus` of Oracle Instant Client, which the runner image downloads from Oracle's site, with `libaio1` of Debian. A login, a read, a refused write, a statement over the byte limit refused, and TLS through ksproxy against a TCPS listener: `verify` with the CA of the run, `require`, and a wrong CA and a wrong host name that `doctor` refuses. The `credentials` object has no project in this group.
- **Service tunnels.** One `postgres`, `mysql`, `mongodb` and `redis` target each has a `tunnel` through `web1` with one jump to `app1`, and a second `postgres` one, `pg-tunnel-uri`, takes its connection string from a variable. `app1` is the only server that allows TCP forwarding; `web1` keeps `AllowTcpForwarding no` and only runs the jump. A second PostgreSQL (`inner-db`) and a second MongoDB (`inner-mongo`), with the same seed as `db` and `mongo`, are on the inner network only, which the runner is not on, and MariaDB and Redis are on it too. The tests show that the runner cannot connect to `inner-db` or `inner-mongo` directly; that a read goes through each tunnelled target, the `postgres` one over TLS checked against `caFile` and the real name, the `redis` one over TLS checked against the name `cache`; that the logs of PostgreSQL, MongoDB and MariaDB show each connection coming from the address of `app1`; that the MariaDB client uses TLS on `prefer` through the tunnel, as the client and the server log both see it; that `start` holds one shared connection to `web1` and one loopback port per target with a client program; that `doctor` passes for them; and that Ctrl-C leaves no ssh process and no loopback port. In a project of their own, the `target_opening` entries of the audit log end with `through web1, then 1 jump` (or `through web1` without jumps), and the terminal shows none of the route; no line speaks of a certificate that a client does not check, and three routes that cannot work are SKIPPED with `the route failed: ...`: two without jumps through `web1`, which forbids forwarding, and one with a key that `app1` does not accept. The leak check also looks for the jump of the tunnels and its key path.
- **The http kinds through a tunnel.** In group `a`, `gf-tunnel` (the Grafana stand-in over https), `gf-plain` (the same stand-in in plain http on port 80) and `mq-tunnel` (RabbitMQ), and in group `b`, `es-tunnel` (Elasticsearch), each through `web1` with one jump to `app1`; `grafana`, `mq` and `es` are also on the inner network, and `web1` and `app1` also run in group `b`. The tests show a read and a refused call through each, the refusal saying nothing of the route; that the Grafana stand-in, whose log records the client's address, the `Host` header and the port, saw each request come from `app1` with the `Host` `grafana`, and the check of `gf-plain` at `start` come as `OPTIONS *` with no credential; that the access log of RabbitMQ and the request log of Elasticsearch show the requests of the tunnelled targets coming from `app1`; that these kinds open no loopback port (the count stays 4 in group `a`, and 0 in group `b`); that `doctor` passes for each, and that without the CA of the run `gf-tunnel` and `es-tunnel` fail it; that the `target_opening` entries of the audit log end with `through web1, then 1 jump` and no line about the servers on the route is there; and that `gf-alias`, which names the stand-in `dashboards`, a name its certificate does not hold, is SKIPPED with `ERR_TLS_CERT_ALTNAME_INVALID`.
- **Keys limited on the servers.** The two `authorized_keys` lines of [TUNNELS.md](TUNNELS.md#keys-limited-on-the-servers), on the sshd of `web1`, each named by a `Host` of its own in the runner's ssh configuration, which the driver adds before `start`. Without jumps, `web1-fwd` is a login `fwd`, the only one that may forward on `web1` (a `Match User` block), whose key has `restrict,port-forwarding,permitopen="grafana:443",command="/bin/false"`: `gf-fwd` reads through it, from `web1`'s address; `gf-fwd80`, which names port 80, is SKIPPED with `the route failed: Stdio forwarding request failed: Session open refused by peer`; and `ssh web1-fwd echo ...` ends with code 1 and prints nothing. With jumps, `web1-jmp` is a second key of `ops` with `restrict,command="..."`, the exact jump text that ksproxy sends for `gf-forced`, which the test also checks: `gf-forced` reads through it, and the danger that the page names is real: `gf-badjump`, whose jump names a key that `app1` does not accept, opens and reads all the same, from `app1`, and `mq-forced`, a rabbitmq target that names `mq`, reaches the stand-in instead and is SKIPPED with `the service did not answer through the tunnel: could not connect: the server's certificate is for another host name`, as the certificate is not valid for `mq`.
- **Saved ssh passwords.** In group `a`, `web1-pw` is a login `pwuser` on `web1` that has a password and no key, and `app1-pw` the login `pwuser` of `app1` (another password) reached by `ProxyJump=jumper@web1`, where `jumper` is a login of `web1` with the key of the runner that may forward a stream to `app1:22` and nothing else. Only these logins may use a password (`Match User`), and only the password method is on for them. The passwords are made by `e2e/setup/secrets.sh`, and `start` gets them from `WEB1_PASSWORD` and `APP1_PASSWORD`. The tests show a read on each, the refusals as for any ssh target, and that `list_targets` names no login, jump or variable (the descriptions of these targets name none either). In a project of its own, a login with a wrong value (`WEB1_WRONG_PASSWORD`, a value that no server holds) is `SKIPPED` with `ssh exited with code 255 after it got WEB1_WRONG_PASSWORD; if the server refused it, replace it`, the way out names the variable, and a login with the right value opens beside it. A third login, `web1-key-nopw`, has the key of the runner as `identityFile` and a `passwordEnv` that no source holds (`WEB1_UNSET_PASSWORD`): `start`, with no terminal, opens it with the key alone, and its `ssh` runs with `BatchMode=yes`. Last, the three values are searched for in the state and the logs of ksproxy, its configuration, the temporary folder, the ssh folder of the runner, every command line, and the environment of every `ssh`. The file `e2e/driver/ssh-password.js` holds this part, and `test/e2e-inventory.test.js` checks without Docker that these inventories load with the real validator.
- **SQLite.** In group `a`, with the `sqlite3` client of Debian on the runner and on `app1`; the output shows the version that `sqlite3 --version` gives on each, which must be 3.37 or later. `shop-file` and `notes-file`, the examples, read files on the runner that the driver makes before `start`, in `/srv/shop` and `/srv/notes`, folders of the runner image that belong to the user that runs `start`. `shop-wide` reads the file of `shop-file` with a rule that allows `pragma incremental_vacuum`. `sq-tunnel` reads a file on `app1` through `web1` and one jump ("A client on a server" in [TUNNELS.md](TUNNELS.md#a-client-on-a-server)): `app1` makes that file at each start, with 40 orders where the file of the runner has 60, owned by the login that the route ends with and read-only for it, and `web1` has no such file. The tests show a read on each target; a write refused on the read-only targets, on the runner and on the server; a write allowed on `notes-file`, and a `delete` that no rule allows refused; that `-readonly` alone stops the write of `pragma incremental_vacuum` on `shop-wide` (`attempt to write a readonly database`), and that its file keeps its bytes and its free pages; that `.shell`, `.trace FILE`, `ATTACH`, `VACUUM INTO` and `readfile()` are refused on `sq-tunnel`, whose rule `select ...` matches `readfile()`, each with its text and its short text in the audit log, and that none of them leaves a file in `/tmp` or the home folder of that login on `app1`; that a run past its time limit answers `timed out after 2s` with no standard error, and that the target answers again after it; that the `target_opening` entry of `sq-tunnel` in the audit log ends with `through web1, then 1 jump` and that no WARN line follows; that `list_targets` and every answer of `sq-tunnel` say nothing of the route; that the file on `app1` is unchanged after the calls; and that `doctor` passes for every `sqlite` target. `sqlite3` keeps no log of what it runs, so the driver looks at the files instead: on the runner directly, and on `app1` over its own ssh to `web1` and the jump that `web1` holds for `app1`.
- **Kubernetes.** The kubectl gate refuses `exec`, `port-forward`, `cp`, secrets, `create token`, `--kubeconfig`, `--context` and `--token`, and a scale outside 1 to 5. `rollout restart` makes a new pod, `scale` gives 3 ready pods and then 1 again, and `top pods` shows the usage that metrics-server measured. `kubectl proxy` itself refuses the paths for secrets, pod exec, attach and port-forward, and service account tokens, as [kinds/kubernetes.md](kinds/kubernetes.md#the-kubernetes-command-gate) says.
- **A refused call never reaches the server.** PostgreSQL and MariaDB log every statement, MongoDB every operation, the RabbitMQ management API, the http API and Elasticsearch every request, and the Kafka broker every decision of its authorizer, so the tests show that each allowed call is in the server's log and no refused one is. For Redis, the command statistics of the server show the same. For `command`, a stand-in `gh` records each run, so the tests show that an allowed call runs it with the token of its target and that a refused call never starts it. For `sqlite`, which has no database server and no log, the files show it: no refused statement leaves a file on `app1`, and no read-only file changes. The Kubernetes API server writes an audit log of every request of the two identities of the examples, with its body, and of every request without a valid identity.
- **The account is the boundary.** Where a rule allows more than the account may do, the server refuses: a read-only transaction stops a function that writes in PostgreSQL and in MariaDB, the Redis ACL of a user stops a key that the rule `GET *` lets through, the API key of `es-logs` stops a search of `products` and of `.security`, the Kafka ACLs of `kafka-ops` stop `groups --describe --group search`, and the role `view` of `lab`, bound in the namespace `shop` only, stops `get pods -n kube-system` (403).
- **The servers.** PostgreSQL 17 with `psql` 17 and MariaDB 11.4 with `mariadb-client` 10.11 of Debian 12, both over TLS with a certificate of the CA of the run, one MariaDB target through the program `mysql` (which is the MariaDB client there) and two through `mariadb`; Redis 7 over TLS with an ACL user per target; MongoDB 7 with `mongosh` copied from its image; RabbitMQ 3.10.5 with its management API over https, an old version but the one at hand; a small stand-in for the Grafana API in plain Node over https, since the `http` kind needs https for any host but the machine itself; Elasticsearch 8.19, one node with security on and https, with an API key that it makes at each run; and Kafka 4.4 in KRaft mode, one node, with SASL PLAIN over TLS and ACLs, and the Kafka clients of its image on Java 17 of Debian. One node holds one copy of a partition, so `kafka-ops` has one more rule than the example, with `--replication-factor 1`. `sqlite3` of Debian runs on the runner and on the ssh servers `web1` and `app1`.
- **The cluster.** k3s 1.37, one server node with `coredns` and `metrics-server` but without `traefik`, `servicelb` or `local-storage`. The namespace `shop` holds the deployment `web` (`redis:7-alpine`) and a ServiceAccount for each example: `lab-viewer` with the role `view` in `shop`, and `lab-deployer` with `view` and a role that may only patch the deployment `web` and its scale. Each gets a token at each run, in a kubeconfig with the CA of the cluster, which the driver puts in `~/.kube` of the runner as the examples name it; the admin's kubeconfig never leaves the k3s container. The runner's `kubectl` is the program of the same k3s, which runs as `kubectl` when it is called by that name.
- **Five groups.** All the servers at once need more memory than a small Docker machine has, so they run in five groups, compose profiles that `scripts/e2e.sh` runs one after the other, each from a clean state: `a` with `ssh`, `postgres`, `mysql`, `cassandra`, `sqlite`, `redis`, `mongodb`, `rabbitmq`, `http`, `mcp` and `expose`, `b` with `elasticsearch`, `kafka` and `command`, `c` with `kubernetes`, `d` with `oracle`, and `m` with `mssql` (below). Each group has its own session, `doctor` and leak check.
- **Group `m`** is the `mssql` kind: two SQL Server 2022 containers (2 GB of memory each), Microsoft's `sqlcmd` 1.11.0 (pinned by its sha256) and its own driver, `e2e/driver/mssql.js`. It also runs `test/mssql-server.test.js`. `E2E_GROUPS=m scripts/e2e.sh` runs it alone. Its downloads, at build: the image `mcr.microsoft.com/mssql/server:2022-latest` (Microsoft's licence) and `sqlcmd` from the releases of `microsoft/go-sqlcmd`.
- **One privileged container.** k3s runs containerd, the kubelet and kube-proxy, which mount file systems, make cgroups and network namespaces for the pods and write iptables rules, so its container is `privileged`. No other container has extra rights. Its network is internal like the others, and it holds no kernel modules, so it loads none into the Docker machine. GitHub's runners allow privileged containers.
- **No image is pulled during the run.** `scripts/e2e.sh` saves the images that k3s runs, its system images and `redis:7-alpine`, to a file in the build context of the k3s image, and k3s imports the file into its own image store when it starts. `web` has `imagePullPolicy: Never`, and its events show that the image was already on the node.
- **How a run goes.** `scripts/e2e.sh` saves the images that k3s runs, builds the images of `e2e/compose.yaml`, then for each group starts its containers with `docker compose up --wait`, runs the driver (`e2e/driver/main.js`, plain Node) in the runner container, and removes the containers, networks and volumes of the compose project `ksproxy-e2e`. It prints one line per check and exits with 1 when one fails; the logs of that group, the servers' logs included, are then in `e2e/logs/GROUP/`. Once the images are built, a run takes 2 to 3 minutes: about 25 to 45 seconds for group `a` (a rough figure: the `sqlite` checks, not measured yet, are expected to add 10 to 15 seconds), 1 to 1.5 minutes for group `b`, where Elasticsearch takes about 30 seconds to start, and about 50 seconds for group `c`, where k3s takes about 40 seconds to start and to measure the usage of its pods.
- **What they need.** Docker with the compose plugin, the images `node:24` and `node:24-bookworm` (the runner's, Debian 12, named so that its MariaDB client stays 10.11, which does not accept a certificate it cannot check when the password is right, as 11.4 and later do; the checks of `verify` without `caFile` rely on it), and about 2 GB of memory: each group needs up to about 2 GB, the sum of the peaks of its containers (group `a` was measured before the service tunnels; `inner-db` and `inner-mongo` add two containers with limits of 256 MB and 512 MB, which are expected to use about 300 MB together, not yet measured; the http kinds through a tunnel add no container to group `a`, and add `web1` and `app1`, with limits of 128 MB each, to group `b`); group `c` needs about 1 GB: k3s uses about 500 MB and its file cache fills the rest of its limit of 1 GB, and the runner uses up to about 230 MB. Each container also has a memory limit.
- **Downloads happen only at build:** the images `postgres:17-bookworm`, `mariadb:11.4`, `redis:7-alpine`, `mongo:7`, `rabbitmq:3.10.5-management`, `elasticsearch:8.19.25` and `apache/kafka:4.4.0`, `openssh-server`, `mariadb-client`, `sqlite3` and `openjdk-17-jre-headless` from Debian, `postgresql-client-17` from apt.postgresql.org, `@modelcontextprotocol/server-everything` with its dependencies, and `rancher/k3s:v1.37.2-k3s1` (85 MB). `scripts/e2e.sh` pulls the system images that this k3s names when Docker does not have them: `rancher/mirrored-pause:3.10.2`, `rancher/mirrored-coredns-coredns:1.14.7` and `rancher/mirrored-metrics-server:v0.9.0` (43 MB together). A new version of k3s may name other images: update the list in `scripts/e2e.sh` with it. The networks of the containers are internal, so nothing reaches the internet during the run, and no port is published to the host.
- **No real credential.** Every key, password, certificate and token is made for each run and removed with the volumes. The tokens of the ServiceAccounts are made by the cluster, and the leak check looks for them too, also in the audit log of the API server.
- **Behind a proxy that replaces TLS certificates,** set `NODE_EXTRA_CA_CERTS` to its CA file, as for Node. The build uses it for the npm download only, and no image keeps it. Such a proxy can break the download links of docker.elastic.co, so the Elasticsearch image is the copy on Docker Hub (the Docker Official Image).
- **Check counts.** The service tunnels add 42 checks to group `a`: 25 in its session (the tunnels scenario and the check after Ctrl-C) and 17 for the project of their own (with its leak check). The http kinds through a tunnel and the keys limited on the servers add 46 more to group `a` and 12 to group `b`. The `sqlite` kind adds 33 to group `a`. The connection strings and user names from variables, `pg-tunnel-uri` among them, add 15 more to group `a`. The wide http and mcp targets add 20 more to group `a`: 9 for `gf-wide` and 11 for `gateway-mcp`. They add none to group `c`. The saved ssh passwords (web1-pw, app1-pw, the wrong password, the key alone with no value and the search for the values) add 21 more to group `a`. The web page (`start --view`, 10 checks, with its leak check of the hosts, addresses, ports and users) adds 10 to group `b`. The permissions of the inventory (below) add 5 to every group. With the project `creds`, a whole run has 412, 155 and 140 checks.
- **Inventory permissions.** In every group the terminal of the session must say nothing of an inventory that the owner can change (the runner owns its inventory). Once the session has stopped, `e2e/driver/permissions.js` makes the config folder writable by others and shows that `start --all` and `doctor` refuse it, name the folder and `chmod o-w`, give 1 and open nothing; three checks and the leak check of its output.
- **The web page.** Group `b` has one `start --view` scenario (10 checks, `e2e/driver/web.js`): the page needs its key (401 without it or with a wrong one, 403 for a wrong `Host`), a call through `ksproxy mcp` comes as a log line, nothing the page sends holds a secret of the run or a host of the inventory, and after Ctrl-C no page process is left.
- **On GitHub,** the workflow `e2e` runs `scripts/e2e.sh` when you start it by hand. Its input `rust` runs it with the Rust program.

## Writing the docs

1. One idea per sentence, 20 words or fewer, in the reader's words ("you", "the agent"). No release notes in docs: they live in CHANGELOG.md.
2. Open every page with one line of what it is for, then the `**Contents**` list (a test keeps it true).
3. Bullets for facts, each starting with a bold lead of one to four words. Numbered steps for anything done in order, one action per step, the command in a code block.
4. Safety and must-know points go in GitHub alerts: `> [!IMPORTANT]` (must know), `> [!WARNING]` (can cause harm or open a hole), `> [!TIP]` (a shortcut), `> [!NOTE]` (a side fact). A safety fact is never only in prose, and never inside a collapsed block.
5. Tables for options: fields, tokens, messages. One row, one thing.
6. Every section has at least one copy-paste example, with example names only: web1, db1, shop, 192.0.2.x, example.com.
7. Every JSON example passes the real inventory validator, and every `ksproxy check` line shows the output the code gives. A test or a script runs them; nobody guesses.
8. One fact, one home. The page that owns a fact states it; other pages link to it. No paraphrased copies.
9. Exact texts (error, warning, refusal) in code format, so people can search for them.
10. Same sections, same order on every kind page: In short, Set it up, The fields, how a call arrives, the parts of this kind, Block rules, Examples.
11. Examples: `**Read-only:**`, `**Read and write:**`, then `**Another example:**`, each with Can do, Allowed, Refused and Safety lines (a test reads them).
12. Shorter never means weaker. Never drop a number, a limit, or a sentence with "never", "only", "must", "refused". Move it to the page that owns it and link.
13. Rare cases and exact message texts go last in their section, in a collapsed `<details>` block (blank line before `<details>` and after `<summary>`; never inside a list item), word for word. Aim for about half or less of the old words visible by default.
14. Name things as the reader sees them, not as the code does. One word for one thing ("target", "rule", "call").
15. Check before you commit: the doc tests, a validator on every JSON block, and a fact-check of old against new.
