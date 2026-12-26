# Port of 0.32.0

What `git diff v0.31.0 origin/main -- src bin` changes (24 files of `src/`, none of `bin/`; it holds 0.31.1), and what the trunk (`rust-trunk-032`) did. 0.32.0 is ported and merged; `rust` holds it up to `3d7dffd3`.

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
- Recorded again with Node 26.15.1: `rust/answers/` (new: `start-screen.install-icons.jsonl.gz`, read by the tests of `rust-032-icons`), `wire/tests/cases/log-format.jsonl.gz`, `screen/tests/pictures.jsonl.gz`. `block.jsonl.gz` is kept as before (`answers/README.md`). The random streams of `commands/tests/random` still hold.
- The lines of `cli.js`, in `commands/src/cli.rs`, through the seam `Screen::before_open` (tested in `screen/src/tests.rs`).
- `audit.js` needs nothing outside `screen/`: the logos are its table.
- Stub `ksp_screen::install_icons::install_icons(env, platform) -> Option<String>`, filled by `rust-032-icons`.

## Leaves: both merged

| Branch | Model | JavaScript | Rust files it owns |
| --- | --- | --- | --- |
| `rust-032-screen` | Sonnet, Opus review | `icons.js` (the signs), `boxes.js`, `index.js`, `view.js` | `screen/` but `src/install_icons.rs`; also the three Minor of the review of `rust-031-screen` |
| `rust-032-icons` | Sonnet, Opus review (it writes into the home folder) | `install-icons.js` | `screen/src/install_icons.rs` and a new `screen/src/install_icons/`; one new test file in `ksproxy/tests/` |

- `rust-032-icons`: the font is `src/start-screen/icons.ttf`, taken into the program (`include_bytes!`, as `web/src/page_files.rs` takes the page); `scripts/build-binary.mjs` and `build-icons.py` have nothing to port. Its tests: `test/install-icons.test.js`, the answers of `start-screen.install-icons`, and the four tests of the font in `test/start-interactive-cli.test.js` against the program.
- From the merge of `rust-032-icons` on, a `start -i` writes into the home folder: every test world that opens the screen needs a `HOME` of its own and no `XDG_DATA_HOME` (`test/guard.js` does the same for Node).

## Red on the trunk before the leaves

15 tests, all in `ksp-screen`, all mended by `rust-032-screen`.

## Merged after the leaves

- `rust-032-order`: with several projects the targets and lines stand in the order of Node; `mcpkind` runs no `ps` without an `mcp` entry; `base` `end_leftovers`. The screen harness sorts no target rows any more.
- `rust-032-tests`, `rust-032-tests-2`, `rust-032-tests-3`, tests only: names in `/tmp` with a random number where the process id stood, closed ports waited for, the Node that is compared with is said, the deaf stand-in of `mcpkind` reads `initialize` before it closes its input. In the trunk: two folder names made short enough for the Mac copy.
- CI (`rust.yml`, the `check` job of `release-rust.yml`): Node 26.15.1, the program built and named by `KSC_PROGRAM`, and `tools/compared.sh`, which fails a run that compared nothing, compared with another Node, or in which a test returned early.

## Checked at `3d7dffd3`

- The gate five ways (root; tester; Mac copy; `TZ=Etc/GMT-14`; `ulimit -n 256` with 16 threads) with the Node 26.15.1 variables and `KSC_PROGRAM`: each 4695 passed, 0 failed, 45 ignored (root and tester at the merge before the last mend, which changes tests only and passed both ways).
- `screen/tests/random_sessions.rs` beside Node 26.15.1, seeds 1-200: no difference.
- The first run of the last way had one red, `mcpkind` `stdio::a_write_to_a_server_that_exited_or_closed_its_stdin_never_fails_loud`: the stand-in closed its input unread. Mended after that commit.

## Notes

- `screen/tests/pictures.mjs` still sets `canSecret`, which the screen no longer reads. It is left on purpose and can go at the next recording.
- `origin/main` has moved on (`da9c5dbd` moves `install-icons.js` to `src/start/screen/`). It is not merged here: 0.32.0 is finished first.
