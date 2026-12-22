# 7. Windows without WSL, as a beta

Read `HANDOFF-CLOUD.md` first; its sections 3 and 4 bind here. Branch `windows`, from the branch of item 6 (or from `origin/main` when it is merged). No code exists yet, and no second reader has checked this plan: check it against the code before you begin.

**Goal:** ksproxy runs on Windows itself. The code stays JavaScript on Node; that is decided.

**Ask the owner first**, all in one message:

1. **The trial of step 0** needs a push of a branch with one extra workflow for `windows-latest`. GitHub runs it free for a public repository, and the file is deleted afterwards. He put this trial off earlier ("later"), so wait for his yes. The other way: he runs the same test on a Windows machine of his own.
2. **What the first beta holds.** Proposal: steps 1 and 2 (everything without `ssh`) as `-beta.1`, and step 3 (`ssh` and tunnels) as `-beta.2`.
3. **Who tries it by hand** on a Windows machine. You have none; a runner shows only what a test can show.

**Models:** Sonnet for steps 0, 1 and 2 (moving code, the workflow, the kinds). Opus for the local connection with its key in step 1 (it decides who may use the owner's connections), for step 3 (`ssh` and its logins), and for the reviews.

## What stops ksproxy on Windows

| # | What | Where |
| --- | --- | --- |
| 1 | **One shared `ssh` connection** (`ControlMaster`). Every `ssh` target, every tunnel of a service or cluster, and `portforwards` use it. The `ssh` of Windows does not have it (Win32-OpenSSH issue 405). | `src/kinds/ssh/master.js`, `src/kinds/engines/tunnel.js`, `src/kinds/kubernetes/cluster.js` |
| 2 | **The end of a program with all that it started** (process groups) | `src/exec.js`, `engines/tunnel.js`, `engines/mcp-client.js`, the web page process of item 3 |
| 3 | **The check that a process is still the same one** (`ps`) | `src/session.js`, `master.js`, `cluster.js` |
| 4 | **The local connection between the agent's side and `start`.** On Windows it is a named pipe, and by default every user of the machine may open it to read. | `src/control.js`, `src/review.js`, `src/broker.js` |
| 5 | Private files (modes `0600` and `0700` mean nothing) | `src/paths.js` and others |
| 6 | Programs (`.exe`, `.cmd`), `PATH` with `;`, the variables that a Windows program needs | `src/exec.js`, `src/kinds/command/index.js` |
| 7 | Paths with drive letters and `\` | `src/kinds/local/`, `src/kinds/engines/file-roots.js` and others |
| 8 | The tests: many use `chmod`, `sh` scripts and Unix sockets | `test/` |

Nothing in the code refuses Windows on purpose. Only `"os": ["darwin", "linux"]` in `package.json` and the documents do.

**What the earlier items change here:** items 4 and 5 are dropped (2026-12-22), so `mysql`, `postgres` and, of item 6, Cassandra, SQL Server and Oracle need their client programs on Windows too. The `sh` helper for `ssh` passwords (item 2) and the process of the web page (item 3: `detached`, `SIGKILL`, the permission switch, `setPriority`) need a Windows form.

## Step 0: the trial of `ssh` on Windows

Step 3 stands on four things that no page answers. If one is false, step 3 changes, so they are tried first:

1. `ssh` with `BatchMode=yes` uses a key from the `ssh-agent` of Windows, and a key file without a passphrase, when it is started by a Node process without a console.
2. `-W` (one stream) and `-N -L` (a port) work, also through a `ProxyJump` of `~/.ssh/config`.
3. `taskkill /T /F` ends `ssh` with all that it started, and leaves nothing behind.
4. `ssh` takes a password from a helper program (`SSH_ASKPASS`, `SSH_ASKPASS_REQUIRE=force`), and which kind of file that program may be.

**Where:** a runner `windows-latest` with its own `sshd` on `127.0.0.1` and keys made for the run. It also measures how long a login for each command takes, and which version of `ssh` Windows brings. No code of ksproxy. The answers go into your message to the owner.

Look also at openssh-portable PR 863, which proposes the shared connection for Windows. If it is in the `ssh` that Windows brings, step 3 gets small.

## Step 1: the base, with no change for macOS and Linux

- **CI on three systems:** `ubuntu-latest` with the 100% gate as today, `macos-latest` and `windows-latest` with the plain tests. The Windows job may fail at the beginning and becomes required at the end of step 2.
- **One folder, `src/platform/`,** holds everything that differs: `posix.js` (the code of today, moved), `windows.js`, and `index.js`, which picks one. Every other file asks it and no longer names `ps`, a socket mode, a signal to a group or `/dev/null` itself.

| What the folder gives | macOS and Linux | Windows |
| --- | --- | --- |
| the address of a local connection | the Unix socket of today | a named pipe with a random name |
| who may use it | mode `0600` | a random key, see below |
| the end of a program with its children | a signal to the group | `taskkill /T /F` |
| is a session alive | `ps` and the start time, as today | its pipe answers with the right key |
| a private folder | mode `0700` | the user's profile folder, with rights set by `icacls` once, when it is made |
| the variables that a program needs | the five of today | also `SystemRoot`, `USERPROFILE`, `APPDATA`, `LOCALAPPDATA`, `TEMP`, `TMP`, `PATHEXT`, `ComSpec`; names without regard to upper and lower case (`Path`) |
| finding a program | `PATH` with `:` | `PATH` with `;` and `.exe` |
| the store of remembered secrets | `security`, `secret-tool`, a passphrase | the passphrase way, no system store at first |
| opening the browser | `open`, `xdg-open` | `rundll32 url.dll,FileProtocolHandler` |

**The local connection on Windows.** Another user of the machine may open the pipe to read, and could open a pipe of the same name while `start` does not run. So:

- `start` makes a random name and a random key for each session and writes both into its session folder, which only the owner can read.
- Each side proves with an HMAC of a fresh random number that it knows the key, before any request or answer is sent. The key itself never goes over the pipe.
- A connection that does not prove it in 5 seconds is closed. The limit on open connections stays.

This needs no right on the pipe itself, which Node cannot set.

## Step 2: Windows without `ssh`

| Works after step 2 | Comes with step 3 | Not planned on Windows |
| --- | --- | --- |
| every service kind without `tunnel`: `http`, `elasticsearch`, `rabbitmq`, `redis`, `postgres`, `mysql`, `mongodb`, `kafka`, `sqlite`, and those of item 6 | the same with `tunnel`, and `portforwards` through `ssh` | `local`: its rules are about Unix programs and Unix paths |
| `kubernetes` without a tunnel, and `portforwards` through it | `kubernetes` with a tunnel | |
| `mcp`: remote servers, and local ones that are an `.exe` (`uvx`, `docker`) | `ssh` | |
| `command` with an `.exe` | | programs that are a `.cmd` or `.bat` file: Node refuses to start them without a shell, for a good reason |
| `ksproxy --interactive` and `ksproxy start --web` | | |

`npx` is a `.cmd` file on Windows. ksproxy starts the `npx-cli.js` that comes with Node instead.

`ksproxy start` on Windows skips a target of a kind that is not there yet with a clear line, and opens the others.

**Done when** the Windows job of CI is green and required, with a list of the tests that exist for macOS and Linux only, and somebody has run `start`, one call of each kind he uses, and `reconnect` on a Windows machine.

## Step 3: `ssh` and the tunnels on Windows

**The way:** every command and every stream gets an `ssh` connection of its own, started by `ksproxy start` and never by the agent's side. The `ssh` program of Windows is used, so `~/.ssh/config` with its aliases and jumps keeps working.

| | macOS and Linux | Windows |
| --- | --- | --- |
| Logins at the server | one, when `start` opens the target | one for each command and each stream |
| Time for a command | the command | the command and the login, about a second |
| A saved password (item 2) | yes | when point 4 of the trial says so |
| A password or code typed by hand | yes, once at the start | **no** |
| Key with a passphrase | yes | yes, when it is in the `ssh-agent` of Windows (an administrator switches that service on once) |
| Who runs `ssh` | the agent's side, through the shared connection | `start` |

An ssh client inside ksproxy was looked at and left out: it does not read `~/.ssh/config` as OpenSSH does. One long `ssh` with a shell inside was left out too: it would change the commands of the agent.

## Safety: what the documents must say first

When this plan was written, the sandbox of Claude Code did not work on native Windows (check it again). An agent there runs as the user: it can read the same key files as ksproxy and can start `ssh` itself. **The rules of ksproxy then bind only an agent that uses ksproxy.** The same is true on macOS and Linux when the sandbox is off. Two things make it better and belong on the setup page: keys only in the `ssh-agent` or with a passphrase, and rules in the agent's own settings that forbid `ssh`, `kubectl` and the folder of ksproxy.

## Rules for every step

- Nothing changes for macOS and Linux that a user can see.
- 100% coverage on Ubuntu. The code for Windows takes its platform as a parameter, so that Ubuntu can test its decisions; what only Windows can show is tested by the Windows job.
- No new command, no new flag, no npm package for this.
- A difference on Windows is said plainly in the documents and in the line of `start`, never hidden.
- `package.json` gets `win32` in `"os"` only with the beta.

## Not included

One program file without Node (about 90 MB for each system, and it needs paid certificates to start without a warning). It waits for the owner's word.

## Done when

- The three CI jobs are green on the final commit, with 100% coverage on Ubuntu, and `scripts/e2e.sh` passes once on Linux.
- One Opus review of the whole branch, also as another user of the same Windows machine, leaves no Critical or Important finding open.
- The documents name what does not work on Windows.
