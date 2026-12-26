# Step 3 preview: the texts of the interactive screen

A preview for the owner. Nothing is built. Remove this file before any merge. Read from `origin/main` 9540f429.

## A. Design in short

- **New file.** `src/texts/screen.js`, so that `status.js` stays the log and status list. It exports two lists:
  - `SCREEN_TEXTS`: messages, hints, bars, counts. All forms of `docs/LANGUAGE.md` hold.
  - `SCREEN_LABELS`: box titles and headings (`Connect an agent`, `Web page:`). A capital first letter is allowed there only.
- **`sayText`** reads both lists too. It needs no new syntax.
- **Fixed widths and padding.** An entry holds words only. `padEnd(11)` of the `?` box and the table columns stay in code.
- **Cut with `…`.** `fit()` runs on the result of `sayText`, as today.
- **Key letters inside a label.** A bar is one whole entry, keys included. Painting finds keys by their place, as today.
- **Colour.** No codes in entries. Code paints after `sayText`, as today.
- **Short keys bars.** Today `shortBar` searches the bar for `↑↓ select`, `t hide table` and `tab switch`. These are
  words used as data. They become 4 entries (2 short forms of 2 bars), with the same output.
- **One new helper.** It prints the long form of a text when it fits the window, else the short form. Needed for 3
  texts of the bottom line that grow (rows 3, 4, 5). A resize chooses again.
- **`SURFACE` gets** `src/start/screen/` `view.js`, `state.js`, `boxes.js`, `connect.js`, `index.js`.
  Not `keys.js`, `places.js`, `term.js`, `history.js`, `install-icons.js`: they show no text of their own.
- **Not in step 3.** The label `all projects` (`cli.js`); the field names of a target box (`src/web/fields.js`, the
  web page); the words of each kind; rows that `start` sends to the log (step 2); the line that says the font was installed.

### Cost

| What | How much |
|---|---|
| source files | 1 new, `say.js`, and 6 of `src/start/screen/` (`term.js` for one word) |
| call sites | about 80 |
| tests | `test/texts.test.js`, `test/language.test.js` (215 to 211), `language-known.json` |
| tests with changed strings | 7 files, about 51 lines: `start-screen-` control, view, boxes, history, connect, term; `start-interactive-cli` |
| golden screens | none in `test/golden/`; the expected screens are inside the test files above |
| documents | `START-INTERACTIVE.md` (about 12 places and 4 examples), `LOGIC.md` (its screen diagrams) |
| `site/index.html`, `README.md` | no change: they quote no text of the screen |
| `docs/SESSION-AND-LOG.md` | not opened. It may quote these texts and is the owner's to update |

## B. Every text that would change

Width = places that the text has, at 80 columns / at 20 columns (the narrowest at which a box shows; the screen itself
has no set minimum). Lengths include the leading blank of the bottom line. `web1`, `DB_PASSWORD`, `3f9` are examples.

| # | File | Today | After | Rule | Width 80/20 | Length |
|---|---|---|---|---|---|---|
| 1 | view.js, table bar | `↑↓ select  v view  tab switch  t hide table  ? more  q quit` | `↑↓ select  v view  Tab switch  t hide table  ? more  q stop` | stop, not quit; key name `Tab` | 80/20 | 60 → 60 |
| 2 | view.js, log bar | `… tab switch  … q quit` | `… Tab switch  … q stop` | same | 80/20 | 80 → 80 |
| 3 | index.js | `stop ksproxy and close every target? y/n` | `… target? (y/n)`; short: today's | question form `(y/n)` | 80/20 | 41 → 43 |
| 4 | index.js | `web1 is up: reconnect? y/n` | `"web1" is up: reconnect? (y/n)`; short: today's | quotes; `(y/n)` | 80/20 | 27 → 31 |
| 5 | index.js | `DB_PASSWORD (typed hidden): ` | `DB_PASSWORD (hidden, Enter to skip): `; short: `DB_PASSWORD (hidden): ` | question form | 80/20 | 29 → 38 (short 23) |
| 6 | boxes.js | `review: model approved` | `review: approved` | not `model approved` | 68/16, wraps | 22 → 16 |
| 7 | boxes.js | `size: out 12B, err 0B` | `size: out 12 bytes, err 0 bytes` (`1 byte`) | units: `B` only in columns; plural | 68/16, wraps | 21 → 31 |
| 8 | index.js, box | `this row is no longer kept` | `this line is no longer kept` | line of the log, not row | 68/16, wraps | 26 → 27 |
| 9 | index.js, boxes.js | title `row` | title `line` | same | 69/17 | 3 → 4 |
| 10 | index.js | `no earlier rows in the log` | `no old lines in the log` | line, not row | 80/20 | 27 → 24 |
| 11 | index.js | `no row with an id that starts with 3f9` | `no line id starts with "3f9"` | line; value in quotes | 80/20 | 39 → 29 |
| 12 | state.js, marker | `── earlier runs above · this run below` | `── old sessions above · this one below` | `run` is a verb; say session | 80/20 | 40 → 40 |
| 13 | boxes.js, `?` box | `h  history    earlier runs` | `h  history    old sessions` | same | 76/16 | 26 → 26 |
| 14 | connect.js | `none (start with --view)` | `none; start with --view` | `;` between reason and fix | 76/16 | 26 → 25 |
| 15 | connect.js | `ended` (web page stopped) | `stopped` | stop, not end | 76/16 | 7 → 9 |

Not shown on screen: `input ended` (`term.js`, `index.js`) becomes `input closed`. It is data, not a text.

**Fit.** Rows 3, 4 and 5 grow on a line that is cut. The short form keeps them whole wherever they are whole today.
Rows 6 to 9 are in a box that wraps or has room. All others are as short as today or shorter.
"Old" replaces "earlier" so that rows 12 and 13 keep their exact length.

**Frozen.** Key letters, status words, icons, tab order, layout and colours stay.
No test or script of ours waits for a changed text by its position. `scripts/test-binary.mjs` waits for the
`Web page: <address>` line of the normal screen, which does not change.

### Strings that are also data (checked)

| String | Use | Effect |
|---|---|---|
| `tab switch`, `↑↓ select`, `t hide table` | `shortBar` searches and replaces them | replaced by short entries |
| `input ended` | compared in `index.js`, asserted in the term test | rename both sides |
| `ended` | `start.js` and `start-many.js` pass it; `connect.js` prints it | keep the value, map it to `stopped` when shown |
| `q`, `tab`, `v`, `a`, `?` | key names of `keys.js` | unchanged; the bar text `Tab` is not the key name |
| `↑↓ PgUp PgDn ? a v Esc` | a regex paints them in the box bar | box bar unchanged |
| `N up`, `N down` | `indexOf` finds them to paint them | built from the same entries |
| `exit ` | `startsWith` on the status of the log | unchanged |
| `keys` of the `?` box, `marker` | compared as ids | not texts, unchanged |
| `row` (box title), `model approved` | grep of `src`, `bin`, `scripts`: not compared | free to change |

## C. Counts

| What | Number |
|---|---|
| texts of this surface | about 77 |
| texts that change on screen | 15 (plus 1 data word) |
| same words as the step 2 list: reuse the entry | 9: 5 column headers, `N up`, `N skipped`, `N with a warning`, `N targets: …` |
| one text with different wording elsewhere | 3, listed below |
| known list | 215 to 211 (`model approved`, `input ended`, both bars) |
| `NOT_IN_THE_LIST` | stays at 44: no screen file is listed today, and step 3 adds no exception |

Copies with different wording, all kept in step 3:

- `connect an agent` (`?` box) and `Connect an agent` (box title).
- `the reconnect failed` (screen) and `the reconnect failed inside ksproxy start` (log). The long one would be cut.
- `waiting for the passphrase of the store` (screen) and `… in the terminal of start` (`ksproxy reconnect`).

## D. Open questions (my pick first)

1. **Case of titles and headings** (`Connect an agent`, `more`, `line`, `Web page:`): **keep** / change.
2. **Quit key:** **`q stop`** and `(y/n)` as in row 3 / keep `q quit` with an exception in the word test.
3. **Key name on the bar:** **`Tab`** / keep `tab`.
4. **Earlier runs:** **`old sessions`** / keep `earlier runs`.
5. **Narrow window:** **two forms** for rows 3 to 5 / keep those three as today.
