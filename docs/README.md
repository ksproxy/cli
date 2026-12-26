# ksproxy documentation

Start with the [README](../README.md). Then pick a page below. Every page opens with a contents list, and every kind page has the same sections in the same order.

**Contents**

- [Start here](#start-here)
- [Targets, one page per kind](#targets-one-page-per-kind)
- [Rules, secrets and routes](#rules-secrets-and-routes)
- [Running ksproxy](#running-ksproxy)
- [Security](#security)
- [For developers](#for-developers)

## Start here

| I want to | Read |
|---|---|
| Install it, with or without Node.js | [INSTALL.md](INSTALL.md) |
| Make a first target | [README](../README.md#quick-start) |
| Connect Codex, Gemini, Cline or another agent program | [AGENTS.md](AGENTS.md) |
| Copy a working entry for a kind | [EXAMPLES.md](EXAMPLES.md) |
| Let my agent propose an entry | [AGENT-SETUP.md](AGENT-SETUP.md) |
| Know which tools were tried | [WORKS-WITH.md](WORKS-WITH.md) |
| Look up a command or an option | [COMMANDS.md](COMMANDS.md) |
| Know the limits of a call (output, time) | [LIMITS.md](LIMITS.md) |

## Targets, one page per kind

Every kind page has the same sections in the same order: In short, Set it up, The fields, how a call arrives, the parts of that kind, Block rules, Examples.

| Kind | What the agent gets |
|---|---|
| [ssh](kinds/ssh.md) | one command on a server |
| [kubernetes](kinds/kubernetes.md) | kubectl through a gate |
| [local](kinds/local.md) | a short list of programs in one folder, as you |
| [http](kinds/http.md), [elasticsearch](kinds/elasticsearch.md), [rabbitmq](kinds/rabbitmq.md) | requests to an API |
| [postgres](kinds/postgres.md), [mysql](kinds/mysql.md), [sqlite](kinds/sqlite.md) | one SQL statement |
| [oracle](kinds/oracle.md) | one SQL statement, through `sqlplus` |
| [cassandra](kinds/cassandra.md) | one CQL statement |
| [mssql](kinds/mssql.md) | one SQL statement, through `sqlcmd` |
| [redis](kinds/redis.md), [mongodb](kinds/mongodb.md), [kafka](kinds/kafka.md) | client commands |
| [command](kinds/command.md) | one program of yours, with fixed arguments |
| [mcp](kinds/mcp.md) | the tools of an MCP server |
| [a kind of your own](kinds/own.md) | one program of yours, under your own name and tool |

What the service kinds share: [SERVICES.md](SERVICES.md).

## Rules, secrets and routes

- [RULES.md](RULES.md): the fields every kind shares, the rule tokens, `block`, how to test a rule.
- [SECRETS.md](SECRETS.md): where a secret comes from, the store, `ksproxy secrets`.
- [TUNNELS.md](TUNNELS.md) and [JUMPS.md](JUMPS.md): reach a service or a server through another server.
- [MODEL-REVIEW.md](MODEL-REVIEW.md): let a model approve a call that no rule matches.

## Running ksproxy

- [PROJECTS.md](PROJECTS.md): one inventory per agent.
- [NETWORK-ACCESS.md](NETWORK-ACCESS.md): serve agents on your local network.
- [DOCTOR.md](DOCTOR.md): check every target without a session.
- [RECONNECT.md](RECONNECT.md): open one target again while `start` runs.
- [START-INTERACTIVE.md](START-INTERACTIVE.md) and [WEB-PAGE.md](WEB-PAGE.md): the full screen of `start --interactive` and the page in your browser.
- [SESSION-AND-LOG.md](SESSION-AND-LOG.md): the session files and the log.

## Security

- [SECURITY.md](../SECURITY.md): what ksproxy changes for security, what it does not, how to harden the agent, how to report a vulnerability.

> [!IMPORTANT]
> The allow list binds only the MCP path, and the rights of the account behind each target are the real boundary. Read [SECURITY.md](../SECURITY.md) before you give an agent a write rule.

## For developers

[LOGIC.md](LOGIC.md) (the logic of every file), [KINDS.md](KINDS.md) (adding a kind), [DEVELOPMENT.md](DEVELOPMENT.md) (tests), [LANGUAGE.md](LANGUAGE.md) (the words and forms of ksproxy's texts), [RELEASING.md](RELEASING.md).
