# Commands

Every command and option of `ksproxy`, the columns of the log and `--log-format`. The README has the short table.

**Contents**

- [The commands](#the-commands)
- [The first run, step by step](#the-first-run-step-by-step)
- [The log](#the-log)

## The commands

| Command | What it does |
|---|---|
| `ksproxy init` | Write a sample inventory. |
| `ksproxy start` | Open targets and serve the agent: `--all`, the kind flags, `--portforward` (the [ports for yourself](PORTFORWARDS.md#a-port-for-yourself-localport)), `-v` (more on each line: [what it shows](#the-log)), `--log-format`, `--project`, `--all-projects`, `--listen`, `--extra-ca-file`. |
| `ksproxy doctor` | Check every target with the arguments of `start` (but not `--log-format` or `--portforward`), without opening a session. |
| `ksproxy check WORD NAME CALL...` | Say whether a call would be allowed. `WORD` is the kind's flag without `--` (`ssh`, `kube`, `pg`, ...) or `mcp`. |
| `ksproxy status` | Live sessions and the state of each target. |
| `ksproxy list [KIND]` | Every target the inventory files define, by project and kind. It needs no running `start`. |
| `ksproxy portforward [--all \| NAME...]` | Open only your [ports for yourself](PORTFORWARDS.md#ksproxy-portforward-your-ports-without-a-start), without `start`, without targets and without anything for an agent. It stays in the foreground until Ctrl-C. |
| `ksproxy reconnect [--project NAME] TARGET` | Ask the running `start` to close one target and open it again ([RECONNECT.md](RECONNECT.md)). |
| `ksproxy log [-n N] [--denied] [--json \| --log-format FORMAT] [--from ADDRESS]` | The history of calls and events, the newest first. |
| `ksproxy --interactive` | One full-screen view of the projects, their targets and the access log. Start, stop, reconnect and doctor from it. A flag, not a command: nothing may follow it ([INTERACTIVE.md](INTERACTIVE.md)). |
| `ksproxy start --view` | The same `start`, and a page in your browser, only on this machine: projects, targets, logs as they grow, secrets by name and the text to connect an agent. It only shows and copies ([WEB-PAGE.md](WEB-PAGE.md)). |
| `ksproxy token`, `ksproxy token revoke` | The network token's dates, and revoking it. |
| `ksproxy secrets`, `ksproxy secrets set NAME [VALUE]`, `ksproxy secrets forget NAME` | List (with a hint of each value in a terminal), set (typed hidden, or given as VALUE, which then stays in your shell history) and forget the credentials that the store remembers ([SECRETS.md](SECRETS.md)). |
| `ksproxy mcp` | The MCP server. Your agent starts it. `--project NAME` serves one project, `--all-projects` every project that runs. |
| `ksproxy mcp-template claude`, `ksproxy mcp-template json` | Print the line that adds ksproxy to Claude Code, or the `mcpServers` JSON for another agent. `--project NAME` or `--all-projects`. |

> [!NOTE]
> Every command but `token` and `secrets` takes `--project NAME`. `start`, `doctor`, `portforward`, `mcp` and `mcp-template` also take `--all-projects`, in place of `--project`.

> [!WARNING]
> `ksproxy secrets set NAME VALUE` puts the value in your shell history. Leave VALUE out to type it hidden.

## The first run, step by step

1. **`ksproxy init`** writes a sample inventory to `~/.config/ksproxy/inventory.json` (mode 0600, in a folder of mode 0700 when it makes the folder). It never overwrites a file.
2. **Add your targets,** each with an `allow` list. [EXAMPLES.md](EXAMPLES.md) links to a read-only and a read-and-write target for every kind. Test a rule without opening anything: `ksproxy check ssh web1 df -h`.
3. **`ksproxy start`** asks which targets to open (or use `--all` or the kind flags), shows a table of the targets with their kind, status, name, description and what they allow, stays in the foreground and prints one line per call.
   - Run it with the environment variables your targets name.
   - ssh may ask for a password in that terminal, or, with `passwordEnv` on the ssh target, take a saved one. A key is still the better way ([ssh.md](kinds/ssh.md#a-saved-password)).
   - A variable can also get its value from a command of your password manager, or be typed once in that terminal, hidden, and remembered in a private encrypted store ([SECRETS.md](SECRETS.md)).
4. **If it fails, run `ksproxy doctor`** with the same arguments, but without `--log-format` and `--portforward` ([DOCTOR.md](DOCTOR.md)).
5. **Connect your agent once.** `start` prints the command that gives you the line. For Claude Code, `ksproxy mcp-template claude` prints one line, `claude mcp add ksproxy -- <node> --disable-sigusr1 <path to bin/ksproxy.js> mcp`, that you can copy or pipe to your shell. For every other agent, `ksproxy mcp-template json` prints the `mcpServers` JSON.
6. **Ctrl-C** closes every connection and proxy. The log in `~/.ksproxy/logs/` is kept ([SESSION-AND-LOG.md](SESSION-AND-LOG.md)).

**`--view`.** `ksproxy start --all --view` prints an address with a key on standard error. Open it on this machine to see your projects, targets, logs as they grow and secrets by name, and to copy the text that connects an agent. The page shows no host and no secret value, and it ends with `start` ([WEB-PAGE.md](WEB-PAGE.md)).

**One session at a time per project.** `start` refuses while one is live. To connect one target again while `start` runs, for example after its server was restarted, run `ksproxy reconnect TARGET` in another terminal.

## The log

`start` and `ksproxy log` print log lines in columns: time, kind, name, status, duration and command. When `start` runs several projects, the name is `PROJECT/TARGET`:

```text
19:00:52  --    shop           LIST              list_targets
19:00:59  ssh   shop/web-prod  ok          1.5s  uptime
19:01:01  kube  ops/lab        exit 127   1m02s  get pods
19:01:20  ssh   ops/web1       DENIED            reboot  [not on allowlist]
```

`ksproxy log` shows one project at a time, so its name is the target alone.

`start -v` adds to those lines:

- **A call line** ends with the rule that allowed it and the bytes of its output.
- **A line for each request to an MCP server** of an open `mcp` target: the step, the HTTP status, the milliseconds and the outcome. It shows in the `start` terminal only. See [the requests of an `mcp` target](kinds/mcp.md#see-the-requests--v).

`--log-format` takes a pattern of fields, for example `--log-format '{time} {status} {name} {duration} {command}'`, or the word `json`.

> [!WARNING]
> Put `{status}` before `{command}`. The agent writes the command, so a long one can push the status off the line, or hold a false one.

A program should read `ksproxy log --log-format json` (the last 50 entries; `-n` takes up to 5000). More: [SESSION-AND-LOG.md](SESSION-AND-LOG.md).
