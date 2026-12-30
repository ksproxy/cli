# Projects: exact rules and limits

A project is a set of targets for one agent, in its own inventory file. The README has the short version. This page has every rule, message and limit.

> [!IMPORTANT]
> A project is not a wall between your own agents: see "What is not in scope" in [SECURITY.md](../SECURITY.md#what-is-not-in-scope).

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

Use projects when two agents work in two repositories at once and each should be offered only its own targets. Nothing changes if you never pass `--project`.

1. Write a sample. It never overwrites a file. The folder has mode 0700 and the file 0600:

   ```
   $ ksproxy init --project shop
   wrote "/home/alice/.config/ksproxy/projects/shop.json"; edit it, then run: ksproxy start --project shop
   ```

   The file has the format of `inventory.json`, with its own `reviewers`.

2. Open the targets of that file only. The picker, `--all` and the kind flags choose among them:

   ```
   ksproxy start --project shop --all
   ```

   The session files and the log are in `~/.ksproxy/p/shop/`.

3. Connect the agent once. `start` ends with the hint `Connect your agent (once): ksproxy mcp-template claude --project shop`:

   ```
   $ ksproxy mcp-template claude --project shop
   claude mcp add ksproxy -- <node> --disable-sigusr1 <path to bin/ksproxy.js> mcp --project shop
   ```

   `<node>` and the path are full paths on your machine. With the program file the line is `claude mcp add ksproxy -- <path to ksproxy> mcp --project shop`. For Codex CLI, Gemini CLI or Cline, use `codex`, `gemini` or `cline` in place of `claude`. For any other agent program, use `ksproxy mcp-template json --project shop` ([AGENTS.md](AGENTS.md)).

- **`mcp --project shop` reads the session of `shop` only.** With no live session, every tool answers `no session is running; ask the user to run "ksproxy start --project shop" in a terminal`.

<details>
<summary>Refusals: missing file, wrong kind of file, larger than 4 MiB</summary>

- If the file is missing, `start` says `inventory not found: "<path>"; run ksproxy init --project shop to write one`.
- An inventory file, `inventory.json` as well as a project file, must be a regular file of at most 4 MiB. A folder, a pipe or a device is refused at once with `could not read inventory "<path>": is not a regular file`, so `start` never waits for a program to write a pipe. A larger file gives `could not read inventory "<path>": is larger than 4 MiB`.

</details>

## Several projects in one start

This runs several projects in one process and one terminal. `--project` takes a comma-separated list only for `start`, `doctor`, `portforward` and `expose`. All four also take `--all-projects` in place of a list ([below](#start---all-projects-and-doctor---all-projects)).

```
ksproxy start --project shop,ops --all
```

- **Same as separate starts.** Each project has its own inventory file, state folder, session, log and health checks.
- **All checked first.** If one check fails, nothing opens, and `start` exits 1 with the message of the first failure.
- **One stops, all stop.** `start` exits 1.
- **Single project only:** the kind flags such as `--ssh a,b`, `--portforward`, and the names of port forwards.

> [!NOTE]
> Outside a terminal, several projects need `--all`.

<details>
<summary>Line prefixes and the reconnect that waits</summary>

- The other lines of one project start with `[NAME] `, such as `[shop] Session folder: ...`, a question for a secret, or `[shop] already running (pid N): skipped`.
- A line that belongs to no target, such as `READY`, shows the project alone in the name column.
- Lines of the whole run have no name: `[trust] ...`, the one hint `Connect your agent (once): ksproxy mcp-template claude --all-projects`, the passphrase question of the store, and an error such as `no project has anything to open`. The address of a browser login stands alone on its line.
- **Log names:** each log line names `PROJECT/TARGET`, such as `shop/web1` (`default/web1` for the default project). `--log-format` changes these lines: [SESSION-AND-LOG.md](SESSION-AND-LOG.md).
- **Picker:** without `--all`, it runs once per project in a terminal.
- **Ports without a start:** `ksproxy portforward --project shop,ops` opens your own ports of several projects, and `--all-projects` those of every project: [TUNNELS.md](PORTFORWARDS.md#ksproxy-portforward-your-ports-without-a-start).
- **Reconnect:** a `ksproxy reconnect` asked while another project of the same `start` is still starting waits until every project is ready, then runs. Until then it changes nothing, and the target keeps working.
- If `start` stops before the waiting reconnect ends, the command says that the session stopped before the reconnect was done.

</details>

## One MCP entry for every project

`ksproxy mcp --all-projects` is one MCP server for every project that runs. Add it to Claude Code once:

1. **Remove the older entries.** In each folder where you added one, run `claude mcp remove ksproxy --scope local`. For an entry in `.mcp.json`, run `claude mcp remove ksproxy --scope project` there. An older entry hides the new one in that folder, so the agent would still be offered one project only.
2. **Check your approvals** with `/permissions`. An approval for a tool of `ksproxy` also counts for the new entry.
3. **Add the new entry.** With `-s user` it works in every folder; without it, Claude Code keeps the entry for the current folder only:

   ```
   claude mcp add -s user ksproxy -- ksproxy mcp --all-projects
   ```

   `ksproxy mcp-template claude --all-projects` prints this command with full paths; use it if Claude Code does not find `ksproxy`.

For Codex CLI, Gemini CLI or Cline, `ksproxy mcp-template` prints their command too: see [AGENTS.md](AGENTS.md). For another client, write the same in its JSON configuration (`ksproxy mcp-template json --all-projects` prints it with full paths):

```json
{
  "mcpServers": {
    "ksproxy": { "command": "ksproxy", "args": ["mcp", "--all-projects"] }
  }
}
```

> [!WARNING]
> The agent is offered every project that runs, and an approval by tool name covers all of them. The rules, review, limits and log of each target stay those of its project. See [SECURITY.md](../SECURITY.md#what-one-mcp-entry-for-every-project-changes).

> [!TIP]
> To offer an agent one project only, for example to keep it away from production, add an entry with `--project` in its folder: `claude mcp add ksproxy -- ksproxy mcp --project shop`. With the same name `ksproxy`, it hides the user entry there. No setting hides a project from `--all-projects`.

What the agent sees:

- **Targets** are named `PROJECT/TARGET`, for example `shop/web1` (`default/web1` for `inventory.json`). Any other form is refused, and ksproxy never guesses the project.
- **Tools of an `mcp` target** are named `PROJECT__TARGET__TOOL`, for example `shop__jira__get_issue`.
- **`list_targets`** shows every project that runs. The argument `project` shows one.
- **A project that does not run,** or does not exist, gets the same answer, with the start command.

<details>
<summary>Exact texts, name shortening, order and signals</summary>

- **Wrong target form:** `invalid target: this server names a target PROJECT/TARGET, for example "shop/web1"; call list_targets for the names` Such a call belongs to no project, so it is in no log.
- **Shortened tool name:** a name is shortened when it is longer than 50 characters, or when the project name holds `__`. A shortened name is the start of the full name, with each run of `_` written as one `_`, then `_` and 8 characters of a hash, for example `shop_jira_create_issue_with_a_very_long_n_c25f43ab`. A tool has the same name in every run. If two tools get the same name, neither is in the list.
- **A project that does not run:** `project "shop" is not running; ask the user to run "ksproxy start --project shop" in their terminal` A project that does not exist gives the same text. A tool of an `mcp` target gives `unknown tool: NAME`.
- **Changes** are seen at the next call. The server looks every 2 seconds and tells the client when the tool list changed.
- **Order.** Calls to one project run one after the other. Calls to different projects run at the same time. `list_targets` waits for no call, only for a `list_targets` that came before it. A call that names no project is answered at once.
- **Wrong flags.** `--project` with `--all-projects` is a usage error (`--all-projects and --project cannot be given together`), and `ksproxy mcp` also refuses a wrong spelling such as `--all-project`.
- **When the server gets a signal (`SIGTERM`, `SIGINT` or `SIGHUP`), or an answer cannot be written,** the calls that wait are dropped, and running `ssh`, `kubernetes` and `local` calls are stopped. A call to any other kind goes on in `ksproxy start` until it ends. When the agent only closes the input of the server, every call that was read is still carried out. `ksproxy mcp` for one project does the same.
- **When a project is stopped** while an `ssh`, `kubernetes` or `local` call of it runs, the server ends that call within about a second, and the agent is told `the session stopped during the call`.
- **An older entry with another name** shows the agent the same targets a second time. Do not add the lines of the single projects as well.
- **The hint:** when one `ksproxy start` runs more than one project, or `--all-projects`, it ends with the hint for `--all-projects`, once, as soon as one project opened, and the projects have no hint of their own.

</details>

### `start --all-projects` and `doctor --all-projects`

`--all-projects` chooses the projects, and `--all` chooses all their targets:

```
ksproxy start --all-projects --all
```

The projects are `default`, when `inventory.json` exists, and each file in `projects/`, as they are when the command starts. Without `--all`, the picker runs once for each project; outside a terminal `--all` is needed.

1. **A running project is skipped:** `[shop] already running (pid N): skipped`. After you create a project, run the same command in another terminal: it opens only what does not run yet. When every project runs, `start` says `every project is already running` and exits 1.
2. **Every other inventory file must be valid.** If one is not, nothing opens and `start` exits 1, with a message that starts `[shop] `.
3. **A project with nothing to open is left out:** `[shop] nothing to open: left out`. The others go on. When none is left, `start` says `no project has anything to open` and exits 1.
4. **When a project that opened something stops on its own, all stop,** and `start` exits 1.

- **With a list** such as `--project shop,ops`, a project that already runs, or one with nothing to open, ends the whole `start` with exit 1.
- **`ksproxy doctor --all-projects`** checks every project that does not run. A running project has the line `SKIPPED already running (pid N)`, not a failure. See [DOCTOR.md](DOCTOR.md#a-project-with-a-running-session).

> [!WARNING]
> **A broken inventory of a running project** (cannot be read, is not JSON, or has a key written twice) hides which files and ports it uses. To be safe, `start` then opens no `local` target, no Kubernetes cluster and no `sqlite` target with a file on this machine in the other projects. A project that has only such targets is left out.

<details>
<summary>Extra CA files, the picker, kind flags, doctor, the name `default`, and what "nothing to open" means</summary>

- **Extra CA files:** the same error holds when a file in the `extraCaFiles` of a project with targets cannot be read, holds no certificate, or holds one that cannot be read. An expired certificate only warns, and the message names the file, not the project.
- **`q` or Ctrl-C** in the picker ends the whole `start`.
- **Kind flags** such as `--ssh web1`, and `--portforward`, need a single project.
- **Doctor:** a project without a target gives `FAIL nothing chosen`. When every project runs, doctor says `every project is already running: nothing to check` and exits 0.
- An old project named `default` is an error here too, when `inventory.json` exists: see [The name `default`](#the-name-default).
- "Nothing to open" means its file has no target and no port for yourself, you picked nothing for it, or nothing of it opened.

</details>

## Listing what is defined

`ksproxy list` prints every target the inventory files define, by project and then by kind. It needs no running `start`, opens no connection, reads no secret and writes no file:

```
$ ksproxy list
project default
  ssh
    bastion1
project ops
  ssh
    web1
project shop
  ssh
    web1
```

- **Names only,** no status: use `ksproxy doctor` or `ksproxy status`.
- **One project:** `ksproxy list --project shop`, or `--project default` for `inventory.json` only.
- **One kind:** `ksproxy list kubernetes` and `ksproxy list kube` show the same. A project with no target of that kind is left out. When none has one:

  ```
  $ ksproxy list kube
  no kubernetes targets
  ```

  The exit code is 0.

<details>
<summary>Kinds, ordering rules and errors in the files</summary>

- **Order.** The default inventory comes first, then each project by name. A default inventory that does not exist is left out. Targets keep the order of the inventory.
- **No inventory file at all:** `no inventory; run ksproxy init to write one`, exit 1.
- **Usage errors (exit 2):** a word that is not a kind, a second word, an unknown option, or a list of projects such as `--project a,b` (`a list of projects works only with start, doctor, portforward and expose`, as for every other command).
- **The kinds,** in this order, by the key of the kind: `ssh`, `kubernetes`, `local`, `http`, `command`, `elasticsearch`, `rabbitmq`, `redis`, `postgres`, `mysql`, `sqlite`, `oracle`, `mongodb`, `kafka`, `cassandra`, `mcp`, `mssql`. A project without any target shows `(no targets)`.
- **The short words** that `ksproxy check` takes also work: `kube`, `es`, `mq`, `pg`, `mongo`.
- **Errors in the files** give exit code 1 in each case:
  - Without `--project`, a file that cannot be read or is not valid gives one line, `project NAME: ` and the reason. The other projects are still listed.
  - With `--project NAME`, the reason is printed alone.
  - A `projects` folder that cannot be read gives `could not read the folder "FOLDER": ` and the reason, and the default inventory is still listed.

</details>

## Sessions, status, log and check

- **Sessions run side by side.** Each project, and the default, has its own ssh connections, proxies, sockets, working folders and log. Only one session runs at a time for each project, and for the default (no project).
- **`ksproxy status`** lists every live session, the default first, then each project by name. `ksproxy status --project shop` shows that session only; with none live it says `no session is running; run ksproxy start --project shop to open one`. It exits 0 when a session is live and every target is up.
- **`ksproxy check`** reads the file of the project you name. `--project` must come before the kind:

  ```
  $ ksproxy check --project shop ssh web1 df -h
  ALLOWED by rule: df -h
  $ ksproxy check --project shop ssh web1 systemctl status nginx
  DENIED: not on the allowlist for this target. Allowed: uptime; df -h
  $ ksproxy check --project ops ssh web1 systemctl status nginx
  ALLOWED by rule: systemctl status *
  ```

- **`ksproxy reconnect`** with the same target name in two running projects needs `--project`:

  ```
  ksproxy reconnect --project shop web1
  ```

  It connects only `web1` of `shop` again.
- **Page:** `ksproxy start --view` adds a page in your browser, only on this machine: [WEB-PAGE.md](WEB-PAGE.md).

> [!NOTE]
> A reconnect of one project closes and opens nothing of another. See [RECONNECT.md](RECONNECT.md).

<details>
<summary>Status lines, and the reconnect refusal</summary>

- **`ksproxy log --project shop`** shows the log of that project. Without `--project` it shows the default log.
- **Status of every live session:** under `session pid N, started T` or `project shop: session pid N, started T`.
- **A refused credential.** A target whose server refused its credential while `start` runs is shown as `  down  mcp   cloudflare: the server refused the token` or `  down  mcp   cloudflare: the login expired or was revoked; log in again`: the reason follows the name after `: `. No other reason is shown, and a target that is not down has none. The exit code is 1 while any target is not up.
- **While `ksproxy reconnect` connects a target again,** its line has the state `connecting`, for example `  connecting ssh   web1`: a state longer than the column of 6 characters is followed by one space. It counts as not up, so the exit code is 1.
- **Every selected target has a line,** in the order of the selection, also one that is not open: `  skipped mcp   cloudflare` (skipped at the start, or closed by a reconnect that failed). It has no reason and does not change the exit code. A session of an older `start`, whose `session.json` has no usable `selected` list, shows only the targets that are open. See [RECONNECT.md](RECONNECT.md#what-the-agent-sees).
- **The control socket** is `s/ctl-sock` in the state folder of the session, also when one `start` runs several projects. When one session stops, its socket closes; the socket of a session of another `start` still answers.
- **The refusal:** `ksproxy reconnect web1` without `--project` is refused when more than one running session selects `web1`: `"web1" is in more than one running project (ops, shop); add --project NAME`, and nothing is sent.

</details>

## Project names

- A name is 1 to 24 characters: lower-case letters, digits, `-` and `_`, starting with a letter or a digit. It is short because it is part of every socket path.
- Any other name is a usage error (exit 2).
- **Only the flag chooses a project.** An environment variable of your shell never does.

```
$ ksproxy init --project Bad_Name
--project: a project name must be 1 to 24 characters: lower-case letters, digits, "-" and "_", starting with a letter or a digit
```

## The name `default`

- **`default` means the default inventory** (`inventory.json`) wherever `--project` is accepted. `--project default` is the same as no `--project`, and `--project default,shop` runs both.
- **It is not the name of a project.** `ksproxy init --project default` writes `inventory.json`.
- **An old `projects/default.json` is still read.** No command uses it as a project, but ksproxy still reads it, so the files it protects stay protected and its ports stay taken.

> [!IMPORTANT]
> While an old project named `default` exists (a file `projects/default.json` in the config folder, or a folder `p/default` in the state folder), every command given `--project default` is refused. Rename it, for example to `default-old`, and update your agent entries.

<details>
<summary>The refusal text</summary>

`--project default now means inventory.json, but an old project named "default" is still here: "PATH"; rename it, for example to "default-old", and update your agent entries`, where PATH is the file or the folder.

</details>

## What two projects share

Nothing is shared between two project files, with the exceptions below. A target written in two files is opened twice, once for each running project.

- **Same target name is fine.** A name is used once in one inventory file; `--project` picks the file. With `--all-projects` the name has the project in front: `shop/web1`.
- **Remembered secrets are by name,** for the whole user: every project with `{ "from": "secret", "key": "NAME" }` (or an old field that names `NAME`) gets the value of `ksproxy secrets set NAME`. Two values need two names.
- **A browser login of an `mcp` target** is kept for its project and its target: `cloudflare` in `shop` and in `ops` are two logins.
- **Extra CA files are trusted by the whole process.** With `--project shop,ops`, the `extraCaFiles` of every project and every `--extra-ca-file` are trusted by all of them, once. See [Trusting a proxy's CA](SERVICES.md#trusting-a-proxys-ca).

> [!WARNING]
> **Kubernetes ports are checked across files.** A `proxyPort` or `tunnel.localPort` may be named in one inventory file only, because the port is what ties a cluster to its proxy. When another file, or a live session of another project or the default, names the same port, `start` skips that cluster with `port 8001 is also used by project "ops"; give each project its own port`. A call through one project never reaches the cluster of another. When another inventory file cannot be read or is not valid, `start` skips every cluster. The kubeconfig, `identityFile` and known hosts files named in another inventory file are kept from local targets, also when that file is not valid.

`ksproxy init`, with or without `--project`, writes a sample whose ports no other inventory file and no live session uses.

<details>
<summary>More on CA files, ports and unreadable files</summary>

- **CA files, by command:** `ksproxy doctor` trusts the files of every inventory it loaded, once. A run of one project trusts that project's `extraCaFiles` and the files of the flag. With `--all-projects`, a project that is skipped adds none, and a project that has targets adds its files also when none of its targets opened.
- **When another inventory file cannot be read or is not valid JSON,** `start` skips every cluster with `could not read "<file>" to check its ports`. When that file is not a regular file (a folder, a pipe or a device) or is larger than 4 MiB, the text ends in `: is not a regular file` or `: is larger than 4 MiB`, and the file is never waited for. When a key stands twice in any object of the file, it ends in the key and its place, such as `: "ssh" is written twice in "targets", again at line 9, column 5; put both into one`, or `: "allow" is written twice, again at line 12, column 7; keep one`.
- **Port forwards:** the `localPort` of a port forward, and the `tunnel.localPort` of a new cluster of the section `portforwards`, are compared with the other inventory files and with the live sessions of the other projects (see [TUNNELS.md](PORTFORWARDS.md#in-short)).
- **Kept from local targets:** the kubeconfig of a new cluster, and the `identityFile` and the known hosts files of a new server or of the `tunnel` of a new cluster, in another inventory file are kept from local targets, as those of a target are, also when that file is not valid.

</details>

## From another machine over ssh

An agent on another machine can use a project of this machine over ssh only with a key that is limited to that one command.

1. In `~/.ssh/authorized_keys` of this machine, put these options before that key:

   ```
   restrict,command="<node path> --disable-sigusr1 <path to bin/ksproxy.js> mcp --project shop" ssh-ed25519 AAAA... agent@laptop1
   ```

   With the program file, the command is `"<path to ksproxy> mcp --project shop"`.

2. The MCP command of the other machine is then `ssh <this machine>`, and the key can run nothing else.

> [!WARNING]
> Without those options the other machine gets a full shell of this user, which reaches the credentials and sockets of every project.

This way needs no network port of ksproxy. The way with a port and a token is in [NETWORK-ACCESS.md](NETWORK-ACCESS.md).
