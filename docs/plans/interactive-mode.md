# The interactive mode: design and plan

The plan for `ksproxy --interactive`, a full-screen view of the projects of this machine. It is based on the branch `interactive-mode`, which holds 0.15.0 and the log format (`--log-format`) that is not released yet.
This file is for the people and agents who build it. The last task removes it.

## Why

To see the projects, their configuration and their access log, and to act on them, takes a command of its own each time today (`list`, `status`, `log`, `doctor`, `reconnect`, `start`), for one project at a time, and nothing shows the log
of another terminal as it grows.

## Working rules

**State.** The table under [Tasks](#tasks) says which tasks are done. Work on the branch `interactive-mode`, one commit or more for each task, in the order of the table under [Tasks](#tasks). Push after each task, so that no work is lost. After each task, set its line in the table to `done` with the commit.

- **Where to push:** only to the branch that you work on. Never to `main`, no tag, no release, no change of the version, no force push, no merge.
- **Commits:** the author and the committer are those of the last commit of `main` (`git log -1 --format='%an <%ae>' origin/main`). No `Co-Authored-By` line, no "Generated with" line, no name of a tool or model, in commits and in pull requests.
- **Test first.** `npm test` passes on Node 24 and on Node 26 with 100% of lines, branches and functions. If it ends with "coverage file is empty" although every test passes, run it again: this is a known fault of the run. Run one suite at a time.
- **Never run the suite as root.** As root `test/start-inproc.test.js` hangs for ever and seven other tests fail, because they take away rights with `chmod`, which root ignores. Make a normal user once, copy the working tree into a fresh folder of its home that it owns, and run `npm test` there as that user, with a time limit of 15 minutes.
  - Give that user a clean environment (a login shell, `PATH` with only Node and the system folders): a proxy or a CA file of another user leaks into the tests, and a folder of `PATH` that the user cannot read fails `test/local-start.test.js`.
  - Where the first process of the machine does not reap orphans at once (some containers), a killed process stays a zombie, and six tests that check that a process is gone fail. Run the suite under a small child subreaper (`prctl(PR_SET_CHILD_SUBREAPER)`) that reaps them.
  - Before any change of this plan: 3,951 tests, 0 failures, 2 skipped, 100% coverage. On a machine without IPv6 two tests fail (`http doctor: an IPv6 host`, `a remote server over plain http to another host`) and three more are skipped; without an `ssh` client one more is skipped.
  - Node 26 was not at hand when this plan was built: the run on Node 26 is left to the owner.
- **Every test uses stand-ins,** as `docs/DEVELOPMENT.md` describes: the programs of `test/fixtures/`, servers on the loopback address, folders of `test/temp.js`. No test waits for a fixed time; it waits for a condition, with a deadline.
- **Every function, condition, refusal, limit and side effect is in a small Mermaid diagram** in `docs/LOGIC.md`, in the same commit as the code: at most 25 lines for each diagram, labels in double quotes without `;`, `#`, `<`, `>`, `|`, backticks and braces. `test/logic-docs.test.js` fails
  for a new file or function without it.
- **No new dependency. No new command. The one new flag is `--interactive`.** No import cycles in `src/`.
- **Nothing that an agent could run may widen access.** The statement of an agent is never changed. TLS is never required where it is optional today.
- **Made-up values only** in examples, tests, documents and messages: `shop`, `billing`, `bastion1`, `web1.example.com`, `192.0.2.x`.
- **Plain, simple English** in documents, messages and commits: short sentences, common words.
- **Do not open, search or edit `docs/SESSION-AND-LOG.md`.** Leave it out of patterns such as `docs/*.md`. The text that it needs goes into `docs/plans/interactive-mode-log-page.md`, and the owner adds it.
- **Models, where subagents can be used:** Sonnet for simple work, documents and test runs; Opus for the tasks that say so and for every review. A review is done by an agent that did not write the code.
- **When something in this plan is wrong or not clear,** write down what you found under [Open points](#open-points) and take the safer way. Stop and ask when the safer way would change what the user sees in section 1 or 3.

## Decisions

| Question | Decision |
| --- | --- |
| What it shows | Projects, configuration, access log |
| View or act | Both. The actions: start, stop, reconnect, doctor. Stop and reconnect ask first. |
| A project started in the screen, when the screen closes | It stops, after a question |
| How it opens | `ksproxy --interactive`: a flag, no command |
| A project of another terminal | Can be looked at and reconnected, not stopped: `Stop it with Ctrl-C in its terminal.` |
| What it never does | Change a rule or an inventory, set or forget a secret, make or revoke a token |
| Where it runs | Only in a real terminal |

**Why not stop another terminal in the first version:** it needs a new request on the control socket and a new way to end all projects of one `start` together, with the right exit code. It saves one Ctrl-C.

## 1. The screens

`ksproxy --interactive` opens it. The flag counts only as the first word, and nothing may follow it:

| Typed | Answer |
| --- | --- |
| `ksproxy --interactive` | opens; without a terminal, or with `TERM=dumb`: `--interactive needs a terminal`, exit code 1 |
| `ksproxy --interactive start`, or anything else after it | `--interactive takes nothing after it: run ksproxy --interactive`, exit code 2 |
| `ksproxy start --interactive`, `ksproxy --project shop --interactive` | the errors of today, exit code 2 |

```text
 ksproxy                                                     3 projects, 2 running
 PROJECT      STATE                   TARGETS           CALLS   LAST CALL
 billing      running here            3 up                 12   14:01:50
 default      running elsewhere       5 up, 1 down        132   14:02:11
 shop         stopped                 4

 enter targets   s start   x stop   l log   d doctor   ? help   q quit
```

| Screen | Shows | Keys of its own |
| --- | --- | --- |
| Projects | every inventory file and its session | `s` start, `x` stop, `d` doctor |
| Targets of a project | name, kind, state, where it leads, number of rules | `r` reconnect |
| One target | its settings, its `allow` and `block` rules, the warnings of `ksproxy check` | - |
| Log | the lines of `ksproxy log`, growing | `f` refused only, `/` search, `a` all projects, `space` hold |
| Help | all keys | - |

`enter` goes in, `esc` goes back, the arrows or `j` and `k` move, `l` opens the log, `q` quits. Under 60 columns or 10 rows the screen only says that the window is too small.

**A project whose inventory cannot be read** stands in the list with the error of `ksproxy list` in place of its targets.

**Settings of a target.** Only the fields of this list are shown with their value. Any other field that is set, also one of a later version, is shown as its name and `set`. A field that has its default is left out.

| Kind | Shown with value |
| --- | --- |
| every kind | `name`, `description`, `maxOutputKiB`, `fileRoots`, names of credential variables, the reviewer's name; a tunnel as its first server and the number of jumps (`tunnelRoute`) |
| `ssh` | `host`, number of `jumps` |
| `kubernetes` | `proxyPort`, `manifestRoots`, host and port of the address |
| `local` | `cwd`, `paths`, `programs`, `protect` |
| `postgres`, `mysql` | `host`, `port`, `database`, `user`, `readOnly`, `tls`, `caFile`, `client` |
| `sqlite` | `file`, `readOnly` |
| `mongodb` | `database`, `writes`, `joins` |
| `redis` | `host`, `port`, `db`, `tls` |
| `kafka` | `bootstrap`, `writes` |
| `http`, `elasticsearch`, `rabbitmq`, `mcp` with a URL | protocol, host and port of the URL, never its path or query |
| `command`, `mcp` with a command | the name of the program, never its words |

Task 5 compares this table with the key lists in the code of each kind and corrects the names; a name that is not found there is shown as `set`, never with a value.

So the plain `env` values and the words of an `mcp` target, the words of a `command` target and the commands under `secrets` are not on these screens. The rules are shown whole: the agent sees them too. The Log screen shows what `ksproxy log` shows, and that
holds the command of an `mcp` target in its `OPENING` line today.

**When the session runs with other rules than the file has,** the target says so: `The running session has other rules. Stop and start the project to use these.`

## 2. Where the data comes from

| Data | Source | How often |
| --- | --- | --- |
| Projects and targets | the inventory files; the folder and the time of each file are looked at | every 2 seconds |
| Does a session run | `session.json` is there, its process lives (signal 0, no program is started), and its control socket answers | every 2 seconds |
| State of a target | `session.json` gives the state at the last open. The lines `target_down`, `target_recovered`, `target_up`, `target_skipped` and `target_reconnect` after the last `session_start` change it, also when that line is in an older log file. After a `target_reconnect` the file counts again once it is newer. | as the lines come; a failure is found by the session within 30 seconds |
| Calls | counted from the last `session_start`, apart from the lines that are kept | as the lines come |
| Log | read once, then followed by `startFollower`, whose start is the size before the first read; the last 2,000 entries are kept | every 0.5 seconds |

- Words for a session: `running here`, `running elsewhere`, `running, takes no requests` (the process lives, the socket does not answer), `closing` (after a `CLOSING` line), `opening elsewhere` (an `OPENING` line and no `READY`), `stopped`. A start of a project
  that may be opening elsewhere asks first.
- `ksproxy status` runs `ps` and `ssh -O check` and waits for them. The screen does neither: it would stand still, and the sessions that run inside it would too.
- It is drawn when something changed, at most ten times a second, and only the rows that changed are written. Automatic wrapping is off, each row is placed by its number and cleared to its end.
- The log lines come from `makeLogPrinter`, so they look as in `ksproxy log`. Every cell of the other screens that is not the last in its row goes through `plainAscii`.
- Known limit: when another process renames the log, up to half a second of lines can be missing on the screen. They are in the file.

## 3. The actions

**The screen steps aside for everything that asks or talks:** the normal screen, the normal input, the same questions as today. Then `Press Enter to go back`.

- The wait for Enter holds up nobody: the start or the reconnect goes on at once, and a question that comes meanwhile takes the input first.
- A question of a session that runs inside the screen (a passphrase, a login at a reconnect) makes the screen step aside when the session takes the terminal (`exclusive`), not at the question itself: the address of a login is printed before it.
- Ctrl-C while the screen stands aside goes only to what runs there: the project that starts, the reconnect or doctor. It never means Quit.

**Start** runs `start()` inside the process of the screen, one for each project, and steps aside until `host.ready`, or until the start has failed.

- The hooks, as `startMany` gives them: `process`, `stop`, `ready`, `everyReady`, `terminal`, `terminalLabel`, `vault`, `allCredentials`, `several`, `logNames`, `extraCasApplied`, `extraCaFiles`, `extraCaResult`; and the stand-in process gets the five events and the errors of the streams.
- **Each start gets a thin terminal of its own** around the one real terminal: the same queue of questions, but its own `stop` and `stopped`. A session that stops ends the questions of its terminal for good (`start.js:905-911`), and with one shared terminal no
  other project could ask anything after that. The real one is stopped only when the screen closes.
- `everyReady` is asked anew each time: it ends when no start and no doctor runs aside, so that no reconnect joins their questions.
- What a session says and does not log (a login that was not remembered, the last lines of an `mcp` server, ways out) is kept, the last 200 lines for each project, and shown in the Log screen with a mark.

**Stop** asks, then uses the `host.stop` of that project. **Reconnect** asks, because it ends running calls, then uses the control socket as `ksproxy reconnect` does, also for a project of another terminal.

**Doctor** runs as its own program, `ksproxy doctor --project NAME`, on the normal screen. It makes its own terminal and store, and two readers on one input would mix their answers. The cost: the passphrase of the store is asked once more. It refuses a project that runs, as today.

**Quit** (`q` or Ctrl-C) with projects of its own: `This stops billing and shop. Quit? y/n`. A second Ctrl-C counts as yes. Without such projects it quits without a question. A closed terminal or a `kill` stops them without a question. The screen closes first; `CLOSING` and `CLOSED`
appear on the normal screen, and the exit codes are those of `ksproxy start`.

**The proxies of kubernetes** (`cluster.js:1328`) must not get a Ctrl-C that is meant for something else: they get a process group of their own, as tunnels and `mcp` servers have. The stop ends them as today.

**Extra CA files:** each start trusts those of its own project, as today. `src/trust.js` refuses a second set in one process; here it adds the new ones to those that are there. They then count for every project that runs in the screen, and the line `[trust]` says so.

**The listener** (`--listen`) is not part of it: a project that should answer over the network is started with `ksproxy start --listen`, and is then shown as `running elsewhere`.

## 4. Safety

- **No new power for an agent.** Nothing here widens access, and each action exists as a command or as Ctrl-C today. The mode is no tool of `ksproxy mcp`. The check for a terminal is no wall, since a program can make a terminal: `SECURITY.md` says what it
  says today, that the agent must not have a shell of the user who runs ksproxy.
- **All text is untrusted:** names, commands, reasons and `session.json` can hold what an agent wrote. No text can move the cursor, colour a cell or write over the next row (section 2).
- **The terminal always comes back:** the normal screen, the cursor, the wrapping, the paste mode and the normal input are restored at every end, also after an error, whose text is printed after that.

## Not included

- Stopping a project of another terminal, and a command `ksproxy stop`.
- Changing inventories, rules, secrets or tokens. `ksproxy check` for a command typed into the screen.
- A mouse, themes, settings of its own, a second column of windows.
- A project that runs on after the screen closes.

## What must not change

Every other command keeps each output, file and exit code byte for byte, but for the usage text (`test/golden/usage.txt`).

## Tasks

| # | Task | Files | Model | After | State |
| --- | --- | --- | --- | --- | --- |
| 1 | Move the reading helpers of the log and the sessions out of `cli.js` (`logRows`, `sessionEntries`, `lastCallSummary`, `selectionOf`, `lineSubjects`), nothing else | new `src/log-read.js`, `src/cli.js`, tests | Sonnet | - | done, 4c9f7c2 |
| 2 | Kubernetes proxies in their own process group; extra CA files in more than one step | `src/kinds/kubernetes/cluster.js`, `src/trust.js`, tests | Opus (ends of programs, trust) | - | done, 5a9e518..702041e |
| 3 | The terminal: keys, full screen, stepping aside, coming back, a terminal for each start | new `src/interactive/keys.js`, `screen.js`, `terminals.js`, tests | Opus (a mistake leaves the terminal broken) | - | done, 28a6be7..07561bd |
| 4 | The data | new `src/interactive/data.js`, tests | Opus (a wrong state misleads the user) | 1 | done, 2a95e47..9a80df2 |
| 5 | The screens, as pure functions from state to lines | new `src/interactive/views.js`, `fields.js`, `src/audit.js` and `src/log-format.js` (export `plainAscii` and the counting of places), tests | Opus (the list of fields decides what is shown) | 4 | done, 84ea548..dd4bb57 |
| 6 | The actions and the main loop, `ksproxy --interactive` | new `src/interactive/actions.js`, `index.js`, `src/cli.js`, tests | Opus (sessions, questions and the screen meet here) | 2, 3, 5 | done, 4e6d94c..97e407d |
| 7 | Documents | new `docs/INTERACTIVE.md`, `README.md`, `docs/PROJECTS.md`, `docs/RECONNECT.md`, `SECURITY.md`, the page list in `test/docs-contents.test.js`, `CHANGELOG.md`; `docs/plans/interactive-mode-log-page.md` | Sonnet | 6 | done, 95b30a2..eac45c1 |
| 8 | Diagram audit (Sonnet), whole-branch review (Opus), fixes, all checks; remove this file | - | - | 7 | open |

### Task 1: the reading helpers

They move as they are. No output changes, and no test changes but for its imports. `src/log-read.js` imports nothing from `src/cli.js`.

### Task 2: proxies and trust

**Tests first:** a Ctrl-C to the group of the screen leaves the proxy alive; a stop ends it, and so does a start that fails half way; a proxy that a killed start left is found by the next one, as today. Trust: a second set adds and keeps the first; a file that is
there already; a broken second file leaves the first set as it was; `start` and `startMany` as today.

### Task 3: the terminal

- `readKeys(text, state)`: keys from bytes, also when an arrow arrives in two pieces. A lone `esc` and the first byte of an arrow are the same, so 50 ms without a next byte make it `esc`. Unknown sequences are dropped whole. Paste mode is on while the
  screen is open, and pasted text does nothing.
- `makeScreen({ input, output, process })` with `open`, `draw(lines)`, `aside(fn)`, `close`. `aside` gives the result of `fn` at once and waits for Enter after it. An inner `aside` joins the outer one and has no Enter of its own. `close` may be called twice.
- `terminalFor(shared)`: a terminal for one start. Its own `stop` and `stopped` (a getter, since a copy would keep the old value); an open question ends at either stop. A Ctrl-C at a question goes to the project that asked.

**Tests first,** with the fake terminals of `test/select.test.js` and a small model that plays the written codes onto a grid: drawing, a new size, wide signs and signs of unsure width at the edge, an `aside` inside an `aside`, a question during the wait for Enter, an error in each
step, each signal; stop A, then B asks and gets its answer; start A again with a password. After every end the grid shows the normal screen, the cursor and the normal input, and no listener is left.

### Task 4: the data

`readProjects(env)`, `sessionView(env, project)`, `followLogs(projects, onEntry)`. Each gives data, never text, and none of them starts a program. The socket is asked without a block.

**Tests first:** no project; a broken inventory; a session that died and left its files; each word of section 2 for a session; a target that went down an hour ago and more than 2,000 entries back; a `session.json` with wrong types, wrong names and 10,000 targets; a log that is renamed while
it is followed; a session with other rules than the file; a project that starts elsewhere while the screen is open.

### Task 5: the screens

`view(state, { columns, rows, color })` gives exactly `rows` lines, each at most `columns` places wide. `reduce(state, key)` gives the next state and at most one action.

**Tests first:** each screen at 60, 80 and 160 columns; more rows than fit; names, commands and reasons with control codes, wide signs, combining marks and spaces; the list of fields, with a target of each kind that has every field set to a marker that must not appear; without colour.

### Task 6: the actions and the main loop

**Tests first:** the life of a project (start, ready, call, stop, start again); a start that asks a password, and one that fails; two projects that ask at once; a login during a reconnect; Ctrl-C during doctor leaves another project's cluster up; quit with and without projects, the second Ctrl-C, a closed
terminal; an error in the screen stops every project cleanly; extra CA files in two projects; each row of the table in section 1; a call is answered while the screen draws.

### Task 8: checks

1. Every function and condition of the branch is in `docs/LOGIC.md`, and every diagram is true.
2. A fresh review of the whole branch against this plan. It also tries to break the screen with texts of an agent, to leave the terminal broken, to lose a question, and to stop a project that it should not stop.
3. The fixes, and a second look at them.
4. `npm test` on Node 24 and Node 26.
5. The screen in a real pseudo terminal (`script`, or a small program outside the repository) at 60, 80 and 160 columns, with made-up projects and the stand-ins of `test/fixtures/`: coming back after `q`, after Ctrl-C, after `kill` and after an error; a change of the window size.
6. This file is removed, and a closing message says what is done, what is not, and what the owner should try.

**Left to the owner,** since it needs a Mac and real servers: the suite on macOS, the screen in Terminal, iTerm2 and VS Code, a start with a hidden question, and `scripts/e2e.sh`. The merge and the release are decisions of the owner.

## Open points

- **Task 2, proxies:** `kubectl proxy` now runs with `setsid`, so it and the credential plugins of its kubeconfig have no controlling terminal. Its input was `/dev/null` already, so only a plugin that opens `/dev/tty` itself would see a change. Not tried with a real plugin.
- **Task 2, proxies:** the clean-up of a proxy that a killed run left, and the SIGKILL after the close limit, still signal the proxy's pid alone, not its group: only that pid is checked by its start time and program. A plugin that such a proxy left would not be stopped by the next start.
- **Task 2, proxies:** a stop of `start` now ends a proxy that is still starting at once, as a Ctrl-C did before. A stop that is not a Ctrl-C (SIGTERM to ksproxy alone, a stop of another project of `startMany`, a closed output) that comes during the wait for the proxy's port now prints `SKIPPED kubectl proxy did not start; see kube-NAME.log`; before, the proxy came up and was closed without a line. Left so, since the proxy then never runs on after the stop.
- **Task 2, trust:** in the screen, once a later project adds its CA files, every TLS connection of the process trusts them, also those of projects that started earlier. A project without extra CA files says no `[trust]` line. The bundle of psql and mysql of each project holds only the system CAs and its own, as a start of that project alone. Task 7 says this once in `docs/INTERACTIVE.md`.
- **Task 3, paste:** a paste ends at its end mark. A chunk that is only a Ctrl-C ends a paste whose end mark never came, so that `q` and Ctrl-C work again; a Ctrl-C typed while a long paste still streams in lets the rest of the paste be read as keys.
- **Task 3, the wait for Enter:** it reads in raw mode: Enter goes back, Ctrl-C goes to what runs aside, other keys do nothing. An Enter typed early ends the wait at once, and an Enter typed as a question arrives answers that question.
- **Task 3, colours:** the screen lets only the reset and the three colours of the log (red, green, yellow) through and drops any other code. The views clean every text of an agent before it goes into a line; the screen is the last net.
- **Task 4, opening elsewhere:** the plan says "an `OPENING` line and no `READY`". A start that ended because every target was SKIPPED writes neither `READY` nor `CLOSING`, so the screen reads such a start as `stopped`, unless the project has a tunnelled target that the start has not reached yet (it may still wait for the first server of the tunnel). Every word that is still wrong after a `kill -9` errs on the safe side (`opening elsewhere` or `closing`), which costs at most one more question before a start. A reused pid reads as `running, takes no requests`, since the screen runs no `ps`.
- **Task 4, logs:** at most the last 8 MiB of a log file are read; calls in a part that was cut are not counted. When the last `session_start` was pruned from every kept file, the counts start in the middle of the session.
- **Task 5, texts:** the screens say some texts that the plan does not give: `The inventory file of this project is no longer there.`, `This target is no longer in the inventory file.`, `This target runs in the session, and the inventory file no longer has it.`, `The inventory file is not valid: ERROR`, `No inventory file yet. Run ksproxy init to make one.`, `No log lines yet.`, `No lines match.`, and `The window is too small. Make it at least 60 columns wide and 10 rows high.`
- **Task 5, columns:** the STATE column is 26 places wide, the length of `running, takes no requests`, so the real screen is a little wider than the example in section 1. At 60 columns `CALLS` and `LAST CALL` are left out and `d doctor` drops from the line of keys; the last two keys always stay.
- **Task 5, log:** the search reads the whole printed line without colour, upper and lower case alike. Scrolling the log back holds it, and new lines wait; `end` goes to the end of what is held, `space` follows again. A said line starts with `* ` and is never coloured; `f` shows refused calls only, so it hides said lines too. Targets that only the running session has come after those of the file, with `-` for the counts of rules.
- **Task 5, rows of a file that is not valid:** such a row is known by its kind, its name and its place in the file. When an entry is put in before two entries with the same name while that screen is open, the screen can show the other of the two; it shows only names and `set`, so nothing wrong is said.
- **Task 5, stop:** `x` on a project that another terminal runs gives the stop action as on any project; the main loop of Task 6 answers it with `Stop it with Ctrl-C in its terminal.` and sends nothing.
- **Task 6, texts:** the questions and answers that the plan does not give: `Stop NAME? y/n`; `Reconnect TARGET of NAME? This ends its running calls. y/n`; `NAME may be opening in another terminal. Start it here too? y/n`; `NAME runs here already.` (`s` on a project of the screen); `NAME is not running.` (`x` on a stopped project); `cannot run ksproxy doctor: REASON`. The quit question names the projects in order, with `default` for the default project. `y` or `Y` is yes, any other key is no; Ctrl-C is yes only at the quit question.
- **Task 6, CLOSING:** the reason is `stopped on the screen` for `x`, `quit` or `Ctrl-C` for the quit, and `error: MESSAGE` for an error of the screen. SIGTERM, SIGHUP and the end of the input reach each start as that signal, without a question. The quit question leaves out a project that `x` is stopping; when no other runs, `q` quits at once.
- **Task 6, exit code:** a start that failed or ended before the quit does not count; one that runs at the quit and ends with a code that is not 0 gives 1, and so does an error of the screen.
- **Task 6, doctor:** it runs as `node --disable-sigusr1 bin/ksproxy.js doctor [--project NAME]` on the normal screen, as the other programs of ksproxy do; a Ctrl-C aside goes to doctor only, and no reconnect joins while it runs.
- **Task 6, reconnect:** a Ctrl-C during a reconnect ends its wait with 1 and closes its connection to the start; the start goes on with the reconnect, as when `ksproxy reconnect` is killed. The screen finds the session with signal 0 alone, never `ps`: a pid that another process took since counts as live, and the request then finds no control socket and says so. `ksproxy reconnect` itself is unchanged.
- **Task 6, lines while aside:** while the screen stands aside for one project, only that project's lines show; the lines of the others wait as on the full screen: a line of a start is kept for the Log screen, a log line is in the log file. They are not shown later on the normal screen.
- **Task 6, ssh:** an `ssh -M` that a reconnect opens shares the error output of the process, so what ssh itself writes there (a host key warning, a banner) can reach the full screen. It stays on the rows that do not change until the window is resized or the screen comes back from stepping aside. Catching it would change `ksproxy start` for everyone. Not tried with a real ssh: a recent OpenSSH may close that output once the master runs in the background, so it may only happen during the reconnect itself.
- **Task 6, the store:** one store for the screen. Its question goes through the terminal of the start that asks, and a Ctrl-C there reaches only that start. When that start stops or gives up, a start that waited for the same unlock asks its own question. A key that one start unlocked serves every start.
- **Task 6, names:** `logNames` is not given, so each start lines up the names of its own targets. The picker has no project label; the lines around it carry `[NAME]`.
- **Task 7, documents:** where the plan and the code differ, the documents follow the code (the STATE column, the order of the names in the quit question, the texts of the Open points above). The plan's Decisions say that the screen sets no secret; it has no action that does, but a start in it remembers a typed value, as `ksproxy start` does, and the documents say so. `docs/plans/interactive-mode-log-page.md` stays when this file is removed, until the owner adds its text to `docs/SESSION-AND-LOG.md`.
- **Task 7, CHANGELOG:** it has a line for the change of Task 2 to `ksproxy start` (`kubectl proxy` in a session of its own, and the `SKIPPED` line). Only a Ctrl-C during the wait for the port is tested for that line; a stop that is not a Ctrl-C takes the same path.
