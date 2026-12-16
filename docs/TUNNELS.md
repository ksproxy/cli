# A service behind a server: exact rules and limits

The README has the short version. This page lists every rule and every limit of `tunnel` on a service target.

A database or a cache often listens only on an internal address that this machine cannot reach, but a server of yours can. By hand you run `ssh -L` in another terminal, or connect to a first server and then to a second one, and point your client at the local end. `tunnel` makes ksproxy do that for the target, inside `ksproxy start`. You write the target as if this machine could reach the service, and `tunnel` says how:

```json
{
  "name": "orders",
  "uriEnv": "ORDERS_MONGO_URI",
  "database": "shop",
  "tunnel": { "host": "bastion1" },
  "allow": ["find orders"]
}
```

With a key that is stored on the first server, add the ssh command that uses it:

```json
{
  "name": "orders",
  "uriEnv": "ORDERS_MONGO_URI",
  "database": "shop",
  "tunnel": {
    "host": "bastion1",
    "jumps": ["ssh -i .ssh/app_key opsuser@192.0.2.10"]
  },
  "allow": ["find orders"]
}
```

**Contents**

- [How a tunnel must be written](#how-a-tunnel-must-be-written)
- [What is sent](#what-is-sent)
- [The order at start and in doctor](#the-order-at-start-and-in-doctor)
- [Ports](#ports)
- [What each kind does](#what-each-kind-does)
- [A client on a server](#a-client-on-a-server)
- [What each server needs](#what-each-server-needs)
- [Keys limited on the servers](#keys-limited-on-the-servers)
- [Who can read the traffic](#who-can-read-the-traffic)
- [When the shared connection drops](#when-the-shared-connection-drops)
- [Limits](#limits)

## How a tunnel must be written

| Field | Detail |
|---|---|
| `tunnel` | An optional object on a `postgres`, `mysql`, `redis`, `mongodb`, `http`, `elasticsearch`, `rabbitmq` or `sqlite` target. Unknown keys are an error. |
| `host` | Required. The first server, written as the `host` of an ssh target: a name from your ssh configuration, or a login and an address such as `deploy@192.0.2.10`. |
| `jumps` | Optional. 0 to 5 ssh commands, in order, with the rules of the `jumps` of an ssh target (see [JUMPS.md](JUMPS.md#how-a-jump-must-be-written)). A `~` is refused: a path without a leading `/` starts in the home folder of that login on the server before the jump. |
| `identityFile` | Optional. The private key for the connection to `host`, with the rules of `identityFile` of an ssh target (see [Your own key and ssh settings](kinds/ssh.md#your-own-key-and-ssh-settings)). The jumps do not use it: a jump names its own key with `-i`. |
| `options` | Optional. 1 to 16 ssh settings `Key=Value` for the connection to `host`, with the rules of `options` of an ssh target (see [ssh](kinds/ssh.md#the-fields)), such as `["Port=2222", "StrictHostKeyChecking=accept-new"]`. |

The targets behind one `host` share one connection, so in one inventory every target with the same `tunnel.host` must give the same `identityFile` (the same file after `~/` is expanded) and the same `options` (the same settings in the same order), or all must leave both out. Otherwise the inventory is refused with `KIND "NAME": tunnel: every target behind HOST must give the same identityFile and options, or none (they share one connection)`. So two servers on one address with different ports need two names in your ssh configuration, each with its own `Port`, used as two different `tunnel.host` values. ssh targets and Kubernetes tunnels have a connection of their own and are not part of this rule.

Rules of the target itself do not change. The service address is the one the target already has: the `host` and `port` of a postgres, mysql or redis target, the one host of a mongodb connection string, and the host and port of the URL of an http, elasticsearch or rabbitmq target (`baseUrl` or `url`), with 80 for `http` and 443 for `https` when the URL names no port. No port is written in the `tunnel`.

An IPv6 service address is allowed only without `jumps`: in a nested command its brackets would be shell characters.

On a `sqlite` target the route does not lead to a service: the client runs on the last server (see "A client on a server"). The `tunnel` of a `kubernetes` target is another field with the same name (`host`, `localPort` and `remote`). It is not changed.

## What is sent

The first server is opened once with ssh, as for an ssh target. For each connection to the service, ksproxy then runs one more `ssh` that uses only that shared connection. `-F /dev/null`, `HostName=ksproxy.invalid`, `ProxyCommand=/usr/bin/false`, `IdentityAgent=none`, `IdentityFile=/dev/null` and the options that turn off every login method keep that ssh from reading your ssh configuration, loading a key, asking for a password or opening a connection of its own. The first part of each command below is that isolation. `SOCKET` is the shared connection's socket, in ksproxy's socket folder.

Without jumps, the first server connects to the service (`-W` is a plain byte stream):

```text
ssh -F /dev/null -o ControlPath=SOCKET -o ControlMaster=no -o HostName=ksproxy.invalid -o ProxyCommand=/usr/bin/false -o BatchMode=yes -o UserKnownHostsFile=/dev/null -o IdentityAgent=none -o IdentitiesOnly=yes -o IdentityFile=/dev/null -o PubkeyAuthentication=no -o PasswordAuthentication=no -o KbdInteractiveAuthentication=no -W 10.0.0.5:27017 -- ksproxy-tunnel
```

With one jump `ssh -i .ssh/app_key opsuser@192.0.2.10`, the first server runs the jump, and `-W` goes before the last server:

```text
ssh -F /dev/null -o ControlPath=SOCKET -o ControlMaster=no -o HostName=ksproxy.invalid -o ProxyCommand=/usr/bin/false -o BatchMode=yes -o UserKnownHostsFile=/dev/null -o IdentityAgent=none -o IdentitiesOnly=yes -o IdentityFile=/dev/null -o PubkeyAuthentication=no -o PasswordAuthentication=no -o KbdInteractiveAuthentication=no -T -e none -- ksproxy-tunnel 'ssh -T -e none -o BatchMode=yes -i .ssh/app_key -o ConnectTimeout=10 -W 10.0.0.5:27017 opsuser@192.0.2.10'
```

With two jumps, `ssh -i .ssh/key1 user1@192.0.2.10` and `ssh -i .ssh/key2 user2@192.0.2.20`, each jump is nested after the `--` of the one before it:

```text
ssh -F /dev/null -o ControlPath=SOCKET -o ControlMaster=no -o HostName=ksproxy.invalid -o ProxyCommand=/usr/bin/false -o BatchMode=yes -o UserKnownHostsFile=/dev/null -o IdentityAgent=none -o IdentitiesOnly=yes -o IdentityFile=/dev/null -o PubkeyAuthentication=no -o PasswordAuthentication=no -o KbdInteractiveAuthentication=no -T -e none -- ksproxy-tunnel 'ssh -T -e none -o BatchMode=yes -i .ssh/key1 -o ConnectTimeout=10 user1@192.0.2.10 -- ssh -T -e none -o BatchMode=yes -i .ssh/key2 -o ConnectTimeout=10 -W 10.0.0.5:27017 user2@192.0.2.20'
```

The jump words are your text, with `-T`, `-e none`, `-o BatchMode=yes`, `-o ConnectTimeout=10` added as for the `jumps` of an ssh target. Since this release an ssh target's jumps also get `-e none`. The service address after `-W` is built by ksproxy from the target and checked again: a name or an IPv4 address and a port, or `[IPv6]:port` without jumps. Nothing the agent writes is ever part of these commands.

## The order at start and in doctor

1. **The inventory is read.** The route is checked: the grammar of `host` and `jumps`, and what the kind refuses without a secret (a mysql target with `"tls": "verify"`). A broken route is an inventory error. A `tunnel` on a kind that cannot use one is `this kind cannot use a tunnel`.
2. **The first servers, one at a time, before the first target that has a route.** Each different `host` of this start is opened once, and every target that names it shares that connection, so a password is asked once per server. ssh targets and kubernetes tunnels keep their own connections. When a first server cannot be opened, every target behind it is `SKIPPED` with ssh's failure, usually `ssh exited with code N`; what ssh printed is in your terminal. In `ksproxy doctor` the line is `FAIL`, and it names the first server.
3. **Then each target:** its service address (`tunnelTo`); for postgres, mysql and mongodb the loopback port; then a trial, which is the kind's own fixed read-only check (`select 1`, `PING`, `ping`; for the http kinds see below) run once through the tunnel; then the kind's own `open`. The trial is given 10 seconds for the first server and for each jump, and 10 seconds more. For an `http` target the check is `OPTIONS *` on plain http (a request with no path and no credential; any reply that starts with `HTTP/` is an answer) and only the TLS handshake on https, with the certificate checked against the real host. An `elasticsearch` target sends `GET /_cluster/health` and a `rabbitmq` target `GET /api/whoami`, the fixed request of its `ksproxy doctor` check, with its credential, through the tunnel. The entry `target_opening` of the audit log ends with `, through bastion1` or `, through bastion1, then 1 jump`. The terminal of `start` shows the `OPENING` row of such a target at once, when its own open begins (after the first server is open), with its description and never the route.
4. **A target that fails is `SKIPPED`** (`FAIL` in `doctor`) with one of these reasons:
   - `ssh exited with code N`, or another failure of that ssh (`the connection did not stay open`): the first server could not be opened. With `identityFile`, `identity file not found: PATH` or `identity file is not a regular file: PATH`: the key file is missing, and ssh did not run.
   - `the route failed: ...`: the trial ended with an ssh error, for example a wrong jump key, a refused jump or a server that forbids forwarding. What follows is ssh's own text, on one line, at most 300 characters, or ksproxy's own reason when no connection could be made (`the shared connection is not open`, or a limit of connections with jumps), or when the trial failed with no word from ssh and the shared connection no longer answers its check (`the shared connection to bastion1 does not answer`).
   - `the service did not answer through the tunnel: ...`: the route worked but the service gave no answer, or the check failed. A `sqlite` target reaches no service: its reason is the text of the failed check as it is (see "A client on a server").
   - for postgres and mysql with `"tls": "verify"` or `"require"`, the reason that the target gets without a tunnel when TLS fails, such as `the server does not offer TLS`, with the same way out on a line of its own just before it, never cut to the width of the terminal (see "TLS" under [postgres](kinds/postgres.md)). The way out names the target's fields and host name, never the route or the loopback port. A route that failed in the same trial is still `the route failed: ...`.
   - `the loopback port could not be opened: ...`.
   - `the address of the service could not be found`, `the service address must be host:port or [IPv6]:port`, or `an IPv6 service address cannot be used with jumps`: the target gives no address that a tunnel can use.
   - the refusal of the kind, such as the ones under "What each kind does".
5. **While running,** the health check asks the shared connection first. See "When the shared connection drops".
6. **At Ctrl-C,** each target's kind is closed, then its loopback port and its ssh children, then every shared connection. `ksproxy doctor` closes the same things before it removes its temporary folder.

A first server is shared inside one `start`, or inside one project of one `doctor` run. `ksproxy doctor` skips a project that has a live session, as before. `ksproxy check` opens nothing and does not try a route.

## Ports

- **No port is written in the inventory.** For postgres, mysql and mongodb the client is a program, so `start` listens on `127.0.0.1` with a port that the system chooses in that one step. Only the number `127.0.0.1` is given to a client, never `localhost`.
- **`redis`, `http`, `elasticsearch` and `rabbitmq` use no port.** ksproxy's own code makes the connection and uses the ssh stream as its socket.
- The loopback port accepts a connection only while an open, a check or a call of that target is running. A connection is closed when the ones that were running when it was made have ended, also when later calls still run. The port itself is closed after the calls of that target have ended.
- The agent decides how long the port accepts: one call can run up to 600 seconds (and a second more before it is given up), and calls can overlap.
- ksproxy writes the port to no file of the session: not `session.json`, not `AGENT.md`. A client program's own error text can name it. In a call that text is part of the answer to the agent, and the output of a call is never logged. When the trial at `start` fails, that text is in the `SKIPPED` line, in your terminal and in the log; the port is closed by then.
- These ports are not in the list of ports that ksproxy checks across inventory files. The kubernetes `proxyPort` and `tunnel.localPort` are unchanged.
- After a kill with SIGKILL the port is gone with the process, and the ssh children end when their streams close. The next `ksproxy start` closes the shared connection that was left behind.

## What each kind does

| Kind | Through a tunnel |
|---|---|
| `postgres` | `psql` gets `PGHOSTADDR=127.0.0.1` and the loopback port. `--host` is still the real name, so `"tls": "verify"` still checks the certificate against that name. With `uriEnv`, the real name and the port are those of the string. |
| `mysql` | The client gets `--host=127.0.0.1 --port=PORT --protocol=TCP`. Both clients check the certificate's name against the address they connect to, so `"tls": "verify"` is refused in the inventory, and so is a `caFile`, which makes `verify` the default. Leave `tls` out (`prefer`) or write `"tls": "require"` where your client supports it. With `uriEnv`, the host and the port are those of the string. |
| `redis` | The ssh stream is the socket. With `tls`, the handshake runs over that stream and the certificate is still checked against the real host. With `uriEnv`, the real host and port are those of the string, and `rediss://` works (the entry still needs `"tls": true`). |
| `mongodb` | The host of the connection string is replaced as text by `127.0.0.1:PORT`. Any `directConnection` option is replaced by `directConnection=true`, empty options are dropped, and a `/` is added when the string has no path. When the string has no `serverSelectionTimeoutMS` option (any spelling of the name), `serverSelectionTimeoutMS=30000` is added, the driver's own wait of 30 seconds for the server: otherwise `mongosh` would wait only 2 seconds for an address on this machine, too short for a route with jumps. A value you write is kept. The rest is kept as written. |
| `http`, `elasticsearch`, `rabbitmq` | The ssh stream is the socket of each request, one stream and one connection for each call. No port is opened. The `Host` header is the real host of the URL. With `https`, the TLS handshake runs over the stream and the certificate is checked against the real host, as without a tunnel. Plain `http` is allowed and gets the WARN line of "Who can read the traffic". A proxy of the environment (`NODE_USE_ENV_PROXY`) is never used for a tunnelled request. |
| `sqlite` | Another way: no service is reached. `sqlite3` runs on the last server, and the statement goes to it on standard input. Read-only only. See "A client on a server". |
| `kafka`, `command`, `mcp` | Not supported. Kafka brokers tell clients their own addresses. A `tunnel` on them is `this kind cannot use a tunnel`. |

A `postgres`, `mysql` or `redis` target with `uriEnv` is written as one without a tunnel: the string names the service as this machine would reach it, and `tunnel` says how to get there. The string is read when the target opens, so the host and port of the route are known only then. A string that cannot be read, or that asks for more TLS than the entry gives, skips the target before any tunnel is made, with the texts of the kind's page. A string that asks for a checked certificate (`sslmode=verify-full`, `ssl-mode=VERIFY_IDENTITY`) skips a `mysql` target with a tunnel with `a checked certificate is not possible through a tunnel; name "tls": "require" or "prefer" to accept less`, as a written `"tls": "verify"` is refused there. On `mysql` the host `localhost` in a string is kept through a tunnel (without one it is refused, since the client would use the local socket): the client connects to the tunnel over TCP, and the route goes to `localhost` as the last server of the route sees it. At a reconnect the string is read again and may name another server; the route then goes to it, and `ksproxy reconnect` says `now connects to another server (SHOP_DB_URI changed)`.

A mongodb target through a tunnel is refused when it opens (`SKIPPED`), with a reason, when its connection string has: `mongodb+srv`, no host, several hosts, a socket or percent-encoded host, any TLS option (a name that starts with `tls` or `ssl`), `loadBalanced`, a proxy option (a name that starts with `proxy`), an `@` that is not percent-encoded other than the one before the host, or a `/` in the user information that is not percent-encoded. An IPv6 host is refused with jumps. These are checked when the target opens because the connection string is a secret that the inventory does not hold.

## A client on a server

Most kinds reach a service through a route. A `sqlite` target does the opposite: its database file is on the last server of the route, so ksproxy runs the client `sqlite3` there. The route only carries the run. The field is the same, `"tunnel": { "host": "bastion1", "jumps": [...] }`, with the same grammar, the same shared connection per first server and the same rule that a dropped connection stays down until a reconnect of one of its targets or a new `ksproxy start` opens it again. This kind is the only one that works this way; no `command` or other client runs on a server.

```json
{
  "name": "shop-file",
  "file": "/srv/shop/data.db",
  "tunnel": { "host": "web1" },
  "description": "shop data on web1, read only",
  "allow": ["select count(\\*) from orders"]
}
```

**What runs where.**

| Where | What runs |
|---|---|
| This machine | `ksproxy start` and one `ssh` for each call. It reads nothing of the file. |
| The first server, and each jump | The shared connection, or one `ssh` that the jump starts. |
| The last server | `sqlite3 -init /dev/null -safe -bail -batch -readonly /srv/shop/data.db`, as the login that the route ends with. The file is read there. |

For each call, ksproxy runs one `ssh` that uses only the shared connection of the first server. The isolation options are those of "What is sent", with `-o LogLevel=ERROR` right after `BatchMode=yes` on this ssh and on every jump. The words of the command follow `ksproxy-tunnel`. Without jumps:

```text
ssh -F /dev/null -o ControlPath=SOCKET -o ControlMaster=no -o HostName=ksproxy.invalid -o ProxyCommand=/usr/bin/false -o BatchMode=yes -o LogLevel=ERROR -o UserKnownHostsFile=/dev/null -o IdentityAgent=none -o IdentitiesOnly=yes -o IdentityFile=/dev/null -o PubkeyAuthentication=no -o PasswordAuthentication=no -o KbdInteractiveAuthentication=no -T -e none -- ksproxy-tunnel sqlite3 -init /dev/null -safe -bail -batch -readonly /srv/shop/data.db
```

With the jump `ssh -i .ssh/app_key opsuser@192.0.2.10`, the first server runs one nested command, and the words of the client come after the last `--`:

```text
ssh -F /dev/null -o ControlPath=SOCKET -o ControlMaster=no -o HostName=ksproxy.invalid -o ProxyCommand=/usr/bin/false -o BatchMode=yes -o LogLevel=ERROR -o UserKnownHostsFile=/dev/null -o IdentityAgent=none -o IdentitiesOnly=yes -o IdentityFile=/dev/null -o PubkeyAuthentication=no -o PasswordAuthentication=no -o KbdInteractiveAuthentication=no -T -e none -- ksproxy-tunnel 'ssh -T -e none -o BatchMode=yes -o LogLevel=ERROR -i .ssh/app_key -o ConnectTimeout=10 opsuser@192.0.2.10 -- sqlite3 -init /dev/null -safe -bail -batch -readonly /srv/shop/data.db'
```

- **The statement goes on standard input.** The text that the agent sends is written to the standard input of that `ssh` and ends there. It is never part of a command line, so no text of the agent reaches a shell on the way. ksproxy does not change it: it adds no `BEGIN`, no `COMMIT`, no `;` and no newline.
- **The command line holds only words of ksproxy and of you.** `sqlite3`, its fixed flags and the file come from the kind and the inventory. Each word is checked before anything starts: letters, digits and `_ . / : @ % + = , -`, and not a word that zsh rewrites (one that starts with `=`, or holds `==` or `:=`). `file` in the inventory is already limited to plain characters, so each shell on the way reads it as it is written. A word that fails the check is an error before any ssh starts, and the message holds no word.
- **Read-only only.** `"readOnly": false` together with a `tunnel` is an inventory error. The statement reaches `sqlite3` on the server over the standard input of ssh, and when the connection breaks in the middle of it, `sqlite3` gets the end of its input and runs the part that it received, so `delete from t where id = 5` could run as `delete from t`. ksproxy never adds text around the statement, so a file on a server is read-only: `-readonly` is always given.
- **A jump cannot use `-J` or `ProxyJump`.** A jump of a run that uses `-J`, or `ProxyJump` in any letter case, in the same word or the next one, is refused: that ssh would start one more ssh of its own, which gets no `LogLevel`. List each server in `jumps` instead. (A stream, which a service kind uses, may still use them.)
- **The server needs `sqlite3` 3.37 or later,** on the `PATH` of the login that the route ends with, since `-safe` came with 3.37. The client is always called `sqlite3` there: `KSPROXY_SQLITE3` names only the client of this machine. `-init /dev/null` stops it from reading a `.sqliterc` of that login.
- **At `start` and in `doctor`,** the trial of the target runs `sqlite3 -init /dev/null --version` on the last server, then `select 1`, through the route, and nothing of this machine is reached before it. A server where the shell did not find the program gives `sqlite3 was not found on the server` (exit code 127 and a first line of error that names `sqlite3` and says `not found`; any other code 127, such as `ssh` missing on a jump server or a `sqlite3` that cannot load its libraries, gives its first line); a version below 3.37 gives `sqlite3 3.37 or later is needed for -safe (found 3.31.1)`; a failed route gives `the route failed: ...`, as for a service. Any other failure of `sqlite3` is its first line of text, or, when it printed nothing, `sqlite3 --version exited with code N` for the version step and `sqlite3 exited with code N` for `select 1`. The target is then `SKIPPED` (`FAIL` in `doctor`). The entry `target_opening` of the audit log ends with `, through web1`.
- **The health check runs on the server.** Every 30 seconds `ksproxy start` asks the shared connection, then runs `select 1` with `sqlite3` on the last server, as a call runs: one `ssh` run every 30 seconds over the shared connection, and with jumps a full ssh login on every hop after the first server. The target is `DOWN` with `select 1 did not answer` when it fails, and `UP` with `select 1 answers again` when it answers again.
- **What the agent sees of a failed run.** A run whose ssh ended with code 255 gets the fixed text `the route to the server failed, or the program there ended with code 255` in place of its standard error, because the text of an ssh on the route can name a server. A run that the time limit ended shows no standard error, and the first line of the answer says `timed out after Ns` (N is the time limit); a run that a stop of `ksproxy start` ended gets a refusal that says the session did not answer. Every other standard error is the client's own, as it is.
- **Limits.** Each run counts as one session on the first server, with or without jumps, so one target may have at most 6 runs open at once (`at most 6 runs may be open at once for one target`), and a shared connection at most 8 runs and connections with jumps together (`at most 8 runs and connections with jumps may be open at once over one shared connection`), as the first limit under "Limits" says for streams. With jumps each run is a full ssh login on every hop after the first server. The time limit and the output limit are those of every kind: the output limit stops the `ssh` of the run.

**What this does not do.**

- **A remote program can keep running after a time limit.** At the time limit, or when the output limit is reached or `ksproxy start` stops, ksproxy ends the `ssh` of that run on this machine. The ssh has no pty, so no hang-up signal reaches `sqlite3` on the server. The program can run on until it ends. Because `-readonly` is always given, it cannot change the file, but it can use the server for a while.
- **A server's own ssh configuration can start a program.** The `ssh` that a jump runs on a server reads that server's own ssh client configuration, not yours and not ksproxy's isolation. A `ProxyJump`, `ProxyCommand`, `LocalCommand` or `Match exec` there can start a child process, and the standard error of that process reaches the answer. ksproxy cannot see or change it. Use servers whose ssh client configuration you control, and keep it free of these.
- **Every server on the route can read and change the statement, the answer and the command line of the next hop,** and the last server holds the file. `ksproxy start` prints no certificate warning for such a target, since no certificate of a service is involved. See "Who can read the traffic".

## What each server needs

- **The last server** must allow TCP forwarding (`AllowTcpForwarding yes` or `local` in its `sshd_config`) and must reach the service. With jumps, the last server is the last jump.
- **The other servers** need no forwarding, except a server that a jump names with `-J` or `-o ProxyJump=...`: it forwards as a last server does, and the server that runs that jump needs an OpenSSH client 7.3 or later. A server that runs a jump needs to run a command, an OpenSSH client 5.4 or later, and a POSIX shell.
- **For a `sqlite` target** the last server needs no TCP forwarding, since nothing is forwarded to it: it runs `sqlite3`, version 3.37 or later, and every server before it runs a command, as above.
- **A key that a jump uses** must work without a prompt: no passphrase, and the host key already known on the server before the jump.

## Keys limited on the servers

The key that ksproxy uses can be limited in `authorized_keys` on the first server, so that it can do no more than the tunnel. ksproxy's end-to-end tests try both forms below against a real sshd; try yours with `ksproxy doctor`.

Without jumps, allow only the forwarding to the service, and no command. Write the host exactly as the target writes it:

```text
restrict,port-forwarding,permitopen="10.0.0.5:27017",command="/bin/false" ssh-ed25519 AAAA... ksproxy
```

`restrict` alone still lets the key run commands on the server; `command=` stops that, and the forwarding still works.

With jumps, the first server runs one command. Force exactly that command; it is the text that ksproxy sends after `ksproxy-tunnel` (see "What is sent"):

```text
restrict,command="ssh -T -e none -o BatchMode=yes -i .ssh/app_key -o ConnectTimeout=10 -W 10.0.0.5:27017 opsuser@192.0.2.10" ssh-ed25519 AAAA... ksproxy
```

**Such a line limits the key for one route.** One shared connection per first server serves every target behind it, with one key (so every target behind it gives the same `identityFile`, or none, as "How a tunnel must be written" says). Without jumps, write one `permitopen=` for the address of each target. With jumps, a forced command serves exactly one route: the server runs it whatever ksproxy sends, so a second target with jumps through the same first server would reach the first target's service, without an error when both speak the same protocol. Give each such route a key of its own: a `Host` name of its own with its own `IdentityFile` in your ssh configuration, used as that target's `tunnel.host`. Do not use a limited key for an ssh target.

ksproxy cannot see or check these lines on your servers. Try the route with `ksproxy doctor` after you change them.

## Who can read the traffic

- **Every server on the route can read and change the traffic, unless the target checks the certificate of the service:** each server decrypts and encrypts again. That includes a password sent in clear and the read-only setting that a SQL client sends at the start.
- The certificate is checked for postgres with `"tls": "verify"`, for redis with `tls`, and for an `http`, `elasticsearch` or `rabbitmq` target with an `https` URL. In the other cases `ksproxy start` and `ksproxy doctor` print one WARN line for the target: `the servers on the route can read and change the traffic: this target does not check the certificate of the service`. A mongodb target through a tunnel always gets it, because TLS options are refused there, and so does an http, elasticsearch or rabbitmq target with a plain `http` URL, which is allowed.
- **TLS stays your choice.** ksproxy never requires it, with a tunnel or without one.

## When the shared connection drops

The health check asks the shared connection of a target first, on every round. While that check fails:

- the target is `DOWN`, with the line `the shared connection to bastion1 does not answer: if it stays down, run ksproxy reconnect web1 or ksproxy start again`, where `web1` is the name of the target;
- a call is refused with `the connection to this target is down`, and new connections to its loopback port are closed at once;
- a call that was running fails with its client's own error.

When a later check passes, for example after one check that was too slow, its calls and its loopback port work again, and the target's own state is asked as for any other target. It is `UP` again, with the same line as other targets that come back, only when that state is up too; when the state is down, it stays `DOWN` and no new line is written. ksproxy never opens a shared connection again by itself and never asks for a password in the middle of a session. So a connection that really dropped fails every later check, and its targets stay `DOWN` until you connect one of them again with [`ksproxy reconnect`](RECONNECT.md), or run `ksproxy start` again. Every other target that shares that first server goes `DOWN` at its own next health check; until then a call to it fails with its client's own error.

A reconnect of one target behind a first server, for example `ksproxy reconnect s1`, first checks the shared connection:

- When it answers, it is kept. It is not closed and no new one is opened, and the other targets behind that first server are not touched.
- When it does not answer, it is closed and a new one is opened, once, also when two reconnects of targets behind it ask at the same time. Then the target itself is opened again. The other targets behind that first server are not opened again: each comes back `UP` at its own next health check, with the same line as other targets that come back.
- When the first server could not be opened at `start`, every target behind it was skipped. A reconnect of one of them opens the connection and that target; the others stay skipped until their own reconnect.
- At a reconnect ssh cannot ask a question: it runs with `-o BatchMode=yes` before the `options` of the route, and, with OpenSSH 8.4 or later, an ssh that it starts for a `ProxyJump` cannot ask either. What ssh writes still shows in the terminal of `start`. So a first server that needs a typed password or passphrase is not opened again by a reconnect: the reconnect ends `SKIPPED`; run `ksproxy start` again.
- When the new connection cannot be opened, the reconnect ends `SKIPPED` with the reason, such as `ssh exited with code 255`, as at `start`.

Once a stop was asked, a reconnect starts no new ssh for a shared connection and does not open its target, and an ssh of a reconnect that is still connecting is ended at once.

## Limits

- At most 16 open connections per target that has a loopback port (a connection that is closing, for at most about a second, is not counted), and at most 8 connections with jumps at once over one shared connection, for all its targets together, of which one target may hold at most 6 (`at most 6 connections with jumps may be open at once for one target`). Beyond that a connection is refused or closed. The 8 keeps under the 10 sessions that sshd allows by default on one connection. The 6 keeps 2 places for the other targets behind that first server while a local process makes many connections to the port of one target, but two busy targets together can still fill all 8.
- During a call, every connection that a local process makes to the loopback port of a target with jumps starts its own ssh login on every hop after the first server. Many short connections in a row start as many logins.
- With jumps, each connection is one session on the first server and a full ssh login on every further hop, so a call takes that much longer.
- The bytes of every connection pass through the `ksproxy start` process.
- The first server's own setup is trusted, as for `jumps`: a start-up file that prints text breaks the stream. The trial at `start` shows it.
- A jump's `-i` path is read on the server before that jump. Each hop gives up connecting after 10 seconds unless you set `-o ConnectTimeout=...`.
- The socket of a shared connection is in the socket folder under the prefix `tnl-`. The length limit of an ssh socket path is checked before anything opens, and so is a clash of two hosts on one socket; either is an error that says so.
- Every call to an `http`, `elasticsearch` or `rabbitmq` target opens its own connection through the tunnel and closes it after the reply. No connection is kept for reuse, so with jumps each call pays the full ssh login of every hop.
- ksproxy tells the agent nothing new: the route is not in `list_targets`, `AGENT.md`, `session.json`, a refusal or the entry of a call in the log. The terminal of `start` and the start lines of the audit log name the first server, as the line of an ssh target does. Two things can still reach the agent in an answer: the error text of a client program can name `127.0.0.1` and the loopback port, and the service can tell its client the address of the last server. See [SECURITY.md](../SECURITY.md#what-is-not-in-scope).
- A jump may use `-J` or `-o ProxyJump=...`, as the `jumps` of an ssh target may. That server then connects through one more server that you named there. The jumps of a `sqlite` target may not: see "A client on a server".
- Who can reach the loopback port and the shared connection's socket: see [SECURITY.md](../SECURITY.md#what-is-not-in-scope).
