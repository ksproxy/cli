# Port of 0.32.0

What `git diff v0.31.0 origin/main -- src bin` changes (24 files of `src/`, none of `bin/`; it holds 0.31.1), and what the trunk (`rust-trunk-032`) did.

| JavaScript | What changed |
| --- | --- |
| `icons.js` (new), `kinds/*/index.js` (16), `audit.js` | the logos are signs of ksproxy's own font, from U+100000, one list (`ICONS`) |
| `start-screen/icons.ttf`, `start-screen/install-icons.js` (new) | the font, and its installation |
| `cli.js` | `beforeOpen`: install the font, then one line on standard error |
| `start-screen/view.js` | shorter bars with `? more`; the box of `v` is always 72 wide with 15 rows of text; those of `a` and `?` grow |
| `start-screen/boxes.js`, `index.js` | the box of `?`; a key that it names closes it and does its work; `beforeOpen` |

## The font: what is written, and where

`install-icons.js` writes one file, `ksproxy-icons.ttf` (mode 0644), into the fonts folder of the user: `~/Library/Fonts` on macOS; on Linux `$XDG_DATA_HOME/fonts` when that is absolute, else `~/.local/share/fonts`. Only when `start --interactive` is about to open its screen. It makes the folder when it is missing, writes through a temporary file and a rename, leaves a file with the same bytes and anything that is no regular file (a symlink is not followed), runs no program, and says nothing when it fails.

## Done by the trunk

- Merge of `origin/main` (0.32.0); 0.32.0 in `Cargo.toml` and `Cargo.lock`.
- Recorded again with Node 26.15.1: `rust/answers/` (new: `start-screen.install-icons.jsonl.gz`, which no Rust test reads yet), `wire/tests/cases/log-format.jsonl.gz`, `screen/tests/pictures.jsonl.gz`. `block.jsonl.gz` is kept as before (`answers/README.md`). The random streams of `commands/tests/random` still hold.
- The lines of `cli.js`, in `commands/src/cli.rs`, through the seam `Screen::before_open` (tested in `screen/src/tests.rs`).
- `audit.js` needs nothing outside `screen/`: the logos are its table.
- Stub `ksp_screen::install_icons::install_icons(env, platform) -> Option<String>`: writes nothing.

## Leaves: both merged

| Branch | Model | JavaScript | Rust files it owns |
| --- | --- | --- | --- |
| `rust-032-screen` | Sonnet, Opus review | `icons.js` (the signs), `boxes.js`, `index.js`, `view.js` | `screen/` but `src/install_icons.rs`; also the three Minor of the review of `rust-031-screen` |
| `rust-032-icons` | Sonnet, Opus review (it writes into the home folder) | `install-icons.js` | `screen/src/install_icons.rs` and a new `screen/src/install_icons/`; one new test file in `ksproxy/tests/` |

- `rust-032-icons`: the font is `src/start-screen/icons.ttf`, taken into the program (`include_bytes!`, as `web/src/page_files.rs` takes the page); `scripts/build-binary.mjs` and `build-icons.py` have nothing to port. Its tests: `test/install-icons.test.js`, the answers of `start-screen.install-icons`, and the four tests of the font in `test/start-interactive-cli.test.js` against the program.
- From the merge of `rust-032-icons` on, a `start -i` writes into the home folder: every test world that opens the screen needs a `HOME` of its own and no `XDG_DATA_HOME` (`test/guard.js` does the same for Node).

## Red on the trunk before the leaves: 15 tests, all in `ksp-screen`, all for `rust-032-screen`

- `tests/beside_node.rs`: `a_box_open_at_the_end`, `a_password_question_over_the_screen`, `a_reconnect_with_r`, `a_resize_while_calls_run`, `a_stop_at_each_view`, `the_box_of_a`, `the_box_of_a_call_with_its_rule`, `two_projects`.
- `tests/pictures.rs`: `random_states_are_drawn_as_node_draws_them`.
- `src/`: `tests::beside::random_steps_are_drawn_as_node_draws_them`, `view::tests::box_keys_answers_as_node`, `box_over_answers_as_node`, `popup_width_answers_as_node`, `table_lines_answers_as_node`, `the_table_of_logos_holds_just_those_of_src`.

`tests/random_sessions.rs` runs only when asked for; it has not run on this trunk.

## Notes

- `tests/beside_node.rs` `the_box_of_a_with_view` is red too: it compares only with `KSC_PROGRAM` set, and without it only says so and passes.
- `ksproxy/tests/start_interactive.rs` takes `XDG_DATA_HOME` out of its world, so that no font goes into the folder of who runs the tests.
- `commands` `expose_process::a_pipe_that_is_closed_ends_it_with_1` failed once under load for the reviewer, then passed twice.
- `screen/tests/pictures.mjs` still sets `canSecret`, which the screen no longer reads. It is left on purpose and can go at the next recording.
- `origin/main` has moved on (`da9c5dbd` moves `install-icons.js` to `src/start/screen/`). It is not merged here: 0.32.0 is finished first.
