# The words and forms of ksproxy (DRAFT)

**This is a draft for the owner. No text of the program has changed and no test exists yet.** After a yes it becomes `docs/LANGUAGE.md`: the one page to open before you write a message.

Counts are **different texts of today that hold a word not to use** (`main` at `4648e99e`). They are upper bounds: some hold the word for another meaning. In examples, `<x>` is a hole that ksproxy fills.

## Real responses and error codes are never changed

Your rule: *"but dont touch on real response error code"*. **The dictionary rules only ksproxy's own sentences.** Never changed by it: exit codes, status words such as `DENIED`, HTTP codes, JSON log fields and values, event names, MCP tool and argument names, JSON-RPC error codes, and anything a server, a client program or another program returns (its text and its codes). The full list is in [Fixed lists](#5-fixed-lists).

**Contents**

- [Real responses and error codes are never changed](#real-responses-and-error-codes-are-never-changed)
- [PICK TO CONFIRM](#pick-to-confirm)
- [1. Rules of form](#1-rules-of-form)
- [2. The dictionary](#2-the-dictionary)
- [3. Words with two meanings](#3-words-with-two-meanings)
- [4. Fixed forms](#4-fixed-forms)
- [5. Fixed lists](#5-fixed-lists)
- [6. Exceptions](#6-exceptions)
- [7. Step 1 as it would be built](#7-step-1-as-it-would-be-built)

## PICK TO CONFIRM

Already decided by you: **"refused"** in every sentence (the status `DENIED` stays); a target, port or connection is **closed**, ksproxy or a program is **stopped**, and "end" is not used; **small first letter, no full stop, "double quotes" for values, `backticks` for commands**.

| # | Question | My pick | Why |
|---|---|---|---|
| 1 | `short` and `reason` in the JSON log hold ksproxy's own sentences. May those change, though log values are frozen? | **yes**: their words follow this page; fields and codes stay | if not, most refusals cannot say "refused" |
| 2 | "end" for a place in a text ("at the end"), and a rule's "ending" `+body` | **keep both** | they do not mean close or stop |
| 3 | A form rule for long texts (agent guide, tool descriptions, help) | **normal sentences**, capital and full stop | they are pages, not messages |
| 4 | line / entry / row | **line** = of the log or terminal; **row** = of a table; **entry** = item of a list in the inventory | this is most of today's use |
| 5 | must / needs | **must** = a value breaks a rule; **needs** = something is absent | "is needed" and "requires" go |
| 6 | choose / pick / select | **choose** targets and values; **select** = move the screen cursor, and SQL | "pick" (7 texts) goes |
| 7 | show / print / list | **show** = a person sees it; **print** = a command writes it out; **list** = the noun and `list_targets` | three different acts |
| 8 | "you" or "the user" when person and agent both read | **no pronoun**; if one is needed, **the user** | "you" would mean the agent |
| 9 | key or field, for a name in the inventory or JSON | **field** | "key" stays for the keyboard and key files |
| 10 | a login or token that stops working | **expired** or **revoked** | "ended" goes; these say why |

## 1. Rules of form

1. Start with a small letter. Names keep their own spelling (`PostgreSQL`, `MCP`, `KSPROXY_SSH`).
2. No full stop at the end of a one-sentence message.
3. A value goes in `"double quotes"`. A command, or a line to type, goes in `` `backticks` ``. Flags and field names are written as typed.
4. Join a reason and its fix with `;`. Join what and why with `:`. No `—`.
5. No contractions: "cannot", "does not".
6. Plurals: "1 rule", "2 rules", "0 rules". Never "(s)".
7. Units: `seconds`, `minutes`, `hours`, `days`, `bytes`, `KiB`, `MiB`, with a space. Short forms (`s`, `ms`, `B`) only in log and table columns.
8. Dates are `2026-01-31`. Times are `14:05:09`. Say "UTC" when a time is not local.
9. Key names: see [Fixed lists](#5-fixed-lists).
10. **Text from another program** (ssh, a database client, a server, an MCP server) is shown exactly as returned, with its codes. When your sentence quotes it, put it after a colon; a mark of its source that is there today stays (`ssh: <line>`, `[from the MCP server "<name>"]`).
11. **The user's own kinds:** their names and descriptions are shown as written. ksproxy's words around them follow this page.

## 2. The dictionary

### Things

| Use | One meaning | Not | Change | Right today |
|---|---|---|---|---|
| target | one thing in the inventory that ksproxy opens | endpoint, service (for a target) | 1 + 3 | "unknown target" |
| server | the machine or program a target reaches | | 0 | "the connection to the server failed" |
| host | a name or address of a machine | | 0 | "the host name was not found" |
| inventory | the ksproxy file that lists targets | config, settings (for this file) | up to 27 | "inventory not found: <file>" |
| project | an inventory with a name and its own session | profile, workspace | 0 | "no project has anything to open" |
| kind | the sort of a target | type (for a kind) | 0 | "unknown kind: <word>" |
| rule | one line of `allow` or `block` | pattern (only for `regex(...)` and log formats) | 0 | "this rule never allows anything" |
| allowlist | the list of allow rules | allow list, whitelist | 1 | "not on the allowlist for this target" |
| block rule | a rule of `block` | | 0 | "a block rule takes no ending" |
| port forward | a local port for the user; `portforward` only as a command or field | forward (alone) | up to 32 | "a port forward has no rules" |
| tunnel | the ssh route to a target | | 0 | "this kind cannot use a tunnel" |
| folder | a place that holds files | directory, dir | 11 | "folder is back" |

### States

| Use | One meaning | Not | Change | Right today |
|---|---|---|---|---|
| open | a target or port is ready for calls | live, alive | few | "the target is not open" |
| closed | a target, port or connection is shut | ended, gone | up to 3 ("gone") | "the shared connections are closed" |
| stopped | ksproxy or a program runs no more | ended, quit, killed, terminated | up to 6 | "the session stopped during the call" |
| up / down | the last check of a target passed / failed | | 0 | "<name> is up: reconnect?" |
| skipped | a target that did not open | | 0 | "SKIPPED <reason>" |
| running | a session or program is at work | live | few | "no session is running" |
| expired / revoked | a token or login no longer works (by time / by the user) | ended | 1 | "the token expired" |

### Actions

| Use | One meaning | Not | Change | Right today |
|---|---|---|---|---|
| **refused** | ksproxy did not run the call | not allowed, never allowed, blocked, denied, rejected, forbidden | 59 + 23 + 11 + 4 | "the allowlist for this target is empty, so every command is refused" |
| close | shut a target, port or connection | end | 72 hold "end"; most fall under PICK 2 | "stop ksproxy and close every target?" |
| stop | make ksproxy or a program stop | end, quit, kill, terminate, shut down | 6 | "stop it with Ctrl-C in its terminal" |
| run | carry out a command or call (verb only) | run (noun: say "session") | 5 | "could not run <program> --version" |
| forget | drop a saved secret | | 0 | "forgot <name>" |
| revoke | make a token stop working | | 0 | "the token was revoked" |
| delete / remove | take away a file / take an item out of a list | drop, clear | 2 | "remove one of them" |
| choose | take targets or a value (PICK 6) | pick | 7 | "choose another name" |
| show | let a person see | display | 0 | "the output could not be shown" |

### Failures and missing things

| Use | One meaning | Not | Change | Right today |
|---|---|---|---|---|
| cannot | it is never possible here | unable to, can't | 0 | "sqlplus cannot take this password" |
| could not | this try failed | failed to | 0 | "the call could not be read" |
| failed | a check, command or call did not succeed | | 0 | "the check failed" |
| unknown | a word that ksproxy does not know | | 0 | "unknown command: <word>" |
| not found | looked for a named thing, none is there | no such | 4 | "kubeconfig not found: <file>" |
| is not set | a variable or field has no value | | 0 | "<name> is not set" |
| needs | something required is absent (PICK 5) | is needed, requires | up to 17 | "expose needs --listen HOST:PORT" |
| must | a value breaks a rule (PICK 5) | has to, should | 0 | "command must be a string" |
| does not answer | no answer now ("did not answer" for one try) | is not answering, unreachable | up to 12 | "the kubectl proxy of the forwards does not answer" |
| timed out after <n> seconds | the time limit passed | took longer than, did not finish within, in time | up to 10 | "timed out after <n>s" (write "seconds") |
| cut | output shortened by a limit | left out, truncated, shortened | up to 7 | "the answer of the MCP server was cut off" |
| hidden / not shown | a secret is replaced / a part is not text | redacted | 0 | "<n> bytes, not shown" |

### People and programs

| Use | One meaning | Not | Change | Right today |
|---|---|---|---|---|
| agent | the program that calls the tools | assistant, model | 0 | "the agent cannot use it" |
| reviewer | the model that judges a command | model | 4 | "reviewer timed out" |
| client | a database or queue program that ksproxy starts | client (for an agent) | 0 | "the client <name> was not found" |
| program | any other program ksproxy starts | | 0 | "program <name> was not found on PATH" |
| you | the person, in texts only a person reads | the owner, the user | 4 ("owner") | "Ctrl-C closes every port" |
| the user | the person, in texts the agent reads | the owner | (in the 4) | "say so and ask the user" |
| answer | what a server or reviewer sends back | reply, response | 19 | "the server answered" |
| output | what a program prints | result | up to 23, mostly database rows | "Output is cut at <n> KiB" |

### Secrets

| Use | One meaning | Not | Change | Right today |
|---|---|---|---|---|
| secret | a value ksproxy keeps and hides | | 0 | "looks like a secret" |
| credential | the login part of a target | | 0 | "Do not print credentials you happen to find" |
| password, token, passphrase | that exact thing; "token" alone is the network token | | 0 | "wrong passphrase" |
| store | the encrypted place of saved secrets | vault (except the folder path) | 4 | "the store is locked: the keychain cannot be reached here" |
| variable | an environment variable | env var | 4 ("env var") | "must be the name of an environment variable" |
| key file | a file with a private key | | 0 | "key file" |
| field | a name in the inventory or JSON (PICK 9) | key | up to 16 | "the request has an unknown field <name>" |

### The log and the page

| Use | One meaning | Not | Change | Right today |
|---|---|---|---|---|
| log | the record of calls and events ("audit log" is allowed) | history (for the log) | 2 | "written to an audit log" |
| line | one line of the log or terminal (PICK 4) | entry | part of 33 | "The log lines as a pattern of fields" |
| row | one row of a table (PICK 4) | | 0 | "this row is no longer kept" |
| entry | one item of a list in the inventory (PICK 4) | | 0 | "must name an entry of \"reviewers\"" |
| session | what `ksproxy start` keeps running | run (noun) | 5 | "no session is running" |
| call | one use of a tool by the agent | | 0 | "the call could not be read" |
| command / statement / request | what is run on a shell / a database / HTTP | | 0 | "only one statement is allowed" |

## 3. Words with two meanings

| Word | Keeps the word | Word for the other meaning |
|---|---|---|
| key | a keyboard key; a key file | **field** for a name in the inventory or JSON |
| token | the network token and login tokens | **word** for a part of a rule ("the last word") |
| client | a database or queue program | **agent**, or "MCP client" when the protocol is meant |
| session | the ksproxy session | **database session**, always with "database" |
| run | the verb: run a command | **session** for one `ksproxy start` |
| closed | a shut target, port or connection | **refused** for a flag or path that stays forbidden ("keeps secrets closed") |
| open | a ready target or port | **allow** for a rule ("never opens anything" becomes "never allows anything") |
| entry | an item of a list in the inventory | **line** for the log; **step** for a part of `init` |
| host | a machine address | "HTTP Host header" when the header is meant |
| model | the model inside the reviewer (the `model` field) | **reviewer** for who approves or refuses |
| left out | a target that was not taken | **cut** for output |

## 4. Fixed forms

| Kind | Template |
|---|---|
| error | `<what is wrong>[: <value>][; <fix>]`, with `<where>: ` in front for a file |
| refusal | `<what> is refused[ here]: <why>` |
| warning | `WARN <what>[: <reason>]` |
| note | `<fact>`; `note: <fact>` when it stands among results |
| question | `<question>? (y/n)` or `<name> (hidden, Enter to skip): ` |
| status line | `<STATUS> <name>: <detail>` |
| fix hint | `; run \`<command>\` to <result>` or `; type \`<word>\` to <result>` |

Real texts of today, rewritten.

| Kind | Before | After |
|---|---|---|
| error | socket path too long (<n> bytes, limit <m>): <path>; set KSPROXY_STATE_DIR to a shorter directory | socket path too long (<n> bytes, at most <m>): "<path>"; set KSPROXY_STATE_DIR to a shorter folder |
| error | inventory not found: <file>; run: <command> | inventory not found: "<file>"; run \`<command>\` |
| error | <name>: the command failed (its output did not end) | "<name>": the command failed (its output did not close) |
| refusal | a GET or HEAD request with a body is not allowed | a GET or HEAD request with a body is refused |
| refusal | the command <name> is not allowed here: <why> | the command "<name>" is refused here: <why> |
| refusal | this target is being connected again by the owner; try again in a moment | refused while the user connects this target again; try again in a moment |
| warning | WARNING: <kind> "<target>": <warning> | WARN <kind> "<target>": <warning> |
| warning | WARNING: <warning> | WARN <warning> |
| warning | WARN a helper of an earlier run may still run: <names> | WARN a helper of an earlier session may still run: <names> |
| note | closed <n> proxy process(es) left by an earlier run | closed <n> proxy processes left by an earlier session ("1 proxy process") |
| note | the connection is gone | the connection is closed |
| note | note: ksproxy check does not connect, so it cannot tell … | unchanged: it already fits |
| question | stop ksproxy and close every target? y/n | stop ksproxy and close every target? (y/n) |
| question | <name> is up: reconnect? y/n | "<name>" is up: reconnect? (y/n) |
| question | Choose (numbers like 1,3 or "all", empty for none): | choose (numbers like 1,3 or "all", empty for none): |
| status line | <n> calls: <n> ok, <n> failed, <n> denied | <n> calls: <n> ok, <n> failed, <n> refused |
| status line | DENIED: <reason> | unchanged: the status word stays; the reason follows this page |
| status line | SKIPPED <reason> | unchanged |
| fix hint | no session — run: <command> | no session is running; run \`<command>\` |
| fix hint | no token yet: run ksproxy expose to make one | no token yet; run \`ksproxy expose\` to make one |
| fix hint | the token expires on <day>; type new-token to replace it | the token expires on <day>; type \`new-token\` to replace it |

## 5. Fixed lists

**Never changed (your rule).**

| Frozen | What it is |
|---|---|
| exit codes | 0, 1, 2, and the code of a program that ksproxy ran |
| status words | those in the table below, and `exit <n>` |
| HTTP codes, JSON-RPC error codes, system codes | such as `404`, `-32602`, `EADDRINUSE` |
| JSON log | field names and their values (see PICK 1 for `short` and `reason`) |
| names | event names, MCP tool names and argument names |
| what another program returns | the text and codes of a server, a client program, ssh, an MCP server; also ksproxy's rendering of an answer in that program's form, such as redis `(nil)` |

Also kept, as my addition and not your words: command names and flag names such as `--denied`.

**Other fixed lists.**

| List | Values |
|---|---|
| status of a target or session | `OPENING` `UP` `DOWN` `SKIPPED` `WARN` `REVIEW` `REOPEN` `STARTED` `READY` `EXPOSED` `CLOSING` `CLOSED` |
| status of a call | `ok` `DENIED` `ERROR` `TIMEOUT` `exit <n>`, or the web code |
| status of a check | `OK` `WARN` `FAIL` |
| prefixes | `WARN ` (never `WARNING:`), `note: `, `error: ` (a command that stops), `usage: `, `ksproxy: ` (unexpected error), `ksproxy install: ` |
| key names | `Enter` `Esc` `Tab` `Space` `PgUp` `PgDn` `Home` `End` `Ctrl-C` `↑↓`, and a letter as typed |
| units | see rule 7 |
| section labels | those of `src/web/page/words.js`: titles start with a capital, values do not |

## 6. Exceptions

The first list that a word test would carry. Frozen things are **not** here: the test leaves them out by rule.

| Allowed | Where |
|---|---|
| "end" for a place ("at the end", "ends with", "line end", "end of input") and "ending" | rules and texts (PICK 2) |
| `End` | the keyboard key |
| "block", "block rule" | the `block` list and its rules (not "blocked") |
| "type" | JSON and SQL types |
| "key" | a keyboard key, a key file, `+key:` |
| "config", "configuration", "settings" | those of another program: "client configuration", "cluster settings", `kind: Config`, `clientConfig` |
| "require" | the value of `"tls"`, and words of a browser policy |
| `EXIT` `QUIT` `KILL` `CANCEL` `DROP` | words of a database client |
| SQL, shell and script text inside the code | `kinds/mongodb/script.js`, the SQL of `kinds/oracle`, the shell lines of `kinds/ssh/askpass.js` |

## 7. Step 1 as it would be built

**Step 1 only adds. It rewrites no text.** Today's failures go on a list of known ones, and the list may only shrink. Rewriting comes surface by surface in steps 2 to 9. I advise this: the diff stays small, no existing test or quoted text changes, and new texts follow the rules from the first day.

| Add | What it is |
|---|---|
| `docs/LANGUAGE.md` | this page, with a contents list and a line in `docs/README.md` |
| `test/language.test.js` | reads `src/` and `bin/`, fails on a word not to use |
| `test/language-words.js` | the words, the frozen rules and the exceptions of section 6, each with its reason |
| `test/language-known.json` | today's failures, as file and text (no line numbers) |

- **It fails on:** a new failing text; an entry of the known list that no longer fails (so the list must shrink); and more known entries than a number written in the test. A person can still raise that number: review has to see it.
- **What it reads:** every string and template of two or more words in ksproxy's code. What a program returns while ksproxy runs is never read.
- **Left out by rule, not by list:** status words in capitals, flags, names with `_` (events, tools, arguments), exit, HTTP and system codes, and a text that is compared with another program's output (`includes`, `startsWith`, `endsWith`, `indexOf`, `split`). One-word values and field names are left out by the two-word rule. A comparison made with a regular expression is not read either. If PICK 1 is "no", the `short` and `reason` texts also need a rule.
- **Parser:** its own small reader of about 60 lines. No new dependency and no internal Node flag. Node has no public JavaScript parser. Checked against the parser inside Node on today's code: of 3,299 texts it missed 3 and read 3 in excess. **[measured]** A new kind of syntax could fool it.
- **Forms it checks:** "(s)", `WARNING:`, contractions. It cannot check the first letter, full stops or quotes, because it does not know which strings are messages.
- **It does not see:** one-word texts (labels, status words), a phrase split over two pieces joined by `+`, `site/install.sh`, a new synonym that nobody listed, or two texts that say one thing.

### Day one

`node research/draft-test.cjs` (a trial of this test with the words above): **230 failing places, 220 entries** on the known list, of 3,275 texts read.

| Surface | Entries | Step |
|---|---|---|
| refusals of calls | 87 | 7 |
| cli output | 82 | 9 |
| agent guide | 20 | 8 |
| web page | 10 | 5 |
| cli errors | 8 | 6 |
| MCP to agent | 5 | 8 |
| screen | 4 | 3 |
| doctor | 2 | 4 |
| other (not a text of `messages.json`) | 2 | |

By word (one entry can hit two): refused 98, end 26, answer 17, "(s)" 16, config 15, time 10, does not answer 10, needs 9, folder 6, cut 5, not found 5, owner 4, reviewer 3, `WARNING:` 2, quit or kill 2, endpoint 1, allow list 1.

The trial leaves out the picks that no word test can see (4, 7, 8, 9) and "pick" (6). The counts in section 2 are higher, because they ignore the exceptions.
