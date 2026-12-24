# 12. `ksproxy expose`: serve only some targets to the network

**IN WORK since 2026-12-23, by the owner's word: "let build all of them into next release"** (with the page of the key `c` and the fix of `unknown`). He said yes to the output of `expose` and to the new page of `c` the same day. Read `HANDOFF-CLOUD.md` first; its rules bind here.

**The owner's words (2026-12-23):** "let plan for ksproxy expose will limit some tools/connections that start --listen can provide", with the example `ksproxy expose default/local,default/ssh/dev,staging/* --listen ....`. Asked whether the list stands in an option of `start` or in a command of its own: **"Own expose command"**. Then: **"we can remove the --listen in the start command"**, and **"must provide an efficient way like start --listen to expose all"**.

**Goal:** another machine sees and uses only the targets that the owner names. Agents on this machine keep everything.

**Models:** Sonnet builds, in two nested sessions at once: A, the list and the filter (steps 1 and 2); B, the command and what goes out of `start` (steps 3 to 7). Opus reviews.

**New for the user:** the command `ksproxy expose`, one row in the log and one part in `ksproxy status`. No new inventory field.

**Gone for the user:** `--listen`, `--new-token`, `--tls-cert` and `--tls-key` of `ksproxy start` and `ksproxy doctor`, and `new-token` typed into the terminal of `start`. This breaks a start that uses them today, so the changelog says it first and the version number is the owner's word.

## How it works

`ksproxy start` runs in one terminal and opens no network port, whatever its options. `ksproxy expose` runs in a second one. It opens no target and asks for no password: like `ksproxy mcp`, it hands each call to the session that runs, but takes the calls from the network.

- **Another list, or no network any more:** stop `expose`. The targets stay open.
- **`start` stops and starts again:** `expose` stays. Until the session is back a call gets the answer of today, no active session.
- **Only one `expose` runs at a time,** as today only one listener does.
- **The token stays valid:** `listen/token.json` is the same file, so the clients of today keep working when the address and the projects are the same.

## The list

`ksproxy expose ENTRY[,ENTRY...] --listen ADDR:PORT`. The list may also be given as several words. Each entry starts with a project:

| Entry | What it exposes |
| --- | --- |
| `staging` or `staging/*` | every target of the project `staging` |
| `default/local` or `default/local/*` | every `local` target of the default project |
| `default/ssh/dev` | the ssh target `dev` of the default project |

- `default` is the default project, as in the rest of ksproxy.
- The kind is its name in the inventory (`postgres`, `kubernetes`) or its flag of `start` (`pg`, `kube`).
- `*` stands only alone and last. No other pattern.
- In zsh, the shell of a Mac, an unquoted `staging/*` ends with `no matches found` before ksproxy runs. So the documents show `staging`, and `'staging/*'` in quotes.
- An `mcp` target is exposed as a whole. Which of its tools may be called stays the matter of its `allow` rules.

The other options move here from `start`, with the same meaning: `--listen` (needed, may be repeated), `--new-token`, `--tls-cert`, `--tls-key`. So does `new-token` typed into its terminal.

**Everything:** `ksproxy expose --all --listen ADDR:PORT` serves every target of every project that has an inventory when `expose` starts. `--all` beside a list is a usage error. A project that is not running is served as soon as its `start` runs.

## What goes away in `start`

| Today | Then |
| --- | --- |
| `ksproxy start --all --listen ADDR` | `ksproxy start --all`, and in a second terminal `ksproxy expose --all --listen ADDR` |
| `start --listen` typed by habit | Stops before anything opens: `start has no --listen any more: run "ksproxy expose --all --listen HOST:PORT" beside it` |
| `doctor --listen` checks the address, TLS, the token and a second listener | `expose` makes these checks itself, before it listens |
| The key `c` of `start -i` shows the token, `n` makes a new one | `c` shows the web page and the line for this machine, and for other machines `ksproxy expose --all --listen HOST:PORT`. The token stands in the terminal of `expose`, which has no full screen, so it stays readable |
| The typed `new-token` of `start`, which lends the input to every question | Gone: the reader stands only in `expose`, which asks no question |

`start` gets simpler: its listener, its token lines, its daily warning and the lending of the input go out of `src/start-many.js`.

## What a network caller gets

- A target that is not exposed does not exist: it is in no tool list, not in `list_targets`, and a call to it gets the same answer as an unknown name. That answer lists only exposed targets.
- A tool of a kind is listed only when a target of that kind is exposed. The direct tools of an MCP target are listed only when it is exposed.
- A project with nothing exposed has no URL: `404`.
- The log says why: `refused`, short text `not exposed`, with `from ADDRESS` as today.
- The list never widens anything. The rules of a target, the token, the addresses and the review stay as they are.

## The risk of an own command

Every program that runs as the owner, an agent with a shell too, can run `ksproxy expose` beside a session whose passwords the owner typed, and so open that session to the network. Today this needs a `start` of its own. An agent with a shell can already read what a running `start` holds, which README and SECURITY.md say.

What the plan does about it, with no new rule or question:

- `expose` writes one row into the log of each project, `EXPOSED`, and one when it ends. So the terminal of `start`, its screen and the web page show it.
- SECURITY.md names the risk, and the deny rules for an agent there get `ksproxy expose`.

## Where a filter must not stand

The session must reach every step whole. A copy of it with fewer targets looks simple and is wrong:

- `scrubOutput` (`src/tools.js`) hides the hosts, users, ports and paths of **all** targets of the session in an answer. With fewer targets it would show those of the hidden ones.
- `local` (`src/kinds/local/index.js`) takes every folder of **all** local targets out of the `PATH` of a command, so that no program from a folder that an agent can write is run by its name.

So only four places ask the list: `sessionTools`, `listedTargets`, `listOpen` and the look-up in `execTool`.

## Preview

PREVIEW, NOT BUILT. Names and addresses are made up.

```
$ ksproxy expose default/local,default/ssh/dev,staging --listen 192.0.2.20:7443
[listen] listening on 192.0.2.20:7443 (http)
[listen] default: 2 of 6 targets: local/work, ssh/dev
[listen] staging: all 3 targets
[listen] a new token was made; it is shown only now
claude mcp add --transport http ksproxy-default http://192.0.2.20:7443/mcp --header "Authorization: Bearer ksp_..."
claude mcp add --transport http ksproxy-staging http://192.0.2.20:7443/p/staging/mcp --header "Authorization: Bearer ksp_..."
[listen] 192.0.2.31 claude-code 2.1 connected
```

In the terminal of `start`:

```
  15:02:11  --    session     EXPOSED           2 of 6 targets on 192.0.2.20:7443
```

A wrong entry stops the command before it listens, exit code 1:

```
expose needs --listen HOST:PORT
expose needs a list, such as default/ssh/dev, or --all
default/ssh/dve: the project default has no ssh target dve
prod: there is no project prod
default/shh/dev: shh is no kind of target
```

A project whose session does not run now is no error: `[listen] staging is not running: its calls are refused until you start it`.

## Files

| File | Change |
| --- | --- |
| `src/expose.js` (new) | `parseExpose(words)` gives `{ entries }` or `{ error }`; `exposeProblem(entries, inventories)` gives a text or null; `exposedOf(entries, project)` gives `only`, `(kind, name) => boolean`; `countText(only, inventory)` |
| `src/expose-cli.js` (new) | the command: the checks, the listener, its lines, the two log rows, the end at Ctrl-C and at a signal |
| `src/listener-lines.js` (new) | moved out of `src/start-many.js`, with no change of its texts: the checks before it listens, the token lines, the typed `new-token`, the daily warning |
| `src/start-many.js`, `src/start.js`, `src/terminal.js` | the listener and `lendInput` go out |
| `src/doctor.js` | the four checks of the listener go out |
| `src/listen.js` | a project has `env` and `only`, handed on to `handleMessage`; the counts in `listen.json`; the calls of `expose` end with their session (`stdioCall` of `src/mcp.js`) |
| `src/mcp.js`, `src/tools.js` | `only` as an option of `oneProject`, `listedTools`, `callTool`, `directTools`, `toolDefinitions` and the four places above |
| `src/cli.js`, `src/web/page/commands.js` | the command, its help text; the four options of `start` and `doctor` go out, with the sentence that names `expose` |
| `src/listen-status.js`, `src/log-format.js` | the counts in `status`; the row `EXPOSED` |
| `src/start-screen/connect.js`, `src/start-screen/index.js` | the token, `n` and its question go out; the line for other machines names `ksproxy expose` |
| Documents | `NETWORK-ACCESS.md` (rewritten for `expose`), `COMMANDS.md`, `DOCTOR.md`, `START-INTERACTIVE.md`, `WEB-PAGE.md`, `README.md`, `SECURITY.md`, `LOGIC.md`, `CHANGELOG.md` |

## Steps, test first in each

1. [ ] `src/expose.js`: the grammar, every refusal text, both names of a kind, an entry given twice, `*` in a wrong place, an empty entry.
2. [ ] `src/tools.js` and `src/mcp.js` with `only`: tool list, `list_targets`, unknown name, a direct MCP tool, a brokered and an unbrokered kind. Beside it one test that an answer still hides the host of a target that is **not** exposed, and one that a command of an exposed `local` target still has no folder of a hidden one in its `PATH`.
3. [ ] `src/listener-lines.js`: moved. The tests of the listener of `start` move with it and stay the same in what they check; `start` keeps its own until step 6.
4. [ ] `src/expose-cli.js` and `src/listen.js`: over a real socket, an exposed and a hidden target; a project without any gives `404`; the log rows; every stop before it listens; a second listener refused both ways; Ctrl-C during a call leaves no program.
5. [ ] A whole run: `start` in one process, `expose` in another, a network caller and a local agent at once. The local agent sees all targets, the network caller two. `start` ends and starts again while `expose` stays.
6. [ ] `start` and `doctor` lose the four options, only now that `expose` does all of it; the sentence that names `expose`; the page of the key `c`.
7. [ ] `status`, web page, documents, changelog, coverage 100%, the whole suite, a run on macOS.
8. [ ] Opus review. Its main question: is there any answer, error, tool list, count or time through which a network caller learns the name of a hidden target, or reaches it.
9. [ ] The owner sees the output. Push to `main` and the version number only at his word.

## Order with the move to Rust

First here, in Node, then ported. The parts `start`, `screen` and `commands` of the Rust work have not begun, so they take the command over with the rest, and `start` is smaller by then. `wire` and the tool list of `agent` get one small addition each, once this is on `main`.

## Not in this plan

- One token for each client, or different lists for different tokens.
- A limit on single tools of an MCP target for the network only.
- A change of the list while `expose` runs.
- Limits for agents on this machine.

## After 0.27.0: the flags of `start`

The owner (2026-12-23): "we should why only --all, we also need --all-projects", "expose should have the same flag with start if possible", and to the preview with examples: "Build it like start". IN WORK on `claude/expose-command`.

- `expose` takes `--project a,b`, `--all-projects`, `--all` and the kind flags, with the meaning and the texts of `start`. `--all` alone is the default project (0.27.0: every project).
- `--project` and `--all-projects` need `--all` or a kind flag. Kind flags name targets of one project.
- The list `default/ssh/dev,staging` stays, not together with those flags. It is the only way to name one `sqlite` or `mcp` target.
- Not taken: `--portforward`, `--extra-ca-file`, `-i`, `--view`, `-v`, `--log-format`.
- The key `c` of `start -i` and the sentence of `start --listen` show the flags of the projects that this start serves.
