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
- [The portforwards section](#the-portforwards-section)

## How a tunnel must be written

| Field | Detail |
|---|---|
| `tunnel` | An optional object on a `postgres`, `mysql`, `redis`, `mongodb`, `http`, `elasticsearch`, `rabbitmq` or `sqlite` target. Unknown keys are an error. |
| `host` | Required. The first server, written as the `host` of an ssh target: a name from your ssh configuration, or a login and an address such as `deploy@192.0.2.10`. |
| `jumps` | Optional. 0 to 5 ssh commands, in order, with the rules of the `jumps` of an ssh target (see [JUMPS.md](JUMPS.md#how-a-jump-must-be-written)). A `~` is refused: a path without a leading `/` starts in the home folder of that login on the server before the jump. |
| `identityFile` | Optional. The private key for the connection to `host`, with the rules of `identityFile` of an ssh target (see [Your own key and ssh settings](kinds/ssh.md#your-own-key-and-ssh-settings)). The jumps do not use it: a jump names its own key with `-i`. |
| `options` | Optional. 1 to 16 ssh settings `Key=Value` for the connection to `host`, with the rules of `options` of an ssh target (see [ssh](kinds/ssh.md#the-fields)), such as `["Port=2222", "StrictHostKeyChecking=accept-new"]`. |
| `passwordEnv` | Optional. The name of the variable that holds the login password of `host`, with the rules of `passwordEnv` of an ssh target (see [A saved password](kinds/ssh.md#a-saved-password); a key is the better way). The jumps get no field: their ssh runs on the servers, in batch mode. |

The targets behind one `host` share one connection, so in one inventory every target with the same `tunnel.host` must give the same `identityFile` (the same file after `~/` is expanded), the same `options` (the same settings in the same order) and the same `passwordEnv`, or all must leave them out. Otherwise the inventory is refused with `KIND "NAME": tunnel: every target behind HOST must give the same identityFile, options and passwordEnv, or none (they share one connection)`. So two servers on one address with different ports need two names in your ssh configuration, each with its own `Port`, used as two different `tunnel.host` values. ssh targets and Kubernetes tunnels have a connection of their own and are not part of this rule.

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
2. **The first servers, one at a time, before the first target that has a route.** Each different `host` of this start is opened once, and every target that names it shares that connection, so a password is asked once per server (with `passwordEnv`, it is looked up once, and a value that you typed is remembered as soon as that login works, before the targets behind it have opened). ssh targets and kubernetes tunnels keep their own connections. When a first server cannot be opened, every target behind it is `SKIPPED` with ssh's failure, usually `ssh exited with code N`; what ssh printed is in your terminal. In `ksproxy doctor` the line is `FAIL` with `its first server failed:` before that text, and names no host. With `passwordEnv` and an `identityFile` and no value, where `start` cannot ask (no terminal, doctor), the first server is tried with the key alone, in batch mode; a refused key ends `ssh exited with code 255; the key alone was tried: NAME is not set`. Without an `identityFile` the targets behind it are `SKIPPED` with `NAME is not set`.
3. **Then each target:** its service address (`tunnelTo`); for postgres, mysql and mongodb the loopback port; then a trial, which is the kind's own fixed read-only check (`select 1`, `PING`, `ping`; for the http kinds see below) run once through the tunnel; then the kind's own `open`. The trial is given 10 seconds for the first server and for each jump, and 10 seconds more. For an `http` target the check is `OPTIONS *` on plain http (a request with no path and no credential; any reply that starts with `HTTP/` is an answer) and only the TLS handshake on https, with the certificate checked against the real host. An `elasticsearch` target sends `GET /_cluster/health` and a `rabbitmq` target `GET /api/whoami`, the fixed request of its `ksproxy doctor` check, with its credential, through the tunnel. The entry `target_opening` of the audit log ends with `, through bastion1` or `, through bastion1, then 1 jump`. The terminal of `start` shows the `OPENING` row of such a target at once, when its own open begins (after the first server is open), with its description and never the route.
4. **A target that fails is `SKIPPED`** (`FAIL` in `doctor`) with one of these reasons:
   - `ssh exited with code N`, or another failure of that ssh (`the connection did not stay open`): the first server could not be opened. With `identityFile`, `identity file not found: PATH` or `identity file is not a regular file: PATH`: the key file is missing, and ssh did not run.
   - `the route failed: ...`: the trial ended with an ssh error, for example a wrong jump key, a refused jump or a server that forbids forwarding. What follows is ssh's own text, on one line, at most 300 characters, or ksproxy's own reason when no connection could be made (`the shared connection is not open`, or a limit of connections with jumps), or when the trial failed with no word from ssh and the shared connection no longer answers its check (`the shared connection of its tunnel does not answer`).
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

- the target is `DOWN`, with the line `the shared connection of its tunnel does not answer: if it stays down, run ksproxy reconnect web1 or ksproxy start again`, where `web1` is the name of the target;
- a call is refused with `the connection to this target is down`, and new connections to its loopback port are closed at once;
- a call that was running fails with its client's own error.

When a later check passes, for example after one check that was too slow, its calls and its loopback port work again, and the target's own state is asked as for any other target. It is `UP` again, with the same line as other targets that come back, only when that state is up too; when the state is down, it stays `DOWN` and no new line is written. ksproxy never opens a shared connection again by itself and never asks for a password in the middle of a session. So a connection that really dropped fails every later check, and its targets stay `DOWN` until you connect one of them again with [`ksproxy reconnect`](RECONNECT.md), or run `ksproxy start` again. Every other target that shares that first server goes `DOWN` at its own next health check; until then a call to it fails with its client's own error.

A reconnect of one target behind a first server, for example `ksproxy reconnect s1`, first checks the shared connection:

- When it answers, it is kept. It is not closed and no new one is opened, and the other targets behind that first server are not touched.
- When it does not answer, it is closed and a new one is opened, once, also when two reconnects of targets behind it ask at the same time. Then the target itself is opened again. The other targets behind that first server are not opened again: each comes back `UP` at its own next health check, with the same line as other targets that come back.
- When the first server could not be opened at `start`, every target behind it was skipped. A reconnect of one of them opens the connection and that target; the others stay skipped until their own reconnect.
- At a reconnect ssh cannot ask a question: it runs with `-o BatchMode=yes` before the `options` of the route, and, with OpenSSH 8.4 or later, an ssh that it starts for a `ProxyJump` cannot ask either. What ssh writes still shows in the terminal of `start`. So a first server that needs a typed password or passphrase is not opened again by a reconnect: the reconnect ends `SKIPPED`; run `ksproxy start` again.
- **With `passwordEnv`** on the `tunnel` the reconnect looks the value up again (the variable, the command of `secrets`, the store) and gives it once to the ssh of the shared connection, without `-o BatchMode=yes`. Any other question ends the login: `ssh asked a question that a reconnect cannot answer`. With an `identityFile` and no value found, the key alone is tried. A value that the server refused is not sent again to that server (the same variable, `host`, `User` and `Port`) in the same `start`, whether an ssh target, a cluster tunnel or a service tunnel uses it; a reconnect may try it again.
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
- ksproxy tells the agent nothing new: the route is not in `list_targets`, `AGENT.md`, `session.json`, a refusal or the entry of a call in the log. The terminal of `start`, `ksproxy doctor`, `ksproxy reconnect` and the interactive screen do not name the first server or a jump in their own texts; what ssh itself prints is shown as it is. The `OPENING` entry of the audit log file keeps the route, such as `through bastion1, then 1 jump`. Two things can still reach the agent in an answer: the error text of a client program can name `127.0.0.1` and the loopback port, and the service can tell its client the address of the last server. See [SECURITY.md](../SECURITY.md#what-is-not-in-scope).
- A jump may use `-J` or `-o ProxyJump=...`, as the `jumps` of an ssh target may. That server then connects through one more server that you named there. The jumps of a `sqlite` target may not: see "A client on a server".
- Who can reach the loopback port and the shared connection's socket: see [SECURITY.md](../SECURITY.md#what-is-not-in-scope).

## The portforwards section

A `tunnel` is written on each target. A port forward is written once, in the section `portforwards`, and named by one or more targets, or opened as a port for yourself. It is also the way to reach a service inside a Kubernetes cluster, which a `tunnel` cannot do.

`portforwards` is a top-level object of `inventory.json` with two lists, `ssh` and `kubernetes`. In a file that has `targets` it stands beside `targets`. Inside `targets` it is refused: `inventory: "portforwards" is in "targets", but the port forwards are a section of their own, beside "targets": move it to the top level`. A key written twice directly in `portforwards` is refused, as one written twice in `targets` is.

```json
{
  "targets": {
    "ssh": [
      { "name": "web1", "host": "deploy@192.0.2.40", "allow": ["uptime"] }
    ],
    "kubernetes": [
      { "name": "k8s-dev", "kubeconfig": "~/.kube/dev.yaml", "proxyPort": 8001, "allow": ["get ..."] }
    ],
    "postgres": [
      {
        "name": "billing-db",
        "portforward": "billing",
        "database": "billing",
        "user": "agent_ro",
        "passwordEnv": "BILLING_DB_PASSWORD",
        "allow": ["select ..."]
      }
    ]
  },
  "portforwards": {
    "kubernetes": [
      { "name": "billing", "target": "k8s-dev", "to": "billing-db.billing.svc:5432", "localPort": 15432 },
      { "name": "reports", "kubeconfig": "~/.kube/reports.yaml", "to": "reports.reports.svc:8080", "localPort": 18080,
        "tunnel": { "host": "bastion2.example.com", "localPort": 16443, "remote": "127.0.0.1:6443" } }
    ],
    "ssh": [
      { "name": "cache-route", "target": "web1", "to": "192.0.2.30:6379" },
      { "name": "orders", "host": "bastion1.example.com", "identityFile": "~/.ssh/bastion1", "to": "192.0.2.20:5432", "localPort": 15433 }
    ]
  }
}
```

The target `billing-db` has no `host`, no `port` and no `tunnel`. It names the port forward `billing` with its field `portforward` instead.

**Two ways.** Each port forward goes one of two ways, and exactly one:

- **through a target of the file** of its kind, with `"target": "NAME"`: an ssh target for the list `ssh`, a kubernetes target for the list `kubernetes`;
- **through a new server or a new cluster**, with the connection fields of a target of that kind: `host`, and optional `identityFile`, `options`, `jumps` and `passwordEnv` in the list `ssh`; `kubeconfig`, and an optional `tunnel` (which may have `passwordEnv`), in the list `kubernetes`. Each field has the same rules and the same refusal texts as on a target.

Both ways, or neither, are refused with a text that names the two: `portforwards.ssh "orders": give one way, not both: either "target", the name of an ssh target of this file, or a new server: "host", with optional "identityFile", "options" and "jumps"`, or `needed:` and the same words.

**The fields of a port forward**

| Field | Detail |
|---|---|
| `name` | Required. Port forwards and targets share one set of names, so a port forward and a target cannot have the same name: `portforwards.kubernetes "k8s-dev": name: duplicate name: "kubernetes" already has a target of this name`. Nor can two port forwards, also one of each list. |
| `to` | Required. The address of the service. Through ssh it is `host:port`, or `[IPv6]:port` when the route has no jumps, as seen from the last server. Through a cluster it is `SERVICE.NAMESPACE.svc:PORT` or `POD.SERVICE.NAMESPACE.svc:PORT`, each with `.cluster.local` after `svc` if you like. Each name part is small letters, digits and inner `-`, at most 63 characters. Otherwise the inventory says `to: through a cluster it must be SERVICE.NAMESPACE.svc:PORT or POD.SERVICE.NAMESPACE.svc:PORT`. |
| `localPort` | Optional. A port from 1024 to 65535 that no other port of the file or of your other inventory files uses: see "A port for yourself: localPort". |
| `description` | Optional. The screens, `ksproxy list`, the log and `session.json` show it beside the name. |
| `target` | The first way: the name of a target of the file of the kind of the list. A name that is not there, or a target of the other kind, is refused with a text that names it: `target: there is no ssh target "web2" in this file`, `target: "k8s-dev" is not an ssh target: its kind is kubernetes`. |
| `host`, `identityFile`, `options`, `jumps`, `passwordEnv` | The second way, in the list `ssh`: a new server, written as an ssh target writes it. `passwordEnv` is the variable of its login password (see [A saved password](kinds/ssh.md#a-saved-password)); a key is the better way. |
| `kubeconfig`, `tunnel` | The second way, in the list `kubernetes`: a new cluster, written as a kubernetes target writes it. |

**No field of an agent.** A port forward has no rules: the agent never uses it. `allow`, `block`, `review`, `init`, `manifestRoots`, `fileRoots`, `maxOutputKiB` and `proxyPort` are refused, never ignored: `portforwards.kubernetes "reports": allow: a port forward has no rules, since the agent cannot use it`, and for `proxyPort`: `a port forward needs none, since no agent uses it`.

**Which targets can use a port forward**

| Kind | What `portforward` does |
|---|---|
| `postgres`, `mysql`, `redis` | The target takes its host and port from `to`. Writing `host` or `port` beside `portforward` is refused: `host and port come from portforward NAME; leave them out`. |
| `postgres`, `mysql`, `redis` with `uriEnv` | The connection string names the server, and it must be the one of `to`, in any letter case; a string without a port has the usual port of the kind. This is checked when the target opens, also at a reconnect: `SKIPPED its address is not the one of portforward NAME`. No text shows the server of the string. |
| `http`, `elasticsearch`, `rabbitmq`, `mongodb` | The target keeps its own address (the URL, or the host of the connection string), and that address must be the same as `to` in any letter case. Otherwise: `its address is not the one of portforward NAME`. A `mongodb` address is in a secret, so this is checked when the connection is made. |
| every other kind (`ssh`, `kubernetes`, `local`, `command`, `sqlite`, `kafka`, `mcp`) | `this kind cannot use a portforward`. |

More rules:

- `portforward` and `tunnel` on one target are refused: `portforward and tunnel cannot be used together`.
- A name that is not in the section is refused: `portforward: there is no entry "NAME" in the portforwards section of this file`.
- Several targets may use one port forward.
- `ksproxy check` warns `portforwards.ssh "NAME": no target uses it and it has no localPort, so it does nothing`.

**What is shown.** The screens of `start` and of the interactive screen, the log, `session.json`, `ksproxy doctor`, `ksproxy check` and `ksproxy list` show the name and the description of a port forward. In their own rows and log entries they never show its `host`, its kubeconfig or its route. Its `to` shows only with a target that uses it: in the `OPENING` entry of that target in the log, which starts with the target's address, as for any target, and ends with `, through portforward NAME` (for postgres, mysql and redis the `to` is the target's address), and in `session.json`. A text that its route gives, such as what ssh said when a connection failed, is hidden where ksproxy writes it (its rows and its log entries): a word that is not a plain word, such as a host with a dot, an address or a path, becomes `<hidden>`, and so does the word after `to`, `host`, `hostname`, `server`, `for`, `at`, `by`, `via`, `from` and a few more. What ssh itself writes to the terminal of `start`, `doctor` or `portforward`, such as `ssh: Could not resolve hostname web9: ...`, is shown as ssh wrote it and can name the host. The interactive screen does not show a port forward as a target.

### A port for yourself: localPort

A port forward with a `localPort` is a port for you, the owner. While `ksproxy start` runs, it listens on `127.0.0.1` at `localPort`, and a program of yours, such as a browser or a database client, can use it to reach the service. It listens on no other address, and the port must be 1024 or higher. It also holds the same port on `::1`, when the machine has IPv6, and closes every connection there at once: a browser may try `localhost` as `::1` first, and no other program can listen there and get what you send. Use `127.0.0.1:PORT`, not `localhost`. When that port on `::1` is taken already, the port is `SKIPPED` with `EADDRINUSE`.

```json
{ "name": "billing-ui", "host": "bastion1", "to": "billing.example.com:8080", "localPort": 18080 }
```

`ksproxy start --portforward billing-ui` then opens only this port, on `127.0.0.1:18080`.

- **`--portforward a,b` names it,** as the kind flags name targets: alone, only those ports open, with no picker and no target; with kind flags, such as `ksproxy start --kube k8s-dev --portforward billing-ui`, both open. It is also chosen with `--all`, in the picker (a group `portforward` of its own, with the question "Which ports for yourself?"), or by the picks of `start` for several projects. A name that is not in the section stops `start` before anything opens: `unknown portforward target "NAME"; known portforward targets: ...`, and so does a port forward without `localPort`: `portforward "NAME" has no localPort, so it opens with the target that uses it`. `ksproxy doctor` opens no port for yourself, so it refuses the flag. To open these ports without a `start`, run [`ksproxy portforward`](#ksproxy-portforward-your-ports-without-a-start).
- **Other projects.** The `localPort` of each port forward, and the `tunnel.localPort` of each new cluster, count as used ports for every other project, from its file and, while it runs, from its `session.json` (`forwardPorts`). A port that another project names is `SKIPPED port PORT is also used by project NAME; give each project its own port`.
- **It has no gate.** There is no rule and no review, and no word of what is sent is logged. It takes at most 16 connections at once, and at most 2 when the route has ssh jumps. A further connection is closed at once. An open connection that is silent is never cut, and one whose client ended its side keeps its place until the service closes too.
- **It is no target.** No tool, no AGENT.md and no `list_targets` names it. A target that uses the same port forward does not use this port: it has its own gated port, or none.
- **Its rows in the table of `start`** have `fwd` in the column `KIND`, below the targets. The last column of the `UP` row is the address you connect to. A row never shows `to` or the route. The summary counts the ports apart: `1 target: 1 up; 1 port: 1 up`.

  ```text
  KIND  STATUS   NAME        DESCRIPTION         ALLOWED
  pg    UP       billing-db  Billing, read only  1 rule
  fwd   UP       billing-ui  The billing page    127.0.0.1:18080
  ```

- **Its warnings.** At every start the port prints `WARN port PORT is open to every program on this machine, also to an agent with a shell. No rule and no log of what is sent.` A target that uses the same port forward gets `WARN while NAME has a localPort, these rules bind no agent with a shell`.
- **A port that cannot open** is `SKIPPED port PORT could not be opened: EADDRINUSE` when another program has it, or `SKIPPED` and the reason of the route when the route fails. Before it listens, ksproxy binds `127.0.0.1` at that port for a moment. When that bind fails, the port is taken, and the program that holds it, such as another `start`, gets no connection. When the bind works, ksproxy tries a connection there: when something answers, as a program that listens on `0.0.0.0` does on macOS, the port is taken too.
- **A connection that fails** with a reason gives `fwd NAME WARN a connection failed: REASON`, for example `the service has no ready pod` through a cluster, or `the stream through ssh failed`. The same reason of the same port is not said again within 60 seconds.
- **Health.** `DOWN its route does not answer: if it stays down, run ksproxy reconnect NAME or ksproxy start again`, and `UP its route answers again`. Through a kubernetes target of the start it is the down text of that cluster; through a cluster that is open for the port forwards only, `DOWN its cluster does not answer: if it stays down, run ksproxy reconnect NAME or ksproxy start again`.
- **`ksproxy reconnect NAME`** closes the port, opens its route again and then the port: `fwd NAME UP on 127.0.0.1:PORT`. Asked while its cluster reconnects, it ends with `SKIPPED its cluster k8s-dev is not open`.
- **A project whose only selection is ports for yourself** can start. With `--all-projects` too, such a project is opened, not left out. If nothing could be opened, `start` says `nothing could be opened`.
- **The audit log** has one `forward_connection` entry for each connection, with the time, the kind `fwd`, the name of the port forward, `ms`, `bytesIn` and `bytesOut`, and never the content. `session.json` lists the ports as `forwards`, with `name`, `description` and `state`, so that `ksproxy reconnect` can find them, and their ports as `forwardPorts`, so that another project does not take one meanwhile. The state there changes each time the line on the screen does.

This is no protection. An agent with a shell on this machine can find an open port and use it, with no rule in the way. Do not give a `localPort` to a service that has no login of its own, such as Redis without a password or a database with `trust`, while an agent runs on this machine. A web page in your browser can also send requests to `127.0.0.1:PORT`, so a service whose login is a browser cookie, or that does not check the `Host` header, should not get a `localPort` either.

### ksproxy portforward: your ports without a start

`ksproxy portforward` opens your ports for yourself and nothing else. It opens no target and gives an agent nothing.

```text
ksproxy portforward billing orders          these two ports
ksproxy portforward --all                   every port with a localPort
ksproxy portforward                         the picker asks
ksproxy portforward --project ops --all     every port of the project ops
ksproxy portforward --all-projects --all    every port of every project
```

- **Which ports.** Names open those port forwards. `--all` opens every one with a `localPort`. With neither, the picker asks `Which ports for yourself?`, as `start` does. A name that is not in the section, or one without `localPort`, stops the command before anything opens, with the texts of `start --portforward`.
- **Projects.** It takes `--project NAME`, a list such as `--project shop,ops`, and `--all-projects`. Names belong to one project: with several projects they are refused (`the names of port forwards belong to one project; use them with a single --project`), so give `--all` or pick in the picker of each project. `--all` and names together are refused: `give --all or the names of port forwards, not both`. With `--all-projects`, a project without a port for yourself is left out: `[ops] nothing to open: left out`. With one project or a list, a project without one ends the command: `nothing to open: no port forward has a localPort`.
- **No other option.** The kind flags and the other options of `start` are refused, never ignored: `--kube is an option of start: ksproxy portforward takes only --project, --all-projects, --all and the names of port forwards`.
- **A terminal.** Its input must be a terminal, also with names or `--all`: `ksproxy portforward needs a terminal: run it in one`. This only keeps a program from running it by mistake. It is no protection: a program can make a terminal.
- **What it shows.** The rows of the ports in `start`: the kind `fwd`, the state, the name, the description and the address you connect to. Its rows never show `to`, the host or the route; what ssh itself writes can name the host (see [What is shown](#the-portforwards-section)). Then `Leave this running. Ctrl-C closes every port.`
- **The end.** Ctrl-C, `SIGTERM` and `SIGHUP` close every port, and it ends with exit code 0. When no port could open, it says `nothing could be opened` and ends with 1. An error that nothing caught closes every port too, and ends with 1.
- **Nothing for an agent.** It writes no `session.json` and no AGENT.md, and opens no socket of `start`. No tool and no `list_targets` names its ports. A running `start` does not change: the check of a port that it holds makes no connection to it.
- **Beside a start.** It runs beside a `start` of the same project, and two of it can run at once. Each has its own temporary state folder. A port that is open already, for example in the running `start`, is `SKIPPED port PORT could not be opened: EADDRINUSE`. A port of another project is `SKIPPED port PORT is also used by project NAME; give each project its own port`. A cluster whose `tunnel.localPort` is in use already is `SKIPPED the forwards of NAME: port PORT of its tunnel is already in use`, so its ports do not open in a second run at the same time. It is the same the other way round: while `ksproxy portforward` holds the tunnel of a cluster, a `start` that picks that cluster as a kubernetes target cannot open its tunnel, and that target is `SKIPPED`. End `ksproxy portforward` before such a `start`. What a killed run left is cleaned up by the next `ksproxy portforward`, `start` or `doctor`.
- **The routes** open as in `start`. Each cluster opens for the port forwards only, also one that is a kubernetes target, with its version check and its ssh tunnel. The warning of a moved service comes when any kubernetes target on the same kubeconfig file lets an agent do more than read, as any `start` of the project may pick it.
- **When a route drops.** It comes back by itself where `start` does that, and the row says `UP its route answers again`. Otherwise the port stays `DOWN its route does not answer: if it stays down, end with Ctrl-C and run ksproxy portforward again`. There is no `ksproxy reconnect` for it.
- **The access log** of each project gets `portforward_open` when a port opens and `portforward_close` when it closes, with the name of the port and the pid of the run. `ksproxy log` shows them as `fwd NAME OPEN ksproxy portforward, pid N` and `CLOSED`. There is no entry for each connection. Each entry is one append of one line, so two runs, or a run and a `start`, write to one log safely.

What is said above about a port for yourself holds here too: it is open to every program on this machine.

### Through ssh

A target that uses a port forward of the list `ssh` opens exactly as a target with a `tunnel` to the same server does. It has the same shared connection for each first server, the same trial, the same limits and, when it does not check the certificate of the service, the same `NO_CERTIFICATE` warning: `the servers on the route can read and change the traffic: this target does not check the certificate of the service`. Everything above on this page holds.

When its shared connection stops answering, such a target is `DOWN` with `the route of portforward NAME does not answer: if it stays down, run ksproxy reconnect TARGET or ksproxy start again`, where `TARGET` is the target of the line.

- **Through an ssh target** (`"target": "web1"`), the route is the connection of that target: its `host`, `identityFile`, `options`, `passwordEnv` and `jumps`. It goes over the shared connection to that `host`, the one that every tunnel to it uses, with those settings. The ssh target need not be picked, its rules do not matter, and nothing the agent may do changes.
- **Through a new server** (`"host"`), the route is that server, with the fields given.

Port forwards, tunnels and their targets behind one first server share one connection, so they must give the same `identityFile`, the same `options` and the same `passwordEnv`: `portforwards.ssh "orders": every port forward and every tunnel through one first server must give the same identityFile, options and passwordEnv, or none (they share one connection)`. A port forward through an ssh target takes them from that target, so two ssh targets on one server with other ones cannot both carry a port forward: `portforwards.ssh "cache-2": target: the ssh target "web2" gives other identityFile, options or passwordEnv than another port forward or tunnel through its first server; they share one connection, so give them the same ones`.

**A saved password in a port forward.** A new server of the list `ssh`, and the `tunnel` of a new cluster, may have `passwordEnv`, with the same rules, texts and reconnect as on a target. `ksproxy start` asks for the value and remembers it as it does for a target. `ksproxy portforward` never asks for it: it reads the variable, a command of `secrets` or the store, and a missing value is `NAME is not set`; with an `identityFile` it tries the key alone first, and a refused key ends `ssh exited with code 255; the key alone was tried: NAME is not set`. Any other question of ssh (a host key) is asked in its terminal. A tunnel port of a cluster that another program holds is said as `port PORT of its tunnel is already in use`, also when `ksproxy portforward` holds it, and is not taken for a wrong password.

### Through a cluster

For each cluster that a selected target or port goes through, `ksproxy start` runs a second `kubectl proxy`. It is not the proxy of the agent, which is unchanged. The agent never reaches the second one, and `port-forward` stays refused for the agent.

The cluster is one of these:

- **A kubernetes target that is picked** (`"target": "k8s-dev"`, with `--kube k8s-dev` or in the picker). It opens first, as a target, and the second proxy opens once it is open. When it fails, its port forwards are `SKIPPED its cluster k8s-dev is not open`.
- **A kubernetes target that is not picked.** It opens for the port forwards only, as a new cluster does: no row, no proxy of the agent and nothing for the agent.
- **A new cluster** (`"kubeconfig"`). It opens for the port forwards only: its ssh `tunnel`, when it has one, and the second proxy. There is no proxy of the agent, no `proxyPort`, no kubeconfig for the agent, no tool, no line in AGENT.md, no entry in `list_targets` and no record in `session.json`. Its name is the name of its first port forward: its files are `kfw-NAME`, `fwd-NAME.pid`, `tun-NAME` and `fwd-NAME.log`. Two port forwards with the same `kubeconfig` share one cluster. Their `tunnel` must then be the same, else `tunnel: must be the one of portforwards.kubernetes "reports", which has the same kubeconfig: they share one cluster`; the same `tunnel.localPort` in both is no duplicate. A new cluster with the `kubeconfig` of a kubernetes target is refused: `kubeconfig: it is the one of the kubernetes target "k8s-dev": write "target": "k8s-dev"`.

A cluster that is open for the port forwards only checks its version first, as a kubernetes target does: its second proxy lets `GET /version` through too. Its health, close, reconnect and the clean-up after a killed run are those of a kubernetes target, its ssh tunnel included. When it does not answer, its targets and ports are `DOWN its cluster does not answer: if it stays down, run ksproxy reconnect NAME or ksproxy start again`, where `NAME` is the target or port of the line: its reconnect opens the cluster again. A `tunnel.localPort` that another project names is `SKIPPED the forwards of NAME: port PORT is also used by project NAME; give each project its own port`.

- **A socket, not a port.** It listens on a socket file in the private socket folder of the session. Its log is `fwd-NAME.log` in the session folder, where `NAME` is the cluster.
- **Only what the route needs.** It lets through only, for a service, a GET of the service, the list of the pods of its namespace, and the port-forward of a pod of that namespace. For a pod (`POD.SERVICE.NAMESPACE.svc`) it lets through only a GET of that pod and its port-forward, and no pod list. `POST`, `PUT`, `PATCH` and `DELETE` are refused. It runs with `KUBERC` off. The exact paths are in [kubernetes.md](kinds/kubernetes.md#the-second-proxy-for-port-forwards).
- **One stream for each connection.** Each connection of the target opens one stream (a WebSocket with the protocol `v4.channel.k8s.io`) to a port of a pod. The service is asked anew each time. The first ready pod, by name, is taken, and a named target port is looked up in the pod.
- **The login of the kubeconfig must be allowed to do this.** The role it needs is in [kubernetes.md](kinds/kubernetes.md#the-role-that-the-forwards-need). Without it a GET at start fails with `the forwards of k8s-dev: the login of the cluster may not do this; see the role in docs/kinds/kubernetes.md`, or a stream fails with `the route failed: the login of the cluster may not do this; see the role in docs/kinds/kubernetes.md`.
- **Each namespace is asked once at start.** When the second proxy opens, it asks each namespace of the selected port forwards through the cluster, with one GET of the service or the pod of the first one. When the first namespace fails, nothing goes through the cluster. When another one fails, for example because the login may not read there, only its port forwards are `SKIPPED the forwards of k8s-dev: REASON`, and the others open. A reconnect asks again.
- **The stream stays open until either side closes it.** Ending the write does not close the stream: it stays open until the other side or the client closes it. An open stream keeps working after the token of the login ends. A new stream then fails. A stream that is cut in the middle of a message fails with `the cluster broke the stream protocol`.
- **A leftover is cleaned up.** A second proxy left by a `start` that was killed is stopped at the next start, from its pid file `fwd-NAME.pid`, as the proxy of the agent is, and its ssh tunnel is closed. The pid file is written right after the proxy is started, and Ctrl-C while the proxy starts ends that start at once.

**The order at start.** A kubernetes target that is picked opens before the service targets. The table of `start` shows nothing of the way; the `OPENING` entry of the target in the log file ends with `, through portforward NAME`. The rows that can follow:

| Line | When |
|---|---|
| `SKIPPED its cluster k8s-dev is not open` | The kubernetes target was picked, and was skipped or could not open. |
| `SKIPPED the forwards of k8s-dev: the kubectl proxy of the forwards did not start; see fwd-k8s-dev.log` | The second proxy did not start. For a cluster that is open for the port forwards only, and in `ksproxy doctor`, the last lines of the log are shown instead: see [DOCTOR.md](DOCTOR.md#a-target-through-a-cluster). |
| `SKIPPED the forwards of k8s-dev: REASON` | The first GET of the second proxy failed, or the GET of the namespace of the target. `REASON` is any fixed text of the list below except `the service or the pod was not found`, for example `the login of the cluster was refused or failed` or `the login of the cluster may not do this; see the role in docs/kinds/kubernetes.md`. |
| `SKIPPED the route failed: REASON` | The trial through the stream failed, for example when the login may not do `pods/portforward`. |
| `fwd NAME WARN a connection failed: REASON` | Later, a connection of a port for yourself failed. Once a minute at most for each reason. |

The trial is the same fixed read-only check of the kind as for an ssh route. `REASON` is always one of these fixed texts, and never the text of the cluster:

- `the kubectl proxy of the forwards does not answer`
- `the cluster did not answer in time`
- `the login of the cluster was refused or failed`
- `the login of the cluster may not do this; see the role in docs/kinds/kubernetes.md`
- `the service or the pod was not found`
- `the service is of the type ExternalName, which has no pod`
- `the service has no selector, so no pod`
- `the service has no such port`
- `the service has no ready pod`
- `the pod is not running`
- `the pod has no port of the name the service gives`
- `the pod refused the connection on that port`
- `the port of the pod could not be reached`
- `the cluster refused the stream`
- `the cluster broke the stream protocol`
- `the cluster gave an answer that could not be read`

**The certificate.** A target through a cluster that does not check the certificate of its service gets the usual `NO_CERTIFICATE` warning, since the traffic passes the API server and the kubelet. Through a kubernetes target it can get a second warning about the rules of that target: see [SECURITY.md](../SECURITY.md#what-a-portforward-through-a-cluster-changes). A new cluster has no rules, so it gets none.

**While running.** Every health round asks the second proxy of a cluster once, with one GET of the service or the pod of the first route through that cluster, not one for each port forward. When the proxy of a picked kubernetes target is gone, or the login has ended, the target is `DOWN` with `its cluster k8s-dev is down: run ksproxy reconnect k8s-dev`. See [RECONNECT.md](RECONNECT.md#a-target-through-a-cluster).

**In doctor.** `ksproxy doctor` of such a target opens only the ssh tunnel of the cluster, when it has one, and the second proxy. It does not open the proxy of the agent. Without a kind flag or a name, doctor also tests each new server and each new cluster of the port forwards: `fwd orders OK connected`, `fwd reports OK server v1.31.2`, or `FAIL` and the reason without a host or a path. The last line counts them apart: `2 of 2 targets OK; 2 of 2 port forwards OK`. A port forward through a target is tested with that target. See [DOCTOR.md](DOCTOR.md#a-target-through-a-cluster).

**What the agent sees.** Nothing new. The table of `start` does not show the connection of a target (host, port, user, database or URL) or the `to` of a port forward. `list_targets` shows only the kind, name, description, state, rules and limits of a target, never its host, port, database, user or URL, with a port forward as without one. Only `session.json` and the `target_opening` entry of the log file hold those fields, and for a postgres, mysql or redis target with `portforward` the host and the port there come from `to`. The route itself is never shown: not the ssh host, the jumps, the identity file or the options, and, through a cluster, nothing of the place beyond what the target holds. A port forward, a new server and a new cluster add nothing for the agent.
