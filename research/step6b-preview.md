# Step 6b preview: inventory load errors

Nothing is built. Base: `93e89f6c` (v0.33.1). Remove this file before any merge.

## A. What 6b holds

6b is what is wrong with a **file**: reading it, its JSON, its shape, who may change it, how it
fits the other projects, its CA files, and the frame of a kind of your own.
6c is what is wrong with an **entry or a field** of the file. 6d is the rules.

### The line, by file and function

| File | In 6b | Not in 6b |
|---|---|---|
| `inventory/inventory.js` | `loadInventory`, `validateInventory` (top level), `kindLists`, `leftText`, `checkKinds`, "`reviewers`/`secrets` must be an object", the three list texts of `checkExtraCaFiles` | entries of `checkReviewers` and `checkSecrets`, `takeTunnel`, `TUNNEL_SHARED` (6c); `throw new Error` for a caller's mistake (never changed) |
| `inventory/checks.js` | `checkKeys` (one text, also used by entries) | `checkCommon` (name, duplicate name, description), `portUsed`, every other check (6c); `checkAllow`, `checkBlock` (6d) |
| `inventory/projects.js` | all texts | |
| `inventory/inventory-access.js` | all texts | |
| `inventory/trust.js` | all texts: `FileProblem`, `TrustError`, the `extra CA:` lines | |
| `inventory/raw-inventory.js` | all texts | |
| `kinds/own.js` | `checkedKind` | what `command.validate` says about `program`, `args`, `ping` (6c) |
| `ports/portforward.js` | `checkSection`: the section and its lists are the wrong shape | duplicate names, `checkEntry`, `takeForward`, `checkSharedRoute`, `checkForwardAddress` (6c) |

`json-place.js` has no text. `select.js` was done in 6a. `all-projects.js` is MCP text (step 8).
`paths.js` (`--project` rule, socket path too long) is not a load error: left for a later step.

### Counts (texts as written in the code)

| File | Move and reword | Move unchanged | Fixed |
|---|---|---|---|
| `inventory.js` | 10 | 11 | 0 |
| `checks.js` | 1 | 0 | 0 |
| `projects.js` | 2 | 4 | 0 |
| `inventory-access.js` | 4 | 8 | 2 (the `chown` and `chmod` commands) |
| `trust.js` | 4 | 9 | 1 (the PEM begin line) |
| `raw-inventory.js` | 1 | 3 | 0 |
| `own.js` | 0 | 7 | 0 |
| `portforward.js` | 0 | 2 | 0 |
| **Total** | **22** | **44** | **3** |

## B. Every text that would change

"P" a person. "S" a script that reads stderr: none in the repository waits for these.
An agent sees one only if it runs a `ksproxy` command itself (see C). The web page shows none.
"log": the text also goes into the log as the reason of a skipped target.

| # | File | Today | After | Rule | Seen |
|---|---|---|---|---|---|
| 1 | inventory.js | `inventory not found: F; run: ksproxy init` | `inventory not found: "F"; run ksproxy init to write one` | quotes, hint | P S |
| 2 | inventory.js | `cannot read inventory F: E` | `could not read inventory "F": E` | this try, quotes | P S |
| 3 | inventory.js | `inventory F is not valid JSON at line L, column C` | `inventory "F" is not valid JSON at line L, column C` | quotes | P S |
| 4 | inventory.js | `inventory F: PROBLEM` (key twice) | `inventory "F": PROBLEM` | quotes | P S |
| 5 | inventory.js | `"a" is at the top level and in "targets": put its entries into the list in "targets"` | `... in "targets"; put its entries ...` | `;` before a fix | P S |
| 6 | inventory.js | the same for two or more kinds | `;` in place of `:` | same | P S |
| 7 | inventory.js | `"a" is at the top level, but this file has "targets": move it into "targets"` | `;` in place of `:` | same | P S |
| 8 | inventory.js | the same for two or more kinds | `;` in place of `:` | same | P S |
| 9 | inventory.js | `inventory: "portforwards" is in "targets", but ... beside "targets": move it to the top level` | `... beside "targets"; move it to the top level` | same | P S |
| 10 | inventory.js | `inventory: "S" is in "targets", but it is a setting of the whole file: move it to the top level` | `... of the whole file; move it to the top level` | same | P S |
| 11 | checks.js | `W: unknown key "K"` | `W: unknown field "K"` | field, not key | P S |
| 12 | projects.js | `project NAME` (inside the port refusal) | `project "NAME"` | quotes | P S log |
| 13 | projects.js | `cannot read FOLDER: E` | `could not read the folder "FOLDER": E` | this try, quotes, folder | P S |
| 14 | inventory-access.js | `cannot be checked: CODE` (4 places) | `could not be checked: CODE` | this try | P S |
| 15 | inventory-access.js | `... that is not there yet: name a file in a folder that only you can write` | `... not there yet; name a file ...` | `;` before a fix | P S |
| 16 | inventory-access.js | `cannot write F: D is owned by root and you cannot write there, ...` | `could not write "F": "D" is owned by root and you cannot write there, ...` | this try, quotes | P S |
| 17 | inventory-access.js | `cannot write F: no permission to write in D (CODE)` | `could not write "F": no permission to write in "D" (CODE)` | same | P S |
| 18 | trust.js | `extra CA file W: WHY` | `extra CA file "W": WHY` | quotes | P S |
| 19 | trust.js | `extra CA file W: holds no certificate` | `extra CA file "W": holds no certificate` | quotes | P S |
| 20 | trust.js | `extra CA file W: holds a certificate that could not be read` | `extra CA file "W": ...` | quotes | P S |
| 21 | trust.js | `extra CA: NAME, until DATE (from W)` | `extra CA: NAME, until DATE (from "W")` | quotes | P S |
| 22 | raw-inventory.js | `"K" is written twice in "P", again at line L, column C: put both into one` (or `keep one`) | `...column C; put both into one` | `;` before a fix | P S |

Unchanged texts that stay worth a look:

- **Reuse.** `a file that the inventory names` is already `namedFiles` of the doctor list: one entry.
- **One entry, many places.** `{where}: must be an object` and `{where}: must be an array`.
  6c uses the same two entries.
- **Folder.** These files already say "folder". "key" stays for a key file.
- **Names of secrets.** None of these texts names one.

### `cannot read inventory`: what would read it

Step 5 kept it and added the flag `unreadable`. I now propose to reword it (row 2).
Only the flag reads that fact: `web/data.js` copies it and `web/project-lines.js` `errorText`
turns it into the fixed word of the page. No code reads the words.
`test/web-state-parts.test.js` passes the old words as sample data, with no flag; it still holds.

## C. Who reads these texts as data

### Readers that depend on the form of a text

| Reader | What it does | Effect on 6b | What keeps it safe |
|---|---|---|---|
| `secrets/credentials.js` `rename` | cuts `WHERE: ` off any `InventoryError` thrown inside an entry, then renames old field names | row 11 passes through it | every entry text keeps `{where}: ` first |
| `secrets/credentials.js` `rename`, `missing` | matches `must be the name of an environment variable` | none (6c text) | note for 6c |
| `ports/portforward.js` `validateForwarded` | `startsWith("WHERE: host"` or `": port")`, then slices | none (`portUsed` is 6c) | note for 6c |
| `inventory/projects.js`, `server/listener-lines.js`, `secrets-cli.js`, `secret-sources.js` | put `FileProblem.message` after their own words | none: the two texts stay | unchanged |
| `inventory/inventory.js` `loadInventory` | cleans `err.message` for the terminal | none | nothing to do |

### Readers that do not read the words

| Reader | Uses |
|---|---|
| `web/data.js`, `web/project-lines.js`, `web/state.js` | the flag `unreadable`; `problem !== null` |
| `cli/cli.js` (`init`, `list`, `check`), `start/start.js`, `start/start-many.js` | `instanceof InventoryError`, then print |
| `cli/doctor.js`, `cli/validate.js`, `expose-cli.js`, `portforward-cli.js` | print as rows or lines |
| `start/start.js` `trustCas` | `instanceof TrustError`, the property `added` |
| `server/mcp.js` `inventoryForTools`, `inventory/all-projects.js` | catch and give `null`; the text is dropped |
| `kinds/local`, `kinds/sqlite`, `kinds/kubernetes` | pass `secretFilesProblem` on, or only test that it is set |
| `web/tally.js`, `start/screen/index.js`, `hideRoute` | match only "is not set" texts: none of 6b |

**MCP:** no inventory load error reaches an agent, at server start or in a tool answer. Every tool is
listed instead. The `internal error:` answer of `list_targets` in `all-projects.js` reads sessions,
not inventories.

**No watcher** other than the web page loads the inventory again. `expose` loads it once.

### What I checked

- `src`, `bin`, `scripts`, `e2e`, `site/install.sh`, the test helpers.
- Searched for: the error classes and their functions; `includes`, `startsWith`, `endsWith`,
  `indexOf`, `split`, `match`, `replace`, `test`, `===` on the words of these texts or on `.message`.
- `site/install.sh`, `scripts`: no match. I found no upgrade script for old inventories in the tree.
- `e2e`: no check of a 6b text. `e2e/driver/main.js` checks that a text is **absent**
  (`you can change the inventory`); `src` has no such text today, and 6b does not touch it.

## D. Fixed lines and commands

- No line that a script waits for is in 6b. No status word, code, exit code or log field changes.
- These command parts stay byte for byte: `ksproxy init`, `ksproxy init --project NAME`,
  `sudo chown $(id -un) PATH`, `chmod g-w|o-w|go-w PATH` with or without `sudo `.
- `; fix: ` stays in front of the permission commands (question 4).
- The commands go into the new file as fixed entries, so no new exception is needed.

## E. Counts, design, cost

- **Known list:** 164 -> 164. No 6b text is on it.
- **`NOT_IN_THE_LIST`:** 15 -> 15. `its address is not the one of portforward` goes with 6c.

### Design

- `src/texts/inventory.js`: `INVENTORY_TEXTS`, and `INVENTORY_FIXED` for the two commands.
  `say.js` and the two list arrays of `test/texts.test.js` take them in.
- `InventoryError` stays as it is: the message is `sayText(...)`. The only property is `unreadable`.
  No code needs a name or values on the error, so none is added.
- Join `SURFACE` now: `projects.js`, `inventory-access.js`, `trust.js`, `raw-inventory.js`.
- `inventory.js`, `checks.js`, `own.js`, `portforward.js` call `sayText` but join with 6c and 6d,
  since they still hold those texts.
- `trust.js`: write the PEM begin line inside `startsWith(...)`, so the test sees a compared text.
- `docs/LANGUAGE.md`: add the list to the table and narrow "Not there yet".

### Cost

- **Source:** 8 files, plus the new one, `say.js` and `texts.test.js`.
- **Tests:** up to 86 files and 306 lines match the reworded texts (a search, test titles included).
  42 files mention `unknown key`.
- **Documents:** 18 files quote these texts. `LOGIC.md` has 79 such lines; `PROJECTS.md`,
  `SERVICES.md` 5 each; `DOCTOR.md`, `PORTFORWARDS.md`, `RULES.md`, four kind pages 4 each;
  the rest 1 to 3. `CHANGELOG.md` history stays.

## F. Questions

My pick is first.

1. Reword `unknown key` to `unknown field` in 6b? **yes** / no
2. Leave entry names, `duplicate name` and ports used twice in one file to 6c? **yes** / no
3. Reword `cannot read inventory` to `could not read inventory "F":`? **yes** / no
4. Before the permission commands, keep `fix:` or write `run ... to fix it`? **keep** / run
