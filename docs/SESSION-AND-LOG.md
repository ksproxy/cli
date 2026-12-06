# The session folder and the log: exact reference

The README has the short version. This page lists every file that `ksproxy start` writes, every log line and every field of the audit log.

**Contents**

- [The session folder](#the-session-folder)
- [How the MCP server uses the session](#how-the-mcp-server-uses-the-session)
- [Sockets, proxies and clean-up](#sockets-proxies-and-clean-up)
- [The audit log files](#the-audit-log-files)
- [The log lines](#the-log-lines)
- [The audit log entries](#the-audit-log-entries)
- [`ksproxy log`](#ksproxy-log)

## The session folder

- `start` writes `~/.ksproxy/session/`. For a project it is `~/.ksproxy/p/NAME/session/`, and the project's `s/`, `run/` and `logs/` folders are under `~/.ksproxy/p/NAME/` in the same way.
- Each file is written by write-to-temp and rename. `session.json` is written last, so its presence means the session is ready.
- A target skipped at opening appears in none of these files, and neither does a target whose `ksproxy reconnect` failed (see [RECONNECT.md](RECONNECT.md#what-start-does)). After a reconnect, `session.json`, `AGENT.md` and the files of the target's kind are written again.
- At Ctrl-C, `session.json`, `extra-ca-bundle.pem` and the socket folder are removed. The other session files stay until the next `start`.

| File | Content |
|---|---|
| `session.json` | `project` (for a project only), `pid`, `startedAt`, `callGo` (the call service acknowledges each call that asks for it and runs it only on the caller's go), and per open target what the MCP server needs: kind, name, description, allow rules, socket path or proxy port, manifest roots, for a `kubernetes` target with `fileRoots` that list, the same `protected` list as a local target and `protectedProblem: true` when another inventory file could not be read (then `--from-file` is refused); a `sqlite`, `postgres` or `mysql` target copies its whole entry, so it carries `fileRoots` too when it has the key, and nothing reads it there; and for a local target its folder, the cleaned `PATH` of `ksproxy start` (absolute entries outside the folder) and the protected locations it must never touch (the files that ksproxy keeps from local targets, listed in [kinds/local.md](kinds/local.md), and ksproxy's own state and configuration folders); for a `sqlite` target its `file` and `readOnly`, and for a file on this machine the `program` (the path of `sqlite3` that `start` found) and the same `protected` list as a local target, or for a file on a server `onServer: true`, with no program, no list and nothing of the route; for every target its `state` as `start` recorded it, and for a target whose credential was refused while `start` runs `"state": "down"` and its `reason` (`the server refused the token` or `the login ended: log in again`), and for an open target that `ksproxy reconnect` is connecting again `"state": "connecting"`; then `selected`, the kind and name of every target selected at the start, in the order `start` opens them, also a target that was skipped (for example `[{ "kind": "ssh", "name": "web1" }, { "kind": "mcp", "name": "cloudflare" }]`); it holds no secret |
| `ssh_config` | credential-free ssh config; it can only reuse a master you opened |
| `kubeconfig` | credential-free kubeconfig pointing at the local proxy ports |
| `AGENT.md` | what the agent may use and what is off limits |
| `mcp.json` | the MCP config block |
| `mcp-tools.json` | only when an `mcp` target is open (removed when a failed reconnect leaves none open): the tools that the agent sees as `TARGET__TOOL`, with the pid and start time of the session (see [kinds/mcp.md](kinds/mcp.md#what-the-agent-sees)) |
| `kube-<name>.log` | `kubectl proxy` output |
| `extra-ca-bundle.pem` | only when you give extra CA files (`extraCaFiles` or `--extra-ca-file`): Node's default CAs, then the system's CAs, then the extra ones, each once, mode 0600, for `psql` and the MySQL and MariaDB clients of a `verify` target without `caFile` (see [SERVICES.md](SERVICES.md#trusting-a-proxys-ca)) |

## How the MCP server uses the session

- **It re-reads the session on every call.** With no live session every tool answers that the user must run `ksproxy start` (`ksproxy start --project NAME` for a project).
- **When a session stops,** the `run/` folder of a project is left empty, and the next start of that project removes it.
- **Tools:** `list_targets`, `ssh_exec { server, command, timeout_seconds? }`, `kubectl { cluster, args, timeout_seconds? }`, `local_exec { target, command, timeout_seconds? }`, and one tool for each service kind (see [SERVICES.md](SERVICES.md)), listed only when the inventory holds a target of that kind. The tools of `mcp` targets are in [kinds/mcp.md](kinds/mcp.md#what-the-agent-sees).
- **Service calls** are sent over the private socket `call-sock` in the socket folder to `ksproxy start`, which decides each call, carries it out and writes its audit entry.
- **Limits.** Timeouts are 1-600 seconds (default 60). stdout and stderr are each capped at 256 KiB, or at the `maxOutputKiB` of the target.
- **Audit entries.** Each call of a target tool appends an audit entry with the time, tool, target, the call (`command`, `args`, `query` or `request`), the decision, the reason when refused, and when run the exit code, duration and output sizes. Just before an allowed call runs, a `call_start` entry is written as well, with a `callId` that the entry at the end of the call also has. So a call that was running when `ksproxy start` or `ksproxy mcp` was killed still has a line in the log. Output is not logged.

## Sockets, proxies and clean-up

- **Proxy records.** Next to the sockets (`~/.ksproxy/s/`), `start` keeps `kube-<name>.pid` for each proxy process (pid and start time), so a later `start` can stop a proxy left by a killed run.
- **The control socket.** Once the session is ready, `start` listens on `ctl-sock` in the socket folder (mode 0600) for the requests of `ksproxy reconnect`. When it cannot, it says `reconnect is off: the control socket could not be opened` and runs on. At a stop, once the stop is asked, it is closed before the other steps of the clean-up; then the health check and the call service end as at every stop, and then `start` waits for a reconnect that runs, at most 30 seconds, before it closes anything else. See [RECONNECT.md](RECONNECT.md#what-start-does).
- **A clean stop.** `start` closes everything on SIGINT, SIGTERM and SIGHUP, and also when writing to its terminal fails or an unexpected error occurs. If a shared ssh connection does not exit when asked, `start` and `doctor` stop it by its process id, and only while that process still shows the path of the connection's socket.
- **After a hard kill.** If `start` is killed with SIGKILL or the machine loses power, ssh connections and `kubectl proxy` processes it opened can outlive it. The next `ksproxy start` closes the leftover ssh connections and the proxy processes it recorded. It signals a recorded pid only if that process still has the recorded start time and is the proxy: its command line contains ` proxy `, or, for a `kubectl` that hides its arguments (the `kubectl` of k3s shows only its name in the process list), it is exactly the program name recorded with the pid.

## The audit log files

The audit log is not in the session folder. It sits in `~/.ksproxy/logs/` (mode 0700), which `start` creates and `ksproxy mcp` only writes to.

| File | Content |
|---|---|
| `audit.log` | JSON lines, one per call, `list_targets` call and session event, and one more just before each allowed call runs (kept after exit) |
| `audit-YYYYMMDD-HHMMSS.log` | an earlier `audit.log`, renamed when it grew past 5 MiB (UTC time; `-2`, `-3` if the name is taken); the newest 5 are kept |

- **Rotation.** `ksproxy start` renames `audit.log` to `audit-YYYYMMDD-HHMMSS.log` when it is larger than 5 MiB, at the start of a session and during one. The 5 newest old files are kept and older ones are deleted, so the log folder holds about 30 MiB at most.
- **Version 0.1.0 files.** The files of version 0.1.0 (`audit.log` and `audit.log.1` in the session folder) are moved into the logs folder at the next `start`.

## The log lines

`start` prints every call and every event in one format (with several projects each line starts with `[NAME] `), and `ksproxy log` shows the same lines afterwards, plus a `STARTED` line for a call that has no end (one that was running when `start` was killed):

```
12:18:40 ssh  web1       OPENING         web1
12:18:41 ssh  web1       UP
12:18:43 kube staging    SKIPPED         port 8002 is already in use
12:18:43 --   session    READY           3 targets, pid 31973
12:19:19 ssh  web1       ok       0.1s   uptime
12:19:20 ssh  web1       DENIED          cat /etc/shadow  [not on allowlist]
12:19:21 kube lab        exit 1   0.3s   auth can-i delete pods -n web
12:19:22 kube lab        TIMEOUT  60.0s  logs -f api-1
12:19:23 kube lab        DENIED          get secrets -A  [secret resource]
12:19:24 loc  infra      DENIED          cat /etc/hosts  [not a plain argument]
12:19:25 --   agent      LIST            list_targets
12:40:02 ssh  web2       DOWN            connection lost
12:40:32 ssh  web2       UP              connection is back
12:41:00 --   session    CLOSING         Ctrl-C
12:41:01 --   session    CLOSED          23 calls: 17 ok, 2 failed, 4 denied
```

- **Columns,** one space apart: local time, kind (`ssh`, `kube`, `loc`, `http`, `cmd`, `es`, `mq`, `rds`, `pg`, `my`, `mgo`, `kfk`, `mcp`, `--`), target (cut to 10 characters), status, duration, detail.
- **The detail** is the ssh or local command or the kubectl arguments. A refused call adds the short reason in brackets. The agent still receives the full explanation with the allowed rules; only the log is short.
- **Line length.** A line is cut to the terminal width (120 if unknown), or 240 characters when the output is not a terminal. Every value in it has control and bidirectional characters escaped as `\uXXXX`.

| Status | Meaning |
|---|---|
| `ok` | an allowed call that exited 0 |
| `exit N` | an allowed call that exited with a non-zero code |
| `TIMEOUT` | an allowed call that ran out of time (duration `0.4s`, or `1m05s` from a minute up) |
| `ERROR` | an allowed call whose program could not start |
| `DENIED` | a refused call, with the short reason |
| `STARTED` | an allowed call that started and has no end in the log: it was running when ksproxy was killed, or it is still running. Only `ksproxy log` shows it; `start` prints nothing for it |
| `OPENING` `UP` `SKIPPED` `WARN` | a target opening, open, not opened (a local target says `folder not found: <cwd>`, `not a directory: <cwd>`, `folder is too broad: ...`, `folder overlaps ksproxy's own files`, `folder contains a file that ksproxy keeps from local targets (a kubeconfig, key, CA or client file named in an inventory)`, `folder cannot be resolved` or `cannot read <file> to protect the files it names`, followed by `: is not a regular file` or `: is larger than 4 MiB` when that is the reason), or opened with a warning (empty allowlist, token rejected, cluster not answering, a secret shorter than 8 characters) |
| `DOWN` `UP` | the health check found an open target gone, then back; a `DOWN` line also comes at once when a server refuses the credential of an open target |
| `REVIEW` | a target uses model review: `reviewer NAME, accepts LEVELS` |
| `REOPEN` | the owner asked for a reconnect of the target with `ksproxy reconnect`: `the owner asked to connect this target again`. The lines of its open follow. It has no colour |
| `LIST` | the agent called `list_targets` |
| `READY` `CLOSING` `CLOSED` | the session is ready; why it is closing (`Ctrl-C`, `terminal closed`, `terminated`, `output closed`, `error: ...`); and how many calls it served |

- **Streams.** Lifecycle lines go to stderr, except `READY`, which goes to stdout with the call lines.
- **A secret that cannot be read** skips its target with one of these texts: `NAME is not set`; a text of its command, `NAME: the command failed (exit code N)`, `NAME: the command failed (signal SIGNAL)`, `NAME: the command failed (it could not start)`, `NAME: the command failed (its output did not end)`, `NAME: the command took too long`, `NAME: the command printed nothing` or `NAME: the command printed more than 64 KiB, a NUL character or text that is not UTF-8`; `NAME: the remembered value cannot be read; replace it with ksproxy secrets set NAME`; or a text of a store that cannot be unlocked, `the store is locked` and the others of [How the store is unlocked](SECRETS.md#how-the-store-is-unlocked). None of them holds a value or the output of a command. See [docs/SECRETS.md](SECRETS.md).
- **A browser login** (an `mcp` target with `"login": "oauth"`, see [kinds/mcp.md](kinds/mcp.md#the-oauth-login-in-a-browser)) skips its target with `not logged in: run ksproxy start in a terminal once, or ksproxy reconnect for this target while start runs` when there is no remembered login and `start` cannot ask (no terminal) at the begin of `start`, or with `the browser login failed: REASON` when the login did not succeed. When a login ends while `start` runs (the renewal is refused, there is no long token to renew with, or the MCP server answers `401` again to a renewed token), the target goes `DOWN` with `the login ended: log in again`.
- **A credential refused while `start` runs.** When the server of a remote `mcp` target refuses its credential after the target opened, `start` writes one `DOWN` line with a reason from a closed list of two: `the server refused the token` (a `token` or `basic` login answered `401`) or `the login ended: log in again` (a browser login whose renewal was refused, that had no long token to renew with, or whose server answered `401` again to a renewed token). The record of the target in `session.json` gets `"state": "down"` and `"reason"` with that text, and the file is written again, with `AGENT.md` (whose text does not change); nothing else in them changes, and the other session files are not written again. The health check passes over the target from then on, so no other `DOWN` line and no `UP` follow for it. Every later call is refused at once with `REFUSED (mcp TARGET): the target TARGET is not available: its login must be renewed by the owner`, audited with the short reason `target down` and the reason of the `DOWN` line, and with no `call_start`. By itself, ksproxy renews nothing, asks nothing and runs nothing to get a new credential; `ksproxy reconnect TARGET`, which you run, looks it up again, and logs a browser login in again (see [RECONNECT.md](RECONNECT.md#where-the-credential-comes-from)). See [kinds/mcp.md](kinds/mcp.md) for what to do.
- **Not in the log.** The question for a secret, the passphrase of the store, and the lines `remembered NAME` and `NAME was not remembered: REASON` go to the terminal of `start` only, on stderr, and are never written to the audit log. The same holds for the lines of a browser login: the address of the login, `open this address in a browser to log in:`, `waiting for the login in the browser`, `logged in`, the question for the address the browser ended on, and every other line it says, such as `the login was not remembered: REASON`.
- **Colour.** When the stream is a terminal, `NO_COLOR` is unset and `TERM` is not `dumb`, the status word is coloured: green `ok` `UP` `READY` `REVIEW`, yellow `exit N` `TIMEOUT` `ERROR` `WARN` `SKIPPED`, red `DENIED` `DOWN`. Nothing else is coloured.
- **Verbose.** With `--verbose` an allowed call ends with `  (rule: <rule>, out <n>B, err <n>B)`.
- **Health checks.** Every 30 seconds `start` checks each open target (override in milliseconds with `KSPROXY_HEALTH_MS`, minimum 200). It logs `DOWN` when one that was up is not, and `UP` when it returns.

## The audit log entries

`audit.log` keeps one JSON line per entry, each with `ts` and `event`:

| `event` | Other fields |
|---|---|
| `call` | `tool`, `kind`, `target`, the call as `command`, `args`, `query` or `request` (the field named by the tool of the kind; `request` is an object, see [KINDS.md](KINDS.md)), `decision`; when refused `reason` and `short`; when run `rule` (`review` when a model approved it, with `review.certainty` and `review.reason`), `exitCode`, `timedOut`, `spawnError`, `durationMs`, `stdoutBytes`, `stderrBytes`; for a call that came over the network `from` (the address) and `client` (the client name); `callId` when the call started to run (see `call_start`), also when it was then refused, for example because the session stopped during the call, or because a `ksproxy reconnect` of its target cut it (`reason` `the target was connected again during the call`, `short` `target reconnected`) |
| `call_start` | written just before an allowed call runs: `tool`, `kind`, `target`, the call, `from` and `client` as in `call`, `callId` (16 lower-case hex characters, new for each call), `decision` (`allowed`), `rule`, and `review` when a model approved it. A call refused before it runs has no `call_start` and no `callId` |
| `list` | none |
| `target_opening`, `target_up`, `target_skipped`, `target_warn`, `target_review`, `target_down`, `target_recovered` | `kind`, `target`, `message` |
| `target_reconnect` | `kind`, `target`, `message` (`the owner asked to connect this target again`): a `ksproxy reconnect` of that target begins. The terminal of `start` and `ksproxy log` show it with the status `REOPEN`; the lines of the open follow, or a `target_skipped` entry with `the reconnect failed inside start` when a step of the reconnect failed inside `start`, or with the reason of a refused credential when the server refused it during the open of the reconnect |
| `session_start` | `project` (for a project only), `pid`, `targets` (`kind`, `name`, `state`), `message` |
| `session_closing` | `message` (why) |
| `session_end` | `ok`, `failed`, `denied`, `message` |

An entry without `event` (from an older version) is read as a call.

## `ksproxy log`

`ksproxy log` prints the last 50 entries. It always includes the verbose detail, and with no log it prints `no log yet`.

- **A call with no end.** A `call_start` entry is shown only when no `call` entry with the same `callId` is among the entries that `ksproxy log` read. A call that ended shows one line, as before. A call that was running when ksproxy was killed, or that is still running, shows a line with the status `STARTED` and no duration, for example `12:19:19 ssh  web1       STARTED         uptime  (rule: uptime)`.
- `-n N` (1 to 5000) changes the count. When the current file has fewer entries than `-n`, it reads on into the old files, newest first. A `call_start` that is not shown is not counted.
- `--denied` keeps only refused calls, so it never shows a `call_start`.
- `--from ADDRESS` keeps only the calls that came over the network from that address, `STARTED` lines included. Their line shows `from ADDRESS` before the detail.
- `--json` prints the raw lines, with control and bidirectional characters escaped, so each line is still valid JSON. It prints every `call_start` line too, also one whose call ended.
- `--project NAME` shows the log of that project; without it, the default log.
