# The cases of the JavaScript tests: `ksp-start`, the rows half

The half of `ksp-start` with the table and rows, the owner's ports, the rule tester and reconnect. The other half has `CASES.md`. "with start": the case runs a whole start; it is done when the other half is in.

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

## test/start-ids.test.js

Every case runs a whole start. The part that `Rows` does is tested above.

| Case | Test |
| --- | --- |
| a STARTED row, then its result in place | with start |
| the colour of a row takes no place | with start |
| two calls at the same time | with start |
| a refused call has no STARTED row; a LIST row has no id | with start |
| a call that ended when its row left the screen | with start |
| a resized window | with start |
| anything else written through the rows freezes | with start |
| stdout and stderr on two terminals or one | with start |
| -v rows and said lines have a blank id column | with start |
| without a terminal | with start |
| TERM=dumb | with start |
| json lines have no id | with start |
| {id} in a pattern | with start |
| {id} in a pattern on a terminal | with start |
| a pattern without {id} | with start |
| stdout fails while the STARTED row is written | with start |
| an entry without a callId | with start |
| a call_start without a callId | with start |
| two projects in one start | with start |
| the callId in the log, never with the agent | with start |

## test/owner-ports.test.js (`src/owner_ports_tests.rs`)

| Case | Test |
| --- | --- |
| ownerForwards gives the entries with localPort | `owner_forwards_are_the_entries_with_a_local_port_and_their_route` |
| the selection: --all, the flags, startMany, the picker | with start (`choose_targets`, `routes_of`, of the other half); `without_local_port`: `a_name_without_a_local_port_is_refused_and_an_unknown_one_left` |
| --portforward names ports of the owner | with start |
| --portforward refuses a wrong name | `a_name_without_a_local_port_is_refused_and_an_unknown_one_left`; the whole refusal: with start |
| without a terminal the text names --portforward | with start |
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
| routeSaid; the texts of start name the port forward | routeSaid: ksp-inventory; the texts of start.js (`routeText`, `forwardGoneText`, `goneTextOf`): with start |
| hideRoute keeps the text of a missing secret | ksp-inventory `portforward::tests` |

## Tests of the ports that run a whole start

| File | Cases |
| --- | --- |
| test/owner-ports-start.test.js | all 3: with start |
| test/owner-ports-projects.test.js | all 2: with start |
| test/portforward-flag.test.js | all 3: with start (the usage and the flag are of the command line and `targets`) |
| test/portforwards-start.test.js | all 9: with start (doctor and list cases are of commands) |
| test/portforward-cluster-start.test.js | all 12: with start |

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
| start --view answers the tests of its page | with start |
| several projects share one page | with start |
