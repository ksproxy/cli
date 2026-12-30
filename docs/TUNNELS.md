# A service behind a server

Reach a database, a cache or an HTTP API that only a server of yours can reach, with the `tunnel` field on its target. This page lists every rule and every limit.

**Contents**

- [In short](#in-short)
- [Set it up](#set-it-up)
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
- [Port forwards](#port-forwards)

## In short

- **The fix.** A service often listens only on an internal address that a server of yours can reach. `tunnel` makes ksproxy do what you would do by hand with `ssh -L`, inside `ksproxy start`. You write the target as if this machine could reach the service.
- **One connection per first server.** Every target behind the same `host` shares one ssh connection.

> [!WARNING]
> Every server on the route can read and change the traffic, unless the target checks the certificate of the service. See [Who can read the traffic](#who-can-read-the-traffic).

## Set it up

1. Write the target as if this machine could reach the service. Add `tunnel` with the first server as `host`:

   ```json
   {
     "name": "orders",
     "credentials": { "uri": { "from": "secret", "key": "ORDERS_MONGO_URI" } },
     "database": "shop",
     "tunnel": { "host": "bastion1" },
     "allow": ["find orders"]
   }
   ```

2. If the last server needs a key that is stored on the first server, add the ssh command that uses it under `jumps` ([JUMPS.md](JUMPS.md)):

   ```json
   {
     "name": "orders",
     "credentials": { "uri": { "from": "secret", "key": "ORDERS_MONGO_URI" } },
     "database": "shop",
     "tunnel": {
       "host": "bastion1",
       "jumps": ["ssh -i .ssh/app_key opsuser@192.0.2.10"]
     },
     "allow": ["find orders"]
   }
   ```

3. Test a rule. Nothing is opened and no route is tried: `ksproxy check mongo orders '{"find":"orders"}'` prints `ALLOWED by rule: find orders`.
4. Try the route, then close it again: `ksproxy doctor --mongo orders`
5. Open it: `ksproxy start --mongo orders`. ssh may ask for a password or a passphrase in this terminal.

## How a tunnel must be written

| Field | Detail |
|---|---|
| `tunnel` | Optional object on a `postgres`, `mysql`, `oracle`, `redis`, `mongodb`, `http`, `elasticsearch`, `rabbitmq`, `cassandra`, `mssql` or `sqlite` target. Unknown keys are an error. |
| `host` | Required. The first server, as the `host` of an ssh target: a name from your ssh configuration, or a login and an address such as `deploy@192.0.2.10`. |
| `jumps` | Optional. 0 to 5 ssh commands, in order ([JUMPS.md](JUMPS.md#how-a-jump-must-be-written)). A `~` is refused: a path without a leading `/` starts in the home folder of that login on the server before the jump. |
| `options` | Optional. 1 to 16 settings `Key=Value` for `host` ([ssh](kinds/ssh.md#the-fields)), such as `["Port=2222", "StrictHostKeyChecking=accept-new"]`. |
| `credentials` | Optional. The key file and the login password of `host`, in the table below. |

| Key of `tunnel.credentials` | Takes |
|---|---|
| `identityFile` | Optional. The key for `host`, from any of [the four sources](SECRETS.md#the-four-sources) ([Your own key and ssh settings](kinds/ssh.md#your-own-key-and-ssh-settings)). The jumps do not use it: a jump names its own key with `-i`. |
| `password` | Optional. The login password of `host`, from one of [the four sources](SECRETS.md#the-four-sources) ([A saved password](kinds/ssh.md#a-saved-password); a key is the better way). The jumps get no field: their ssh runs on the servers, in batch mode. |

Old fields: `tunnel.identityFile` and `tunnel.passwordEnv` still work with a warning until 1.0: [The old fields](SECRETS.md#the-old-fields).

- **The key can be any source,** such as `{ "from": "secret", "key": "SHOP_SSH_KEY" }` after `ksproxy secrets set SHOP_SSH_KEY --from-file ~/.ssh/shop_key` ([Files as secrets](SECRETS.md#files-as-secrets)).

- **No port is written.** The service address is the one the target already has. For `sqlite` see [A client on a server](#a-client-on-a-server); more in the fold below.
- **IPv6 only without jumps.**

> [!IMPORTANT]
> **Targets that share a `host` must agree.** In one inventory every target with the same `tunnel.host` must give the same `identityFile` (the same file after `~/` is expanded, or the same other source), the same `options` (the same settings in the same order) and the same password source, or all must leave them out. Otherwise the inventory is refused. An old `passwordEnv` and a new `password` do not count as the same source, so move those targets together.

```json
{
  "targets": {
    "mongodb": [
      {
        "name": "orders",
        "credentials": { "uri": { "from": "secret", "key": "ORDERS_MONGO_URI" } },
        "database": "shop",
        "tunnel": { "host": "bastion1", "credentials": { "identityFile": { "from": "file", "key": "~/.ssh/shop_key" } } },
        "allow": ["find orders"]
      },
      {
        "name": "carts",
        "credentials": { "uri": { "from": "secret", "key": "CARTS_MONGO_URI" } },
        "database": "shop",
        "tunnel": { "host": "bastion1", "credentials": { "identityFile": { "from": "file", "key": "~/.ssh/shop_key" } } },
        "allow": ["find carts"]
      }
    ]
  }
}
```

> [!TIP]
> Two servers on one address with different ports need two names in your ssh configuration, each with its own `Port`, used as two `tunnel.host` values. ssh targets and Kubernetes tunnels have a connection of their own and are not part of this rule.

<details>
<summary>The service address, other rules, and exact texts of the refusals</summary>

- **The service address** is the `host` and `port` of a postgres, mysql, oracle, redis, cassandra or mssql target, the one host of a mongodb connection string, and the host and port of the URL of an http, elasticsearch or rabbitmq target (`baseUrl` or `url`). A URL with no port means 80 for `http` and 443 for `https`. No port is written in the `tunnel`.
- **Other rules do not change.** `allow`, `block` and the rest work as without a tunnel.
- **IPv6.** An IPv6 service address is allowed only without `jumps`: in a nested command its brackets would be shell characters.
- **Not the kubernetes `tunnel`.** The `tunnel` of a `kubernetes` target is another field with the same name (`host`, `localPort` and `remote`). It is not changed.

- Different key source, `options` or password source behind one `host`: `KIND "NAME": tunnel: every target behind HOST must give the same tunnel.credentials.identityFile, tunnel.options and tunnel.credentials.password, or none (they share one connection)`. When one of the two targets wrote an old field, the names are `identityFile, options and passwordEnv`.
- An old `passwordEnv: "P"` and a secret `P` behind one `host`: that text with the old names, then `; the old field with "P" and the secret "P" are not the same: the old field reads the variable first`
- A `tunnel` on a kind that cannot use one: `this kind cannot use a tunnel`
- A `~` in a jump: `tunnel.jumps[0]: "~" is refused; a path without a leading "/" starts in the home folder of that login`

</details>

## What is sent

The first server is opened once with ssh, as for an ssh target. For each connection to the service, ksproxy runs one more `ssh` that uses only that shared connection (`SOCKET` below is its socket, in ksproxy's socket folder).

- **That ssh reads nothing of yours.** It reads no ssh configuration, loads no key, asks for no password and opens no connection of its own.
- **The jump words are your text,** with `-T`, `-e none`, `-o BatchMode=yes` and `-o ConnectTimeout=10` added, as for the `jumps` of an ssh target (which also get `-e none`).
- **The service address after `-W` is built by ksproxy** and checked again: a name or an IPv4 address and a port, or `[IPv6]:port` without jumps.

> [!IMPORTANT]
> Nothing the agent writes is ever part of these commands.

Without jumps, the first server connects to the service (`-W` is a plain byte stream):

```text
ssh -F /dev/null -o ControlPath=SOCKET -o ControlMaster=no -o HostName=ksproxy.invalid -o ProxyCommand=/usr/bin/false -o BatchMode=yes -o UserKnownHostsFile=/dev/null -o IdentityAgent=none -o IdentitiesOnly=yes -o IdentityFile=/dev/null -o PubkeyAuthentication=no -o PasswordAuthentication=no -o KbdInteractiveAuthentication=no -W 10.0.0.5:27017 -- ksproxy-tunnel
```

<details>
<summary>The isolation options, and the commands with one and two jumps</summary>

`-F /dev/null`, `HostName=ksproxy.invalid`, `ProxyCommand=/usr/bin/false`, `IdentityAgent=none`, `IdentityFile=/dev/null` and the options that turn off every login method keep that ssh from reading your ssh configuration, loading a key, asking for a password or opening a connection of its own.

With one jump `ssh -i .ssh/app_key opsuser@192.0.2.10`, the first server runs the jump, and `-W` goes before the last server:

```text
ssh -F /dev/null -o ControlPath=SOCKET -o ControlMaster=no -o HostName=ksproxy.invalid -o ProxyCommand=/usr/bin/false -o BatchMode=yes -o UserKnownHostsFile=/dev/null -o IdentityAgent=none -o IdentitiesOnly=yes -o IdentityFile=/dev/null -o PubkeyAuthentication=no -o PasswordAuthentication=no -o KbdInteractiveAuthentication=no -T -e none -- ksproxy-tunnel 'ssh -T -e none -o BatchMode=yes -i .ssh/app_key -o ConnectTimeout=10 -W 10.0.0.5:27017 opsuser@192.0.2.10'
```

With two jumps, `ssh -i .ssh/key1 user1@192.0.2.10` and `ssh -i .ssh/key2 user2@192.0.2.20`, each jump is nested after the `--` of the one before it:

```text
ssh -F /dev/null -o ControlPath=SOCKET -o ControlMaster=no -o HostName=ksproxy.invalid -o ProxyCommand=/usr/bin/false -o BatchMode=yes -o UserKnownHostsFile=/dev/null -o IdentityAgent=none -o IdentitiesOnly=yes -o IdentityFile=/dev/null -o PubkeyAuthentication=no -o PasswordAuthentication=no -o KbdInteractiveAuthentication=no -T -e none -- ksproxy-tunnel 'ssh -T -e none -o BatchMode=yes -i .ssh/key1 -o ConnectTimeout=10 user1@192.0.2.10 -- ssh -T -e none -o BatchMode=yes -i .ssh/key2 -o ConnectTimeout=10 -W 10.0.0.5:27017 user2@192.0.2.20'
```

</details>

## The order at start and in doctor

1. **The inventory is read.** The route is checked: the grammar of `host` and `jumps`, and what the kind refuses without a secret (a mysql target with `"tls": "verify"`). A broken route is an inventory error.
2. **The first servers open, one at a time,** before the first target that has a route. Each different `host` is opened once, and every target that names it shares that connection. A password is asked once per server.
3. **Then each target:** its service address (`tunnelTo`); for postgres, mysql, oracle, cassandra, mssql and mongodb the loopback port; a trial (the kind's own fixed read-only check, such as `select 1`, `PING` or `ping`, once through the tunnel); then the kind's `open`.
4. **A target that fails is `SKIPPED`** (`FAIL` in `doctor`) with a reason: ssh's failure, the route, the service, or the refusal of the kind, such as the ones under [What each kind does](#what-each-kind-does). When a first server cannot be opened, every target behind it is `SKIPPED` with ssh's failure, usually `ssh exited with code N`.
5. **While running,** the health check asks the shared connection first ([When the shared connection drops](#when-the-shared-connection-drops)).
6. **At Ctrl-C,** each target's kind is closed, then its loopback port and its ssh children, then every shared connection. `ksproxy doctor` closes the same things before it removes its temporary folder.

- **Shared per run:** inside one `start`, or one project of one `doctor` run. `ksproxy doctor` skips a project that has a live session. `ksproxy check` opens nothing.
- **The trial time** is 10 seconds for the first server and for each jump, and 10 seconds more.

> [!IMPORTANT]
> The way out that a failed TLS check gives (postgres, mysql, oracle, cassandra and mssql) names the target's fields and host name, never the route or the loopback port.

- **The log.** The audit log entry `target_opening` ends with `, through bastion1` or `, through bastion1, then 1 jump`. The `OPENING` row in the terminal shows the target's description and never the route.

<details>
<summary>Why a target is SKIPPED: the reasons and their exact texts</summary>

| Reason | Meaning |
|---|---|
| `ssh exited with code N` | The first server could not be opened. What ssh printed is in your terminal. Another failure of that ssh: `the connection did not stay open`. |
| `identity file not found: "PATH"`, `identity file is not a regular file: "PATH"` | The key file is missing. ssh did not run. |
| `the route failed: ...` | The trial ended with an ssh error, such as a wrong jump key, a refused jump or a server that forbids forwarding. |
| `the server did not answer through the tunnel: ...` | The route worked, but the service gave no answer, or the check failed. |
| `the loopback port could not be opened: ...` | No port for the client. |
| The refusal of the kind | Such as the ones under [What each kind does](#what-each-kind-does). |
| `the address of the server could not be found`, `the server address must be host:port or [IPv6]:port`, `an IPv6 server address cannot be used with jumps` | The target gives no address that a tunnel can use. |

- **In `ksproxy doctor`** a failed first server is a `FAIL` line with `its first server failed:` before that text, and names no host.
- **A password, a key file and no value,** where `start` cannot ask (no terminal, doctor): the first server is tried with the key alone, in batch mode. With a `secret` source, a refused key ends `ssh exited with code 255; the key alone was tried: tunnel.credentials.password: secrets NAME is not set; run ksproxy secrets set NAME`. Without a key file, the targets behind it are `SKIPPED` with `tunnel.credentials.password: secrets NAME is not set; run ksproxy secrets set NAME`.
- **A typed password** is remembered as soon as that login works, before the targets behind it have opened. A password is looked up once per server.
- **The route failed.** What follows is ssh's own text, on one line, at most 300 characters. Or it is ksproxy's own reason when no connection could be made (`the shared connection is not open`, or a limit of connections with jumps). Or, when the trial failed with no word from ssh and the shared connection no longer answers its check: `the shared connection of its tunnel does not answer`.
- **A `sqlite` target** reaches no service: its reason is the text of the failed check as it is (see [A client on a server](#a-client-on-a-server)).
- **TLS on postgres, mysql, oracle, cassandra and mssql.** With `"tls": "verify"` or `"require"`, the reason is the one the target gets without a tunnel when TLS fails, such as `the server does not offer TLS`. The same way out stands on a line of its own just before it, never cut to the width of the terminal (see "TLS" under [postgres](kinds/postgres.md)). A route that failed in the same trial is still `the route failed: ...`.
- **The trial of each http kind.** An `http` target sends `OPTIONS *` on plain http (a request with no path and no credential; any reply that starts with `HTTP/` is an answer), and only the TLS handshake on https, with the certificate checked against the real host. An `elasticsearch` target sends `GET /_cluster/health` and a `rabbitmq` target `GET /api/whoami`, the fixed request of its `ksproxy doctor` check, with its credential, through the tunnel.
- **The `OPENING` row** of such a target shows at once, when its own open begins (after the first server is open).

</details>

## Ports

- **No port is written.** For postgres, mysql, oracle, cassandra, mssql and mongodb the client is a program, so `start` listens on `127.0.0.1` with a port that the system chooses in that one step. A client gets only the number `127.0.0.1`, never `localhost`.
- **No port at all** for `redis`, `http`, `elasticsearch` and `rabbitmq`: ksproxy's own code uses the ssh stream as its socket.
- **Open only while needed.** The port accepts a connection only while an open, a check or a call of that target is running, and is closed after those calls have ended.
- **The agent decides how long.** One call can run up to 600 seconds (and a second more before it is given up), and calls can overlap.

> [!IMPORTANT]
> ksproxy writes the port to no file of the session: not `session.json`, not `AGENT.md`.

> [!NOTE]
> A client program's own error text can name the port. In a call that text is part of the answer to the agent, and the output of a call is never logged. When the trial at `start` fails, it is in the `SKIPPED` line, in your terminal and in the log; the port is closed by then.

<details>
<summary>Closing, ports that are not checked, and a kill</summary>

- **A connection is closed** when the ones that were running when it was made have ended, also when later calls still run.
- **Not in the checked list.** These ports are not in the list of ports that ksproxy checks across inventory files. The kubernetes `proxyPort` and `tunnel.localPort` are unchanged.
- **After SIGKILL** the port is gone with the process, and the ssh children end when their streams close. The shared connection stays until the next `ksproxy start`, `doctor` or `portforward`, of any project, which ends every program that the killed run started and says so: `stopped 2 programs that an earlier session left: ssh (pid 4120), node (pid 4133)`. A helper that such a program had started, and that outlived it, is not ended: a `WARN` line names it, but not for what a `kubectl proxy` of an agent started, such as the browser of a login, which is left alone. A list from another computer or container that shares the home folder is left alone too.

</details>

## What each kind does

| Kind | Through a tunnel |
|---|---|
| `postgres` | `psql` gets `PGHOSTADDR=127.0.0.1` and the loopback port. `--host` stays the real name, so `"tls": "verify"` still checks the certificate against it. |
| `mysql` | The client gets `--host=127.0.0.1 --port=PORT --protocol=TCP`. Both clients check the certificate's name against that address, so `"tls": "verify"` is refused in the inventory, and so is a `caFile`, which only `verify` uses. Leave `tls` out (`prefer`) or write `"tls": "require"` where your client supports it. |
| `oracle` | `sqlplus` gets `127.0.0.1` and the loopback port in its connect text, on standard input. With `tls`, ksproxy connects to that port and checks the real name, so `verify` works. |
| `mssql` | `sqlcmd` gets `-S tcp:127.0.0.1,PORT` and `--server-name` with `host`, under which it logs in and checks the certificate, so `"tls": "verify"` works. |
| `redis` | The ssh stream is the socket. With `tls`, the handshake runs over that stream and the certificate is still checked against the real host. |
| `mongodb` | The host of the connection string is replaced as text by `127.0.0.1:PORT`, and `directConnection=true` is set. `serverSelectionTimeoutMS=30000` is added unless you write one: otherwise `mongosh` would wait only 2 seconds for an address on this machine. |
| `http`, `elasticsearch`, `rabbitmq` | The ssh stream is the socket of each request. No port is opened. The `Host` header is the real host of the URL. With `https`, the TLS handshake runs over the stream and the certificate is checked against the real host. Plain `http` is allowed, and then [the servers on the route can read the traffic](#who-can-read-the-traffic). A proxy of the environment (`NODE_USE_ENV_PROXY`) is never used for a tunnelled request. |
| `sqlite` | No service is reached: `sqlite3` runs on the last server. Read-only only. See [A client on a server](#a-client-on-a-server). |
| `cassandra` | `cqlsh` connects to the loopback port. With `tls`, ksproxy connects through the tunnel and `verify` checks the certificate against `host`. |
| `kafka`, `command`, `mcp` | Not supported. Kafka brokers tell clients their own addresses. |

```json
{
  "name": "shop-db",
  "host": "10.0.0.5",
  "port": 5432,
  "database": "shop",
  "tls": "verify",
  "credentials": { "user": "readonly", "password": { "from": "secret", "key": "SHOP_DB_PASSWORD" } },
  "tunnel": { "host": "bastion1" },
  "allow": ["select count(\\*) from orders"]
}
```

<details>
<summary>Connection strings, mongodb strings, and exact texts</summary>

- **With `credentials.uri`** (`postgres`, `mysql`, `redis`) the target is written as without a tunnel: the string names the service as this machine would reach it, and is read when the target opens. The name and port of postgres, the host and port of mysql, and the real host and port of redis are those of the string. `rediss://` works (the entry still needs `"tls": true`).
- **A bad string skips the target** before any tunnel is made, with the texts of the kind's page: a string that cannot be read, or that asks for more TLS than the entry gives.
- **mysql, a checked certificate in a string** (`sslmode=verify-full`, `ssl-mode=VERIFY_IDENTITY`) skips a `mysql` target with a tunnel, as `"tls": "verify"` is refused there: `a checked certificate is not possible through a tunnel; name "tls": "require" or "prefer" to accept less`
- **`localhost` on mysql is kept.** Without a tunnel it is refused, since the client would use the local socket. Through a tunnel the client connects over TCP, and the route goes to `localhost` as the last server sees it.
- **A reconnect reads the string again.** It may name another server; the route then goes to it, and `ksproxy reconnect` says `now connects to another server (credentials.uri (secret SHOP_DB_URI) changed)` for a `secret` source.
- **mongodb options.** Any `directConnection` option is replaced by `directConnection=true`, empty options are dropped, and a `/` is added when the string has no path. `serverSelectionTimeoutMS=30000` is the driver's own wait of 30 seconds for the server: any spelling of the name counts as written, a value you write is kept, and the default of `mongosh` (2 seconds) is too short for a route with jumps. The rest is kept as written.
- **A mongodb string that is refused** when the target opens (`SKIPPED`), with a reason: `mongodb+srv`, no host, several hosts, a socket or percent-encoded host, any TLS option (a name that starts with `tls` or `ssl`), `loadBalanced`, a proxy option (a name that starts with `proxy`), an `@` that is not percent-encoded other than the one before the host, or a `/` in the user information that is not percent-encoded. An IPv6 host is refused with jumps. These are checked when the target opens because the connection string is a secret that the inventory does not hold.
- **A kind that cannot use a tunnel:** `this kind cannot use a tunnel`

</details>

## A client on a server

A `sqlite` target does the opposite of the other kinds: its database file is on the last server of the route, so ksproxy runs the client `sqlite3` there. The route only carries the run. Only `sqlite` works this way: no `command` or other client runs on a server.

```json
{
  "name": "shop-file",
  "file": "/srv/shop/data.db",
  "tunnel": { "host": "web1" },
  "description": "shop data on web1, read only",
  "allow": ["select count(\\*) from orders"]
}
```

| Where | What runs |
|---|---|
| This machine | `ksproxy start` and one `ssh` for each call. It reads nothing of the file. |
| The first server, and each jump | The shared connection, or one `ssh` that the jump starts. |
| The last server | `sqlite3 -init /dev/null -safe -bail -batch -readonly /srv/shop/data.db`, as the login that the route ends with. The file is read there. |

- **Same field, same grammar,** the same shared connection per first server, and a dropped connection stays down until a reconnect or a new `ksproxy start`.
- **The statement goes on standard input.** It is never part of a command line, so no text of the agent reaches a shell on the way.
- **The server needs `sqlite3` 3.37 or later** on the `PATH` of the login that the route ends with, since `-safe` came with 3.37. It is always called `sqlite3` there: `KSPROXY_SQLITE3` names only the client of this machine.
- **Trial and health check run on the server:** `sqlite3 -init /dev/null --version`, then `select 1`, through the route; the health check repeats `select 1` every 30 seconds. A failure is `SKIPPED` (`FAIL` in `doctor`).
- **Limits.** Each run counts as one session on the first server, with or without jumps: at most 6 runs open at once for one target, and 8 runs and connections with jumps together over one shared connection ([Limits](#limits)).

> [!IMPORTANT]
> **Read-only only.** `"readOnly": false` together with a `tunnel` is an inventory error. When the connection breaks in the middle of a statement, `sqlite3` gets the end of its input and runs the part that it received, so `delete from t where id = 5` could run as `delete from t`. ksproxy never adds text around the statement, so `-readonly` is always given.

> [!IMPORTANT]
> **Refused words and a hidden error.** Each word of the command line is checked before anything starts: letters, digits and `_ . / : @ % + = , -`, and not a word that zsh rewrites (one that starts with `=`, or holds `==` or `:=`). A word that fails the check is an error before any ssh starts, and the message holds no word. A jump that uses `-J`, or `ProxyJump` in any letter case, in the same word or the next one, is refused: that ssh would start one more ssh of its own, which gets no `LogLevel`. List each server in `jumps` instead. (A stream, which a service kind uses, may still use them.) A run whose ssh ended with code 255 gets a fixed text in place of its standard error, because the text of an ssh on the route can name a server.

> [!WARNING]
> **A remote program can keep running after a time limit** (or an output limit, or a stop of `ksproxy start`). ksproxy ends the `ssh` on this machine, but the ssh has no pty, so no hang-up signal reaches `sqlite3` on the server. It cannot change the file (`-readonly`), but it can use the server for a while.

> [!WARNING]
> **A server's own ssh configuration can start a program.** The `ssh` that a jump runs reads that server's own ssh client configuration, not yours and not ksproxy's isolation. A `ProxyJump`, `ProxyCommand`, `LocalCommand` or `Match exec` there can start a child process, and its standard error reaches the answer. ksproxy cannot see or change it. Use servers whose ssh client configuration you control, and keep it free of these.

> [!WARNING]
> **Every server on the route can read and change the statement, the answer and the command line of the next hop,** and the last server holds the file.

<details>
<summary>The command lines, more rules and exact texts</summary>

- **The statement** is not changed: ksproxy adds no `BEGIN`, no `COMMIT`, no `;` and no newline. `-init /dev/null` stops `sqlite3` from reading a `.sqliterc` of that login.
For each call, ksproxy runs one `ssh` that uses only the shared connection of the first server. The isolation options are those of [What is sent](#what-is-sent), with `-o LogLevel=ERROR` right after `BatchMode=yes` on this ssh and on every jump. The words of the command follow `ksproxy-tunnel`. Without jumps:

```text
ssh -F /dev/null -o ControlPath=SOCKET -o ControlMaster=no -o HostName=ksproxy.invalid -o ProxyCommand=/usr/bin/false -o BatchMode=yes -o LogLevel=ERROR -o UserKnownHostsFile=/dev/null -o IdentityAgent=none -o IdentitiesOnly=yes -o IdentityFile=/dev/null -o PubkeyAuthentication=no -o PasswordAuthentication=no -o KbdInteractiveAuthentication=no -T -e none -- ksproxy-tunnel sqlite3 -init /dev/null -safe -bail -batch -readonly /srv/shop/data.db
```

With the jump `ssh -i .ssh/app_key opsuser@192.0.2.10`, the first server runs one nested command, and the words of the client come after the last `--`:

```text
ssh -F /dev/null -o ControlPath=SOCKET -o ControlMaster=no -o HostName=ksproxy.invalid -o ProxyCommand=/usr/bin/false -o BatchMode=yes -o LogLevel=ERROR -o UserKnownHostsFile=/dev/null -o IdentityAgent=none -o IdentitiesOnly=yes -o IdentityFile=/dev/null -o PubkeyAuthentication=no -o PasswordAuthentication=no -o KbdInteractiveAuthentication=no -T -e none -- ksproxy-tunnel 'ssh -T -e none -o BatchMode=yes -o LogLevel=ERROR -i .ssh/app_key -o ConnectTimeout=10 opsuser@192.0.2.10 -- sqlite3 -init /dev/null -safe -bail -batch -readonly /srv/shop/data.db'
```

- **The words of the command line** are only words of ksproxy and of you: `sqlite3`, its fixed flags and the file come from the kind and the inventory. `file` is already limited to plain characters, so each shell on the way reads it as it is written.
- **The trial** runs before anything of this machine is reached. The audit log entry `target_opening` ends with `, through web1`.
- **The health check** with jumps is a full ssh login on every hop after the first server, every 30 seconds. The target is `DOWN` with `select 1 did not answer` when it fails, and `UP` with `select 1 answers again` when it answers again. Without `-v`, the terminal of `start` shows `DOWN` and `UP` alone ([the log](COMMANDS.md#the-log)).
- **Run limits.** With jumps each run is a full ssh login on every hop after the first server. The time limit and the output limit are those of every kind: the output limit stops the `ssh` of the run. `at most 6 runs may be open at once for one target` and `at most 8 runs and connections with jumps may be open at once over one shared connection`.
- **What the agent sees of a failed run.** A run whose ssh ended with code 255 gets the fixed text `the route to the server failed, or the program there stopped with exit code 255`. A run that the time limit ended shows no standard error, and the first line of the answer says `timed out after N seconds` (N is the time limit). A run that a stop of `ksproxy start` ended gets a refusal that says the session did not answer. Every other standard error is the client's own.
- **Trial: program not found.** `sqlite3 was not found on the server` (exit code 127 and a first line of error that names `sqlite3` and says `not found`). Any other code 127, such as `ssh` missing on a jump server or a `sqlite3` that cannot load its libraries, gives its first line.
- **Trial: version too old.** `-safe needs sqlite3 3.37 or later (found 3.31.1)`
- **Trial: failed route.** `the route failed: ...`, as for a service.
- **Trial: any other failure** of `sqlite3` is its first line of text. When it printed nothing: `sqlite3 --version exited with code N` for the version step and `sqlite3 exited with code N` for `select 1`.
- **A read-write sqlite target with a tunnel.** `"readOnly": false cannot be used through a tunnel: a statement cut short on its way to the server would still run, so a file on a server is read-only`

</details>

## What each server needs

- **The last server** must allow TCP forwarding (`AllowTcpForwarding yes` or `local` in its `sshd_config`) and must reach the service. With jumps, the last server is the last jump.
- **The other servers** need no forwarding, except one that a jump names with `-J` or `-o ProxyJump=...`: it forwards as a last server does, and the server that runs that jump needs an OpenSSH client 7.3 or later.
- **A server that runs a jump** needs to run a command, an OpenSSH client 5.4 or later, and a POSIX shell.
- **For a `sqlite` target** the last server needs no TCP forwarding: it runs `sqlite3`, version 3.37 or later, and every server before it runs a command, as above.
- **A key that a jump uses** must work without a prompt: no passphrase, and the host key already known on the server before the jump.

## Keys limited on the servers

Limit the key in `authorized_keys` on the first server, so that it can do no more than the tunnel. ksproxy's end-to-end tests try both forms below against a real sshd.

**Without jumps,** allow only the forwarding to the service, and no command. Write the host exactly as the target writes it:

```text
restrict,port-forwarding,permitopen="10.0.0.5:27017",command="/bin/false" ssh-ed25519 AAAA... ksproxy
```

`restrict` alone still lets the key run commands on the server. `command=` stops that, and the forwarding still works.

**With jumps,** the first server runs one command. Force exactly that command; it is the text that ksproxy sends after `ksproxy-tunnel` (see [What is sent](#what-is-sent)):

```text
restrict,command="ssh -T -e none -o BatchMode=yes -i .ssh/app_key -o ConnectTimeout=10 -W 10.0.0.5:27017 opsuser@192.0.2.10" ssh-ed25519 AAAA... ksproxy
```

> [!IMPORTANT]
> **Such a line limits the key for one route.** One shared connection per first server serves every target behind it, with one key (see [How a tunnel must be written](#how-a-tunnel-must-be-written)). Without jumps, write one `permitopen=` for the address of each target.
>
> With jumps, a forced command serves exactly one route: the server runs it whatever ksproxy sends. A second target with jumps through the same first server would reach the first target's service, without an error when both speak the same protocol. Give each such route a key of its own: a `Host` name of its own with its own `IdentityFile` in your ssh configuration, used as that target's `tunnel.host`.

> [!WARNING]
> Do not use a limited key for an ssh target.

> [!NOTE]
> ksproxy cannot see or check these lines on your servers. Try the route with `ksproxy doctor` after you change them.

## Who can read the traffic

> [!WARNING]
> **Every server on the route can read and change the traffic, unless the target checks the certificate of the service:** each server decrypts and encrypts again. That includes a password sent in clear and the read-only setting that a SQL client sends at the start.

- **The certificate is checked** for postgres with `"tls": "verify"`, for redis with `tls`, and for an `http`, `elasticsearch` or `rabbitmq` target with an `https` URL.
- **In every other case** the servers on the route can read and change the traffic. A mongodb target through a tunnel is always such a case, because TLS options are refused there. So is an http, elasticsearch or rabbitmq target with a plain `http` URL, which is allowed.
- **TLS stays your choice.** ksproxy never requires it, with a tunnel or without one.

## When the shared connection drops

The health check asks the shared connection of a target first, on every round. While that check fails:

- **The target is `DOWN`,** with the line `the shared connection of its tunnel does not answer; if it stays down, run ksproxy reconnect web1 or ksproxy start again`, where `web1` is the name of the target. Without `-v`, the terminal of `start` shows `DOWN` alone ([the log](COMMANDS.md#the-log)).
- **A new call is refused** with `the connection to this target is down`, and new connections to its loopback port are closed at once. A running call fails with its client's own error.

> [!IMPORTANT]
> ksproxy never opens a shared connection again by itself and never asks for a password in the middle of a session. A dropped connection fails every later check, and its targets stay `DOWN` until you run [`ksproxy reconnect`](RECONNECT.md) for one of them, or `ksproxy start` again. Every other target behind that first server goes `DOWN` at its own next health check; until then a call to it fails with its client's own error.

A reconnect of one target behind a first server, for example `ksproxy reconnect orders`, first checks the shared connection:

1. **It answers:** it is kept. It is not closed and no new one is opened, and the other targets behind that first server are not touched.
2. **It does not answer:** it is closed and a new one is opened, once (also for two reconnects at the same time). Then the target is opened again. The other targets behind it come back `UP` at their own next health check.
3. **The new connection cannot be opened:** the reconnect ends `SKIPPED` with the reason, such as `ssh exited with code 255`, as at `start`.

> [!IMPORTANT]
> A password value that a server refused is never sent again to that server (the same password name or source, `host`, `User` and `Port`) in the same `start`, whether an ssh target, a cluster tunnel or a service tunnel uses it. A reconnect may try it again.

> [!NOTE]
> A first server that needs a typed password or passphrase is not opened again by a reconnect: ssh cannot ask there. The reconnect ends `SKIPPED`; run `ksproxy start` again. With `credentials.password` the value is looked up again and used instead.

<details>
<summary>Rare cases of a reconnect, and exact texts</summary>

- **A check that passes again.** When a later check passes, for example after one that was too slow, calls and the loopback port work again, and the target's own state is asked as for any other target. It is `UP` again, with the same line as other targets that come back, only when its own state is up too. When the state is down, it stays `DOWN` and no new line is written.
- **First server not opened at `start`.** Every target behind it was skipped. A reconnect of one of them opens the connection and that target; the others stay skipped until their own reconnect.
- **No questions.** The reconnect runs with `-o BatchMode=yes` before the `options` of the route, and, with OpenSSH 8.4 or later, an ssh that it starts for a `ProxyJump` cannot ask either. What ssh writes still shows in the terminal of `start`.
- **With a password,** the reconnect looks the value up again ([At a reconnect](SECRETS.md#at-a-reconnect)) and gives it once to the ssh of the shared connection, without `-o BatchMode=yes`. Any other question ends the login: `ssh asked a question that a reconnect cannot answer`. With a key file and no value found, the key alone is tried.
- **After a stop was asked,** a reconnect starts no new ssh for a shared connection and does not open its target, and an ssh of a reconnect that is still connecting is ended at once.

</details>

## Limits

| Limit | Value |
|---|---|
| Open connections per target that has a loopback port | At most 16. A connection that is closing, for at most about a second, is not counted. |
| Connections with jumps over one shared connection, all its targets together | At most 8. |
| Connections with jumps for one target | At most 6. |
| Connect time of each hop | 10 seconds, unless you set `-o ConnectTimeout=...`. |

Beyond a limit a connection is refused or closed.

- **The first server's own setup is trusted,** as for `jumps`: a start-up file that prints text breaks the stream. The trial at `start` shows it.
- **Jumps cost a login on every hop.** The bytes of every connection pass through `ksproxy start`. Every connection to the loopback port of a target with jumps is one session on the first server and starts its own ssh login on every hop after it. Many short connections in a row start as many logins, and a call takes that much longer. This holds for every route with jumps, for service kinds and for `sqlite`.
- **No connection is reused for http kinds.** Every call to an `http`, `elasticsearch` or `rabbitmq` target opens its own connection through the tunnel and closes it after the reply.

> [!IMPORTANT]
> **The agent learns nothing of the route.** It is not in `list_targets`, `AGENT.md`, `session.json`, a refusal or the entry of a call in the log. The terminal of `start`, `ksproxy doctor` and `ksproxy reconnect` do not name the first server or a jump in their own texts; what ssh itself prints is shown as it is. The `OPENING` entry of the audit log file keeps the route, such as `through bastion1, then 1 jump`.

> [!NOTE]
> Two things can still reach the agent in an answer: the error text of a client program can name `127.0.0.1` and the loopback port, and the service can tell its client the address of the last server. Who can reach the loopback port and the shared connection's socket: see [SECURITY.md](../SECURITY.md#what-is-not-in-scope).

<details>
<summary>Rare cases and the exact text of the jump limit</summary>

- **A jump's `-i` path is read on the server** before that jump.
- **Jumps and `http` kinds.** With jumps each call to an `http`, `elasticsearch` or `rabbitmq` target pays the full ssh login of every hop, and a call takes that much longer.
- **The socket of a shared connection** is in the socket folder under the prefix `tnl-`. The length limit of an ssh socket path is checked before anything opens, and so is a clash of two hosts on one socket; either is an error that says so.
- **Why 8 and 6.** The 8 keeps under the 10 sessions that sshd allows by default on one connection. The 6 keeps 2 places for the other targets behind that first server while a local process makes many connections to the port of one target, but two busy targets together can still fill all 8.
- **`-J` and `ProxyJump`.** A jump may use `-J` or `-o ProxyJump=...`, as the `jumps` of an ssh target may. The jumps of a `sqlite` target may not.
- **The jump limit text:** `at most 6 connections with jumps may be open at once for one target`

</details>

## Port forwards

A `tunnel` is written on each target. A port forward is written once, in the section `portforwards`, and named by one or more targets, or opened as a port for yourself. It is also the way to reach a service inside a Kubernetes cluster, which a `tunnel` cannot do.

Everything about `portforwards` is in [PORTFORWARDS.md](PORTFORWARDS.md).
