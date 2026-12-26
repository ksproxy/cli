# Port of 0.31.0

What `git diff v0.30.0 origin/main -- src bin` changes (24 files of `src/`, none of `bin/`), and what the trunk (`rust-trunk-031`) did.

## Done by the trunk

- Merge of `origin/main` (0.31.0); 0.31.0 in `Cargo.toml` and `Cargo.lock`.
- Recorded again with Node 26.15.1: `rust/answers/`, `wire/tests/cases/log-format.jsonl.gz`, `screen/tests/pictures.jsonl.gz`, `commands/tests/random/cli.jsonl.gz` and `expose.jsonl.gz` (`RECORDED` is 0.31.0 again: the usage text changed).
- `mcp-template <claude|codex|gemini|cline|json>` (`src/agent-md.js`, `src/cli.js`): `agent/src/agent_md.rs`, `commands/src/cli.rs`, test first.
- `src/web/page/commands.js` needs nothing: the program holds the file of `src/` itself.

## Left: one piece, `screen/`

| Branch | Model | JavaScript | Rust files it owns |
| --- | --- | --- | --- |
| `rust-031-screen` | Sonnet, Opus review | `start-screen/state.js`, `view.js`, the `glyph` of each `kinds/*/index.js`, `PORT_GLYPH` of `audit.js` | `screen/` (`src/view.rs`, `src/state.rs` and their tests) |

- The logo of a kind stands before its letters in the list of targets: a sign, a blank, a space. A kind of the owner has a blank in place of the sign.
- Node takes the logos from its kinds, by label. The screen needs only the label, so a table in `screen/` holds them; no crate of a kind changes and there is no stub.
- `count_status`, and the line under the list: `1 up · 1 down` with the range before it when the list scrolls, its colours, and what goes first in a narrow window.

## Red on the trunk: 11 tests, all in `ksp-screen`

- `tests/beside_node.rs`: `a_box_open_at_the_end`, `a_password_question_over_the_screen`, `a_reconnect_with_r`, `a_resize_while_calls_run`, `a_stop_at_each_view`, `the_box_of_a`, `the_box_of_a_call_with_its_rule`, `two_projects`.
- `tests/pictures.rs`: `random_states_are_drawn_as_node_draws_them`.
- `src/`: `tests::beside::random_steps_are_drawn_as_node_draws_them`, `view::tests::table_lines_answers_as_node`.

`tests/random_sessions.rs` runs only when asked for; it has not run on this trunk, and its first line still says Node 0.30.0.
