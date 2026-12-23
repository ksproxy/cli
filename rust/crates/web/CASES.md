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

## test/web-fields.test.js

Tests in `src/fields_tests.rs`, with the recorded answers of `web.fields` (answers_as_node). The inventories of
test/web-fixtures.js are in `tests/data/fixtures.json`.

| Test | Rust |
| --- | --- |
| the fields of a target of each kind: only those of the list, never a marked value, never a connection | the_fields_of_a_target_of_each_kind |
| the list of fields: the description, the names of the credential variables, read-only, the TLS mode, the limits and the name of a portforward | the_list_of_fields |
| every field name of the list is a key of the targets of its kind, as validated or as written in the file | every_field_name_is_a_key_of_the_targets_of_its_kind |
| a target with only what it needs shows its needed fields: every default is left out | every_default_is_left_out |
| a field of a later version is not shown; a value of another type in a field of the list shows as set | a_later_field_is_not_shown_and_a_value_of_another_type_shows_as_set |
| an entry of a file that is not valid shows each field of the list that it has as set, and no other | an_entry_of_a_file_that_is_not_valid_shows_each_field_of_the_list_as_set |
| the rules of a target, whole: allow any, word rules, mcp rules with arguments, and block | the_rules_of_a_target_whole |
| the fields give no warnings of ksproxy check | the_fields_of_a_target_of_each_kind (a row is a name and a value; no other function gives a target's text) |
| jsonOf: the entry as written, name first, each key shown only by the allowlist, every other value exactly [hidden] | json_of_shows_a_key_only_by_the_list_and_every_other_value_is_hidden |
| jsonOf: the fields that the table shows show as written; the credential variables only as names; rules whole | json_of_shows_the_fields_of_the_table_as_written, json_of_shows_of_a_source_only_where_its_value_comes_from |
| jsonOf: allow any stays any; a value of the wrong type is hidden; a later field is hidden; a list is one value | json_of_hides_a_value_of_the_wrong_type_and_a_later_field |
| jsonOf: an entry of a file that is not valid shows its name and every other value as [hidden], rules included | json_of_an_entry_that_is_not_valid_shows_its_name_only |
| jsonOf: where the entry as written is not there, the keys of the validated target follow the same allowlist; none at all gives null | json_of_without_the_entry_follows_the_validated_target |
