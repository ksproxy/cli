# Step 6c preview: values of entries and fields

Nothing is built. Base: `70315f0c`. Remove this file before any merge.

## A. What 6c holds

A wrong value in an entry or a field of an inventory, said when the file is loaded.
One cut is enough: 41 texts are reworded, far under 150.

**Not in 6c:** rule errors and the shape of `allow` and `block` (`checkAllow`, `checkBlock`,
`block[i]` endings, regex errors in MCP rule arguments, the `allow`/`block` list of MCP rules): 6d.
Secret values and the store at run time: 6e. Connection reasons of a running ksproxy: step 7.

Counts are of texts as written at each place in the code. "Fixed" is 0: no text stays as a
command or marker by itself (data inside texts is in D).

| File | Reword | Unchanged |
|---|---|---|
| `inventory/checks.js` (with header fields) | 2 | 32 |
| `inventory/inventory.js` (reviewers, `secrets`, tunnel) | 1 | 9 |
| `kinds/engines/tunnel.js` (`checkTunnel`, `checkTo`) | 1 | 5 |
| `kinds/ssh/index.js` | 1 | 4 |
| `kinds/ssh/master.js` (options and jump words) | 14 | 8 |
| `kinds/command/index.js` | 1 | 14 |
| `kinds/local/index.js` | 4 | 10 |
| `kinds/sqlite`, `redis`, `mysql`, `oracle`, `mongodb` | 0 | 14 |
| `kinds/kubernetes`, `kafka` | 2 | 6 |
| `kinds/engines` (`sql-service`, `sql-connection`, `string-target`, `http-service`) | 0 | 15 |
| `kinds/http/index.js` and `headerNameProblem` | 2 | 4 |
| `kinds/mcp` (`index`, `pin`, `rules`) | 1 | 40 |
| `ports/portforward.js` (entry checks) | 6 | 15 |
| `secrets/credentials.js` | 3 | 10 |
| `secrets/secret-sources.js` (`checkSource`) | 3 | 3 |
| **Total (230)** | **41** | **189** |

`cassandra` and `mssql` have no text of their own here (the engine checks them).
The `valueProblem` texts (mssql on macOS, the MongoDB string, header values) judge a secret
value: not 6c. Own kinds: `program`, `args`, `ping` use the texts of `command`.

**Entries:** the 230 places become about 170 entries (estimate). Examples of one entry for many:

| Entry | Used by |
|---|---|
| `{where}: must be an object` (from 6b) | checks, reviewers, secrets, tunnel, review, credentials, kubernetes |
| `{where}: {field}: must be true or false` | mongodb, redis, sql, kafka |
| `{where}: allow: "any" is not supported for {kind} targets; list the {things}` | local, command, kafka, mongodb, sql, mcp |
| `{where}: give {one} or {other}, not both` | sql, string targets, credentials |
| `{at}: "{item}" is listed twice` | local `protect`, `paths`, `programs` |
| the two environment variable name texts, the "must not" texts, the jump texts | checks, command, mcp, ssh, tunnel |

## B. Every text that would change

Seen by: a person in the terminal (`validate`, `doctor`, `start`, `list`, `check`, `expose`,
`portforward`). No agent and no web page (see C). `W:` is the place, first as today.

### "may not" becomes "must not" (rule: a value breaks a rule)

| # | File | Today | After |
|---|---|---|---|
| 1 | checks | `W: may not contain "%", "$" or a control character` | `W: must not contain ...` |
| 2 | secret-sources | `W: key: may not contain a control character` | `W: key: must not contain ...` |
| 3 | local | `W: may not contain ".."` | `W: must not contain ".."` |
| 4 | command, kafka | `W: allow[i]: a regex rule of a K target may not use a lookaround, ...` | `... must not use a lookaround, ...` |
| 5 | ssh master (options) | `W: a word may not start with "=" or contain "==" or ":="` | `... must not start with ...` |
| 6 | ssh master (options) | `W: the value of S may not start with "-"` | `the value of "S" must not start with "-"` |
| 7 | ssh master (options) | `W: a hop of S may not start with "-"` | `a hop of "S" must not start with "-"` |
| 8 | ssh master (options) | `W: the value of S may not contain "%"` | `the value of "S" must not contain "%"` |
| 9 | ssh master (jump) | `a word may not start with "=" ...` | `a word must not start with "=" ...` |
| 10 | ssh master (jump) | `the value of S may not start with "-"` | `the value of "S" must not start with "-"` |
| 11 | ssh master (jump) | `a hop of S may not start with "-"` | `a hop of "S" must not start with "-"` |
| 12 | ssh master (jump) | `the value of -J may not start with "-"` (a flag) | `the value of -J must not start with "-"` |
| 13 | ssh master (jump) | `a hop of -J may not start with "-"` | `a hop of -J must not start with "-"` |

### Words of the dictionary

| # | File | Today | After |
|---|---|---|---|
| 14 | ssh, tunnel (one entry, 2 places) | `W: "~" is not allowed; a path without ...` | `W: "~" is refused; a path without ...` |
| 15 | kubernetes | `W: credentials.kubeconfig is needed: { from, key }` | `W: needs credentials.kubeconfig: { from, key }` |
| 16 | credentials (2 places) | `W: credentials.K is needed: { from, key }` | `W: needs credentials.K: { from, key }` |
| 17 | credentials | `W: N: the keys here are a, b` | `W: N: the fields here are a, b` |
| 18 | secret-sources | `W: with "from": "F", the keys must be exactly "from" and "X"` | `..., the fields must be exactly "from" and "X"` |
| 19 | secret-sources | `W must be { from, key }, never the H itself` | `W: must be { from, key }, never the H itself` |
| 20 | inventory | `inventory: secrets: a key must be the name of an environment variable (...)` | `inventory: secrets: a field must be named as an environment variable (...)` |
| 21 | ssh master (jump) | `... for other settings use -o Key=Value` | `... for other ssh settings use -o Key=Value` |
| 22 | ssh master (jump) | `nothing may follow the server; the command comes from the allow list` | `nothing must follow the server; the command comes from the allowlist` |
| 23 | mcp pin | `X is not accepted: it can download ...; use Y` | `X is refused: it can download ...; use Y` |
| 24 | portforward | `W: needed: either "target", ...` | `W: needs either "target", ...` |

### Quotes around what was typed

| # | File | Today | After |
|---|---|---|---|
| 25 | ssh master (options) | `the setting S is not supported; supported: ...` | `the setting "S" is not supported; supported: ...` |
| 26 | ssh master (options) | `names S twice` | `names "S" twice` |
| 27 | ssh master (jump) | `the setting S is not supported in a jump; ...` | `the setting "S" is not supported in a jump; ...` |
| 28-30 | local (`protect`, `paths`, `programs`) | `W: X is listed twice` | `W: "X" is listed twice` |
| 31 | portforward | `W: host and port come from portforward N; leave them out` | `... from portforward "N"; ...` |
| 32 | portforward | `W: portforward N: its "to" cannot be used by this kind: E` | `W: portforward "N": ...` |
| 33 | portforward | `W: its address is not the one of portforward N` | `... of portforward "N"` |

### `;` between a reason and its fix

| # | File | Today | After |
|---|---|---|---|
| 34 | portforward | `W: kubeconfig: it is the one of the kubernetes target "s": write "target": "s"` | `...target "s"; write "target": "s"` |
| 35 | portforward | `W: give one way, ...<first>. The old field with "P" and the secret "P" are not the same: ...` | `<first>; the old field with "P" and the secret "P" are not the same: ...` |
| 36-37 | http (bearer, basic) | `W.scheme: Bearer is sent by "bearerEnv": use auth {...}` | `... by "bearerEnv"; use auth {...}` |
| 38 | checks (header) | `is a login: give it through "auth", not as a header` | `is a login; give it through "auth", not as a header` |

Rows 28-30 and 36-37 are five places. With the second place of rows 4, 14 and 16 the table
holds the 41 places.

**Unchanged on purpose:** "is not supported" (question 1), `needs` texts that already say
`needs`, `X is old; write Y` (old fields), everything with `must` and `cannot`.

## C. Who reads these texts as data

### Readers by words, and the split

| Reader | Reads | Design |
|---|---|---|
| `credentials.js` `rename` and `missing` (lines 424, 427) | `must be the name of an environment variable` | `checkSecretVariable` puts a property `notAName` on the error; both read it. The text is free |
| `credentials.js` `rename` | cuts `W: `, renames old field names inside the text | `{where}` stays first; field names stay literal in the entries; a test runs every old field name |
| `portforward.js` 360-362 | `startsWith("W: host"` or `": port")`, slices | the form `{where}: host:` stays as a rule of the entries, held by a test. A property would be needed at every check of a host or a port |
| `hideRoute` | hides words of a route reason by form and by the word before | only row 33 can pass it (a route reason). `"N"` is shown, as `N` is today |
| `web/tally.js`, `start/screen/index.js` | `is not set` texts | none of 6c |
| `test/start-helpers.js`, `e2e/driver/credentials.js:382` | ` is old; write ` | unchanged |

### Checked

`src`, `bin`, `scripts`, `e2e`, `site/install.sh`, test helpers: every `includes`, `startsWith`,
`endsWith`, `indexOf`, `slice`, `split`, `replace`, `match`, `test` and `===` on `message`,
`reason`, `error` or `problem`, and every search for "is not set", "is needed", "is old".
`kinds/local`, `sqlite` and `kubernetes` pass folder and file problems on: run-time texts, not 6c.
No other match on a 6c text.

### Where a 6c text can appear outside a load

| Text | When | Seen in |
|---|---|---|
| `X is old; write Y` | each start, doctor, validate | terminal, screen, JSON log `target_warn` `message`. Not reworded |
| `VAR: user: must be 1 to 63 letters, ...` (sql), the Oracle user texts | a `userEnv` value is wrong when a target opens | terminal, screen, JSON log `target_skipped` `message`. Not reworded |
| `its address is not the one of portforward N` (row 33) | a route opens: `kubernetes/routes.js`, `tunnel.js` | terminal, screen, JSON log `message`. Reworded if question 4 is yes |

- **An agent:** none. A file that does not load gives no text to MCP, `list_targets` holds no
  reason and no warning, and a call on a failed connection gets a fixed text.
- **The web page:** none. It says `not valid`, from no words of the error.

## D. Never reworded or reordered

- Lists of allowed values (`supported: ...`, `the fields here are ...`, modes of `tls`).
- Field names (`credentials.user`, `uriEnv`, `"target"`, `"from": "bash"`), with no new quotes.
- Example JSON (`{ from, key }`, `{"bearerEnv": NAME}`, `["cat", "grep"]`).
- Numbers, ranges, patterns (`must match /.../`), `SERVICE.NAMESPACE.svc:PORT`.
- Commands (`ssh -i .ssh/key user@server`, `ksproxy secrets set NAME`) and flags (`-o`, `-J`).
- The name of a secret or variable stands bare.

## E. Counts, design, cost

- **Known list:** 164 -> 157. Leave: `"~" is not allowed` (2), `is needed` (3),
  the two jump texts with "settings" and "allow list".
- **`NOT_IN_THE_LIST`:** 15 -> 14. `kubernetes/routes.js` uses the entry of row 33.
- **Entries:** in `src/texts/inventory.js` (or a second file if it passes about 250 lines).
- **`SURFACE`:** no file joins. `inventory.js` and `checks.js` keep place prefixes
  (`W: baseUrl`), rule texts (6d) and caller-mistake errors; `own.js` keeps tool texts (step 8);
  `portforward.js` keeps warnings and run-time texts. Joining would raise the list of
  exceptions, which may only shrink. In its place: question 2.
- **Cost:** about 16 source files. Tests: about 48 files, 127 lines hold old wording (a search).
  Documents: about 19 files; `LOGIC.md` 35 lines, `kinds/ssh.md` 7, `kinds/local.md` 6.
  `test/golden/inventory-errors.json` changes a few lines.

## F. Questions

My pick is first.

1. Keep `allow: "any" is not supported for K targets` (a load error, not a refused call)? **keep** / refused
2. Add a test that every `InventoryError` gets its words from `sayText`, since no file can join
   `SURFACE`? **yes** / no
3. Put ssh setting names that the owner typed in quotes (rows 6-8, 10, 11, 25-27)? **yes** / no
4. Row 33 also rewords the same sentence as a run-time route reason. One text for both? **yes** / no
