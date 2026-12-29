# Step 5 preview: the web page

For the owner. Nothing is built. Base: `e9330d3d` (0.33.0). This file is removed before any merge.

## A. Design

**How the page gets its texts today.** `start --view` runs a page process. It reads every `.js`, `.css`, `.html` file of `src/web/page/` into memory and serves it. The browser imports `words.js` and `commands.js` like any module. There is no build step. The binary packs the same folder.

**Proposal: `words.js` stays and becomes the list of the page.**

- `src/web/page/words.js` is the list for the page. It does not move to `src/texts/`: the browser cannot load that folder without a new served path.
- The server side imports it (`project-lines.js`: `import { WORDS } from './page/words.js'`). Node can read a browser module that imports nothing. So one list serves both sides.
- `src/web/page/commands.js` stays as the second list, like `help.js` for the help.
- Sentences that are already equal to `--help` get one entry. There are two: `--project NAME` and `--log-format FORMAT`. The entry sits in `words.js`, in the help's form (small letter, no full stop). `help.js` takes it through a hole. The page adds the capital and the full stop. `--help` prints the same bytes as today.
- No new file is served, no new dependency, no change of layout or loading.

**Which Commands sentences differ on purpose.** The other sentences say "Opens …" and explain more. The help says "open …" in a narrow column. They keep their own form and use the same words. The existing test still compares the syntax with the help.

**What holds it.**

- `SURFACE` of `test/texts.test.js` gets `src/web/project-lines.js` and `src/web/process.js`. `process.js` moves its reasons to `STATUS_TEXTS`: they are printed in the terminal.
- The reader cannot hold the browser files: it sees 52 "texts" in `views.js` that are class names (`stat flag up`), and also cookie, SVG and CSS strings. So these files do not join `SURFACE`.
- In its place, a new test draws every screen and popup with marked data. Every shown text, `title` and `aria-label` must come from `words.js`, `commands.js` or the data. It also sees one-word labels, which the reader does not.
- HTML is only `index.html` (the title `ksproxy`). `style.css` holds no words (`content: ''` only). Neither needs a reader.
- Five entries of `NOT_IN_THE_LIST` ("a word that hides a server name on the screen and the page: a later step", `log-read.js`) move to `STATUS_TEXTS` with the same words. 44 becomes 39.
- `docs/LANGUAGE.md`, "The one list of texts": two rows more.

**The `cannot read inventory` match.** `inventory.js` throws `cannot read inventory <file>: …` and `inventory not found: …`. `project-lines.js` matches the start of those words with `CANNOT_READ_RE`.

- Set `unreadable = true` on the `InventoryError` at those two throws. `web/data.js` keeps the flag on the project. `errorText` reads the flag, and the regex goes.
- The printed error does not change now. Step 6 can reword it freely.
- The page's own text is another one, and it changes (row 20).

**Cost.**

- Source, about 12 files: `words.js`, `commands.js`, `project-lines.js`, `process.js`, `server.js`, `tester-route.js`, `dom.js`, `icons.js`, `data.js`, `inventory.js`, `texts/status.js`, `texts/help.js` with `cli.js`.
- Tests that hold today's words: `web-page-views`, `-run`, `-safety`, `-rules`, `-panels`, `-dom`, `-test-parts`, `-test-views`, `page-world.js`, `own-web`, `web-tester-route`, `web-process`, `web-process-real`, `start-web`, plus `texts.test.js`, `language.test.js`, `language-known.json`.
- A limit to watch: `web-page-safety` allows 36 own words on a screen. Rows 3, 5 and 6 add words. Not measured yet.
- Golden files: none change.
- Documents: `WEB-PAGE.md`, `LOGIC.md` (it quotes the banners), `LANGUAGE.md`. `site/index.html` shows no text of the page. I found no screenshot of the page in `README.md`, `WEB-PAGE.md` or `site/index.html`.
- `docs/SESSION-AND-LOG.md` may quote texts. It was not opened; updating it is yours.

## B. Every text that would change

### `words.js`

| # | Where on the page | Today (length) | After (length) | Rule | Fit |
|---|---|---|---|---|---|
| 1 | Targets, Rules: tooltip of "No rule" (`why.noRule`) | Denied because no rule of the file allows the call, or the list is empty. (73) | Refused because no rule of the inventory allows the call, or the allowlist is empty (83) | refused; inventory; allowlist; no full stop | tooltip |
| 2 | Targets, Rules: tooltip of "ksproxy check" (`why.builtIn`) | Denied by a check of ksproxy itself: a shell trick, a closed flag, a write on a read-only target, or a word that no rule names. (127) | Refused by a check of ksproxy itself: a shell trick, a refused flag, a write on a read-only target, or a word that no rule names (128) | refused (also for a flag); no full stop | tooltip |
| 3 | Banner above every screen (`messages.ended`) | Start ended. Run it again. (26) | Session stopped. Run ksproxy start again. (41) | stopped; session, not start | wraps |
| 4 | Banner (`messages.tabs`) | too many tabs (13) | Too many tabs (13) | case: the other 3 banners start with a capital | wraps |
| 5 | Empty log table: Overview, Logs, a target (`noLogs`) | No logs (7) | No log lines (12) | log = the record, line = one line | centred |
| 6 | Overview panel and Targets list heading (`forwards`) | Forwards (8) | Port forwards (13) | "port forward", never "forward" alone | heading, left column and phone: fits |
| 7 | Targets: third panel and its switch name (`settings`) | Settings (8) | Fields (6) | "settings" is for no file or field; a name in the inventory is a field | heading; shorter |
| 8 | Line popup and test popup, under the info icon (`notHighlightedWhy.closed`) | is not open in this start (25) | is not open in this session (27) | session, not one `start` | wraps |

### `commands.js` (Commands screen)

These are sentences of a long text, so they keep capital and full stop. All wrap.

| # | Where on the page | Today (length) | After (length) | Rule | Fit |
|---|---|---|---|---|---|
| 9 | `start`, sentence | Opens the targets you pick and stays in the foreground, so your agent can use them. (83) | Opens the targets you choose and stays in the foreground, so your agent can use them. (85) | choose, as `--help` | wraps |
| 10 | `start`, `--all` | Open every target, without the picker. (38) | Open every target, without asking which. (40) | no "pick" | wraps |
| 11 | `start`, `--view` | Print the address of a read-only page for your browser: the targets, the logs and the names of the secrets. (107) | Print the address of a read-only page for your browser: the targets, the log and the names of the secrets. (106) | log | wraps |
| 12 | `status` | Shows every live session and the state of each target. (54) | Shows every running session and the state of each target. (57) | running, as `--help` | wraps |
| 13 | `reconnect` | Connects one target of the running start again. (47) | Connects one target of the running session again. (49) | session, as `--help` | wraps |
| 14 | `log` | Shows the last log entries, 50 by default. (42) | Shows the last log lines, 50 by default. (40) | line, as `--help` | wraps |
| 15 | `log`, `-n N` | How many entries to show, from 1 to 5000. (41) | How many lines to show, from 1 to 5000. (39) | line | wraps |
| 16 | `log`, `--denied` | Show only the calls that were denied. (37) | Show only the calls that were refused. (38) | refused (the flag stays) | wraps |
| 17 | `log`, `--json` | Print each entry as JSON. (25) | Print each line as JSON. (24) | line | wraps |
| 18 | `expose` | Serves targets of the running starts over HTTP on the local network. (68) | Serves targets of the running sessions over HTTP on the local network. (70) | session, as `--help` | wraps |
| 19 | `token` | Shows when the network token was made, when it ends and when it was last used. (78) | Shows when the network token was made, when it expires and when it was last used. (81) | expired, as `--help` | wraps |

### Server side, terminal and code

| # | Where on the page | Today (length) | After (length) | Rule | Fit |
|---|---|---|---|---|---|
| 20 | `project-lines.js`: Overview, "needs you" pill `shop …` | cannot read the inventory (25) | could not read the inventory (28) | this try failed | pill wraps |
| 21 | `process.js`: terminal of `start --view`, `WARN the web page could not start: …` | the page process ended (22) | the page process stopped (24) | stopped | terminal |
| 22 | the same line | no address within {n} s (23) | no address within {n} seconds (29) | units in full | terminal |
| 23 | `dom.js`: error of the code, never drawn | attribute not allowed: {name} (29) | attribute refused: {name} (25) | refused | none |
| 24 | `icons.js`: error of the code, never drawn | no such icon: {name} (20) | unknown icon: {name} (20) | unknown | none |
| 25 | `server.js`: `error` of a 403, the page does not show it | not allowed (11) | refused (7) | refused | none |
| 26 | `tester-route.js`: `error` of a test, the page does not show it | no such target in this start (28) | unknown target in this session (30) | unknown; session | none |

## What stays, on purpose

- **Case of headings and buttons:** as today (a title starts with a capital, a value does not). Only row 4 breaks it.
- **`connecting`** on a target: `ksproxy status` and `list_targets` say the same word.
- **`running here`, `running elsewhere`, `opening elsewhere`, `closing`, `stopped`** (`web/data.js`): they are compared as values.
- **`set`, `missing`, `not used`:** the server sends them and the page compares them.
- **`[hidden]`:** the JSON view compares it. **`unknown name`:** it is a key of the counts and a filter value.
- **Group names** of Commands: `commands.js` filters by them.
- **`denied`** in counts and legends: as the summary of a session. **`DENIED`:** a status word.
- **`in one start`** (`start --project a,b`): `--help` says the same.
- **Menu `Logs`, `Reviewer`, `Listener`, `Since`, `As run`:** no rule asks for another word. The screen's box says `review`; the dictionary word for who judges is `reviewer`.
- **Frozen:** status words, the JSON of the page's API (field names, `code` values, stream types `t`), URLs, ids, class names, `data-*` values, cookie names.
- **API `error` texts** `key needed`, `too many tabs`, `not found`, `failed`: they break no rule.

## What was checked before proposing a new word

Searched in `src/`, `test/`, `e2e/`, `scripts/` for each old text of section B, and for:

- comparisons, `Set` and `Map` keys, regexes and `data-*` values that hold a shown word (the list above is what came out);
- the client script (`run.js`, `views.js`, `store.js`, `log-table.js`): it selects by `data-*` and tags, never by a shown text;
- `e2e/` and `scripts/`: no match that reads a page text (`scripts/e2e.sh` has "No logs" in a comment);
- the panel key `settings`, the class `panel settings` and `settings-json`: keys, not the label. They stay.
- the filter of Commands searches the sentences: a search for `live` or `entries` finds less afterwards. No test searches these.

## C. Counts

| What | Number |
|---|---|
| Texts of `words.js` | 153 |
| Different sentences and phrases of `commands.js` | 66, in 26 commands |
| Texts that change | 26 (8 page words, 11 command sentences, 7 server side and code) |
| Copies worded differently from the lists of steps 2 to 4 | 13 (rows 1, 3, 6, 8, 9, 12 to 15, 17 to 20) |
| Known list | 200 to 189 (11 web texts leave; the brief says 10, the file holds 11) |
| `NOT_IN_THE_LIST` | 44 to 39 |

## D. Open questions (my pick first)

1. Rename the panel `Settings` to `Fields`? **yes** / no
2. Commands screen keeps its own "Opens …" sentences, and shares only the 2 equal ones? **yes** / no
3. Reword the two API `error` texts that the page never shows (rows 25, 26)? **yes** / no
4. Keep `connecting` rather than `opening`? **yes** / no
5. Split the match by a flag, and print `could not read the inventory` on the page? **yes** / no
