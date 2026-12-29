# Step 6 preview: the CLI errors and the rest of the CLI output

A preview for the owner. Nothing is built. This file is removed before any merge.
Base: origin/main `c5965c00`.

## A. The size of this surface

**How the numbers were made.** A script used the reader of `test/language.test.js`.

- **Texts:** strings of two words or more. A text of one word is not counted.
- **Break:** fails the word test today. Breaks of form (quotes, `;`) are not in this number.
- **Tests, Docs:** a piece of the text, 10 characters or more, is found in `test/` or in
  README and the pages of docs (not the session and log page). This is an estimate.

| Family (files) | Texts | Break | Tests | Docs | Plan |
|---|---|---|---|---|---|
| `src/cli/cli.js` | 72 | 5 | 54 | 51 | list, reword some (6a-1) |
| expose, its lines, token | 27 | 1 | 19 | 17 | list, reword some (6a-1) |
| `--log-format` errors | 9 | 0 | 8 | 0 | list, unchanged (6a-1) |
| start arguments | about 5 | 0 | most | some | list, reword 1 (6a-1) |
| `ksproxy secrets`, store questions | 43 | 0 | 37 | 38 | list, reword some (6a-2) |
| portforward, ports of the owner | 26 | 1 | 15 | 20 | list, reword some (6a-2) |
| reconnect | 8 | 2 | 8 | 8 | list, reword (6a-2) |
| pickers, terminal questions | about 7, and 15 `target(s)` | 15 | some | some | list, reword (6a-2) |
| inventory frame (`src/inventory/`) | 147 | 1 | 120 | 90 | list, reword some (6b) |
| field values (`src/kinds/`, port forwards, credentials) | about 170 thrown, about 60 returned | about 8 | about 140 | about 70 | list, reword some (6c) |
| rule errors and warnings (allow, block, regex) | about 80 | about 10 | about 60 | about 60 | list, reword few (6d) |
| secret sources and the store (reasons of SKIPPED) | about 110 | 2 | about 80 | about 60 | list, mostly unchanged (6e) |

**Left as they are in step 6:**

- **Usage lines and the help page:** already in `src/texts/help.js`.
- **Refusals of calls** by rules, reviewer and session: step 7. This includes the note after
  `DENIED: …` of `ksproxy check` (`. It was not sent to the reviewer: …`).
- **Reasons while ksproxy runs** (ssh, tunnel, database and cluster connections): step 7.
- **Agent guide, tool descriptions:** step 8.
- **Text of another program, status words, codes, the fixed lines:** never.

**The parts.** Each is built, reviewed and pushed alone.

| Part | Holds | Size |
|---|---|---|
| **6a-1 (first)** | errors and outputs of `cli.js`, expose, token, log format, start arguments | about 120 |
| 6a-2 | secrets, portforward, reconnect, pickers | about 100 |
| 6b | inventory load: not found, not JSON, shape, permissions, ports, CA files | about 150 |
| 6c | value errors of each field and kind | about 230 |
| 6d | errors and warnings of rules | about 80 |
| 6e | reasons of credentials, secret sources, the store | about 110 |

I would build 6a-1 first. A person meets it first, and no code matches its texts.
6b and 6c are one family of errors. They are two parts only because of their size.

## B. Design in short

- **Lists.** `src/texts/cli.js` (`CLI_TEXTS`) for 6a. `src/texts/inventory.js` for 6b and 6c,
  `rules.js` for 6d, `secrets.js` for 6e.
- **`sayText` needs no new feature.**
  - An error with a hint is one entry with `;`. Two forms are two entries.
  - The exit code and the stream stay at the call.
  - A flag is written in the text. A flag that varies is a hole.
  - A literal brace (`write {{ for a brace`, JSON examples) is passed as a value, because
    a brace in an entry means a hole.
- **InventoryError** keeps a plain string: `new InventoryError(sayText(...))`. The flag
  `unreadable` of step 5 stays.
  - Two places of 6c compare message text (see "What code matches"). There I would use a
    property on the error, not the words.
- **SURFACE** gains: 6a-1 `src/cli/cli.js`, `src/cli/expose-cli.js`, `src/server/expose.js`.
  6a-2 `portforward-cli.js`, `reconnect-cli.js`, `secrets-cli.js`, `vault-access.js`,
  `terminal.js`, `select.js`.
  - Code pieces of `cli.js` (`[--project NAME]` and the like) become entries, so the
    ceiling of `NOT_IN_THE_LIST` does not rise.
- **Cost of 6a-1:** 1 new list, about 7 source files, `test/texts.test.js`, the known list,
  about 15 test files with exact texts, and the docs that quote them (PROJECTS, LOGIC and others).

## C. Part 6a-1: every text that would change

Exit codes and streams do not change. `<x>` is a part that ksproxy fills in.
All are seen by a **person**. No agent gets them as a tool answer. No script in the
repository waits for one. The `mcp` one lands in the log of the agent program.

Rules: **Q** a value or path in double quotes. **D** no long dash, hint as `; run …`.
**J** `;` between a reason and its fix. **W** `WARN ` prefix. **F** the form
`<what>: <value>`. **S** one thing, one text. **T** the text is wrong today.

| Where | Today | After | Rule |
|---|---|---|---|
| cli.js `--project default` | `…an old project named default is still here (<file>); rename it, for example to default-old, and update its agent configs` | `…an old project named "default" is still here: "<file>"; rename it, for example to "default-old", and update your agent entries` | Q |
| cli.js | `a list of projects works only with start` | `a list of projects works only with start, doctor, portforward and expose` | T |
| cli.js | `--project names <name> twice` | `--project names "<name>" twice` | Q |
| cli.js start, doctor with a listener flag | `<command> has no <flag> any more: run "ksproxy expose … --listen HOST:PORT" beside <it>` | `<command> has no <flag> any more; beside <it>, run: ksproxy expose … --listen HOST:PORT` | J |
| cli.js start, doctor | `unknown option for <command>: <arg>` | `unknown option for <command>: "<arg>"` | Q |
| cli.js log | `unknown option for log: <arg>` | `unknown option for log: "<arg>"` | Q |
| cli.js validate | `unknown option for validate: <arg>` | `unknown option for validate: "<arg>"` | Q |
| cli.js list | `unknown option: <arg>` | `unknown option: "<arg>"` | Q |
| cli.js mcp | `unknown option: <arg> (did you mean --all-projects?)` | `unknown option: "<arg>"; did you mean --all-projects?` | Q J |
| cli.js init | `already exists: <file>` | `already exists: "<file>"` | Q |
| cli.js init | `wrote <file> — edit it, then run: <command>` | `wrote "<file>"; edit it, then run: <command>` | D Q |
| cli.js status | `no session — run: <command>` | `no session is running; run <command> to open one` | D |
| cli.js list and expose-cli.js (2 copies) | `no inventory — run: ksproxy init` | `no inventory; run ksproxy init to write one` | D S |
| cli.js list (2 places) | `unknown kind: <word>` | `unknown kind: "<word>"` | Q |
| cli.js check | `unknown <kind> target "<name>"; known: <names>` | `unknown <kind> target "<name>"; known <kind> targets: <names>` (the text of start) | S |
| cli.js check | `WARNING: <kind> "<name>": <warning>` | `WARN <kind> "<name>": <warning>` | W |
| cli.js check | `WARNING: <warning>` | `WARN <warning>` | W |
| cli.js token | `cannot read <file>: no request is let in while it cannot be read; run expose with --new-token to replace it` | the same, with `"<file>"` | Q |
| cli.js token | `no token yet: run ksproxy expose to make one` | `there is no token; run ksproxy expose to make one` | J S |
| cli.js start -i | `installed the font for the icons: <file>` | `installed the font for the icons: "<file>"` | Q |
| cli.js mcp-template | `no agent given: use <list>` | `no agent given; use <list>` | J |
| cli.js mcp-template | `unknown agent: <word>: use <list>` | `unknown agent: "<word>"; use <list>` | Q J |
| cli.js mcp-template | `unexpected word: <word>: use <list>` | `unexpected word: "<word>"; use <list>` | Q J |
| cli.js | `unknown command: <word>` | `unknown command: "<word>"` | Q |
| expose-cli.js | `unknown option for expose: <arg>` | `unknown option for expose: "<arg>"` | Q |
| listener-lines.js | `a new token is shown only on a terminal: run this expose once with its output on a terminal` | `…only on a terminal; run this expose once with its output on a terminal` | J |
| listener-lines.js | `--tls-cert: cannot read <file>: <why>` (also `--tls-key`) | `--tls-cert: cannot read "<file>": <why>` | Q |
| listener-lines.js | `cannot read <file>: run expose with --new-token to replace it` | `cannot read "<file>"; run expose with --new-token to replace it` | Q J |
| server/expose.js | `<entry>: <word> is no kind of target` | `<entry>: unknown kind: "<word>"` | F |
| server/expose.js | `<entry>: there is no project <name>` | `<entry>: project "<name>" not found` | F Q |
| server/expose.js | `<entry>: the project <name> has no <what>` | `<entry>: project "<name>" has no <what>` | Q |
| server/expose.js | `nothing is named: write PROJECT, …` | `nothing is named; write PROJECT, …` | J |
| start.js | `no targets selected: use <flags> or --all when not running in a terminal` | `no targets selected; without a terminal, use <flags> or --all` | J |

**Move unchanged:** about 90 texts. Among them: `usage:` lines, `--view needs a terminal`,
`--interactive needs a terminal`, `… given twice`, `… needs …`, the token answers, the four
lines of `ksproxy token`, the log format errors, `DENIED: <reason>`, `ALLOWED by rule: <rule>`,
`NOT ON THE ALLOWLIST: …`, the lines of `list` and `status`.

### What code matches (checked before the table)

Searched: `src`, `bin`, `scripts`, `e2e`, `site/install.sh`, test helpers. Looked for
`===`, `includes`, `startsWith`, `indexOf`, `split`, `replace`, regular expressions on
messages, and exported constants.

- **6a-1:** no code in `src` matches these texts. No script or e2e check found does.
  Tests compare `PROJECT_RULE`, `WEB_NEEDS_TERMINAL` and many whole lines.
- **Fixed, never reworded** (a script or e2e check waits):
  - `Leave this running. …` of start (already fixed) and of portforward,
    `Leave this running. Ctrl-C closes every port.` (6a-2 moves it to `FIXED_TEXTS`).
  - `Web page: …` and `N of M targets OK` (already fixed).
  - `remembered <NAME>, …` and `secret <NAME>, <size>, remembered …` of `ksproxy secrets`
    (`e2e/driver/credentials.js`).
- **Matched by code, for later parts:**
  - `credentials.js:421,427` reads `must be the name of an environment variable` (6c).
  - `portforward.js:360` reads `<where>: host` and `<where>: port` (6c).
  - Warnings are sorted by the start `block[` and `allow[` in ssh, command, local, redis,
    kafka, mongodb, http, kubernetes; cassandra matches `<rule>: <never allows>` (6d).
  - `vault-access.js:320` compares a message with a constant; `password-login.js:26` reads
    `ssh exited with code … after it got …` (6e, step 7).
  - `hideRoute` hides words of a route reason by their form, and by the word before them.
    A rewording of such a reason needs its own test (6c, 6e).
  - `test/kind-contract.js` and tests name `countNoun` with `(s)` (6a-2).

### The later parts: 5 examples each

**6a-2** (about 100 texts)

1. `its route does not answer: if it stays down, end with Ctrl-C and run …` → `…does not
   answer; if it stays down, stop with Ctrl-C and run ksproxy portforward again`
2. `the running start stopped before the reconnect ended` → `…before the reconnect was done`
3. `no session — run: <command>` (reconnect) → the same entry as status
4. `<n> port(s)`, `<n> server(s)` in the picker → `1 port`, `2 ports`
5. `the remembered login of <name> cannot be read; …` → `…of "<name>"…`

**6b** (about 150)

1. `inventory not found: <file>; run: ksproxy init` → `inventory not found: "<file>"; run
   ksproxy init to write one`
2. `cannot read inventory <file>: <why>` → `…inventory "<file>": <why>`
3. `inventory <file> is not valid JSON at line <n>, column <n>` → the file in quotes
4. `<file> can be changed by other users, so it is not used; fix: <command>` → unchanged form
5. `port <n> is also used by <project>; give each project its own port` → unchanged

**6c** (about 230)

1. `<where>: credentials.kubeconfig is needed: { from, key }` → `<where>: needs
   credentials.kubeconfig: { from, key }`
2. `<where>: jumps[<n>]: "~" is not allowed; …` → `…"~" is refused; …`
3. `not a directory: <path>` → `not a folder: "<path>"`
4. `<where>: unknown key "<key>"` → `unknown field "<key>"`
5. `<where>: port: must be an integer between 1024 and 65535` → unchanged

**6d** (about 80)

1. `…this rule never blocks anything: it holds a control character, …` → `never refuses`
2. `a block rule takes no ending: it blocks the request …` → `…it refuses the request …`
3. `this rule never allows anything: block[<n>] blocks every command it matches` →
   `block[<n>] refuses every command it matches`
4. `this pattern starts with a space, which never matches: …` → unchanged
5. `allow[<n>]: <why>` → unchanged (code reads the start)

**6e** (about 110)

1. `<name>: the command failed (its output did not end)` → `…(its output did not close)`
2. `<name>: not written, since the run is ending` → `…since ksproxy is stopping`
3. `<name>: the command took too long` → `…the command timed out`
4. `the file cannot be read (<code>)` → unchanged
5. `the store is locked: the keychain does not hold its key` → unchanged

## D. Counts

| After | Known list (189) | NOT_IN_THE_LIST (39) | What leaves |
|---|---|---|---|
| 6a-1 | 183 (−6) | 19 (−20) | log format 6, listener 5, start 4, start-many 1, token 4 |
| 6a-2 | 164 (−19) | 15 (−4) | picker questions 3, owner port 1 |
| 6b | 163 (−1) | 15 | |
| 6c | about 155 (−8) | 14 (−1) | the route text that is also an inventory check |
| 6d | about 145 (−10) | 14 | |
| 6e | about 143 (−2) | 14 | |

- **6a-2 known list, 19:** 15 `… target(s)`, portforward 1, reconnect 2, and
  `no such target in this start` of `rule-tester.js`. That last one is the same text as the
  fixed one of the web API, so it becomes an exception, not a new wording.
- **Left of NOT_IN_THE_LIST, 14:** status words with a value (6) and words of code (8).
- **Left of the known list, about 143:** steps 7 and 8.

## E. Questions

1. Put every typed value and path in double quotes, also `unknown command: "x"`? **yes**
2. Build 6a as two pushes, 6a-1 then 6a-2? **yes**
3. Leave connection reasons of a running ksproxy (ssh, database, cluster) to step 7? **yes**
4. Correct `a list of projects works only with start`, which is wrong today? **yes**
5. Keep the `remembered …` lines and the portforward `Leave this running` line fixed? **yes**
