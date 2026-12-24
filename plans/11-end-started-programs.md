# 11. End every program that ksproxy started

**IN WORK since 2026-12-22, by the owner's word: "Build plan 11".** Read `HANDOFF-CLOUD.md` first; its sections 3 and 4 bind here. Branch `programs`, made from `origin/main` (0.25.1, `f8afbae`). Proposed release: 0.26.0.

**The owner's words (2026-12-22):** "when we start we should store the process id, then when the cli close it should close all spawn process" and "when the cli start again, should check and kill zombie process before start".

**Goal:** when ksproxy ends, in whatever way, no program that it started stays. What a killed ksproxy could not end itself is ended by the next `ksproxy start`.

**Models:** Sonnet builds. Opus reviews (step 5).

**New for the user:** one line at the start when something was cleaned. No new command, flag or inventory field.

## How it is today

Tried with the released 0.25.0 on Linux (made-up MCP servers, a local `sleep`), or read in the code where it says so.

| How it ends | What stays | Good? |
| --- | --- | --- |
| Ctrl-C, SIGTERM or a closed terminal for `ksproxy start` | Nothing that `start` itself started | yes |
| The same, while the agent runs a **local** command | The command, until it ends or its time limit | **no** |
| SIGTERM, SIGHUP or SIGINT for the agent's `ksproxy mcp` during a call | The command, and nobody keeps its time limit | **no** |
| `kill -9` of `ksproxy mcp` during a call | The same | **no** |
| `kill -9` or a crash of `ksproxy start` | An MCP server that ignores the end of its input, and its helpers | **no** |
| | `kubectl proxy` and shared ssh connections (read) | the next `start` of the **same** project ends them |
| | The web page | ends by itself |
| `ksproxy start` after that | The MCP server and the local command still run | **no** |

`ksproxy mcp --all-projects` already ends its commands on a signal. The server for one project does not.

So three things are missing: the list of process ids that the owner asks for, the look at it on the next start, and a clean end of `ksproxy mcp`.

## How it will work

### 1. The list

- Each running ksproxy (`start`, `mcp`, `doctor`, `portforward`) keeps one small file: `~/.ksproxy/started/PID-RANDOM.json` (folder 0700, file 0600).
- It holds the ksproxy process and each program it started that still runs:

```json
{ "version": 1, "pid": 4100, "startedAt": 1766400000000,
  "programs": [{ "pid": 4120, "startedAt": 1766400005000, "program": "node" }] }
```

- Only the name of the program is written. Never its arguments, its environment or a credential.
- A program is added right after it starts and taken out when it is gone. Without programs there is no file.
- Cost: 0.16 ms for each write, measured. Two writes for each call.

### 2. The normal end

- **`ksproxy start`:** closes everything as today. New, as the last step: a program that is still in its list gets SIGKILL, with its helpers.
- **`ksproxy mcp` on SIGTERM, SIGHUP or SIGINT:** ends the running command at once and then itself, as `--all-projects` does today.
- **A session that ends while the agent runs a local command:** the command is ended too. The agent gets a refusal that says the session ended.

### 3. The next start

`ksproxy start`, `doctor` and `portforward` look at every file in `started/` before they open anything, whatever project it was for:

```mermaid
flowchart TD
  A["a file in started/"] --> B{"its ksproxy still runs?<br/>same number and same start time"}
  B -->|yes| C["leave it alone"]
  B -->|no| D{"for each program:<br/>same number, same start time,<br/>and the head of its own group?"}
  D -->|yes| E["SIGTERM to it and its helpers,<br/>SIGKILL after 2 seconds"]
  D -->|"no: it ended, or the number<br/>belongs to another program now"| F["never touch it"]
  E --> G["one line for the owner, file removed"]
  F --> G
```

- All programs are ended at the same time, so a start waits at most about 2 seconds, and only when something was left.
- The line: `ended 2 programs that an earlier run left: node (pid 4120), sleep (pid 4133)`.
- SIGTERM comes first because `docker run --rm` removes its container only then.

### What makes it safe

- **Never a wrong program.** A process id is used again by the system later, also after a restart of the computer. So the id alone is never enough: the start time must fit (5 seconds, as for `kubectl proxy` today).
- **Never a running session.** A second `ksproxy start` still says "a session is already running" and ends nothing of it.
- **Only the owner's own commands clean.** The agent's `ksproxy mcp` writes its own list and ends its own commands, and never reads the list of another one.
- **A local command cannot change the list.** A local target may not have `~/.ksproxy` in its folder (a rule of today). A test proves it for `started/`.

### What stays as it is

- The browser that a login opened lives on. So does the end of input: a call that `ksproxy mcp` already read is still answered.
- The process id files of `kubectl proxy` and the socket files of ssh, which work. New for ssh: the process id is in the list too, so a shared connection that does not answer any more is ended by its id.
- **A helper whose own program is gone already is named, not ended:** `WARN a helper of an earlier run may still run: sleep (pid 5012)`. Nothing proves any more that it is ours.
- A leftover of a killed `ksproxy mcp` waits for the next `start`; the running `start` does not look for it.

## Steps

Steps 1 and 2 touch different files and run in parallel, each in its own cloud session (Sonnet). Tests first, 100% coverage, tests hold on macOS.

**1. The list and the next start** (branch `programs-list`)

- New `src/started.js`:
  - `openList(env, proc)`: the list of this process in the root state folder; the file is made with the first program. Only `runEntry` in `src/entry.js` calls it, for the part `cli`, so a test that calls `main` in its own process has no list.
  - `noted(pid, { program, group, startedAt, socket })`: adds one program and gives `forget()`. It does nothing when no list is open.
  - `endListed()`: ends each program still in the list with SIGKILL and removes the file. It is synchronous and runs in `proc.on('exit')`, so it also runs after `process.exit` and after an error that nobody caught.
  - `endLeftovers(env, pid, { graceMs = 2000 })`: the picture above; gives the lines. It takes a file over as `takeOver` in `src/doctor-folder.js` does (the owner record is written new, for `pid`), before the first `await`, so that two starts at once never clean the same one, and a clean-up that is killed itself is done by the next start.
- Two forms of an entry, and each has its own proof:

| Entry | Proof before a signal | Signal goes to |
| --- | --- | --- |
| `group: true`: the program got a process group of its own | the number is there, its group number is the same number, and its start time fits within 5 seconds | the whole group |
| `group: false`: `kubectl proxy` of a plain `start`, a shared ssh connection | the start time fits, and the command line is a proxy (`isProxyCommand`) or holds the socket path (`holdsSocket`) | the program alone |

- `noted` is called in `run` of `src/exec.js` (when it made a group), `openStream` of `src/kinds/engines/tunnel.js`, `startStdio` of `src/kinds/engines/mcp-client.js`, `openCluster` of `src/kinds/kubernetes/cluster.js`, `src/kinds/kubernetes/forward.js`, and where `src/kinds/ssh/master.js` knows the process id of a shared connection. There the start time is asked from `ps`, since that process begins only after the login.
- The `.pid` files and `reapStale` of the kinds stay, for what a version before this one left.
- Not in the list: the browser of a login, the web page, and a credential command that asks in the terminal.
- `endLeftovers` is called beside each `reapDoctorFolders`, before it: `src/start.js`, `src/doctor.js`, `src/portforward-cli.js`; once for a start of several projects. Its lines are shown the way those lines are.
- Tests: `kill -9` of a real `bin/ksproxy.js start` with an MCP server that ignores the end of its input, then a start that ends it and says the line; a live owner is left alone; a start time that does not fit is left alone; a broken file is removed and ends nothing; two starts at once; no arguments and no credential in the file; a leftover of project A is ended by a start of project B.

**2. The end of `ksproxy mcp`** (branch `programs-mcp`)

- `serve` in `src/mcp.js` takes the signals as `serveAll` in `src/mcp-all.js` does, and gives the exit code 128 and the number of the signal. The shared part goes into one function.
- While a program of a call runs in `ksproxy mcp` (`local`, `ssh`, `kubernetes`), it looks once a second whether the session of the call still runs, with `liveSession(dir, pidAlive check)`, which starts no `ps`. When it does not, or it is another session, the call ends through the `signal` that `run` already takes.
- Tests: each of the three signals during a local, an ssh and a kubectl call leaves no program; the same for a session that ends; the audit log has the end of the call; a call that was read before the input ended is still answered.

**3. Merge both into `programs`,** in this order. `ksproxy mcp` opens its list too; a test with `kill -9` of `ksproxy mcp` during a call.

**4. Documents:** `docs/LOGIC.md` (diagrams of each new function), `docs/PROJECTS.md` (signals), `docs/TUNNELS.md` ("After SIGKILL"), the pages of `mcp` and `local`, `CHANGELOG.md` under Unreleased.

**5. Checks:** the whole suite on Linux; Opus review, above all "can it ever end a program that is not ours?"; the `e2e` workflow for the branch; the trial of this page again on the packed program, where the last column must say "yes" everywhere. Then the owner decides on the push to `main` and the release.

## For the Rust version (plan 10)

The Rust version gets the same behaviour and the same file, so a start of the new version also cleans what the old one left. On Linux the system itself can end a program when its parent dies (`PR_SET_PDEATHSIG`); macOS has nothing like it, so the list stays needed.

## Other ways, not chosen

- **A small watcher process** beside each ksproxy that ends the programs in the same moment. Faster than the next start, but one more process for each agent, and it can be killed too. It can be added later without a change to the list.
- **Look for programs by their name or command line,** without a list: could hit a program of the owner's own.
