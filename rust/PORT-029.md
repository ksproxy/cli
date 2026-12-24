# Port of 0.29.0

What `git diff v0.28.0 origin/main -- src bin` changes (54 files of `src/`, none of `bin/`), who ports each, and what the trunk (`rust-trunk-029`) did already.

The rules of a leaf are those of section 7 of the plan: its own branch from `rust-trunk-029`, only its own files, test first, lines added to `rust/DIFFERENCES.md` at the end of their section. No leaf edits `Cargo.toml`, `Cargo.lock`, `rust/answers/` or a file of another leaf. The Node version is right.

Plans 11 and 12 came out in 0.26.0 to 0.28.0 and are in Rust already: the branch `rust` was made from 0.25.x and merged 0.26.0 to 0.28.0 with their answers.

## Done by the trunk

| JavaScript | Rust | What |
| --- | --- | --- |
| `kinds/own.js` | `base/src/own.rs` | All of it: names, labels, `kinds_of_session`, `raw_kinds`, `session_kinds`, `own_name_of_tool`, `checked_kind`, `intern` |
| `kinds/own.js` `ownKind` | `data/src/command/own.rs` | A kind of the owner, which hands each call to the command kind (also `probe`, `probe_every`, `up_message`) |
| `kinds/command/index.js` | `data/src/command.rs` | `validate` under a key, the `AGENT.md` section under a title and a tool. The ping is the leaf `ping` |
| `kinds/index.js` | `kinds/src/lib.rs` | `oracle`, `cassandra`, `mssql` registered in their places, each a stub in `sql/src/NAME.rs` that refuses every target |
| `kinds/engines/command.js` | `base/src/command.rs` | `Client::files`, private files of mode 0600 |
| `paths.js` | `base/src/paths.rs` | `cqlsh_bin`, `sqlcmd_bin`, `sqlplus_bin` |
| `credentials.js` | `base/src/credentials.rs` | The keys of `credentials` and the plain user of the three kinds |
| the seams | `base/src/traits.rs` | `Kind::base_key`, `own_kind`, `own_description`, `up_message`, `probe_every` (`ProbeEvery`), `Kinds::with_own` and `Clone`, `OpenCtx::checking`; `start/src/open.rs` `TargetContext::checking` |
| `kindsOf`, `keepKinds` | `inventory/src/inventory.rs` | `Inventory::kinds(&kinds)`; the list it adds is empty until the leaf `inventory` fills it |
| `kinds/engines/sql.js` | `sql/src/engines/sql.rs` | The variants `Cql`, `Tsql`, `Oracle` of `Dialect` with their quotes. The reading is the leaf `sql-reader` |
| version | `Cargo.toml` | 0.29.0, as `package.json` |

## Wave A: at the same time

| Branch | Model | JavaScript | Rust files it owns | What changed |
| --- | --- | --- | --- | --- |
| `rust-029-sql-reader` | Opus (rule check) | `kinds/engines/sql.js` | `sql/src/engines/sql.rs`, `sql/src/engines/sql/`, `sql/src/engines/sql_service/decide.rs` | Dialects `cql`, `tsql`, `oracle`: quotes, `$$`, comments, numbers, uuid, signs of a name, one-line statements, the lists of client words, `valueLength` by dialect |
| `rust-029-sql-service` | Sonnet, Opus review (TLS) | `kinds/engines/sql-service.js`, `sql-connection.js`, `relay.js`, `trust.js` | `sql/src/engines/sql_service.rs`, `sql_service/client.rs`, `sql_service/kind.rs`, `sql_connection.rs`, new `engines/relay.rs`, `postgres.rs`, `mysql.rs`, `sqlite.rs`, `base/src/trust/` | What a kind may choose (questions, database key, tls modes, open checks), input and files of a run, `passed` and `clean_stdout`, the TLS relay with its second handshake, one text of `trust` |
| `rust-029-ping` | Sonnet | `kinds/command/index.js` | `data/src/command.rs` | `ping`, `pingEvery`; open, doctor and probe run it; its line with secrets hidden; `up_message`, `down_message` |
| `rust-029-inventory` | Sonnet | `inventory.js`, `raw-inventory.js`, `json-place.js`, `portforward.js` | `inventory/`, `base/src/json_place.rs` | The key `kinds`, own kinds in `Inventory`, a key written twice at any depth, errors cleaned for the terminal, the three kinds take a `portforward` address |
| `rust-029-log` | Opus (wire) | `audit.js`, `log-format.js`, `log-read.js`, `review.js` | `wire/`, `base/src/audit.rs` | The label of an own kind on a call and a lifecycle line, lines end after UP or DOWN without `-v`, `selectionOf` and the review server take the kinds of the session or inventory |
| `rust-029-agent` | Sonnet | `tools.js`, `mcp.js`, `agent-md.js`, `all-projects.js`, `expose.js` | `agent/` | `NAME_exec` of an own kind, tool lists and `AGENT.md` from the kinds of a session or inventory, `expose` names own kinds and says which word is no kind |
| `rust-029-start` | Sonnet | `start.js`, `start-many.js`, `rule-tester.js` | `start/` but `src/open.rs` | `Inventory::kinds` everywhere, `kinds` in the session file, a timer for each target with `ProbeEvery::Seconds`, the probe stopped by a reconnect or a stop, `up_message`, samplers of the three dialects, the tester takes own kinds |
| `rust-029-screen` | Sonnet | `start-screen/boxes.js`, `index.js`, `term.js`, `view.js` | `screen/` | The box of `v`: width, scroll keys and bar, dim background, the reason of an UP or DOWN row |
| `rust-029-web` | Sonnet | `web/data.js`, `fields.js`, `lines.js`, `project-lines.js`, `state.js`, `tester-route.js`, `rules-history.js` | `web/` | Own kinds (`label`, `base`, `like`), fields and defaults of the three kinds and of `ping`, rules of own kinds recorded |
| `rust-029-commands` | Sonnet | `cli.js`, `doctor.js`, `validate.js`, `expose-cli.js`, `portforward-cli.js` | `commands/`, `start/src/open.rs` | `list`, `check`, `status` take own kinds, the usage for an unknown word of `expose`, `doctor` opens with `checking`, `portforward` lines keep their UP and DOWN text |

`src/web/page/` (6 files) goes into the program as it is; the merge brought it.

## Wave B: after `sql-reader` and `sql-service` are merged

The three kinds need both. Each owns one module and no shared file.

| Branch | Model | JavaScript | Rust files | What |
| --- | --- | --- | --- | --- |
| `rust-029-cassandra` | Sonnet | `kinds/cassandra/index.js` | `sql/src/cassandra.rs` (and `cassandra/`) | cqlsh: options, the statement on standard input, the credentials file, read-only words, the refused commands, the check of the program |
| `rust-029-mssql` | Sonnet | `kinds/mssql/index.js`, `marker.js`, `statements.js` | `sql/src/mssql.rs` (and `mssql/`) | sqlcmd: the file with the marker, the second statement on a read-only target, the pass of a run |
| `rust-029-oracle` | Sonnet | `kinds/oracle/index.js` | `sql/src/oracle.rs` (and `oracle/`) | sqlplus: all on standard input, `sqlnet.ora`, the program folder, the relay, the refusals |

## Packages

None asked for. To look at in `sql-service`: the relay makes a second TLS session on one TCP connection (`secondHandshake`), which `tokio-rustls` can do by taking the stream back; if it cannot, the leaf asks the main session.

## Between leaves

- `Dialect::Cql`, `Tsql` and `Oracle` read like no dialect until `sql-reader` is merged: the tests of `start` samplers and of `web` that decide a statement of the three kinds pass only then.
- The stubs refuse every target, so a test that loads an inventory with one of the three kinds, or compares the sample inventory, the tool list or a list of kinds with 0.29.0, passes only after wave B.
- A kind of the owner can be made and called now; its targets load from an inventory only with `inventory`.

## Tests that fail on the trunk

49 tests, all for want of the port (4,190 and more pass; fmt and clippy are clean). `ksp-` is left out of the crate names.

| Leaf | Tests |
| --- | --- |
| `sql-reader` | `sql --test answers_sql`: all 4 |
| `sql-service` | `sql --test answers_service`: `the_functions_answer_as_node` |
| `ping` | `data --test command_kind`: `the_other_functions_of_the_kind_answer_as_node` |
| `inventory` | `inventory --test answers`: `raw_inventory`; `--test replay`: `the_recorded_answers_of_validate` (make its `cases/` anew); `base --lib`: `json_place::tests::repeated_key_answers_as_node` |
| `log` | `base --lib`: `audit::tests::pure_functions_answer_as_node`; `wire --lib`: `log_format::tests::the_recorded_answers` |
| `agent` | `agent --test agent_md`, `expose`, `mcp_diff`, `tools_answers`: one each |
| `start` | `start --lib`: `rule_tester::tests::the_functions_answer_as_node` |
| `screen` | `screen --lib`: `row_box`, `target_box`, `fit_row`, `box_over`; `--test beside_node`: 6 |
| `web` | `web --lib`: `fields::tests` 4, `lines::tests` 1, `project_lines::tests` 1. Some of `fields` need the three kinds too |
| `commands` | `commands --test cli`: `check::check_needs_a_kind_a_name_and_a_command`, `docs::every_kind_has_its_page_…`, `kinds::check_takes_the_kind_word_mcp_…`, `kinds::the_usage_shows_no_flag_…`, `expose_random`, `random` |
| wave B | `commands --test cli`: `docs::the_table_of_every_kind_…`, `other::every_example_of_a_kind_page_…`; `kinds --test across` 1, `contract` 4 (also needs `ping`), `node_list` 1, `hook_answers` 1 (also `ping`), `inventory` 1; `start --test no_connection`: `every_kind_has_a_case` |

Shared test files in wave B: each of the three leaves adds its own name, at the place of the list, and its own case function to `start/tests/no_connection.rs`. The other tests of `kinds/tests/` take their samples from the kind and need no change.
