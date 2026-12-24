# Let your agent propose a target

Ask an AI agent to write the inventory entry for a target. It only proposes; you read, apply and start.

**Contents**

- [What this is](#what-this-is)
- [The rules that keep you in control](#the-rules-that-keep-you-in-control)
- [The prompt](#the-prompt)
- [Example: logs of a service on a server](#example-logs-of-a-service-on-a-server)
- [Example: a database behind a bastion server](#example-a-database-behind-a-bastion-server)
- [Every kind](#every-kind)
- [Read the proposal before you use it](#read-the-proposal-before-you-use-it)

## What this is

You tell the agent what to reach. It answers with:

1. **One entry** for your inventory.
2. **`ksproxy check` lines** that test the rules of that entry.
3. **The commands** `ksproxy doctor` and `ksproxy start`.

You edit the inventory and start ksproxy in your own terminal.

- **A session already runs?** Stop it with Ctrl-C before `doctor`, then start again with every target you want, for example `ksproxy start --ssh web1 --pg shop-db`: `start` opens only the targets you name.
- **While you reconnect** a target (`ksproxy reconnect`), a call to it is refused with `this target is being connected again by the owner; try again in a moment`. The agent may try again later.

## The rules that keep you in control

> [!IMPORTANT]
> **The agent never edits the inventory, or anything in the config folder or the state folder of ksproxy.** An agent that could write its own rules would give itself access.

- **The folders.** By default `~/.config/ksproxy` (the inventory and the project files) and `~/.ksproxy` (the sessions and the log). The variables `KSPROXY_CONFIG_DIR`, `XDG_CONFIG_HOME` (the folder is then `XDG_CONFIG_HOME/ksproxy`, and it counts only when `KSPROXY_CONFIG_DIR` is not set) and `KSPROXY_STATE_DIR` move them.
- **Refused.** A `local` target whose folder overlaps either folder, and any wildcard argument of a local target that names them (see [kinds/local.md](kinds/local.md)).
- **Not checked.** A path you write into a rule yourself, what the program itself opens, and a shell of yours, which can still write there.

> [!WARNING]
> Do not give the agent a shell of yours. Run it without a general shell, in a sandbox or as another user, as the README says: "Run the agent without a shell of yours, in a sandbox, or as another user." See [SECURITY.md](../SECURITY.md#hardening-the-agent).

- **No start, no doctor.** The agent never runs `ksproxy start`, and does not run `ksproxy doctor` either. `start` runs in your terminal, holds the secrets and may ask you for a password there. `doctor` with no names opens every target with your keys and your environment.
- **No secret.** The agent never sees a secret. It names where one comes from, such as `{ "from": "secret", "key": "SHOP_DB_PASSWORD" }`. You give the value: `ksproxy secrets set SHOP_DB_PASSWORD`, or type it when `start` asks. See [SECRETS.md](SECRETS.md).

## The prompt

Copy this text as it is, and add what you want the agent to reach.

```text
You help me set up ksproxy targets. You only PROPOSE; I apply.

The format is in these two pages. Read them before you answer:
https://github.com/ksproxy/cli/blob/main/docs/kinds/LIST.md
https://github.com/ksproxy/cli/blob/main/docs/RULES.md
LIST is the list of the inventory that the entry goes in (item 1
below), such as postgres: that page has the fields, the rules and
the examples of the kind. RULES.md has the fields that every kind
shares and the rule tokens. For a service kind, also read
SERVICES.md, and for a target behind a server, TUNNELS.md, both in
the same folder as RULES.md. SECRETS.md there says how an entry
names a secret, under "credentials".

When I ask for access to something:
1. Propose ONE inventory entry as a JSON code block. Say which list of
   the inventory it goes in: ssh, kubernetes, local, http, command,
   elasticsearch, rabbitmq, redis, postgres, mysql, sqlite, oracle, mongodb,
   kafka, cassandra, mcp or mssql. Propose only what I asked for. Offer anything more
   separately, and say what it adds. If a part of the entry can reach
   more than I asked (a search that takes any query, a tool whose
   other arguments are free), leave it out of the entry and offer it
   separately. For an MCP server, ask me for its tool names and their
   arguments; do not guess them.
2. Keep it read-only and as narrow as the task needs: fixed paths and
   fixed names in the rules, a number limited by a regex where a
   command takes one, no "allow": "any", no wide regex. A `regex(`
   rule must match the whole call, its words joined by single spaces
   (on kubernetes too). In it `.` matches any character, a space too:
   write every backslash twice in the JSON, so `\\.` for a dot. For a
   name that changes, use `[a-z0-9][a-z0-9_-]*`: it starts with a
   letter or digit and holds no `.` or `/`, so it can match neither a
   flag nor `..`. Write any fixed part after it, as in
   `[a-z0-9][a-z0-9_-]*\\.log` for a log file. If a name needs a dot,
   write the dot as a fixed `\\.` between two such classes. Do not end
   a rule with `...` unless I asked for any arguments. If I asked for
   a change, list the write rules separately and say what each one
   lets you do.
3. Never write a secret. Name its source under "credentials" in the
   entry, such as {"from": "secret", "key": "SHOP_DB_PASSWORD"} (for a
   command target or a local mcp server, as a value in "env"), and tell
   me to run `ksproxy secrets set NAME` before I start ksproxy. Do not
   propose "from": "bash": it runs a command as me. Use "from": "file"
   only for a file that I name.
4. Give me `ksproxy check KIND NAME CALL` lines for two calls that
   must be allowed and two that must be refused, so that I can test
   the rules. KIND is one of: ssh, kube, local, http, command, es, mq,
   redis, pg, mysql, sqlite, oracle, mongo, kafka, cassandra, mcp, mssql. Quote for my shell a SQL
   statement, the JSON of an mcp call, and any word with one of
   * ? ( ) [ ] { } $ ; | & < > ` \ ~ ! #. Use single quotes. You may
   use double quotes around a statement that holds single quotes only
   when it holds no $, `, \ or !. Otherwise use single quotes and
   write each single quote inside as '\'' (so it's becomes 'it'\''s').
   I must add the entry to my inventory before these lines work.
5. Give me the commands to run: `ksproxy doctor` first, then
   `ksproxy start`. `doctor` takes the arguments of `start`
   (the kind flags, `--all`, `--project NAME`) except `--log-format`, or
   target names as plain words. Use the flag of the kind and the target
   name. The flag of a kind is `--` followed by its KIND word from item 4, for example
   `ksproxy doctor --ssh web1`, `--kube` for kubernetes, `--pg` for
   postgres; mcp has none, sqlite has none, oracle has none, cassandra has none and
   mssql has none. For an `mcp`, `sqlite`, `oracle`, `cassandra` or `mssql` target: `ksproxy doctor NAME`,
   then `ksproxy start` with no flag, which asks me which targets to
   open, or `ksproxy start --all` (which opens every target of the
   inventory). If a session already runs, tell me to stop it with
   Ctrl-C before `doctor` (doctor fails while a session of the project
   runs), and to start again with every target I want.
6. Say plainly what the entry lets you do that I may not expect.

Never edit the inventory file, or anything in the config folder or the
state folder of ksproxy (by default ~/.config/ksproxy and ~/.ksproxy,
or the folders that KSPROXY_CONFIG_DIR, XDG_CONFIG_HOME/ksproxy or
KSPROXY_STATE_DIR point to). Never edit your own MCP client
configuration. Never read a kubeconfig, a Kafka client file, a CA file,
ssh keys or any file that holds a secret: ask me what you need to know.
Never run `ksproxy start`, `ksproxy doctor`, `ksproxy init` or
`ksproxy token` yourself. If a tool answers that no session is
running, tell me which `ksproxy start` command to run, and wait.
```

- **Backslashes.** Written twice in the prompt: a dot is `\\.`, as the agent writes it in the JSON.
- **GitHub `main`.** The two pages are read from there and may describe a newer version than yours.
- **A project.** If the target belongs to a project, tell the agent. The commands then get `--project NAME`:

  ```text
  ksproxy check --project NAME ssh web1 ...
  ksproxy doctor --project NAME --ssh web1
  ksproxy start --project NAME --ssh web1
  ```

  In `check`, `--project NAME` comes before the kind. In an MCP entry for every project (`ksproxy mcp --all-projects`), the agent names a target `PROJECT/TARGET`, for example `shop/web1`. See [PROJECTS.md](PROJECTS.md).

## Example: logs of a service on a server

You ask: "Let me read the nginx logs on web1."

**1. The entry.** A good answer puts this in the `ssh` list of the inventory:

```json
{
  "name": "web1",
  "host": "web1.example.com",
  "description": "shop web server, nginx logs only",
  "allow": [
    "regex(journalctl -u nginx -n [1-9][0-9]{0,2} --no-pager)",
    "regex(tail -n [1-9][0-9]{0,2} /var/log/nginx/error\\.log)"
  ]
}
```

It is narrower than the entry of [docs/kinds/ssh.md](kinds/ssh.md#examples):

- **Limited number.** At most 999 lines.
- **One file.** Only `error.log`. A `regex(` rule must match all the words of the call, joined by single spaces. The dot is written `\\.`: a bare `.` matches any character, a space too, and `tail -n 50 /var/log/nginx/error log` would read two files.

**2. Test the rules.** Add the entry to your inventory first: `ksproxy check` reads it from there.

- **Allowed:** `ksproxy check ssh web1 journalctl -u nginx -n 200 --no-pager`
- **Allowed:** `ksproxy check ssh web1 tail -n 50 /var/log/nginx/error.log`
- **Refused:** `ksproxy check ssh web1 journalctl -u nginx -n 100000 --no-pager`: the number has more than 3 digits: `DENIED: not on the allowlist for this target`.
- **Refused:** `ksproxy check ssh web1 tail -n 50 /etc/shadow`: the rules name one file: `DENIED: not on the allowlist for this target`.
- **Refused:** `ksproxy check ssh web1 tail -n 50 /var/log/nginx/error log`: two files: `DENIED: not on the allowlist for this target`.
- **Refused:** `ksproxy check ssh web1 sudo tail -n 50 /var/log/nginx/error.log`: `sudo` is no rule: `DENIED: not on the allowlist for this target`.

**3. Run it.** If a session already runs, stop it with Ctrl-C in its terminal before you run `doctor`, then start again with every target you want, for example `ksproxy start --ssh web1 --pg shop-db`: `start` opens only the targets you name. `doctor` finds every problem; `start` opens the target:

```text
ksproxy doctor --ssh web1
ksproxy start --ssh web1
```

> [!WARNING]
> Warning from the agent: "Use a login without `sudo` rights on web1. The rules match words. The rights of the login are what really stops a change. This entry lets me read the nginx error log and the nginx messages of the journal, and both can show addresses and URLs of your visitors."

## Example: a database behind a bastion server

You ask: "Let me read the orders table of the shop database. Only bastion1 can reach it."

**1. The entry.** A good answer puts this in the `postgres` list of the inventory:

```json
{
  "name": "shop-db",
  "host": "db1.example.com",
  "database": "shop",
  "credentials": {
    "user": "agent_ro",
    "password": { "from": "secret", "key": "SHOP_DB_PASSWORD" }
  },
  "tls": "verify",
  "caFile": "~/certs/db-ca.pem",
  "tunnel": { "host": "bastion1" },
  "description": "shop database through bastion1, orders only, read only",
  "allow": [
    "select id, status, total from orders where id = *",
    "select count(\\*) from orders where status = *"
  ]
}
```

- **`agent_ro`.** A database user that can only read the table `orders`. Create it first.
- **`tunnel`.** `ksproxy start` reaches the database through `bastion1`. See [TUNNELS.md](TUNNELS.md).
- **`*`.** One value: a number or a string in single quotes, never a name. The SQL star is written `\*`, in the file `\\*`. `id = *` reads one order by its id and nothing else.
- **`"tls": "verify"`.** Checks the certificate against `caFile` (without it, the CAs of the system). Leave out both `tls` and `caFile`, and the target uses `prefer`.

**2. Test the rules.** Add the entry to your inventory first.

- **Allowed:** `ksproxy check pg shop-db "select id, status, total from orders where id = 42"`
- **Allowed:** `ksproxy check pg shop-db "select count(*) from orders where status = 'open'"`
- **Refused:** `ksproxy check pg shop-db "update orders set status = 'paid' where id = 42"`: `DENIED: "update" can change data or the schema, and this target is read-only`.
- **Refused:** `ksproxy check pg shop-db "delete from orders where id = 42"`: `DENIED: "delete" can change data or the schema, and this target is read-only`.
- **Refused:** `ksproxy check pg shop-db "select id, status, total from orders where id = 42 or 1 = 1"`: the statement has more words than the rule: `DENIED: not on the allowlist for this target`.
- **Refused:** `ksproxy check pg shop-db "select * from orders"`: the rules name three columns: `DENIED: not on the allowlist for this target`.

**3. Run it.** If a session already runs, stop it with Ctrl-C in its terminal before you run `doctor`, then start again with every target you want: `start` opens only the targets you name. Remember the password, hidden, in your own terminal, and run both commands there. `doctor` never asks, so do this first. `ksproxy start` may ask for the ssh password of `bastion1`:

```text
ksproxy secrets set SHOP_DB_PASSWORD
ksproxy doctor --pg shop-db
ksproxy start --pg shop-db
```

> [!WARNING]
> Warning from the agent: "If you leave out `tls`, the servers on the route can read and change the traffic. I did not write the password: you set it with `ksproxy secrets set SHOP_DB_PASSWORD`."

## Every kind

The prompt works for every kind. Each row of the table gives the list, the flag of `start`, the secret, the `tunnel` and a sample request. The secret is named by keys under `credentials`; the old fields still work with a warning until 1.0 ([SECRETS.md](SECRETS.md#the-old-fields)). Each kind has its own page, `docs/kinds/LIST.md`, with its reference and at least two full examples: the last column links to its examples.

<details>
<summary>The table of every kind</summary>

| Kind | List in the inventory | Flag of `start` | Secret you set | `tunnel` | A request | Examples |
|---|---|---|---|---|---|---|
| `ssh` | `"ssh"` | `--ssh` | none: your own ssh keys, which is the better way. Or `credentials.password`, the login password of a server that has no key ([ssh](kinds/ssh.md#a-saved-password)); old: `passwordEnv`. A password in the terminal of `start` works as before | no (a server behind a server uses `jumps`) | "Let me see the disks of web1." | [ssh](kinds/ssh.md#examples) |
| `kubernetes` | `"kubernetes"` | `--kube` | none in the entry: `credentials.kubeconfig`, a whole file ([Files as secrets](SECRETS.md#files-as-secrets)); old: `kubeconfig` | its own, with other fields: see [kinds/kubernetes.md](kinds/kubernetes.md#the-fields) | "Let me look at the pods of the cluster lab." | [kubernetes](kinds/kubernetes.md#examples) |
| `local` | `"local"` | `--local` | none | no | "Let me read the git log of my project folder." | [local](kinds/local.md#examples) |
| `http` | `"http"` | `--http` | none, or `credentials.token` (with `scheme`), or `credentials.user` with `password`, or `credentials.headers`; old, inside `auth`: `bearerEnv`, `basicUserEnv` with `basicPasswordEnv`, `headerEnv` (with `headerName`) | yes | "Let me read the dashboards of Grafana." | [http](kinds/http.md#examples) |
| `command` | `"command"` | `--command` | a source object for each secret value in `env`; old: `fromEnv` | no | "Let me list the open issues with the GitHub CLI." | [command](kinds/command.md#examples) |
| `elasticsearch` | `"elasticsearch"` | `--es` | none, or `credentials.user` with `password`, or `credentials.apiKey`; old: `userEnv` with `passwordEnv`, or `apiKeyEnv` | yes | "Let me search the log indices for errors." | [elasticsearch](kinds/elasticsearch.md#examples) |
| `rabbitmq` | `"rabbitmq"` | `--mq` | none, or `credentials.user` with `password`; old: `userEnv` with `passwordEnv` | yes | "Let me see the size of the queues." | [rabbitmq](kinds/rabbitmq.md#examples) |
| `redis` | `"redis"` | `--redis` | none, or `credentials.password`, or `user` with `password`, or `uri` (the whole connection string); old: `passwordEnv`, `userEnv`, `uriEnv` | yes | "Let me read the cache keys of the shop." | [redis](kinds/redis.md#examples) |
| `postgres` | `"postgres"` | `--pg` | `credentials.password` (with `user` for the user name), or `credentials.uri` (the whole connection string); old: `passwordEnv`, `userEnv`, `uriEnv` | yes | "Let me read the orders table." | [postgres](kinds/postgres.md#examples) |
| `mysql` | `"mysql"` | `--mysql` | `credentials.password` (with `user` for the user name), or `credentials.uri` (the whole connection string); old: `passwordEnv`, `userEnv`, `uriEnv` | yes, without `"tls": "verify"` or `caFile` (see [TUNNELS.md](TUNNELS.md)) | "Let me read the customers of the crm database." | [mysql](kinds/mysql.md#examples) |
| `sqlite` | `"sqlite"` | none: `ksproxy start` with no flag asks which targets to open, or use `--all` | none | yes, read-only: `sqlite3` runs on the last server of the route | "Let me read the orders in the shop database file." | [sqlite](kinds/sqlite.md#examples) |
| `oracle` | `"oracle"` | none: `ksproxy start` with no flag asks which targets to open, or use `--all` | `credentials.password` (with `user` for the user name); old: `passwordEnv`, `userEnv` | yes | "Let me read the orders in the erp database." | [oracle](kinds/oracle.md#examples) |
| `mongodb` | `"mongodb"` | `--mongo` | `credentials.uri` (the whole connection string); old: `uriEnv` | yes, for a `mongodb://` string with one host and none of the options that [TUNNELS.md](TUNNELS.md) names | "Let me read the orders of the shop database." | [mongodb](kinds/mongodb.md#examples) |
| `kafka` | `"kafka"` | `--kafka` | none in the entry: `credentials.clientConfig`, a whole file ([Files as secrets](SECRETS.md#files-as-secrets)); old: `clientConfig` | no | "Let me see the lag of the consumer group billing." | [kafka](kinds/kafka.md#examples) |
| `cassandra` | `"cassandra"` | none: `ksproxy start` with no flag asks which targets to open, or use `--all` | `credentials.password` (with `user` for the user name); old: `passwordEnv`, `userEnv` | yes | "Let me read the clicks of a day." | [cassandra](kinds/cassandra.md#examples) |
| `mcp` | `"mcp"` | none: `ksproxy start` with no flag asks which targets to open, or use `--all` | a source object for each secret value in `env` for a local server (old: `fromEnv`); `credentials.token` (and `user`) with `login` for a remote one (old: `tokenEnv`, `userEnv`); or none with `"login": "oauth"`: a login in your browser, kept in the store | no | "Let me read the issues of the Jira project SHOP." | [mcp](kinds/mcp.md#examples) |
| `mssql` | `"mssql"` | none: `ksproxy start` with no flag asks which targets to open, or use `--all` | `credentials.password` (with `user` for the user name); old: `passwordEnv`, `userEnv` | yes | "Let me read the customers in SQL Server." | [mssql](kinds/mssql.md#examples) |

</details>

- **A route written once.** A `postgres`, `mysql`, `oracle`, `cassandra`, `mssql` or `redis` target may name a `portforward` in place of its host and port, and an `http`, `elasticsearch`, `rabbitmq` or `mongodb` target beside its address, never with a `tunnel`: see [TUNNELS.md](PORTFORWARDS.md#in-short).
- **The word for `ksproxy check`** is the flag without `--` (`kube`, `pg`, `mongo`, `es`, `mq`), or `mcp`, `sqlite`, `oracle`, `cassandra` or `mssql`.
- **A secret that is a file** (a kubeconfig, a Kafka client file) is named in the entry, never written in it: as `{ "from": "secret", "key": NAME }` after your `ksproxy secrets set NAME --from-file PATH`, or as `{ "from": "file", "key": PATH }` for a file that you name ([Files as secrets](SECRETS.md#files-as-secrets)). Do not let the agent read the file.
- **For `mcp`,** `ksproxy start` with no flag asks which targets to open (or use `ksproxy start --all`), and `ksproxy doctor` checks it by its name (`ksproxy doctor jira`) or with `--all`. `ksproxy doctor` does not print the names of the tools of an MCP server: it prints how many the server listed and how many the rules export, and it names any tool of the rules that the server does not list.

## Read the proposal before you use it

> [!IMPORTANT]
> The `ksproxy check` lines and your own reading are the control. The prompt only makes a good proposal more likely.

Look for these before you copy an entry into your inventory:

- **`"allow": "any"`.** It allows every call. A read-only task has no reason for it.
- **A `*` where a number or file name should be fixed.** `head -n * FILE` reads the start of the file up to the output limit. `regex(head -n [1-9][0-9]? FILE)` limits it to 99 lines.
- **`...` at the end of a rule.** It allows any words after it: `get pods -n shop ...` also allows `get pods -n shop -A` and `get pods -n shop -n kube-system`.
- **A namespace that is only in the words.** On a `kubernetes` target, a `-n shop` in a rule keeps other namespaces out only when nothing can follow it. The role behind the kubeconfig is the real limit.
- **A wide `regex(`.** `.*` or `\S+` also matches an option, such as `-delete`.
- **A `.` in a `regex(`.** The pattern must match the whole call, its words joined by single spaces. A `.` matches any character, a space too, so write `\\.` in the file for a dot. A class such as `[a-z0-9./-]+` also matches a flag, and `a/../../etc/shadow`. For a name that changes, use `[a-z0-9][a-z0-9_-]*`: it starts with a letter or digit and holds no `.` or `/`. Write any fixed part after it, as in `[a-z0-9][a-z0-9_-]*\\.log`, and write a dot inside a name as a fixed `\\.` between two such classes.
- **`review` on the target.** A call that no rule allows can be sent to a model, which may allow it (see [MODEL-REVIEW.md](MODEL-REVIEW.md)).
- **More than you asked for.** A proposal for "the keys of a cache" that also allows `GET *` lets the agent read every value. Ask for less.
- **Write words on a read target.** Look for `update`, `delete`, `insert`, `restart`, `apply`, `sudo` and the like, and for `"readOnly": false` (postgres, mysql, sqlite, oracle, cassandra, mssql), `"writes": true` (mongodb, kafka), `"joins": true` (mongodb: `$lookup` and the like read other collections), `manifestRoots` (kubernetes: allows `apply -f`), `fileRoots` (kubernetes: allows `create configmap --from-file`, which sends the files of those folders to the cluster, where the agent can read them back), and `programs` with `paths` on a local target.
- **A login with more rights than the task needs.** The account behind the target is the real boundary. A rule only matches words.
- **A connection string or a user name.** A proposal may name `credentials.uri` for a `postgres`, `mysql` or `redis` target, and `user` also for an `oracle`, `cassandra` or `mssql` one. A source names where a value is, never the value. Only `user` may be a plain name. Look that no source stands in two keys, and that `user` and `password` are not swapped: a password that goes to the client as the user name is shown on its command line and in its error.
- **A password for an ssh server.** A proposal may name `credentials.password` for an `ssh` target, the `tunnel.credentials.password` of a service or `kubernetes` target, or an entry under `portforwards`. It names a source, never a value, and a key is the better way: ask whether the owner can install one. Look that `options` has no `StrictHostKeyChecking` other than `yes`, `true` or `ask` (ksproxy refuses it with a password), and that no `jumps` entry holds a password: a jump has no field for one.
- **A `"from": "bash"` source.** It runs a command as you, at `start`, `doctor` and `portforward`. Read the line before you use it.
- **A `"from": "file"` or `"env"` source.** It reads that file or variable and sends it to the target's server. Look that it is the one you meant, and that the address is yours.
