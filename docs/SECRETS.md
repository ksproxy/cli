# Where a secret comes from

How you give ksproxy a password, a token or a connection string: the `credentials` object of an entry, and where each value comes from.

**Contents**

- [In short](#in-short)
- [Set it up](#set-it-up)
- [The four sources](#the-four-sources)
- [A secret from a command](#a-secret-from-a-command)
- [The keys of each kind](#the-keys-of-each-kind)
- [Files as secrets](#files-as-secrets)
- [Check without connecting](#check-without-connecting)
- [The old fields](#the-old-fields)
- [Asked once and remembered](#asked-once-and-remembered)
- [With several projects](#with-several-projects)
- [In ksproxy doctor](#in-ksproxy-doctor)
- [A saved ssh password](#a-saved-ssh-password)
- [The store](#the-store)
- [How the store is unlocked](#how-the-store-is-unlocked)
- [The command ksproxy secrets](#the-command-ksproxy-secrets)
- [At a reconnect](#at-a-reconnect)
- [Logins](#logins)

## In short

An entry says where each credential comes from, never the value:

```json
{
  "credentials": {
    "user": "report",
    "password": { "from": "secret", "key": "SHOP_DB_PASSWORD" }
  }
}
```

- **One form for every kind.** `{ "from": ..., "key": ... }`, or `{ "from": "bash", "args": ... }`: [The four sources](#the-four-sources).
- **Plain text only for `user`.** Every other key with a plain text is refused: `credentials.password: must be { from, key }, never the password itself`. The refusal does not repeat the text.
- **One source per key.** ksproxy tries no other one.
- **Only chosen targets.** Nothing is looked up or asked for a target you did not choose.
- **No value, no target.** The target is skipped, with the reason; the other targets open.
- **Hidden.** A value from a source is hidden in every answer, log and error. A plain `user` name is not a secret: do not count on it being hidden. The user name of a `postgres`, `mysql`, `oracle`, `cassandra` or `mssql` target is not hidden.
- **Who reads no secret.** `ksproxy check`, `status`, `log`, `init` and `mcp` read none.
- **Old fields** such as `passwordEnv` still work, with a warning: [The old fields](#the-old-fields).

> [!WARNING]
> The inventory is your own file. A `bash` source and a `command` in it run as you, at `start`, `doctor` and `portforward`, like the `command` of a local `mcp` target. The agent can never make one run: it cannot change the inventory, and it cannot name a command in a call.

## Set it up

1. Name the source in the entry:

   ```json
   {
     "targets": {
       "http": [
         {
           "name": "cloudflare",
           "baseUrl": "https://api.example.com",
           "credentials": { "token": { "from": "secret", "key": "CLOUDFLARE_API_TOKEN" } },
           "allow": ["GET /zones"]
         }
       ]
     }
   }
   ```

2. Check it. `doctor` never asks: `ksproxy doctor --http cloudflare`
3. Remember the value, hidden, in your own terminal. ksproxy asks for a passphrase twice if no keychain answers:

   ```text
   $ ksproxy secrets set CLOUDFLARE_API_TOKEN
   CLOUDFLARE_API_TOKEN (hidden, Enter to skip):
   new passphrase for the ksproxy store (hidden):
   the same passphrase again (hidden):
   remembered CLOUDFLARE_API_TOKEN, ab***z
   ```

4. Start: `ksproxy start --http cloudflare`. With nothing remembered, `start` in a terminal asks once.
5. See what is remembered: `ksproxy secrets`. Forget one value: `ksproxy secrets forget CLOUDFLARE_API_TOKEN`

> [!TIP]
> Nothing remembered yet? `ksproxy secrets` prints `nothing is remembered`, and makes no store.

## The four sources

| `from` | Field | The value | When there is none |
|---|---|---|---|
| `secret` | `key`: a name | from [the store](#the-store) of `ksproxy secrets` | `start` in a terminal [asks once](#asked-once-and-remembered); `doctor` and a reconnect skip: `secrets NAME is not set; run ksproxy secrets set NAME` |
| `env` | `key`: a variable name | that variable, as it was when `start` began, and nothing else | `env NAME is not set` (also when it is set but empty) |
| `file` | `key`: a path, absolute or after `~/` | the content of a regular file (a link is followed) | `could not read the file (CODE)`, or `the file is empty` |
| `bash` | `args`: one line | the output of `bash -c "<args>"` | see [A secret from a command](#a-secret-from-a-command) |

```json
{
  "targets": {
    "postgres": [
      {
        "name": "shop-db",
        "host": "db1.example.com",
        "database": "shop",
        "credentials": {
          "user": "report",
          "password": { "from": "bash", "args": "set -o pipefail; pass show shop/db | head -n 1" }
        },
        "allow": ["select count(\\*) from orders"]
      }
    ],
    "rabbitmq": [
      {
        "name": "events",
        "url": "https://mq.example.com:15672",
        "credentials": { "user": { "from": "env", "key": "EVENTS_USER" }, "password": { "from": "file", "key": "~/.config/shop/events.pass" } },
        "allow": ["GET /api/overview"]
      }
    ]
  }
}
```

- **Every value** is 1 byte to 64 KiB of UTF-8 without a NUL character. One line end at the very end is taken off; everything else is kept.
- **A name** (`secret`, `env`) is capitals, digits and `_`, at most 64, does not start with `KSPROXY_` or a digit, and is not a variable the session needs, such as `PATH`.
- **The source object** has exactly the two keys of its row. Anything else is refused.
- **The text of an error** starts with the key, such as `credentials.password: env SHOP_DB_PASSWORD is not set`, or `env[#1]` for the first variable of `env`. It never holds a value or a path.
- **A key that is a whole file** (`kubeconfig`, `identityFile`, `clientConfig`) takes any source: [Files as secrets](#files-as-secrets).

## A secret from a command

A `bash` source runs one line with `bash -c`. Its standard output is the value.

```json
{
  "targets": {
    "http": [
      { "name": "jira", "baseUrl": "https://jira.example.com", "credentials": { "token": { "from": "bash", "args": "op read op://shop/jira/credential" } }, "allow": ["GET /rest/api/2/issue/*"] }
    ]
  }
}
```

> [!WARNING]
> A pipe counts by its **last** command: `false | cat` succeeds. Write `set -o pipefail;` first, so that a failing command before the pipe fails the source.

> [!IMPORTANT]
> The command gets the environment of `start` **without** the credential variables that its inventory and every other valid inventory file name, and without `BASH_ENV`, `ENV`, `SHELLOPTS`, `BASHOPTS` and `BASH_XTRACEFD`. Its standard error and its `args` are never put in a text of ksproxy.

- **Terminal and time.** Its standard input and standard error are your terminal, so a password manager can ask you a question. It gets 120 seconds, then it is stopped.
- **Once per project** in one `start`, also when several targets have the same line.
- **A failure skips the target.** For the key of a reviewer, the target still opens and the terminal warns `review is off: ` and the same text.

> [!WARNING]
> A command that is stopped, because it took too long or by Ctrl-C, is killed, with the programs that it started. One that no longer belongs to the command, such as a service it put in the background, may go on running.

**The `secrets` section, for old fields only.** A top-level `secrets` key names a command for a variable of an [old field](#the-old-fields). A new entry uses `{ "from": "bash" }`.

```json
{
  "targets": {
    "http": [
      { "name": "jira", "baseUrl": "https://jira.example.com", "auth": { "bearerEnv": "JIRA_TOKEN" }, "allow": ["GET /rest/api/2/issue/*"] }
    ]
  },
  "secrets": {
    "JIRA_TOKEN": { "command": ["pass", "show", "shop/jira"] }
  }
}
```

- **`command`** is a list of 1 to 32 words, each a non-empty text without a NUL character: the program, then its arguments. **No shell:** a space, a quote or a `$` in a word has no special meaning.
- **The program** is a name found on `PATH` (a word with no `/`) or an absolute path. A relative path such as `./op` is refused.
- **A name that no old field uses** is an error in the inventory, also a name that only `credentials` uses.
- **It runs** like a `bash` source, without the list of bash variables above. A keychain program that `start`, `doctor` or `ksproxy secrets` runs for the store gets no credential variables either. For `ksproxy secrets set NAME` that program does not get `NAME` either, even when no inventory names it.

<details>
<summary>The texts of a failed command, and a terminal left without echo</summary>

`NAME` is `bash` for a `bash` source, and the variable for a command of `secrets`.

| Text | Meaning |
|---|---|
| `NAME: the command failed (exit code N)` | the command ended with a code other than 0 |
| `NAME: the command timed out after 120 seconds` | it did not end in that time |
| `NAME: the command printed nothing` | its standard output was empty |
| `NAME: the command failed (signal SIGNAL)` or `NAME: the command failed (it could not start)` | a signal ended it, or the program was not found or could not run |
| `NAME: the command printed more than 64 KiB, a NUL character or text that is not UTF-8` | the output cannot be a secret |
| `NAME: the command failed (its output was not closed)` | the command ended, but a program that it started still held its standard output, so what was read may be only a part |

At a reconnect the command runs without the terminal (see [At a reconnect](#at-a-reconnect)). Then what it writes to its standard error counts toward the limit of 64 KiB, as its output does.

When a command is stopped (by the two-minute limit or by Ctrl-C) while it asks for something itself, it may leave the terminal without echo. Typing `stty sane` and Enter puts it right.

Real output of `ksproxy doctor --command report` for a target whose old field names `REPORT_TOKEN`, with a command of `secrets` that ends with code 3:

```text
cmd   report      WARN              env[#1].fromEnv is old; write "env": { "REPORT_TOKEN": { "from": "bash", "args": "..." } }
cmd   report      SKIPPED           REPORT_TOKEN: the command failed (exit code 3)
cmd   report      FAIL              REPORT_TOKEN: the command failed (exit code 3)
0 of 1 targets OK
```

</details>

## The keys of each kind

| Kind | Keys of `credentials` |
|---|---|
| `ssh` | `password`, `identityFile` |
| `kubernetes` | `kubeconfig` |
| every `tunnel` (`kubernetes`, the service kinds, `portforwards`) | `tunnel.credentials.password`, `tunnel.credentials.identityFile` |
| `postgres`, `mysql`, `redis` | `uri`, `user`, `password` |
| `oracle` | `user`, `password` |
| `mssql` | `user`, `password` |
| `mongodb` | `uri` |
| `cassandra` | `user`, `password` |
| `elasticsearch` | `user`, `password`, `apiKey` |
| `rabbitmq` | `user`, `password` |
| `http` | `token` with optional `scheme` (`Bearer` when left out), or `user` with `password`; `headers` (a header name to a source) |
| `mcp`, remote | `token`, `user`, `headers` (`login` stays outside) |
| `mcp`, local, and `command` | a source object as a value of `env.NAME` |
| `kafka` | `clientConfig` |
| a reviewer | `apiKey` |
| `local`, `sqlite` | none |

The rules of each kind hold for these keys too: a `uri` refuses `host` and `port` beside it, a `user` with a `uri` needs a `password`, and one `secret` or `env` name, one `bash` line or one `file` path for two keys is refused.

> [!WARNING]
> **A `user` read from a name like a password is refused** on `postgres`, `mysql`, `oracle`, `cassandra` and `mssql`: a name with `PASS`, `PASSWORD`, `PWD`, `SECRET` or `TOKEN` as one of its parts between `_`, such as `SHOP_DB_PASSWORD`. So a password swapped into `user` by such a name is stopped. `redis` takes any name.
> Only the names of `secret` and `env` sources are read for this, so a `user` from `bash` or `file` is not checked by name. The same `bash` line or `file` path as the password is refused; another line or file that gives the password is not noticed, and it is then sent as the user name, not hidden.

```json
{
  "targets": {
    "http": [
      {
        "name": "shop-api",
        "baseUrl": "https://api.example.com",
        "credentials": {
          "scheme": "Token",
          "token": { "from": "secret", "key": "SHOP_API_TOKEN" },
          "headers": { "X-Team": { "from": "env", "key": "SHOP_TEAM_ID" } }
        },
        "allow": ["GET /orders"]
      }
    ],
    "command": [
      { "name": "report", "program": "/usr/local/bin/report", "env": { "REPORT_TOKEN": { "from": "secret", "key": "REPORT_TOKEN" } }, "allow": ["list"] }
    ]
  }
}
```

The pages of [postgres](kinds/postgres.md), [mysql](kinds/mysql.md) and [redis](kinds/redis.md) say which forms of a connection string they read.

> [!IMPORTANT]
> A connection string (`uri`) is a secret as a whole, and so are the parts of it (the password, and the user name on `redis`): they are hidden in every output. The host, port, user and database of a string are never written to `session.json`, the audit log or the lines of `start`.

<details>
<summary>What is hidden, and a user with a connection string</summary>

`uri` takes `password` too, when the string holds no password or you want another one. The string gives the server, the port, the user and the database. A `user` next to `uri` needs `password`, because the password in a string belongs to the user in the string. On `redis`, one source for two keys is refused, with `uri` and with `host`, also when one of the two is an old field. Only old fields alone, on a `redis` entry with `host`, may name one variable for the user and the password. `redis` hides the user name as a secret.

Why the user name is not hidden: a user `shop` would turn `shop_orders` into `[hidden]_orders` in a result. `ksproxy doctor` still hides it on your screen.

</details>

## Files as secrets

`kubeconfig`, `identityFile` (also of a `tunnel`) and `clientConfig` take any of the four sources.

1. Remember the file, in your own terminal: `ksproxy secrets set LAB_KUBECONFIG --from-file ~/.kube/lab.yaml`
2. Name it in the entry:

   ```json
   {
     "targets": {
       "kubernetes": [
         { "name": "lab", "credentials": { "kubeconfig": { "from": "secret", "key": "LAB_KUBECONFIG" } }, "proxyPort": 8001, "allow": ["get pods"] }
       ]
     }
   }
   ```

- **`"from": "file"`** gives your file to the program as it is: no copy, no check.
- **Every other source** gives the content. ksproxy writes it to a private file, with one line end at its end. In an ssh key, CR LF becomes LF.
- **No hidden question.** A file is never typed. The text is `secrets NAME is not set; run ksproxy secrets set NAME --from-file PATH`.

> [!IMPORTANT]
> **The private file is on disk while the target is open:** in the folder `private/` of the project's session folder (folder 0700, file 0600). It is removed when the target closes or does not open, at the end of `start`, and at the next `start`. A reconnect writes it again. After a crash or `kill -9` it stays until the next `start` of the same project (what a killed `doctor` or `portforward` left is removed by the next `start`, `doctor` or `portforward`); `doctor` warns: `private files of an earlier ksproxy start are left in its session folder; the next ksproxy start removes them`.

- **`doctor`** writes its own private files in its temporary folder, and removes them with it.
- **A Kafka client file** from such a source: the path of its private copy stands in `session.json`, not in the audit log, the terminal or `AGENT.md`.
- **The agent** gets no path or content from ksproxy, and a path in the output of a program is shown as `[secret NAME]`. But a tool of a local `mcp` server can read any file that you can, the private files too, and so can a `command` or `kubernetes` rule that writes a path into ksproxy's folder.
- **A path with `%` or `${`** to the private folder is refused for an ssh key, which `ssh` would read as special: set `KSPROXY_STATE_DIR` to another folder.

**A kubeconfig from a source is checked before it is used**, with `kubectl config view` (without `--raw`; what `kubectl` prints stays in memory and is never shown). A failed check skips the target.

- **No relative path:** `certificate-authority`, `client-certificate`, `client-key`, `tokenFile`, an `exec` command such as `./get-token`, or the `idp-certificate-authority` of an `auth-provider`. The private copy stands in another folder. Use the `-data` field or an absolute path.
- **A current context** that names a context, with its cluster (with a `server`) and its user.

<details>
<summary>The texts of a refused kubeconfig</summary>

`NAME` is the secret or the variable, or `bash (kubeconfig)` or the like.

- `NAME: users[0].user.client-key is a relative path; use client-key-data or an absolute path` (the same for the other fields)
- `NAME: users[0].user.exec.command is a relative path; use a program name or an absolute path`
- `NAME: it has no current-context`, `NAME: its current-context names no context`, `NAME: the cluster of its current context is missing`, `NAME: the cluster of its current context has no server`, `NAME: the user of its current context is missing`
- `NAME: kubectl cannot read it as a kubeconfig`, `NAME: kubectl could not start, so the kubeconfig was not checked`, `NAME: kubectl timed out after 30 seconds, so the kubeconfig was not checked`

</details>

## Check without connecting

`ksproxy validate` checks that the inventory is well formed, every `secret` is remembered and every `env` variable is set.

```text
ksproxy validate --project shop
```

It contacts no target, runs no `bash` source or command, and reads no credential file. `start` and `doctor` do. Its lines: [ksproxy validate](COMMANDS.md#ksproxy-validate).

## The old fields

The fields before `credentials` keep working until 1.0. `start` and `doctor` warn once for each, with the new form:

```text
passwordEnv is old; write "credentials": { "password": { "from": "secret", "key": "SHOP_DB_PASSWORD" } }
```

| Old field | New key |
|---|---|
| `passwordEnv`, `identityFile` (`ssh`) | `password`, `identityFile` |
| `kubeconfig`, `clientConfig` | `kubeconfig`, `clientConfig` (`{ "from": "file", "key": PATH }` is the same) |
| `tunnel.passwordEnv`, `tunnel.identityFile` | `tunnel.credentials.password`, `tunnel.credentials.identityFile` |
| `uriEnv`, `userEnv`, `passwordEnv`, `apiKeyEnv` | `uri`, `user`, `password`, `apiKey` |
| `user` (`postgres`, `mysql`, `oracle`, `cassandra`, `mssql`) | `user` |
| `auth.bearerEnv`; `auth.scheme` with `auth.tokenEnv`; `auth.basicUserEnv` with `auth.basicPasswordEnv`; `auth.headerName` with `auth.headerEnv`; `secretHeaders` | `token` with `scheme`; `user` with `password`; `headers` |
| `tokenEnv`, `userEnv`, `secretHeaders` (`mcp`) | `token`, `user`, `headers` |
| `env.NAME.fromEnv` | a source object in `env.NAME` |
| `keyEnv` (a reviewer) | `apiKey` |

- **Old and new for one key** in one entry are refused.
- **Their order of sources stays.** The variable, then a command of [`secrets`](#a-secret-from-a-command), then the store, then one hidden question in `start`. The first that gives a value wins; a command that fails stops the search. The text of a missing value is `NAME is not set`.
- **The variable** holds the value: a whole connection string for `uriEnv`, the key without its scheme word for `auth.tokenEnv`.

## Asked once and remembered

When a `secret` source (or an [old field](#the-old-fields)) finds nothing, for a key that is not a whole file, `start` asks for the value in the terminal, once:

```text
CLOUDFLARE_API_TOKEN for cloudflare (hidden, Enter to skip): 
```

- **Hidden.** What you type is not shown. Pasting works, and Backspace takes off the last character.
- **Enter skips** the target. The next `start` asks again.
- **Once per name** per `start` (with several projects, at most once in each project), also when the answer was empty.
- **No terminal, no question.** The target is skipped.
- **Too long.** A value longer than 64 KiB counts as an empty answer.

> [!IMPORTANT]
> After Ctrl-C, or any other stop of `start`, nothing more is asked, no command and no keychain program is started, nothing is remembered, no store is made, and no further target is opened. A command that is running when the stop comes is stopped.

A typed value is remembered in the store only after its target opened (`UP`, or `WARN` in place of `UP`). A reviewer's key is remembered at once, because nothing checks it at start. The terminal then says, without the value:

```text
remembered CLOUDFLARE_API_TOKEN
```

- **Not remembered.** The target still opens with the typed value, and the terminal says why, for example `CLOUDFLARE_API_TOKEN was not remembered: the store is locked` ([How the store is unlocked](#how-the-store-is-unlocked)).
- **First value.** It makes the store. Where no keychain answers, ksproxy asks for a new passphrase twice.
- **Replace it:** `ksproxy secrets set NAME`.

A reviewer's key is asked with its name: `GROQ_API_KEY for the reviewer groq (hidden, Enter to skip): `. `ksproxy secrets set` refuses a value over 64 KiB with a text of its own.

> [!NOTE]
> A value that comes from a variable, a file, a command or the store is never written to the store.

<details>
<summary>Which targets try a typed value before they remember it, and which do not</summary>

A typed value is tried before it is remembered in the three cases below only. There a refused value skips the target. It is not remembered, and it is asked again at the next `start`, unless another target that uses the same name opened with it in the same `start`.

- a remote `mcp` target (one with a `url`): it logs in to its server when it opens;
- a target with a `tunnel` or a `portforward` (see [TUNNELS.md](PORTFORWARDS.md#in-short)) of the kinds `postgres`, `mysql`, `redis`, `mongodb`, `elasticsearch`, `rabbitmq`, `oracle`, `cassandra` and `mssql`: before it opens, `start` checks the service through the tunnel with the value, as `ksproxy doctor` does;
- a local `mcp` server that gets the value when it starts and does not list its tools: it ends, answers with an error or a wrong answer, or does not answer in time.

What this does not catch: in every other case a wrong value is remembered at the first `start`, and it shows only when a call is refused. That is: every `http` target, also with a `tunnel` or a `portforward` (its check sends no credential); every `command` target; a local `mcp` server that lists its tools with the value; and a `postgres`, `mysql`, `redis`, `mongodb`, `elasticsearch`, `rabbitmq`, `oracle`, `cassandra` or `mssql` target without a `tunnel` or a `portforward`. Some of them only look at the form: `http`, `elasticsearch` and `rabbitmq` refuse a value with a character that a header cannot hold, and `mongodb` one that is not a connection string. `postgres` and `mysql` with `tls` set to `verify` or `require` send the password when they open, but only a TLS failure stops the open, so a refused password is still remembered. A reviewer's key is not checked at start either, and a token can be replaced on the server later. To replace a remembered value, run `ksproxy secrets set NAME`.

**What a stop of `start` does, in full.** A keychain program that was already running is left to end (it has a ten-second limit), and nothing is done with its answer. A target whose open had already begun is not kept. With several projects this holds for every project, also when one project ends on its own, such as after an error: the others are stopped as soon as it begins to end, before it closes its targets. With `--all-projects`, a project that opened no target is left out, and the others go on.

</details>

## With several projects

A `start` of several projects, such as `ksproxy start --project shop,jira --all`, opens the projects at the same time. They share one terminal and one store:

- **One question at a time.** A credential command and the passphrase of the store wait their turn in the same way.
- **The project leads.** Each question starts with its project: `[shop] CLOUDFLARE_API_TOKEN for cloudflare (hidden, Enter to skip): `. So does `[shop] remembered CLOUDFLARE_API_TOKEN`.
- **One store.** A value remembered for `shop` is used by `jira` when its targets need the same name.
- **One passphrase** for the whole `start`, not one per project.
- **Own commands.** Each project's inventory has its own `bash` sources and commands, run once for each project that needs one.

> [!IMPORTANT]
> A `bash` source, a command, and a keychain program of the store, never get the credential variables of any project of the `start`, its own or another's, nor those of the other valid inventory files.

## In ksproxy doctor

`ksproxy doctor` looks up a secret as `start` does, and stops before the question.

```text
$ ksproxy doctor --command report
cmd   report      SKIPPED           env[#1]: secrets REPORT_TOKEN is not set; run ksproxy secrets set REPORT_TOKEN
cmd   report      FAIL              env[#1]: secrets REPORT_TOKEN is not set; run ksproxy secrets set REPORT_TOKEN
0 of 1 targets OK
```

- **A failed command** is a `FAIL` with its text, such as `bash: the command failed (exit code N)`.
- **A command runs once** for each project that it checks, also when several targets of that project use it.
- **The store.** It asks for the passphrase only in a terminal, and only when a target needs the store. Without a terminal, such a target is a `FAIL` with `the store is locked: no terminal to ask for the passphrase`. The other texts: [How the store is unlocked](#how-the-store-is-unlocked).
- **Hidden.** Every value that it finds is hidden in its lines, as the value of a variable is.

> [!IMPORTANT]
> `doctor` never asks for a secret, also when it runs in a terminal. It never makes the store, and it never remembers anything.

## A saved ssh password

`credentials.password` on an `ssh` target, and on a new server under `portforwards`, is the login password of an ssh server. So is `tunnel.credentials.password` of a service or `kubernetes` target or of a new cluster under `portforwards`. It takes the sources above like any other secret. The setup, who gets the value, its limits (1023 bytes, OpenSSH 8.4 or later), key and password together, and the host-key rule are in [kinds/ssh.md](kinds/ssh.md#a-saved-password). This section has the cases.

The tables here show an old field. With `credentials`, a missing value reads `credentials.password: secrets WEB1_PASSWORD is not set; run ksproxy secrets set WEB1_PASSWORD`, and a text names the source, such as `secret WEB1_PASSWORD` or `bash (password)`.

**No value, and nobody to ask.** Where nothing can ask (`start` without a terminal, `doctor`, `ksproxy portforward`; `doctor` and `portforward` never ask, even in a terminal):

| Entry | Result |
|---|---|
| `identityFile`, key accepted | `UP`, no line about the value. ssh was tried with the key alone (`-o BatchMode=yes`, no helper, no password). |
| `identityFile`, key refused | `SKIPPED`: `ssh exited with code 255; the key alone was tried: WEB1_PASSWORD is not set` (an old field; a `secret` source names `secrets WEB1_PASSWORD is not set`). It names the name, never a value. |
| `identityFile`, a terminal can ask | The question stays. Enter skips the target: `WEB1_PASSWORD is not set`. |
| No `identityFile` | `SKIPPED`: `WEB1_PASSWORD is not set`. |

- **No empty password** is ever sent. The same holds for the `tunnel` of a service or `kubernetes` target and for an entry of `portforwards`.
- **`ksproxy portforward`** reads the source, asks nothing, and remembers nothing.
- **At a reconnect** the value is looked up again and given once ([At a reconnect](#at-a-reconnect)). With an `identityFile` and no value found, the key alone is tried.
- **A wrong value ends the login.** To replace it: `ksproxy secrets set WEB1_PASSWORD`; for a value from a variable, a file or a command, change that and start again.
- **Sent once.** The same value is not sent again to the same server (same variable, `host`, `User` and `Port`) in the same `start`, so an account is not locked. The other targets that use it are skipped.
- **A shared first server.** Targets behind one first server (a `tunnel`, a port forward) share one connection, so they must give the same password source, `identityFile` and `options` ([TUNNELS.md](TUNNELS.md)). A typed value is remembered as soon as its login works.

> [!WARNING]
> `KSPROXY_SSH` (a program of your own in place of `ssh`) must `exec` the real `ssh`. A wrapper script that runs `ssh` as a child has another process number, so the password is not given: it is asked in the terminal each time, and a reconnect fails.

**Example.** One entry with a key and a saved password from a command:

```json
{
  "targets": {
    "ssh": [
      {
        "name": "web1",
        "host": "deploy@web1.example.com",
        "credentials": {
          "identityFile": { "from": "file", "key": "~/.ssh/shop_key" },
          "password": { "from": "bash", "args": "pass show shop/web1" }
        },
        "allow": ["uptime", "df -h"]
      }
    ]
  }
}
```

<details>
<summary>The messages of a saved ssh password</summary>

| Message | When |
|---|---|
| `WEB1_PASSWORD cannot be an ssh password: it has a line end or is longer than 1023 bytes` | the value is refused before `ssh` starts |
| `a saved password needs OpenSSH 8.4 or later on this machine` | an older `ssh` ignores the way ksproxy answers it; the target is skipped. A version that cannot be read counts as new enough |
| `WEB1_PASSWORD was not needed: ssh logged in without it` | an `identityFile` was enough; the typed value is not tried and not remembered |
| `ssh exited with code 255; the key alone was tried: WEB1_PASSWORD is not set` | the key alone was tried and refused |
| `the server refused WEB1_PASSWORD` | a second password question; the next line says how to replace the value |
| `ssh exited with code 255 after it got WEB1_PASSWORD; if the server refused it, replace it` | the login gave the value and then failed |
| `not tried: an earlier login of NAME failed after it got WEB1_PASSWORD` | another target skipped, so an account is not locked |
| `ssh asked a question that a reconnect cannot answer` | at a reconnect, a host key, a code or a jump asks something |

A key with a passphrase and no agent, or an unknown host key, fails in batch mode in `doctor` and `portforward`. In `doctor` a missing value fails only when the key is refused. A value that has logged in to a server in this `start` is never marked as wrong. At a reconnect without a value, the login ends with the text of the missing secret. A passphrase is not saved by ksproxy: `ssh-agent` and the keychain of your system do that. A server that wants a one-time code is asked at each `start`. The helper knows the `ssh` that asks by its process number, which is why `KSPROXY_SSH` must `exec` the real `ssh`.

</details>

## The store

ksproxy keeps the values it remembers in a private encrypted store. There is one store for every project.

- **Place.** The folder `vault` in the root state folder: by default the `.ksproxy` folder of your home folder, or the folder that `KSPROXY_STATE_DIR` names. The folder is private to you (mode 0700), and each file in it is private too (mode 0600). The clean-up of `ksproxy doctor` never touches it.
- **One file for each thing.** A new value replaces the old file whole. The file `vault/key.json` says how the store is unlocked.
- **Made only when written.** Nothing reads the store, runs a keychain program or asks for a passphrase while the folder has no `vault/key.json`. A `start` whose secrets all come from variables and commands never touches the store.
- **Inside a file.** AES-256-GCM, with a new random nonce on every write. The name, the value and the day are encrypted. A file name is a hash, so no variable name can be read from the folder, and none can be found by trying common names.

> [!NOTE]
> **It protects against** a copy of the disk, a backup, and a file read by another user or by a target that was given too wide a folder. With a passphrase, it also protects against a program that runs as you while `start` is not running.

> [!NOTE]
> The length of a value can be guessed from the size of its file: the format number, the kind of file, the nonce, the tag and the length of the encrypted part are in the clear.

> [!WARNING]
> **It does not protect against** a program that runs as you, when the key is in the keychain: that program can ask the keychain for the key. So the agent must still not have a shell of your user (see [SECURITY.md](../SECURITY.md)).

<details>
<summary>What is in the clear, and a damaged file</summary>

In the clear are the format number, the kind of file, the nonce, the tag and the length of the encrypted part. A file that was changed, copied over another one, made with another key, or larger than 1 MiB is reported as damaged and never used.

</details>

## How the store is unlocked

The store has a key of 32 random bytes, made when the store is made. The key is kept in one of two ways, chosen then and written in `vault/key.json`:

| Way | Where | What you do |
|---|---|---|
| **The keychain** | macOS: the program `security`, the key as a password of the service `ksproxy`. Linux: the program `secret-tool`, when a session bus is there (`DBUS_SESSION_BUS_ADDRESS` is set). Each call has a limit of 10 seconds. | Nothing. |
| **A passphrase** | Where no keychain answers, such as WSL, a server reached over ssh, or a Linux without `secret-tool`. The key is locked with a key that `scrypt` makes from your passphrase. | A new passphrase twice when the store is made. Then `start` asks once per start, hidden, only when a target needs the store. |

- **The key never goes in an argument.** It reaches the keychain programs on their standard input.
- **Three tries.** After three wrong tries, the store stays locked for that start, until a reconnect asks again.
- **Other programs.** `KSPROXY_SECURITY` and `KSPROXY_SECRET_TOOL` may name them in place of `security` and `secret-tool` (see [RULES.md](RULES.md)).
- **A locked store skips only its targets.** Variables and commands still work, and the other targets open.

> [!WARNING]
> A forgotten passphrase cannot be recovered. Remove the folder `vault` yourself, and remember the values again. The same holds when the keychain lost the key.

<details>
<summary>The texts of a store that cannot be unlocked</summary>

| Text | Meaning |
|---|---|
| `the store is locked` | three wrong passphrases, the question of the passphrase was cancelled, or the terminal failed while it asked |
| `the store is locked: no terminal to ask for the passphrase` | `start` does not run in a terminal, so it cannot ask |
| `the store is locked: the keychain cannot be reached here` | the store was made with a keychain that does not answer here, such as on a Mac reached over ssh |
| `the store is locked: the keychain does not hold its key` | the keychain answers, on macOS and on Linux, but it has no key for the store, or a key that does not open it |
| `the store is locked: could not read "vault/key.json"` | the file is missing a part, is not JSON, has an unknown version, or numbers out of range |
| `could not make the store: "vault/key.json" could not be written` | the first value was to be remembered, but the folder `vault` or its file `key.json` could not be written, for example on a full disk |
| `could not write the store` | a value could not be remembered or forgotten, because a file of the folder `vault` could not be written or removed |
| `could not read the store` | the folder `vault`, or the file of a remembered value, could not be read because of the file system, for example its permissions |

While the passphrase is asked, nothing that you type between two tries is shown; a second try that you type before its prompt appears counts as the answer to that prompt; and a Ctrl-C typed between two tries acts when the next prompt reads it.

When two `start` runs make the store at the same time, in two terminals, the store of the one that finished first stays, and the other one then asks for the passphrase of that store.

When `vault/key.json` was removed while files of remembered values remain, `ksproxy secrets` first says `nothing is remembered`. (A damaged `vault/key.json` gives `the store is locked: could not read "vault/key.json"` until you remove it; then the same holds.) The next `set` makes a new store with a new key, and the old files do not open with it: from then on every list prints `a damaged file of the store: "vault/FILE"` for each of them and ends with exit code 1, and `forget` cannot remove them, since their names come from the old key. Delete such a file by hand, in the folder `vault`. The list names any file of the store that cannot be read as `a damaged file of the store: "vault/FILE"`, also one that only its permissions keep from being read, while `start` says `could not read the store` for such a file.

A keychain item of the service `ksproxy` can be left behind: after the folder `vault` was removed, or after a stop of `start` while the store was being made. It opens nothing, and you may delete it in your keychain.

</details>

## The command ksproxy secrets

`ksproxy secrets` is for your own terminal. It shows and changes what the store remembers. ksproxy gives nothing of it to an agent. It takes no `--project`, since the store serves every project.

> [!IMPORTANT]
> `ksproxy secrets` never prints a whole value, and never a part of a token of a login. A file of the store that was changed, copied over another one, made with another key, or larger than 1 MiB is reported as damaged and is never used.

| Command | What it does |
|---|---|
| `ksproxy secrets` | Lists what the store remembers, one line each, with the day it was written, in the local time of the machine. |
| `ksproxy secrets set NAME` | Asks for the value, hidden, and remembers it in place of an older one. |
| `ksproxy secrets set NAME VALUE` | Remembers `VALUE` and asks nothing. See the warning below. |
| `ksproxy secrets set NAME --from-file PATH` | Remembers the content of the file. |
| `ksproxy secrets forget NAME` | Removes one remembered value, or one browser login (`PROJECT/TARGET`). |

Real output, in a terminal, with the keychain absent:

```text
$ ksproxy secrets set SHOP_TOKEN
SHOP_TOKEN (hidden, Enter to skip):
new passphrase for the ksproxy store (hidden):
the same passphrase again (hidden):
remembered SHOP_TOKEN, ab***z

$ ksproxy secrets
passphrase of the ksproxy store (hidden):
secret SHOP_TOKEN, ab***z, remembered 2026-12-17

$ ksproxy secrets forget SHOP_TOKEN
passphrase of the ksproxy store (hidden):
forgot SHOP_TOKEN

$ ksproxy secrets forget SHOP_TOKEN
passphrase of the ksproxy store (hidden):
SHOP_TOKEN is not remembered
```

- **`NAME`** may be any well-formed variable name, so you can give a value before an inventory names it: capitals, digits and `_`, not starting with `KSPROXY_`, and not a variable the session needs, such as `PATH`.
- **From a file.** The content is kept as it is, its last line end too: 1 byte to 64 KiB of UTF-8 without NUL. The file is not changed or removed. It prints `remembered NAME, 2.1 KiB`. The list shows a value of more than one line by its size, never by a hint. A `secret` source takes one last line end off.
- **No store, no work.** When there is no store, the list makes none and asks the keychain nothing. `forget` never makes the store. `set` makes it.
- **No test.** The command does not test a value. It is used at the next `ksproxy start`, or at the next `ksproxy reconnect` of a target that needs it.
- **A passphrase.** The command may ask for it, as `start` does. A store that cannot be opened ends it with exit code 1 and a text of [How the store is unlocked](#how-the-store-is-unlocked).

> [!WARNING]
> **A given `VALUE` is a word of the command line.** It stays in your shell history, and other programs on this machine can see it in the list of running programs while the command runs. Leave `VALUE` out to type it hidden.

> [!IMPORTANT]
> **`set` needs a terminal.** Without one it prints `ksproxy secrets set needs a terminal`, ends with exit code 1 and changes nothing, also when a `VALUE` is given: the command is for you. This stops a script or an agent that runs the command without a terminal, but it is no protection: a program that runs as you can make a terminal of its own, and with a store in the keychain nothing asks you. So the agent must not have a shell of your user (see [SECURITY.md](../SECURITY.md)).

> [!IMPORTANT]
> **Keep the order: `NAME` first.** If you swap the two words and your value has only capitals, digits and `_`, ksproxy takes it for the name and shows it, also in the list, followed by the hint of the other word. Then run `ksproxy secrets forget` with the word it took for the name, and `set` again in the right order.

> [!WARNING]
> **The hint puts three characters of a value on your screen.** The list and the text of `set` show its first two characters, `***` and its last character, such as `ab***z`. Mind that before you share a screenshot or the output of the command.

**The hint**

- **Short values.** A value of fewer than 12 characters shows only `***`, since three characters would be too large a part of it. `***` never tells the length.
- **Never shown.** A browser login has no hint, and no part of its token is shown. `start` and its log show no hint, and no MCP tool gives a hint to an agent.

<details>
<summary>Every case of set, forget and the list, with their exact texts</summary>

**The hint, in full.** Characters are counted as code points. Invisible characters (a space, a line end, a control or bidi sign, a combining mark, or a sign that is drawn as nothing, such as the Hangul fillers) show as `?`. The hint is made from the value when it is shown; no file holds a part of a value in the clear. The list shows it only when its output is a terminal, so `ksproxy secrets | grep NAME` shows the name and the day without it. A program that runs the list without a terminal, as the shell of an agent usually does, gets no hint either. That is no protection: an agent with a shell of your user can make a terminal of its own, and with a store in the keychain nothing asks you.

**The list**

- A browser login comes first, as `login PROJECT/TARGET, URL, remembered 2026-12-04` (`PROJECT` is `default` for no project), then the secrets, sorted, as `secret CLOUDFLARE_API_TOKEN, ab***z, remembered 2026-12-04`.
- With nothing remembered (no secret and no login), it prints `nothing is remembered`.
- It never prints a whole value, and never a part of a token of a login. A login stored with no usable address has no address in its line; the address is the server's address without its query.
- A file of the store that cannot be read is shown on stderr after the list as `a damaged file of the store: "vault/FILE"`, and the exit code is 1.

**`ksproxy secrets set NAME [VALUE]`**

- **Success.** It prints `remembered NAME, HINT` on stderr, such as `remembered CLOUDFLARE_API_TOKEN, ab***z`.
- **`--help` and `-h`.** A VALUE of `--help` or `-h` stores nothing and prints the usage, as a wrong call does; a value that really is one of these words is typed at the question of `ksproxy secrets set NAME`. Any other value that starts with `-` is stored as it is.
- **Without `VALUE`** it asks as `start` does (`NAME (hidden, Enter to skip): `). When the store is there, `set` opens it before it asks, so a locked store never costs you a typed value. An empty typed answer prints `nothing changed` and changes nothing. A typed value longer than 64 KiB prints `the value is longer than 64 KiB; nothing changed` on stderr, changes nothing, makes no store, and ends with exit code 1. Ctrl-C ends the command with exit code 1 and changes nothing.
- **What a given `VALUE` may be.** Put a value with spaces or signs of the shell in single quotes (type a value that has a single quote in it); a value with an unquoted space is two words, which is the usage error. The value is stored exactly as given: no trimming. The word after `NAME` is the value, also `-x` or `--project`, except `--help` and `-h`. An empty `VALUE` (a shell gives it for `"$TOKEN"` when that variable is not set; without the quotes there is no word, and ksproxy asks for the value) prints `the value is empty; nothing changed` on stderr, ends with exit code 1 and changes nothing. A `VALUE` of more than 64 KiB (65,536 bytes) is refused as the typed one is.
- **`--from-file PATH`.** A link is followed; only a regular file is read. A problem prints `PATH: could not read the file (CODE); nothing changed` (nothing was opened, so the word `PATH` stands for your path), or your path with `the file is empty`, `the file is not a regular file`, `the file is larger than 64 KiB` or `the file holds a NUL character or text that is not UTF-8`, then `; nothing changed`, with exit code 1.
- **The value is not printed back**, except its hint, and it is in no error text.
- **A bad `NAME`.** Every usage error ends with exit code 2. A word that breaks the rule prints the rule, with the word `NAME` in place of the word you typed, then the usage. Only a word of capitals that names a variable the session needs, such as `PATH` or one that starts with `LC_`, `SSH_`, `NODE_`, `NPM_` or `XDG_`, is printed back, in `NAME: WORD is a variable the session needs; ...`. Real text for a bad name: `NAME: must be the name of an environment variable (capitals, digits and "_") that does not start with KSPROXY_`.

**`ksproxy secrets forget NAME`**

- It takes the same kind of name as `set`; any other word is refused as above, before the store is touched. It prints `forgot NAME`. When nothing is remembered under that name, it prints `NAME is not remembered` on stderr and ends with exit code 1.
- **A login.** A name with one `/`, such as `shop/cloudflare`, is the name of a browser login, as the list shows it: `PROJECT/TARGET`, with `default` for no project (see [Logins](#logins)). A name with `/` whose parts do not follow the project and target rules is refused with `NAME: must be the name of a login, PROJECT/TARGET, as ksproxy secrets lists it`, the usage and exit code 2.
- **The lock.** `forget` takes the lock of the login (the lock file next to its item), so a `start` that is renewing this login at that moment is waited for, for up to 30 seconds; then it reads the login again, so that the server is told about the token that is current. If the lock cannot be taken in time (or a lock file is stuck), `forget` goes on without it, and it removes the lock of a running process only when that lock is older than 2 minutes, as a renewal does.
- **The server is told.** One request to the revocation address that was stored with the login, with the long token (the refresh token), or the short token (the access token) when there is none, `token_type_hint` (`refresh_token` or `access_token`) and the client id, and nothing else. The request has a limit of 30 seconds, follows no redirect, and an address in plain http is used as it is. Then the login is removed, whatever the server answered.
- **When the server could not be told,** `the server was not told that the login is over: REASON` is printed on stderr first, then `forgot PROJECT/TARGET` follows with exit code 0. REASON is one of `it offers no revocation address`, `an address of the login is not an http or https address`, `a server of the login could not be reached`, `a server of the login answered with a redirect, which is not followed`, `a server of the login gave an answer that cannot be used` (any answer that is not 2xx), or `the remembered login could not be read` (a damaged login or one whose tokens cannot be used).
- **When the removal fails** after the server was told, the text of the store is printed on stderr with exit code 1 and the login is kept: run `forget` again, which removes it. The list of clients that logins registered is left alone.

**A wrong form of the command**, or `--project`, prints `usage: ksproxy secrets [set NAME [VALUE | --from-file PATH] | forget NAME]; the store serves every project, so it takes no --project`, then the usage, with exit code 2.

</details>

## At a reconnect

[`ksproxy reconnect TARGET`](RECONNECT.md) closes one target of the running `start` and opens it again. That open looks the secrets of the target up again, in this order:

1. **A variable** (`env`, or an old field's) is as it was when `start` began, for the targets it selected only. A new value needs a stop and a new `start`.
2. **A file** is read again.
3. **A command** (`bash`, or of `secrets`) runs again with the same limits and texts, but without the terminal (its input is `/dev/null`, and what it writes to its standard error is not shown). A password manager that must ask you fails with a text such as `bash: the command failed (exit code N)`; stop `start` and start it again.
4. **The store** is read again. So `ksproxy secrets set NAME`, then `ksproxy reconnect TARGET`, gives a target a new value without a restart.
5. **No question.** A value that no source gives skips the target. The one exception: a saved ssh password next to an `identityFile` tries the key alone ([A saved ssh password](#a-saved-ssh-password)).

> [!IMPORTANT]
> A reconnect never asks for a secret. The key of a reviewer is not looked up at a reconnect: `start` uses the key it found when it began, see [After a reconnect](MODEL-REVIEW.md#after-a-reconnect).

> [!NOTE]
> The target is closed first, then its secrets are looked up. So while `start` waits for an answer, a call of the agent to the target is refused, and a second reconnect of it is refused too.

**Example.** A token changed on the server:

```text
ksproxy secrets set CLOUDFLARE_API_TOKEN
ksproxy reconnect cloudflare
```

<details>
<summary>The passphrase of the store at a reconnect</summary>

When the store needs its passphrase and the running `start` has not unlocked it yet, `start` asks for it in its own terminal, as at its begin (`passphrase of the ksproxy store (hidden): `, up to three tries). Before it writes the question, `start` tells `ksproxy reconnect`, which prints `waiting for the passphrase of the store in the terminal of the session`. Here:

- Ctrl-C at the question cancels only the question: `start` keeps running, and the reconnect ends `SKIPPED the store is locked`.
- A Ctrl-C typed after the right passphrase was given does not undo it.
- After three wrong tries, or a cancelled question, the reconnect ends `SKIPPED the store is locked`, and the next reconnect asks again.
- A stop of `start` ends the question at once.
- When `start` has no terminal to ask on, nothing is asked, and the reconnect ends `SKIPPED the store is locked in the running session; stop ksproxy start and start it again`.
- Two reconnects that need the locked store at the same moment share one question, and both commands say that they wait.
- A store that the keychain unlocks, or that `start` has unlocked already, asks nothing.

**A failure of the store that stays.** Only `the store is locked` (three wrong tries, or a cancelled question) is forgotten at the next reconnect. Any other failure to open the store, once the running `start` has met it, at its begin or at a reconnect, stays until `start` is stopped and started again, also after the store was mended: `the store is locked: could not read "vault/key.json"`, `the store is locked: the keychain cannot be reached here`, `the store is locked: the keychain does not hold its key`, `could not make the store: "vault/key.json" could not be written`, and, without a terminal, `the store is locked in the running session; stop ksproxy start and start it again`. So after one of these, `ksproxy secrets set NAME`, then `ksproxy reconnect TARGET`, does not help: stop `start` and start it again.

**A string that names another server.** The command of a `uri` runs again at a reconnect, so a new string can name another server, also through a tunnel. When the server is not the one of the last open that was left open, `ksproxy reconnect` and the log say `now connects to another server (credentials.uri (secret SHOP_DB_URI) changed)` after the kind and the name of the target (an old field: `(SHOP_DB_URI changed)`). The line names the source, never a server.

**A browser login.** A remembered login of an `mcp` target is read again from the store. When it has ended, or there is none, the running `start` logs in again through the browser, and `ksproxy reconnect` shows the address and opens the browser; see [A new browser login](RECONNECT.md#a-new-browser-login). The new login is written to the store once the target is up. When the store does not exist yet, it is made then: the keychain asks nothing; else `start` asks for a new passphrase twice in its terminal, and the command prints `waiting for the passphrase of the store in the terminal of the session` first. Ctrl-C there, or a `start` without a terminal, leaves the target up and the login not remembered.

</details>

## Logins

An `mcp` target with `"login": "oauth"` logs in through your browser (see [kinds/mcp.md](kinds/mcp.md#the-oauth-login-in-a-browser)). ksproxy keeps that login in the store, like a remembered value.

- **What is kept.** One encrypted file for each target, under `PROJECT/TARGET` (`default/TARGET` for the default project).
- **When it is written.** Once its target is `UP`. A store that is not there yet is made then. A renewal writes the new tokens over the old ones.
- **When it is used.** By every later `start` and by `ksproxy doctor`, for the same project, target, `url` and authorization server. `doctor` never makes a new login.
- **A store that cannot be unlocked** skips the target ([How the store is unlocked](#how-the-store-is-unlocked)).
- **The scopes.** When the target names `scopes`, a remembered login is used only when it was asked for every one of them. So after you add names to `scopes`, the next `start` in a terminal logs in again. A login with more scopes than the target names is still used.
- **Log out.** `ksproxy secrets forget shop/cloudflare` (`PROJECT/TARGET`). To log in again with fewer permissions, run it first.

> [!NOTE]
> A client secret that a server gives is never kept. `vault/clients.json` holds no secret.

**Example.** Forget a login of the target `cloudflare` in the project `shop`, then log in again at the next `start`:

```text
ksproxy secrets forget shop/cloudflare
ksproxy start --project shop --all
```

<details>
<summary>What a login file holds, and vault/clients.json</summary>

- **The file of a login** holds the short token and the long token, when the short one ends, the server's `url`, the authorization server, the client id, the scopes that were asked, and the revocation address of the authorization server, when it has one, where `ksproxy secrets forget` tells it that the login is over.
- **A lock file** next to the login makes two processes take turns to renew it. In a rare race both may renew; the server then refuses one, and that login ends.
- **A login that cannot be read** is not used, and the next login replaces it.
- **A failed write.** `start` says `the login was not remembered: REASON` or `the renewed login was not remembered: REASON; the next start logs in again`, on the terminal only.
- **`vault/clients.json`** holds the client id that each authorization server gave ksproxy, for each answer address, so that a login does not register ksproxy again. It is written at the registration, before the login is done, also when the login then fails or is stopped. It is plain JSON, not encrypted, private to you (mode 0600). Without a `callbackPort`, every browser login registers again, since the answer address has another port each time. The newest 100 entries are kept.

</details>
