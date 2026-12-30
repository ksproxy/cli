# The words and forms of ksproxy

Open this page before you write a message. It gives the words to use and the form of each text.

> [!IMPORTANT]
> **What another program returns, and every code, is never changed by this page.** It rules only the sentences that ksproxy writes itself. The full list is in [Fixed lists](#fixed-lists).

Texts written before this page are reworded step by step. Until then some of them differ from it.

**Contents**

- [Rules of form](#rules-of-form)
- [The dictionary](#the-dictionary)
- [Words with two meanings](#words-with-two-meanings)
- [Fixed forms](#fixed-forms)
- [Fixed lists](#fixed-lists)
- [The one list of texts](#the-one-list-of-texts)
- [How the test holds this](#how-the-test-holds-this)

## Rules of form

A message is a short text. It is an error, a refusal, a warning, a note, a question, a status or a hint.

1. **Small first letter.** Names keep their own spelling: `PostgreSQL`, `MCP`, `KSPROXY_SSH`.
2. **No full stop** at the end of a message of one sentence.
3. **Quotes and commands.** Put a value in `"double quotes"` (the name of a secret stands bare, like in the fixed line `remembered NAME, …`), and a name that stands inside a sentence; a label in front of a line stays bare, and so does a phrase that names a thing, such as `the tunnel of web1`. In a text printed to a terminal, a command or a word to type stands bare, ready to copy. Backticks are for the agent guide, tool descriptions, help pages and documents.
4. **Joins.** Put `;` between a reason and its fix, and `:` between what and why. Do not use a long dash.
5. **Full words.** Write `cannot` and `does not`, with no contractions.
6. **Plurals.** Write `1 rule`, `2 rules` and `0 rules`, never `rule(s)`.
7. **Units.** Write `seconds`, `minutes`, `hours`, `days`, `bytes`, `KiB` and `MiB`, after a space. Short ones (`s`, `ms`, `B`) stand only in columns of the log or a table.
8. **Dates and times.** Write `2026-01-31` and `14:05:09`. Say `UTC` when a time is not local.
9. **Both readers.** When a person and an agent both read a text, use no pronoun. If a sentence needs one, write `the user`.
10. **Another program's text.** Show it exactly as returned, with its codes. When your sentence quotes it, put it after a colon. Keep the mark of its source, such as `ssh: ` or `[from the MCP server "web1"]`.
11. **The user's own kinds.** Show their names and descriptions as written.

**Long texts** are pages, not messages: the agent guide, tool descriptions and help descriptions. Write them in normal sentences, with a capital and a full stop. The words of this page still hold there.

## The dictionary

One word has one meaning. An example is a text of ksproxy, with `<x>` for a part that it fills in.
An example shows the word, not yet the form.

### Things

| Use | It means | Not | Example |
|---|---|---|---|
| target | one thing in the inventory that ksproxy opens | endpoint, service | `unknown target` |
| server | the machine or program that a target reaches | | `the connection to the server failed` |
| host | a name or address of a machine | | `the host name was not found` |
| inventory | the ksproxy file that lists targets | config, configuration, settings | `inventory not found: "<file>"` |
| project | an inventory with a name and its own session | profile, workspace | `no project has anything to open` |
| kind | the sort of a target | type | `unknown kind: <word>` |
| rule | one line of `allow` or `block` | pattern (only for `regex(...)` and log formats) | `this rule never allows anything` |
| allowlist | the list of allow rules | allow list, whitelist | `not on the allowlist for this target` |
| block rule | a rule of `block` | | `a block rule takes no ending` |
| port forward | a local port for the user (`portforward` only as a command or field) | forward alone | `a port forward has no rules` |
| tunnel | the ssh route to a target | | `this kind cannot use a tunnel` |
| folder | a place that holds files | directory, dir | `folder is back` |
| field | a name in the inventory or in JSON | key | `the request has an unknown field <name>` |

### States

| Use | It means | Not | Example |
|---|---|---|---|
| open | a target or port is ready for calls | live, alive | `the target is not open` |
| closed | a target, port or connection is shut | ended, gone | `the shared connections are closed` |
| stopped | ksproxy or a program runs no more | ended, quit, killed, terminated | `the session stopped during the call` |
| up, down | the last check of a target passed, or failed | | `<name> is up: reconnect?` |
| skipped | a target that did not open | | `SKIPPED <reason>` |
| running | a session or a program is at work | live | `no session is running` |
| expired, revoked | a token or login no longer works: by time, or by the user | ended | `the token expired` |

### Actions

| Use | It means | Not | Example |
|---|---|---|---|
| refused | ksproxy did not run the call | not allowed, never allowed, not permitted, blocked, blocks, denied, rejected, rejects, forbidden | `the allowlist for this target is empty, so every command is refused` |
| close | shut a target, a port or a connection | end | `stop ksproxy and close every target?` |
| stop | make ksproxy or a program stop | end, quit, kill, terminate, shut down | `stop it with Ctrl-C in its terminal` |
| run | carry out a command or a call (a verb, not a noun) | | `could not run <program> --version` |
| choose | take targets or a value | pick | `choose another name` |
| select | move the cursor on a screen; also the SQL word | | `↑↓ select` |
| show | let a person see | display | `the output could not be shown` |
| print | a command writes something out | | `the command printed nothing` |
| list | a set of things, and the tool `list_targets` | | `Call list_targets first` |
| forget | make ksproxy no longer remember a saved secret | | `forgot <name>` |
| revoke | make a token stop working | | `the token was revoked` |
| delete, remove | take away a file, or take an item out of a list | drop, clear | `remove one of them` |

### Failures and missing things

| Use | It means | Not | Example |
|---|---|---|---|
| cannot | it is never possible here | unable to | `sqlplus cannot take this password` |
| could not | this try failed | failed to | `the call could not be read` |
| failed | a check, a command or a call did not succeed | | `the check failed` |
| unknown | a word that ksproxy does not know | | `unknown command: <word>` |
| not found | a named thing was looked for, and none is there | no such | `kubeconfig not found: <file>` |
| is not set | a variable or field has no value | | `<name> is not set` |
| needs | something required is absent | is needed, requires | `expose needs --listen HOST:PORT` |
| must | a value breaks a rule | has to, should | `command must be a string` |
| does not answer | no answer now (`did not answer` for one try) | is not answering, not reachable, unreachable | `the kubectl proxy of the forwards does not answer` |
| timed out after | the time limit passed | took longer than, did not finish within, answered in time | `timed out after <n>s` (write `seconds`) |
| cut | output that a limit made shorter (`left out` is for a target not taken) | was left out, truncated, shortened | `the answer of the MCP server was cut off` |
| hidden, not shown | a secret is replaced, or a part is not text | redacted | `<n> bytes, not shown` |

### People and programs

| Use | It means | Not | Example |
|---|---|---|---|
| agent | the program that calls the tools | assistant, model | `a port forward has no rules, since the agent cannot use it` |
| reviewer | the model that judges a command | model, as in `model refused`, `model approved`, `model only` | `reviewer timed out` |
| client | a database or queue program that ksproxy starts | | `the client <name> was not found` |
| program | any other program that ksproxy starts | | `program <name> was not found on PATH` |
| you | the person, in a text that only a person reads | the owner | `you can close this tab` |
| the user | the person, in a text that the agent reads | the owner | `say so and ask the user` |
| answer | what a server or a reviewer sends back | reply, response | `reviewer answer too large` |
| output | what a program prints | | `the ping printed more than the output limit` |

### Secrets

| Use | It means | Not | Example |
|---|---|---|---|
| secret | a value that ksproxy keeps and hides | | `looks like a secret` |
| credential | the login part of a target | | `Do not print credentials you happen to find` |
| password, token, passphrase | that exact thing (`token` alone is the network token) | | `wrong passphrase` |
| store | the encrypted place of saved secrets | vault (except in a folder path) | `the store is locked` |
| variable | an environment variable | env var | `must be the name of an environment variable` |
| key file | a file with a private key | | `key file` |

### The log and the page

| Use | It means | Not | Example |
|---|---|---|---|
| log | the record of calls and events (`audit log` too; the rules history is a record of its own) | history | `written to an audit log` |
| line | one line of the log or of a terminal | entry | `the log lines as a pattern of fields` |
| row | one row of a table | | `At most <n> rows per result` |
| entry | one item of a list in the inventory | | `must name an entry of "reviewers"` |
| session | what `ksproxy start` keeps running | run | `no session is running` |
| call | one use of a tool by the agent | | `the call could not be read` |
| command, statement, request | what runs in a shell, on a database, or over HTTP | | `only one statement is allowed` |

## Words with two meanings

| Word | It keeps this meaning | For the other meaning, write |
|---|---|---|
| key | a keyboard key, a key file | **field**, for a name in the inventory or JSON |
| token | the network token and login tokens | **word**, for a part of a rule |
| client | a database or queue program | **agent**, or `MCP client` for the protocol |
| session | the ksproxy session | **database session**, always with `database` |
| run | the verb: run a command | **session**, for one `ksproxy start` |
| closed | a shut target, port or connection | **refused**, for a flag or a path that no rule can open |
| open | a ready target or port | **allow**, for a rule: it never allows anything |
| entry | an item of a list in the inventory | **line** for the log, **step** for a part of `init` |
| host | a machine address | `HTTP Host header`, for the header |
| model | the model behind the reviewer (the field `model`) | **reviewer**, for who approves or refuses |
| `end` | a place (`at the end`, `ends with`) and the `ending` of a rule | **close** or **stop**, for the action |

## Fixed forms

| Kind | Form |
|---|---|
| error | `<what is wrong>: <value>; <fix>`, with `<where>: ` in front for a file |
| refusal | `<what> is refused: <why>` |
| warning | `WARN <what>: <reason>` |
| note | `<fact>`, or `note: <fact>` between results |
| question | `<question>? (y/n)`, or `<name> (hidden, Enter to skip): `; on the screen of `start --interactive`, see below |
| status line | `<STATUS> <name>: <detail>` |
| hint | `; run <command> to <result>` |

The bottom line of the screen of `start --interactive` is one short row, cut at the width of the window. There:

- **A question** ends `y/n`, with no brackets: `stop ksproxy and close every target? y/n`.
- **The hidden question** reads `NAME (typed hidden): `.
- **The name of a target** in its question stays bare: `web1 is up: reconnect? y/n`.
- **A key on the keys bar** keeps its small letter, also a key name: `tab switch`.
- **The size in a box** keeps the unit of the log: `size: out 12B, err 0B`.

Write a new text as on the right.

| Kind | Not so | So |
|---|---|---|
| error | ``Inventory not found - db1.json.`` | ``inventory not found: "db1.json"; run ksproxy init to write one`` |
| error | ``Failed to open the directory.`` | ``folder could not be read: "/srv/web1"`` |
| refusal | ``the command exec is not allowed`` | ``the command "exec" is refused: no rule allows it`` |
| warning | ``WARNING: rules history (write failed)`` | ``WARN could not write the rules history: <reason>`` |
| note | ``Closed 1 proxy process(es).`` | ``closed 1 proxy process`` |
| question | ``web1 is up, reconnect? y/n`` | ``"web1" is up: reconnect? (y/n)`` |
| status line | ``web1 - FAIL - no answer`` | ``FAIL web1: it does not answer`` |
| hint | ``No session — start one!`` | ``no session is running; run ksproxy start to open one`` |

## Fixed lists

**Never changed by this page:**

| What | Such as |
|---|---|
| exit codes | `0`, `1`, `2`, and the code of a program that ksproxy ran |
| status words | those of the next table, and `exit <n>` |
| HTTP, JSON-RPC and system codes | `404`, `-32602`, `EADDRINUSE` |
| the JSON log | the names of its fields and their code values |
| names | events, MCP tools and arguments, commands and flags such as `--denied` |
| lines that scripts wait for | `Leave this running. Ctrl-C closes every port.` of `ksproxy portforward`; `remembered NAME, …`, `secret NAME, …, remembered …` and the hidden questions of `ksproxy secrets` and of the store; the hidden paste prompt of the MCP browser login; `Leave this running. Ctrl-C closes every connection.`, `Web page: <address>   (only on this machine, ends with this start)` and `Session folder: <folder>`, of `ksproxy start`; `N of M targets OK`, of `ksproxy doctor` and `validate`, and `N of M port forwards OK`, of `ksproxy doctor`, also for one |
| the line a person copies from | `Connect your agent (once): <command>` |
| the commands that fix who can change a file, which a person copies | `sudo chown $(id -un) PATH`, and `chmod g-w`, `o-w` or `go-w PATH`, with or without `sudo` |
| two `error` texts of the web page's HTTP API, which a program receives, the second also as a running start answers it | `not allowed`, `no such target in this start` |
| a reason that scripts read as a word | `terminated`, after `CLOSING` |
| what another program returns | the text and codes of a server, a client program, ssh or an MCP server |
| an answer in its own form | what ksproxy shows as that program does, such as `(nil)` of redis |

The fields `short` and `reason` of the log hold sentences of ksproxy. Their words follow this page.

**Status words, prefixes and key names:**

| List | Values |
|---|---|
| status of a target, a port or a session | `OPENING` `OPEN` `UP` `DOWN` `SKIPPED` `WARN` `REVIEW` `REOPEN` `STARTED` `READY` `EXPOSED` `CLOSING` `CLOSED` |
| status of a call | `ok` `DENIED` `ERROR` `TIMEOUT` `exit <n>`, or the web code; `LIST` for `list_targets` |
| answer to the agent | `REFUSED` |
| answer of `ksproxy check` | `ALLOWED` `DENIED` `NOT ON THE ALLOWLIST` |
| status of a check | `OK` `WARN` `FAIL` |
| prefixes | `WARN ` (not `WARNING:`), `note: `, `error: ` (a command that stops), `usage: `, `ksproxy: ` (an unexpected error), `ksproxy install: ` |
| key names | `Enter` `Esc` `Tab` `Space` `PgUp` `PgDn` `Home` `End` `Ctrl-C` `↑↓`, and a letter as typed |
| labels of the page | those of `src/web/page/words.js`: a title starts with a capital, a value does not |

The log shows a refused call as `DENIED`, and `ksproxy check` answers `DENIED` too.
The answer to the agent starts with `REFUSED` when a rule, the reviewer or the session refuses.
An answer for invalid arguments or an unknown name has no `REFUSED`.
The summary of a session counts refused calls as `denied`: that word stays too.

## The one list of texts

Many texts have a name in a list of `src/texts/`: those of the files that `test/texts.test.js` lists in `SURFACE`.
Of the screen, those are the files of `src/start/screen/` but `term.js` and `history.js`, which hold no text that the screen shows: the reason its input closed, an error of the code and the id of an old row.
The help page is a list of its own, which `src/cli/cli.js` prints.

| List | File | Holds |
|---|---|---|
| `STATUS_TEXTS`, `FIXED_TEXTS` | `src/texts/status.js` | the log lines and the status rows; `FIXED_TEXTS` also holds the lines of `ksproxy secrets` that scripts read and the hidden questions of `secrets` and of the store |
| `SCREEN_TEXTS`, `SCREEN_LABELS` | `src/texts/screen.js` | the screen of `start --interactive`: bars, boxes, counts, questions, hints and notes; `SCREEN_LABELS` holds its titles and headings, which may start with a capital |
| `DOCTOR_TEXTS` | `src/texts/doctor.js` | the rows of `ksproxy doctor` and the check results of the shared engines |
| `VALIDATE_TEXTS` | `src/texts/validate.js` | the rows of `ksproxy validate` |
| `VALUE_TEXTS`, `BRACES` | `src/texts/values.js` | the refusals of a wrong value in an entry or a field of an inventory; `BRACES` holds the two braces that such a text shows |
| `RULE_TEXTS` | `src/texts/rules.js` | the errors and warnings of the rules of an inventory |
| `SECRET_TEXTS` | `src/texts/secrets.js` | why a secret could not be had, and how to replace one that a server refused |
| `SHARED_TEXTS` | `src/texts/shared.js` | messages that several kinds share |
| `REASON_TEXTS` | `src/texts/reasons.js` | refusals and run-time reasons of the engines, the rules, the server and the port forwards |
| `KIND_TEXTS` | `src/texts/kinds.js` | messages of the kinds ssh, kubernetes, local, http, command, elasticsearch, kafka and cassandra |
| `SERVICE_TEXTS` | `src/texts/services.js` | messages of the database, queue and MCP kinds |
| `INVENTORY_TEXTS`, `INVENTORY_FIXED` | `src/texts/inventory.js` | the errors of an inventory file as a whole: it cannot be read, its JSON or shape is wrong, others can change it, a port of another project, its CA files, and the frame of a kind of its own; `INVENTORY_FIXED` holds the commands that fix who can change a file |
| `HELP_TEXTS` | `src/texts/help.js` | the page of `ksproxy --help` and the usage lines; a long text |
| `WORDS`, `PROJECT_ERRORS`, `SHARED` | `src/web/page/words.js` | the words of the web page, the two project errors that the server sends to it, and the two sentences that `--help` shares with the Commands screen |
| `CLI_TEXTS`, `CLI_LABELS` | `src/texts/cli.js` | the errors and outputs of `init`, `status`, `list`, `check`, `log`, `token`, `expose`, `mcp-template`, `secrets`, `portforward`, `reconnect`, the store and the pickers, and of the flags of commands; `CLI_LABELS` holds the titles of the pickers, which start with a capital |
| `COMMANDS` | `src/web/page/commands.js` | the Commands screen of the web page; its sentences are a long text |

The browser loads the two files of the page as they are, so they are not in `src/texts/`. Their texts are read by name, not by `sayText`. `test/web-page-safety.test.js` draws every screen and popup and fails on any shown text, title or `aria-label` outside the command and rule boxes that is not of these two files or of the data.

Three texts that still fail the word test are in `test/language-known.json`: the long line of the agent guide of kafka about its options (`has no such option`), the short reason `config pattern or credential refused` of a redis target, and a comment of the shell script in `src/kinds/ssh/askpass.js`.

Not in a list: the long texts that the agent reads, which are the agent guide and the tool descriptions and stay where they are made; a message of a kind, an engine, a rule or the server whose words did not change when its file was reworded; the errors of a mistake of the code itself; `a program name`, which fills a hole of a kubeconfig text in `src/secrets/secret-file.js`; and the words still written in `src/secrets/credentials.js`, such as `the tunnel of ` and the `write …` forms of an old field. A file with such a text is not in `SURFACE`, so only the word test reads it.

The code of a listed file prints one with `sayText(name, values)` and writes no text of its own, but for the exceptions that `test/texts.test.js` lists in `NOT_IN_THE_LIST`, each with its reason. That list may only shrink. More surfaces move there step by step.

- A hole is `{name}`. A plural is `{n} {n|call|calls}`.
- There is no optional part: write two entries.
- A line of the table above that is never changed stands in `FIXED_TEXTS` or `INVENTORY_FIXED`; the others in the list of their surface.

`test/texts.test.js` fails when a listed file writes a text of its own, when an entry is not used, and when an entry has a capital first letter (but in `SCREEN_LABELS` and `CLI_LABELS`), a full stop at its end or a backtick. Two forms pass: a first word `Node.js`, a name that is written with a capital, and an end in `...`, the dots of a rule. Of the help it checks only the holes. It does not see a text of one word: an entry of one word is for a reviewer to check.

## How the test holds this

`test/language.test.js` runs with `npm test`.

**What it reads.** Every string and template of two or more words, in every `.js` file of `src/` and `bin/`. A new file is read without anyone adding it. What a program returns while ksproxy runs is never read.

**What it fails on:**

- **Words.** These words of the "Not" columns, in their usual forms:
  - `not allowed`, `never allowed`, `not permitted`, `cannot be allowed`, `disallow`, `deny`, `reject`, `forbid`, `blocked`, `blocking`, `blocks`
  - `end`, `quit`, `kill`, `terminate`, `shut down`, `endpoint`, `config`, `configuration`, `settings`
  - `allow list`, `whitelist`, `directory`, `dir`, `reply`, `response`, `respond`, `assistant`, `the owner`
  - `unable to`, `fail to`, `no such`, `is needed`, `is required`, `requires`, `has to`
  - `took longer than`, `did not finish within` or `in`, `answered in time`
  - `was left out`, `truncated`, `shortened`, `is not answering`, `not reachable`, `unreachable`, `env var`
  - `model refused`, `model approved`, `model only`, `pick`, `display`, `redacted`, `alive`, `workspace`
- **Forms.** `(s)`, `WARNING:`, contractions and the long dash.

**What it leaves out by rule:** status words in capitals, flags, names with `_`, and exit, HTTP and system codes.
Also the `denied` count in the summary of a session.

**What it takes for another program's words.** A text given to `includes`, `startsWith`, `endsWith`, `indexOf`, `lastIndexOf`, `split` or `has`. Also a text after `==`, `===`, `!=`, `!==` or `case`.

**Where it sees that it cannot follow the code,** it fails with the file and the line. It does not read a `/` after `}`, so that fails too.

**The known list.** `test/language-known.json` holds the texts that failed when the test was written.

- A new failing text fails the test. Reword it.
- A listed text that no longer fails must leave the list. Take its line out, and lower the number in the test.
- The number in the test must be the number of entries, no more and no less.
- A renamed file shows each of its entries twice: as new, and as gone. Change the path in the list.

**What a reviewer checks,** because the test cannot:

- **Words with another right meaning:** `service`, `type`, `pattern`, `key`, `profile`, `gone`, `live`, `drop`, `clear`.
- **More such words:** `should`, `vault`, `history`, `entry`, `run`, `model`, `forward`, `in time`, `the user`.
- **Forms:** the first letter, a full stop, quotes, units, dates and `(y/n)`.
- **Meaning:** a new synonym that nobody listed, or two texts that say one thing.
- **The list:** one entry swapped for another, and a second copy of a listed text in the same file.
- **Not read:** a text of one word, a phrase split by `+`, and `site/install.sh`.
- **Rare code:** the reader is no full parser, so it may misread a rare form without failing.
- **False alarms:** a comparison written as `'x' === value`, or made with a regular expression.

**Exceptions.** Each is in `test/language-words.js` with its reason.

| Allowed | When |
|---|---|
| `at the end`, `ends with a space`, `end of input`, `end of each stream`, `ends the name at`, `its end is not shown`, `line end` and their like | they name a place in a text, a line, a path, a name or a stream |
| `takes no ending`, `an ending is written`, `ending +key`, `ending of a rule` and their like | the part of a rule after its words |
| `kind: Config`, the `"config"` command, `auth-provider.config` | a word or a path of kubectl, as written |
| `no client configuration`, `cluster settings`, `global settings`, `a configuration or a property` and their like | what a client, a cluster or a database keeps as its own, and what a Kafka option names |
| `ssh settings`, in two entries of `src/texts/values.js` | what ssh takes after `-o`; only the whole text of the entry is left out |
| `ksproxy configuration folder` | the folder of ksproxy that holds the inventory |
| `QUIT`, `KILL`, `CONFIG`, `CLIENT REPLY`, `DIRECTORY` | words of a database client, of SQL or of redis |
| `blocking command`, alone | what redis calls a command that waits for data |
| `ok, <n> failed, <n> denied` | the count of the `DENIED` calls in the summary of a session |
| `Web page: <address>   (only on this machine, ends with this start)`, the whole line | scripts wait for it |
| `the address the browser ended on (hidden)` | a hidden prompt of the MCP browser login, which is a fixed line |
| `q quit` | the word beside the key `q` on the keys bar of the screen |
| `Settings`, the title of a panel of the web page | the owner keeps this name; it shows the fields of a target |
| `not allowed` in `src/web/server.js`, `no such target in this start` in `src/web/tester-route.js` and in `src/rules/rule-tester.js` | `error` texts of the HTTP API, which a program receives; only that text in that file |
| `kill -KILL "$PPID"`, SQL and script text | a program that another tool runs |

**To add an exception:**

1. Add it to `test/language-words.js`, with the reason it is right.
2. Add to `test/language.test.js` a sentence that passes only because of it.
3. Add its row to the table above.
