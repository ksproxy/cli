# ksproxy

One place for every connection your AI agents use. ksproxy puts your servers, clusters, databases, queues, HTTP APIs and MCP servers behind one MCP server with an allowlist, and keeps their secrets in one place, so no agent ever holds a credential.

- **Your agent never needs your secret to connect.** The password, key or token stays with ksproxy, which logs in for it. The agent only acts on the connection that ksproxy has opened.
- **One MCP entry for everything.** Give each agent `ksproxy mcp` in place of a server, a key and a config for each tool. `ksproxy mcp --all-projects` serves every project.
- **One place for your secrets.** ksproxy's encrypted store, where you type one once, a variable, a file or a command of your password manager. No agent config, `.mcp.json` or `.env` needs to hold it. `ksproxy secrets` lists the store by name, never by value.
- **Refused by default.** Every call is checked against the allowlist of its target. A call that no rule allows is refused.
- **Everything is logged,** in your terminal as it happens and in your browser with `ksproxy start --view`. Ctrl-C closes all access.
- **Works with agents on any model.** Any agent program that speaks MCP can use it, such as Claude Code, Codex CLI, Gemini CLI, Cline, Cursor and LM Studio, with Claude, GPT, Gemini, DeepSeek or a local Llama behind it. Over your network, clients that send a token in a header. Setup for each: [docs/AGENTS.md](docs/AGENTS.md).

[Homepage](https://ksproxy.github.io/cli/) · [All docs](docs/README.md) · [Examples for every kind](docs/EXAMPLES.md) · [Works with](docs/WORKS-WITH.md) · [Changelog](CHANGELOG.md) · [Security](SECURITY.md)

**Contents**

- [Install](#install)
- [Quick start](#quick-start)
- [Targets and rules](#targets-and-rules)
- [What you can do with it](#what-you-can-do-with-it)
- [What it is for, and what it is not](#what-it-is-for-and-what-it-is-not)
- [Commands](#commands)
- [Projects, network and model review](#projects-network-and-model-review)
- [Inventory permissions](#inventory-permissions)
- [Security model and limits](#security-model-and-limits)
- [Development](#development)

## Install

One program file, without Node.js (from version 0.25.0):

```
curl -fsSL https://ksproxy.github.io/cli/install.sh | sh
```

Or with npm, on Node.js 24 or later:

```
npm install -g @ksproxy/cli
```

- **You need:** `ssh`, on macOS or Linux. No npm dependencies.
- **Versions, folders, requirements, update:** [docs/INSTALL.md](docs/INSTALL.md).

<details>
<summary>More requirements and install from a checkout</summary>

- **Clients only for the kinds you use:** `kubectl`, `psql`, `mysql` or `mariadb`, `sqlplus`, `sqlite3` 3.37 or later, `cqlsh` of Apache Cassandra, `mongosh`, the Kafka clients, Microsoft's Go `sqlcmd` 1.10.0 or later.
- **With npm, `env -S` is needed** (macOS, or GNU coreutils 8.30 or later): `ksproxy` starts Node through it with `--disable-sigusr1`.
- **From a checkout:** `git clone https://github.com/ksproxy/cli.git ksproxy`, `cd ksproxy`, `npm link`.

</details>

## Quick start

1. **Write a sample inventory.** It never overwrites a file. It goes to `~/.config/ksproxy/inventory.json` (mode 0600, in a folder of mode 0700 when ksproxy makes the folder).

   ```
   ksproxy init
   ```

2. **Add a target** with an `allow` list, then test a rule. Nothing is opened:

   ```json
   {
     "targets": {
       "ssh": [
         { "name": "web1", "host": "web1.example.com", "allow": ["uptime", "df -h", "systemctl status *"] }
       ]
     }
   }
   ```

   ```
   $ ksproxy check ssh web1 df -h
   ALLOWED by rule: df -h
   $ ksproxy check ssh web1 reboot
   DENIED: not on the allowlist for this target. Allowed: uptime; df -h; systemctl status *
   ```

3. **Start it** and leave it running. A table shows each target and its rules, then one line per call. An entry says where each secret comes from, under `credentials` ([docs/SECRETS.md](docs/SECRETS.md)). ssh may ask for a password in this terminal (a key is better).

   ```
   ksproxy start --ssh web1
   ```

4. **Connect your agent once.** `ksproxy mcp-template claude` prints one line for Claude Code (`claude mcp add ksproxy -- <node> --disable-sigusr1 <path to bin/ksproxy.js> mcp`, or `claude mcp add ksproxy -- <path to ksproxy> mcp` with the program file) to copy or pipe to your shell. `ksproxy mcp-template codex`, `gemini` or `cline` prints the add command of that program, and `ksproxy mcp-template json` prints the `mcpServers` JSON for any other. The steps for each program: [docs/AGENTS.md](docs/AGENTS.md). All of them take `--project NAME` or `--all-projects`, and none needs a running session.
5. **Press Ctrl-C to stop.** It closes every connection and proxy. The log in `~/.ksproxy/logs/` is kept ([docs/SESSION-AND-LOG.md](docs/SESSION-AND-LOG.md)).

<details>
<summary>If it fails, watching in a browser, one session at a time</summary>

> [!TIP]
> If `start` fails, run `ksproxy doctor` with the same arguments, but without `--log-format` and `--portforward`: it shows every problem in one run ([docs/DOCTOR.md](docs/DOCTOR.md)). To watch in a browser, add `--view`: the page is only on this machine, shows no host and no secret value, and stops with `start` ([docs/WEB-PAGE.md](docs/WEB-PAGE.md)).

> [!NOTE]
> One session runs at a time per project: `start` refuses while one is running. To connect one target again while `start` runs, run `ksproxy reconnect TARGET` in another terminal ([docs/RECONNECT.md](docs/RECONNECT.md)).

</details>

## Targets and rules

The inventory lists your targets by kind, under `targets`:

```json
{
  "targets": {
    "ssh": [
      { "name": "web1", "host": "web1", "allow": ["uptime", "df -h"] }
    ],
    "postgres": [
      {
        "name": "billing-db", "host": "db.example.com", "database": "billing",
        "credentials": { "user": "agent_ro", "password": { "from": "secret", "key": "BILLING_DB_PASSWORD" } },
        "allow": ["select ..."]
      }
    ]
  }
}
```

- **Fields of the whole file** stand beside `targets`, not in it: `kinds`, `secrets` (for old fields only), `reviewers`, `extraCaFiles` and [`portforwards`](docs/PORTFORWARDS.md#in-short).
- **Kinds of your own:** `kinds` gives one of your programs its own name, group and tool, such as `shop_exec` ([docs/kinds/own.md](docs/kinds/own.md)).
- **The older form is still read:** the same kinds at the top level, without `targets`. One file uses one form. ksproxy refuses a file that mixes them and names the fields to move.
- **Strict inventory:** an unknown field is an error, and so is a field written twice in any object of the file, so a typo never drops a restriction. A missing `allow` refuses everything.

<details>
<summary>The seventeen kinds and their flags</summary>

Seventeen kinds, one page each ([all pages](docs/README.md#targets-one-page-per-kind)): `ssh`, `kubernetes`, `local`, `http`, `command`, `elasticsearch`, `rabbitmq`, `redis`, `postgres`, `mysql`, `sqlite`, `oracle`, `mongodb`, `kafka`, `cassandra`, `mcp` and `mssql`. Each has a flag for `ksproxy start` (`--ssh`, `--kube`, `--local`, `--http`, `--command`, `--es`, `--mq`, `--redis`, `--pg`, `--mysql`, `--mongo`, `--kafka`); `sqlite`, `oracle`, `cassandra`, `mcp` and `mssql` have none, so use the picker or `--all`. An `http`, `elasticsearch`, `rabbitmq`, `postgres`, `mysql`, `oracle`, `redis`, `mongodb`, `cassandra` or `mssql` target can sit behind a server (`tunnel`) or use a port forward ([docs/TUNNELS.md](docs/TUNNELS.md)); an `ssh` target can go through other servers (`jumps`).

</details>

A rule is a list of words matched against the call:

| Token | Matches |
|---|---|
| a literal | that exact word |
| `*` | one word that does not start with `-` |
| `...` | any number of words, at the end only |
| `regex(...)` | the whole call, when it is the whole rule |

- **Example:** `systemctl status *` allows `systemctl status nginx`, not `systemctl status --all`.
- **A word you write opens it.** A thing that a kind keeps closed, such as kubectl `exec` or Redis `FLUSHDB`, is allowed when a rule writes that word. `*`, `...` and `"any"` open nothing ([what a rule opens](docs/RULES.md#what-a-rule-opens)).
- **`block` takes away.** An optional `block` list on any target refuses what it matches, also under `"allow": "any"` and `review`, and a refused call is never sent to a reviewer.

> [!IMPORTANT]
> `block` is only as strong as `allow` is narrow ([block rules](docs/RULES.md#block-rules)). Rules match words, not meaning.

Every field and what each token matches on each kind: [docs/RULES.md](docs/RULES.md) and the page of the kind.

## What you can do with it

<details>
<summary>Examples of what you can do</summary>

- **Read the logs of a service:** `journalctl -u nginx -n 200 --no-pager` on `ssh` ([examples](docs/kinds/ssh.md#examples)).
- **Look at a cluster:** `get pods` on `kubernetes`; `exec`, port forwarding and secrets stay closed unless a rule names them ([examples](docs/kinds/kubernetes.md#examples)).
- **Read a few rows:** `select count(*) from orders` with a read-only user, on `postgres` or `sqlite` (a SQLite file on a server only read-only), also behind a bastion: `"tunnel": { "host": "bastion1" }` ([examples](docs/kinds/postgres.md#examples)).
- **Count the rows of a large file:** the server counts, only the number comes back ([examples](docs/kinds/ssh.md#examples)).
- **Call an HTTP API** without showing its token ([examples](docs/kinds/http.md#examples)), or **use the tools of an MCP server** through an allowlist, as `TARGET__TOOL` ([examples](docs/kinds/mcp.md#examples)); a remote server can log in through your browser (`"login": "oauth"`): ksproxy keeps and renews the login, and the agent never sees it.
- **Work behind a company TLS proxy:** `"extraCaFiles": ["~/certs/proxy-root.pem"]` ([how](docs/SERVICES.md#trusting-a-proxys-ca)).
- **Let an agent propose a target** for you to read ([agent setup](docs/AGENT-SETUP.md)). **See what was tried:** [Works with](docs/WORKS-WITH.md).

</details>

## What it is for, and what it is not

- **For** developing and debugging with an AI agent: read logs, inspect a cluster, read a few rows, check a queue. When ksproxy is not sure, it refuses.
- **One call, one answer.** No interactive shell, no open connection between calls, no streaming, no file transfer (one exception: kubectl `create configmap --from-file` sends files of a `fileRoots` folder to the cluster).
- **Output is cut at 256 KiB** per stream, and the answer says so near its top. A call has a time limit: 60 seconds by default, 600 at most. A command already running on a server may go on there. MongoDB returns at most 100 documents and MySQL 1,000 rows per call. Details: [docs/LIMITS.md](docs/LIMITS.md).

> [!IMPORTANT]
> **Rules match words, not meaning.** The rights of the account behind each target are the real boundary: use read-only accounts.

> [!WARNING]
> **Not a wall against your own user.** A process that runs as you can reach what `ksproxy start` holds. Run the agent without a shell of yours, in a sandbox, or as another user.

## Commands

<details>
<summary>The main commands</summary>

The main commands: `init`, `start` (add `--view` for a page in your browser, or `--interactive` for a [full screen](docs/START-INTERACTIVE.md)), `doctor`, `validate`, `check`, `status`, `list`, `log`, `reconnect`, `secrets`, `mcp`, `mcp-template`, `portforward` and `token`. Every option, the log columns and `--log-format`: [docs/COMMANDS.md](docs/COMMANDS.md). Every command but `token` and `secrets` takes `--project NAME`.

</details>

## Projects, network and model review

- **Projects:** a set of targets for one agent, in `~/.config/ksproxy/projects/NAME.json`. `ksproxy init --project shop`, then `ksproxy start --project shop --all`. One entry for every project: `claude mcp add -s user ksproxy -- ksproxy mcp --all-projects` ([docs/PROJECTS.md](docs/PROJECTS.md#one-mcp-entry-for-every-project)). **Not a wall between your own agents:** any process of your user can reach every project.
- **Network:** `ksproxy start` opens the targets. In a second terminal, `ksproxy expose --all --listen 192.0.2.20:7443` serves the targets of the default project to agents on your local network, on loopback or private addresses only.
  - **The flags of `start`:** `--all-projects --all`, `--project shop --all`, or `--ssh web1 --pg db1`.
  - **Name less:** `ksproxy expose default/local,staging --listen 192.0.2.20:7443` serves only those.
  - **One token** for everything that is served, shown once and valid one year: keep it as you keep a password.
  - **Plain HTTP is the default.** On a shared network add `--tls-cert FILE --tls-key FILE` ([docs/NETWORK-ACCESS.md](docs/NETWORK-ACCESS.md)).
- **Model review (optional):** when no rule matches, a reviewer (a model of any OpenAI-compatible API) can approve a call that fits a policy you wrote. Off by default, set per target. Rules and fixed refusals come first, and only an approval with a certainty you accept (`sure` by default) runs. The reviewer judges words, not effects, and the agent writes the words: keep write commands on the allowlist. The call, the policy and the target name go to the provider; output and credentials do not ([docs/MODEL-REVIEW.md](docs/MODEL-REVIEW.md)).

## Inventory permissions

The inventory decides what ksproxy runs, so ksproxy checks who can change it before it opens anything, as `ssh` does with its key files.

- **The rule:** the file and every folder above it belong to you or to root, and others do not write them (a group may, only if it is your own private group; a root folder with the sticky bit, such as `/tmp`, may stand above). The extra CA files and known hosts files that the inventory names are held to the same rule.
- **A bad file** refuses the command, and the message names the file and the fix.
- **When you can change the file yourself,** as in `~/.config/ksproxy`, an agent that runs as you could change the rules before your next start.
- **To need sudo for a change,** keep the inventory in a folder that root owns and set `KSPROXY_CONFIG_DIR`. The commands for Linux and macOS: [SECURITY.md](SECURITY.md#inventory-permissions).

> [!WARNING]
> Edit with `sudoedit`, never `sudo ksproxy`: its home folder would be the one of root. This keeps an agent that runs as you from editing the rules. It does **not** stop an agent that has a shell of yours from reading what a running `start` holds or from running its own `ksproxy`.

## Security model and limits

The agent never holds a credential; the allowlist is a second lock.

> [!WARNING]
> - **The allowlist binds only the MCP path.** An agent with its own shell can use the sockets and proxy ports directly, or edit the inventory.
> - **Output is returned as it is:** a program that prints a secret leaks it. Only the credentials ksproxy holds are hidden.
> - **The account is the boundary:** the remote user's rights, Kubernetes RBAC, the database or service account.
> - **A rule is only as safe as the program it allows:** `find`, `awk`, `vim` and `sudo` can run other commands.
> - **A `local` target is the riskiest kind:** its commands run as you, on the machine that holds your keys. Keep its list short, and never list a shell, an interpreter or another program that can act as you ([docs/kinds/local.md](docs/kinds/local.md#in-short)).
> - **A local MCP server is third-party code that runs as you,** and a rule cannot limit what a query (JQL, a search) reads ([docs/kinds/mcp.md](docs/kinds/mcp.md#in-short), [SECURITY.md](SECURITY.md#what-the-mcp-server-changes)).

- **Who can change the inventory is checked:** [Inventory permissions](#inventory-permissions). `start`, `doctor`, `portforward`, `secrets` and `reconnect` refuse a bad inventory before they open anything.
- **Harden the agent:** no general shell, or a shell in a sandbox or as another user. [SECURITY.md](SECURITY.md#hardening-the-agent) has deny rules for Claude Code.

Every limit, and how to report a vulnerability: [SECURITY.md](SECURITY.md).

## Development

`npm test` runs every test (no dependencies) and fails below 100% coverage. The logic is drawn in [docs/LOGIC.md](docs/LOGIC.md), adding a kind is in [docs/KINDS.md](docs/KINDS.md), and the rest is in [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md). `scripts/e2e.sh` runs the end-to-end tests against real servers in Docker ([docs/DEVELOPMENT.md](docs/DEVELOPMENT.md#end-to-end-tests)).
