# Port of 0.30.0

What `git diff v0.29.0 origin/main -- src bin` changes (10 files of `src/`, none of `bin/`), who ports each, and what the trunk (`rust-trunk-030`) did already.

The rules of a leaf are those of section 7 of the plan: its own branch from `rust-trunk-030`, only its own files, test first, lines added to `rust/DIFFERENCES.md` at the end of their section. No leaf edits `Cargo.toml`, `Cargo.lock`, `rust/answers/` or a file of another leaf. The Node version is right.

## Done by the trunk

- Merge of `origin/main` (0.30.0, with the README line after it); 0.30.0 in `Cargo.toml` and `Cargo.lock`. The `package.json` files under `npm/` carry no version.
- Recorded again with Node 26.15.1: `rust/answers/`, `wire/tests/cases/log-format.jsonl.gz` (now also from `start-screen-history`), `screen/tests/pictures.jsonl.gz`. The random calls of `wire` came out unchanged.
- `Format::Dated` (`DATED_FORMAT`) in `wire/src/log_format.rs`, finished, with its mark in the cases.
- Stubs: `ksp_wire::log_read::last_rows` (gives nothing), `ksp_screen::history::earlier_rows` with `Project`, `Earlier`, `Options`, `HISTORY_ROWS` (gives nothing).
- `ScreenOptions::verbose`, passed by `commands/src/cli.rs` (the one line of `src/cli.js`). No leaf for `commands` or `start`.

## Leaves: all three can start at once

| Branch | Model | JavaScript | Rust files it owns | What changed |
| --- | --- | --- | --- | --- |
| `rust-030-log` | Opus (wire) | `log-read.js` (`log-format.js` is done) | `wire/src/log_read.rs`, `wire/src/log_read/`, `wire/tests/random_log_read.rs` | `bare` takes server names out of `message`, `reason` and `short` (the look-aheads of `UNNAMED` by hand: no new package); `last_rows` |
| `rust-030-history` | Sonnet | `start-screen/history.js` | `screen/src/history.rs` and a new `screen/src/history/` | `earlier_rows`: the logs of each project, what keeps its text, merged by time, ids of the columns, lines of `Format::Dated` |
| `rust-030-screen` | Sonnet, Opus review | `start-screen/boxes.js`, `connect.js`, `index.js`, `state.js`, `term.js`, `view.js` | `screen/` but `src/history.rs` and `src/history/` | `a` opens a box of whole lines in place of the page of `c` (`Term::page` and `back` go); `g` goes, `/#` goes to an id, the hint of the empty `/`, pastes; the list of targets scrolls (10 rows, `PgUp`, `PgDn`, `Home`, `End`); `h` with the marker row, `show_history`, `hide_history`; the date in the box of an earlier row |

`web` has no leaf: `log` changes `bare`, and the merge of it changes `web/src/state.rs` as well, where `cells_of` called `bare` for an OPENING line only; Node calls it for every entry (`src/web/state.js`, `cellsOf`), so the lines of the page named a server until then.

## Between leaves

- `history` needs `bare` and `last_rows` of `log`; `screen` needs `earlier_rows` of `history`. Both compile against the stubs, and the tests that show earlier rows pass only after the merge of all three.
- `Earlier` has no id and no mark: `screen` gives each row of it its own, and keeps the time the start began (`Options::before`, in milliseconds).
- Node leaves out an entry whose line or box cannot be made. In Rust the line is `Option`, and `history` does not build a box.

## Node tests to port

- `test/start-screen-history.test.js` (new, 601 lines): the cases of `bare` and `lastRows` to `log`, those of `earlierRows` to `history`, those of the key `h` to `screen`.
- `test/start-screen-control.test.js`, `-view.test.js`, `-connect.test.js`, `test/start-interactive-cli.test.js`: `screen`. `test/start-screen-term.test.js` lost the tests of the page.

## Tests that fail on the trunk

11 tests, all for want of the port; fmt and clippy are clean.

| Leaf | Tests |
| --- | --- |
| `log` | `ksp-wire --lib`: `log_read::tests::the_recorded_answers` |
| `screen` | `ksp-screen --lib`: `connect::tests::connect_lines_answers_as_node`, `view::tests::box_over_answers_as_node`; `--test pictures`: 1; `--test beside_node`: `a_password_question_over_the_screen`, `a_reconnect_with_r`, `a_resize_while_calls_run`, `a_stop_at_each_view`, `the_box_of_a_call_with_its_rule`, `the_page_of_c`, `two_projects` |
| `history` | none: no test of it exists in Rust yet |

The random streams of `agent/tests/diff` and `commands/tests/random` are still those of 0.29.0, and say so (`RECORDED`): what they run did not change.
