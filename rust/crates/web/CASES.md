# The cases of the part web

Each `test(...)` of the JavaScript files of this part, and the Rust test that covers it. "Root": a test that needs the
program file, in `crates/ksproxy/tests/`; it passes when all four parts are in.

## test/rules-history.test.js

Tests in `src/rules_history_tests.rs`.

| Test | Rust |
| --- | --- |
| the path: logs/rules.jsonl of the state folder given, or of the project of an environment | the_path_is_logs_rules_jsonl_of_the_state_folder_or_of_the_project |
| recordRules: one record for every target of the inventory, in one file of mode 0600, with allow and block only | one_record_for_every_target_mode_0600_with_allow_and_block_only, the_record_of_a_validated_inventory_is_written_by_the_public_function |
| recordRules: a start with the same rules writes nothing; a change, a new target or rules that come back write one record each | the_same_rules_write_nothing_a_change_writes_one_record_each |
| recordRules: a target whose rules hold a hidden piece of its address gets no record; the others do | rules_that_hold_a_hidden_piece_of_the_address_get_no_record |
| recordRules: a file that cannot be read or written throws, for the one WARN of start | a_file_that_cannot_be_read_or_written_is_an_error |
| a reader ignores a line that is garbled, lacks a field, has a field of the wrong type or a hash that does not match | a_reader_ignores_a_bad_line |
| latestRules, rulesAt and ruleTextAt: the rules of a target by its newest record or by an id, and the text of one rule | latest_rules_rules_at_and_rule_text_at |
| ruleTextAt: a rule that is neither a text nor an MCP rule gives no text | a_rule_that_is_no_text_and_no_mcp_rule_is_written_as_node_writes_it |
| historyRecords: read again when the file changed, [] when there is none or it cannot be read, and at most the last READ_BYTES | read_again_when_the_file_changed_nothing_when_it_cannot_be_read_and_at_most_the_end |
| namedVersions: the ids that the current and the rotated audit logs of a folder name in rulesVersion | named_versions_of_the_current_and_the_rotated_logs |
| compacted: the newest record of each target, and the first record of a target and id that a log names | compacted_keeps_the_newest_of_each_target_and_the_first_of_a_named_id |
| recordRules compacts a history over the limit at start: what a kept log names stays, the rest goes, then the new records | a_history_over_the_limit_is_compacted_at_start |
| a torn last line does not swallow the next record: the new record starts on a line of its own; an empty file needs no newline | a_torn_last_line_does_not_swallow_the_next_record |

## test/rules-history-boundary.test.js

Tests in `tests/rules_history_boundary.rs`. A crate reaches only what its `Cargo.toml` names, so the walk is over those.

| Test | Rust |
| --- | --- |
| no module that decides imports the rules history, directly or through another module | no_crate_that_decides_reaches_the_rules_history |
| the walk finds an import of the history where there is one, and tools.js reaches the pure id | the_walk_finds_the_history_where_it_is_used |
