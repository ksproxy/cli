# 3. The web page: `ksproxy start --web`

Read `HANDOFF-CLOUD.md` first; its sections 3 and 4 bind here. Branch `web-page`, from the branch of item 2 (or from `origin/main` when it is merged). No code exists yet.

**Goal:** the owner sees in his browser what runs: the projects, the targets, the log as it grows, the secrets by name, and the text to connect an agent. The page only shows and copies; it has no button that acts.

This plan was checked against 0.17.0 on 2026-12-16 by reading, and corrected. Nothing of it was run.

**Ask the owner first** (only task 0 waits for it): a web answer with code 404 reads `exit 1` in the log today. May `ksproxy log` and the terminal of `start` show the code itself, `404`, as the page does? Proposal: yes. The agent's answer does not change.

**Models:** Sonnet for tasks 0, 1, 4, 5, 6 and 7, whose rules and tests are written out here. Opus for task 2 (the page must never hold up, end or outlive `start`), for task 3 (it decides what may leave the process), and for the reviews.

## What the owner decided

- `ksproxy start --web`, beside every other option of `start`. The one new flag; no new command.
- A process of its own, begun and ended by `start`, and very light. Nothing in the way of a call touches it.
- The log is live, with search, filter and pause, each with an icon. All log tables have one style.
- The table stands still: a fixed size, also when more records come, and nothing flashes.
- As few words as possible. "What I would like to see are the features, not the text."
- The words are those of the CLI. The status is the exit code or status code itself.
- **No connection of a target on the page:** no host, port, address, URL, user, database, folder, file, program, tunnel or jump. Its description stands there instead.
- Secrets can be found with the search. The header holds the name and the menu, nothing else.

**Chosen in this plan; tell him once, in your first report:** the rows of the settings have the names of the inventory (`readOnly`, `maxOutputKiB`); the reviewer is not shown; a project has the six words of the CLI; ports of a separate `ksproxy portforward` show only through their log lines; the table Network has no column for denied calls, since nothing counts them.

## The design

`web-page-design/` beside the plans holds five screens as `.dc.html` files with made-up values, and a picture of each. The `.html` files need a web server:

```bash
cd web-page-design && python3 -m http.server 8000 --bind 127.0.0.1
```

`support.js` there only shows the files; it is no code for ksproxy. Build the page new, as section "The page" says.

| File | Screen |
| --- | --- |
| `Main` | Overview |
| `Connections` | Targets |
| `Log` | Logs |
| `Secrets` | Secrets |
| `Connect` | Agents |

**The design gives the form. These parts of it are older than the owner's rule and are not built:** on Targets the row of boxes `agents > ksproxy > ... > host`, and the rows `Login`, `Time limit` (but for `mcp`), `Reviewer`, `To` and `Through`; on Overview the column `Through` of the port forwards; on Agents the programs Codex and Cursor, and the column `Denied`. Where the boxes were, the description of the target stands.

## What he sees

```text
$ ksproxy start --all-projects --all --web
Web page: http://127.0.0.1:52144/#k=4fa9...   (only on this machine, ends with this start)
KIND   STATUS   NAME   DESCRIPTION   ALLOWED
```

| Typed | Answer |
| --- | --- |
| `ksproxy start ... --web` | the line above on standard error, before the picker and the first question |
| standard error is no terminal (a service, output into a file) | `--web needs a terminal`, exit code 1: the address would stand in a file |
| `--web=anything`; `--web` with `doctor` or `portforward` | the error of an unknown option, exit code 2 |
| the page cannot start, or says nothing for 5 s | `WARN the web page could not start: REASON`, and `start` goes on |
| the page ends by itself | `WARN the web page has ended`, and `start` goes on; it is not started again. Not shown once a stop was asked. |

| Screen | Shows |
| --- | --- |
| Overview | what needs him (down, skipped, a missing secret, a token that ends soon), a lane for each target with its calls of the last 10 minutes, the logs, the projects, the port forwards, the listener with its clients when there is one |
| Targets | one target: name, kind, state, since when, description; its settings; calls for each hour; each rule with the calls it allowed or denied; its logs; the names of its secrets. Port forwards are a group of their own in the list. |
| Logs | calls for each minute, the table, search, filters, pause, one whole record on a click |
| Secrets | names, which target uses which, source, date, state |
| Agents | program, machine and project to choose, the text to copy, how to check it, agents over the network |

**Settings** are exactly what `fieldsOf(item)` gives, and rules exactly what `rulesOf(item)` gives (`src/interactive/fields.js`), both unchanged. A field that they do not give is not sent in any form, not even its name.

**Reasons stand only in Logs.** Overview and Targets show the word of the state and its time, since a reason can name a host. The warnings of `ksproxy check` are not on the page. For a missing secret the page takes the name out of a text that is exactly `NAME is not set` or `review is off: NAME is not set`.

**Port forwards:** name, description, on this machine (`127.0.0.1:PORT`), state. When such a port carries the warning of `ownerWarning` (`src/owner-ports.js`), the page shows `Open to every program on this machine`. An entry without `localPort` has no state of its own and is not in the list; a target names it in its setting `portforward`.

**Agents, top to bottom:**

1. Program, Machine, Projects: three controls of joined segments; on a phone they wrap. Programs are those that `ksproxy mcp-template` knows: Claude Code and JSON.
2. The command in a dark block with a copy button, as high as its text.
3. One row: `File`, `Folder` and the warnings on the left; `Check` and `Full paths` on the right. The result of `Check` (`list_targets`, then `LIST 14:02:17`) has a place of its own beside the button, so nothing moves.
4. The table Network: address, program, state, last call, calls, projects. Wrong tokens are the state `wrong token`, with their number in the tooltip. A project without `--listen`: `default not listening`.

The texts come from `claudeCommand` and `mcpConfig` (`src/agent-md.js`). The command for another machine is made in `src/start-many.js` today; move it into a function that both use. The page never has the token, so it shows `TOKEN`.

### The one log table

On Overview, Logs and the screen of a target (there without kind and name). It is the line of `ksproxy log`, column for column.

| Column | Content |
| --- | --- |
| Time | `14:02:06`, local time |
| Kind | `ssh`, `kube`, `pg`, `fwd`; `--` for a line of no target |
| Name | `billing/cache` |
| Status | every status word of `src/audit.js`: `ok`, `exit 127`, `DENIED`, `TIMEOUT`, `ERROR`, `STARTED`, `OPENING`, `REOPEN`, `UP`, `DOWN`, `SKIPPED`, `WARN`, `REVIEW`, `READY`, `LIST`, `OPEN`, `CLOSING`, `CLOSED`; for web requests the code of the answer, `200` or `404` |
| Duration | `0.3s`, `1m02s`; empty for a denied call |
| Command | one line, with the reason of a refusal behind it as in the terminal: `reboot  [not on allowlist]`. Cut with `…`; the whole text on a click. |

- The cells come from `logFields(entry, { project, several: true, verbose: false })`, so terminal and page can never differ. Rule and sizes stand in the detail.
- **Every entry goes through `bare` first:** in the stream, in older lines, in one record and before the search. `bare` (`src/interactive/views.js`) takes the text out of an `OPENING` line, since that text holds host and route. Move it to `src/log-read.js`; both screens use it. `ksproxy log` and the file keep the whole line.
- An entry for which `logFields` gives `null` (such as `forward_connection`, one for each connection of a port) is no line: not kept, not counted, not among older lines.
- One font for all cells, one height, never two lines. Only Status has a colour, as `statusColor` gives it; a word without a colour there has the colour of the text.
- One function of `views.js`, used three times; a test compares the three. Another takes the entries of the golden test (`logEntries()` in `test/golden.test.js`, moved to a helper file), makes the cells and compares each with `logFields`. Add entries of the three port events. The golden file itself holds padded and cut lines, so cells cannot be compared with it.

**It stands still:**

- The box has a fixed height and fixed column widths, with no record, with three and with 2,000. More records scroll inside it, below a header row that stays.
- No animation, no highlight of new rows. A row that stays is the same node and is not touched.
- New records come in together, at most once every 2 seconds. While he has scrolled down, or the pointer or the focus is in the table, they wait and are counted on the button: `Resume, 12`.
- Nothing around it moves: the button has a fixed width, numbers have fixed places, a chart changes its scale only in steps (5, 10, 20, 50).

**Pause** holds the table still and counts. **Search** is the same field on Targets, Logs and Secrets; the key `/` goes to it. It is a search for plain text. Secrets are found by name, target, project and source, never by value, since no value reaches the page. `Clear` empties the search and the filters. Filters have the names of the columns (Project, Name, Status).

### The words

`views.js` takes them from one list, `src/web/page/words.js`. A test looks for every word of the last column in the five screens.

| Thing | Word | Never |
| --- | --- | --- |
| the menu, and the title of each screen | Overview, Targets, Logs, Secrets, Agents | Connections, Log, Connect an agent |
| the lines of the log, wherever they stand | Logs | Live log, Records, entries |
| what the inventory opens | target; in a table the column `Name`, as `PROJECT/TARGET` | connection, server |
| what an agent runs | call; the column `Command` holds its text | request |
| a call that was let through, and one that was not | allowed, denied (charts, counts); as a status `DENIED` | ran, refused, stopped, blocked |
| how long a call took | Duration | Took |
| a project | the words of `WORDS` in `src/interactive/data.js` (`running here`, `running elsewhere`, `stopped` and so on) | up, live |
| rules | `allow`, `block`, `built-in`, `reviewer` | fixed |
| state of a secret | set, missing, not used | fine, remembered |
| where a secret comes from | Source: variable, command, store, question | Comes from |
| who uses a secret | Used by | Goes to |
| what one can do with a secret | Set, Reconnect, Forget (commands to copy) | Remove, Remember |
| charts | Calls per minute; Calls per hour; Calls, last 10 minutes | |
| the choices on Agents | Program, Machine, Projects | Pick, Runs on, Sees |
| buttons | Copy, Copy JSON, Pause, Resume, Older, Clear | |
| nothing to show | No logs, No secrets | No line matches |

**The limit:** at most 40 words of its own on each screen, data not counted, and no sentence. Only a warning of a danger may be longer, at most 8 words: `Open to every program on this machine`, `Not encrypted`, `Token needed`. A test counts them. Titles and labels begin with a capital, values do not. A heading that is a link has no underline.

## How it works

```mermaid
flowchart LR
  A[agent] --> M[ksproxy mcp] --> S[start: calls, secrets, tunnels]
  S -->|writes| L[(log, session.json)]
  S -.->|project, secret names, stopping| W[page process]
  L -->|reads| W
  W -->|live stream| B[browser]
```

### `start` does not notice the page

- A call never waits for it. The page reads the files that `start` and `ksproxy mcp` write anyway.
- `start` sends it few and small lines on its standard input and waits for no answer. When more than 64 KiB wait there, `start` ends the page.
- **An error of the page is never an error of `start`.** `start` treats every error that nobody hears as fatal, and a page that dies while `start` writes gives one (`EPIPE`, seen in 1 of 20 tries). So the child, its standard input and its standard output each get an `error` listener before anything else, and `os.setPriority` stands in a `try`.
- **`start` ends the page with `SIGKILL` and never waits for it:** at the end, when the pipe is full, and after 5 s without an address. A page that is stopped or busy does not see a closed pipe, and `start` would then hang; tried. The page has nothing to save. Child and pipes are `unref`'d.
- When `start` itself dies, also by `kill -9`, its end of the pipe closes and the page ends by itself. Only a page that stands still at that moment (`SIGSTOP`) outlives it; it holds no secret. One sentence in `SECURITY.md`.
- It has a process group of its own (`detached: true`), so that Ctrl-C does not end it first and print a false warning.
- A lower priority (`os.setPriority(pid, 10)`) and its own limit of memory (`--max-old-space-size=64`). Its standard error is ignored: Node would print stack and paths there.

**The moment:** after the arguments and the inventory are accepted, before the picker. In `start` for one project after `trustCas` and the cleaning, before `chooseTargets`; in `startMany` between its checks and `chooseAll`. `startMany` calls `start` for each project, so it passes the open page on and only one of the two opens it. After that moment `start` ends early in several places (nothing chosen, a failed check, nothing could be opened): **one `finally` around all of it ends the page.** `start` waits here for the address, normally 0.1 to 0.2 s, at most 5 s. It is the only place where it waits for the page. In `startMany` the handlers for Ctrl-C are set later: there Ctrl-C ends the process at once, and the page ends by its closed pipe.

### Light

- Measured on a Mac with Node 24: a Node process with a web server takes 64 MB, with the reader of the inventories 75 MB, and 0.1 s of processor time to begin.
- **Without an open browser tab it reads nothing.** The log is followed (every 0.5 s) and the sessions are looked at (every 2 s) while at least one tab is open.
- It holds the last 2,000 lines or 8 MB for **all** projects, whichever is less, and one count for each target, hour and rule. One entry can hold 27,000 characters, and an agent chooses how long its commands are. A long command is cut in the table; a click reads the whole record from the file.
- It reads a log in pieces of 64 KiB, line by line. `readAuditEntries` reads whole files.
- At most 4 tabs; a fifth gets `too many tabs`. The first picture goes out in pieces, each after `drain`. Only a tab that takes nothing for 30 s is cut.
- No new package, no build step: plain files in `src/web/page/`. Nothing is loaded from the internet.

### The process may do little

It runs with Node's permission switch. Reading outside the named folders, writing and starting a program fail with `ERR_ACCESS_DENIED`; signal 0, the control socket and listening on 127.0.0.1 work (tried on a Mac with Node 24 and 26; **try it on Linux first**).

| It may read | Given as |
| --- | --- |
| the code | `src/*` and `package.json` of ksproxy, by their real path |
| inventories | `inventory.json` and `projects/*` only, not the whole folder |
| sessions and logs | `session/*`, `logs/*`, `p/*` |
| the listener | `listen/*` |

- **Each folder as `DIR/*`.** A folder that does not exist yet when the page starts stays unreadable when it is given as `DIR`.
- **Never the folder of the store.** When the folders are set so that it lies inside one of the above, the page does not start and says why.
- **Links:** `start` follows a linked inventory file. The page does the same; when the read is refused, the project is shown with `cannot read the inventory`.
- **Node 26 also needs `--allow-net`,** which Node 24 refuses. A pure function gets the set of allowed flags as its argument, so that both ways are covered on one version of Node.
- **There is no way without the switch:** when Node does not take it, the page does not start (the `WARN` line).
- Its environment holds only `HOME`, `KSPROXY_CONFIG_DIR`, `XDG_CONFIG_HOME`, `KSPROXY_STATE_DIR` and `TZ` (the time of a line is local time). The test leaves out `NODE_V8_COVERAGE` and, on macOS, `__CF_USER_TEXT_ENCODING`, which a child gets by itself.

### Between `start` and the page

One JSON object for each line.

| Way | Line | When |
| --- | --- | --- |
| page to start | `{"ready": {"port": 52144, "key": "..."}}` | once |
| start to page | `{"project": "shop"}` | for each project that really starts, before its first target |
| start to page | `{"secrets": {"project": "shop", "items": [{"name": "SHOP_DB_PASSWORD", "source": "store", "since": "2026-12-01"}]}}` | after the open and after each reconnect |
| start to page | `{"remembered": [{"name": "OLD_API_TOKEN", "since": "2026-10-03"}]}` or `{"remembered": null}` | once, after the last project, since there is one store. `null` while it is locked: **the page never causes a question.** |
| start to page | `{"stopping": true}` | at the first Ctrl-C |

- `source` has the words of the code: `env`, `command`, `store`, `typed`. `words.js` turns them into variable, command, store, question.
- **Only names from `env` go on the pipe.** `kind.secrets(target)` also gives `files`, which are paths on this machine: a secret from a file is not listed. Names in `users` hold a user name, not a password.

### Between page and browser

| Address | Key needed | Gives |
| --- | --- | --- |
| `/`, `/style.css`, `/app.js` and the other files of a fixed list | no | the empty page, no data |
| `/api/stream` | yes | one answer that stays open: a whole picture first, then changes, one JSON object for each line |
| `/api/log?project=&at=` | yes | the 200 lines before that place |
| `/api/record?project=&at=` | yes | one whole record |
| anything else | - | 404; another method than GET: 405 |

A place is `device:inode:offset`, not a file name: the log is renamed at 5 MiB, and a name with an offset would then mean another line. The page looks the place up among the log files that it sees now, and answers 404 when the file is gone. `project` must be a name of the page's own list.

## Where each thing comes from

**Much is built already.** Use it, do not build it again:

| What | Where | What it lacks for the page |
| --- | --- | --- |
| projects, targets, ports, the error of a file | `readProjects(env, last)`, `src/interactive/data.js` | - |
| the word of a project, start, states, `otherRules`, last call | `sessionView(env, project, { here, last, waitMs })`, the same file | it asks the control socket of a project of another terminal at every call. That socket takes 8 connections, and agents need them: an option that gives the last answer while `session.json` did not change |
| the last entries and new ones | `followLogs(projects, onEntry)`, the same file | it keeps 2,000 entries for **each** project, reads up to 8 MiB at once, and an entry has no place in the file |
| what a line is about | `isCall`, `logRows`, `sessionEntries`, `lastCallSummary`, `selectionOf`, `lineSubjects`, `src/log-read.js` | - |
| a log file that grows | `startFollower`, `src/start.js` | a follower in another process loses the end of a file that was renamed. Read the rest of the renamed file first, then the new one. The page never renames: it passes no `maxBytes`. Move it to a file of its own, so that the page does not load all of `start`. |

New are only: the counts for each hour, minute and rule; older lines; one record; what may be sent; the secrets.

| Shown | Source |
| --- | --- |
| projects, settings, rules | the inventory files, through `loadInventory` and `readProjects`. Both forms of the file are valid (`"targets"`, or the kinds at the top level): never read `raw[kind]`; for a file that is not valid use `rawItems`. |
| runs or not | this `start`'s own projects: known, through `here`. Others: `session.json` and signal 0. Never `isLive`, `status` or `kind.state`: they start `ps` or `ssh`. |
| state of a target | the lines of `LINE_STATES` in `data.js`: `target_up`, `target_recovered`, `target_down`, `target_skipped`, `target_reconnect`, joined with `session.json` by `stateOf`. **`target_warn` changes no state:** it is written before, after and beside an open. Before there is a `session.json`, the targets of a project that opens come from the log. |
| a target with other rules than the file | `otherRules`: show it, as the interactive screen does |
| state of a port forward | `session.forwards`: name, description, state. Names of ports and of targets may be the same: the key is the kind label with the name. |
| calls, time, size, which rule | the lines `call` of the log. An allowed call has `rule`. A denied one has only `reason` and `short`: with `short` `blocked`, read `block[N]` out of `reason` (N counts in the rules of the session; with `otherRules` show `block` alone). Every other denied call is `built-in`, or `reviewer`. |
| a call that runs now | `call_start` without its `call` |
| `OPEN` and `CLOSED` lines | a separate `ksproxy portforward` writes them, also when no `start` runs. They change no state of a project. |
| listener, clients, token dates | `listen.json`, `token.json` (never its digest). `readListener` gets a second argument `live`, and the page passes one that uses signal 0. |
| source and date of a secret | only `start` knows them, so only for its own projects; for a project of another terminal: `not known here` |
| a missing secret | `target_skipped` with `NAME is not set`; for the key of a reviewer `target_warn` with `review is off: NAME is not set` |

Also: a target line may stand **before** `session_start` (`target_skipped` does), so the page reads back to the `session_start` of this session and on to the end of the session before it. A session can run with no target at all, only with ports. An agent chooses the target name of a refused call, so only known names are counted; all others are one line, `unknown name`.

**Not possible, so not on the page:** agents on this machine that are connected now, results of `doctor`, the certificate of `--listen`, the end date of a CA file, ports of a separate `ksproxy portforward` but for their log lines. An agent on this machine has no name in the log: `an agent on this machine`.

## Safety

**Who can open it.** The server listens on `127.0.0.1` only, on a free port. The data needs the key: 32 random bytes in hex, new for each start, compared as the token of the listener is (`sameDigest`; `digestOf` gets exported for it). It stands after `#` in the address, so the browser never sends it as part of an address. The page takes it out of the address bar at once, keeps it for this tab only, and sends it in the `Authorization` header. **No cookie:** a cookie of `127.0.0.1` goes to every other port of this machine too.

**Where the key can be seen:** in the terminal; in the history of the browser, which stores the address as it was opened; on Linux for a moment in the list of processes, when a click runs `xdg-open ADDRESS`. A program that may read the owner's terminal sees it too. The key dies with the start. `SECURITY.md` says all of this.

**Other web pages.** The `Host` header must be `127.0.0.1:PORT` or `localhost:PORT`, an `Origin` header must be the page's own, else 403. Without cookies another page has nothing it could send along.

**Text of an agent is only text.** A command, a name or a reason in the log can hold HTML. The page makes every node with `createElement`, `createElementNS` for icons and charts, and `textContent`; `innerHTML` and its like do not occur, a test looks for them. Sizes of bars are set with `el.style.x = ...` or as attributes of SVG: `setAttribute('style', ...)` is blocked by these headers, the second lock:

`default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'; require-trusted-types-for 'script'; trusted-types 'none'`, with `nosniff`, `no-referrer`, `no-store` and `Cross-Origin-Resource-Policy: same-origin`.

**What may leave the process:** what `fieldsOf` and `rulesOf` give, names and states, descriptions, log entries after `bare`, and the names, sources and dates of secrets. The record of `session.json`, the raw entry of the inventory, the checked target and `extraCaFiles` never leave it. Some log lines (`WARN`, `SKIPPED`, `DOWN`) can still name a host or a file, as on the Log screen of `--interactive`; that is accepted for Logs, and only there.

**An agent with the owner's shell** can read the log files anyway. Nothing on the page widens access, and it cannot change anything.

## Not included

Buttons that act (reconnect, stop); a page without a `start`; a page for other machines; `--web` for `ksproxy --interactive` (it starts projects inside its own process and takes no options; the documents say so); a login of its own, themes, a fixed port; opening the browser by itself; notes to phones; a history over many weeks; export.

## Tasks

Without `--web` every output, file and exit code stays byte for byte, but for the usage text and task 0. Each task writes its own part of `docs/LOGIC.md`: `test/logic-docs.test.js` wants a section for every `.js` under `src`, also under `src/web/page`, with a diagram of at most 25 lines. So no two tasks run in one worktree at once.

| # | Task | Files | Model | After |
| --- | --- | --- | --- | --- |
| 0 | The code of a web answer in the log | `src/kinds/engines/http.js`, `src/tools.js`, `src/audit.js`, `docs/kinds/http.md`, golden texts, tests | Sonnet | the owner's yes |
| 1 | The server: routes, checks, headers, stream | new `src/web/server.js`, `src/token.js` (export), tests | Sonnet | - |
| 2 | The process: start, limits, pipe, end | new `src/web/process.js`, `src/web/page-process.js`, `src/web/main.js`, tests | Opus | 1 |
| 3 | The state: reading, counts and what may be sent | new `src/web/state.js`; `src/interactive/data.js`, `src/log-read.js` (`bare`), `src/listen-status.js`, the follower, tests | Opus | 2 |
| 4 | The page, from the design | new `src/web/page/` (`index.html`, `style.css`, `app.js`, `views.js`, `words.js`, `dom.js`), tests | Sonnet | 3 |
| 5 | `--web` in `start`, one project and many | `src/cli.js`, `src/start.js`, `src/start-many.js`, `src/portforward-cli.js` (its list of refused options), `test/golden/usage.txt`, tests | Sonnet | 2 |
| 6 | Names, source and date of secrets | `src/secret-sources.js`, `src/vault-access.js`, `src/start.js`, `test/reconnect-secrets.test.js`, tests | Sonnet | 5 |
| 7 | Documents | new `docs/WEB-PAGE.md` (also in `PAGES` of `test/docs-contents.test.js`), `README.md`, the site, `docs/PROJECTS.md`, `docs/INTERACTIVE.md`, `docs/NETWORK-ACCESS.md`, `SECURITY.md`, `CHANGELOG.md` | Sonnet | 6 |
| 8 | Diagram audit (Sonnet), review of the whole branch (Opus), fixes, checks by hand | - | - | 7 |

**Task 0.** The log entry gets `httpStatus`, a whole number from 100 to 599, checked again where it is shown. `http`, `elasticsearch` and `rabbitmq` give it, also for a 3xx answer, which ends earlier in `http.js`. `callStatus` shows it in place of `ok` or `exit 1`, only when the exit code agrees (2xx with 0, others with 1), since an answer that was cut off has exit code 1. `TIMEOUT` stays before it. No answer at all stays `exit 1`. `statusColor`: 2xx green, every other code yellow. **The answer that the agent gets stays as it is.** The fields of the log are described in the one document that you may not open: put the wanted text into your report.

**Task 1.** `startPage({ key, files, state, limits })` gives `{ port, close, tabs }`. Tests first, over a real loopback socket: each row of the address table; no key, a wrong one, one of another length; wrong `Host` (also `evil.example:PORT`), `Origin` of another port; `POST`; `/../src/cli.js`, `/%2e%2e/`, a doubled slash; a `project` or place that is not in the list; every header on every answer, also on 404; five tabs; a first picture of 3 MB reaches a slow tab whole; a tab that takes nothing; a tab that goes away (no timer is left); close with open tabs.

**Task 2.** `openPage({ env, spawn, onLine, kill })` gives `{ address, send(line), close }` and never throws into `start`. The program is `process.execPath` with `--disable-sigusr1`, the memory limit and the permission flags, then `src/web/main.js`. That file holds one call, `runPage(process)` of `page-process.js`, which is tested inside the test process: a child that may not write files cannot report its coverage. Tests first: ready, then the address; no ready within the time; `spawn` that fails; a process that ends at once; the page dies while `start` writes 1,000 lines (`start` lives, 50 runs); `setPriority` throws; the pipe is full; the page under `SIGSTOP`, and `start` still ends in its usual time; `start` killed with `kill -9` (the page is gone within a second); Ctrl-C to the whole group (no `WARN`); Ctrl-C during the wait; the environment; inside the process a read of the store's folder, a write and a start of a program fail; none of the folders exists when the page starts; names with spaces, commas and `*`; a linked code folder; a project added later.

**Task 3.** `makeState(env)` gives `open(onChange)`, `close()`, `told(line)`, `picture()`, `older(project, at)` and `record(project, at)`. Tests first: nothing is read before `open` and after `close`; counts for each hour, minute and rule over midnight; a log renamed between two reads loses no line, and an old place then gives its own line or 404; 2,100 lines of 27,000 characters stay under the limit, also with five projects; 5,000 connections of a port push no call out; each state; `target_skipped` before `session_start`; a running call, and one whose session died; 10,000 refused calls with 10,000 made-up target names; **a target of each kind, a port forward and `extraCaFiles` with every field set to a marker: none leaves but those of the list,** so that a new field is not sent by itself; the same for an `OPENING` line in the stream, in older lines, in one record and in the search; a broken inventory, a broken `session.json`; no connect to the control socket of this `start`, and one for each change of another.

**Task 4.** `views.js` is pure: from state to a tree of plain arrays (`['td', { class: 'time' }, '14:01:50']`). `dom.js` makes nodes from it and changes only what is different, so that a search field keeps its cursor. `app.js` joins them with the stream. All three run in Node tests with a small stand-in for `document`. The five screens, phone width included, dark colours by the setting of the system. When the stream ends after `stopping`: `Start has ended. Run it again and open its new address.` Else: `No connection to the page. Trying again.` Tests first: each screen with no project, one, many; 500 new records in 10 seconds: at most 5 changes of the table, and no node of a row that stays is touched; records wait while the pointer, the focus or the scroll is in the table; pause, 12 new lines, resume; search with signs of a regular expression; each filter; HTML, right-to-left marks and 2,000 characters in a command, a name and a reason; no `innerHTML`, `outerHTML`, `insertAdjacentHTML`, `setAttribute('style'`, `eval` or address of the internet in `src/web/page`; **no screen holds a host,** as `test/interactive-views.test.js` and `test/interactive-fields.test.js` check it for the interactive screen.

**Tasks 5 and 6.** Tests first: the table "Typed, Answer"; the line comes before the picker and the first question; `--web` with one project, many, `--listen` and `--log-format json`; each early end ends the page; names for a variable, a command, a remembered value, a typed one, a reviewer and a login; a locked store gives `null` and asks nothing (a terminal that fails the test when it is asked); after a reconnect the new source; a marker value in every source never stands on the pipe.

For task 6: `readSecrets` keeps only the value today, and `secretSources` drops the date that the store gives. So `secretSources` gets a method such as `origins()`, which gives name, source and date without a value, read **before** `sources.clear()` and before `fresh.clear()` at the end of a reconnect. `since` exists only for `store`, and for a typed value that was remembered afterwards. The store gets `namesIfOpen()`: names and dates when the key is already held, else `null`. Its items hold values and logins too, so take only those of type `secret`, and of them only `name` and `written`. A store that does not exist gives `[]`. `test/reconnect-secrets.test.js` pins the methods of the store: add the new one there.

**Task 8, by hand, in what the container has:** a headless Chromium with the console read (a blocked style shows only there); the five screens at 1440 and 375 pixels, as pictures for the owner; memory and processor time of the page process after ten minutes with one tab and with none (wanted: under 100 MB, under 1% and 0%); the keyboard alone. **`start` is not slowed:** 200 calls to a `command` target and 200 to an `http` target, with `--web` and four tabs, take no more than 5% longer than without, and the same while the page process is under `SIGSTOP`.

**What you cannot check here:** Safari and Firefox, a screen reader, Node 26, macOS, and whether `localhost` of Windows reaches `127.0.0.1` inside WSL. Name them in the report.

## Done when

- The suite passes as a normal user with 100% coverage, but for the tests that fail on `origin/main` in the container too.
- `scripts/e2e.sh` passes once on the final commit, with one `start --web` in it: the key is needed, the log comes, and the leak check finds no secret and no host in what the page sends.
- The checks of task 8 are done, and the review leaves no Critical or Important finding open.
- The owner has seen the pictures of the five screens.
