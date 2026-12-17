# ksproxy

One place for every connection your AI agents use. ksproxy puts your servers, clusters, databases, queues, HTTP APIs and MCP servers behind one MCP server with an allow list, and keeps their secrets in one place, so no agent ever holds a credential.

- **One MCP entry for everything.** Give each agent one entry, `ksproxy mcp`, in place of a server, a key and a config for each tool. ssh, Kubernetes, databases, queues, HTTP APIs and other MCP servers all come through it, and one entry can serve every project (`ksproxy mcp --all-projects`).
- **One place for your secrets.** A token, password or key comes from a variable, from a command of your password manager, or from ksproxy's encrypted store, where you type it once. No agent config, `.mcp.json` or `.env` of a tool has to hold it. `ksproxy secrets` lists them by name, never by value.
- **The agent never holds a credential.** You run `ksproxy start` and leave it running. The agent reaches your targets only through ksproxy's MCP server.
- **Default deny.** Every call is checked against the target's allow list. Anything not allowed is refused.
- **Everything is logged,** in your terminal as it happens and in your browser with `ksproxy start --view`. Ctrl-C closes all access.
- **Works with** any MCP client that can run a local command (`ksproxy mcp`), such as Claude Code, and over your network with clients that send a token in a header.

[Homepage](https://ksproxy.github.io/cli/) · [Examples for every kind](docs/EXAMPLES.md) · [Works with](docs/WORKS-WITH.md) · [Changelog](CHANGELOG.md) · [Security](SECURITY.md)

**Contents**

- [New in 0.19.1](#new-in-0191)
- [New in 0.19.0](#new-in-0190)
- [New in 0.18.0](#new-in-0180)
- [New in 0.17.0](#new-in-0170)
- [What you can do with it](#what-you-can-do-with-it)
- [What it is for, and what it is not](#what-it-is-for-and-what-it-is-not)
- [Install](#install)
- [Quick start](#quick-start)
- [Targets and rules](#targets-and-rules)
- [Model review (optional)](#model-review-optional)
- [Projects](#projects)
- [Network access](#network-access)
- [Inventory permissions](#inventory-permissions)
- [Security model and limits](#security-model-and-limits)
- [Development](#development)

## New in 0.19.1

- **The log shows the newest line first.** `ksproxy log` prints the newest entry first (`-n N` still takes the newest N, `--json` has the same order), the log of `ksproxy --interactive` has it at the top (`down`, `pagedown` and `end` go toward the older lines, `home` to the newest), and so does the web page.
- **A long warning is kept whole.** A `WARN` or `SKIPPED` line is no longer cut at 120 characters in the log; the web page and `ksproxy log` show up to 2,000 characters of it.
- **A new Projects panel on the web page.** Overview shows a grid of projects, the Targets screen a list with columns, the lanes are grouped by project under "Last 10 minutes", and Rules split `built-in` into `no rule` and `ksproxy check`, rows that open Logs ([the web page](docs/WEB-PAGE.md)).
- **Smaller changes to the web page.** Dates on old log lines, a layout for a phone, and a hint under Check on Agents.

## New in 0.19.0

- **ksproxy checks who can change the inventory.** Before they open or run anything, `start`, `doctor`, `portforward`, `--interactive`, `secrets` and `reconnect` refuse an inventory file, or a folder above it, that another user (not root) owns or that others can write, and name the file and the fix. The extra CA files and known hosts files that the inventory names are held to the same rule. When you can change the inventory yourself, `start` and `doctor` say one `WARN` line. To need sudo for that, keep the inventory in a folder that root owns ([inventory permissions](#inventory-permissions)).
- **A new look for the web page.** Icons instead of buttons with text, pages under every log table, a popup for the detail of a line with a Pretty format toggle, a System, Light or Dark theme, and a Commands screen with every command and option of ksproxy ([the web page](docs/WEB-PAGE.md)).
- **mysql works again on MySQL.** Since 0.17.0 every call failed with `ERROR 1232` on MySQL and Percona Server; the time limit is now set as a whole number.
- **`start --web` is now `start --view`.** `--web` is no longer accepted; it gets the error of any unknown option.

## New in 0.18.0

- **More logins and headers for `http`.** `auth.scheme` with `auth.tokenEnv` sends a key after its own word, `secretHeaders` sends secret headers from variables, and `headers` sends plain ones ([the http kind](docs/kinds/http.md)).
- **Headers for a remote `mcp` server.** `headers` and `secretHeaders` go only to the server's own address, never to an address of its login ([the mcp kind](docs/kinds/mcp.md)).
- **Plain values in `command`.** `env` may hold a plain text, such as `AWS_REGION`, beside `fromEnv` secrets ([the command kind](docs/kinds/command.md)).
- **Warnings for secrets in the wrong place.** A header, rule, description, command word or address that looks like a secret gets a warning, and a plain header or env value that looks like one is refused.
- **A saved password for ssh.** `passwordEnv` on an `ssh` target keeps the login password in the store, typed once and used again at each `start`; a server that takes the key alone is tried with the key alone when no value is found ([secrets](docs/SECRETS.md)).
- **A web page.** `ksproxy start --web` (`--view` from 0.19.0) shows your projects, targets, the log as it grows, the secrets by name and the text to connect an agent, in your browser, only on this machine ([the web page](docs/WEB-PAGE.md)).
- **Works with.** The tools that were tried on real servers are in [Works with](docs/WORKS-WITH.md).

## New in 0.17.0

- **A table at start.** `ksproxy start` shows each target with its kind, status, description and rules, with no column for the host or address ([example](https://ksproxy.github.io/cli/#log)).
- **One screen for your projects.** `ksproxy --interactive` shows every project, its targets and the log, starts and stops the projects, and reconnects their targets ([interactive screen](docs/INTERACTIVE.md)).
- **Port forwards.** Write a route through an ssh server or a Kubernetes cluster once, in `portforwards`, and let several targets use it ([port forwards](docs/TUNNELS.md#the-portforwards-section)).
- **Ports for yourself.** A port forward with a `localPort` gives your own programs `127.0.0.1:PORT`, with `ksproxy start --portforward` or alone with `ksproxy portforward` ([a port for yourself](docs/TUNNELS.md#a-port-for-yourself-localport)).
- **Connection strings from a variable.** `uriEnv` on `postgres`, `mysql` and `redis`, and `userEnv` on `postgres` and `mysql`, so the inventory holds no login ([which field takes a variable](docs/SECRETS.md#which-field-takes-a-variable)).
- **The inventory under `targets`.** `ksproxy init` writes the kinds under `targets`, and the older form is still read ([targets and rules](#targets-and-rules)).
- **Connect your agent in one line.** `ksproxy mcp-template claude` prints the line for Claude Code, and `ksproxy mcp-template json` the config for other agents ([quick start](#quick-start)).
- **Security fixes.** SQL that hides a keyword from your rules is refused, such as `1union`. Read [what to check in your inventory](CHANGELOG.md#0170---2026-12-16) before you update.

All changes: [CHANGELOG.md](CHANGELOG.md).

## What you can do with it

- **Read the logs of a service on a server,** with a command such as `journalctl -u nginx -n 200 --no-pager` ([ssh examples](docs/kinds/ssh.md#examples)).
- **Look at a cluster** with `exec`, port forwarding and secrets kept closed unless a rule names them ([kubernetes examples](docs/kinds/kubernetes.md#examples)).
- **Read a few rows of a database** with a read-only user ([postgres examples](docs/kinds/postgres.md#examples)), or of a SQLite file ([sqlite examples](docs/kinds/sqlite.md#examples)). A database that only a bastion server can reach works too, with the limits in [docs/TUNNELS.md](docs/TUNNELS.md): add `"tunnel": { "host": "bastion1" }` to the target, or name a port forward with `"portforward": "NAME"`.
- **Count the rows of a large file on a server** and bring back only the number ([ssh examples](docs/kinds/ssh.md#examples), under "Another example").
- **Call an HTTP API** whose token the agent never sees ([http examples](docs/kinds/http.md#examples)). Besides a bearer or basic login, `auth.scheme` with `auth.tokenEnv` sends a key after its own word, `secretHeaders` sends secret headers, and `headers` sends plain ones. The tools that were tried are in [Works with](docs/WORKS-WITH.md).
- **Use the tools of an MCP server** through an allow list ([mcp examples](docs/kinds/mcp.md#examples)). A remote server can also get fixed headers: `headers` for plain text and `secretHeaders` for a key in a variable. A `command` target takes plain values in `env` (`"AWS_REGION": "eu-west-1"`) beside the secrets named with `fromEnv`.
- **Log in to a remote MCP server in your browser** (`"login": "oauth"`): ksproxy keeps the login in its encrypted store and renews it, and the agent never sees it ([the browser login](docs/kinds/mcp.md#the-oauth-login-in-a-browser)).
- **Work behind a company TLS proxy** that replaces certificates with its own: name its root CA with `"extraCaFiles"` in the inventory or `--extra-ca-file` on `ksproxy start` ([trusting a proxy's CA](docs/SERVICES.md#trusting-a-proxys-ca)).
- **Let your agent propose a target** for you to read and apply: a prompt that makes it answer with one entry, the `ksproxy check` lines and the commands ([agent setup](docs/AGENT-SETUP.md)).

## What it is for, and what it is not

- **For** developing and debugging with an AI agent: read logs, inspect a cluster, read a few rows, check a queue. When ksproxy is not sure, it refuses.
- **One call, one answer.** No interactive shell, no open connection between calls, no streaming, no file transfer (one exception: kubectl `create configmap --from-file` sends files of a `fileRoots` folder to the cluster, see [kubernetes](docs/kinds/kubernetes.md#the-kubernetes-command-gate)). To work with a large file, let the server filter or count, and bring back only the result: see [ssh examples](docs/kinds/ssh.md#examples), under "Another example".
- **Output is cut at 256 KiB** per stream, and the answer says so near its top, where a client that shortens long answers still shows it. On ssh, Kubernetes and local targets the line says how much is shown, and the answer also shows the last 16 KiB; the sizes are close, not exact. On the other targets the answer shows the first 256 KiB (a little less when paths were removed from it) with `[stdout cut at 256 KiB: the rest was left out]` and no end part, and a call that did not end on its own (a time limit, a broken reply) loses its last 1 KiB at least, back to the end of a line, so a short output of a call that timed out is not shown: make such a call end on its own. A hint of the kind says how to narrow the call (`tail -n 200`, a `LIMIT`, the API's paging). Raise `maxOutputKiB` for one target (at most 4 MiB). MongoDB returns at most 100 documents and MySQL 1,000 rows per call.
- **A call has a time limit:** 60 seconds by default, 600 at most. A command already running on a server may go on there.
- **Rules match words, not meaning.** The rights of the account behind each target are the real boundary: use read-only accounts.
- **Not a wall against your own user.** A process that runs as you can reach what `ksproxy start` holds. Run the agent without a shell of yours, in a sandbox, or as another user.

## Install

```
npm install -g @ksproxy/cli
```

- **Node.js 24 or later and `ssh`,** on macOS or Linux. No npm dependencies.
- **Clients only for the kinds you use:** `kubectl`, `psql`, `mysql` or `mariadb`, `sqlite3` 3.37 or later, `mongosh`, the Kafka clients.
- **`env -S` is needed** (macOS, or GNU coreutils 8.30 or later): `ksproxy` starts Node through it with `--disable-sigusr1`.
- **From a checkout:** `git clone https://github.com/ksproxy/cli.git ksproxy`, `cd ksproxy`, `npm link`.

## Quick start

1. **`ksproxy init`** writes a sample inventory to `~/.config/ksproxy/inventory.json` (mode 0600, in a folder of mode 0700 when it makes the folder). It never overwrites a file.
2. **Add your targets,** each with an `allow` list. [docs/EXAMPLES.md](docs/EXAMPLES.md) links to a read-only and a read-and-write target for every kind, on the page of each kind. Test a rule without opening anything: `ksproxy check ssh web1 df -h`. An agent can propose an entry for you to read: see [docs/AGENT-SETUP.md](docs/AGENT-SETUP.md).
3. **`ksproxy start`** asks which targets to open (or use `--all` or the kind flags), then shows a table of the targets with their kind, status, name, description and what they allow, stays in the foreground and prints one line per call. Run it with the environment variables your targets name; ssh may ask for a password in that terminal, or, with `passwordEnv` on the ssh target, take a saved one (a key is still the better way: [docs/kinds/ssh.md](docs/kinds/ssh.md#a-saved-password)). A variable can also get its value from a command of your password manager, or be typed once in that terminal, hidden, and remembered in a private encrypted store: [docs/SECRETS.md](docs/SECRETS.md).
4. **If it fails, run `ksproxy doctor`** with the same arguments, but without `--log-format` and `--portforward`. It checks every target and shows every problem in one run ([docs/DOCTOR.md](docs/DOCTOR.md)).
5. **Connect your agent once.** `start` prints the command that gives you the line. For Claude Code run `ksproxy mcp-template claude`: it prints one line, `claude mcp add ksproxy -- <node> --disable-sigusr1 <path to bin/ksproxy.js> mcp`, that you can copy or pipe to your shell. For every other agent run `ksproxy mcp-template json`: it prints the `mcpServers` JSON. Both take `--project NAME` or `--all-projects`, and neither needs a running session.
6. **Ctrl-C** closes every connection and proxy. The log in `~/.ksproxy/logs/` is kept, with `rules.jsonl`, the rules that each start saw ([docs/SESSION-AND-LOG.md](docs/SESSION-AND-LOG.md)).

To watch it in a browser, add `--view`: `ksproxy start --all --view`. It prints an address with a key on standard error. Open it on this machine to see your projects, targets, logs as they grow and secrets by name, and to copy the text that connects an agent. The page shows no host and no secret value, and it ends with `start` ([docs/WEB-PAGE.md](docs/WEB-PAGE.md)).

One session runs at a time per project: `start` refuses while one is live. To connect one target again while `start` runs, for example after its server was restarted, run `ksproxy reconnect TARGET` in another terminal ([docs/RECONNECT.md](docs/RECONNECT.md)).

| Command | What it does |
|---|---|
| `ksproxy init` | Write a sample inventory. |
| `ksproxy start` | Open targets and serve the agent: `--all`, the kind flags, `--portforward` (the [ports for yourself](docs/TUNNELS.md#a-port-for-yourself-localport)), `-v`, `--log-format`, `--project`, `--all-projects`, `--listen`, `--extra-ca-file`. |
| `ksproxy doctor` | Check every target with the arguments of `start` (but not `--log-format` or `--portforward`), without opening a session. |
| `ksproxy check WORD NAME CALL...` | Say whether a call would be allowed. `WORD` is the kind's flag without `--` (`ssh`, `kube`, `pg`, ...) or `mcp`. |
| `ksproxy status` | Live sessions and the state of each target. |
| `ksproxy list [KIND]` | Every target the inventory files define, by project and kind. It needs no running `start`. |
| `ksproxy portforward [--all \| NAME...]` | Open only your [ports for yourself](docs/TUNNELS.md#ksproxy-portforward-your-ports-without-a-start), without `start`, without targets and without anything for an agent. It stays in the foreground until Ctrl-C. |
| `ksproxy reconnect [--project NAME] TARGET` | Ask the running `start` to close one target and open it again. See [docs/RECONNECT.md](docs/RECONNECT.md). |
| `ksproxy log [-n N] [--denied] [--json \| --log-format FORMAT] [--from ADDRESS]` | The history of calls and events, the newest first. |
| `ksproxy --interactive` | One full-screen view of the projects, their targets and the access log. Start, stop, reconnect and doctor from it. A flag, not a command: nothing may follow it. See [docs/INTERACTIVE.md](docs/INTERACTIVE.md). |
| `ksproxy start --view` | The same `start`, and a page in your browser, only on this machine: projects, targets, logs as they grow, secrets by name and the text to connect an agent. It only shows and copies. See [docs/WEB-PAGE.md](docs/WEB-PAGE.md). |
| `ksproxy token`, `ksproxy token revoke` | The network token's dates, and revoking it. |
| `ksproxy secrets`, `ksproxy secrets set NAME [VALUE]`, `ksproxy secrets forget NAME` | List (with a hint of each value in a terminal), set (typed hidden, or given as VALUE, which then stays in your shell history) and forget the credentials that the store remembers. See [docs/SECRETS.md](docs/SECRETS.md). |
| `ksproxy mcp` | The MCP server. Your agent starts it. `--project NAME` serves one project, `--all-projects` every project that runs. |
| `ksproxy mcp-template claude`, `ksproxy mcp-template json` | Print the line that adds ksproxy to Claude Code, or the `mcpServers` JSON for another agent. `--project NAME` or `--all-projects`. |

Every command but `token` and `secrets` takes `--project NAME`. `start`, `doctor`, `portforward`, `mcp` and `mcp-template` also take `--all-projects`, in place of `--project`.

`start` and `ksproxy log` print log lines in columns: time, kind, name, status, duration and command. When `start` runs several projects, the name is `PROJECT/TARGET`:

```text
19:00:52  --    shop           LIST              list_targets
19:00:59  ssh   shop/web-prod  ok          1.5s  uptime
19:01:01  kube  ops/lab        exit 127   1m02s  get pods
19:01:20  ssh   ops/web1       DENIED            reboot  [not on allowlist]
```

`ksproxy log` shows one project at a time, so its name is the target alone.

`--log-format` takes a pattern of fields, for example `--log-format '{time} {status} {name} {duration} {command}'`, or the word `json`. Put `{status}` before `{command}`: the agent writes the command, so a long one can push the status off the line, or hold a false one. A program should read `ksproxy log --log-format json` (the last 50 entries; `-n` takes up to 5000). See [docs/SESSION-AND-LOG.md](docs/SESSION-AND-LOG.md).

## Targets and rules

The inventory lists your targets by kind, under `targets`:

```json
{
  "targets": {
    "ssh": [
      { "name": "web1", "host": "web1", "allow": ["uptime", "df -h"] }
    ],
    "postgres": [
      { "name": "billing-db", "host": "db.example.com", "database": "billing", "user": "agent_ro", "passwordEnv": "BILLING_DB_PASSWORD", "allow": ["select ..."] }
    ]
  }
}
```

- **Settings of the whole file** stand beside `targets`, not in it: `secrets`, `reviewers`, `extraCaFiles` and [`portforwards`](docs/TUNNELS.md#the-portforwards-section).
- **The older form is still read:** the same kinds at the top level, without `targets`. One file uses one form: ksproxy refuses a file that mixes them and names the keys to move.

| Kind | Flag | What the agent gets | Details |
|---|---|---|---|
| `ssh` | `--ssh` | commands on a server, also one behind another server (`jumps`), after commands such as `sudo su` (`init`), or with a saved login password (`passwordEnv`) | [ssh](docs/kinds/ssh.md), [JUMPS](docs/JUMPS.md) |
| `kubernetes` | `--kube` | kubectl through a gate: `exec`, port forwarding and secrets only where a rule names them | [kubernetes](docs/kinds/kubernetes.md#the-kubernetes-command-gate) |
| `local` | `--local` | a short list of commands in one folder, as you | [local](docs/kinds/local.md) |
| `http`, `command`, `elasticsearch`, `rabbitmq`, `redis`, `postgres`, `mysql`, `mongodb`, `kafka` | `--http`, `--command`, `--es`, `--mq`, `--redis`, `--pg`, `--mysql`, `--mongo`, `--kafka` | requests, statements or client commands, run by `start` with the credential it holds. An `http`, `elasticsearch`, `rabbitmq`, `postgres`, `mysql`, `redis` or `mongodb` target can sit behind a server (`tunnel`) or use a port forward (`portforward`) | [SERVICES](docs/SERVICES.md), [TUNNELS](docs/TUNNELS.md) |
| `sqlite` | none: the picker or `--all` | one SQL statement on a SQLite database file, on this machine or, read-only, on a server (`tunnel`): `sqlite3` runs there. No credential | [sqlite](docs/kinds/sqlite.md), [TUNNELS](docs/TUNNELS.md#a-client-on-a-server) |
| `mcp` | none: the picker or `--all` | the tools of an MCP server, as `TARGET__TOOL` (`PROJECT__TARGET__TOOL` with one entry for every project) | [mcp](docs/kinds/mcp.md) |

Each kind has its own page, with its reference and its examples: [ssh](docs/kinds/ssh.md), [kubernetes](docs/kinds/kubernetes.md), [local](docs/kinds/local.md), [http](docs/kinds/http.md), [command](docs/kinds/command.md), [elasticsearch](docs/kinds/elasticsearch.md), [rabbitmq](docs/kinds/rabbitmq.md), [redis](docs/kinds/redis.md), [postgres](docs/kinds/postgres.md), [mysql](docs/kinds/mysql.md), [sqlite](docs/kinds/sqlite.md), [mongodb](docs/kinds/mongodb.md), [kafka](docs/kinds/kafka.md), [mcp](docs/kinds/mcp.md).

A rule is a list of words matched against the call:

| Token | Matches |
|---|---|
| a literal | that exact word |
| `*` | one word that does not start with `-` |
| `...` | any number of words, at the end only |
| `regex(...)` | the whole call, when it is the whole rule |

- **Example:** `systemctl status *` allows `systemctl status nginx`, not `systemctl status --all`.
- **A word you write opens it.** A thing that a kind keeps closed, such as kubectl `exec` or Redis `FLUSHDB`, is allowed when a rule writes that word; `*`, `...` and `"any"` open nothing ([what a rule opens](docs/RULES.md#what-a-rule-opens)).
- **Strict inventory:** an unknown key is an error, and so is a list or a setting written twice, so a typo never drops a restriction. A missing `allow` refuses everything.
- **`block` takes away.** An optional `block` list on any target refuses what it matches, also under `"allow": "any"` and `review`, and a blocked call is never sent to a reviewer. It is only as strong as `allow` is narrow ([block rules](docs/RULES.md#block-rules)).
- **Every field, and what each token matches on each kind:** [docs/RULES.md](docs/RULES.md) and the page of the kind.

## Model review (optional)

When no rule matches, a model you choose (any OpenAI-compatible API) can approve a call that fits a policy you wrote. Off by default, set per target.

- **Rules and fixed refusals come first.** Only an approval with a certainty you accept (`sure` by default) runs.
- **The model judges words, not effects,** and the agent writes the words: keep write commands on the allow list.
- **The call, the policy and the target name go to the provider;** output and credentials do not.

Details: [docs/MODEL-REVIEW.md](docs/MODEL-REVIEW.md).

## Projects

A project is a set of targets for one agent, in its own inventory file, `~/.config/ksproxy/projects/NAME.json`.

- **Use:** `ksproxy init --project shop`, then `ksproxy start --project shop --all`. Several in one terminal: `--project shop,ops`.
- **One MCP entry for every project:** `claude mcp add -s user ksproxy -- ksproxy mcp --all-projects`. The agent is then offered every project that runs, with targets named `PROJECT/TARGET`. Remove older entries first: see [docs/PROJECTS.md](docs/PROJECTS.md#one-mcp-entry-for-every-project). `ksproxy start --all-projects --all` opens every project in one terminal.
- **Not a wall between your own agents:** any process of your user can reach every project.

Details: [docs/PROJECTS.md](docs/PROJECTS.md).

## Network access

`--listen` serves projects over HTTP to agents on your local network: `ksproxy start --project shop --all --listen 192.168.1.20:7443`.

- **Loopback or private addresses only.** A project is at `/p/NAME/mcp`, the default at `/mcp`.
- **One token for every project,** shown once and valid one year. `ksproxy token revoke` ends it. Keep it as you keep a password.
- **Plain HTTP is the default.** On a shared network, use `--tls-cert FILE --tls-key FILE`.

Details: [docs/NETWORK-ACCESS.md](docs/NETWORK-ACCESS.md).

## Inventory permissions

The inventory decides what ksproxy runs, so ksproxy checks who can change it before it opens anything, as `ssh` does with its key files. The file and every folder above it must belong to you or to root, and others must not write them (a group only when it is your own private group, as on Debian and Ubuntu; a root folder with the sticky bit, such as `/tmp`, may stand above). The extra CA files and the known hosts files that the inventory names are held to the same rule. A bad file refuses the command and the message names the file and the fix. When you can change the file yourself, as in `~/.config/ksproxy`, `start` and `doctor` say one `WARN` line: an agent that runs as you could change the rules before your next start.

To make the inventory need sudo to change, keep it in a folder that root owns and set `KSPROXY_CONFIG_DIR`. On Linux:

```
sudo install -d -m 755 -o root -g root /etc/ksproxy
sudo install -m 644 -o root -g root ~/.config/ksproxy/inventory.json /etc/ksproxy/inventory.json
export KSPROXY_CONFIG_DIR=/etc/ksproxy
```

On macOS use `/usr/local/etc/ksproxy` and `-g wheel`. Edit with `sudoedit`, never `sudo ksproxy`. This keeps an agent that runs as you from editing the rules; it does not stop an agent that has a shell of yours from reading what a running `start` holds or from running its own `ksproxy`. Modes, limits and what is not checked: [SECURITY.md](SECURITY.md#inventory-permissions).

## Security model and limits

The agent never holds a credential; the allow list is a second lock.

- **The allow list binds only the MCP path.** An agent with its own shell can use the sockets and proxy ports directly, or edit the inventory.
- **Who can change the inventory is checked.** Before they open anything, `start`, `doctor`, `portforward`, `--interactive`, `secrets` and `reconnect` refuse an inventory file, or a folder above it, that another user (not root) owns or that others can write (the group too, unless it is your own private group), and name the file and the fix. See [Inventory permissions](#inventory-permissions).
- **Output is returned as it is:** a program that prints a secret leaks it. Only the credentials ksproxy holds are hidden.
- **The account is the boundary:** the remote user's rights, Kubernetes RBAC, the database or service account.
- **A rule is only as safe as the program it allows:** `find`, `awk`, `vim` and `sudo` can run other commands.
- **A `local` target is the riskiest kind:** its commands run as you, on the machine that holds your keys. Keep its list short, and never list a shell, an interpreter or another program that can act as you. See [docs/kinds/local.md](docs/kinds/local.md#in-short).
- **A local MCP server is third-party code that runs as you,** and a rule cannot limit what a query (JQL, a search) reads. See [docs/kinds/mcp.md](docs/kinds/mcp.md#in-short) and [SECURITY.md](SECURITY.md#what-the-mcp-server-changes).
- **Harden the agent:** no general shell, or a shell in a sandbox or as another user. See [SECURITY.md](SECURITY.md#hardening-the-agent) for Claude Code deny rules.

Every limit, and how to report a vulnerability: [SECURITY.md](SECURITY.md).

## Development

`npm test` runs every test (no dependencies) and fails below 100% coverage. The logic is drawn in [docs/LOGIC.md](docs/LOGIC.md), adding a kind is in [docs/KINDS.md](docs/KINDS.md), and the rest is in [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md).

`scripts/e2e.sh` runs the end-to-end tests: ksproxy against real servers in Docker containers ([docs/DEVELOPMENT.md](docs/DEVELOPMENT.md#end-to-end-tests)).
