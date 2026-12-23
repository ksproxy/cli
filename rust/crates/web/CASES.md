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

## test/web-data.test.js

Tests in `src/data_tests.rs`, with the recorded answers of `web.data` (answers_as_node).

| Test | Rust |
| --- | --- |
| the limits and the words | the_limits_and_the_words |
| readProjects: no project at all is a valid answer | no_project_at_all_is_a_valid_answer |
| readProjects: every inventory file, with its targets and whether each has a tunnel | every_inventory_file_with_its_targets_and_whether_each_has_a_tunnel |
| writtenOf: the entry of a valid target as the file has it, never part of the target; none for another object | written_is_the_entry_of_a_valid_target_as_the_file_has_it |
| readProjects: a target with a portforward has its name and a tunnel; the entries are no targets | a_target_with_a_portforward_has_its_name_and_a_tunnel_and_the_entries_are_no_targets |
| readProjects: a broken inventory has the error of ksproxy list in place of its targets | a_broken_inventory_has_the_error_of_list_in_place_of_its_targets |
| readProjects: a projects folder that cannot be read is a problem, and the default is still read | a_projects_folder_that_cannot_be_read_is_a_problem |
| readProjects: with the last result, only a file that changed is read again | with_the_last_result_only_a_file_that_changed_is_read_again |
| sessionView: a project that never ran is stopped | a_project_that_never_ran_is_stopped |
| sessionView: a session that died and left its files is stopped | a_session_that_died_and_left_its_files_is_stopped |
| sessionView: running elsewhere when the process lives and the control socket answers, which gets no request | running_elsewhere_when_the_process_lives_and_the_control_socket_answers_which_gets_no_request |
| sessionView: running, takes no requests when the process lives and the control socket does not answer | running_takes_no_requests_when_the_control_socket_does_not_answer |
| sessionView: running here for a project of this screen, the default too | running_here_for_a_project_of_this_screen_the_default_too |
| sessionView: closing after a CLOSING line, and stopped after CLOSED | closing_after_a_closing_line_and_stopped_after_closed |
| sessionView: opening elsewhere after an OPENING line without READY | opening_elsewhere_after_an_opening_line_without_ready |
| sessionView: a start that ended without READY, every target SKIPPED, is stopped | a_start_that_ended_without_ready_every_target_skipped_is_stopped |
| sessionView: a start may still connect to the first servers of its tunnels, which writes no line | a_start_may_still_connect_to_the_first_servers_of_its_tunnels |
| sessionView: the ports of the owner open last, so a start whose ports were all SKIPPED is stopped, also with a tunnel in its file | the_ports_of_the_owner_open_last |
| sessionView: a target through a cluster makes no start wait: its cluster was SKIPPED and it was not picked, so the start is stopped | a_target_through_a_cluster_makes_no_start_wait |
| sessionView: a start killed while it opened does not keep a later failed start opening | a_start_killed_while_it_opened_does_not_keep_a_later_failed_start_opening |
| sessionView: the pid of a killed session is not the pid of the next start | the_pid_of_a_killed_session_is_not_the_pid_of_the_next_start |
| sessionView: closing without a session file is stopped once the process of its READY is gone | closing_without_a_session_file_is_stopped_once_the_process_of_its_ready_is_gone |
| sessionView: a project that starts elsewhere while the page is open | a_project_that_starts_elsewhere_while_the_page_is_open |
| sessionView: the state of a target is the session file, then the lines after the last session_start | the_state_of_a_target_is_the_session_file_then_the_lines_after_the_last_session_start |
| sessionView: a target that went down an hour ago, more than 2,000 entries back in an older log file | a_target_that_went_down_an_hour_ago_in_an_older_log_file |
| sessionView: after a target_reconnect the session file counts again once it is newer | after_a_target_reconnect_the_session_file_counts_again_once_it_is_newer |
| sessionView: calls are counted from the last session_start, once each | calls_are_counted_from_the_last_session_start_once_each |
| sessionView: a log renamed, cut short or taken away is read again from its start | a_log_renamed_cut_short_or_taken_away_is_read_again_from_its_start |
| sessionView: a session.json with wrong types, wrong names and 10,000 targets | a_session_file_with_wrong_types_wrong_names_and_10000_targets |
| sessionView: values too deep for JSON.stringify do not throw | deep_values |
| sessionView: a session with other rules than the file has | a_session_with_other_rules_than_the_file_has |
| sessionView: a log file seen under two names is read once | a_log_file_seen_under_two_names_is_read_once |
| sessionView: only the last part of a large log file is read | only_the_last_part_of_a_large_log_file_is_read |
| no function starts a program: no ps, no ssh, nothing | no_function_starts_a_program |
| sessionView with askOnce: the control socket is asked again only when the session file changed | with_ask_once_the_control_socket_is_asked_again_only_when_the_session_file_changed |
| inventoryOf: the valid inventory of a Project, null for one whose file is not valid; LINE_STATES | the_inventory_of_a_project_and_the_states_of_the_lines |
| sessionView with a tally of the caller reads no log; sessionTargets reads the session file alone | with_a_tally_of_the_caller_no_log_is_read_and_session_targets_reads_the_session_file_alone |

## test/web-state-parts.test.js (the parts that test src/web/read.js)

Tests in `src/read_tests.rs`, with the recorded answers of `web.read`. That of `read.rs` that the other cases reach
through the state (first read, older lines, one record) is tested there too.

| Test | Rust |
| --- | --- |
| sessionForwards: none, no file, the same stamp, a broken file, and a list | session_forwards_none_no_file_the_same_stamp_a_broken_file_and_a_list |
| tokenDates: none, a token, and a named pipe or a large file in its place without a wait | token_dates_none_a_token_and_a_pipe_or_a_large_file_in_its_place |

## test/warn-message.test.js

| Test | Rust |
| --- | --- |
| a long WARN of start is kept whole in the log, and the record that the web page opens holds all of it | a_long_warn_is_kept_whole_in_the_log_and_in_the_record_that_the_page_opens (read_tests.rs: what the page reads); Root: crates/ksproxy/tests/web_warn_message.rs (what start writes) |
| message is kept up to 2000 characters, as command is, and short stays at 120 | a_long_warn_is_kept_whole_in_the_log_and_in_the_record_that_the_page_opens |

## test/inventory-targets.test.js (the parts of src/web)

| Test | Rust |
| --- | --- |
| the page reads a valid file in the new form as one in the older form, and the entries of a file that is not valid in each form | a_file_in_the_new_form_reads_as_one_in_the_older_form |
| the page says why a file with a key twice is refused and shows the entries that are left of it, and none of another object than "targets" | a_file_with_a_key_twice_is_refused_and_shows_what_is_left |
