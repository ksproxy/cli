# The cases of the JavaScript tests of the screen

Each `test('...')` of `test/start-screen*.test.js` and the Rust test or recorded function that covers it. A case marked **Root** waits for the program.

## start-screen-places.test.js (`src/places.rs`)

Recorded: `signPlaces` (`sign_places_answers_as_node`).

| Case | Rust test |
| --- | --- |
| signPlaces: box drawing and block elements take one place, other signs those of placesOf | places::box_drawing_and_block_elements_take_one_place |

## start-screen-keys.test.js (`src/keys/tests.rs`)

Recorded: `readKeys`, `flushKeys` (`read_keys_answers_as_node`, `flush_keys_answers_as_node`).

| Case | Rust test |
| --- | --- |
| readKeys: the named keys | keys::tests::the_named_keys |
| readKeys: a typed sign is a key of its own, also a wide one or one of two UTF-16 units | keys::tests::a_typed_sign_is_a_key_of_its_own |
| readKeys: other control signs give nothing | keys::tests::other_control_signs_give_nothing |
| readKeys: an arrow that comes in two or three pieces is one key | keys::tests::an_arrow_in_pieces_is_one_key |
| readKeys: the start of a sequence waits in the state, and nothing else | keys::tests::the_start_of_a_sequence_waits_in_the_state |
| flushKeys: a lone esc after the wait is esc, the start of a sequence is dropped | keys::tests::after_the_wait_a_lone_esc_is_esc_and_the_start_of_a_sequence_is_dropped |
| readKeys: two escs in a row: the first is esc, the second waits | keys::tests::two_escs_the_first_is_esc_the_second_waits |
| readKeys: esc before a control sign or a sign past ASCII is esc, and that sign is read anew | keys::tests::esc_before_a_control_sign_or_a_sign_past_ascii_is_esc |
| readKeys: esc and a printable sign, as Alt and that sign, is dropped whole | keys::tests::esc_and_a_printable_sign_is_dropped_whole |
| readKeys: unknown sequences are dropped whole | keys::tests::unknown_sequences_are_dropped_whole |
| readKeys: a sequence broken by a sign outside it is dropped, and that sign is read anew | keys::tests::a_broken_sequence_is_dropped_and_the_sign_read_anew |
| readKeys: an unfinished sequence longer than the limit is dropped, and reading starts anew | keys::tests::a_sequence_longer_than_the_limit_is_dropped |
| readKeys: a paste gives one key with its text, no control sign, also when its marks come in pieces | keys::tests::a_paste_is_one_key_with_its_text |
| readKeys: a chunk of one Ctrl-C alone ends a paste without its end mark, and is ctrl-c | keys::tests::a_ctrl_c_alone_ends_a_paste |
| readKeys and flushKeys do not change the state given | the signature: both take `&State` |
| readKeys without a state starts from KEYS_START | keys::tests::read_keys_answers_as_node (`State::default()`) |
| readKeys: a paste that never ends keeps only its first 70000 signs | keys::tests::a_paste_that_never_ends_keeps_only_its_first_70000_units |

## start-screen-state.test.js (`src/state/tests.rs`)

Recorded: `summaryOf` (`summary_of_answers_as_node`).

| Case | Rust test |
| --- | --- |
| a new state: empty, following the log, nothing selected | state::tests::a_new_state_is_empty_and_follows_the_log |
| setTargets: each target once, by project and name; texts are cleaned | state::tests::set_targets_keeps_each_target_once_and_cleans_its_texts |
| applyEntry: opening, up, recovered, reconnect, skipped and down set the status and the texts | state::tests::an_entry_sets_the_status_and_the_texts |
| applyEntry: warn and review lines stand only for a target that has no word beyond opening | state::tests::warn_and_review_stand_only_for_a_target_with_no_word_beyond_opening |
| applyEntry: an unknown target of a status line is added, any other line of an unknown target is ignored; texts are cleaned | state::tests::an_unknown_target_of_a_status_line_is_added |
| summaryOf: the counts of the header | state::tests::the_header_counts |
| addRow: rows are kept in order, cleaned, one line; a row with a kept id is changed in place | state::tests::rows_are_kept_cleaned_in_order_and_changed_in_place |
| addRow: only the last KEPT_ROWS rows are kept | state::tests::only_the_last_rows_are_kept |
| fresh lines: counted while paused, and with a search only the rows that match | state::tests::fresh_lines_are_counted_while_paused |
| setFollow: on goes to the newest row; off keeps the newest row selected | state::tests::follow_on_goes_to_the_newest_row_and_off_keeps_it |
| moveLog: up pauses, down to the end follows again, moves stop at the ends, an empty log stays | state::tests::moves_in_the_log |
| moveLog and selectedRow: a selected id that is gone selects the last row; the search narrows the rows | state::tests::a_selected_id_that_is_gone_selects_the_last_row |
| search: any case, over the whole row; empty shows all | state::tests::a_search_is_in_any_case_over_the_whole_row |
| selectIdStart: the newest visible row whose id starts with the characters, and it pauses; false when none | state::tests::select_id_start_takes_the_newest_shown_row |
| windowFor: follows the end while following, else keeps the selection in view | state::tests::the_window_follows_the_end_or_keeps_the_selection_in_view |
| table: moves stop at the ends; the selected target; focus and the table switch | state::tests::moves_in_the_table_and_the_focus |

## start-screen-view.test.js (`src/view/tests.rs`; recorded: `placesIn`, `fit`, `tableLines`, `boxOver`, `wrapText`; random states against Node: `tests/pictures.rs`)

| Case | Rust test |
| --- | --- |
| placesIn and fit: places by placesOf, the cut has an ellipsis in its last place | view::tests::places_and_the_cut |
| wrapText: lines of at most the width, at the signs, every line of the text kept | view::tests::wrap_keeps_every_line_of_the_text |
| tableLines: header, one row per target, columns as wide as their longest text, the selected row marked and in reverse video | view::tests::the_table_has_a_header_and_a_row_per_target |
| tableLines: without any description the column is left out; long names are cut; rows are cut at the columns | view::tests::the_table_cuts_long_texts_and_leaves_out_an_empty_column |
| screenLines: header, table, divider, the last rows of the log, right-hand divider and the bar of the log | view::tests::a_screen_has_header_table_log_divider_and_bar |
| screenLines: the table has the focus, its bars and its selected row; the log shows no selected row | view::tests::a_focused_table_has_its_bar_and_the_selected_row |
| screenLines: the bottom line is the question or input of the mode, else the note, else the bar | view::tests::the_bottom_line_is_the_mode_else_the_note_else_the_bar |
| screenLines: the divider tells paused lines and the search; a hidden or empty table leaves the room to the log | view::tests::the_divider_and_a_hidden_table |
| screenLines: a table of many targets takes at most half of the rows, follows the selection and tells the rest | view::tests::a_long_table_takes_at_most_half_and_follows_the_selection |
| screenLines: the log scrolls to keep the selected row, with its > and reverse video | view::tests::the_log_scrolls_to_keep_the_selected_row |
| screenLines: a search match is in reverse video, in any case, every place of it; the text is the same | view::tests::a_search_match_is_in_reverse_video |
| screenLines: a row whose lower case has another length is shown without highlight | view::tests::a_row_whose_lower_case_has_another_length_is_not_highlighted |
| screenLines: no row is wider than the columns, whatever the size, wide signs and long texts | view::tests::no_row_is_wider_than_the_columns |
| screenLines: a text with escape codes shows no raw code; the only codes are reverse and reset | view::tests::a_text_with_escape_codes_shows_no_raw_code |
| boxOver: rounded corners, the title in the top line, the keys in the bottom line; a text that fits has no bar and no count | view::tests::a_box_has_rounded_corners_the_title_on_top_and_the_keys_below |
| boxOver: a text longer than the box has a bar in the right edge and the place in the top line | view::tests::a_text_longer_than_the_box_has_a_bar_and_the_place_on_top |
| boxOver: the bar is as long as the part in view, and touches an end only when the text is there | view::tests::the_bar_is_as_long_as_the_part_in_view_and_touches_an_end_only_there |
| boxOver: a narrow box has fewer words in its bottom line, a count that does not fit is left out, a long title is cut | view::tests::a_narrow_box_has_fewer_words_and_leaves_out_a_count_that_does_not_fit |
| boxOver: the smallest screen is 20 columns by 5 rows; a smaller one shows the screen as it is | view::tests::the_smallest_screen_of_a_box_is_20_by_5 |
| boxOver: as many rows above the box as below it, one more below when they are odd | view::tests::a_box_has_as_many_rows_above_as_below |
| boxOver with colour: the screen behind is dimmed, without its own codes, also beside a box that is at most 100 wide | view::tests::with_colour_the_screen_behind_a_box_is_dimmed |
| boxOver: wide signs keep the edges of the box in their places, in the text and behind the box | view::tests::wide_signs_keep_the_edges_of_a_box_in_their_places |
| the keys bars: v view and c connect in all three, and the box has its own keys | view::tests::the_keys_bars |
| a window too narrow for a keys bar gets its short form, so that every key fits in 80 places | view::tests::a_narrow_window_gets_the_short_bar |
| screenLines with colour: every key of a bar in bold cyan, q in bold red, the words plain, the same text | view::tests::every_key_of_a_bar_is_painted |
| screenLines: a cut bar is the cut plain text, and a key that the cut touched stays plain | view::tests::a_cut_bar_keeps_a_cut_key_plain |
| screenLines: a question, a note, a search and an id input on the bottom line stay plain, also with a box open | view::tests::a_question_a_note_and_an_input_stay_plain |

## start-screen-term.test.js (`src/term/tests.rs`, with the grid of `src/testing.rs`; recorded: `fitRow`; random rows against Node: `tests/pictures.rs`)

| Case | Rust test |
| --- | --- |
| fitRow: cut at the columns, only reverse and reset kept, other codes dropped and signs written out | term::tests::fit_row_cuts_at_the_columns_and_keeps_only_known_codes |
| open and close: the full screen and raw input come back, also when closed twice | term::tests::open_and_close_give_the_full_screen_and_raw_input_back |
| open: once only; a failed open puts everything back and throws | term::tests::open_once_only_and_a_failed_open_puts_everything_back |
| size: the size of the output, 80 by 24 when it has none | term::tests::the_size_is_that_of_the_output |
| draw: rows are placed by number, only changed rows are written, the pace is kept | term::tests::rows_are_placed_by_number_and_the_pace_is_kept |
| draw: a write that throws ends the screen, the paced one too | term::tests::a_write_that_fails_ends_the_screen_the_paced_one_too |
| keys: given to onKey; a lone esc waits and is given after its time; more input cancels the wait | term::tests::a_lone_esc_waits_and_more_input_cancels_the_wait |
| keys: a handler that throws ends the screen; later keys of the chunk are not given | a handler of Rust cannot throw; that no key follows the end: term::tests::the_end_of_the_input_and_errors_of_the_streams_end_the_screen, lib (controller) |
| end of the input and errors of the streams end the screen | term::tests::the_end_of_the_input_and_errors_of_the_streams_end_the_screen |
| signals: SIGINT goes to onSignal, SIGTERM and SIGHUP end the screen | term::tests::sigterm_and_sighup_end_the_screen_and_sigint_is_the_callers |
| the exit of the process and a crash close the screen without a call to onEnd | term::tests::a_dropped_screen_gives_the_terminal_back (Drop; no end is told) |
| resize: the caller is told the size and every row is drawn again | term::tests::a_resize_draws_every_row_again |
| SIGCONT: raw mode and the modes are set again and every row is painted again | term::tests::after_a_stop_raw_mode_and_the_modes_are_set_again |
| close: each step is tried, a terminal that is gone does not stop the rest | term::tests::a_terminal_that_is_gone_does_not_stop_the_close |
| the real clock is the default: a held draw is written after the pace, a lone esc after its time | `Term` has no clock of its own; the controller, which has, is tested in `lib` |
| fitRow: box drawing and block signs take one place each, as the full screen draws them | term::tests::box_signs_take_one_place_each |
| page: the normal screen for plain lines, whole however long they are; back paints the full screen again | term::tests::a_page_shows_plain_lines_whole_and_back_paints_again |
| page: a close during it leaves the lines alone, and before or after the full screen it is nothing | term::tests::a_page_is_nothing_before_and_after_the_full_screen |
| page: a write that throws ends the screen, on the way to it and on the way back | term::tests::a_write_that_fails_ends_the_screen_on_the_way_to_a_page_and_back |
| page: a paste on the page comes as a paste, not as keys | term::tests::a_paste_on_the_page_comes_as_a_paste |
| page: back paints every row again, with no resize and no SIGCONT in between | term::tests::back_paints_every_row_again |
| page: after back, a SIGCONT writes the modes of the full screen and a close leaves it | term::tests::after_back_a_stop_writes_the_modes_and_a_close_leaves |
| page: a close whose write throws, with the page shown, still turns raw mode off | term::tests::a_close_with_the_page_shown_whose_write_fails_turns_raw_mode_off |

## start-screen-connect.test.js (`src/connect.rs`; recorded: `connectLines`)

| Case | Rust test |
| --- | --- |
| connectLines: the web page, this machine, and the command that serves other machines | connect::tests::the_web_page_this_machine_and_other_machines |
| connectLines: without --view the first line says so, and a page that has ended says ended | connect::tests::without_view_and_after_the_page_ended |
| connectLines: the command for other machines has the flags of the projects of this start | connect::tests::the_flags_of_the_projects_of_this_start |

## start-screen-boxes.test.js (`src/boxes/tests.rs`; recorded: `rowBox`, `targetBox`. A status of a target is one of five words here, so the recorded calls with another text as status have that line made up in the test)

| Case | Rust test |
| --- | --- |
| rowBox: the row of a DOWN or UP line has the reason, the text that -v would print, also without it | boxes::tests::the_row_of_a_down_or_up_line_has_the_reason_also_without_v |
| rowBox: a finished call, with its status, exit code, duration, command, rule, review and sizes | boxes::tests::a_finished_call |
| rowBox: the rule text comes from ruleText; a rule without ruleAt shows as it is; the project shows with several | boxes::tests::the_rule_text_and_the_project |
| rowBox: a STARTED row shows what it has so far: no exit, no duration, no sizes | boxes::tests::a_started_row_shows_what_it_has_so_far |
| rowBox: a refused call shows DENIED and its reason, never an exit code | boxes::tests::a_refused_call |
| rowBox: a review reason, or model approved when there is none; a plain value is not a review | boxes::tests::a_review_reason_or_model_approved |
| rowBox: an exit code that is not 0 is shown with the status; no exit code gives none; sizes of one stream only | boxes::tests::exit_codes_and_sizes |
| rowBox: an event without a call (a log line that is no call) shows its whole text | boxes::tests::a_line_that_is_no_call_shows_its_whole_text |
| rowBox: a line that a target said, and a row without an entry | boxes::tests::a_said_line_and_a_row_without_an_entry |
| rowBox: a text with escape codes never shows raw, not in the title, the command, the reason or the review | boxes::tests::a_row_box_never_shows_a_raw_code |
| targetBox: the status, the reason, the description and what is allowed | boxes::tests::a_target_box_has_status_reason_description_and_what_is_allowed |
| targetBox: the fields of the web page and the allow and block rules of a known target | boxes::tests::a_known_target_has_its_fields_and_rules |
| targetBox: a target that is not valid shows its status and its fields as set, no rules | boxes::tests::a_target_that_is_not_valid_has_no_rules |
| targetBox: no host, URL, user, token, command or connection of a target, whatever the kind | boxes::tests::no_connection_of_a_target_is_shown |
| targetBox: a text with escape codes never shows raw: name, kind, status, reason, description | boxes::tests::a_target_box_never_shows_a_raw_code |
| the boxes on the screen: wrapped, drawn over the screen, no raw code in any line | boxes::tests::the_boxes_on_the_screen_show_no_raw_code |

## start-screen-control.test.js (`src/tests.rs`; random states of the drawing against Node: `tests/pictures.rs`)

| Case | Rust test |
| --- | --- |
| the main screen: header, table, divider, log rows with the newest selected, the divider text and the keys | tests::the_main_screen |
| a row longer than the window is cut with an ellipsis, and the screen redraws at the new size | tests::a_long_row_is_cut_and_a_resize_draws_again |
| tab moves the selection between the table and the log, each with its bar; the secret key shows only for a missing secret | tests::tab_moves_between_table_and_log |
| t hides and shows the table; with it hidden tab does nothing | tests::t_hides_and_shows_the_table |
| ${name} during a scroll up: the rest of that scroll moves nothing, the newest row stays selected | tests::follow_during_a_scroll_up_ends_that_scroll |
| f during a scroll that has not reached the top goes to the newest row too, and f that pauses holds no up back | tests::follow_in_a_scroll_below_the_top_and_f_that_pauses |
| up pauses the log and counts the new rows; f and End follow again; PgUp, PgDn and Home move | tests::up_pauses_and_f_and_end_follow_again |
| search: only rows that contain the text, any case, over the whole row, with the match marked; enter keeps it, esc clears it | tests::search_keeps_only_the_rows_with_the_text |
| g goes to the newest row whose id starts with the characters typed, and says when there is none | tests::g_goes_to_a_row_by_the_start_of_its_id |
| g with a search on: a row that the search hides is not found | tests::g_does_not_find_a_row_that_the_search_hides |
| the log keeps the last 5000 rows: the id of a row that is gone is not found | tests::the_id_of_a_row_that_is_gone_is_not_found |
| v on a log row opens a box with the call, scrolls, closes with esc, and a STARTED row updates in it | tests::v_opens_the_box_of_a_row_and_a_started_row_updates_in_it |
| v on a row that is no longer kept says so; v on an empty log does nothing | tests::v_on_a_row_that_is_gone_says_so_and_on_an_empty_log_does_nothing |
| v on a target opens its box: the status and reason, never a connection | tests::v_on_a_target_opens_its_box_with_no_connection |
| r reconnects a target that is down at once, asks for one that is up, and shows what the command answers | tests::r_reconnects_and_asks_for_a_target_that_is_up |
| r says so when the project of the target has no running start, and when the reconnect throws | tests::r_says_so_without_a_start_and_when_the_reconnect_fails |
| s asks for the secret on the bottom line, typed hidden, saves it, reconnects, and the value is nowhere | tests::s_asks_hidden_saves_and_reconnects |
| s: an empty answer, a cancelled one and an error of the store change nothing and say why | tests::s_with_no_answer_or_a_store_error_changes_nothing |
| s without a start behind the target says so and asks nothing | tests::s_without_a_start_behind_the_target_asks_nothing |
| secretVarOf: only a target skipped for a missing secret with a plain name | tests::only_a_missing_secret_with_a_plain_name_can_be_typed, tests::secret_var_of_answers_as_node |
| q asks before it stops; y gives the terminal back and stops start as Ctrl-C does; n and any other key go on | tests::q_asks_before_it_stops |
| Ctrl-C stops at once from any mode, and the signal of the driver does the same | tests::ctrl_c_stops_from_any_mode_and_so_does_sigint |
| the terminal ends on its own: the screen closes and start is told, but for a signal that start hears itself | tests::a_terminal_that_ends_on_its_own_closes_the_screen_and_tells_start, tests::the_screen_ends_when_its_input_does |
| a terminal that cannot be opened is an error, and nothing is left open | tests::a_terminal_that_cannot_be_opened_is_an_error |
| open twice opens once; close twice closes once, and the rows go to the normal screen again | tests::open_and_close_once_and_then_the_rows_go_to_the_normal_screen |
| the terminal of the questions: the real one before the screen opens, the bottom line while it shows, the real one again after | tests::the_questions_go_to_the_real_terminal_before_and_after_the_screen |
| a question that no real terminal can ask: canAsk is false and stopped too | tests::a_question_no_real_terminal_can_ask |
| a prompt holds only its text: a long secret is cut at the limit and never shown | tests::a_long_secret_is_cut_at_the_limit_and_never_shown |
| the table follows the entries: opening, up with its count, warn and review, skipped, down, recovered, a target of no list | tests::the_table_follows_the_entries |
| a leak test: a target with a URL, host and token, and agent text with escape codes: none of it is shown raw | tests::nothing_of_a_connection_or_an_escape_code_is_shown |
| the screen is only for lines: a note without a newline waits for its end, and an empty line is dropped | tests::a_piece_of_a_line_waits_for_its_end |
| the rows of the stream views count as lines of the screen too, and a call that ended long ago has no STARTED row to take | tests::a_line_of_a_stream_and_a_started_row_that_is_gone |
| a start that is still opening: the table follows, and nothing is drawn before the screen is open | tests::nothing_is_drawn_before_the_screen_is_open |
| an empty table: its keys do nothing; up moves back; the box of a target that has no start behind it still shows its status | tests::an_empty_table_and_a_target_with_no_start_behind_it |
| a result that comes without an entry of its own keeps the entry of the STARTED row | tests::a_result_without_an_entry_keeps_that_of_the_started_row |
| the real driver and the real timers: the screen opens on the streams it is given and q then y stops start | tests::the_screen_reads_its_keys_and_draws_on_its_own (with the real `Input` and `Rows`: tests/through_start.rs) |
| a paste goes into a secret prompt or a search, and nowhere else | tests::a_paste_goes_into_a_secret_or_a_search_and_nowhere_else |
| while the screen shows, the terminal can always ask; a resize of the driver redraws | tests::the_questions_go_to_the_real_terminal_before_and_after_the_screen, tests::a_turn_taken_before_the_screen_opened_asks_where_the_screen_is |
| a question block that fails does not hold the next one | tests::one_turn_at_a_time_and_the_opening_line_waits_for_it (a turn ends when it is dropped, however its work ended) |
| a search is cut at 200 signs, typed or pasted | tests::a_search_is_cut_at_200_units |
| a question inside ctrlCCancels: beforeBlock is told once at the first question, and the stop of the scope cancels it | tests::in_ctrl_c_cancels_the_wait_is_told_once_and_the_stop_cancels |
| say: a line of a program is a row of the log while the screen shows, a line of the normal screen before, cleaned | tests::say_is_a_row_while_the_screen_shows_and_a_line_before |
| colours: the status of a row of the log and of the table is written in colour as plain start writes it, but not with NO_COLOR; the selected row stays reverse | tests::the_status_of_a_row_is_in_colour_but_not_with_no_color |
| a scope that already ended counts for nothing, and a stop that fired before the first question is not told as a wait | tests::a_scope_that_ended_counts_for_nothing |
| v closes the box of a row and the box of a target, as esc does, and the bottom line shows the keys of the box | tests::v_and_esc_close_both_boxes |
| a question over a box keeps the bottom line, and the box and its keys come back | tests::a_question_over_a_box_and_the_box_comes_back |
| colours: the keys of the bar are in colour, but not with NO_COLOR or TERM=dumb | tests::the_keys_of_the_bar_are_in_colour_but_not_with_no_color_or_dumb |
| c opens the page of what an agent and a browser need, in the table and in the log; enter, esc and c go back | tests::c_opens_the_page_and_enter_esc_and_c_go_back |
| c: the key of the page is painted as those of the bar | tests::the_key_of_the_page_is_painted |
| c is a letter where text is typed, and nothing in a box or a question | tests::c_is_a_letter_where_text_is_typed |
| the page of c: rows that come meanwhile are on the screen after it, a question ends it, and Ctrl-C stops | tests::rows_and_questions_end_the_page |
| the page of c: when the way back ends the screen, the question that ended the page is cancelled | tests::a_way_back_that_ends_the_screen_cancels_the_question |
| a box scrolls by a row, by the rows in view, to the end and back; the list and the log behind stay where they are | tests::a_box_scrolls_by_a_row_by_the_rows_in_view_and_to_its_ends |
| PgUp and PgDn move a box by the rows it shows, so that no line is passed over | tests::pgup_and_pgdn_move_a_box_by_the_rows_it_shows |
| a resize with a box open cuts its text anew and keeps the place; a screen too small for it shows no box, and v closes it | tests::a_resize_cuts_the_text_of_a_box_anew_and_a_small_screen_shows_none |
| the keys bar under a box words the keys as the bottom line of the box does | tests::the_keys_bar_under_a_box_words_the_keys_as_the_box_does |
| a log that grows behind an open box leaves its text where it is | tests::a_log_that_grows_behind_a_box_leaves_its_text_where_it_is |
| after a box, a scroll to the top of the log and f still selects the newest row | tests::after_a_box_f_still_selects_the_newest_row |
| a box dims the screen behind it with colour, and not with NO_COLOR or TERM=dumb | tests::a_box_dims_the_screen_behind_it_with_colour_only |
| the box of a target with a long rule list, scrolled to the middle, on 80 by 24 | tests::the_box_of_a_target_with_a_long_rule_list_scrolled_to_the_middle |
| the box of a row of the log, short, with no bar | tests::the_box_of_a_row_of_the_log_short_with_no_bar |
| the box of the same target on 80 by 24 and on 40 by 12 | tests::the_box_of_the_same_target_on_80_by_24_and_on_40_by_12 |

## start-screen.test.js (the controller with a real `start`)

| Case | Rust test |
| --- | --- |
| smoke: the screen | tests/through_start.rs: the_screen_opens_when_start_is_ready_and_r_reconnects |

## start-interactive-cli.test.js (the program)

| Case | Rust test |
| --- | --- |
| --interactive with --log-format is a usage error, and so is a start without a terminal or with TERM=dumb | **Root** `ksproxy/tests/start_interactive.rs`: interactive_needs_a_terminal_and_has_no_log_format |
| -i is the short form of --interactive, for start only: the same answers, and the other commands answer -i as before | **Root** `ksproxy/tests/start_interactive.rs`: i_is_the_short_form_for_start_only |
| start --interactive: the normal screen first, the full screen once ready, the terminal given back at Ctrl-C, CLOSING after it | **Root** `ksproxy/tests/start_interactive.rs`: the_normal_screen_first_then_the_full_one_and_closing_after_it |
| start --interactive through startMany: the screen opens once, q then y stops it | **Root** `ksproxy/tests/start_interactive.rs`: through_start_many_the_screen_opens_once_and_q_then_y_stops |
| a terminal that cannot be used makes start end with the reason and exit 1 | tests::a_terminal_that_cannot_be_opened_is_an_error (on a real terminal raw mode cannot be made to fail; the exit of `start` is that of `ksp-start`) |
| what start tells the screen: the validated target of a name it has, nothing for one it has not, and the reconnect handle | **Root** `ksproxy/tests/start_interactive.rs`: the_screen_has_the_target_and_the_command_for_this_machine (what of it shows on the screen; the calls themselves are of `ksp-start`) |
| start -i --view of a named project: c shows the address of its page, the command for this project and the expose line, and ended once the page has ended | **Root** `ksproxy/tests/start_interactive.rs`: c_shows_the_page_of_view_and_the_lines_of_a_named_project; `ended`: tests::c_opens_the_page_and_enter_esc_and_c_go_back |
| start -i --all-projects --view: c shows the page of every project, and no token | **Root** `ksproxy/tests/start_interactive.rs`: c_shows_the_page_of_every_project_and_no_token; `ended`: tests::c_opens_the_page_and_enter_esc_and_c_go_back |
| start --view of one project tells the screen the address of the page, and ended once the page ends by itself | tests::c_opens_the_page_and_enter_esc_and_c_go_back (the screen takes `Connect::Web` and `WebEnded`; that `start` sends them is of `ksp-start`) |
| start -i of a list of projects and of the default: c shows the expose line for those projects | **Root** `ksproxy/tests/start_interactive.rs`: c_shows_the_expose_line_of_a_list_of_projects_and_of_the_default |

## secret-texts.test.js (its screen part)

| Case | Rust test |
| --- | --- |
| secretVarOf: s is offered for a secret of the store, never for a variable of env | tests::s_is_offered_for_a_secret_of_the_store_and_never_for_a_variable_or_a_file |
| notSetName reads every text of a missing secret or variable, and no other text | of `ksp-base` (`refs::not_set_name`) |
| the web page: a missing secret of each new text, and a variable of env has nothing to set in the store | of the part web |

## The screen through the real `start` (`tests/through_start.rs`)

No case of Node of their own: they drive `Screen::new` with `ksp_start::start` and the stand-in ssh.

| What | Rust test |
| --- | --- |
| the screen opens once start is ready; `r` reconnects; the box; Ctrl-C | the_screen_opens_when_start_is_ready_and_r_reconnects |
| `s`: the secret and the passphrase of a new store are asked over the screen, saved, the target opens; `q` and `y` | s_saves_a_missing_secret_with_the_questions_over_the_screen |
| two questions of one block follow each other without the keys drawn between, as in Node | tests::a_question_that_follows_another_is_drawn_without_the_keys_between |
| a secret pasted at a hidden question or at `s` leaves no copy in the memory of the process (Linux; no case of Node; a paste without paste marks too, whose keys show only in a release build) | tests/wipe.rs: no_copy_of_a_pasted_secret_stays_after_its_question |
| the end while a box is open | the_end_while_a_box_is_open_gives_the_terminal_back |
| `Screen::new`, open, drop | the_screen_closes_and_drops_without_a_start |
| a browser login of a reconnect makes the store (a spawned task asks): Esc ends the question alone, UP, not remembered (test/reconnect-login.test.js, the same at Ctrl-C without a screen) | login::esc_at_the_passphrase_of_a_store_that_a_reconnect_makes_cancels_only_the_question |
| the same question, Ctrl-C: start stops, and nothing of the target is said, before CLOSING either | login::ctrl_c_at_the_passphrase_of_a_store_that_a_reconnect_makes_stops_start |
| the screen ends by its own fault (hang-up, a write that fails, a panic in a write) while that question is open: start ends | login::a_screen_that_ends_by_its_own_fault_at_that_question_ends_start |
| SIGTERM at the passphrase question before the screen opens: exit 0, no UP, the terminal back, no store, as Node | login::a_sigterm_at_the_passphrase_question_before_the_screen_opens_says_no_up |
| SIGTERM at the passphrase question on the bottom line: the same | login::a_sigterm_at_the_passphrase_question_on_the_bottom_line_says_no_up |
| a SIGTERM alone ends no question of the screen's terminal before it opens: the stop of start does | a_sigterm_alone_ends_no_question_of_the_screens_terminal |

## Beside Node 0.29.0 (`tests/beside_node.rs`)

Each version on a real terminal of its own, with the same keys; the screens are compared cell by cell with their colours, and at the end the normal screen, the modes and settings of the terminal and the exit code. Times and process ids are masked. Nothing is compared without Node 24 or without `src/`.

| What | Rust test |
| --- | --- |
| reconnect with `r` | a_reconnect_with_r |
| a secret and a new passphrase asked over the screen, `q` `y` | a_password_question_over_the_screen |
| the end with a box open | a_box_open_at_the_end |
| a stop (Ctrl-C, SIGINT, SIGHUP) at the log, table, search, id, row box, question, page of `c`, hidden table | a_stop_at_each_view |
| resizes, down to 20 by 8, while calls run | a_resize_while_calls_run |
| two projects (the order of the starts is not compared) | two_projects |
| the page of `c` | the_page_of_c |
| the box of a call with the text of its rule | the_box_of_a_call_with_its_rule |
| a terminal that is closed: exit code and log | a_terminal_that_is_closed |

The page of `c` with `--view` waits for `ksp_web::page`: the Root tests have it.

## What Node does with an error that nothing caught

| What | Rust test |
| --- | --- |
| a panic while it draws, or of the task of `r` or `s`: the terminal is back, the line `ksproxy: internal error` is written, `start` is told and ends | tests::a_panic_while_it_draws_gives_the_terminal_back_and_tells_start, tests::a_panic_of_a_task_of_r_tells_start, tests::a_screen_that_ends_well_has_not_failed |
| a terminal that nobody reads: `leave` has a limit, a stop ends start | tests::a_terminal_that_nobody_reads_holds_no_stop, tests::a_slow_terminal_loses_no_row, through_start: a_stop_ends_start_when_nobody_reads_the_terminal |

## Lines that no test runs

| Lines | Why |
| --- | --- |
| `lib.rs`, `state.rs`, `view.rs`: a `return`, `continue` or empty arm for a place in a list that is gone, or for a key or mode that cannot be there | the lists only grow, and the arms are what `match` asks for |
| `lib.rs`, `drive`: the channel of the signals closed | `ProcessSignals` lives as long as the screen |
