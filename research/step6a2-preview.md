# Step 6a-2 preview: secrets, portforward, reconnect, pickers

A preview for the owner. Nothing is built. This file is removed before any merge.
Base: origin/main `ab12ce74`. `<x>` is a part that ksproxy fills in.

## A. What 6a-2 holds

The counts are of distinct texts, read by hand, so take them as close, not exact.

| File | Texts | Move and reword | Move unchanged | Fixed wording |
|---|---|---|---|---|
| `src/secrets/secrets-cli.js` | 22 | 5 | 13 | 4 (also move) |
| `src/secrets/vault-access.js` (store questions and errors) | 17 | 1 | 13 | 3 (also move) |
| `src/cli/portforward-cli.js` | 20 | 5 | 14 | 1 (also moves) |
| `src/ports/owner-ports.js` | 1 left to move | 0 | 1 | 0 |
| `src/cli/reconnect-cli.js` | 8 | 6 | 2 | 0 |
| `src/inventory/select.js`, `src/cli/terminal.js` | 4 | 1 | 3 | 0 |
| picker titles of `src/start/start.js` | 3 | 1 | 2 | 0 |
| `countNoun` of the kinds, and `port(s)` | 19 | 19 | 0 | 0 |

- **SURFACE** gains `secrets-cli.js`, `vault-access.js`, `portforward-cli.js`,
  `reconnect-cli.js`, `select.js`, `terminal.js`.
- **One code text:** `Symbol('the terminal failed')` in `vault-access.js` becomes a one-word
  description, so that `NOT_IN_THE_LIST` does not grow.

## B. Every text that would change

Exit codes, streams and the order of lines do not change.
**Seen by:** all are seen by a **person**. No script in the repository waits for one.
The **agent** can get none as written, but see the last row of the store.

Rules: **Q** typed values and paths in double quotes. **J** `;` between a reason and its fix.
**W** session, not start; stop, not end. **C** chosen, not selected. **S** one thing, one text.
**D** no long dash. **P** real plurals. **T** the dictionary (target, key names).

| File | Today | After | Rule |
|---|---|---|---|
| secrets-cli | `<name> is not remembered` | `"<name>" is not remembered` | Q |
| secrets-cli | `forgot <name>` | `forgot "<name>"` | Q |
| secrets-cli | `a damaged entry: vault/<file>` | `a damaged entry: "vault/<file>"` | Q |
| secrets-cli | `the remembered login cannot be read` | `the remembered login could not be read` | T |
| secrets-cli | `the file cannot be read (<code>)` | `the file could not be read (<code>)` | T |
| vault-access | `the remembered login of <name> cannot be read; the next login replaces it` | `the remembered login of "<name>" could not be read; the next login replaces it` | T Q |
| portforward-cli | `ksproxy portforward needs a terminal: run it in one` | `ksproxy portforward needs a terminal; run it in one` | J |
| portforward-cli | `<flag> is an option of start: ksproxy portforward takes only …` | `<flag> is an option of start; ksproxy portforward takes only …` | J |
| portforward-cli | `unknown option for portforward: <arg>` | `unknown option for portforward: "<arg>"` (the entry of 6a-1) | Q S |
| portforward-cli | `its route does not answer: if it stays down, end with Ctrl-C and run ksproxy portforward again` | `its route does not answer; if it stays down, stop with Ctrl-C and run ksproxy portforward again` | J W |
| portforward-cli | `nothing selected` | `nothing chosen` (the entry that start uses) | C S |
| reconnect-cli | `the running start does not take reconnect requests: stop it and start it again` | `the running session does not take reconnect requests; stop it and run ksproxy start again` | W J |
| reconnect-cli | `the running start stopped before the reconnect ended` | `the session stopped before the reconnect was done` | W |
| reconnect-cli | `waiting for the passphrase of the store in the terminal of start` | `waiting for the passphrase of the store in the terminal of the session` | W |
| reconnect-cli | `no session — run: <command>` | `no session is running; run <command> to open one` (the entry of status) | D S |
| reconnect-cli | `<name> is in more than one running project (<names>): add --project NAME` | `"<name>" is in more than one running project (<names>); add --project NAME` | Q J |
| reconnect-cli | `no running session has a target named <name>` | `no running session has a target named "<name>"` | Q |
| select.js | `(up/down or j/k move, space toggles, a toggles all, enter confirms, q cancels)` | `(↑↓ or j/k move, Space toggles, a toggles all, Enter confirms, q cancels)` | T |
| start.js | `Which kinds of proxy?` | `Which kinds of target?` | T |
| start.js | `<n> port(s)` | `1 port`, `2 ports` | P |
| the kinds | `<n> server(s)`, `<n> cluster(s)`, `<n> folder(s)` | `1 server`, `2 servers`, and so on | P |
| the kinds | `<n> <kind> target(s)`, `<n> MCP server(s)` | `1 postgres target`, `2 MCP servers` | P |

**Who else may see the store row:** a target that needs a login can show the reason of the
store in `start`, in `doctor`, and in an answer to the agent. Only its words change.

### How the plurals work

- **The field keeps its name.** `countNoun` of each kind holds the singular: `server`,
  `cluster`, `folder`, `postgres target`, `MCP server`. `port(s)` becomes `port`.
- **The picker** writes it with one entry, `{n} {noun}{n||s}`. `sayText` can do this today.
  Every noun here takes a plain `s`.
- **`test/kind-contract.js`** keeps `countNoun` in its names (not empty, unique). It gains
  one check: no `(s)`. The tests and fixtures that name a `countNoun` change with it.
- **A kind that a user defines** (`"kinds"` of the inventory) has no noun field. ksproxy
  builds it from the name: `<name> target`. **Nothing in a user's file changes.**
- **Docs:** the `countNoun` row of `docs/KINDS.md`.

## C. Fixed, not reworded

| Text | Who waits for it |
|---|---|
| `Leave this running. Ctrl-C closes every port.` | `scripts/test-binary.mjs` and `e2e/driver/session.js`, `credentials.js` wait for `Leave this running`; it moves to `FIXED_TEXTS` |
| `remembered <NAME>, <hint>` | `e2e/driver/credentials.js:294` |
| `secret <NAME>, <size>, remembered <day>` (and the form with no size) | `e2e/driver/credentials.js:302` |
| `<NAME> (hidden, Enter to skip): ` | `e2e/driver/credentials.js:149` answers it |
| `passphrase of the ksproxy store (hidden): `, `new passphrase … (hidden): `, `the same passphrase again (hidden): ` | the same line of that script |
| `terminated` (the reason of `CLOSING`) | already a fixed text |

- **The screen's questions** (`NAME (typed hidden): `, `y/n`) were done in step 3. I found
  no `y/n` question in the files of 6a-2.
- **`no such target in this start`** of `src/rules/rule-tester.js` stays. It becomes an
  exception in `test/language-words.js`, as for the same text of the web API.

## D. What code matches

Searched `src`, `bin`, `scripts`, `e2e`, `site/install.sh` and the test helpers.

| Where | What it matches | Effect on 6a-2 |
|---|---|---|
| `vault-access.js:320` | `err.message === UNREADABLE`, a constant of the store's own error | not one of these texts; unchanged |
| `vault-access.js:306`, `start.js:321` | `LOCKED`, `LOCKED_NO_TERMINAL` compared as constants | safe: the constant and the check move together |
| reconnect | reads only the keys `line`, `error`, `wait`, `login`, `end`, `gone` of the session's answers; it prints the words and never reads them | safe |
| the pickers | answer with indexes; a group's `key` is the kind key, not a shown text | safe |
| tests | export and compare the constants of `portforward-cli.js`, `secrets-cli.js`, `vault-access.js`; `start-inproc` and `local-start` compare the picker hints | the tests change with the texts |

No `includes`, `startsWith` or regular expression in `src` reads a text of the table in B.

## E. Counts

| | Now | After 6a-2 | What leaves |
|---|---|---|---|
| Known list | 183 | 164 (−19) | 15 `… target(s)`, portforward 1, reconnect 2, rule-tester 1 (as an exception) |
| `NOT_IN_THE_LIST` | 19 | 15 (−4) | the 3 picker titles, the `localPort` text of `owner-ports.js` |

## F. Questions

1. Quote the name in `forgot "<name>"` and `"<name>" is not remembered`, while the fixed
   `remembered <name>, …` stays bare? **yes**
2. `Which kinds of proxy?` becomes `Which kinds of target?` **yes**
3. Keep the field name `countNoun` and add the `s` in the picker, with no second field? **yes**
4. Write the picker's keys as `↑↓`, `Space`, `Enter`, like the screen? **yes**
