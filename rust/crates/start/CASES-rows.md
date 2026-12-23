# The cases of the JavaScript tests: `ksp-start`, the rows half

The half of `ksp-start` with the table and rows, the owner's ports, the rule tester and reconnect. The other half has `CASES.md`. A name of a test of another crate has the crate in front of it.

## test/start-live.test.js (`src/live_tests.rs`)

| Case | Test |
| --- | --- |
| rowsOf: one row per short line, a wrapped line by its width | `a_short_line_is_one_row_and_a_long_one_wraps`, `rows_of_answers_as_node` |
| rowsOf: a sign whose width is not certain cannot be counted; colour takes no place | `a_sign_of_uncertain_width_cannot_be_counted_and_colour_takes_no_place` |
| rowsOf: no end newline, or a sign that moves the cursor | `a_text_without_an_end_or_with_a_control_sign_cannot_be_counted` |
| id: a counter from 1 | `the_keys_count_from_1_for_each_rows` |
| isTerminal: a tty unless TERM is dumb | `a_terminal_is_a_tty_unless_term_is_dumb` (the env is always given) |
| stream(): a view that counts, with the shape of the real stream | `the_stream_of_rows_passes_the_shape_on_and_counts_what_it_writes` (no `on`: the resize is a signal) |
| stream(): a plain stream | `the_stream_of_rows_passes_the_shape_on_and_counts_what_it_writes` |
| text(): whole lines, counted | `whole_lines_go_to_the_real_stream_and_are_counted` |
| started, take, replace in place | `a_row_is_rewritten_in_place_with_the_id_and_time_of_its_start` |
| two calls in turn | `each_call_goes_up_by_the_rows_since_its_own` |
| a row that scrolled off is not rewritten | `a_row_that_scrolled_off_is_not_rewritten` |
| fewer rows now | `a_terminal_that_got_lower_since_is_not_rewritten` |
| wrapped rows count by their width | `wrapped_rows_count_by_their_width_and_120_is_the_width_without_columns` |
| a wrapped row pushes the STARTED row off | `a_wrapped_row_can_push_the_started_row_off` |
| a resize makes earlier rows final | `a_resize_makes_every_earlier_row_final` |
| a resize of another terminal does not touch these | differs: DIFFERENCES.md, "A resize" |
| a partial line or control signs are a barrier | `a_partial_line_or_a_control_sign_freezes_the_earlier_rows` |
| a row after a barrier; a frozen row keeps its id | `a_row_after_a_barrier_can_be_rewritten_and_a_frozen_one_keeps_its_id` |
| stdout and stderr on one terminal or two | `streams_of_one_terminal_count_each_others_rows` |
| real streams by the device of their descriptor | `streams_of_one_terminal_count_each_others_rows`, `a_device_counts_only_for_a_terminal_and_one_stream_is_one_terminal` (the device of a real stream is `Io::own`, of the other half) |
| guard: a question is a barrier, a line of start is none | `a_question_of_the_guarded_terminal_is_a_barrier_and_a_line_of_start_is_none` |
| attach and detach | `a_screen_takes_every_row_until_it_is_detached` |
| attach: the rows that wait are final | `the_rows_that_wait_are_final_once_a_screen_opened` |
| record: tells the observer | `record_tells_the_observer_and_does_nothing_without_one` |
| guard: a row printed while a question is open is never rewritten | `a_row_printed_while_a_question_is_open_is_never_rewritten_and_a_dropped_question_ends_it` |
| (Rust) a closed output | `a_stream_that_is_closed_is_remembered` |

## test/start-table.test.js (`src/table_tests.rs`)

| Case | Test |
| --- | --- |
| the table of the opening | `the_table_of_the_opening` |
| a target that the table does not know; no count | `a_target_that_the_table_does_not_know_has_no_description_and_no_count_no_last_column` |
| the summary: one target; nothing when nothing is up | `the_summary_of_one_target_and_none_when_nothing_is_up` |
| the summary counts the rows on the screen | `the_summary_counts_the_rows_on_the_screen` |
| a said line is cut only at a given width | `a_said_line_is_cut_only_at_a_width_that_is_given` |
| no description: no column | `without_a_description_there_is_no_column_for_it` |
| widths: cut at 40, a wide sign | `a_long_name_and_description_are_cut_at_40_and_a_wide_sign_counts_two` |
| widths: marks, selectors, tags | `marks_and_tags_take_no_place` |
| a row is cleaned, cut and coloured | `a_row_is_cleaned_cut_and_coloured_and_the_header_is_never_coloured` |
| several projects | `with_several_projects_the_summary_waits_for_all_of_them` |
| the ports of the owner | `the_ports_of_the_owner_are_counted_apart` |
| close frees every wait | `close_ends_the_table_and_frees_every_wait` |
| (Rust) a wait that is dropped | `a_project_has_finished_also_when_its_wait_is_dropped` |
| (Rust) random targets and entries, drawn by the JavaScript | `random_targets_and_entries_are_drawn_as_node_draws_them` |

## test/start-ids.test.js (`tests/rows_ids.rs`)

Whole starts against the stand-in ssh; the part that `Rows` does alone is tested above too.

| Case | Test |
| --- | --- |
| a STARTED row, then its result in place | `a_started_row_at_once_then_its_result_in_place_under_the_same_id` |
| the colour of a row takes no place | `the_colour_of_a_row_takes_no_place` |
| two calls at the same time | `two_calls_at_once_each_go_back_to_their_own_row` |
| a refused call has no STARTED row; a LIST row has no id | `a_refused_call_has_no_started_row_and_a_list_row_has_no_id` |
| a call that ended when its row left the screen | `a_row_that_is_no_longer_on_the_screen_gets_a_new_row_with_the_same_id` |
| a resized window | `a_resized_window_makes_the_result_a_new_row` |
| anything else written through the rows freezes | `anything_else_written_through_the_rows_freezes_the_earlier_rows` |
| stdout and stderr on two terminals or one | `two_terminals_count_their_own_rows_and_one_terminal_counts_both` |
| -v rows and said lines have a blank id column | `lines_of_v_have_a_blank_id_column_and_the_calls_show_their_call_id` |
| without a terminal | `without_a_terminal_there_is_no_started_row_and_no_id` |
| TERM=dumb | `term_dumb_gives_the_lines_of_no_terminal` |
| json lines have no id | `json_lines_have_no_id_and_no_started_row` |
| {id} in a pattern | `id_in_a_pattern_without_a_terminal` |
| {id} in a pattern on a terminal | `id_in_a_pattern_on_a_terminal` |
| a pattern without {id} | `a_pattern_without_id_gets_no_id_column` |
| stdout fails while the STARTED row is written | `a_start_whose_stdout_fails_at_a_started_row_stops_with_output_closed` |
| an entry without a callId | `a_call_without_a_call_id_is_a_row_with_a_blank_id` |
| a call_start without a callId | `a_call_start_without_a_call_id_makes_no_started_row` |
| two projects in one start | `two_projects_in_one_start_each_keep_their_own_call_id_in_their_own_row` |
| the callId in the log, never with the agent | `the_call_id_is_in_the_log_and_never_with_the_agent` (the page and `ksproxy log` of it: Root, with web and commands) |

## test/owner-ports.test.js (`src/owner_ports_tests.rs`)

| Case | Test |
| --- | --- |
| ownerForwards gives the entries with localPort | `owner_forwards_are_the_entries_with_a_local_port_and_their_route` |
| the selection: --all, the flags, startMany, the picker | rows_ports `all_takes_the_ports_the_flags_none_and_the_picker_has_a_group_of_them` |
| --portforward names ports of the owner | rows_ports `named_ports_open_alone_or_beside_the_flags_and_all_takes_every_one` |
| --portforward refuses a wrong name | `a_name_without_a_local_port_is_refused_and_an_unknown_one_left`; rows_ports `a_wrong_name_is_refused_and_a_start_without_a_terminal_names_the_flag` |
| without a terminal the text names --portforward | rows_ports `a_wrong_name_is_refused_and_a_start_without_a_terminal_names_the_flag` |
| listenOwner: at most max, a connect that throws, each end told | `a_port_takes_at_most_max_connections_and_tells_each_end` |
| portAnswers: a try that met itself is no answer | `ksp_kube::cluster::port_listening` and its tests (ksp-kube) |
| listenOwner first binds the port for a moment | `a_port_that_another_holds_is_taken_and_no_connection_reaches_it` |
| portHeld and portBusy: a free port is neither | `a_free_port_is_not_busy_and_the_check_leaves_it_free` |
| the fixed reason of a stream that failed | `the_reason_of_a_failed_stream_is_told_only_as_a_fixed_text` |
| the guard addresses | `the_guard_addresses_are_held_and_one_that_the_machine_has_not_is_passed_over` |
| openAll says OPENING and UP; 2 or 16 connections | `open_all_says_opening_and_up_with_no_word_on_the_open_port` |
| the OPENING line | `the_opening_line_comes_before_a_route_through_ssh_and_late_for_one_through_a_cluster` (an open of the routes cannot throw) |
| a stream that fails says one WARN | `a_stream_that_fails_says_one_warning_and_not_again_within_a_minute` |
| a route that fails, a connector, a taken port, a stop | `a_route_that_fails_a_taken_port_and_a_stop_skip_the_port` |
| the health round | `the_health_round_says_down_and_up_and_passes_over_a_skipped_port`, `a_port_of_a_cluster_says_the_text_of_its_cluster_and_the_text_given_wins`, `a_check_says_nothing_of_a_port_that_a_reconnect_overtook` |
| each change of a state is told to changed | `each_change_of_a_state_is_told_as_its_line_is_said`, `a_check_says_nothing_of_a_port_that_a_reconnect_overtook` |
| a stop while taken is asked | `a_stop_that_comes_while_taken_is_asked_says_nothing_more` |
| a port that another project names at a reconnect | `a_port_that_another_project_names_by_a_reconnect_is_skipped_and_its_route_left` |
| a reconnect, one at a time, a stop | `a_reconnect_closes_the_port_and_opens_it_again_one_at_a_time` |
| (Rust) drops | `a_port_that_is_dropped_ends_with_its_connections`, `a_reconnect_that_is_dropped_leaves_the_port_free_for_the_next` |

## test/portforward-texts.test.js

| Case | Test |
| --- | --- |
| hideRoute hides hosts, addresses and paths; the fixed reasons stay | ksp-inventory `portforward::tests`; the reasons: `the_fixed_reasons_of_a_stream_are_shown_as_they_are` |
| routeSaid; the texts of start name the port forward | routeSaid: ksp-inventory; the texts of start.js, through a real start: rows_forward_cluster `the_trial_and_the_calls_of_a_redis_through_a_cluster_go_over_pod_streams` (the route in the log), `the_proxy_of_the_forwards_goes_and_a_reconnect_of_the_cluster_brings_the_target_back` and `a_cluster_that_is_not_picked_opens_for_the_port_only` (the two texts of a forward that is gone) |
| hideRoute keeps the text of a missing secret | ksp-inventory `portforward::tests` |

## Tests of the ports that run a whole start

### test/owner-ports-start.test.js

| Case | Test |
| --- | --- |
| --all opens the ports of the owner below the targets, with no word on the open port; the port works without a call; the agent never sees it | rows_ports `all_opens_the_ports_below_the_targets_and_the_agent_never_sees_them` |
| a project with only ports of the owner starts; a port that is taken is skipped, and then nothing could be opened | rows_ports `a_project_with_only_ports_starts_and_one_taken_is_skipped` |
| ksproxy start --portforward NAME opens only that port, with no picker and no target; with a kind flag both open | rows_ports `a_named_port_opens_alone_with_no_target_and_beside_the_flag_of_a_kind` |

### test/portforward-flag.test.js

| Case | Test |
| --- | --- |
| --portforward without a value, with several projects, or on doctor is a usage error before anything is read | commands |
| --portforward lists are joined, trimmed and checked against the section: a wrong name or one without localPort stops start | rows_ports `a_wrong_port_name_or_one_without_a_local_port_stops_start_before_a_session`; joining and trimming the flag: commands |
| the usage names --portforward on the start lines | commands |

### test/portforwards-start.test.js

| Case | Test |
| --- | --- |
| ksproxy start --portforward with one entry of each of the four forms: each port answers; the rows and the log show name and description only; the agent sees none | rows_forwards `each_of_the_four_forms_opens_its_port_and_the_agent_sees_none` |
| a new cluster: what a killed run left of it is closed by the next start; it goes and comes back with the reconnect of its port | rows_forwards `what_a_killed_run_left_of_a_new_cluster_is_closed_and_the_reconnect_of_its_port_opens_it_again` |
| a redis target through a new cluster opens it for the port forwards only; the cluster goes and comes back with a reconnect of the target | rows_forwards `a_redis_target_through_a_new_cluster_comes_back_with_a_reconnect_of_the_target` |
| a port of a port forward that another project holds, and the tunnel port of a new cluster that another file names, are SKIPPED with the reason | rows_forwards `a_port_and_a_tunnel_port_that_another_project_names_are_skipped_with_the_reason` |
| Ctrl-C while doctor opens a new cluster of a port forward: it gets no line, nothing more is checked, and nothing is left | ksproxy `forwards_doctor` `ctrl_c_while_doctor_opens_a_new_cluster_of_a_port_forward_leaves_nothing` |
| a reconnect of a port reads the ports of the other projects again: one that another file names since the start is SKIPPED | rows_forwards `a_reconnect_of_a_port_reads_the_ports_of_the_other_projects_again` |
| a reconnect of a port through a new cluster: one that answers keeps its tunnel; one whose proxy is gone reads the ports again, and a tunnel port that another file names since the start is SKIPPED | rows_forwards `a_new_cluster_that_answers_keeps_its_tunnel_and_one_that_is_gone_reads_the_ports_again` |
| ksproxy doctor tests each new server and cluster of the port forwards, without a host or a path; list names them with their description | ksproxy `forwards_doctor` `doctor_tests_each_new_server_and_cluster_and_list_names_them_with_their_description` |

### test/portforward-cluster-start.test.js

| Case | Test |
| --- | --- |
| a redis target through a cluster: the trial and the calls go over pod streams; nothing of the entry reaches the agent | rows_forward_cluster `the_trial_and_the_calls_of_a_redis_through_a_cluster_go_over_pod_streams` |
| a way through a cluster that opens slowly: the OPENING row of its target shows the description alone; one that fails ends with SKIPPED | rows_forward_cluster `a_slow_way_through_a_cluster_shows_an_opening_row_and_one_that_fails_ends_with_skipped` |
| a cluster whose rules write: nothing about a moved service, for a target or a port of the owner; a login that fails skips the target | rows_forward_cluster `a_cluster_whose_rules_write_says_nothing_of_a_moved_service_and_a_refused_login_skips_the_target` |
| the proxy of the forwards goes: the target is down; a reconnect of the cluster opens it again, and the target comes back | rows_forward_cluster `the_proxy_of_the_forwards_goes_and_a_reconnect_of_the_cluster_brings_the_target_back` |
| Ctrl-C while the proxy of the forwards starts: the stop ends that start at once, and the proxy is gone | rows_forward_cluster `ctrl_c_while_the_proxy_of_the_forwards_starts_ends_that_start_at_once` |
| ksproxy doctor of a target through a cluster opens only the proxy of the forwards, and passes | ksproxy `forwards_doctor` `doctor_of_a_target_through_a_cluster_opens_only_the_proxy_of_the_forwards_and_passes` |
| ksproxy doctor of a target through a cluster with an ssh tunnel opens that tunnel too, and says when it cannot | ksproxy `forwards_doctor` `doctor_of_a_target_through_a_cluster_with_a_tunnel_opens_that_tunnel_too_and_says_when_it_cannot` |
| a cluster that does not open skips its targets; a reconnect of a cluster that fails leaves them down; a failed reopen of the forwards is a WARN | rows_forward_cluster `a_cluster_that_does_not_open_skips_its_targets_and_a_failed_reopen_of_the_forwards_is_a_warning` |
| a port whose namespace the login may not read is skipped with the reason; a failed stream of an open port says one WARN | rows_forward_cluster `a_namespace_that_may_not_be_read_skips_the_port_and_a_failed_stream_says_one_warning` |
| a kubernetes target that is not picked opens for the port forwards only: no row, proxy or line of it for the agent; its health and reconnect are those of the port | rows_forward_cluster `a_cluster_that_is_not_picked_opens_for_the_port_only` |
| session.json follows the state of a port of the owner: down when its cluster goes, up again after a reconnect of the cluster | rows_forward_cluster `session_json_follows_the_state_of_a_port_of_the_owner` |

## test/rule-tester.test.js (`src/rule_tester_tests.rs`)

| Case | Test |
| --- | --- |
| the texts and the fixed sets | `the_texts_and_the_keys_of_the_kinds`, `the_functions_answer_as_node` |
| exactly one message type | `exactly_one_message_type`, `the_functions_answer_as_node` |
| the router: garbage dropped, projects | `garbage_is_dropped_and_counted_and_a_known_project_gets_its_tester`, `a_project_is_tested_on_its_targets_while_it_is_registered` |
| the router: five tests in a second | `at_most_five_tests_in_a_second` |
| by of each ruleAt; the text of a rule | `by_of_each_form_and_the_text_of_a_rule` (a rule whose text throws cannot be made) |
| the values a test never shows | `the_values_a_test_never_shows` |
| the size and the type of an input | `the_size_and_the_type_of_an_input` |
| try: verdict, rule, reason, marks | `try_gives_the_verdict_the_rule_and_the_marks` |
| try: a kind without marks | `a_kind_without_marks_gives_the_verdict_alone` |
| try never runs a program or asks the reviewer | `try_never_asks_the_reviewer` |
| a regex rule that runs out of time | `a_regex_rule_that_runs_out_of_time_refuses` |
| examples from the rules of each kind | `examples_are_made_from_the_rules_and_each_decided` |
| examples: any, regex, review, long, unknown | `examples_of_any_of_regex_rules_and_of_long_samples` |
| examples: twelve decisions, one second | `at_most_twelve_decisions_for_each_list_and_none_after_a_second` |
| the samples of http and SQL | `the_samples_of_the_rules_of_http_and_sql` |
| the input of a line as the call had it | `the_input_of_a_line_as_the_call_had_it` |
| line: marks only when it agrees | `a_line_has_marks_only_when_deciding_again_agrees` |
| line: old lines; a decide that throws | `an_old_line_is_never_decided_again` (a history that cannot be read gives no error here: `rule_text_at` gives None) |
| line: the reviewer | `a_line_that_the_reviewer_allowed_agrees_with_a_refusal_that_goes_there` |
| line: kube and http | `a_kube_and_an_http_line_agree_and_a_clipped_one_is_not_decided` |
| no field of a connection in any answer | `no_field_of_a_connection_is_in_any_answer` |

## test/start-rule-tester.test.js

| Case | Test |
| --- | --- |
| start --view answers the tests of its page | ksproxy `start_rule_tester` `the_page_of_start_tries_a_command_reads_a_line_and_gets_examples_with_no_audit_entry_and_no_field`; a line of a target that did not open: `rule_tester_tests` `a_line_has_marks_only_when_deciding_again_agrees`; dropped lines: `garbage_is_dropped_and_counted_and_a_known_project_gets_its_tester`; no tester after the end: `a_project_is_tested_on_its_targets_while_it_is_registered` |
| several projects share one page | ksproxy `start_rule_tester` `several_projects_share_one_page_and_each_test_goes_to_the_start_of_its_project` |

## test/reconnect-cli.test.js (`src/reconnect_cli_tests.rs`)

| Case | Test |
| --- | --- |
| a wrong line of arguments is a usage error | `a_wrong_line_of_arguments_is_a_usage_error_and_sends_nothing` (the usage print: commands) |
| the errors of --project | commands (`takeProject` of the command line) |
| no live session | `no_live_session_gives_the_text_of_status_for_the_project_asked` |
| one session, one request; selected but not among the targets; the exit code is the end; two WARN lines; the wait for the passphrase; a text from the socket; a start that closes before the end | `one_session_that_selects_the_target_gets_the_request_and_its_end_is_the_exit_code` |
| two projects that select the name | `more_than_one_session_that_selects_the_name_is_not_asked` |
| no running session selects the name | `a_name_that_no_session_selects_is_not_asked` |
| a session file without selected | `a_session_file_without_a_selection_cannot_be_asked` |
| entries of selected that are not named | `entries_of_the_selection_without_a_name_are_passed_over_and_the_forwards_count` |
| no control socket; a socket path too long | `no_control_socket_or_a_path_too_long_for_one_is_the_text_of_a_start_without` |
| a login address is printed and opened; then a closed connection; only the href | `a_login_address_is_printed_and_opened_and_the_request_goes_on` |
| an address that is not http or https | `an_address_that_is_none_of_a_browser_ends_the_request_at_once` |
| the opener gets no credential variable | `the_opener_gets_no_credential_variable_and_its_failure_is_dropped` |
| the real command ends by itself | Root: `ksproxy/tests/reconnect.rs` |
| the real command opens the address | Root: `ksproxy/tests/reconnect.rs` |
| the command can be called without the host options | `the_command_can_be_called_as_the_command_line_calls_it` |
| the usage lists the command | commands (the usage) |

## The server side of a reconnect (`src/reconnect_tests.rs`)

No JavaScript test reaches it without a whole start. The tests use a stand-in `Run`: `a_target_left_open_says_its_earlier_warnings_first_and_ends_with_0`, `a_target_left_closed_ends_with_1_without_the_earlier_warnings`, `a_name_that_is_refused_gets_its_error_and_1`, `a_port_of_the_owner_is_reconnected_by_its_own_way`, `a_stop_before_the_sessions_are_ready_does_nothing_and_closes`, `a_reconnect_that_fails_inside_ends_with_1`, `a_control_socket_that_cannot_be_made_is_an_error`.

## The files of reconnect that run a whole start

### test/reconnect-start.test.js

| Case | Test |
| --- | --- |
| session.json lists the whole selection in selected, in selection order, and a skipped target is in no record | rows_reconnect `session_json_lists_the_whole_selection_and_a_skipped_target_is_in_no_record` |
| the call service starts when a brokered target is selected, also when none of them opened | rows_reconnect `the_call_service_starts_when_a_brokered_target_is_selected_also_when_none_opened` |
| a refusal writes session.json and AGENT.md again through the one writer, and not the files of the kinds | rows_reconnect `a_refusal_writes_the_session_and_agent_md_again_and_not_the_files_of_the_kinds` |
| nothing is written once a stop began: a stop while the session is written leaves no record behind | rows_reconnect `a_stop_while_the_session_is_written_leaves_no_record` |
| reconnect: the target is closed and opened again, one result line, and the record, the files and the calls follow | rows_reconnect `reconnect_closes_and_opens_the_target_and_the_record_the_files_and_the_calls_follow` |
| reconnect: the WARN of an open replaces UP in the result line | rows_reconnect `the_warn_of_an_open_replaces_up_in_the_result_line` |
| reconnect: a target skipped at start opens, in selection order; a failed reconnect leaves it out again | rows_reconnect `a_target_skipped_at_start_opens_and_a_failed_reconnect_leaves_it_out_again` |
| reconnect: an open target whose reconnect fails leaves the record, the files of its kind, the calls and the health loop | rows_reconnect `an_open_target_whose_reconnect_fails_leaves_the_record_the_files_the_calls_and_the_health_loop` |
| reconnect: a target that left the record after a failed reconnect is passed over by the health loop | rows_reconnect `an_open_target_whose_reconnect_fails_leaves_the_record_the_files_the_calls_and_the_health_loop` |
| reconnect: a name that is not selected is refused, and nothing is opened or closed | rows_reconnect `a_name_that_is_not_selected_is_refused_and_nothing_is_opened_or_closed` |
| a name is one target: an inventory with ssh web1 and agn web1 does not load, so start never has two slots of one name | rows_reconnect `an_inventory_with_two_targets_of_one_name_does_not_load` |
| a call during a reconnect is refused at once | rows_reconnect `a_call_during_a_reconnect_is_refused_at_once` |
| the health check leaves a reconnecting target alone, then checks its new entry | rows_reconnect `the_health_check_leaves_a_reconnecting_target_alone_then_checks_its_new_entry` |
| a second reconnect of the same target is refused; a reconnect of another target runs at the same time | rows_reconnect `a_second_reconnect_of_a_target_is_refused_and_one_of_another_runs_at_the_same_time` |
| no other target is touched by a reconnect | rows_reconnect `no_other_target_is_touched_by_a_reconnect` |
| the session serves the same targets at the same addresses after a reconnect of each target | rows_reconnect `the_session_serves_the_same_targets_at_the_same_addresses_after_a_reconnect_of_each` |
| ksproxy never reconnects by itself: not after a DOWN of the health check, not after a refused credential | rows_reconnect `nothing_is_connected_again_by_itself_after_a_down_or_a_refused_credential` |
| plan 3 together with a reconnect: the new entry is up, and a refusal of an old entry changes nothing | rows_reconnect `a_refusal_of_an_old_entry_changes_nothing_after_a_reconnect` |
| the call service starts with every brokered target skipped, and serves one that a reconnect opens | rows_reconnect `the_call_service_serves_a_target_that_a_reconnect_opens_after_every_one_was_skipped` |
| start with nothing opened ends as before and opens no control socket | rows_reconnect `a_start_with_nothing_opened_opens_no_control_socket` |
| a reconnect-shaped line on the call socket is an unreadable call, and nothing is opened or closed | rows_reconnect `a_reconnect_shaped_line_on_the_call_socket_is_an_unreadable_call` |
| when the control socket cannot be opened, start says so after READY and runs on | rows_reconnect `a_control_socket_that_cannot_be_opened_is_said_after_ready_and_start_runs_on` |
| a reconnect takes a value that a variable gave at start, runs the command of another value again, and never shows either | rows_reconnect `a_reconnect_takes_the_value_of_a_variable_again_and_runs_the_command_of_another_value_again` |
| reconnect: the tools file of mcp goes when the only mcp target fails its reconnect | rows_reconnect `the_tools_file_of_mcp_goes_when_the_only_mcp_target_fails_its_reconnect` |
| the stop signal of an entry that a reconnect closed, and of an open that failed, is dropped: only the signal of the open entry fires at the stop | no counterpart: one stop channel for the run; a closed or failed entry holds nothing that listens to it |
| the result line is clipped: a reason of 5000 characters gives a line of at most 2000 characters, then the end | rows_reconnect `the_result_line_is_clipped_to_2000_characters_and_the_end_follows` |
| a reconnect whose first write of the session record throws ends skipped, and its old entry is closed | rows_reconnect `a_reconnect_whose_write_of_the_session_record_fails_ends_skipped_and_closes_its_entries` |
| a reconnect whose record of the kind throws ends skipped, and its new entry is closed | no counterpart: record, close and session_files of a kind of Rust give no error; a failed step is tested by `a_reconnect_whose_write_of_the_session_record_fails_ends_skipped_and_closes_its_entries` |
| a reconnect whose open throws ends skipped, for an open target and for one skipped at start | no counterpart: an open of a kind of Rust that fails is SKIPPED with its text, it does not throw |
| a reconnect whose close throws ends skipped, and its old entry gets one more close | no counterpart: record, close and session_files of a kind of Rust give no error; a failed step is tested by `a_reconnect_whose_write_of_the_session_record_fails_ends_skipped_and_closes_its_entries` |
| a reconnect whose close throws again at its one more close still ends skipped, with one result line | no counterpart: record, close and session_files of a kind of Rust give no error; a failed step is tested by `a_reconnect_whose_write_of_the_session_record_fails_ends_skipped_and_closes_its_entries` |
| a reconnect whose second write of the session record throws ends skipped, its new entry closed and its record gone | no counterpart: record, close and session_files of a kind of Rust give no error; a failed step is tested by `a_reconnect_whose_write_of_the_session_record_fails_ends_skipped_and_closes_its_entries` |
| stopSignals: drop forgets one signal, so that fire leaves it alone | no counterpart: one stop channel for the run |
| a running call gets a short wait, then fails: the close comes after the wait and after the call ended | rows_reconnect `a_running_call_gets_a_short_wait_then_fails_and_the_close_comes_after_it_ended` |
| a running call that does not see its signal: the old entry is closed after about two times callWaitMs, while the call still runs | rows_reconnect `a_running_call_that_does_not_see_its_stop_is_left_behind_after_two_waits` |
| a reconnect whose first write of the session record throws cuts a running call before it closes the old entry | rows_reconnect `a_reconnect_whose_write_fails_cuts_a_running_call_before_it_closes_the_old_entry` |
| a call that ends within the wait is answered as usual, and a call to another target runs meanwhile | rows_reconnect `a_call_that_ends_within_the_wait_is_answered_and_another_target_is_called_meanwhile` |
| the health check drops the result of a probe of the old entry that was running when the reconnect began | rows_reconnect `the_health_check_drops_the_result_of_a_probe_of_the_old_entry` |
| a stop during a reconnect waits for it and leaves nothing open: a stop during its open | rows_reconnect `a_stop_during_the_open_of_a_reconnect_ends_it_and_leaves_nothing_open` |
| at the begin of start, an open that fails at a stop is SKIPPED stopped, as before | rows_reconnect `at_the_begin_an_open_that_a_stop_ends_is_skipped_stopped` |
| a stop during the close of the old entry of a reconnect waits for that close, and a request after it finds nothing listening | rows_reconnect `a_stop_during_the_close_of_the_old_entry_waits_for_it_and_nothing_listens_any_more` |
| a stop during the wait for a running call ends the wait at once and leaves nothing open | rows_reconnect `a_stop_during_the_wait_for_a_running_call_ends_the_wait_at_once` |
| a stop during a reconnect: an open that still ends ok during the stop is closed | rows_reconnect `an_open_that_still_ends_well_during_the_stop_is_closed` |
| a stop waits at most reconnectStopMs for a reconnect, which then writes nothing after the end of the session | rows_reconnect `a_stop_waits_at_most_its_limit_for_a_reconnect_which_then_writes_nothing` |
| a step that throws during a stop still ends the reconnect skipped, before the end of the session, with nothing left open | no counterpart: close of a kind of Rust gives no error |
| a refusal of the credential during the own open of a reconnect fails it: the new entry is closed and the target skipped | rows_reconnect `a_refusal_during_the_own_open_of_a_reconnect_fails_it` |
| a reconnect whose command left before the end still completes: the target is up and the record is written | rows_reconnect `a_reconnect_whose_command_left_before_the_end_still_completes` |
| the catch of a reconnect drops the stop signal of the entry it held: a failed open leaves no signal for the stop | no counterpart: record gives no error, and there is one stop channel |
| the catch of a reconnect retires the refusal of its new entry: a late refusal after a failed second write prints no DOWN | no counterpart: session_files gives no error |
| the agent side: a call of ksproxy mcp to a connecting brokered target is refused at once, and a skipped one is unknown | rows_reconnect `an_agent_call_to_a_connecting_target_is_refused_at_once_and_a_skipped_one_is_unknown` |
| a stop by a signal, and by the fatal path, during a reconnect closes the call service before it waits | rows_reconnect `a_stop_during_a_reconnect_closes_the_call_service_before_it_waits`; the fatal path of Rust is a panic |
| a call that runs on the target when a stop comes during the wait of its reconnect is ended by the stop, not cut | rows_reconnect `a_call_on_the_target_is_ended_by_a_stop_that_comes_during_the_wait_of_its_reconnect` |
| a call that runs on another target when a stop comes during a reconnect is cut by the stop at once | rows_reconnect `a_call_on_another_target_is_cut_by_a_stop_at_once_while_a_reconnect_still_runs` |
| a fatal error during a reconnect whose open never ends: start returns within reconnectStopMs, the open is not awaited | no counterpart: a panic is the fatal path of Rust; the limit of the stop is `a_stop_waits_at_most_its_limit_for_a_reconnect_which_then_writes_nothing` |
| a refusal during the own open of a reconnect drops the stop signal of the new entry | no counterpart: one stop channel for the run |
| a reconnect outlived by the wait of the stop: a step that throws after that writes no line and no audit entry | no counterpart: an open of a kind of Rust does not throw; a late failed open writes nothing: `a_stop_waits_at_most_its_limit_for_a_reconnect_which_then_writes_nothing` |
| a reconnect outlived by the wait of the stop: a say of its kind after that is not printed | rows_reconnect `a_stop_waits_at_most_its_limit_for_a_reconnect_which_then_writes_nothing` |

### test/reconnect-login.test.js

| Case | Test |
| --- | --- |
| a remembered login still good: UP, no login message, no opener | reconnect_login `a_remembered_login_still_good_is_up_with_no_login_message` |
| a login whose renewal was refused: start logs in again through the address that ksproxy reconnect shows and opens | reconnect_login `a_login_whose_renewal_was_refused_is_made_again_through_the_address_for_the_command` |
| start without a terminal: the address of ksproxy reconnect is the way, and no paste question is asked | reconnect_login `without_a_terminal_the_address_of_the_command_is_the_way_and_no_paste_is_asked` |
| the paste in the terminal of start ends the login as at the begin; the pasted address is shown nowhere | reconnect_login `the_paste_in_the_terminal_of_start_ends_the_login_and_is_shown_nowhere` |
| Ctrl-C at the paste question cancels only it: start runs on, and the answer of the browser still ends the login | reconnect_login `a_ctrl_c_at_the_paste_question_cancels_only_it` |
| no answer within the wait of the login: SKIPPED with the reason of the browser login, and start runs on | reconnect_login `no_answer_within_the_wait_of_the_login_skips_the_target_and_start_runs_on` |
| a stop during the login of a reconnect ends it at once: no line of the target after CLOSING, the port is free | reconnect_login `a_stop_during_the_login_of_a_reconnect_ends_it_at_once` |
| a store that must be made, with a passphrase: one wait before the first prompt, two prompts, then UP and the login remembered | with start: reconnect_login `a_store_that_must_be_made_waits_once_asks_twice_and_remembers_the_login` (ignored: mcpkind writes the login without the scope of the reconnect) |
| a store that must be made with the keychain stand-in: no wait and no question | reconnect_login `a_store_that_the_keychain_makes_needs_no_wait_and_no_question` |
| Ctrl-C at the new passphrase cancels only the question: start runs on, the target is up, the login is not remembered | with start: reconnect_login `a_ctrl_c_at_the_new_passphrase_leaves_the_target_up_and_the_login_not_remembered` (ignored: mcpkind writes the login without the scope of the reconnect) |
| a store that must be made without a terminal: nothing is asked, no wait, the target is up, and the login is not remembered with C10 | reconnect_login `without_a_terminal_a_store_that_must_be_made_is_not_made_and_the_target_is_up` |
| a locked passphrase store that holds the ended login: one wait, the passphrase, then the login address, then UP | reconnect_login `a_locked_store_with_the_ended_login_waits_asks_the_passphrase_then_gives_the_address` |
| a login is per project and target: a reconnect in shop renews shop/cloudflare only | reconnect_login `a_login_is_per_project_and_target` |
| no token, code, verifier or secret on the socket but the one login message, in an output, the log or the session files | reconnect_login `no_token_code_or_secret_is_on_the_socket_in_an_output_the_log_or_the_session_files` |
| the pasted address of a login is shown nowhere | reconnect_login `the_paste_in_the_terminal_of_start_ends_the_login_and_is_shown_nowhere` |
| a stop (SIGINT and SIGTERM) at the new passphrase of a store that a login makes: no line of the target after CLOSING, no store | reconnect_login `a_stop_at_the_new_passphrase_of_a_store_that_a_login_makes_leaves_no_store` |
| a stop at the paste question of a login (no answer of the browser yet): no line of the target after CLOSING | reconnect_login `a_stop_at_the_paste_question_of_a_login` |
| a stop while a login waits for the browser in a start without a terminal: no line of the target after CLOSING | reconnect_login `a_stop_while_a_login_waits_for_the_browser_without_a_terminal` |
| a stop at the passphrase of a locked store that holds the ended login: no line of the target after CLOSING | reconnect_login `a_stop_at_the_passphrase_of_a_locked_store_that_holds_the_ended_login` |
| a stop while start trades the code of a login: no line of the target after CLOSING, and no login is written | reconnect_login `a_stop_while_start_trades_the_code_of_a_login_writes_no_login` |
| a renewal of the old entry under way at a reconnect after a damaged item writes nothing: the store keeps the new login | reconnect_login `a_renewal_of_the_old_entry_after_a_damaged_item_writes_nothing` |
| a renewal of the old entry under way at a reconnect, with a login still good: the rotated tokens reach the store and the new entry | reconnect_login `a_renewal_of_the_old_entry_with_a_login_still_good_reaches_the_store_and_the_new_entry` |

### test/reconnect-secrets.test.js

The cases under `passphrase::` are Linux only: they are about a store that a passphrase locks, and a Mac keeps its secrets in the keychain, which has none. The others run on both.

| Case | Test |
| --- | --- |
| storeOfReconnect: each use tells first, the text of a store without a terminal becomes C10, the rest is the store | no counterpart: the wrapper is private to start; that a use tells first and that a locked store without a terminal has its own text: reconnect_secrets `passphrase::the_passphrase_is_asked_in_the_terminal_of_start_and_the_store_stays_unlocked`, `passphrase::without_a_terminal_a_locked_store_is_said_with_no_wait` |
| storeOfReconnect: the store has the five methods it wraps and the four it passes through, and no other | no counterpart: the trait `Store` makes the wrapper have every method |
| the variable: a reconnect opens with the value it had when start began, also after the environment changed | reconnect_secrets `a_variable_has_at_a_reconnect_the_value_it_had_when_start_began` |
| the command: run again at a reconnect, without the terminal and outside its lock; its new value opens the target | reconnect_secrets `a_command_runs_again_at_a_reconnect_without_the_terminal_and_its_new_value_opens_the_target` |
| the command: a command that exits 3 at a reconnect gives its text, and it ran again | reconnect_secrets `a_command_that_exits_3_at_a_reconnect_gives_its_text` |
| the store: a value remembered after start began opens the target at a reconnect; a keychain store asks nothing and sends no wait | reconnect_secrets `a_value_remembered_after_the_begin_opens_at_a_reconnect_and_a_keychain_asks_nothing` |
| no question: a name that nothing gives is not set at a reconnect, and nothing is asked | reconnect_secrets `a_name_that_nothing_gives_is_not_set_at_a_reconnect_and_nothing_is_asked` |
| the passphrase: the wait comes before the prompt, the question is asked in the terminal of start, then UP | reconnect_secrets `passphrase::the_passphrase_is_asked_in_the_terminal_of_start_and_the_store_stays_unlocked` |
| the passphrase: without a terminal the reconnect is C10, with no wait message | reconnect_secrets `passphrase::without_a_terminal_a_locked_store_is_said_with_no_wait` |
| the passphrase: three wrong answers at one reconnect lock the store, and the next reconnect asks again | reconnect_secrets `passphrase::three_wrong_answers_lock_the_store_and_the_next_reconnect_asks_again` |
| Ctrl-C at the passphrase of a reconnect cancels only the question: start runs on, raw mode is off | reconnect_secrets `passphrase::a_ctrl_c_at_the_passphrase_cancels_only_the_question` |
| a stop ends a passphrase question of a reconnect at once, and start closes as usual | reconnect_secrets `passphrase::a_stop_ends_a_passphrase_question_of_a_reconnect_at_once` |
| the passphrase: a target that needs two names from the store gets one wait and one question | reconnect_secrets `passphrase::a_target_that_needs_two_names_from_the_store_gets_one_wait_and_one_question` |
| a reconnect of one target runs no command of another target and asks nothing for it | reconnect_secrets `a_reconnect_runs_no_command_of_another_target_and_asks_nothing_for_it` |
| no secret on the control socket, in an output or in a log: a variable, a command, the store and the passphrase | reconnect_secrets `passphrase::no_secret_is_on_the_control_socket_in_an_output_or_in_a_file` |
| startMany: a reconnect asked while another project is in its begin waits untouched, then runs once all are ready | reconnect_secrets `passphrase::a_reconnect_waits_for_the_begin_of_another_project_and_runs_once_all_are_ready` |
| a browser login remembered in a locked store: Ctrl-C at the passphrase cancels only it, the right one opens, no terminal is C10 | reconnect_secrets `passphrase::a_browser_login_in_a_locked_store_is_opened_by_the_passphrase_of_a_reconnect` |
| a reconnect whose new value is short: the command prints UP on stdout alone, and exits 0 | reconnect_secrets `a_reconnect_whose_new_value_is_short_says_up_alone` |
| a reconnect whose short value is refused sends no warning: the open failed, so start wrote none | reconnect_secrets `a_short_value_that_is_refused_gets_no_warning` |

### test/reconnect-projects.test.js

| Case | Test |
| --- | --- |
| startMany with shop and ops: each has its own control socket, web1 alone is C3 and sends nothing, --project shop touches only shop | rows_reconnect `each_project_has_its_own_control_socket_and_a_name_of_both_needs_the_project` |
| --all-projects: a reconnect that waits for every project goes on once the one that cannot open is left out | rows_reconnect `a_reconnect_that_waits_for_every_project_goes_on_once_the_one_that_cannot_open_is_left_out` |
| two start runs, one per project, on one state folder: each has its own control socket, and stopping one leaves the other | rows_reconnect `two_starts_on_one_state_folder_have_their_own_control_sockets` |

### test/reconnect-review.test.js

| Case | Test |
| --- | --- |
| a reviewed target keeps its review after a reconnect: REVIEW follows UP, and a call outside its rules still asks the reviewer | reconnect_review `a_reviewed_target_keeps_its_review_after_a_reconnect` |
| a reviewed target skipped at start while no target had review: UP, then the WARN C15, which is the result, and no review | reconnect_review `a_target_skipped_while_no_target_had_review_says_review_is_off_as_its_result` |
| a review service that could not start does not run: a reconnect of a reviewed target says C15, as its result | reconnect_review `a_review_service_that_could_not_start_leaves_review_off_at_a_reconnect` |
| the key of the reviewer at a reconnect: none needed, held, never looked up, and a lookup that failed | reconnect_review `the_key_of_the_reviewer_at_a_reconnect_is_the_one_that_the_begin_gave` |
| the entry of review is out while a reconnect runs and after it failed, and back after one that opened | reconnect_review `the_entry_of_review_is_out_while_a_reconnect_runs_and_after_it_failed`; its step of a kind that fails: `a_step_that_fails_after_the_review_was_given_back_takes_the_entry_out_again` |
| a reconnect of a brokered target while calls are off says calls are off again after UP and after its review line, as its result | reconnect_review `a_reconnect_while_calls_are_off_says_so_again_as_its_result` |
| review off and calls off at one reconnect: the earlier WARN comes as an error, the last WARN is the result | reconnect_review `review_off_and_calls_off_at_one_reconnect_give_the_last_warning_as_its_result` |
| the warning of the open and review off at one reconnect: the warning of the open comes as an error, review off is the result | reconnect_review `the_warning_of_the_open_comes_as_an_error_before_review_off` |
| a call to a connecting brokered target is refused at once: before its rules, the review service and call_start | reconnect_review `a_call_to_a_connecting_brokered_target_is_refused_before_its_rules_and_the_reviewer` |
| a reconnect with the call service and no review prints no line after its result | reconnect_review `a_reconnect_with_calls_and_no_review_prints_no_line_after_its_result` |
| the audit log has target_reconnect before target_opening for each reconnect, and ksproxy log shows REOPEN | reconnect_review `the_log_has_the_reconnect_before_the_opening_and_shows_reopen` |
| a short value with review off and calls off: review off on stderr, calls off on stdout, nothing about the value | reconnect_review `a_short_value_with_review_and_calls_off_is_in_no_output` |

### test/reconnect-kinds.test.js

| Case | Test |
| --- | --- |
| kubernetes: a reconnect keeps the proxy port, in kubeconfig and in the record, and the old proxy process is gone | rows_reconnect_kinds `a_reconnect_keeps_the_proxy_port_and_the_old_proxy_is_gone` |
| kubernetes: a port that another project took meanwhile skips the target at its reconnect, with the text of start | rows_reconnect_kinds `a_port_that_another_project_took_meanwhile_skips_the_cluster_with_the_text_of_start` |
| mcp: after a reconnect the tools file holds the new tool list, the session keeps its pid, and ksproxy mcp is told once | rows_reconnect_kinds `after_a_reconnect_the_tools_file_holds_the_new_list_and_the_session_keeps_its_pid` |
| mcp: when the budget of a session runs out at a reconnect, only the list of the target connected again is cut, and each UP count is what the file gives | rows_reconnect_kinds `a_reconnect_over_the_budget_of_the_session_cuts_only_its_own_list` |
| closeCluster: a proxy that ignores SIGTERM gets SIGKILL, and its exit is waited for before closeCluster ends | ksp-kube `a_proxy_that_ignores_sigterm_gets_sigkill` |
| kubernetes: a reconnect of a target whose proxy ignores SIGTERM ends UP, and the old proxy is gone | rows_reconnect_kinds `a_reconnect_keeps_the_proxy_port_and_the_old_proxy_is_gone` |
| kubernetes behind a jump host: a reconnect closes its own ssh connection, so its local port is free for the new one, with the same ports and nothing left | rows_reconnect_jump `a_reconnect_closes_its_own_ssh_connection_so_that_its_local_port_is_free_for_the_new_one` |
| kubernetes behind a jump host: a stop during the ssh of its reconnect ends that ssh at once, and nothing is left | rows_reconnect_jump `a_stop_during_the_ssh_of_a_reconnect_ends_that_ssh_at_once` |
| kubernetes behind a jump host: the ssh of a reconnect cannot ask a question, and the ssh at the begin of start is as before | rows_reconnect_jump `the_ssh_of_a_reconnect_cannot_ask_a_question_and_that_of_the_begin_of_start_is_as_before` |
| kubernetes with fileRoots: a reconnect keeps the record, and --from-file gets the same four answers after it | rows_reconnect_kinds `from_file_gets_the_same_four_answers_after_a_reconnect` |
| kubernetes with fileRoots: an inventory file that could not be read when start began keeps --from-file refused after a reconnect that follows its fix | rows_reconnect_kinds `an_inventory_that_could_not_be_read_at_the_begin_keeps_from_file_refused_after_its_fix` |
| kubernetes with fileRoots: while lab is connecting, --from-file is refused as every call, and the record keeps fileRoots and protected | rows_reconnect_kinds `while_the_cluster_is_connecting_from_file_is_refused_as_every_call` |

### test/reconnect-tunnel.test.js

| Case | Test |
| --- | --- |
| the log reader gives nothing for a log that is made but still empty | no counterpart: a case of a helper of the JavaScript file |
| the shared connection is opened again only when it is down | reconnect_tunnel `the_shared_connection_is_opened_again_only_when_it_is_down` |
| two reconnects at the same time while the shared connection is down open one new connection | reconnect_tunnel `two_reconnects_while_the_shared_connection_is_down_open_one_new_connection` |
| a first server that failed at start: a reconnect opens it once it lets ksproxy in, and the other target stays skipped until its own reconnect | reconnect_tunnel `a_first_server_that_failed_at_start_is_opened_by_a_reconnect_once_it_lets_ksproxy_in` |
| a reconnect during a stop opens no shared connection, also when it outlives the wait of the stop, and nothing is left | reconnect_tunnel `a_reconnect_during_a_stop_opens_no_shared_connection_also_when_it_outlives_the_wait` |
| a stop during the reconnect of an ssh target ends its ssh at once, and nothing is left | reconnect_tunnel `a_stop_during_the_reconnect_of_an_ssh_target_ends_its_ssh_at_once` |
| a stop during the -M of a shared connection that a reconnect opens ends that ssh at once, and nothing is left | reconnect_tunnel `a_stop_during_the_m_of_a_shared_connection_of_a_reconnect_ends_that_ssh_at_once` |
| a stop while a reconnect waits in its tunnel step for the -M that another reconnect started: no line of it after CLOSING | reconnect_tunnel `a_stop_while_a_reconnect_waits_for_the_m_of_another_leaves_no_line_of_it` |
| a stop during the route step of a reconnect: the target is not opened, and no line or audit entry of it comes after CLOSING | reconnect_tunnel `a_stop_during_the_route_step_of_a_reconnect_does_not_open_the_target` |
| options cannot switch BatchMode off: the setting is refused in the inventory | reconnect_tunnel `options_cannot_switch_batch_mode_off` |

### test/server-change-start.test.js

| Case | Test |
| --- | --- |
| a reconnect whose credential is refused leaves the kept server as it was: the next one compares with the server last used | rows_server_change `a_reconnect_that_fails_leaves_the_server_last_used` (the reconnect fails for an unusable value: no kind of redis refuses a credential after its open, and no test kind stands for redis here, so a refusal is not tried) |
| a target skipped at start has no server to compare with: its first reconnect gives no line, the next one to another server does | rows_server_change `a_target_skipped_at_start_has_no_server_to_compare_with` |
| mongodb, which has uriEnv too, never gets the line, and its tunnelTo is not called for it | rows_server_change `mongodb_which_has_uri_env_too_never_gets_the_line` |

## Lines without a test

Measured with `-C instrument-coverage` over the six modules: 1771 lines, 53 without a test.

| Lines | Why |
| --- | --- |
| `Rows::new` (live) | `ProcessSignals` is of the other half; tested with a receiver through `with_signals`. With start |
| `OwnerPorts::new` and `Ways` for `Routes` (owner_ports) | a `Routes` needs `SshHosts`, of the other half. With start |
| `reconnect_cli::Hooks::own`, the opener | it opens a real browser, and uses `without_variables` of the other half. Root: `ksproxy/tests/reconnect.rs` |
| the waits after a failed `accept` (owner_ports) | covered: `a_port_with_no_descriptor_for_a_connection_takes_it_once_there_is_one`, in a process of its own |
| a said line without fields (table), an input that is no list after `input_typed` (rule_tester), a checked address that is no URL and `Message::End` in the closure of `ask_control` (reconnect_cli) | no input reaches them |

## `startMany` (`src/many_tests.rs`, with a stand-in for the start of one project)

Also: `a_session_that_gives_1_is_a_failed_run`, `names_that_are_given_go_to_every_start_as_they_are`, `a_signal_counts_as_a_stop_as_soon_as_it_is_sent`, `a_page_that_does_not_open_leaves_the_run_without_one`, `a_start_that_is_dropped_ends_its_sessions`.

### test/start-many.test.js

| Case | Test |
| --- | --- |
| LineStream: whole lines with the prefix, a partial line waits, flush ends it, the columns of the real stream, errors passed on | `a_line_stream_writes_whole_lines_with_the_prefix` (`writeWhole` is `Rows::text`; a write gives its error back) |
| wrapProcess: its own events, the two prefixed streams and the real stdin, pid and execPath | no form: a session gets a `Host` of its own; `every_line_carries_its_project_and_ctrl_c_stops_all_with_0` |
| projectUrl: /mcp for the default, /p/NAME/mcp for a project, on the first address without a zone, else with %25 | ksp-wire (`project_url`) |
| servedEnvs: each project with the env less every credential variable of every listed project | the other half (`targets::served_envs`) |
| takeProject: a list only for start, default as no project, a name twice refused | commands |
| the command line: lists and the kind flags of several projects, each a usage error | commands |
| --log-format: without a value, given twice, a pattern it cannot read, or on doctor, each a usage error before anything opens | commands |
| the usage names the forms of start with a list of projects, with every project and with a log format | commands |
| three projects with --all: every line carries its project, each session reaches only its own targets, Ctrl-C stops all with 0 | rows_many `three_projects_with_all_reach_their_own_targets_and_ctrl_c_stops_all_with_0` (the echo kind for the vault kind) |
| two projects with names of different lengths: every log line on both streams has its columns in the same places, and no prefix | rows_many `two_projects_with_names_of_different_lengths_have_their_columns_in_the_same_places` |
| each log line is cut at the width of the stream it goes to and coloured as it allows, read again for each line: a terminal that is resized, and a file | rows_many `each_log_line_is_cut_at_the_width_of_its_stream_as_it_is_then` |
| --log-format json with two projects: each log line is one JSON object, its project first, and every other line keeps its prefix | rows_many `json_with_two_projects_is_one_object_a_line_its_project_first` |
| --log-format with a pattern and two projects: every log line in the pattern, the name column as wide as the longest chosen name | rows_many `a_pattern_with_two_projects_pads_the_name_to_the_longest_chosen_one` |
| --log-format with one project: the default, a pattern and json, each for every log line, the other lines as before | rows_many `a_log_format_with_one_project_is_for_every_log_line` |
| a session that cannot open stops the others: exit 1 | rows_many `a_session_that_cannot_open_stops_the_others_with_1` |
| --portforward of one project: the ports come by the flag, and a cluster that is not picked opens for them only | rows_many `the_ports_of_one_project_come_by_the_flag_and_open_a_cluster_that_is_not_picked` |
| a session that stops on its own stops the others | `a_session_that_ends_on_its_own_or_cannot_start_stops_the_others` |
| --tls-cert and --tls-key may come from a process substitution, <(...); a named pipe, a device or a file over 4 MiB is refused at once | commands: the flags of the listener, read by ksp_wire::listener_lines::read_tls |
| each pre-check in order: the first failure is printed, exit 1, and nothing opens | `each_pre_check_in_order_stops_before_anything_opens`; rows_many `each_pre_check_stops_before_anything_opens`, `a_project_with_nothing_picked_stops_the_list` |
| several projects without --all: the picker of each project reads its keys from the terminal | rows_many `several_projects_without_all_each_read_the_keys_of_their_picker_from_the_terminal` |
| the picker once per project: each session opens what was picked for it, as kind flags | rows_many `the_picker_runs_once_for_each_project_and_each_opens_what_was_picked_for_it` |
| a session whose start rejects: its error with its project, the others stop, exit 1 | `a_session_that_ends_on_its_own_or_cannot_start_stops_the_others` |
| a project name that breaks the rule rejects before anything opens | `each_pre_check_in_order_stops_before_anything_opens` |
| startMany with one project: its own errors carry no project prefix, and a port flag reaches its start | `one_project_has_no_prefix_and_no_hint_of_every_project`; rows_many `all_projects_leaves_out_a_project_with_no_target_before_anything_opens` |
| an error of the real output reaches every session, and so does a fatal error | rows_many `an_error_of_the_real_output_reaches_every_session`; a fatal error is a panic in Rust, which is no event of the process |
| --all-projects opens the default and every project by name, whatever project the environment names, and says the one entry once | rows_many `all_projects_opens_each_whatever_the_environment_names_and_says_the_one_entry_once` |
| --all-projects with one project: its prefix is shown, its name in the log lines, and the hint for every project is said once | rows_many `all_projects_with_one_project_names_it_and_says_the_hint` |
| a list of projects says the one entry too, once, and one project does not | rows_many `a_list_says_the_one_entry_once_and_one_project_does_not` |
| --all-projects skips a project that runs, with its line, loads nothing of it, and opens the others | rows_many `all_projects_skips_a_project_that_runs_and_loads_nothing_of_it` |
| --all-projects: an inventory of a running project that is not JSON stops nobody, but no local target and no target with a port of the others opens | rows_many `an_inventory_of_a_running_project_that_is_not_json_still_protects_the_others` |
| --all-projects with every project running: a line for each, one that says so, exit 1, and nothing opens | rows_many `all_projects_with_every_project_running_opens_nothing` |
| --all-projects: a wrong inventory of a project that does not run stops the start before anything opens, with the name of the project | rows_many `all_projects_with_a_wrong_inventory_says_its_project_and_opens_nothing` |
| --all-projects needs --all without a terminal, also when one project is left | rows_many `all_projects_needs_all_without_a_terminal_also_with_one_left` |
| --all-projects leaves out a project without any target before anything opens, its extra CA files too, and opens the others | rows_many `all_projects_leaves_out_a_project_with_no_target_before_anything_opens` |
| --all-projects leaves out a project whose only target cannot open: the others are up and stay up | rows_many `all_projects_leaves_out_a_project_whose_only_target_cannot_open` |
| --all-projects with nothing to open anywhere: a line for each project, one that says so, exit 1, nothing left | rows_many `all_projects_with_nothing_to_open_anywhere_says_so` |
| --all-projects: once every project that is left is ready, one that ends stops all | rows_many `all_projects_once_every_one_left_is_ready_one_that_ends_stops_all` |
| --all-projects: a project that fails after a target opened and before it is ready stops all, as with a list | rows_many `a_project_that_fails_after_a_target_opened_stops_all` |
| --all-projects: a start that rejects before any target opened is left out after its error, the others go on | rows_many `a_start_that_rejects_before_any_target_opened_is_left_out` |
| --all-projects: the picker once per project, one with nothing picked is left out, and a cancelled picker stops the start | rows_many `all_projects_picks_once_for_each_leaves_out_one_with_nothing_and_stops_when_cancelled` |
| --all-projects: a project that another start opened meanwhile is left out, and its session is not touched | rows_many `a_project_that_another_start_opened_meanwhile_is_left_out` |
| --all-projects: Ctrl-C while one project still opens ends every project with 0, and none is left out | rows_many `ctrl_c_while_one_project_still_opens_ends_every_one_with_0` |
| the name column is as wide as the longest chosen target of the projects that start, not of one that runs, is left out or is not chosen | rows_many `the_name_column_is_as_wide_as_the_longest_chosen_target_of_the_projects_that_start` |
| a line of startMany itself that cannot be written stops every session: output closed, exit 1 | rows_many `a_line_of_start_many_itself_that_cannot_be_written_stops_every_session` |
| the real program with --all-projects: one project runs elsewhere, one cannot open, the others are up until SIGINT | Root |
| a screen that cannot open stops every project and ends the start with an error, nothing left running | `the_screen_opens_once_every_project_is_ready_and_one_that_cannot_stops_all` |

### test/start-many-order.test.js

| Case | Test |
| --- | --- |
| --all-projects: the count line comes after the left out line of a project whose open fails last | `a_project_whose_only_target_does_not_open_is_left_out_and_its_count_line_comes_after`; rows_many_live `the_count_line_comes_after_the_left_out_line_of_a_project_that_fails_last` |
| --all-projects: a Ctrl-C after the left out line, while the part of that project is held, ends the table without a count line | `a_ctrl_c_while_the_part_of_a_left_out_project_is_held_ends_the_table_without_a_count`; rows_many_live `a_ctrl_c_after_the_left_out_line_ends_the_table_without_a_count_line` |
| --all-projects: a Ctrl-C before the project that opened nothing ends on its own ends the table without a count line | rows_many_live `a_ctrl_c_before_the_project_that_opened_nothing_ends_leaves_it_in` |
| --all-projects with --view: the page is told {ended} of a project that is left out after it began, and of no other | `the_one_page_hears_of_a_left_out_project_one_stop_and_the_remembered_names` |

### test/kind-live-projects.test.js

| Case | Test |
| --- | --- |
| two projects in one start, each with a target of the same name: each call, probe and DOWN line reaches its own live object, which no file holds | rows_many_live `each_call_probe_and_down_line_of_two_projects_reaches_its_own_live_object` |
| the picker of several projects offers the kinds without a flag, and each start opens what was picked, by kind key | rows_many_live `the_picker_of_several_projects_offers_the_kinds_without_a_flag_and_opens_by_kind_key` |
| another project that stops ends an open that waits for ctx.signal | rows_many_live `another_project_that_stops_ends_an_open_that_waits_to_be_stopped` |
| a project that ends on its own tells the others before its own clean-up takes its first step | rows_many_live `a_project_that_ends_on_its_own_tells_the_others_before_its_clean_up_closes_anything` (seen while the close of its target waits, a later step than that of the JavaScript) |
| doctor: a target name finds a kind without a flag, --all takes it, and its open gets ctx.say, hidden, and ctx.signal | commands |
| doctor with several projects: a line that a target says is named PROJECT/TARGET, lines up with the others, and has its secrets hidden | commands |

### test/owner-ports-projects.test.js

| Case | Test |
| --- | --- |
| the ports of every project are rows of the one table, which stays as it is when a port goes down and comes back; a project with only ports is not left out | rows_ports `the_ports_of_every_project_are_rows_of_one_table_which_stays_as_it_is` |
| --all-projects: a project whose open things are only ports, and that ends on its own, stops the others, as one with a target does | rows_ports `a_project_with_only_ports_that_ends_on_its_own_stops_the_others` |

### test/projects-sessions.test.js

| Case | Test |
| --- | --- |
| 1. two projects run side by side, each with its files in its own folder, marked with its project, the folders on the way private | rows_projects `projects_side_by_side_each_keep_to_their_own_folders_targets_and_log` |
| 2. each project lists and reaches only its own targets, sockets, secrets, reviewer, working folder and log | rows_projects `projects_side_by_side_each_keep_to_their_own_folders_targets_and_log` |
| 3. the default start, and the calls of the default, leave every project folder exactly as it was | rows_projects `projects_side_by_side_each_keep_to_their_own_folders_targets_and_log` |
| 4. a second start of a running project, or of the running default, is refused and changes nothing | rows_projects `projects_side_by_side_each_keep_to_their_own_folders_targets_and_log` |
| 5. stopping one project leaves the other project and the default running and untouched | rows_projects `projects_side_by_side_each_keep_to_their_own_folders_targets_and_log` |
| 6. with no live session of a project, every answer and the instructions name that project; the default keeps its texts | rows_projects `with_no_session_of_a_project_each_answer_names_it`; the instructions, the tool list, `mcp.json` and `AGENT.md` texts have no start in them: part agent |
| 7. the stale-proxy cleanup of a project start only looks at its own folder, never at the proxy of another running project | rows_projects `the_cleanup_of_old_proxies_of_a_project_only_looks_at_its_own_folder` |
| 8. a project whose cluster names the port of another project's running proxy opens its other targets and is told which project uses it | rows_projects `a_cluster_on_the_port_of_the_proxy_of_another_project_is_skipped_and_says_which` |
| 9. a start given a project value that breaks the rule rejects, removes its handlers and makes no folder | rows_projects `a_start_given_a_project_that_breaks_the_rule_rejects_and_makes_no_folder` |
