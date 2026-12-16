# Checking your targets with doctor: exact rules

The README has the short version. This page lists every check, message and limit of `ksproxy doctor`. What it changes for security is in "What local listed programs and `ksproxy doctor` change" in [SECURITY.md](../SECURITY.md#what-local-listed-programs-and-ksproxy-doctor-change).

`ksproxy doctor` tells you, target by target, whether your inventory still works: the credential is there, the target can be reached and opened, and one harmless read succeeds. It changes nothing on any target.

When `ksproxy start` fails, run the same line again with `doctor` in place of `start`, and without `--log-format` or `--portforward`. `start` stops at the first problem; doctor goes on and shows all of them in one run.

**Contents**

- [Arguments](#arguments)
- [The pre-checks of `start`](#the-pre-checks-of-start)
- [Each target](#each-target)
- [A target through a cluster](#a-target-through-a-cluster)
- [Port forwards with a new server or cluster](#port-forwards-with-a-new-server-or-cluster)
- [Output](#output)
- [A project with a running session](#a-project-with-a-running-session)
- [What it writes, and what it contacts](#what-it-writes-and-what-it-contacts)

## Arguments

- **Those of `ksproxy start`, but not `--log-format` or `--portforward`:** `--project` (one name or a list), `--all`, the kind flags, `-v`, `--listen`, `--tls-cert`, `--tls-key` and `--extra-ca-file` (once for each file). Doctor checks no port for yourself, so `--portforward` is a usage error: `unknown option for doctor: --portforward`.
- **`--new-token`** is accepted with `--listen` only, and then changes nothing. Without `--listen` it is a usage error (exit 2).
- **Target names** may also be given as plain words (`ksproxy doctor web1 shop-db`). A name is used once in one inventory file, so a name always means one target; the same name in two projects is told apart by `--project`.
- **With no selection,** doctor checks every target of the selected projects and never shows the picker.
- **`--all-projects`** takes the place of `--project`: the default inventory, when `inventory.json` exists, and each project file. A project that runs is skipped (see below). It cannot be given with `--project`. The kind flags and plain target names need a single project, so they cannot be given with it either. A project without any target is a `FAIL` (`nothing selected`).
- It has no other flag of its own.

## The pre-checks of `start`

Doctor runs them in the order of `start`:

1. The inventory of each project loads.
2. No session of the project runs.
3. The extra CA files are regular files of at most 4 MiB that can be read and hold certificates. Doctor checks this only when some are named, by `extraCaFiles` in an inventory it loaded or by `--extra-ca-file`.
4. The `--listen` values are valid.
5. The TLS files are regular files of at most 4 MiB, or the pipes of a process substitution such as `<(pass show ksproxy/tls-key)`, that can be read and belong together.
6. No other program listens on the address.
7. The token file can be read.

A failed pre-check is printed as `FAIL` with the message of `start`. With `--listen`, doctor also opens each address for a moment and closes it again, without making a token.

## Each target

Targets are checked one after another. For each, doctor:

1. reads its credential: from its variable, from the command that the inventory names for it, or from the value remembered in the store, but never from a question (see [In ksproxy doctor](SECRETS.md#in-ksproxy-doctor));
2. applies the inventory checks and prints the warnings that `start` prints;
3. opens the target the way a session does;
4. runs **one fixed, read-only check** of its kind;
5. closes it.

The check is fixed by ksproxy. It is never taken from your `allow` rules, and it is never sent to the model reviewer.

| Kind | The check |
|---|---|
| `ssh` | The connection opens, with the saved password of `passwordEnv` when the target has one (see [A saved password](kinds/ssh.md#a-saved-password)). Nothing is run on the server, but for a target with the field `init`: its check, `echo ksproxy-init-ok` sent through `init` when the connection opens, as `ksproxy start` does (see [Commands that run first: init](kinds/ssh.md#commands-that-run-first-init)). |
| `kubernetes` | `GET /version` through the opened proxy. |
| `local` | The folder checks. |
| `http` | The host answers on its port (TLS for https). No request is sent. Through a `tunnel` the check is `OPTIONS *` on plain http, and the TLS handshake on https. |
| `command` | The program is found. Nothing is run. |
| `elasticsearch` | `GET /_cluster/health` |
| `rabbitmq` | `GET /api/whoami` |
| `redis` | `PING` |
| `postgres`, `mysql` | `select 1`. Opening the target already asked the server `select version()`, which with `tls` `verify` or `require` is the TLS check, and a TLS failure is `FAIL` with its reason. On CrateDB or QuestDB with a psql older than 17, the detail adds `use psql 17 or later: ...`; when TiDB refuses the read-only setting with `noop implementation`, it names `tidb_enable_noop_functions` and says that TiDB then writes all the same. When PgBouncer refuses the startup options of psql (`unsupported startup parameter`), the question and `select 1` are asked once more without them, as the calls of that target then go. |
| `mongodb` | The `ping` command. |
| `kafka` | List the topics. |
| `mcp` | The server starts and its tools are listed. A local server is never called; see [kinds/mcp.md](kinds/mcp.md#ksproxy-check-and-ksproxy-doctor). A target with `"login": "oauth"` uses the remembered login and renews it when it is about to end, writing the new one to the store; doctor never opens a browser and asks no question of the login (the passphrase of the store may still be asked), so without a login it gives `FAIL` with `not logged in: run ksproxy start in a terminal once, or ksproxy reconnect for this target while start runs`. When the server refuses the short token (`401`), or the connect to the MCP server runs out of its time limit (30 seconds), and the renewal of the login cannot be done now (the authorization server cannot be reached, or answers with an error that is not a refusal), it gives `FAIL` with `the login could not be renewed: REASON`, keeps the login as it is, and opens no browser; run it again later. When it keeps failing at every start, as with a server that answers a dead login in a way ksproxy does not know as a refusal, run `ksproxy secrets forget PROJECT/TARGET` and start once in a terminal to log in again. REASON is one of `a server of the login could not be reached`, `a server of the login answered with a redirect, which is not followed`, `the token address answered HTTP N` (such as `503`), `a server of the login gave an answer that cannot be used`, `the lock of the login cannot be taken` (another ksproxy held the lock of the renewal for more than 30 seconds, or took it over, or the lock file cannot be made), an error of the store, or `the renewal failed` (see [kinds/mcp.md](kinds/mcp.md#the-oauth-login-in-a-browser)). |

- **A kind with no check of its own** is `OK` once it has opened.
- **A secret that cannot be read** is `FAIL` with the text of `start`: `NAME is not set` when no source gives it, a text of the command such as `NAME: the command failed (exit code N)`, `NAME: the remembered value cannot be read; replace it with ksproxy secrets set NAME`, or a text of a store that cannot be unlocked, such as `the store is locked: no terminal to ask for the passphrase`. Doctor asks for the passphrase of the store only when it runs in a terminal and a target needs the store, and it never makes the store. The texts are listed in [docs/SECRETS.md](SECRETS.md#a-secret-from-a-command) and [How the store is unlocked](SECRETS.md#how-the-store-is-unlocked).
- **A saved ssh password** (`passwordEnv` of an `ssh` target, of the `tunnel` of a service or `kubernetes` target, or of a new server of the port forwards) is read from the variable, the command or the store, and given to the ssh of doctor's own folder once, as `start` gives it; doctor never asks for it and remembers nothing. A missing value is `FAIL` with `NAME is not set`, unless the entry has an `identityFile`: doctor then tries the key alone, in batch mode with no password, and the line is `FAIL` with `ssh exited with code 255; the key alone was tried: NAME is not set` only when the key is refused. A value that the server refused is `FAIL` with `ssh exited with code 255 after it got NAME; if the server refused it, replace it`, and is not sent again to the same server in the same run. Any other question of ssh, such as an unknown host key, is asked in the terminal of doctor, hidden. Doctor needs OpenSSH 8.4 or later for this: `passwordEnv needs OpenSSH 8.4 or later on this machine`.
- **An `elasticsearch` or `rabbitmq` service that answers 401 or 403** is `HTTP 401 from REQUEST: authentication failed`: the login failed or is missing (RabbitMQ also answers 401 to a user without the `management` tag); or `HTTP 403 from REQUEST: not allowed`, with or without a credential: the request is refused, not the login. It may be the role of the user, such as an OpenSearch user whose role may not read the cluster health, or a proxy or an access policy in front of the service, which may not have checked the login at all, such as an AWS access policy that names no user of the request. The text says no more, as ksproxy cannot tell which one refused.
- **An `elasticsearch` or `rabbitmq` service that is not reached** is `could not connect`, followed by the reason when it is known: `the server's certificate is not trusted (set extraCaFiles, or NODE_EXTRA_CA_CERTS for start, to its CA)`, `... has expired or is not valid yet`, `... is for another host name`, `the connection was refused`, `the host name was not found`, `the connection timed out` or `the connection was closed by the other side`. The reason is chosen by the code of the error, never by its message.
- **Time limits.** Each target has its open time limit and then 30 seconds for the check, so a dead host does not hang the run.
- **Ctrl-C** stops the run, closes what is open and exits 1.

## A target through a cluster

A target that uses a port forward of the list `kubernetes` is reached through the cluster (see [The portforwards section](TUNNELS.md#the-portforwards-section)). For it, doctor opens only two things: the ssh tunnel of the cluster, when it has one, and the second `kubectl proxy` for port-forwards. It does not open the proxy of the agent. It runs the one fixed check of the kind through them, then closes them.

When a first part of the route fails, the line names the layer. For example:

```text
the forwards of k8s-dev: ssh tunnel: identity file not found: /home/someone/.ssh/id_k8s
```

Doctor removes its folder at the end, and the log of the second proxy with it. So when that proxy does not start, the line gives the last 3 lines of its log in place of the file name: `the forwards of k8s-dev: the kubectl proxy of the forwards did not start: LINE | LINE | LINE`, or `... did not start, and said nothing`. In those lines every character that is not printable ASCII is `?`, and only plain words are shown. Any other word, such as a link, an address, a path, a number, or a name with a dot, a dash, a digit or a quote, is `<hidden>`. So is the word after a word such as `lookup`, `host`, `server:`, `for`, `not`, `user`, `context` or `Get`, and the word after a word that holds `token`, `password`, `secret`, `key` or `Bearer`, such as `apikey:`, also with an `=` or `:` between them.

The reasons of a failed trial are the fixed texts of [Through a cluster](TUNNELS.md#through-a-cluster). A target with a port forward through ssh is checked as a target with that `tunnel` is.

## Port forwards with a new server or cluster

Without a kind flag or a name, doctor also tests each port forward that goes through a new server or a new cluster. A port forward through a target is tested with that target. The row has the kind `fwd` and the name of the port forward, and does not show its server, its `to`, its kubeconfig or its route:

```text
10:00:04  fwd   orders      OK                connected
10:00:05  fwd   reports     OK                server v1.31.2
2 of 2 targets OK; 2 of 2 port forwards OK
```

- **A new server** is `OK connected` when its shared connection opens. Doctor does not reach the service of `to` through it.
- **A new cluster** opens its ssh tunnel, when it has one, and its second `kubectl proxy`, asks for the version of the cluster, and asks each namespace of its port forwards once, as `start` does. It is `OK server VERSION`, or `FAIL` with the reason, such as `the forwards of reports: its kubeconfig file is not found` or `the forwards of reports: the login of the cluster may not do this; see the role in docs/kinds/kubernetes.md`.
- **A text of the route** in a row of ksproxy, such as what ssh said, has each host, address and path as `<hidden>`. What ssh itself writes to the terminal is not changed: with a wrong host, a line such as `ssh: Could not resolve hostname web9: ...` can appear above the rows, and it names the host.
- **The last line counts them apart:** `2 of 2 targets OK; 2 of 2 port forwards OK`.

## Output

```text
$ ksproxy doctor
10:00:01  --    inventory   OK                loaded /home/someone/.config/ksproxy/inventory.json
10:00:01  --    session     OK                no session is running
10:00:01  ssh   web1        OK                connected
10:00:02  kube  lab         OK                server v1.31.2
10:00:02  loc   infra       OK                folder checks passed
10:00:03  es    es-logs     FAIL              HTTP 401 from GET /_cluster/health: authentication failed
10:00:03  rds   cache       OK                PONG
10:00:04  pg    shop-db     OK                select 1 answered
5 of 6 targets OK
```

- **Each line has the format of the log:** `OK` or `FAIL` and a short detail, cleaned, with every secret value hidden.
- **The lines that `start` would print** while it opens a target (`WARN`, `SKIPPED`) are printed too.
- **The `extra CAs` line.** It is printed only when an extra CA file is named. Doctor trusts the files of every inventory it loaded and of `--extra-ca-file`, once, as a `start` of several projects does (see [Trusting a proxy's CA](SERVICES.md#trusting-a-proxys-ca)). The line is `OK` with one text for each certificate, joined by `; `, for example `extra CA: Proxy Root CA, until 2027-05-01 (from ~/certs/proxy-root.pem)`. A certificate that ends within 30 days still gives `OK`, and its text ends in `, expires within 30 days`. A certificate that has expired gives `FAIL` with the same texts, its own ending in `, expired`, since Node refuses an expired root: the CAs are still trusted for the run, every target is still checked, and doctor exits with 1. A file exported with all the matching certificates of a keychain often holds an old expired root next to the current one: to clear the `FAIL`, remove the expired certificate from the file, or name a file that holds only the current one. A file that is not a regular file, is larger than 4 MiB, cannot be read, holds no certificate or holds one that cannot be read, a Node before 24.5, or system CAs that cannot be read give `FAIL` with the message of `start`, and then no target is checked.
- **A socket path that is too long** is a `FAIL` on a line named `sockets` (`shop sockets` with several projects): the path of an ssh target and the path of the shared connection to the first server of a tunnel, both as `ksproxy start` would build them, and again in the temporary folder.
- **With several projects, and with `--all-projects`,** every line has the columns of the log and no `[NAME] ` in front. The name column shows where a line belongs:
  - a target: `PROJECT/TARGET`, such as `shop/web1`;
  - a check of one project (`inventory`, `session`, `targets`, `sockets`): the project, a space and the check, such as `shop session`;
  - a check of the whole run (`extra CAs`, `leftovers`, `listen`, `tls`, `listener`, `token`, `doctor`): the check alone.

  The name column is as wide as the longest name, and a name is never cut, also when it is longer than 40 characters. An example with `--all-projects`:

  ```text
  19:00:52  --    ops session     SKIPPED           already running (pid 4242)
  19:00:52  --    shop inventory  OK                loaded /home/someone/.config/ksproxy/projects/shop.json
  19:00:52  --    shop session    OK                no session is running
  19:00:54  ssh   shop/web1       OK                connected
  19:00:55  kube  shop/lab        FAIL              the proxy is not answering
  1 of 2 targets OK
  ```

  `doctor` takes no `--log-format`.
- **The last line** is `N of M targets OK`.
- **Exit code:** 0 when every checked target is `OK`, 1 otherwise, 2 for a usage error.

## A project with a running session

- It is reported as `FAIL` (`a session of project NAME is running`, with its process number), and its targets are not opened, because a session holds fixed ports and the socket folder.
- **With `--all-projects` it is skipped instead.** Its `session` line is `SKIPPED already running (pid N)`, which is not counted as a failure, and its inventory is not loaded. When every project runs, doctor prints `every project is already running: nothing to check` and exits 0. See [PROJECTS.md](PROJECTS.md#start---all-projects-and-doctor---all-projects).
- Other projects of the same run are checked.
- To look at a running session, use `ksproxy status`.

## What it writes, and what it contacts

- **It writes nothing a session writes.** It uses a temporary socket folder of its own and removes it at the end. With an extra CA file, the bundle of the extra CAs for a `postgres` or `mysql` target with `tls` `verify` and no `caFile` is written into that folder too, and goes with it. It never writes `session.json`, the call socket or the agent files, so no agent can reach a target through it, and it writes nothing to the audit log.
- **If doctor is killed** before it can remove the folder, the next `ksproxy doctor` or `ksproxy start` stops the cluster proxies and ssh connections left in it and removes it. A folder left empty by a doctor killed while it was making it is removed once it is five minutes old.
- **It does contact every checked target** with your credentials, with the one read of its kind, and for a `postgres` or `mysql` target with `tls` `verify` or `require` also with the TLS check of opening.
- **It does not run your `allow` rules** (use `ksproxy check` for that), and it repairs nothing.
