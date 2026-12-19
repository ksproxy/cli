# One screen for your projects: `ksproxy --interactive`

```
ksproxy --interactive
```

A full-screen view of your projects, their targets and their access log. Start and stop a project, connect a target again and run `ksproxy doctor` from it.

**Contents**

- [How to open it](#how-to-open-it)
- [The screens](#the-screens)
- [What a target shows](#what-a-target-shows)
- [The words for a session](#the-words-for-a-session)
- [The actions](#the-actions)
- [Stepping aside](#stepping-aside)
- [Quit and Ctrl-C](#quit-and-ctrl-c)
- [Exit codes](#exit-codes)
- [What it never does](#what-it-never-does)
- [Where it runs](#where-it-runs)
- [The web page shows the same facts](#the-web-page-shows-the-same-facts)
- [Known limits](#known-limits)
- [Trust and extra CA files](#trust-and-extra-ca-files)

## How to open it

`--interactive` is a flag, not a command. It counts only as the first word, and nothing may follow it. It shows every project of this machine (the default inventory and each file in `projects/`) and takes no `--project`.

| Typed | Answer |
| --- | --- |
| `ksproxy --interactive` | Opens the screen. Without a terminal, or with `TERM=dumb`: `--interactive needs a terminal`, exit code 1. |
| `ksproxy --interactive start`, or anything else after it | `--interactive takes nothing after it: run ksproxy --interactive`, exit code 2. |
| `ksproxy start --interactive`, `ksproxy --project shop --interactive` | The errors of today, exit code 2. |

## The screens

```text
 ksproxy                                                   3 projects, 2 running
 PROJECT      STATE                       TARGETS           CALLS  LAST CALL
>default      running elsewhere           5 up, 1 down        132  14:02:11
 billing      running here                3 up                 12  14:01:50
 shop         stopped                     4

 enter targets   s start   x stop   l log   d doctor   ? help   q quit
```

The `>` marks the chosen row; the last line shows the keys; questions show on the line above it.

| Screen | Shows | Keys of its own |
| --- | --- | --- |
| Projects | Every inventory file and its session. | `s` start, `x` stop, `d` doctor |
| Targets of a project | Name, kind, state, the number of `allow` and `block` rules, and the description. | `r` reconnect |
| One target | Its state, a few settings and its rules: [What a target shows](#what-a-target-shows). | none |
| Log | The lines of `ksproxy log`, the newest first, as they grow. | `f` refused only, `/` search, `a` all projects, `space` hold |
| Help | All keys. | none |

Keys of every screen: `enter` go in, `esc` back, up/down or `k`/`j` move, page up/down, home, end move by a page or to the ends, `l` log of the project, `?` help, `q` or Ctrl-C quit ([Quit and Ctrl-C](#quit-and-ctrl-c)).

<details>
<summary>The targets of a project (a screen)</summary>

```text
 ksproxy  shop                                                      running here
 NAME        KIND      STATE       ALLOW  BLOCK  DESCRIPTION
>web1        ssh       up              2      1  web servers of the shop
 api         http      down            1      0
 db1         postgres  up              1      0  orders database

 enter settings   r reconnect   l log   esc back   ? help   q quit
```

</details>

**Example:** `ksproxy --interactive`, `enter` on `shop`, `l`, `f` (refused only), `/`, type `rm`, `enter`.

- **Live list.** The projects list is read again every 2 seconds, so a project that you add, change or remove shows up while the screen is open.
- **Rules of the session.** Targets only the running session has come after those of the file, with `-` for the number of rules.
- **Log.** The last 2,000 entries of each project, newest first. `space` holds, `a` shows every project.
- A long description is cut at the end of the line; a target without one has an empty `DESCRIPTION`.

> [!IMPORTANT]
> No screen shows a field of a connection: no host, port, address, URL, user, database, folder, file, program or tunnel (of a URL only `http` or `https`). The `OPENING` lines of the log are cut as well. Some texts can still name a host, a port or a file: the error of an inventory file that is not valid, and text that a program or a server gives (the `WARN`, `SKIPPED` and `DOWN` lines and the lines marked `* ` on the Log screen). Details: [What a target shows](#what-a-target-shows).

<details>
<summary>The Log screen in detail</summary>

- **Order.** The newest line is first, at the top. `down`, `pagedown` and `end` go toward the older lines, `up`, `pageup` and `home` back toward the newest.
- **Search.** `/`, type the text, then `enter`. It reads the whole printed line, upper and lower case alike. While you type, every sign is a letter of the text, `q` too. `esc` leaves the search as it was, and `/` then `enter` with no text ends it.
- **Ctrl-C while you type** quits, as on every screen. When it asks the quit question, the question stands in the place of the text, and the last line says `y yes   ctrl-c yes   any other key no`. Any other key is no, and the text you typed shows again.
- **Hold.** `space` holds the lines: new ones wait, and you can scroll down to the older lines. `home` goes to the newest line of what is held, and `space` follows again.
- **All projects.** With `a` each line names its project, as `ksproxy start` does with several projects.
- **A line that a session said and did not log** starts with `* ` and is never coloured. Such lines are, for example, a login that was not remembered, the last lines of an `mcp` server, a hint of what to change when a target could not open, and every other line that a start writes while the screen is full, such as a `[trust]` line. The screen keeps the last 200 of them for each project, in memory only. `f` shows refused calls only, so it hides these lines too.

</details>

<details>
<summary>Small windows, broken inventories and other texts</summary>

- **Window under 60 columns or 10 rows:** `The window is too small. Make it at least 60 columns wide and 10 rows high.`
- **Narrow window:** `CALLS` and `LAST CALL` are left out when the table does not fit, and keys that do not fit leave the line of keys. The last two keys, `? help` and `q quit`, always stay.
- **A project whose inventory cannot be read** stands in the list with the error of `ksproxy list` in place of its targets.
- **No inventory file at all:** `No inventory file yet. Run ksproxy init to make one.`
- `The inventory file is not valid: ERROR`
- `The inventory file of this project is no longer there.`
- `This target is no longer in the inventory file.`
- `This target runs in the session, and the inventory file no longer has it.`
- `No log lines yet.` and `No lines match.`

</details>

## What a target shows

<details>
<summary>A target screen (example)</summary>

```text
 ksproxy  shop / postgres db1                                       running here
 state                  up

 passwordEnv            PG_PASS
 readOnly               false
 description            orders database

 allow
   select *
 block: none

 l log   esc back   ? help   q quit
```

</details>

The screen of one target shows the word of its state (`up`, `down`, `connecting`, `skipped`), then only a few settings (the table below), then its rules. The rules are shown whole, since the agent sees them too. A field that has its default is left out.

<details>
<summary>The fields of each kind</summary>

| Kind | Shown |
| --- | --- |
| every kind | `description`, `maxOutputKiB`, and `portforward`, the name of the port forward that the target uses (nothing of where it leads) |
| `ssh`, `kubernetes`, `local` | nothing more |
| `http`, `elasticsearch`, `rabbitmq` | `tls`, the scheme of `baseUrl` or `url`; the names of the credential variables in `auth` |
| `command` | the names of the variables of `env` |
| `redis` | `tls`, `uriEnv`, `userEnv`, `passwordEnv` |
| `postgres`, `mysql` | `uriEnv`, `userEnv`, `passwordEnv`, `readOnly`, `tls` |
| `sqlite` | `readOnly` |
| `mongodb` | `uriEnv`, `writes` |
| `kafka` | `writes` |
| `mcp` | `tls`, the scheme of `url`, for a server with a `url`; the names of the variables of `env`, a plain value as `set`; `tokenEnv`, `userEnv`, `timeoutSeconds`, `pingTimeoutSeconds` |

</details>

> [!IMPORTANT]
> **Never shown:** a credential (only the name of the variable that holds it), any part of the connection string of a `uriEnv`, the plain `env` values, the commands under `secrets`, the reason of a state, and the warnings of `ksproxy check`. A reason or a warning can name a host, a port or a file. The reason of a `down` or `skipped` target is on its `DOWN` or `SKIPPED` line on the Log screen.

> [!WARNING]
> No field of a connection is shown, and no other field is shown, also none that a later version adds. All text is cleaned before it is drawn, so a name, a command or a reason that an agent wrote cannot move the cursor, colour a cell or write over the next row.

**When the running session has other rules than the file,** the target says so: `The running session has other rules. Stop and start the project to use these.`

<details>
<summary>Where a host, a port or a file can still show</summary>

- **Of a URL only its scheme shows**, as `tls`: `https`, or `http` for plain http without TLS. A `tls` that an entry with `uriEnv` writes itself is shown also with its default value (`prefer`, or `false` for `redis`), because it asks for less than the string may ask for.
- **A file that is not valid:** a field of the table that an entry has is shown as `set`, and the error of the file is shown above it. That error can quote a port, the host of a tunnel or the path of the file.
- **Text that a program or a server gives** shows as it came: the text of a `WARN`, `SKIPPED` or `DOWN` line, and a line marked `* ` that a session said, such as what ssh printed or the last lines of an `mcp` server.
- **The texts of ksproxy itself** in these lines never name the first server or a jump of a tunnel, nor the route of a port forward. A tunnel that does not answer is `the shared connection of its tunnel does not answer`, and a port forward is named by its name.
- **Your own port:** the `UP` line shows its address on this machine, `127.0.0.1:PORT` ([The actions](#the-actions)).
- **The `OPENING` line** ends at the word `OPENING`: the host, address, folder, file, program or tunnel that follows it in the log is left out, and a search does not find it. The log file and `ksproxy log` keep the whole line.

</details>

## The words for a session

| Word | Means |
| --- | --- |
| `running here` | A session that runs inside this screen. |
| `running elsewhere` | A session of another terminal. |
| `running, takes no requests` | The process lives, but its control socket does not answer. |
| `opening elsewhere` | Another terminal writes `OPENING` and no `READY` yet. |
| `closing` | After a `CLOSING` line. |
| `stopped` | No session. |

`CALLS` counts the calls since the last `session_start`. A session finds a failure within 30 seconds.

<details>
<summary>Where the state comes from, and cases where a word errs</summary>

- The state of a target is read from `session.json` and from the lines `target_down`, `target_recovered`, `target_up`, `target_skipped` and `target_reconnect` of the log, as they come.
- A start that ended because every target was skipped writes neither `READY` nor `CLOSING`, so the screen shows `stopped` for it.
- A word that is still wrong after a `kill -9` errs on the safe side (`opening elsewhere` or `closing`).
- A process id that another program took over reads as `running, takes no requests`, because the screen runs no `ps`.

</details>

## The actions

Each action exists as a command or as Ctrl-C today. A question shows on the line above the keys, on the full screen, and is answered with one key: `y` or `Y` is yes, any other key is no. Ctrl-C is yes only at the question of the quit.

| Key | Action | Question |
| --- | --- | --- |
| `s` | Start the project in this screen. It asks for the targets, and for passwords, as `ksproxy start` does. | For a project that may be opening in another terminal: `NAME may be opening in another terminal. Start it here too? y/n` |
| `x` | Stop the project. | `Stop NAME? y/n` |
| `r` | Connect the target again, as `ksproxy reconnect` does, also for a project of another terminal. | `Reconnect TARGET of NAME? This ends its running calls. y/n` |
| `d` | Run `ksproxy doctor --project NAME`. | none |
| `q` | Quit. | `This stops billing and shop. Quit? y/n` |

**Example:** start shop, then stop it.

1. Move to `shop`, press `s`, answer the questions of the start.
2. When the row says `running here`, press `x`, then `y` at `Stop shop? y/n`.

**Example:** connect `web1` again: `enter` on `shop`, move to `web1`, `r`, then `y`.

- You can start more than one project. Each has its own questions, its own stop, and its own targets and log. A stop from the screen writes `stopped on the screen` in the `CLOSING` line.
- **A key answers only once the question shows.** A key typed before, together with the key that asked or just after it, is dropped. After a resize the question must show again first; while the window is too small every key is dropped.

> [!IMPORTANT]
> `s` opens only the ports for yourself that you pick, never all of them as `--all` does.
>
> `x` on a project of another terminal sends nothing: `Stop it with Ctrl-C in its terminal.` Look at it, and reconnect its targets, from the screen; stop it in the terminal where it runs.

<details>
<summary>Other answers</summary>

- `s` on a project that runs in the screen: `NAME runs here already.`
- `x` on a project that is not running: `NAME is not running.`
- `d` when doctor cannot be started: `cannot run ksproxy doctor: REASON`. Doctor refuses a project that runs, as it does today.

</details>

<details>
<summary>Your own ports (a port forward with a localPort)</summary>

**Your own ports** (a port forward with a `localPort`, see [TUNNELS.md](PORTFORWARDS.md#a-port-for-yourself-localport)): the picker of `s` offers them in a group of their own, `Which ports for yourself?`, and only the ones that you pick open. `s` never opens everything by itself, as `--all` does. A port is no target, so it is not in the list or in the number of targets; its lines are on the Log screen with the kind `fwd`, and its `UP` line shows the address you connect to. To open one again, run `ksproxy reconnect NAME` in a terminal; `r` is for targets.

</details>

<details>
<summary>Clusters, doctor and reconnect in detail</summary>

- **A cluster** (a `kubernetes` target) runs its `kubectl proxy` without the terminal in the screen, so that a Ctrl-C on the screen does not end it. A kubeconfig whose login asks in the terminal, for a password or a code, cannot ask there, and the cluster does not open. Start that project with `ksproxy start` in a terminal of its own, or log in first, so that the login does not ask. A browser that the login opened stays open when the cluster stops or reconnects, unless `kubectl proxy` does not end in time and has to be killed.
- **Doctor** runs as its own program, `ksproxy doctor --project NAME`, on the normal screen. It makes its own terminal and its own store, so it asks the passphrase of the store once more.
- **Reconnect** of a project of this screen waits until no start opens and no doctor runs, so that no question joins another. A reconnect of a project of another terminal does not wait. Its login questions and its wait for the passphrase work as in [RECONNECT.md](RECONNECT.md).

</details>

## Stepping aside

For everything that asks or talks, the screen steps aside: the normal screen and the normal input come back, with the same questions as `ksproxy start` asks. Then it says `Press Enter to go back`.

- **A start that is opening** keeps the normal screen until it is ready, or has failed.
- **A question of a session** (a passphrase, a login at a reconnect) steps the screen aside.

<details>
<summary>More on stepping aside</summary>

- A start writes lines as `ksproxy log` does, not the table of `ksproxy start`. The address of a login is printed before its question.
- **One project at a time.** Only the lines of that project show; the others are in the log file and on the Log screen, not later on the normal screen.
- **The wait for Enter** holds up nobody: the start or reconnect goes on, and a question that arrives meanwhile takes the input first. An Enter that you type early ends the wait at once. Pasted text does not end the wait, and none of it counts as a key, apart from the two cases under [Known limits](#known-limits).

</details>

> [!IMPORTANT]
> **Ctrl-C while the screen is aside** goes only to what runs there: the project that starts, the reconnect, or doctor. It never means Quit. A Ctrl-C at a question goes to the project that asked, and no other project is touched. Where nothing runs aside, it does nothing.

## Quit and Ctrl-C

`q` or Ctrl-C on the screen quits.

1. **With projects that started in the screen,** it asks: `This stops billing and shop. Quit? y/n`. The names are sorted, `default` for the default project. A project that `x` is already stopping is left out of the question.
2. **A second Ctrl-C** counts as yes once the question shows. A second Ctrl-C that comes before is dropped: press it again.
3. **Without such projects,** it quits at once, without a question.

A closed terminal, `kill` (SIGTERM) or an end of the input stops them without a question.

The screen closes first. Then `CLOSING` and `CLOSED` appear on the normal screen, as at the end of `ksproxy start`. The closing reason is `quit` or `Ctrl-C`.

The terminal always comes back (normal screen, cursor, line wrapping, paste mode, normal input), at every end, also after an error, whose text is printed after that.

## Exit codes

| Code | When |
| --- | --- |
| 0 | A normal quit, or a stop by `kill` or a closed terminal when every project ends with 0. |
| 1 | An error of the screen (the text is `ksproxy: MESSAGE`, and each project that runs is closed first, with the reason `error: MESSAGE`). A project that was running at the quit and ended with a code that is not 0. No terminal. |
| 2 | Anything after `--interactive`. |

A start that failed or ended before the quit does not count.

<details>
<summary>Examples of the codes 1 and 2</summary>

```
ksproxy --interactive start       # --interactive takes nothing after it: run ksproxy --interactive   (exit 2)
ksproxy --interactive </dev/null  # --interactive needs a terminal   (exit 1)
```

</details>

## What it never does

> [!IMPORTANT]
> - **It changes no rule and no inventory file.** It has no action that sets or forgets a secret, or that makes or revokes a token. A start in it remembers a typed value, as `ksproxy start` does.
> - **It stops no project of another terminal.** Use Ctrl-C there.
> - **It starts no program on its own,** apart from what you ask: a start, a reconnect, doctor, and the opener of the browser for a login. To see whether a session lives, it sends signal 0 and asks the control socket with a probe that does nothing. It runs neither `ps` nor `ssh -O check`, which `ksproxy status` runs.
> - **It leaves nothing running after it closes.** A project that started in the screen stops with it.
> - **It does not listen on the network.** `--listen` is not part of it. A project that should answer over the network is started with `ksproxy start --listen`, and then shows as `running elsewhere`.
> - **It is no tool of `ksproxy mcp`.** An agent cannot reach it through `ksproxy mcp`.

See [What the interactive mode changes](../SECURITY.md#what-the-interactive-mode-changes).

## Where it runs

Only in a real terminal: standard input, standard output and standard error must each be a terminal, and `TERM` must not be `dumb`. Anywhere else it says `--interactive needs a terminal` and exits with 1.

> [!WARNING]
> The check for a terminal is no wall. A program can make a terminal, so an agent with a shell of your user could open the screen, as it could run any command. See [What the interactive mode changes](../SECURITY.md#what-the-interactive-mode-changes).

## The web page shows the same facts

`ksproxy start --view` opens a page in your browser with the same facts: projects, targets, logs, secrets by name. See [WEB-PAGE.md](WEB-PAGE.md).

```
ksproxy start --view
```

Use `--view` with `ksproxy start`, not with `ksproxy --interactive`. The screen starts projects inside its own process and takes no options, so `ksproxy --interactive --view` is refused.

## Known limits

Rare cases, kept for the record: a cut log, one store for all projects, ssh text on the full screen, pastes.

<details>
<summary>The limits</summary>

- **A cut log.** At most the last 8 MiB of a log file are read. Calls in a part that was cut are not counted. When the last `session_start` is in no kept file, the counts start in the middle of the session.
- **One store for the whole screen.** Its question goes through the terminal of the project that asks. If that project stops or gives up, a project that waited for the same unlock asks its own question. A key that one project unlocked serves every project.
- When another process renames the log, up to half a second of lines can be missing on the screen. They are in the file.
- During a reconnect, `ssh` itself may write to the error output (a host key warning, a banner). That text can show on the full screen, on rows that do not change, until the window is resized or the screen comes back from stepping aside.
- A reconnect from the screen finds the session with signal 0 only. A process id that another program took over counts as live; the request then finds no control socket and says so.
- A Ctrl-C during a reconnect ends the wait of the screen with 1. The start goes on with the reconnect, as when `ksproxy reconnect` is killed.
- A Ctrl-C that you type while a long paste still streams in lets the rest of the paste be read as keys. This holds at the wait for Enter too.
- A paste that still streams in at the moment the screen steps aside, or a question starts, may be read in part as keys.
- When a paste never sends its end mark, the screen keeps ignoring what you type, also the Enter at the wait. A Ctrl-C typed alone ends such a paste.

</details>

## Trust and extra CA files

Each start trusts the extra CA files of its own project, as `ksproxy start` does. In the screen, one process runs all the projects.

> [!WARNING]
> Once a later project adds its CA files, every TLS connection of the process trusts them, also those of projects that started earlier. The line `[trust]` says so. The process still trusts them after that project stops, until the screen closes. If this matters to you, start such projects with `ksproxy start --project billing`, not in the screen. See [Trusting a proxy's CA](SERVICES.md#trusting-a-proxys-ca).

The bundle of the `psql` and `mysql` clients of each project holds only the system CAs and its own. A project without extra CA files says no `[trust]` line.
