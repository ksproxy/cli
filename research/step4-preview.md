# Step 4 preview: doctor, validate and the help page

Nothing is built. This file is removed before any merge. Base: origin/main 452c555c.

## A. Design

**New list files**, one for each thing a person reads:

| File | Holds |
|---|---|
| `src/texts/doctor.js` | the rows and last line of `ksproxy doctor`, and the check results of `src/kinds/engines/doctor.js` |
| `src/texts/validate.js` | the rows and last line of `ksproxy validate` |
| `src/texts/help.js` | the whole help page, and the four `usage:` lines (check, token, secrets, reconnect) |

Three files, not one: each stays small, and `help.js` needs other form rules.

**What `sayText` needs:** no new feature.

- **Help page:** one entry, a multi-line string, written as the page looks. Padding and columns are literal text.
- **Computed parts stay code** in `cli.js`: the `start` flag lines and the kind names. They go in as holes `{start}`, `{checkKinds}`.
- **Braces:** the page shows `{time} {status} {name} {command}`. It goes in as the value of one hole, so it is not read as holes.
- **Byte-identical:** `test/golden/usage.txt` holds the page. Only the lines of table B change in it.
- **Form test:** `help.js` is a long text, so the rules on capital, full stop and backtick do not apply. The brace rule does.
- **Shared entries of step 2, used by name:** `checkFailed`, `checkTimedOut`, `nothingChosen`, `stopCtrlC`, `stopSigterm`, `stopTerminal`, `stopOutput`, `stopError`.
- **validate's columns** `{kind}  {name}  {status}  {command}`: an entry whose holes are filled with themselves, so no new exception.

**There are no help pages for one command.** `ksproxy <command> --help` is not a form of the CLI, but for `secrets`. Nothing is added.

**Join `SURFACE`:** `src/cli/doctor.js`, `src/cli/validate.js`, `src/kinds/engines/doctor.js`.
`cli.js` does not join: it holds error texts of a later step. Its help leaves it, so the word test reads that in `help.js`.
The kind files do not join either. Their changed texts are reworded where they stand.

**Cost**

| What | Size |
|---|---|
| Code | 3 new files; about 6 changed for doctor, validate and help; about 10 for single rewordings |
| Call sites | about 60 |
| Tests | `doctor.test.js`, `doctor-leftovers`, `doctor-hooks-core`, `doctor-hooks-services`, `validate`, `command-ping`, the `local`, `sqlite`, store and extra CA tests, `texts.test.js`, the known list; about 100 lines |
| Golden files | `usage.txt` (the page stands in it 15 times), `decisions.json` (one folder refusal) |
| e2e | `e2e/driver/doctor.js` matches `N of M targets OK`: check the runs where M is 1 |
| Documents | `DOCTOR`, `COMMANDS`, `SECRETS`, `TUNNELS`, `PORTFORWARDS`, `kinds/local`, `kinds/sqlite`, `LOGIC` (new files), `LANGUAGE` (table of lists), `CHANGELOG` |
| `README.md`, `site/index.html` | no change: neither quotes the help page or doctor output |

`docs/SESSION-AND-LOG.md` may quote these texts. It was not opened, and is the owner's to update.

## B. Texts that would change

Seen by: **P** a person, **S** a script, **A** the agent.

### Doctor rows and last lines

| File | Today | After | Rule | Seen |
|---|---|---|---|---|
| `cli/doctor.js` | `nothing selected` | `nothing chosen` | step 2 wording | P |
| `cli/doctor.js` | `the check did not finish within <n> seconds` | `the check timed out after <n> seconds` | timed out after | P |
| `cli/doctor.js` | `loaded <file>` | `loaded "<file>"` | quote a value | P |
| `cli/doctor.js`, `cli/validate.js` | `1 of 1 targets OK` | `1 of 1 target OK` (also `port forward`) | plurals | P, S |
| `engines/doctor.js` | `HTTP 403 from <request>: not allowed` | `HTTP 403 from <request>: refused` | refused | P, A |

### Check results that a kind gives to a doctor row

Some of these also stand in a `SKIPPED` or `DOWN` row of `start`.

| File | Today | After | Rule | Seen |
|---|---|---|---|---|
| `command` | `the ping did not finish within <n> seconds` | `the ping timed out after <n> seconds` | timed out after | P, A |
| `command` | `the ping ended without an exit code` | `the ping stopped without an exit code` | not "end" | P, A |
| `http/reach` | `no answer on port <n> in time, or the check was stopped` | `no answer on port <n>: timed out, or the check was stopped` | timed out | P |
| `kubernetes/cluster` | `no answer in time, or the check was stopped` | `no answer: timed out, or the check was stopped` | timed out | P |
| `kubernetes/cluster` | `the proxy is not answering` | `the proxy does not answer` | does not answer | P |
| `kubernetes/cluster` | `the cluster rejected the credential (HTTP <n>)` | `the cluster refused the credential (HTTP <n>)` | refused | P |
| `ssh` | `the connection is gone` | `the connection is closed` | closed | P |
| `mcp` | `1 tools listed, <m> exported` | `1 tool listed, <m> exported` | plurals | P |
| `local/folder` | `folder is too broad: pick a project folder, not <path>` | `folder is too broad: choose a project folder, not <path>` | choose | P, A |
| `sqlite` | `sqlite3 3.37 or later is needed for -safe (found <v>)` | `-safe needs sqlite3 3.37 or later (found <v>)` | needs | P, A |

### "cannot be read" that reaches a doctor or validate row

"cannot" is for never possible; "could not" is for this try.

| File | Today | After | Seen |
|---|---|---|---|
| `secret-sources` | `the file cannot be read (<code>)` | `could not read the file (<code>)` | P, A |
| `secret-sources`, `vault-access` | `<name>: the remembered value cannot be read; ...` | `<name>: could not read the remembered value; ...` | P, A |
| `vault-access` | `the store cannot be read` | `could not read the store` | P, A |
| `vault-access` | `the store is locked: vault/key.json cannot be read` | `the store is locked: could not read "vault/key.json"` | P, A |
| `inventory/trust` | `extra CA file <file>: cannot be read` | `extra CA file <file>: could not be read` | P |
| `inventory/trust` | `... holds a certificate that cannot be read` | `... holds a certificate that could not be read` | P |
| `inventory/projects` | `cannot read <x> to protect the files it names` | `could not read "<x>" to protect the files it names` | P |
| `inventory/projects` | `cannot read <x> to check its ports` | `could not read "<x>" to check its ports` | P |

### Help page (layout, order, commands and flags stay)

| Line | Today | After | Rule | Seen |
|---|---|---|---|---|
| `start` | `pick targets, open them, stay in the foreground` | `choose targets, open them, stay in the foreground` | choose | P |
| `status` | `show every live session and each target's state` | `show every running session and each target's state` | running, not live | P |
| `log` | `show the last N log entries (default 50)` | `show the last N log lines (default 50)` | line, not entry | P |
| `reconnect` | `connect one target of the running start again` | `connect one target of the running session again` | session | P |
| `expose` | `serve targets of the running starts over HTTP on the local network` | `serve targets of the running sessions over HTTP on the local network` | session | P |

The four `usage:` lines keep their words.

## validate, by family

| Family | About | Proposal | Why |
|---|---|---|---|
| its own rows (`validate.js`) | 21 texts | keep all but the plural of the last line | they follow the rules; docs and e2e quote them |
| secret sources and store | 30 | reword only "cannot be read" | `is not set`, `is empty` and the rest follow the rules |
| file permission refusals | 17 | keep | safety texts, already say "refused" |
| inventory load errors (all commands) | several hundred | keep, a later step | shared with every command, quoted widely |
| value problems of a kind | few | keep | "cannot" is right there: that value never works |

## Data check: strings that code reads

Checked with a search of `src/`, `test/`, `e2e/`, `scripts/`, `site/` and the documents.

| String | Finding |
|---|---|
| `cannot read inventory ...` | **data**: `CANNOT_READ_RE` in `web/project-lines.js` matches it. Keep; step 5 moves both |
| `the file cannot be read` in `secrets/vault.js` (`UNREADABLE`) | **data**: compared with `===`, and turned into `the store cannot be read`. Keep |
| `reviewer`, `inventory`, `session`, `targets`, `sockets`, `leftovers`, `extra CAs` | names in the name column; tests match them. Keep |
| `terminated`, `OK`, `WARN`, `FAIL`, `doctor_ok`, `doctor_fail` | fixed |
| `authentication failed`, `connection refused`, `could not connect` | e2e matches rows with them. Keep |
| `the server's TLS certificate did not verify` | e2e matches it. Keep |
| `N of M targets OK` | `scripts/test-binary.mjs` and `e2e/driver` match it, plural today |
| `nothing selected` | no code compares it. `portforward` prints its own copy (step 6) |
| Other texts of table B | no comparison found but in tests |
| `--json` output, exit codes, field names | none changes |

`site/install.sh` and `scripts/test-install.mjs` match none of these texts.

Left for later, seen on the way: `token rejected by the cluster`, `the call service is not answering`,
the route errors of `engines/tunnel.js` (rows and call answers, step 7), the web Commands screen (step 5).

## C. Counts

| What | Count |
|---|---|
| Texts of doctor (rows 22, check results of `engines/doctor.js` 15) | about 37 |
| Texts of validate | 21 |
| Help | 1 page (about 45 lines) and 4 usage lines |
| Rows of table B | 5 doctor, 10 kind results, 8 "cannot be read", 5 help lines: 28 |
| Copies with different wording | 2: `nothing selected` and `did not finish within` against step 2 |
| Known list | 211 to 200 |
| `NOT_IN_THE_LIST` | 44, stays: none of its entries belongs to these files |

## D. Questions, my pick first

1. **Singular last line** (`1 of 1 target OK`), though a script may match it? **yes** / no
2. **"could not read"** for the store, secret, CA and port texts now? **yes** / later
3. **Reword the check results in the kind files** (second table) now? **yes** / later
4. **Quotes in `loaded "<file>"`?** **yes** / no
5. **Help says "running session"** for "running start" and "live session"? **yes** / no
