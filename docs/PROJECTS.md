# Projects: exact rules and limits

The README has the short version. This page lists every rule, message and limit of projects.

A project is a set of targets for one agent, kept in its own inventory file. Use projects when two agents work in two repositories at the same time and each should be offered only its own targets. Nothing changes for you if you never pass `--project`.

A project is not a wall between your own agents: see "What is not in scope" in [SECURITY.md](../SECURITY.md#what-is-not-in-scope).

**Contents**

- [Making and starting a project](#making-and-starting-a-project)
- [Several projects in one start](#several-projects-in-one-start)
- [Listing what is defined](#listing-what-is-defined)
- [Sessions, status, log and check](#sessions-status-log-and-check)
- [Project names](#project-names)
- [The name `default`](#the-name-default)
- [What two projects share](#what-two-projects-share)
- [From another machine over ssh](#from-another-machine-over-ssh)

## Making and starting a project

1. `ksproxy init --project shop` writes a sample to `~/.config/ksproxy/projects/shop.json` (folder mode 0700, file mode 0600). The file has the same format as `inventory.json`, with its own `reviewers`. It never overwrites a file.
2. `ksproxy start --project shop --all` opens the targets of that file only. The picker, `--all` and the kind flags choose among them. The session files and the log are in `~/.ksproxy/p/shop/`. If the file is missing, `start` says `inventory not found: <path>; run: ksproxy init --project shop`. An inventory file, `inventory.json` as well as a project file, must be a regular file of at most 4 MiB: a folder, a pipe or a device is refused at once with `cannot read inventory <path>: is not a regular file`, so `start` never waits for a program to write a pipe, and a larger file with `cannot read inventory <path>: is larger than 4 MiB`.
3. The MCP config and the Claude Code line that `start` prints end with `mcp --project shop`. Add them to the MCP configuration of the repository of that agent:

   ```
   claude mcp add ksproxy -- <node> --disable-sigusr1 <path to bin/ksproxy.js> mcp --project shop
   ```

   `ksproxy mcp --project shop` reads only the session of `shop`. With no live session every tool answers `No active session. Ask the user to run` and the command `ksproxy start --project shop`.

## Several projects in one start

`ksproxy start --project shop,ops --all` runs several projects in one process and one terminal. `--project` takes a comma-separated list only for `start`.

- Each project runs as a separate `start` would: its own inventory file, state folder, session, log and health checks.
- Before anything opens, `start` checks every project. If one check fails, nothing opens, and `start` exits 1 with the message of the first failure.
- With several projects, every output line starts with `[NAME] `, such as `[shop] `.
- The kind flags, such as `--ssh a,b`, need a single project.
- Without `--all`, the picker runs once per project in a terminal. Outside a terminal, several projects need `--all`.
- When one project stops, all of them stop, and `start` exits 1.
- A `ksproxy reconnect` asked while another project of the same `start` is still starting waits until every project is ready, and then runs. Until then it changes nothing, and the target keeps working. If `start` stops first, the command says that the running `start` stopped before the reconnect ended.

## Listing what is defined

`ksproxy list` prints every target that the inventory files define, by project and then by kind:

```
$ ksproxy list
project default
  ssh
    web1
project shop
  kubernetes
    lab
  postgres
    orders-db
  mcp
    cloudflare
    jira
```

- **It shows names only.** Each project is a line `project NAME`, each kind that has targets is a line with the key of the kind (`ssh`, `kubernetes`, `local`, `http`, `command`, `elasticsearch`, `rabbitmq`, `redis`, `postgres`, `mysql`, `sqlite`, `mongodb`, `kafka`, `mcp`), and each target is a line with its name, in the order of the inventory. The kinds come in the order of this list. A project without any target shows `(no targets)`.
- **The default inventory comes first, then each project by name.** A default inventory that does not exist is left out. `ksproxy list --project shop` shows that project only, and `ksproxy list --project default` shows `inventory.json` only. A list of projects such as `--project a,b` is refused, as for every command but `start` and `doctor`.
- **One kind can be asked for.** `ksproxy list kubernetes` and `ksproxy list kube` show the same thing: the key of the kind, or the short word that `ksproxy check` takes (`kube`, `es`, `mq`, `pg`, `mongo`). A project that has no target of that kind is left out. When no project has one, the only line is `no kubernetes targets`, and the exit code is 0.
- **It needs no running `start`.** It reads the inventory files and nothing else: it opens no connection, reads no secret and writes no file.
- **It shows no status.** To see whether a target works, use `ksproxy doctor` (it needs no running `start`) or `ksproxy status` (it needs one).
- **Errors in the files** give exit code 1 in each case:
  - Without `--project`, a file that cannot be read or is not valid gives one line, `project NAME: ` and the reason. The other projects are still listed.
  - With `--project NAME`, the reason is printed alone.
  - A `projects` folder that cannot be read gives `cannot read FOLDER: ` and the reason, and the default inventory is still listed.
- **With no inventory file at all,** `ksproxy list` says `no inventory — run: ksproxy init` and exits 1.
- **A word that is not a kind, a second word or an unknown option** is a usage error (exit 2).

## Sessions, status, log and check

- **Sessions run side by side.** Sessions of different projects, and the default session, run at the same time. Each has its own ssh connections, proxies, sockets, working folders and log.
- **One session per project.** Only one session runs at a time for each project, and for the default (no project).
- **`ksproxy status`** without `--project` lists every live session, the default first, then each project by name, under `session pid N, started T` or `project shop: session pid N, started T`. It exits 0 when at least one session is live and every target is up.
- **`ksproxy status --project shop`** shows that session only. With none live it says `no session — run: ksproxy start --project shop`.
- **In both forms**, a target whose server refused its credential while `start` runs is shown as `  down  mcp   cloudflare: the server refused the token` or `  down  mcp   cloudflare: the login ended: log in again`: the reason follows the name after `: `. No other reason is shown, and a target that is not down has none. The exit code is 1 while any target is not up, as before.
- **While `ksproxy reconnect` connects a target again,** its line has the state `connecting`, for example `  connecting ssh   web1`: a state longer than the column of 6 characters is followed by one space. It counts as not up, so the exit code is 1.
- **Every target that `start` selected has a line,** in the order of the selection, also one that is not open: `  skipped mcp   cloudflare` (a target skipped at the start, or closed by a reconnect that failed). It has no reason, and it does not change the exit code. A session of an older `start`, whose `session.json` has no usable `selected` list, shows only the targets that are open, as before. See [RECONNECT.md](RECONNECT.md#what-the-agent-sees).
- **Each session has its own control socket** for `ksproxy reconnect`, `s/ctl-sock` in its own state folder, also when one `start` runs several projects. A reconnect of a target of one project closes and opens nothing of another project. When one session stops, its control socket closes; the control socket of a session of another `start` still answers. See [RECONNECT.md](RECONNECT.md).
- **The same target name in two running projects needs `--project`.** `ksproxy reconnect web1` without `--project` is refused when more than one running session selects a target named `web1`: `web1 is in more than one running project (ops, shop): add --project NAME`, and nothing is sent. `ksproxy reconnect --project shop web1` connects only `web1` of `shop` again.
- **`ksproxy log --project shop`** shows the log of that project. Without `--project` it shows the default log.
- **`ksproxy check --project shop ssh web1 uptime`** reads the file of that project. There `--project` must come before the kind.

## Project names

- A project name is 1 to 24 characters: lower-case letters, digits, `-` and `_`, starting with a letter or a digit.
- It is short because it is part of every socket path.
- Any other name is a usage error (exit 2).
- Only the flag chooses a project. An environment variable of your shell never does.

## The name `default`

- **`default` means the default inventory** (`inventory.json`) wherever `--project` is accepted. `--project default,shop` runs the default inventory and `shop`, and `--project default` is the same as no `--project`.
- **So `default` is not the name of a project,** and `ksproxy init --project default` writes `inventory.json`.
- **An old `projects/default.json` is still read.** No command uses it as a project, but ksproxy still reads it, so that the files it protects stay protected and its ports stay taken.
- **While a project named `default` still exists** (a file `projects/default.json` in the config folder, or a folder `p/default` in the state folder), every command given `--project default` is refused with `--project default now means inventory.json, but an old project named default is still here (PATH); rename it, for example to default-old, and update its agent configs`, where PATH is the file or the folder.

## What two projects share

Nothing is shared between two project files, with one exception. A target written in two files is opened twice, once for each running project.

Two projects may use the same target name, because a name is used once in one inventory file only; `--project` picks the file.

What ksproxy remembers in its store is not kept by project file. A value remembered with `ksproxy secrets set NAME` is kept by its variable name for the whole user, so it serves every project that names that variable, as an exported variable does: two projects that need two values use two variable names. A browser login of an `mcp` target is kept for its project and its target, so `cloudflare` in `shop` and `cloudflare` in `ops` are two logins.

The exception is the extra CA files. A CA is trusted by the whole process, so when one `start` runs several projects (`--project shop,ops`), the files of every project's `extraCaFiles` and of every `--extra-ca-file` are trusted by all the projects of that run, once. `ksproxy doctor` trusts the files of every inventory it loaded, once, as a `start` of several projects does. A run of one project trusts that project's `extraCaFiles` and the files of the flag. See [Trusting a proxy's CA](SERVICES.md#trusting-a-proxys-ca).

Kubernetes ports are checked across files:

- A `proxyPort` or `tunnel.localPort` may be named in one inventory file only, because the port is what ties a cluster to its proxy.
- When another inventory file, or a live session of another project or of the default, names the same port, `start` skips that cluster with `port 8001 is also used by project ops; give each project its own port`. So a call through one project never reaches the cluster of another.
- When another inventory file cannot be read or is not valid JSON, `start` skips every cluster with `cannot read <file> to check its ports`. When that file is not a regular file (a folder, a pipe or a device) or is larger than 4 MiB, the text ends in `: is not a regular file` or `: is larger than 4 MiB`, and the file is never waited for.
- `ksproxy init`, with or without `--project`, writes a sample whose ports no other inventory file and no live session uses.

## From another machine over ssh

An agent on another machine can use a project of this machine over ssh only with a key that is limited to that one command.

- Put the options `restrict,command="<node path> --disable-sigusr1 <path to bin/ksproxy.js> mcp --project shop"` before that key in `~/.ssh/authorized_keys` of this machine.
- Then the MCP command of the other machine is `ssh <this machine>`, and the key can run nothing else.
- **Without those options the other machine gets a full shell of this user,** which reaches the credentials and sockets of every project.
- This ssh way needs no network port of ksproxy. The other way, with a port and a token, is in [NETWORK-ACCESS.md](NETWORK-ACCESS.md).
