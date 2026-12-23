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
