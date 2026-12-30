# Commands

Every command and option of `ksproxy`, the columns of the log and `--log-format`. The README has the short table.

**Contents**

- [The commands](#the-commands)
- [ksproxy validate](#ksproxy-validate)
- [The first run, step by step](#the-first-run-step-by-step)
- [The log](#the-log)
- [Ids and STARTED rows](#ids-and-started-rows)

## The commands

| Command | What it does |
|---|---|
| `ksproxy init` | Write a sample inventory. |
| `ksproxy start` | Open targets and serve the agent: `--all`, the kind flags, `--portforward` (the [ports for yourself](PORTFORWARDS.md#a-port-for-yourself-localport)), `-v` (more on each line: [what it shows](#the-log)), `--log-format`, `--project`, `--all-projects`, `--extra-ca-file`, `-i` or `--interactive` (a [full screen](START-INTERACTIVE.md), not with `--log-format`). |
| `ksproxy expose (--all \| --ssh a,b ... \| ENTRY[,ENTRY...]) --listen HOST:PORT` | Serve only what you name of the running `start` over HTTP on your local network, from a second terminal: with `--all`, `--project`, `--all-projects` and the kind flags of `start`, or with a list of projects, kinds or targets. Also `--new-token`, `--tls-cert`, `--tls-key` ([NETWORK-ACCESS.md](NETWORK-ACCESS.md)). |
| `ksproxy doctor` | Check every target with the arguments of `start` (but not `--log-format` or `--portforward`), without opening a session. |
| `ksproxy validate [--project NAME \| --all-projects]` | Check that the inventory is well formed and every `secret` and `env` value is provided, without contacting a target ([ksproxy validate](#ksproxy-validate)). |
| `ksproxy check WORD NAME CALL...` | Say whether a call would be allowed. `WORD` is the kind's flag without `--` (`ssh`, `kube`, `pg`, ...). For a kind without a flag it is the name: `sqlite`, `oracle`, `cassandra`, `mcp`, `mssql` or a kind of your own. |
| `ksproxy status` | Live sessions and the state of each target. |
| `ksproxy list [KIND]` | Every target the inventory files define, by project and kind. It needs no running `start`. |
| `ksproxy portforward [--all \| NAME...]` | Open only your [ports for yourself](PORTFORWARDS.md#ksproxy-portforward-your-ports-without-a-start), without `start`, without targets and without anything for an agent. It stays in the foreground until Ctrl-C. |
| `ksproxy reconnect [--project NAME] TARGET` | Ask the running `start` to close one target and open it again ([RECONNECT.md](RECONNECT.md)). |
| `ksproxy log [-n N] [--denied] [--json \| --log-format FORMAT] [--from ADDRESS]` | The history of calls and events, the newest first. |
| `ksproxy start --view` | The same `start`, and a page in your browser, only on this machine: projects, targets, logs as they grow, secrets by name and the text to connect an agent. It only shows and copies ([WEB-PAGE.md](WEB-PAGE.md)). |
| `ksproxy token`, `ksproxy token revoke` | The network token's dates, and revoking it. |
| `ksproxy secrets`, `ksproxy secrets set NAME [VALUE \| --from-file PATH]`, `ksproxy secrets forget NAME` | List (in a terminal with a hint of each value, or the size of one with several lines), set (typed hidden, read from a file, or given as VALUE, which then stays in your shell history) and forget the credentials that the store remembers ([SECRETS.md](SECRETS.md#the-command-ksproxy-secrets)). |
| `ksproxy mcp` | The MCP server. Your agent starts it. `--project NAME` serves one project, `--all-projects` every project that runs. |
| `ksproxy mcp-template claude` (or `codex`, `gemini`, `cline`), `ksproxy mcp-template json` | Print the line that adds ksproxy to that program, or the `mcpServers` JSON for another one. `--project NAME` or `--all-projects`. [AGENTS.md](AGENTS.md) has the steps for each program. |

> [!NOTE]
> Every command but `token` and `secrets` takes `--project NAME`. `start`, `doctor`, `validate`, `portforward`, `expose`, `mcp` and `mcp-template` also take `--all-projects`, in place of `--project`.

> [!WARNING]
> `ksproxy secrets set NAME VALUE` puts the value in your shell history. Leave VALUE out to type it hidden.

## ksproxy validate

Is every value from `secret` and `env` provided, and is the inventory well formed? It contacts no target and runs none of your programs.

```text
$ ksproxy validate --project shop
--    inventory   OK        loaded, 5 targets
ssh   web1        WARN      passwordEnv is old; write "credentials": { "password": { "from": "secret", "key": "WEB1_PASSWORD" } }
ssh   bastion1    OK        identityFile: file, not checked (start and doctor read it)
http  jira        FAIL      token: env JIRA_TOKEN is not set
http  grafana     FAIL      token: secrets GRAFANA_TOKEN is not set; run ksproxy secrets set GRAFANA_TOKEN
pg    shop-db     OK        user: plain; password: bash, not run (start and doctor run it)
3 of 5 targets OK, 1 warning
```

| Checked | Not checked |
|---|---|
| The inventory loads (else one `FAIL` line with the text of `start`) | A `file` source: `file, not checked (start and doctor read it)` |
| A `secret` is remembered | A `bash` source and a command of `secrets`: `not run (start and doctor run it)`. A `bash` source is a `FAIL` when `bash` is not on `PATH` |
| An `env` variable is set and not empty | What is inside a kubeconfig: `; its content is checked at start` |
| A value of `secret` or `env` that `start` would refuse, such as a line end in a token | Whether a target answers |

- **Old fields** are a `WARN`.
- **Never:** it opens no tunnel or cluster, shows no value and writes nothing. It asks for no missing value.
- **The store** is opened to see what is remembered. A store with a passphrase asks for it once.
- **Exit code:** 0 when no line is `FAIL` (a `WARN` counts as OK), 1 otherwise, 2 for a usage error.
- **The last line counts targets.** A `FAIL` of a reviewer or a port forward only changes the exit code.
- **Arguments:** `--project NAME`, `--all-projects`, or none for the default project.

`doctor` is the check that also connects ([DOCTOR.md](DOCTOR.md)).

## The first run, step by step

1. **`ksproxy init`** writes a sample inventory to `~/.config/ksproxy/inventory.json` (mode 0600, in a folder of mode 0700 when it makes the folder). It never overwrites a file.
2. **Add your targets,** each with an `allow` list. [EXAMPLES.md](EXAMPLES.md) links to a read-only and a read-and-write target for every kind. Test a rule without opening anything: `ksproxy check ssh web1 df -h`.
3. **`ksproxy start`** asks which targets to open (or use `--all` or the kind flags), shows a table of the targets with their kind, status, name, description and what they allow, stays in the foreground and prints one line per call.
   - Run it with the environment variables your targets name (`"from": "env"`).
   - ssh may ask for a password in that terminal, or, with `credentials.password` on the ssh target, take a saved one. A key is still the better way ([ssh.md](kinds/ssh.md#a-saved-password)).
   - A value can also come from a file, a command of your password manager, or be typed once in that terminal, hidden, and remembered in a private encrypted store ([SECRETS.md](SECRETS.md#the-four-sources)).
4. **If it fails, run `ksproxy doctor`** with the same arguments, but without `--log-format` and `--portforward` ([DOCTOR.md](DOCTOR.md)).
5. **Connect your agent once.** `start` prints the command that gives you the line. For Claude Code, `ksproxy mcp-template claude` prints one line, `claude mcp add ksproxy -- <node> --disable-sigusr1 <path to bin/ksproxy.js> mcp` (with the program file, `claude mcp add ksproxy -- <path to ksproxy> mcp`), that you can copy or pipe to your shell. For Codex CLI, Gemini CLI or Cline, use `codex`, `gemini` or `cline` in place of `claude`. For every other agent, `ksproxy mcp-template json` prints the `mcpServers` JSON ([AGENTS.md](AGENTS.md)).
6. **Ctrl-C** closes every connection and proxy. The log in `~/.ksproxy/logs/` is kept ([SESSION-AND-LOG.md](SESSION-AND-LOG.md)).

**`--view`.** `ksproxy start --all --view` prints an address with a key on standard error. Open it on this machine to see your projects, targets, logs as they grow and secrets by name, and to copy the text that connects an agent. The page shows no host and no secret value, and it stops with `start` ([WEB-PAGE.md](WEB-PAGE.md)).

**One session at a time per project.** `start` refuses while one is running. To connect one target again while `start` runs, for example after its server was restarted, run `ksproxy reconnect TARGET` in another terminal.

## The log

`start` and `ksproxy log` print log lines in columns: time, kind, name, status, duration and command. When `start` runs several projects, the name is `PROJECT/TARGET`:

```text
19:00:52  --    shop           LIST              list_targets
19:00:59  ssh   shop/web-prod  ok          1.5s  uptime
19:01:01  kube  ops/lab        exit 127   1m02s  get pods
19:01:20  ssh   ops/web1       DENIED            reboot  [not on allowlist]
```

`ksproxy log` shows one project at a time, so its name is the target alone.

On a terminal, `start` and `ksproxy log` put the id of the call before each row, and `start` shows a call at once ([ids and STARTED rows](#ids-and-started-rows)). The lines above are what a pipe or a file gets.

**`DOWN` and `UP` lines.** Without `-v`, `start` ends such a line after the word:

```text
14:02:10  mcp   docs     DOWN
```

With `start -v` the line has the reason behind it:

```text
14:02:10  mcp   docs     DOWN              the MCP server did not answer server/discover
```

- **Every kind.** That holds for every target and every port for yourself of `start`, and for the text behind `UP` too: the description and the count, or what came back.
- **Other lines keep their text** without `-v`: `SKIPPED`, `WARN`, `REVIEW`, `REOPEN` and the rest. The table of `start` is as it is.
- **Where the reason stays without `-v`.** The log file, `ksproxy log`, the [web page](WEB-PAGE.md) and, on the [screen](START-INTERACTIVE.md), the box of the target or of the row (`v`).
- **Not changed:** `ksproxy log`, which always shows the text, a `--log-format` pattern, `json` and `ksproxy portforward`.

`start -v` also adds:

- **A call line** ends with the rule that allowed it and the bytes of its output.
- **A line for each request to an MCP server** of an open `mcp` target: the step, the HTTP status, the milliseconds and the outcome. It shows in the `start` terminal only. See [the requests of an `mcp` target](kinds/mcp.md#see-the-requests--v).

`--log-format` takes a pattern of fields, for example `--log-format '{time} {status} {name} {duration} {command}'`, or the word `json`. The fields are `{id}`, `{time}`, `{date}`, `{kind}`, `{project}`, `{target}`, `{name}`, `{status}`, `{duration}` and `{command}`. `{id}` is the id of the call ([ids](#ids-and-started-rows)), in `start` and in `ksproxy log`; it is empty for a row that is no call.

> [!WARNING]
> Put `{status}` before `{command}`. The agent writes the command, so a long one can push the status off the line, or hold a false one.

A program should read `ksproxy log --log-format json` (the last 50 entries; `-n` takes up to 5000). More: [SESSION-AND-LOG.md](SESSION-AND-LOG.md).

## Ids and STARTED rows

On a terminal, `start` and `ksproxy log` show the id of each call in the first column. `start` shows a call at once, as a `STARTED` row that becomes its result.

```text
3f9a1c0b  14:20:05  pg    db1     ok          1.2s  select count(*) from orders
9d04e7a2  14:20:09  ssh   web1    STARTED           tail -n 200 /var/log/nginx/error.log
c51b8f3e  14:20:11  ssh   web1    DENIED            reboot  [not on allowlist]
          14:20:30  mcp   github  DOWN
```

The `STARTED` row of `9d04e7a2` then becomes, in place:

```text
9d04e7a2  14:20:09  ssh   web1    ok          2.1s  tail -n 200 /var/log/nginx/error.log
```

- **The id is the call id.** Every call that was decided gets a `callId`: 16 lower-case hex characters, chosen at random. That covers an allowed call, a `DENIED` one, one that a reviewer refused and any other end. The audit log holds it in the field `callId`. The id shown is its first 8 characters, the same in every session, in `start`, in `ksproxy log` and in the audit log.
- **Rows that are no call have no id.** `UP`, `DOWN`, `SKIPPED`, `LIST`, a `-v` MCP row, an `ssh:` line and a line that a target says show a blank column of the same width. So does an old log entry that has no `callId`.
- **STARTED row.** An allowed call shows a `STARTED` row when it begins, with no duration. A refused call has none.
- **In place.** When the call ends, `start` rewrites its `STARTED` row with the result and keeps the start time.
- **Else a new row.** When the rewrite is not sure, the result is a new row with the same id.
- **`{id}` and `"id"`.** `--log-format` takes the field `{id}`: the 8 characters, empty for a row without one. A json line has no `"id"`; it has `"callId"`, the whole 16 characters, for a call.

| `start` and `ksproxy log` output | Rows |
|---|---|
| A terminal, default layout | The id column. In `start`, `STARTED` rows rewritten in place. |
| Not a terminal: stdout is a pipe or a file, `--log-format json`, or `TERM=dumb` | No `STARTED` row, no rewriting and no id column. The lines are as before, plus `{id}` where a pattern names it. |

> [!NOTE]
> A row is rewritten only while that is sure. It must still be on the screen, and the window must not have been resized since. Nothing else may have written to that terminal since. A question, such as an ssh password or a hidden secret, freezes every row before it. Only the lines of the same terminal count, stdout and stderr together.

> [!IMPORTANT]
> The agent never receives a call id. No answer of a tool carries it.

`start -i` (or `--interactive`) takes the same rows into a [full screen](START-INTERACTIVE.md). It refuses `--log-format` with `--interactive cannot be used with --log-format`. A missing terminal or `TERM=dumb` gives `--interactive needs a terminal`. Both exit with 2.
