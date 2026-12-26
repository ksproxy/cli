# The language of ksproxy: what it says today, and how to fix it in one place

Research on `main` at `4648e99e`. It changes nothing in the product and decides nothing.
Marks: **[M]** measured by the scripts, **[J]** my judgement, **[N]** not checked today.

## Summary

- ksproxy speaks plain English, in small letters, mostly without a full stop. There is no translation and no one place for texts. **[M]**
- 3,722 texts found in 145 files: 3,670 texts (3,086 different) and 52 names (tools, arguments, log fields, events). **[M]**
- Who reads them: a person 2,728, an agent 191, both 803. **[J]** (decided by file and place)
- The hardest words: "did not run a call" is said as *refused* (135 texts), *not allowed* (56), *blocked* (23), *denied* (8). **[M]**
- Failure is said as *cannot* (107), *could not* (55), *did not* (32), *failed* (30). No text says *unable* or *can't*. **[M]**
- A missing thing is *unknown* (34), *not found* (22), *missing* (7), *no such* (4), *not set* (4). **[M]**
- Warnings have two forms (`WARN …`, `WARNING: …`). A hint to run a command has at least four. **[M]**
- 236 texts are written out in two or more places (593 places). 216 pairs of texts are near copies. **[M]**
- A rule already asks for "one word for one thing" in the docs (`docs/DEVELOPMENT.md`, rule 14). Nothing says it for the texts of the program. **[M]**
- Of 2,384 texts long enough to search for, 2,069 appear in tests and 1,589 in the docs. **[M]** (upper bounds)
- Proposal: first a dictionary and a word test (cheap), then one catalogue, surface by surface. **[J]**

## Part 1: What is there

### How the texts were found

- `research/extract.cjs` parses all 174 JavaScript files of `src/` and `bin/` with **acorn 8.16.0**, the parser that Node carries inside itself (`node --expose-internals`). Nothing was installed. **[M]**
- It joins `a + b` chains into one text and keeps holes as `${...}`.
- `site/install.sh`, the HTML title and CSS `content:` are read by line patterns, not parsed.
- `research/messages.json` holds one record per text: file, line, text, surface, kind, reader, `sure`, `why`.
- `research/count.cjs` makes the counts of Parts 2 and 4.

### How "reaches a person or an agent" was decided **[J]**

A string is **left out** when it has no letters, is a module path or object key, is compared with, is an argument of a system call or a string method, is markup, a regular expression, SQL or shell code, or is a single token in no place that shows. A string is **kept** when it has two or more words, or stands where text is shown (an error, `say`, `refuse`, a label, a status, the word list of the page).

- Left out: about 12,300 strings. Most are command words of rule lists, comparisons and punctuation.
- **What I could not classify:** 973 kept records have `"sure": false`. Most are short fragments that are glued into other texts. Some are protocol words or code values that are not really shown (for example `PONG`, `TT`).
- The **surface** comes from the file and the place. A text of `src/kinds` is counted as "cli output" although an agent can get it too. So "MCP to agent" is a lower bound.
- The **kind** comes from patterns. Treat kind totals as close, not exact.
- Not covered: text that comes from other programs, and `site/index.html` (the website, not ksproxy output). Developer scripts in `scripts/` are left out.

### Totals: surface by kind **[M]**

| Surface | error | refusal | warning | note | status | label | fragment | help | question | key hint | name | total |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| cli output | 420 | 109 | 42 | 569 | 46 | 76 | 404 | 11 | 10 | 0 | 0 | 1687 |
| refusal of a call | 9 | 535 | 15 | 7 | 0 | 1 | 4 | 0 | 0 | 0 | 0 | 571 |
| web page | 22 | 7 | 0 | 23 | 37 | 175 | 0 | 284 | 0 | 0 | 0 | 548 |
| cli error | 270 | 18 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 288 |
| MCP to agent | 41 | 38 | 1 | 38 | 15 | 0 | 21 | 39 | 0 | 0 | 21 | 214 |
| agent guide (`agent-md`) | 7 | 30 | 0 | 90 | 0 | 0 | 5 | 0 | 0 | 0 | 0 | 132 |
| screen (`start -i`) | 4 | 0 | 0 | 15 | 27 | 24 | 0 | 0 | 3 | 10 | 0 | 83 |
| log | 6 | 0 | 1 | 11 | 21 | 0 | 7 | 0 | 0 | 0 | 31 | 77 |
| doctor, validate | 13 | 4 | 0 | 18 | 9 | 4 | 25 | 0 | 0 | 0 | 0 | 73 |
| install script | 14 | 0 | 0 | 11 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 25 |
| help | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 24 | 0 | 0 | 0 | 24 |
| **total** | 806 | 741 | 59 | 782 | 155 | 280 | 466 | 358 | 13 | 10 | 52 | 3722 |

"fragment" is a short piece that another text takes in, such as `the password`.

## Part 2: How consistent it is

### Words for the same thing

Counts are **texts that hold the word**, not uses. One word can mean several things, so a count is an upper bound for any change. **[M]**

| Thing | Words used today (texts) | Examples |
|---|---|---|
| What you open | target 309, server 196, connection 64, host 53, service 35, machine 17, endpoint 2 | `kinds/ssh/index.js:663` "open ssh server"; `server/tools.js:804` "unknown target" |
| The ksproxy file | file 171, inventory 57, config 15, settings 10, configuration 6 | `inventory/inventory.js:427` "inventory not found"; `cli/agent-md.js:117` "configuration folder" |
| Project | project 66, default project 2, profile 1 | `inventory/all-projects.js:61` |
| Kind | kind 36, type 14 | `cli/cli.js:579` "unknown kind" (most "type" uses are JSON types) |
| Rules | rule 196, allow 61, block 51, pattern 44, allowlist 40, allow list 1 | `kinds/ssh/master.js:139` "allow list"; `rules/allowlist.js:1480` "allowlist" |
| Not run | refused 142, not allowed 65, blocked 22, denied 13, forbidden 3, never allowed 3, rejected 2 | `kinds/mongodb/document.js:252` "forbidden key"; `cli/cli.js:626` "DENIED:" |
| Secrets | key 96, secret 70, token 56, credential 42, password 41, variable 27, store 25, passphrase 9, vault 4, keychain 4 | `secrets/vault-access.js:21` "the store is locked: vault/key.json" |
| Running ksproxy | start 173, run 172, session 43 | `server/tools.js:33` "No active session"; `ports/owner-ports.js:23` "ksproxy start again" |
| State | open 58, up 47, running 38, closed 35, stopped 31, down 27, opened 25, skipped 23, ended 19, warn 13, answers 9, connected 8, connecting 6, gone 3, live 2 | `kinds/ssh/index.js:603` "connection is back"; `kinds/sqlite/index.js:327` "answers again" |
| Caller | program 63, client 53, agent 18, model 5 | `kinds/kafka/index.js:391` "the client … was not found"; `cli/cli.js:879` "no agent given" |
| Port forward | tunnel 51, portforward 30, forward 25, proxy 16, port forward 14 | `cli/portforward-cli.js:45`; `ports/portforward.js:39` |
| One action | command 268, call 75, statement 61, query 52, request 43 | these are mostly different things |
| Reviewer | reviewer 47, review 19, reviewed 4, model 5 | `start/screen/boxes.js:39` "model approved"; `rules/review.js:179` "review limit reached" |
| Log | line 54, log 39, entry 12, row 8, audit 3, history 1 | `cli/agent-md.js:107` "audit log" |
| Person | user 104, you 21, your 21, owner 4 | `server/tools.js:960` "by the owner"; `cli/agent-md.js:120` "ask the user" |
| Server reply | answer 74, output 27, reply 17, result 8, response 2 | `kinds/mcp/answer.js:126` "the answer of the MCP server was cut off" |
| Take away | delete 19, forget 8, revoke 6, remove 3, drop 2 | different objects each |
| End | end 43, stop 15, close 14, exit 13, quit 3, kill 3, cancel 2 | `start/screen/index.js:32` "stop ksproxy and close every target?" |
| Folder | folder 72, directory 6, dir 3 | `inventory/paths.js:144` "shorter directory" |
| Time ran out | timed out 5, took longer 4, time limit 4, in time 4 | `server/tools.js:528` "timed out after ${…}s"; `cli/doctor.js:115` "did not finish within ${…} seconds" |
| Not answering | "does not answer", "is not answering", "did not answer" (31 texts) | `ports/owner-ports.js:23`; `kinds/kafka/index.js:539`; `server/broker.js:291` |
| Cut output | cut 15, hidden 13, not shown 12, left out 7, shortened 1 | `server/tools.js:61` "the rest was left out" |

Other word sets found by reading the data: **show / print / list**, **set / give / write / name**, **choose / pick / select** (select is mostly SQL), **needs / must / is needed**.

### The same word, two meanings **[J]**, examples **[M]**

| Word | Meaning 1 | Meaning 2 |
|---|---|---|
| key | a JSON field: `inventory/checks.js:64` "unknown key" | a secret key file: `secrets/credentials.js:40` "key file"; a keyboard key |
| token | the network token: `cli/cli.js:653` | a word of a rule: `rules/allowlist.js:296` "the last token" |
| client | a database program: `kinds/kafka/index.js:391` | an MCP client or caller on the network |
| session | the ksproxy session: `server/tools.js:33` | a database session: `kinds/mongodb/document.js:190` |
| run | to run a command | an earlier `start`: `kinds/kubernetes/index.js:235` "left by an earlier run" |
| closed | a target or port is closed | a flag or path stays forbidden: `kinds/kubernetes/cluster.js:54` "keeps secrets closed" |
| open | a target is open | a rule "opens nothing": `kinds/mongodb/index.js:156` |
| entry | a line of the log | an item of the inventory: `ports/portforward.js:344`; a part of `init`: `kinds/ssh/init.js:114` |
| host | a machine address | the HTTP host of a service |

### Forms of a message

Counted over 2,336 errors, refusals, warnings and notes outside the web page, unless said. **[M]**

| Point | What is done | Examples |
|---|---|---|
| First letter | small 1,403, capital 49 | `cli/cli.js:467` "wrote …"; `site/install.sh:44` "Could not …" |
| Start of an error | `${where}:` 325, "invalid" 43, "no" 36, "unknown" 28, "cannot" 15, "could not" 13, "error:" 5 | `inventory/checks.js:201` `${at}: must be an object` |
| End | full stop 168, no end mark 2,147 | `site/install.sh:44` has a full stop; `cli/cli.js:653` has none |
| Failure verb (all texts) | cannot 114, could not 56, did not 36, failed 31 | `secrets/secrets-cli.js:117`; `kinds/ssh/init.js:104` |
| Missing thing (all texts) | "has no" 38, "unknown" 38, "not found" 24, "missing" 9, "there is no" 9, "no such" 5, "is not set" 4 | `cli/cli.js:653` "there is no token"; `cli/cli.js:673` "no token yet" |
| Quoting a value (all texts) | double quotes 349, backticks 113, single quotes 14; many holes with no mark | `cli/cli.js:612` `"${name}"`; `inventory/all-projects.js:62` backticks |
| Quoting a command | backticks 1, double quotes 2, no mark 14 or more | `inventory/all-projects.js:57` `"ksproxy start …"`; `:62` `` `ksproxy start …` ``; `cli/cli.js:673` none |
| Fix hint | `; run: X`, `— run: X`, `, run X`, `run X to …`, `type X to …`, `ask the user to run X` | `inventory/inventory.js:427`; `cli/cli.js:511`; `cli/cli.js:673`; `server/token.js:192`; `server/tools.js:33` |
| Joining reason and hint | ";" in 235 texts, "—" in 5 | `inventory/paths.js:144`; `cli/cli.js:467` |
| Warning prefix | `WARN ` (7), `WARNING: ` (2), status column `WARN` | `start/start.js:1876`; `cli/cli.js:616` |
| Other prefixes | `error:` 11, `note:` 1, `usage:` 5 and `Usage:` 1, `ksproxy:` / `ksproxy install:` 8 | `kinds/oracle/index.js:58`; `site/install.sh:20` |
| "you" or not | "you/your" 40, "the user" 63, "the owner" 4 | `start/start.js:2289` "Leave this running." |
| Plurals | `(s)` in 15 texts, a `=== 1 ?` choice in 12 places, a helper in the screen and the page | `kinds/kafka/index.js:454` "target(s)"; `cli/portforward-cli.js:402` |
| Time | "seconds" 10, "s" 1, "ms" 5, "minutes" 2, "days" 1 | `server/tools.js:528` `${…}s` against `cli/doctor.js:115` "seconds" |
| Size | "bytes" 25, "B" (log sizes), KiB 15, MiB 3 | `log/audit.js:252` `out ${…}B` |
| Dates | ISO day (`2026-01-31`) | `inventory/trust.js:155`; `server/token.js:192` |
| Contractions | none (`can't`, `don't`): consistent | |
| Exit codes | 2 for wrong usage, 1 for failure; an unexpected error is printed as `ksproxy: …` | `cli/cli.js` (`usageError`, `runCli`) |

### The same message written twice

- **Exact copies:** 236 texts in 593 places. "Target name from list_targets" 11 times (`kinds/command/index.js:536`), "output closed" 9 (`cli/doctor.js:188`), "the call service is not answering" 7 (`kinds/command/index.js:481`).
- **Near copies** (216 pairs, by shared words):

| One | The other |
|---|---|
| `kinds/kubernetes/routes.js:22` "its cluster does not answer: if it stays down, run …" | `ports/owner-ports.js:23` "its route does not answer: …" |
| `server/tools.js:689` "invalid arguments: command must be a string" | `rules/allowlist.js:1355` "command must be a string" |
| `kinds/engines/http.js:64` "the service could not be reached" | `kinds/engines/resp.js:28` "the server could not be reached" |
| `server/broker.js:43` "the call could not be read" | `server/control.js:13` "the request could not be read" |
| `server/tools.js:179` "the command has more than …" | `kinds/redis/words.js:82` "command has more than …" |
| `kinds/kubernetes/index.js:33` "token rejected by the cluster" | `kinds/kubernetes/cluster.js:1199` "the cluster rejected the credential (HTTP …)" |
| `start/start.js:2289` "Ctrl-C closes every connection." | `cli/portforward-cli.js:56` "Ctrl-C closes every port." |

### What already defines language today **[M]**

- `docs/DEVELOPMENT.md`, "Writing the docs": short sentences and the reader's words (rule 1); exact texts in code format (9) and word for word (13); "Name things as the reader sees them… One word for one thing" (14). These are rules for **docs**. None is a rule for program texts.
- There is no CONTRIBUTING file.
- `src/web/page/words.js` is already a word list for the page (151 texts): titles start with a capital, values do not, "the words of the CLI are used where there is one".
- Small local lists exist: `TEXTS` (`cli/expose-cli.js:27`), `CALL_FAILED` (`server/broker.js:37`), `REFUSED_REASONS` (`kinds/mcp/index.js:78`), `STRING_TEXTS` (`kinds/engines/connection-string.js:28`), the status words (`log/audit.js`).
- Tests tie some copies together: the page's command list to the help text, and the page's agent lines to `agent-md`.
- **Left open:** which word, which form, quoting, capitals, full stops, plurals, units, hints.

### Who depends on the exact words

| Depends | How much | What a change breaks |
|---|---|---|
| Tests | 2,069 of 2,384 searchable texts, in 426 of 529 test files (with pieces of 25+ signs: 1,267 of 1,536, in 317 files) **[M]** | the test run |
| Docs | 1,589 texts in 46 pages; `docs/LOGIC.md` alone holds 1,332 **[M]** | quotes go stale; `test/logic-docs.test.js` requires `short` refusal texts and event names in `LOGIC.md` |
| Scripts | exit codes 0, 1, 2; `ksproxy log --log-format json` fields (`event`, `decision`, `short`, `reason`, …); status words `UP DOWN SKIPPED WARN OK FAIL DENIED ERROR TIMEOUT` **[J]** | silent failure of a user's script |
| Agents | MCP tool names and argument names; error texts such as "No active session"; the word `DENIED`; "refused" in the agent guide **[J]** | an agent or a prompt that matches them |

The search is by substring, so a short common piece can match by chance. The numbers are upper bounds. One page of `docs/` was left out of the search, by your rule.

## Part 3: How others do it

A **controlled language** is normal language with limits: fixed words, one meaning each, and writing rules. **[N]**
A **message catalogue** is one place that holds the messages of a program, each found by a key. **[N]**
The first says how a text is written. The second says where it lives.

| Example | What it fixes | Checked |
|---|---|---|
| ASD-STE100 Simplified Technical English | unclear text in aircraft manuals: a word list (approved and not approved) and sentence rules | **[N]** its site was blocked |
| Rust compiler diagnostics guide | style drift: simple English, small first letter, no full stop, code in backticks, "invalid" not "illegal" | [rustc-dev-guide](https://github.com/rust-lang/rustc-dev-guide/blob/master/src/diagnostics.md) |
| Rust error codes (`E0308`) | a short message cannot hold the whole reason: a code links to a long text | [error codes](https://github.com/rust-lang/rustc-dev-guide/blob/master/src/diagnostics/error-codes.md) |
| Git `CodingGuidelines` | different forms: no full stop, no capital only for being first, say the error first, single quotes around the subject | [git](https://github.com/git/git/blob/master/Documentation/CodingGuidelines) |
| kubectl conventions | commands behave alike; errors and warnings on stderr; defined exit codes. I saw no section on error wording | [kubectl](https://github.com/kubernetes/community/blob/master/contributors/devel/sig-cli/kubectl-conventions.md) |
| GNU coding standards | fixed layout `program: message`, no full stop | **[N]** the official page was blocked |
| Microsoft and Google style guides | clear and helpful error text | **[N]** not reached |
| clig.dev | errors rewritten for people, so they can act; less noise; key facts at the end | [source](https://github.com/cli-guidelines/cli-guidelines/blob/main/content/_index.md) |
| gettext catalogues | one list of all texts. The English text is the key; `msgctxt` splits equal texts with two meanings; write whole sentences, do not glue | [manual, a mirror](https://github.com/autotools-mirror/gettext/blob/master/gettext-tools/doc/gettext.texi) |
| ICU MessageFormat | broken grammar from glued pieces: `{arguments}`, `plural`, `select` | [ICU](https://github.com/unicode-org/icu/blob/main/docs/userguide/format_parse/messages/index.md) |

For ksproxy **[J]**: ids are useful even without translation. They give one place, and one text per meaning. A catalogue alone does not make wording consistent: two ids can say one thing in two ways. So a word list and form rules are also needed.

## Part 4: PROPOSAL, NOT DECIDED

### a. A first draft of the dictionary

"Affected" is the number of different texts that hold a word not to use. It is an upper bound: many of them use the word for something else. **[M]** counts, **[J]** choices.

| Use | Meaning | Do not use for it | Affected |
|---|---|---|---|
| target | one thing in the inventory that ksproxy opens | server, service, endpoint, connection | up to server 188, service 23, endpoint 1, connection 60 |
| server | the program or machine a target reaches | | |
| host | a name or address of a machine | machine, computer (for an address) | machine/computer 17 |
| inventory | the ksproxy file that lists targets | config, configuration, settings | up to 16 + 10 |
| project | a named inventory with its own session | profile | 1 |
| kind | the sort of a target | type (keep "type" for JSON types) | few |
| rule | one line of `allow` or `block` | pattern (keep for `regex(...)` and log formats) | up to 38 |
| allowlist | the list of allow rules | allow list | 1 |
| refused | ksproxy did not run the call | rejected, forbidden, not permitted | 7 |
| not allowed | why: no rule allows it | never allowed | few |
| blocked | only: a `block` rule matched | blocked for any other reason | up to 23 |
| secret | a value that ksproxy keeps and hides | | |
| credential | the login part of a target | | |
| store | the encrypted place of saved secrets | vault (keep for the folder path) | 4 |
| field | a name in the inventory or a JSON body | key | "unknown key" and others; check by hand |
| session | what `ksproxy start` keeps running | run (as a noun) | 6 |
| agent | the program that calls the tools | model, assistant | 5 (reviewer texts) |
| client | a database or queue program that ksproxy starts | client for an agent | few |
| reviewer | the model that reviews a command | model | 5 |
| port forward (`portforward` only as a command or field name) | a local port for you | forward alone | up to 25 |
| tunnel | the ssh route to a target | | |
| answer | what a server or reviewer returns | reply, response | 17 |
| output | what a program prints | result | few |
| folder | a directory | directory, dir | 9 |
| you | in texts to a person | the user, the owner | 4 "owner" |
| the user | in texts to an agent | the owner | 4 |
| cannot | ksproxy or a program is not able to | unable, can't | 0 |
| could not | a try failed just now | failed to | 0 |
| timed out after N seconds | the time limit passed | took longer than, did not finish within, in time | about 10 |
| not found | looked for a named thing, none there | no such | 4 |
| unknown | a word that ksproxy does not know | | |
| is not set | a variable or field with no value | missing (for a variable) | few |

**Close calls: I do not pick.**

| Choice | Counts (texts) | For one | For the other |
|---|---|---|---|
| refused / denied | refused 135, denied 8, status `DENIED` | "refused" is used everywhere in prose and the agent guide | `DENIED` is the log status; changing it is Breaking |
| close / stop / end | end 57, stop 37, close 35 | "close" fits targets and ports | "stop" fits the session and programs; "end" fits `session_end` |
| line / entry / row | line 52, entry 20, row 7 | "line" is what a person sees in a terminal | "entry" is one record in a JSON log; "row" is the page's table |
| must / needs | must 185, needs 73 | "must be" fits a value check | "needs" fits a missing flag or program |
| choose / pick / select | select 36 (mostly SQL), pick 6, choose 4 | "pick" is in the help | "select" is on the screen's keys bar |
| show / print / list | list 79, show 36, print 10 | each is a different act if defined so | one word "show" is simpler |

### b. Fixed forms

Rules for all **[J]**: start small (except names); no full stop at the end of a one-sentence message; put a value in `"double quotes"` and a command in `` `backticks` ``; use "seconds" and "bytes"; write "1 rule" and "2 rules", never "(s)".

| Kind | Template | Two texts of today, rewritten |
|---|---|---|
| error | `<where>: <what is wrong>; <fix>` | "socket path too long (N bytes, limit M): P; set KSPROXY_STATE_DIR to a shorter directory" → "socket path: too long (N bytes, at most M): "P"; set KSPROXY_STATE_DIR to a shorter folder". "inventory not found: F; run: X" → "inventory: not found: "F"; run `X`" |
| refusal | `refused: <why>` | "the allowlist for this target is empty, so every command is refused" → "refused: the allowlist of this target is empty". "a GET or HEAD request with a body is not allowed" → "refused: a GET or HEAD request with a body is not allowed" |
| warning | `WARN <what>: <reason>` | "WARN could not write the rules history: E" → "WARN rules history: could not write: E". "WARNING: ssh "web1": W" → "WARN ssh "web1": W" |
| note | `note: <fact>` | "note: ksproxy check does not connect, so it cannot tell…" (keeps its form). "no project has anything to open" → "note: no project has anything to open" |
| question | `<question>? (y/n)` or `<name> (hidden, Enter to skip): ` | "stop ksproxy and close every target? y/n" → "stop ksproxy and close every target? (y/n)". "web1 is up: reconnect? y/n" → ""web1" is up: reconnect? (y/n)" |
| status line | `<STATUS> <name>: <detail>` | "DENIED: R" → "DENIED web1: R". "its first server failed: R" → "FAIL "web1": first server: R" |
| fix hint | `; run `<command>` to <result>` | "no session — run: X" → "no session; run `X` to start one". "no token yet: run ksproxy expose to make one" → "no token; run `ksproxy expose` to make one" |

### c. Fixed lists

- **Status words (keep as they are today):** of a target or session `OPENING UP DOWN SKIPPED WARN REVIEW REOPEN READY EXPOSED CLOSING CLOSED STARTED`; of a call `ok DENIED ERROR TIMEOUT`, `exit N` or a web code; of a check `OK WARN FAIL`. Note: "CLOSED" stands for two events (`session_end`, `session_unexposed`) and "UP" for two.
- **Section labels of the page:** those of `src/web/page/words.js`.
- **Key names on screen:** `Enter Esc Tab PgUp PgDn Home End Ctrl-C ↑↓`, always written so. Today the bar says `tab` and the box says `Esc` (`start/screen/view.js:20-22`).
- **Units:** `seconds`, `minutes`, `days`, `bytes`, `KiB`, `MiB`. Short forms only in log columns.

### d. How "only these words" can be made true

Words and forms that come from other programs (ssh, database clients, servers, MCP servers) and from the user's own kinds cannot follow the dictionary. **Mark them instead:** a prefix such as `ssh: …` (`start/screen/index.js:555`) or `[from the MCP server "x"]` (`inventory/all-projects.js:156`), and keep them in a hole, never inside a sentence of ksproxy. Names and descriptions of the user's kinds are the user's words.

#### Option A: dictionary document plus a word test

- A test reads every text (as `extract.cjs` does) and fails on a not-approved word.
- **Cost:** one document, one test, a list of allowed exceptions. Then fixing texts: the "affected" numbers above. The exceptions list will be long at first.
- **Risk:** false alarms on real other meanings (key, host, client).
- **Does not catch:** forms, punctuation, two texts for one meaning, a new synonym that nobody listed, words built at run time, and texts the extractor leaves out.
- **Needs:** a parser in the test run (the one inside Node needs `--expose-internals`; another one would be a new dev dependency).

#### Option B: one catalogue that holds every text

- A module with `id → text with named holes`. Code prints only by id. A test fails on a text literal outside it.
- **Size:** 145 files hold texts, about 3,100 different texts, and about 890 call sites found by a rough pattern. **[M]** Plan on touching most of `src/`.
- **Tests:** if the words stay the same, the tests keep passing. If words change too, up to 426 test files change. Do moving and rewording in separate steps.
- **Web page:** it runs in the browser, so it needs its own catalogue file or a served copy. `words.js` is the start of it.
- **Risk:** large merge, many conflicts, texts harder to read at the call site.
- **Does not catch:** bad words inside the catalogue (needs A too); texts glued from two ids; and a reliable "no literal outside" test is hard: my scripts left out 12,300 strings by rules that need judgement. A safer test checks only that known print and error calls take a catalogue id, which misses texts returned from functions.

#### Option C: A first, then B in steps **[J]** (I would choose this)

| Step | Surface | Different texts | Files |
|---|---|---|---|
| 1 | dictionary, forms, word test (all surfaces) | 0 moved | 2 new |
| 2 | log and status words | 43 | 4 |
| 3 | screen | 74 | 8 |
| 4 | doctor, validate, help | 86 | 7 |
| 5 | web page | 429 | 20 |
| 6 | cli errors | 266 | 39 |
| 7 | refusals of calls | 501 | 27 |
| 8 | MCP and agent guide | 270 | 36 |
| 9 | the rest of cli output | 1,514 | 93 |

A file or a text can be in more than one row.

#### What users, scripts and agents would see

The CHANGELOG has 5 entries marked **Breaking**. They are about flags, keys and refused input, not about rewording. **[M]** So by that habit **[J]**:

| Change | Mark |
|---|---|
| rewording a message | Changed |
| a status word, a JSON log field or value, an event name, a tool or argument name, an exit code | **Breaking** |
| an error text an agent is told to expect | Changed, and say so |

Docs: every quoted text must be updated in the same step (`LOGIC.md` most of all). The web page words older log lines as today's, so it may need a map from old words to new.

### e. Open questions

1. Which way: **A** only, **B** at once, or **C** in steps?
2. Which word for a call that was not run: **refused** everywhere (with `DENIED` changed, Breaking), or **refused** in prose and `DENIED` kept as the status?
3. May status words, log fields and MCP names change at all: **no** (frozen), or **yes** with a Breaking entry?
4. Is the reader of a mixed text a person or an agent: write **"you"**, **"the user"**, or two texts?
5. **close**, **stop** or **end** for targets and sessions?
6. Full stop: **never** (as most texts today), or **always** for whole sentences?
7. Values in **"double quotes"** and commands in **backticks**, or another pair?
8. Should messages get **ids or codes** that a user can search (as Rust does), or only internal ids?
9. Should the dictionary also rule the **docs** and the website, or only the program?
10. Is a **translation** ever wanted? If yes, avoid glued pieces from the start.
