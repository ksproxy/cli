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

## test/web-state.test.js

Tests in `src/state_tests.rs`, with the_call_of_a_line_for_the_rule_test for `testLine`.

| Test | Rust |
| --- | --- |
| nothing is read before open and after close, and no timer is left | nothing_is_read_before_open_and_after_close |
| counts for each hour, minute and rule, over midnight | counts_for_each_hour_minute_and_rule_over_midnight |
| lines with ruleAt: counted at the index of the file for its version, or by the text in the rules history; the record shows the text | lines_with_rule_at_are_counted_by_the_version_of_the_file_or_the_history |
| a log renamed between two reads loses no line, and an old place gives its own line until its file is gone | a_log_renamed_between_two_reads_loses_no_line |
| 2,100 lines of 27,000 characters stay under the limit, also with five projects | many_long_lines_stay_under_the_limit_also_with_five_projects |
| 5,000 connections of a port push no call out, in the first read and as they come | many_connections_of_a_port_push_no_call_out |
| each state of a target: from the log while start opens here, then from session.json joined with the log | each_state_of_a_target |
| a project of another start: opening elsewhere from the log, stopped after CLOSED, and a port with a localPort | a_project_of_another_start |
| a target_skipped before session_start stays, with the missing secret of its text | a_target_skipped_before_session_start_stays_with_the_missing_secret |
| a running call, ended, and one whose session died | a_running_call_ended_and_one_whose_session_died |
| 10,000 refused calls with 10,000 made-up target names are one count | many_refused_calls_with_made_up_names_are_one_count |
| a target of each kind, a port forward and extraCaFiles with marks: only fieldsOf, rulesOf, names and states leave | a_target_of_each_kind_only_fields_rules_names_and_states_leave |
| the JSON view of an inventory that is not valid, with a mark in every field and a field of a later version: no mark in the whole stream, every value [hidden] | the_json_view_of_an_invalid_inventory_shows_no_mark |
| a broken inventory, one that cannot be read, a broken session.json and a projects folder that cannot be read | a_broken_inventory_session_file_and_projects_folder |
| no connection to the control socket of this start, and one for each change of the session.json of another | no_connection_to_the_control_socket_of_this_start_and_one_for_each_change_of_another |
| told: only good names, sources and dates; remembered null; stopping; the default project; projects | told_only_good_names_sources_and_dates |
| a project added later is read and followed; one that is gone is no longer; a read that fails is tried again | a_project_added_later_is_read_and_followed_and_a_failed_read_is_tried_again |
| the text an agent typed stands in its log line as typed, and nothing of the connection of the target leaves with it | the_text_an_agent_typed_stands_in_its_line_and_nothing_of_the_connection |
| records: a call whole with its detail, a line of no entry, and a place that is no line | a_record_of_a_call_whole_with_its_detail |
| records hold the bare command: no from before it, no rule, size, reason or review after it; the line of the table keeps them | records_hold_the_bare_command |
| records and lines: the code of a web answer shows as the status, and an httpStatus out of range is ignored | the_code_of_a_web_answer_shows_as_the_status |
| older gives OLDER_LINES lines, from older files too | older_gives_older_lines_from_older_files_too |
| what the follower gives that is no entry, an entry that gives no cells, and lines read while closing | what_is_no_entry_an_entry_that_gives_no_cells_and_lines_read_while_closing |
| a log that is a folder, an older file that is a folder, and older files left out of the first read | a_log_that_is_a_folder_and_older_files_left_out_of_the_first_read |
| the sessions: a tick that waits is not started twice, a close during the wait sends nothing, and a read that throws | a_tick_that_waits_is_not_started_twice_and_a_read_that_throws |
| an onChange that throws does not stop the state | an_on_change_that_panics_does_not_stop_the_state |
| a project added later: its first read keeps only the lines that stay, they go out once, and a removed project sends nothing | a_project_added_later_keeps_only_the_lines_that_stay_and_a_removed_one_sends_nothing |
| a project added later with six full log files stays within 64 MB of heap | a_project_added_later_with_six_full_log_files_sends_at_most_the_lines_kept |
| the first read counts the calls of a target that only the session has, with the rules of the session | the_first_read_counts_the_calls_of_a_target_that_only_the_session_has |
| the names start tells are at most 1,000, and a secret file of a kind is never listed | the_names_start_tells_are_at_most_1000_and_no_file_of_a_secret_is_listed |
| the paths line: once, in the picture, only node and bin, whatever the options hold; in no other line, record, older line or error | the_paths_line_once_in_the_picture_only |
| the paths line by default: this node and bin/ksproxy.js of this tree | the_paths_line_by_default_names_the_program_file |
| told {ended}: the project is no longer run by this start, with its secrets, and a bad name is ignored | told_ended_the_project_is_no_longer_run_by_this_start |

## test/web-state-parts.test.js

The recorded answers of `web.lines`, `web.tally` and `web.project-lines` are checked in `answers_as_node` of each.

| Test | Rust |
| --- | --- |
| the command of a log line is whole up to 3,500 characters; a longer one is cut at a character and says so | lines_tests: the_command_of_a_log_line_is_whole_up_to_3500_characters |
| the json of a target line: a tree built value by value, texts, numbers, booleans and lists of texts, anything else [hidden], and capped | lines_tests: the_json_of_a_target_line_is_built_value_by_value_and_capped |
| the lines take only values of the right type, by name | lines_tests: the_lines_take_only_values_of_the_right_type_by_name |
| the tally: a line without a ts, a running call of another start, and at most MAX_RUNNING calls | tally_tests: a_line_without_a_ts_a_running_call_of_another_start_and_at_most_max_running_calls |
| ruleOf: the rule of each call | tally_tests: rule_of_each_call |
| ruleOf: a newer line by its ruleAt; at the index of the file when its version is that of the file, else by the text in the history | tally_tests: a_newer_line_is_counted_by_its_rule_at |
| sessionForwards: none, no file, the same stamp, a broken file, and a list | read_tests: session_forwards_none_no_file_the_same_stamp_a_broken_file_and_a_list |
| the hour of a call is its own local hour, also in the hour that the clock goes back | tally_tests: the_hour_of_a_call_is_its_own_local_hour_also_when_the_clock_goes_back |
| the tally keeps at most MAX_NAMES targets and secrets, and a missing secret only from the exact text | tally_tests: at_most_max_names_and_a_missing_secret_only_from_the_exact_text |
| a missing secret is also read from the ssh login that tried the key alone, and only from its exact end | tally_tests: a_missing_secret_is_also_read_from_the_login_that_tried_the_key_alone |
| the secrets of a project name the saved passwords of service tunnels, routes of port forwards and new clusters, by kind and name only | project_lines_tests: the_saved_passwords_of_tunnels_routes_and_new_clusters_by_kind_and_name_only |
| tokenDates: none, a token, and a named pipe or a large file in its place without a wait | read_tests: token_dates_none_a_token_and_a_pipe_or_a_large_file_in_its_place |
| pathsLine takes node and bin field by field, and clips or nulls what is no text | lines_tests: paths_line_takes_node_and_bin_field_by_field |
| every unmatched refusal of the allowlist has a short that ruleOf knows | tally_tests: rule_of_each_call (the two shorts). The scan of src/allowlist.js reads JavaScript; crates/base makes these shorts and its recorded answers hold them |

## test/web-page-safety.test.js

| Test | Rust |
| --- | --- |
| the folder of the page holds the files that the server serves, with their types, and nothing else | the_program_holds_the_files_of_the_folder_and_nothing_else |
| no file of the page makes markup from text, runs text as code, writes a style as text or holds an address of the internet | stays JavaScript (the files of the page) |
| the scan refuses any scheme, a socket, a beacon, and a cookie outside theme.js, theme-init.js and panels.js | stays JavaScript (the files of the page) |
| the licence comment of the vendored style sheet is the one place of an address: first bytes, first */, Pico only, that file only | stays JavaScript (the files of the page) |
| the licence of Pico is a file next to its style sheet: MIT, with the copyright line of the package | stays JavaScript (the files of the page) |
| the name of the SVG space is allowed once, in dom.js only; any other address there, or anywhere else, is refused | stays JavaScript (the files of the page) |
| every word of the list is used on some screen, and every word of the table of the plan is in the list | stays JavaScript (the files of the page) |
| titles and labels begin with a capital, values do not, and a warning has at most 8 words | stays JavaScript (the files of the page) |
| the counter of own words counts the words of the list that stand in a text, and no word of the data | stays JavaScript (the files of the page) |
| at most 36 words of its own on each screen and 30 in each popup, data not counted | stays JavaScript (the files of the page) |
| the Commands screen: its sentences are at most 20 words, and no option sentence is shown twice on one screen state | stays JavaScript (the files of the page) |
| no sentence: a text of its own is a word or a few, only a warning is longer | stays JavaScript (the files of the page) |
| the cells of the page are those of logFields, for every entry of the golden test and the port events | stays JavaScript (the files of the page) |
| state.js makes the lines of the golden entries: the line of the stream equals logFields | the_line_of_the_stream_holds_the_cells_of_log_fields; that the page draws them stays JavaScript |
| no screen holds a host, a port, a user, a database, a folder, a file, a program, a tunnel or a jump of a target | a_target_of_each_kind_only_fields_rules_names_and_states_leave (what leaves); Root: crates/ksproxy/tests/web_page_safety.rs (the screens) |
| no screen holds a host, in a text or in any attribute, when the lines hold a marker in every field that a later version could add | stays JavaScript (the files of the page) |
| shown holds the value of every attribute, so a title with the raw line would be seen | stays JavaScript (the files of the page) |
| the paths of node and of the script are on the Agents screen only, and only with Full paths on, for the machine here | stays JavaScript (the files of the page) |

## test/credentials.test.js and test/secret-texts.test.js (the parts of src/web)

Tests in `src/project_lines_tests.rs`.

| Test | Rust |
| --- | --- |
| the web page lists the names of secrets of sources, and no file or command | the_names_of_secrets_of_sources_and_no_file_or_command |
| the web page: a missing secret of each new text, and a variable of env has nothing to set in the store | a_missing_secret_of_each_new_text_and_a_variable_of_env |
| the JSON view names secret and env sources, and never the path of a file or the args of bash | the_json_view_names_secret_and_env_sources_and_never_a_path_or_a_line_of_bash |
| the web page lists the files of the tunnels, port forwards and new clusters that come from the store | the_files_of_tunnels_port_forwards_and_new_clusters_that_come_from_the_store |

## test/web-process.test.js

Tests in `src/process_tests.rs`, where a shell script stands for the page, and `src/lock_tests.rs`.

| Test | Rust |
| --- | --- |
| the defaults: five seconds, 64 KiB, five names | the_defaults |
| ready, then the address; the program, its flags and its options | ready_then_the_address_in_a_group_of_its_own_with_the_five_variables_and_the_part (Rust gives the program no flags: the lock is inside it) |
| a Node that lists --allow-net: it is added | Node only: the lock has no flag; the network is that of the lock |
| a spawn that throws, or that emits error, gives a failure and no signal | a_program_that_cannot_start_and_one_that_ends_before_its_address |
| a process that ends before its address | a_program_that_cannot_start_and_one_that_ends_before_its_address |
| no address within the time: the page is killed | no_address_within_the_time_the_page_is_killed |
| an abort of the wait: no more waiting, the timer cleared, the page killed, a later abort or a late line changes nothing | a_stop_ends_the_wait_and_so_does_a_dropped_wait |
| without readyMs the default limit applies | the_defaults |
| setPriority that throws, and a kill that throws, are no failure | Node only: setpriority and kill cannot throw here |
| only a well-formed ready line counts; other lines before it are ignored | only_a_well_formed_ready_line_counts_and_later_lines_go_to_the_events |
| lines after the address go to onLine, until close; a close inside onLine drops the rest | only_a_well_formed_ready_line_counts_and_later_lines_go_to_the_events, send_writes_one_line_and_what_is_too_long_is_dropped_and_nothing_after_the_end |
| the page ends by itself: onEnd once; after close() no onEnd | only_a_well_formed_ready_line_counts_and_later_lines_go_to_the_events, send_writes_one_line_and_what_is_too_long_is_dropped_and_nothing_after_the_end, a_page_that_ends_is_told_although_another_process_holds_its_output |
| send writes one JSON line and never waits; what is not JSON or too long is dropped | send_writes_one_line_and_what_is_too_long_is_dropped_and_nothing_after_the_end |
| more than 64 KiB waiting on standard input: the page is closed | a_page_that_takes_nothing_is_ended_once_64_kib_wait |
| a code folder that cannot be read, or a permission that fails, gives a failure before any spawn | the_reasons_before_any_process |
| nodeFlags: the flags this Node lists, --allow-net only when it lists it, whatever its version | Node only: the flags of Node |
| pageEnv and spawnOptions keep only the five names that are set | answers_as_node (pageEnv), ready_then_the_address_in_a_group_of_its_own_with_the_five_variables_and_the_part |
| permissionFlags: each folder as DIR/*, the two files alone, --allow-net only when allowed | lock_tests: the_folders_of_the_wish_are_those_of_the_permission_flags_of_node |
| permissionFlags: a comma or a star in any folder name refuses the page | lock_tests: the_folders_of_the_wish_are_those_of_the_permission_flags_of_node, the_reasons_before_any_process |
| permissionFlags: the store never lies inside a folder the page reads, nor such a folder in the store | lock_tests: the_folders_of_the_wish_are_those_of_the_permission_flags_of_node |
| permissionFlags: a linked folder that leads into the store is refused too | lock_tests: a_store_that_would_be_readable_through_a_link_is_refused |
| lineSplitter: whole lines across chunks; a line longer than the limit is dropped whole | whole_lines_across_chunks_and_a_line_that_is_too_long_is_dropped_whole |
| parseLine: a plain object or null | a_line_is_a_plain_object_or_none, answers_as_node |
| lines in the same chunk as the address wait until the promise is resolved, so onLine can use the page | only_a_well_formed_ready_line_counts_and_later_lines_go_to_the_events (the events wait in their channel) |
| an end right after the address waits for the lines before it; a close right after the await drops both | a_page_that_ends_is_told_although_another_process_holds_its_output |
| a throw after the spawn: the child is killed, a failure, no rejection | a_stop_ends_the_wait_and_so_does_a_dropped_wait (what ends a start half way is a dropped future) |
| the timer of the wait is cleared at the address, so start can end at once | Node only: a timer that would keep the process |
| send after close() writes nothing | send_writes_one_line_and_what_is_too_long_is_dropped_and_nothing_after_the_end |
| nodeOptions: each flag in double quotes, so that Node reads back every sign of a folder name | Node only: NODE_OPTIONS |
| inside a program file: the program starts itself without words, the part and the flags of Node in its environment | ready_then_the_address_in_a_group_of_its_own_with_the_five_variables_and_the_part |
| permissionFlags without a code folder: only the folders of ksproxy | lock_tests: the_folders_of_the_wish_are_those_of_the_permission_flags_of_node |

## test/web-tester-route.test.js

Tests in `src/tester_route_tests.rs`.

| Test | Rust |
| --- | --- |
| the limits and the codes | the_limits_and_the_codes |
| the message of each mode: exact fields, the label of the page made the kind key, the input checked | the_message_of_each_mode |
| the asker: one test with start at a time, the answer of its id only, then the next in the queue | one_test_with_start_at_a_time_and_then_the_next_in_the_queue |
| the asker: a full queue and more than five a second are busy; a test with no answer in 2 s times out | a_full_queue_and_more_than_five_a_second_are_busy_and_a_test_without_an_answer_times_out |
| the asker: a send that throws gives timeout, with the real timers | a_send_that_fails_gives_timeout_with_the_real_clock |
| POST /api/test: its checks and limits, each with a fixed answer; then ask\'s answer | the_test_route_has_its_checks_and_limits_each_with_a_fixed_answer_then_the_answer_of_ask |
| POST /api/test: a body sent in pieces past the limit is cut after the answer | a_body_of_a_test_sent_in_pieces_past_the_limit_is_answered_and_cut |
| runPage: a test goes to start on standard output, and start\'s answer, {tested}, goes back to the request | a_rule_test_goes_to_start_and_its_answer_comes_back; whole::the_locked_page_serves_its_files_and_the_log_and_ends_with_its_input |
| state.testLine: the call of a line of the log, with what it says; null for anything that is not a call | the_call_of_a_line_of_the_log_for_a_line_test |

## The lock of the page (no test of Node: Node has no lock)

| Case | Rust |
| --- | --- |
| the locked process reads what the page shows, takes a connection, asks a control socket and whether a process lives; it cannot read another file, write, start a program, connect, listen or signal | the_locked_process_can_do_what_the_page_does_and_nothing_else |
| a kernel without Landlock: the lock says why and there is no page | a_system_that_cannot_lock_says_so |
| the heap of the page has a limit | more_heap_than_the_limit_ends_the_process |
| folders that are missing are made before the page starts, only in folders of ksproxy | the_folders_that_are_missing_are_made_before_the_page_starts |

## test/web-server.test.js

| Test | Rust |
| --- | --- |
| the fixed files need no key, any other path is 404 | the_fixed_files_need_no_key_any_other_path_is_404 |
| files may be a Map, and no index.html means / is 404 | no_index_html_means_that_the_root_is_404 (the files are a fixed list, not a map) |
| hostile paths are 404 and never touch the file system | hostile_paths_are_404; the files are in the program |
| the three api routes need the key, with one text for every failure | the_api_routes_need_the_key_with_one_text_for_every_failure |
| Host and Origin are checked first, on every route | host_and_origin_are_checked_first_on_every_route |
| only GET: POST, PUT and HEAD are 405 with Allow: GET | only_get_and_on_the_test_route_only_post |
| /api/log and /api/record give the data of the state | log_and_record_give_the_data_of_the_state |
| a project or place that is not valid, a null answer and repeated parameters are 404 | a_project_or_place_that_is_not_valid_a_null_answer_and_repeated_parameters_are_404 |
| a state that throws gives 500 without text, and the server goes on | a_state_that_fails_gives_500_without_text_and_the_server_goes_on |
| a stream gives the picture, then each change, as lines | a_stream_gives_the_picture_then_each_change_as_lines |
| an empty picture still opens the answer | an_empty_picture_still_opens_the_answer |
| a change given inside open waits for the picture | a_change_given_inside_open_waits_for_the_picture |
| five tabs: the fifth gets 429, a closed tab frees a slot; open and close once | five_tabs_the_fifth_gets_429_a_closed_tab_frees_a_slot_open_and_close_once |
| a first picture of 3 MB reaches a slow reader whole and in order, and changes come after it | a_first_picture_of_3_mb_reaches_a_slow_reader_whole_and_in_order_and_changes_come_after_it |
| a tab that takes nothing for stallMs is cut, and leaves no timer | a_tab_that_takes_nothing_for_the_stall_time_is_cut |
| a tab that drains again is not cut | a_tab_that_drains_again_is_not_cut |
| a tab whose waiting changes pass 8 MiB is cut, the others go on | a_tab_whose_waiting_changes_pass_8_mib_is_cut_the_others_go_on |
| a change that is not JSON ends every tab | no test: a change is a JSON value by its type |
| undefined, a function and a symbol are not JSON either | no test: a change is a JSON value by its type |
| a key that is not 64 hex characters is refused by a rejection | a_key_that_is_not_64_hex_characters_is_refused_without_showing_it |
| Expect is refused with 417 and the safe headers | expect_is_refused_with_417_and_the_safe_headers |
| garbage on a socket that already has an answer cuts it without a 400 | garbage_on_a_socket_that_already_has_an_answer_cuts_it_without_a_400 |
| a tab cut while it opens leaves no timer and no state.close inside open | a_tab_cut_while_it_opens_does_not_close_the_state_inside_a_call |
| a single big change that a fast tab takes does not cut it | a_single_big_change_that_a_fast_tab_takes_does_not_cut_it |
| a picture that is not JSON ends that tab | no test: the picture is a list of JSON values by its type |
| a close that throws is ignored | a_close_of_the_state_that_fails_is_ignored |
| close ends open tabs, can be called twice, and leaves no timer or socket | a_dropped_server_ends_the_open_tabs_and_closes_the_state_once (a close is a drop) |
| the server listens on 127.0.0.1 only | the_server_listens_on_127_0_0_1_only |
| a request the parser refuses gets 400 with the safe headers | a_request_that_the_parser_refuses_gets_400_with_the_safe_headers |
| (no test of Node) the versions, Host, CONNECT, Connection and Keep-Alive of answers, as Node 24 gives them | the_versions_and_the_connection_of_an_answer_are_those_of_node |
| (no test of Node) a stream for HTTP/1.0 | a_stream_for_http_1_0_is_not_in_chunks |
| (no test of Node) pipelined requests, a body that is not read | requests_on_one_connection_are_answered_in_turn_and_a_body_is_passed_over |
| (no test of Node) a request that does not end, an idle connection | a_request_that_does_not_end_is_given_up_and_an_idle_connection_closed |

## test/web-page-process.test.js

| Test | Rust |
| --- | --- |
| runPage: the server starts with the key, the ready line goes out once, lines go to state.told | the_server_starts_with_a_new_key_the_ready_line_goes_out_once_and_lines_go_to_the_state |
| runPage: an error of standard input or of standard output ends it at once | an_error_of_the_output_ends_it_at_once; an input that fails is an input that ends |
| runPage: a server that cannot start ends it with code 1 and no ready line | a_server_that_cannot_start_ends_it_with_code_1_and_no_ready_line |
| runPage: standard input ends while the server starts: the server is closed, no ready line | the_input_ends_while_the_server_starts_no_ready_line |
| runPage with its defaults: a new random key and the files of the page | whole::the_locked_page_serves_its_files_and_the_log_and_ends_with_its_input |
| pageFiles: the files of the folder with a known type; a placeholder without the folder | the_program_holds_the_files_of_the_folder_and_nothing_else, each_file_has_its_type_and_the_style_of_pico_comes_first; no placeholder: the files are in the program |
| the state that runPage makes has the methods the server uses; closed, it holds nothing | the trait PageState of server.rs; a_dropped_server_ends_the_open_tabs_and_closes_the_state_once |
| main.js runs the page: the ready line, the page, and the end with its standard input | whole::the_locked_page_serves_its_files_and_the_log_and_ends_with_its_input |
| assetFiles: the page files of a program file, the same names and types as pageFiles | the_program_holds_the_files_of_the_folder_and_nothing_else |
| ownPageFiles: the folder from npm, the assets inside a program file | the_types_are_those_of_node (one way only: include_bytes) |

## test/web-process-real.test.js

| Test | Rust |
| --- | --- |
| the real page: its address, its page over HTTP, and close ends it | Root: crates/ksproxy/tests/web_process.rs, the_real_page_gives_its_address_its_page_and_ends_with_its_input |
| a linked code folder works: the code is given by its real path | no code folder: the page is the program itself |
| lines that are no address, or too long, are ignored; after the address they go to onLine | process_tests.rs, with a stand-in program (see web-process) |
| a page that ends at once gives its reason; one that says nothing is killed after the time | process_tests.rs, with a stand-in program |
| the pipe is full: more than 64 KiB wait, the page is ended and no onEnd comes | process_tests.rs, with a stand-in program |
| the page ends by itself after its address: onEnd once | process_tests.rs, with a stand-in program |
| a comma or a star in a folder name: no page, its reason, nothing started | process_tests.rs (see web-process) |
| why a star is refused: Node takes it as a wildcard anywhere in the path | stays JavaScript (the permission flags of Node) |
| inside the page: folders made later are read, the store, other files, writes and programs are refused | the_locked_process_can_do_what_the_page_does_and_nothing_else |
| start killed with kill -9: the real page is gone within a second | Root: crates/ksproxy/tests/web_process.rs, start_killed_takes_the_real_page_with_it |
| Ctrl-C to the whole group of start: the page still runs then, close ends it, no onEnd | process_tests.rs (the page is in a session of its own) |
| Ctrl-C during the wait for the address: start ends, and so does the page | process_tests.rs (the wait ends at a stop and the process with it) |
| a page under SIGSTOP: close returns at once, and start ends in its usual time | process_tests.rs (a drop kills and does not wait) |
| the page dies while start writes 1,000 lines, 50 times: start lives, no uncaught EPIPE | process_tests.rs (a write that fails is no fault) |

## test/web-page-run.test.js

Stays JavaScript: it runs the files of the page, which the program holds unchanged.

### What the lock needs of a Linux kernel

Landlock versions are asked for up to 9; what a kernel does not know is left out without a word.

| Feature | Since | Without it |
| --- | --- | --- |
| Landlock, files (version 1) | 5.13, and switched on | no page |
| seccomp filters | 3.17 (`CONFIG_SECCOMP_FILTER`) | no page |
| `TSYNC` or threads | not needed | the lock is set while the process has one thread |
| Landlock, moving files between folders (2) | 5.19 | nothing: seccomp refuses rename and link |
| Landlock, truncate (3) | 6.2 | nothing: seccomp refuses truncate and ftruncate, and opening to write |
| Landlock, TCP (4) | 6.7 | nothing: seccomp allows no socket but `AF_UNIX`, and no bind or listen |
| Landlock, ioctl on devices (5) | 6.10 | an ioctl on a device that the page can open; it can open the files of its folders only |
| Landlock, abstract unix sockets (6) | 6.12 | the page can connect to an abstract unix socket of another program |
| Landlock, unix sockets by path (9) | 7.1 | the page can connect to any unix socket file that the owner's user can, not only to the control sockets |

seccomp also refuses to change another process (`prlimit64`, `sched_set*`, `setpriority` with a pid that is not 0 or for a group or user; `ioprio_set`, `move_pages`, `migrate_pages` whole). seccomp allows `kill` with signal 0 only and `tgkill` for this process only, and refuses to say who gets the signals of a file (`F_SETOWN`, `F_SETOWN_EX`, `F_SETSIG`, `FIOSETOWN`, `SIOCSPGRP`). The macOS sandbox does not stop `F_SETOWN`; the signal that comes of it there is SIGIO, which does nothing where nothing waits for it.

seccomp also refuses namespaces (`unshare`, `setns`), userfaults, the key rings, System V and POSIX queues and memory, secret memory, the watching of files (inotify, fanotify), and the setting of the flags and attributes of a file.

The last two rows are what an older kernel leaves open. The permission flags of Node 24 do not limit sockets either.

## The memory of the page (no test of Node)

| Case | Rust |
| --- | --- |
| 8 tabs that never read, long lines that come on: the page lives and answers | whole::eight_tabs_that_do_not_read_do_not_end_the_page |
| 20 such tabs with Japanese text | whole::twenty_tabs_that_do_not_read_with_japanese_text_do_not_end_the_page |
| the real page process is locked: the filters are there, and a link out of its folders is not read | whole::the_real_page_process_is_locked |
| a lock that fails means no page | whole::a_page_that_cannot_be_locked_does_not_run |
| the first start, with no state folder: it is made, and what is written there later shows | whole::a_state_folder_that_does_not_exist_yet_is_made_and_read |

## Lines without a test

Line coverage of the tests of ksp-web on Linux (`-C instrument-coverage`) was 98.5 % before the last tests. What no
test runs, and why:

| Where | Why |
|---|---|
| fields.rs `from_env`, lines.rs `with_cells`, project_lines.rs (4 `continue`), state.rs `Ring::push` `break`, tester_route.rs `answer` `return` | The other arm of a `let ... else` that the code before it rules out: an index of its own list, a known kind, an object. |
| server.rs `head`, `pass_body`, `test`: a part that is not the one due; `request`: `return` after a last answer | The parser gives no second head before the end of a request; `send` gives the end of a last answer itself. |
| server.rs: `accept` fails; a write of an answer fails | An error of the system (too many open files), and a client that takes no whole answer within the stall time: neither is made in a test. |
| page.rs `run`, `run_page`: `return 1` | No random bytes, no socket on 127.0.0.1, no runtime, a standard input or output that is no pipe. That no lock means no page is tested. |
| process.rs: `write` with no pipe; `write_waiting`: the pipe fails; `setsid` fails | A race with `close`, an error of the pipe, and code of the child before it starts the program. |
| process.rs `open_page` | It starts this program itself: "Root" (crates/ksproxy/tests/web_process.rs, start_web.rs). |
| lock.rs: a folder that cannot be said; a folder that is not there; Landlock not enforced | No home folder at all, a configuration folder that is missing, a kernel that answers neither way. |
| lock.rs: the allocator says no | Run by `more_heap_than_the_limit_ends_the_process` in a process that the refusal ends, so it writes no profile. |
| state.rs: `return` after an `await` or in a late follower | The state was closed or opened again in the meantime: a race that no test holds still. |
