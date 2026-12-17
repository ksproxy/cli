# Projects: exact rules and limits

The README has the short version. This page lists every rule, message and limit of projects.

A project is a set of targets for one agent, kept in its own inventory file. Use projects when two agents work in two repositories at the same time and each should be offered only its own targets. Nothing changes for you if you never pass `--project`. An agent that should be offered every project that runs can use one entry for all of them: see [One MCP entry for every project](#one-mcp-entry-for-every-project).

A project is not a wall between your own agents: see "What is not in scope" in [SECURITY.md](../SECURITY.md#what-is-not-in-scope).

**Contents**

- [Making and starting a project](#making-and-starting-a-project)
- [Several projects in one start](#several-projects-in-one-start)
- [One MCP entry for every project](#one-mcp-entry-for-every-project)
- [Listing what is defined](#listing-what-is-defined)
- [Sessions, status, log and check](#sessions-status-log-and-check)
- [Project names](#project-names)
- [The name `default`](#the-name-default)
- [What two projects share](#what-two-projects-share)
- [From another machine over ssh](#from-another-machine-over-ssh)

## Making and starting a project

1. `ksproxy init --project shop` writes a sample to `~/.config/ksproxy/projects/shop.json` (folder mode 0700, file mode 0600). The file has the same format as `inventory.json`, with its own `reviewers`. It never overwrites a file.
2. `ksproxy start --project shop --all` opens the targets of that file only. The picker, `--all` and the kind flags choose among them. The session files and the log are in `~/.ksproxy/p/shop/`. If the file is missing, `start` says `inventory not found: <path>; run: ksproxy init --project shop`. An inventory file, `inventory.json` as well as a project file, must be a regular file of at most 4 MiB: a folder, a pipe or a device is refused at once with `cannot read inventory <path>: is not a regular file`, so `start` never waits for a program to write a pipe, and a larger file with `cannot read inventory <path>: is larger than 4 MiB`.
3. `start` ends with the hint `Connect your agent (once): ksproxy mcp-template claude --project shop`. That command prints the line to add to the MCP configuration of the repository of that agent. For an agent other than Claude Code use `ksproxy mcp-template json --project shop`. The line ends with `mcp --project shop`:

   ```
   claude mcp add ksproxy -- <node> --disable-sigusr1 <path to bin/ksproxy.js> mcp --project shop
   ```

   `ksproxy mcp --project shop` reads only the session of `shop`. With no live session every tool answers `No active session. Ask the user to run` and the command `ksproxy start --project shop`.

## Several projects in one start

`ksproxy start --project shop,ops --all` runs several projects in one process and one terminal. `--project` takes a comma-separated list only for `start`, `doctor` and `portforward`. All three also take `--all-projects` in place of a list: see [`start --all-projects` and `doctor --all-projects`](#start---all-projects-and-doctor---all-projects).

- Each project runs as a separate `start` would: its own inventory file, state folder, session, log and health checks.
- Before anything opens, `start` checks every project. If one check fails, nothing opens, and `start` exits 1 with the message of the first failure.
- With several projects, each log line names its project: the name column holds `PROJECT/TARGET`, such as `shop/web1` (`default/web1` for the default project). A line that belongs to no target, such as `READY`, shows the project alone. `--log-format` changes these lines: see [SESSION-AND-LOG.md](SESSION-AND-LOG.md).
- The other lines of one project start with `[NAME] `, such as `[shop] Session folder: ...`, a question for a secret, or `[shop] already running (pid N): skipped`. Lines of the whole run have no name: `[trust] ...`, `[listen] ...`, the one hint `Connect your agent (once): ksproxy mcp-template claude --all-projects`, the `claude mcp add` lines of the listener, the passphrase question of the store, and an error such as `no project has anything to open`. The address of a browser login stands alone on its line.
- The kind flags, such as `--ssh a,b`, and `--portforward` need a single project.
- `ksproxy portforward --project shop,ops` opens your own ports of several projects, and `--all-projects` those of every project, with no start. The names of port forwards need a single project. See [ksproxy portforward](TUNNELS.md#ksproxy-portforward-your-ports-without-a-start).
- Without `--all`, the picker runs once per project in a terminal. Outside a terminal, several projects need `--all`.
- When one project stops, all of them stop, and `start` exits 1.
- A `ksproxy reconnect` asked while another project of the same `start` is still starting waits until every project is ready, and then runs. Until then it changes nothing, and the target keeps working. If `start` stops first, the command says that the running `start` stopped before the reconnect ended.

## One MCP entry for every project

`ksproxy mcp --all-projects` is one MCP server for every project that runs. Add it to Claude Code once:

1. **Remove the older entries for single projects.** Run `claude mcp remove ksproxy --scope local` in each folder where you added one. For an entry in the MCP configuration of a repository (`.mcp.json`), run `claude mcp remove ksproxy --scope project` there. In that folder the older entry hides the new one, so the agent would still be offered one project only. An older entry with another name shows the agent the same targets a second time.
2. **Check your older approvals** with `/permissions` in Claude Code. An approval for a tool of `ksproxy` also counts for the new entry, and then covers every project that runs.
3. **Add the new entry:**

   ```
   claude mcp add -s user ksproxy -- ksproxy mcp --all-projects
   ```

   With `-s user` it works in every folder. Without it, Claude Code keeps the entry for the current folder only. `ksproxy mcp-template claude --all-projects` prints this command with full paths. When one `ksproxy start` runs more than one project, or `--all-projects`, it ends with that hint, once, as soon as one project opened, and the projects have no hint of their own. Use the printed line if Claude Code does not find `ksproxy`. Do not add the lines of the single projects as well. `ksproxy mcp-template json --all-projects` prints the JSON below.

   For another client, write the same in its JSON configuration:

   ```json
   {
     "mcpServers": {
       "ksproxy": { "command": "ksproxy", "args": ["mcp", "--all-projects"] }
     }
   }
   ```

What the agent sees:

- **Targets.** A target is named `PROJECT/TARGET`, for example `shop/web1`. The default inventory is the project `default`, as in `default/web1`. Any other form is refused with `invalid target: this server names a target PROJECT/TARGET, for example "shop/web1". Call list_targets for the names.` ksproxy never guesses the project. Such a call belongs to no project, so it is in no log.
- **Tools of an `mcp` target.** They are named `PROJECT__TARGET__TOOL`, for example `shop__jira__get_issue`. The name is shortened when it is longer than 50 characters, or when the project name holds `__`. A shortened name is the start of the full name, with each run of `_` written as one `_`, then `_` and 8 characters of a hash, for example `shop_jira_create_issue_with_a_very_long_n_c25f43ab`. A tool has the same name in every run. If two tools get the same name, neither is in the list.
- **`list_targets`** shows every project that runs, with its targets. With the argument `project` it shows one project only.
- **Changes.** A project that you start, stop or create is seen at the next call. The server looks for changes every 2 seconds and tells the client when the tool list changed.
- **A project that does not run.** The agent gets ``project "shop" is not running. Ask the user to run `ksproxy start --project shop` in their terminal.`` A project that does not exist gives the same text. A tool of an `mcp` target gives `unknown tool: NAME`.
- **Order.** Calls to one project run one after the other. Calls to different projects run at the same time. `list_targets` waits for no call, only for a `list_targets` that came before it. A call that names no project is answered at once.
- **When the server gets a signal, or an answer cannot be written,** the calls that wait are dropped, and running `ssh`, `kubernetes` and `local` calls are stopped. A call to any other kind goes on in `ksproxy start` until it ends. When the agent only closes the input of the server, every call that was read is still carried out.

The rules, the review, the limits and the log of each target stay those of its project. Two things change for safety: the agent is offered every project that runs, and an approval by tool name covers all of them. See [SECURITY.md](../SECURITY.md#what-one-mcp-entry-for-every-project-changes).

**To offer an agent one project only,** for example to keep it away from production, use an entry with `--project`. No setting hides a project from `--all-projects`. In the folder of that agent, run `claude mcp add ksproxy -- ksproxy mcp --project shop`. With the same name `ksproxy`, it hides the user entry in that folder.

`--project` and `--all-projects` together are a usage error. `ksproxy mcp` also refuses a wrong spelling such as `--all-project`.

### `start --all-projects` and `doctor --all-projects`

`ksproxy start --all-projects --all` opens every project in one terminal. `--all-projects` chooses the projects, and `--all` chooses all their targets. Without `--all`, the picker runs once for each project; outside a terminal `--all` is needed. The projects are `default`, when `inventory.json` exists, and each file in `projects/`, as they are when the command starts.

1. **A project that already runs is skipped:** `[shop] already running (pid N): skipped`. So after you create a project, run the same command in another terminal, and it opens only what does not run yet. When every project runs, `start` says `every project is already running` and exits 1.
2. **Every other inventory file must be valid.** If one is not, nothing opens and `start` exits 1. The message starts with the name of the project, such as `[shop] `. The same happens when a file in the `extraCaFiles` of a project with targets cannot be read, holds no certificate, or holds one that cannot be read. An expired certificate only gives a warning. That message names the file, not the project.
3. **A project with nothing to open is left out:** `[shop] nothing to open: left out`. Its file has no target and no port for yourself, you picked nothing for it, or nothing of it opened. The others go on. When no project is left, `start` says `no project has anything to open` and exits 1. `q` or Ctrl-C in the picker ends the whole `start`.
4. **When a project that opened a target or a port for yourself stops on its own, all of them stop,** and `start` exits 1.

With a list such as `--project shop,ops`, a project that already runs, or one with nothing to open, ends the whole `start` with exit 1.

- **The kind flags,** such as `--ssh web1`, and `--portforward` need a single project.
- **When the inventory file of a running project is broken** (it cannot be read, is not JSON or has a list or setting twice), `start` cannot tell which files and ports that project uses. To be safe, it then opens no `local` target, no Kubernetes cluster and no `sqlite` target with a file on this machine in the other projects. A project that has only such targets is left out.
- **An old project named `default`** is an error here too, when `inventory.json` exists: see [The name `default`](#the-name-default).

`ksproxy doctor --all-projects` checks every project that does not run. A project that runs has the line `SKIPPED already running (pid N)`, which is not a failure. A project without any target is a failure: `FAIL nothing selected`. When every project runs, doctor says `every project is already running: nothing to check` and exits 0. See [DOCTOR.md](DOCTOR.md#a-project-with-a-running-session).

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
- **The default inventory comes first, then each project by name.** A default inventory that does not exist is left out. `ksproxy list --project shop` shows that project only, and `ksproxy list --project default` shows `inventory.json` only. A list of projects such as `--project a,b` is refused, as for every command but `start`, `doctor` and `portforward`.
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
- **`ksproxy --interactive`** shows every project, its targets and its log on one screen, and starts, stops and reconnects from it: see [INTERACTIVE.md](INTERACTIVE.md).
- **`ksproxy start --view`** adds a page in your browser, only on this machine, that shows the projects of this machine, each with its word (`running here`, `stopped` and so on), its targets and its logs: see [WEB-PAGE.md](WEB-PAGE.md).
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

Two projects may use the same target name, because a name is used once in one inventory file only; `--project` picks the file. In `ksproxy mcp --all-projects` the name has the project in front, as in `shop/web1`.

What ksproxy remembers in its store is not kept by project file. A value remembered with `ksproxy secrets set NAME` is kept by its variable name for the whole user, so it serves every project that names that variable, as an exported variable does: two projects that need two values use two variable names. A browser login of an `mcp` target is kept for its project and its target, so `cloudflare` in `shop` and `cloudflare` in `ops` are two logins.

The exception is the extra CA files. A CA is trusted by the whole process, so when one `start` runs several projects (`--project shop,ops`), the files of every project's `extraCaFiles` and of every `--extra-ca-file` are trusted by all the projects of that run, once. `ksproxy doctor` trusts the files of every inventory it loaded, once, as a `start` of several projects does. A run of one project trusts that project's `extraCaFiles` and the files of the flag. With `--all-projects`, a project that is skipped adds none, and a project that has targets adds its files also when none of its targets opened. See [Trusting a proxy's CA](SERVICES.md#trusting-a-proxys-ca).

Kubernetes ports are checked across files:

- A `proxyPort` or `tunnel.localPort` may be named in one inventory file only, because the port is what ties a cluster to its proxy.
- When another inventory file, or a live session of another project or of the default, names the same port, `start` skips that cluster with `port 8001 is also used by project ops; give each project its own port`. So a call through one project never reaches the cluster of another.
- When another inventory file cannot be read or is not valid JSON, `start` skips every cluster with `cannot read <file> to check its ports`. When that file is not a regular file (a folder, a pipe or a device) or is larger than 4 MiB, the text ends in `: is not a regular file` or `: is larger than 4 MiB`, and the file is never waited for. When a key stands twice at the top level or in `targets`, it ends in the key and its place, such as `: "ssh" is written twice in "targets", again at line 9, column 5: put both into one`.
- The `localPort` of a port forward, and the `tunnel.localPort` of a new cluster of the section `portforwards`, are compared with the other inventory files and with the live sessions of the other projects (see [TUNNELS.md](TUNNELS.md#the-portforwards-section)). The kubeconfig of a new cluster, and the `identityFile` and the known hosts files of a new server or of the `tunnel` of a new cluster, in another inventory file are kept from local targets, as those of a target are, also when that file is not valid.
- `ksproxy init`, with or without `--project`, writes a sample whose ports no other inventory file and no live session uses.

## From another machine over ssh

An agent on another machine can use a project of this machine over ssh only with a key that is limited to that one command.

- Put the options `restrict,command="<node path> --disable-sigusr1 <path to bin/ksproxy.js> mcp --project shop"` before that key in `~/.ssh/authorized_keys` of this machine.
- Then the MCP command of the other machine is `ssh <this machine>`, and the key can run nothing else.
- **Without those options the other machine gets a full shell of this user,** which reaches the credentials and sockets of every project.
- This ssh way needs no network port of ksproxy. The other way, with a port and a token, is in [NETWORK-ACCESS.md](NETWORK-ACCESS.md).
