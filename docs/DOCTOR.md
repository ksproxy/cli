# Check your targets: `ksproxy doctor`

Find out, target by target, whether your inventory still works, without changing anything. Security: [What local listed programs and `ksproxy doctor` change](../SECURITY.md#what-local-listed-programs-and-ksproxy-doctor-change).

**Contents**

- [In short](#in-short)
- [Set it up](#set-it-up)
- [Arguments](#arguments)
- [The pre-checks of `start`](#the-pre-checks-of-start)
- [Each target](#each-target)
- [A target through a cluster](#a-target-through-a-cluster)
- [Port forwards with a new server or cluster](#port-forwards-with-a-new-server-or-cluster)
- [Output](#output)
- [A project with a running session](#a-project-with-a-running-session)
- [What it writes, and what it contacts](#what-it-writes-and-what-it-contacts)
- [Check without connecting](#check-without-connecting)

## In short

- **Three checks per target:** the credential is there, the target opens, one harmless read succeeds.
- **All problems in one run.** `start` stops at the first; doctor shows every one.
- **Same line, new word.** When `start` fails, run the same line with `doctor` in place of `start`, without `--log-format` or `--portforward`.
- **Exit code:** 0 when every checked target is `OK`, 1 otherwise, 2 for a usage error.

> [!IMPORTANT]
> Doctor changes nothing on any target. The one read it runs is fixed by ksproxy. It is never taken from your `allow` rules, and it is never sent to the model reviewer.

## Set it up

1. Write the inventory as for `start`.
2. Run doctor with no selection. It checks every target of the selected projects and never shows the picker:

   ```
   ksproxy doctor
   ```

3. Read the last line, `N of M targets OK`, and fix each `FAIL` line.
4. Check one target, or one kind, while you fix it:

   ```
   ksproxy doctor web1 shop-db
   ksproxy doctor --ssh web1
   ```

A real run in a throw-away config (the `WARN` line is the inventory-permissions warning):

```text
$ ksproxy doctor
17:08:10  --    inventory   WARN              you can change the inventory, so an agent that runs as you could change the rules before your next start; see Inventory permissions in the README
17:08:10  --    inventory   OK                loaded /tmp/ksproxy-demo/inventory.json
17:08:10  --    session     OK                no session is running
17:08:10  loc   infra       OK                folder checks passed
17:08:10  cmd   tools       OK                program found
17:08:10  rds   cache       FAIL              could not connect
2 of 3 targets OK
```

To test an `allow` rule use `ksproxy check` (nothing is opened):

```text
$ ksproxy check local infra ls -l
DENIED: not on the allowlist for this target. Allowed: ls
$ ksproxy check local infra ls
ALLOWED by rule: ls
```

## Arguments

| Argument | Meaning |
|---|---|
| `--project NAME` | One name or a list (`--project shop,ops`). |
| `--all-projects` | Instead of `--project`: the default inventory, when `inventory.json` exists, and each project file. A project that runs is skipped. A project without any target is a `FAIL` (`nothing selected`). The kind flags and plain names need a single project, so they cannot be given with it. |
| `--all`, the kind flags, `-v` | As in `ksproxy start`. |
| `--listen`, `--tls-cert`, `--tls-key` | As in `ksproxy start`. |
| `--extra-ca-file FILE` | Once for each file. |
| `--new-token` | Accepted with `--listen` only, and then changes nothing. |
| `NAME...` | Target names as plain words: `ksproxy doctor web1 shop-db`. A name means one target; the same name in two projects is told apart by `--project`. |

> [!NOTE]
> Doctor has no flag of its own. It checks no port for yourself, so `--portforward` is a usage error: `unknown option for doctor: --portforward`. `--log-format` is refused the same way.

```
ksproxy doctor --project shop,ops
ksproxy doctor --all-projects
ksproxy doctor --ssh web1 --extra-ca-file ~/certs/proxy-root.pem
```

<details>
<summary>Usage errors, word for word</summary>

```text
$ ksproxy doctor --portforward x
unknown option for doctor: --portforward
$ ksproxy doctor --new-token
--new-token, --tls-cert and --tls-key work only with --listen
$ ksproxy doctor --project a --all-projects
--all-projects and --project cannot be given together
```

Each one is followed by the usage of ksproxy and exit code 2. A name that is not in the inventory:

```text
$ ksproxy doctor nosuch
17:08:10  --    targets     FAIL              unknown target "nosuch"; known targets: infra, tools, cache
0 of 0 targets OK
```

</details>

## The pre-checks of `start`

Doctor runs them in the order of `start`. A failed one is a `FAIL` with the message of `start`.

1. The inventory of each project loads.
2. No session of the project runs.
3. The extra CA files are checked only when some are named (by `extraCaFiles` or `--extra-ca-file`). They are readable regular files of at most 4 MiB that hold certificates.
4. The `--listen` values are valid.
5. The TLS files are readable regular files of at most 4 MiB, or the pipes of a process substitution such as `<(pass show ksproxy/tls-key)`, and belong together.
6. No other program listens on the address.
7. The token file can be read.

With `--listen`, doctor also opens each address for a moment and closes it again, without making a token.

```text
$ ksproxy doctor tools --listen 127.0.0.1:0
17:08:17  --    listen      FAIL              --listen: PORT must be a number from 1 to 65535
17:08:17  --    listener    OK                no other listener is running
17:08:17  --    token       FAIL              a new token is shown only on a terminal: run this start once with its output on a terminal
17:08:17  cmd   tools       OK                program found
1 of 1 targets OK
```

## Each target

Targets are checked one after another. For each, doctor:

1. Reads its secrets from their sources (`secret`, `env`, `file`, `bash`), but never from a question (see [In ksproxy doctor](SECRETS.md#in-ksproxy-doctor)).
2. Applies the inventory checks and prints the warnings that `start` prints.
3. Opens the target the way a session does.
4. Runs **one fixed, read-only check** of its kind.
5. Closes it.

| Kind | The check |
|---|---|
| `ssh` | The connection opens, with the saved password of `credentials.password` ([A saved password](kinds/ssh.md#a-saved-password)). Nothing is run on the server, but with `init` the check is `echo ksproxy-init-ok` sent through `init` ([init](kinds/ssh.md#commands-that-run-first-init)). |
| `kubernetes` | `GET /version` through the opened proxy. |
| `local` | The folder checks. |
| `http` | The host answers on its port (TLS for https). No request is sent. Through a `tunnel`: `OPTIONS *` on plain http, the TLS handshake on https. |
| `command` | The program is found. Nothing is run. |
| `elasticsearch` | `GET /_cluster/health` |
| `rabbitmq` | `GET /api/whoami` |
| `redis` | `PING` |
| `postgres`, `mysql` | `select 1`. Opening already asked `select version()`, which with `tls` `verify` or `require` is the TLS check. A TLS failure is `FAIL` with its reason. |
| `mongodb` | The `ping` command. |
| `kafka` | List the topics. |
| `mcp` | The server starts and its tools are listed. A local server is never called ([kinds/mcp.md](kinds/mcp.md#ksproxy-check-and-ksproxy-doctor)). |

- **No check of its own:** `OK` once it has opened.
- **Reason of `could not connect`:** chosen by the code of the error, never by its message.
- **Time limits:** the open time limit, then 30 seconds for the check. A dead host does not hang the run.
- **Ctrl-C** stops the run, closes what is open and exits 1.

> [!IMPORTANT]
> Doctor asks for the passphrase of the store only in a terminal, when a target needs the store, and it never makes the store. A saved ssh password is given once to doctor's ssh, as `start` gives it. Doctor never asks for it and remembers nothing. A password that the server refused is not sent again to the same server in the same run. Any other question of ssh, such as an unknown host key, is asked hidden in the terminal of doctor.
>
> `mcp` with `"login": "oauth"`: doctor never opens a browser and asks no question of the login.

<details>
<summary>Rare cases of `postgres`, `mysql` and `mcp`</summary>

- **CrateDB or QuestDB** with a psql older than 17: the detail adds `use psql 17 or later: ...`.
- **TiDB** that refuses the read-only setting with `noop implementation`: the detail names `tidb_enable_noop_functions` and says that TiDB then writes all the same.
- **PgBouncer** that refuses the startup options of psql (`unsupported startup parameter`): the question and `select 1` are asked once more without them, as the calls of that target then go.
- **`mcp` with `"login": "oauth"`** uses the remembered login and renews it when it is about to end, writing the new one to the store. Doctor never opens a browser and asks no question of the login (the passphrase of the store may still be asked). Without a login it gives `FAIL` with `not logged in: run ksproxy start in a terminal once, or ksproxy reconnect for this target while start runs`.
- **A login that cannot be renewed.** The server refuses the short token (`401`), or the connect runs out of its time limit (30 seconds), and the renewal cannot be done now (the authorization server cannot be reached, or answers with an error that is not a refusal). The result is `FAIL` with `the login could not be renewed: REASON`. The login is kept as it is and no browser opens. Run it again later.
- **It keeps failing at every start,** as with a server that answers a dead login in a way ksproxy does not know as a refusal: run `ksproxy secrets forget PROJECT/TARGET` and start once in a terminal to log in again.
- **REASON** is one of: `a server of the login could not be reached`, `a server of the login answered with a redirect, which is not followed`, `the token address answered HTTP N` (such as `503`), `a server of the login gave an answer that cannot be used`, `the lock of the login cannot be taken` (another ksproxy held the lock of the renewal for more than 30 seconds, or took it over, or the lock file cannot be made), an error of the store, or `the renewal failed` (see [kinds/mcp.md](kinds/mcp.md#the-oauth-login-in-a-browser)).

</details>

<details>
<summary>A secret that cannot be read</summary>

It is `FAIL` with the text of `start`:

- The text of its source, such as `credentials.password: secrets NAME is not set; run ksproxy secrets set NAME` or `credentials.password: env NAME is not set`; `NAME is not set` for an old field.
- A text of the command, such as `NAME: the command failed (exit code N)`.
- `NAME: the remembered value cannot be read; replace it with ksproxy secrets set NAME`.
- A text of a store that cannot be unlocked, such as `the store is locked: no terminal to ask for the passphrase`.

The texts are listed in [docs/SECRETS.md](SECRETS.md#a-secret-from-a-command) and [How the store is unlocked](SECRETS.md#how-the-store-is-unlocked).

</details>

<details>
<summary>A saved ssh password</summary>

It applies to `credentials.password` of an `ssh` target or of a new server of the port forwards, and to `tunnel.credentials.password` of a service or `kubernetes` target (old field: `passwordEnv`). The value is read from its source.

- **Missing value.** `FAIL` with the text of its source (above), unless the entry has an `identityFile`. Doctor then tries the key alone, in batch mode with no password. The line is `FAIL` with `ssh exited with code 255; the key alone was tried: `, then that text, only when the key is refused.
- **Refused value.** `FAIL` with `ssh exited with code 255 after it got NAME; if the server refused it, replace it`. It is not sent again to the same server in the same run.
- **Any other question** of ssh, such as an unknown host key, is asked in the terminal of doctor, hidden.
- **OpenSSH 8.4 or later** is needed: `a saved password needs OpenSSH 8.4 or later on this machine`.

</details>

<details>
<summary>`elasticsearch` or `rabbitmq` that answers 401 or 403, or is not reached</summary>

- **`HTTP 401 from REQUEST: authentication failed`.** The login failed or is missing. RabbitMQ also answers 401 to a user without the `management` tag.
- **`HTTP 403 from REQUEST: not allowed`,** with or without a credential. The request is refused, not the login. It may be the role of the user, such as an OpenSearch user whose role may not read the cluster health. It may be a proxy or an access policy in front of the service that did not check the login at all, such as an AWS access policy that names no user of the request. The text says no more, as ksproxy cannot tell which one refused.
- **`could not connect`,** followed by the reason when it is known: `the server's certificate is not trusted (set extraCaFiles, or NODE_EXTRA_CA_CERTS for start, to its CA)`, `... has expired or is not valid yet`, `... is for another host name`, `the connection was refused`, `the host name was not found`, `the connection timed out` or `the connection was closed by the other side`. The reason is chosen by the code of the error, never by its message.

</details>

## A target through a cluster

A target with a port forward of the list `kubernetes` is reached through the cluster ([The portforwards section](PORTFORWARDS.md#in-short)). Doctor opens only the ssh tunnel of the cluster (if any) and the second `kubectl proxy`, never the proxy of the agent. It runs the one fixed check through them, then closes them. A target with a port forward through ssh is checked as a target with that `tunnel` is.

When the first part of the route fails, the line names the layer:

```text
the forwards of k8s-dev: ssh tunnel: identity file not found: /home/someone/.ssh/id_k8s
```

Reasons of a failed trial: [Through a cluster](PORTFORWARDS.md#through-a-cluster).

> [!WARNING]
> Doctor removes its folder at the end, and the log of the second proxy with it. So when that proxy does not start, the line shows the last 3 lines of that log, and words are hidden by the rules below. Check such a line before you paste it anywhere.

<details>
<summary>The lines of a proxy that did not start, and the words that are hidden</summary>

The line is `the forwards of k8s-dev: the kubectl proxy of the forwards did not start: LINE | LINE | LINE`, or `... did not start, and said nothing`.

- **Printable ASCII only.** Every character that is not printable ASCII is `?`.
- **Plain words only.** Any other word, such as a link, an address, a path, a number, or a name with a dot, a dash, a digit or a quote, is `<hidden>`.
- **After some words.** The word after `lookup`, `host`, `server:`, `for`, `not`, `user`, `context` or `Get` is `<hidden>`. So is the word after a word that holds `token`, `password`, `secret`, `key` or `Bearer`, such as `apikey:`, also with an `=` or `:` between them.

</details>

## Port forwards with a new server or cluster

Without a kind flag or a name, doctor also tests each port forward through a new server or cluster. One through a target is tested with that target. The row has the kind `fwd` and the name, and does not show its server, `to`, kubeconfig or route:

```text
10:00:04  fwd   orders      OK                connected
10:00:05  fwd   reports     OK                server v1.31.2
2 of 2 targets OK; 2 of 2 port forwards OK
```

- **A new server:** `OK connected` when its shared connection opens. Doctor does not reach the service of `to` through it.
- **A new cluster:** opens its ssh tunnel (if any) and its second `kubectl proxy`, asks the version, and asks each namespace once, as `start` does. `OK server VERSION`, or `FAIL` with the reason.
- **The last line** counts them apart.

> [!WARNING]
> A text of the route in a row of ksproxy, such as what ssh said, has each host, address and path as `<hidden>`. What ssh itself writes to the terminal is not changed: with a wrong host, a line such as `ssh: Could not resolve hostname web9: ...` can appear above the rows, and it names the host.

<details>
<summary>Example reasons of a new cluster</summary>

```text
the forwards of reports: its kubeconfig file is not found
the forwards of reports: the login of the cluster may not do this; see the role in docs/kinds/kubernetes.md
```

</details>

## Output

Each line has the format of the log: a time, a kind, a name, `OK` or `FAIL`, and a short detail, cleaned, with every secret value hidden. `doctor` takes no `--log-format`.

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

- **Warnings:** the `WARN` and `SKIPPED` lines that `start` prints while it opens a target are printed too.
- **Last line:** `N of M targets OK`.

<details>
<summary>The `sockets` line</summary>

A socket path that is too long is a `FAIL` on a line named `sockets` (`shop sockets` with several projects): the path of an ssh target and the path of the shared connection to the first server of a tunnel, both as `ksproxy start` would build them, and again in the temporary folder.

</details>

### Several projects

With several projects, and with `--all-projects`, every line has the columns of the log and no `[NAME] ` in front. The name column shows where a line belongs:

| Line of | Name column | Example |
|---|---|---|
| A target | `PROJECT/TARGET` | `shop/web1` |
| A check of one project (`inventory`, `session`, `targets`, `sockets`) | the project, a space and the check | `shop session` |
| A check of the whole run (`extra CAs`, `leftovers`, `listen`, `tls`, `listener`, `token`, `doctor`) | the check alone | `extra CAs` |

The name column is as wide as the longest name, and a name is never cut, also when it is longer than 40 characters. A real run:

```text
$ ksproxy doctor --all-projects
17:08:17  --    default inventory  OK                loaded /tmp/ksproxy-demo/inventory.json
17:08:17  --    shop inventory     OK                loaded /tmp/ksproxy-demo/projects/shop.json
17:08:17  --    default session    OK                no session is running
17:08:17  --    shop session       OK                no session is running
17:08:17  loc   default/infra      OK                folder checks passed
17:08:17  cmd   default/tools      OK                program found
17:08:17  rds   default/cache      FAIL              could not connect
17:08:17  cmd   shop/tools         OK                program found
3 of 4 targets OK
```

A project that already runs gets a `SKIPPED` session line:

```text
19:00:52  --    ops session     SKIPPED           already running (pid 4242)
```

### Extra CA files

The `extra CAs` line appears only when an extra CA file is named. Doctor trusts the files of every inventory it loaded and of `--extra-ca-file`, once ([Trusting a proxy's CA](SERVICES.md#trusting-a-proxys-ca)).

```text
$ ksproxy doctor tools --extra-ca-file ca.pem
17:08:17  --    session     OK                no session is running
17:08:17  --    extra CAs   OK                extra CA: Proxy Root CA, until 2028-01-21 (from /tmp/ksproxy-demo/ca.pem)
17:08:17  cmd   tools       OK                program found
1 of 1 targets OK
```

A certificate that has expired is a `FAIL`, since Node refuses an expired root: the CAs are still trusted for the run, every target is still checked, and doctor exits with 1.

<details>
<summary>Extra CA lines and failures</summary>

- **One text for each certificate,** joined by `; `.
- **Ends within 30 days.** Still `OK`; its text ends in `, expires within 30 days`.
- **Has expired.** `FAIL`; its text ends in `, expired`, since Node refuses an expired root. The CAs are still trusted for the run, every target is still checked, and doctor exits with 1. A file exported with all the matching certificates of a keychain often holds an old expired root next to the current one. To clear the `FAIL`, remove the expired certificate from the file, or name a file that holds only the current one.
- **A file that cannot be used.** A file that is not a regular file, is larger than 4 MiB, cannot be read, holds no certificate or holds one that cannot be read, a Node before 24.5, or system CAs that cannot be read give `FAIL` with the message of `start`, and then no target is checked.

</details>

## A project with a running session

A session holds fixed ports and the socket folder, so doctor does not open the targets of a project that runs.

- **Without `--all-projects`:** `FAIL` (`a session of project NAME is running`, with its process number). Its targets are not opened.
- **With `--all-projects`:** skipped. Its `session` line is `SKIPPED already running (pid N)`, not counted as a failure, and its inventory is not loaded ([PROJECTS.md](PROJECTS.md#start---all-projects-and-doctor---all-projects)).
- **Every project runs:** `every project is already running: nothing to check`, exit 0.
- **Other projects** of the same run are checked.

To look at a running session, use `ksproxy status`.

## What it writes, and what it contacts

> [!IMPORTANT]
> Doctor writes nothing a session writes. It never writes `session.json`, the call socket or the agent files, so no agent can reach a target through it, and it writes nothing to the audit log.

- **A folder of its own:** a temporary socket folder, removed at the end. With an extra CA file, the bundle of the extra CAs for a `postgres` or `mysql` target with `tls` `verify` and no `caFile` goes into it too.

<details>
<summary>If doctor is killed</summary>

If doctor is killed before it can remove the folder, the next `ksproxy doctor` or `ksproxy start` stops the cluster proxies and ssh connections left in it and removes it. A folder left empty by a doctor killed while it was making it is removed once it is five minutes old.

</details>

- **Private files.** A key, kubeconfig or client file from a source other than `file` is written to a private file in doctor's temporary folder, and removed with it. A kubeconfig is checked first ([Files as secrets](SECRETS.md#files-as-secrets)). When a `start` that did not end left such files, doctor warns: `private files of an earlier ksproxy start are left in its session folder; the next ksproxy start removes them`.
- **It contacts every checked target** with your credentials, with the one read of its kind (for `postgres` or `mysql` with `tls` `verify` or `require`, also the TLS check of opening).
- **After a kill:** if doctor is killed, the next `ksproxy doctor` or `ksproxy start` stops the cluster proxies and ssh connections it left and removes its folder.
- **It does not run your `allow` rules** and repairs nothing.

## Check without connecting

`ksproxy validate` checks that the inventory is well formed and every `secret` and `env` value is provided.

```text
ksproxy validate --project shop
```

| | `doctor` | `validate` |
|---|---|---|
| Contacts a target | yes | never |
| `file` and `bash` sources, commands of `secrets` | used | not read, not run |
| What is inside a kubeconfig from a source | checked | not checked |

Its lines and exit codes: [ksproxy validate](COMMANDS.md#ksproxy-validate).
