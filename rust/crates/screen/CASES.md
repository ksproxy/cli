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
| screenLines: more than 10 targets show 10 rows, with a bar in the last column and the range in the divider | view::tests::more_than_10_targets_show_10_rows_with_a_bar_and_the_count_in_the_divider |
| screenLines: the thumb of the list touches the top at the first row and the bottom at the last | view::tests::the_thumb_of_the_list_touches_the_top_at_the_first_row_and_the_bottom_at_the_last |
| screenLines: with 10 targets or fewer that all fit, the list is as before, with no bar and no range in the divider | view::tests::a_list_of_10_or_fewer_that_fit_has_no_bar_and_a_plain_divider |
| screenLines: the list takes at most half of the rows, and scrolls with its bar when not all targets fit | view::tests::the_list_takes_at_most_half_of_the_rows_and_scrolls_with_its_bar |
| screenLines: a row is cut one place earlier so that the bar does not cover its text | view::tests::a_row_is_cut_one_place_earlier_so_that_the_bar_does_not_cover_it |
| screenLines: with colour the bar is plain signs, and the status keeps its colour | view::tests::with_colour_the_bar_is_plain_and_the_status_keeps_its_colour |
| screenLines: a list that grows while the screen runs keeps the selection in view | view::tests::a_list_that_grows_while_the_screen_runs_keeps_the_selection_in_view |
| screenLines: the columns are as wide as the longest text of all targets, so they do not move while the list scrolls | view::tests::the_columns_do_not_move_while_the_list_scrolls |
| screenLines: the selected target is on the screen in a window of any height that shows a target | view::tests::the_selected_target_is_on_the_screen_in_a_window_of_any_height |
| screenLines: the hint of an input is dim with colour, plain without, and cut with the line | view::tests::the_hint_of_an_input_is_dim_with_colour_and_cut_with_the_line |
| popupWidth: 100 places, wider when a line needs it, never wider than the window | view::tests::popup_width_is_100_places_wider_when_a_line_needs_it |
| boxOver and boxKeys: a box with its own width and closing key, and a bar that paints that key | view::tests::a_box_with_its_own_width_and_closing_key |
| screenLines: the log scrolls to keep the selected row, with its > and reverse video | view::tests::the_log_scrolls_to_keep_the_selected_row |
| screenLines: a search match is in reverse video, in any case, every place of it; the text is the same | view::tests::a_search_match_is_in_reverse_video |
| screenLines: a row whose lower case has another length is shown without highlight | view::tests::a_row_whose_lower_case_has_another_length_is_not_highlighted |
| screenLines: no row is wider than the columns, whatever the size, wide signs and long texts | view::tests::no_row_is_wider_than_the_columns |
| screenLines: a text with escape codes shows no raw code; the only codes are reverse and reset | view::tests::a_text_with_escape_codes_shows_no_raw_code |
| boxOver: rounded corners, the title in the top line, the keys in the bottom line; a short text leaves the rest of the box blank, with no bar and no count | view::tests::a_box_has_rounded_corners_the_title_on_top_and_the_keys_below |
| boxOver: the box is 17 rows by 72 columns for a short and for a long text, in the middle of the screen | view::tests::a_box_of_v_is_17_rows_by_72_columns_for_a_short_and_a_long_text |
| boxRoom, boxScroll and boxInner: at most 15 lines of text in a box of 72 columns | view::tests::the_keys_of_a_box_say_what_fits_and_what_scrolls |
| boxOver: a smaller terminal makes the box smaller, and below 20 columns or 5 rows there is none | view::tests::a_smaller_terminal_makes_the_box_of_v_smaller_and_below_20_by_5_there_is_none |
| boxOver: the box of a is as high as its text and as wide as it is told, as before | view::tests::a_box_that_grows_is_as_high_as_its_text_and_as_wide_as_told |
| boxOver: a text longer than the box has a bar in the right edge and the place in the top line | view::tests::a_text_longer_than_the_box_has_a_bar_and_the_place_on_top |
| boxOver: the bar is as long as the part in view, and touches an end only when the text is there | view::tests::the_bar_is_as_long_as_the_part_in_view_and_touches_an_end_only_there |
| boxOver: a narrow box has fewer words in its bottom line, a count that does not fit is left out, a long title is cut | view::tests::a_narrow_box_has_fewer_words_and_leaves_out_a_count_that_does_not_fit |
| boxOver: the smallest screen is 20 columns by 5 rows; a smaller one shows the screen as it is | view::tests::the_smallest_screen_of_a_box_is_20_by_5 |
| boxOver: as many rows above the box as below it, one more below when they are odd | view::tests::a_box_has_as_many_rows_above_as_below |
| boxOver with colour: the screen behind is dimmed, without its own codes, also beside a box that is at most 72 wide | view::tests::with_colour_the_screen_behind_a_box_is_dimmed |
| boxOver: wide signs keep the edges of the box in their places, in the text and behind the box | view::tests::wide_signs_keep_the_edges_of_a_box_in_their_places |
| the keys bars: ? more stands before q quit, h, a, r and s are in the box of ?, and a box has its own keys | view::tests::the_keys_bars |
| a window too narrow for a keys bar gets its short form, so that every key fits: the log bar from 61 places, the table bar from 41 | view::tests::a_window_too_narrow_for_a_bar_gets_its_short_form |
| screenLines with colour: every key of a bar in bold cyan, q in bold red, the words plain, the same text | view::tests::every_key_of_a_bar_is_painted |
| screenLines: a cut bar is the cut plain text, and a key that the cut touched stays plain | view::tests::a_cut_bar_keeps_a_cut_key_plain |
| screenLines: a question, a note, and a search on the bottom line stay plain, also with a box open | view::tests::a_question_a_note_and_an_input_stay_plain |
| the line under a list that scrolls: the range, then the counts of up and down | view::tests::the_line_under_a_list_that_scrolls_has_the_range_then_the_counts |
| the line under a list that fits: the counts without a range, both also when 0 | view::tests::the_line_under_a_list_that_fits_has_the_counts_without_a_range |
| the line under the list counts as the top line does: skipped, opening and warn are neither up nor down | view::tests::skipped_opening_and_warn_are_neither_up_nor_down_under_the_list |
| the counts under the list follow a target that goes down and comes back | view::tests::the_counts_under_the_list_follow_a_target_that_goes_down_and_comes_back |
| a narrow window: the up count goes first, then the range, the down count stays longest, then it is cut | view::tests::a_narrow_window_drops_the_up_count_then_the_range_and_then_cuts |
| with colour: up in green and down in red when above 0, else plain, the same text | view::tests::with_colour_up_is_green_and_down_is_red_when_above_0 |
| the line under the list is never wider than the columns, from 10 to 140 | view::tests::the_line_under_the_list_is_as_wide_as_the_columns_with_and_without_colour |
| a hidden table and a screen without targets have the plain line | view::tests::a_hidden_table_and_a_screen_without_targets_have_the_plain_line |
| every kind of ksproxy declares the glyph of its logo, and the ports of the owner have one | view::tests::the_table_of_logos_holds_just_those_of_src, view::tests::every_logo_takes_one_place |
| tableLines: the logo, a blank, a space and the letters; a kind you define has three blanks before the letters | view::tests::the_logo_stands_before_the_letters_and_a_kind_without_one_has_a_blank |
| tableLines: the column of a kind you define stands in line also when no kind in the list has a logo | view::tests::the_column_of_an_own_kind_stands_in_line_without_any_logo_in_the_list |
| tableLines with colour: the status keeps its colour after a logo of two code units | view::tests::the_status_keeps_its_colour_after_a_logo_of_two_code_units |
| screenLines: the logos stand only in the list of targets, also without colour, and no line is too wide | view::tests::the_logos_stand_only_in_the_list_of_targets_and_no_line_is_too_wide |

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

## start-screen-connect.test.js (`src/connect.rs`; recorded: `connectLines`)

| Case | Rust test |
| --- | --- |
| connectLines: the web page, this machine, and the command that serves other machines, each value on a line of its own | connect::tests::each_value_on_a_line_of_its_own |
| connectLines: without --view the web page says so, and a page that has ended says ended | connect::tests::without_view_and_after_the_page_ended |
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
| /# goes to the newest row whose id starts with the characters typed, and says when there is none | tests::hash_goes_to_the_newest_row_whose_id_starts_with_the_characters_typed |
| backspace over the # is a text search again | tests::backspace_over_the_hash_is_a_text_search_again |
| a # that is not first is text, also in a kept search opened again | tests::a_hash_that_is_not_first_is_text_also_in_a_kept_search |
| a paste works like typing: an id after the #, or a pasted # and id into the empty line | tests::a_paste_works_like_typing_an_id |
| the empty search line says the two ways, until the first character | tests::the_empty_search_line_says_the_two_ways_until_the_first_character |
| the key g does nothing | tests::the_key_g_does_nothing |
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
| a opens the box of what an agent and a browser need, in the table and in the log; a and Esc close it | tests::a_opens_the_box_to_connect_and_a_and_esc_close_it |
| c does nothing on the screen | tests::c_does_nothing_on_the_screen |
| a is a letter where text is typed, and nothing in a box of v or a question | tests::a_is_a_letter_where_text_is_typed_and_nothing_in_a_box_or_a_question |
| the box of a: the page that ends while it is open says ended there | tests::the_box_of_a_says_ended_when_the_page_ends_while_it_is_open |
| the box of a: as wide as the window needs, past 100 columns, and a line that does not fit is cut with …, never wrapped | tests::the_box_of_a_is_as_wide_as_the_window_needs_and_cuts_a_long_line |
| popupWidth: the box of a is 100 places wide in a wider window, also with short lines | tests::the_box_of_a_is_100_wide_in_a_wide_window_also_with_short_lines |
| the box of a: longer than the window it scrolls as the box of v does, and a window too small for a box shows none | tests::the_box_of_a_scrolls_and_a_small_window_shows_none |
| the box of a: rows that come meanwhile are on the screen after it, a question takes its place until the answer, and Ctrl-C stops | tests::a_question_takes_the_place_of_the_box_of_a_until_the_answer |
| in the list PgUp and PgDn move by the rows it shows, Home and End to the first and the last target | tests::in_the_list_pages_home_and_end_move_the_selection |
| the list keys do nothing without a target, and in the log PgUp, Home and End still move the log | tests::the_list_keys_do_nothing_without_a_target_and_the_log_keeps_its_keys |
| t hides a long list with its bar and shows it again with the selection, and v opens the box of the chosen target | tests::t_hides_a_long_list_and_v_opens_the_box_of_the_chosen_target |
| a box scrolls by a row, by the rows in view, to the end and back; the list and the log behind stay where they are | tests::a_box_scrolls_by_a_row_by_the_rows_in_view_and_to_its_ends |
| PgUp and PgDn move a box by the rows it shows, so that no line is passed over | tests::pgup_and_pgdn_move_a_box_by_the_rows_it_shows |
| a resize with a box open cuts its text anew and keeps the place; a screen too small for it shows no box, and v closes it | tests::a_resize_cuts_the_text_of_a_box_anew_and_a_small_screen_shows_none |
| the keys bar under a box words the keys as the bottom line of the box does | tests::the_keys_bar_under_a_box_words_the_keys_as_the_box_does |
| a log that grows behind an open box leaves its text where it is | tests::a_log_that_grows_behind_a_box_leaves_its_text_where_it_is |
| after a box, a scroll to the top of the log and f still selects the newest row | tests::after_a_box_f_still_selects_the_newest_row |
| a box dims the screen behind it with colour, and not with NO_COLOR or TERM=dumb | tests::a_box_dims_the_screen_behind_it_with_colour_only |
| the box of a target with a long rule list, scrolled to the middle, on 80 by 24 | tests::the_box_of_a_target_with_a_long_rule_list_scrolled_to_the_middle |
| the box of a row of the log, short: the same size, with blank lines and no bar | tests::the_box_of_a_row_of_the_log_short_is_of_the_same_size_with_blank_lines |
| the box of the same target on 80 by 24 and on 40 by 12 | tests::the_box_of_the_same_target_on_80_by_24_and_on_40_by_12 |
| ? in the log opens the box more in the middle, dimmed behind, with h and a; ? and Esc close it with nothing done | tests::the_key_of_more_opens_its_box_with_h_and_a_and_it_and_esc_close_it_with_nothing_done |
| the box of ? is as wide as its longest line, in the middle of the screen | tests::the_box_of_more_is_as_wide_as_its_longest_line_in_the_middle_of_the_screen |
| the box of ? in the table names r, and s only for a target that waits for a secret | tests::the_box_of_more_in_the_table_names_r_and_s_only_for_a_target_that_waits_for_a_secret |
| ? in the log names no r and no s; ? in an empty table names no r | tests::the_box_of_more_in_the_log_and_of_an_empty_table_names_no_r_and_no_s |
| h, a and r in the box of ? close it and do what the key does from the screen | tests::h_a_and_r_in_the_box_of_more_close_it_and_do_what_the_key_does |
| s in the box of ? closes it and asks for the secret | tests::s_in_the_box_of_more_closes_it_and_asks_for_the_secret |
| any other key in the box of ? is nothing, r and s too while the box does not name them | tests::any_other_key_in_the_box_of_more_is_nothing |
| ? does nothing in another box or a question, and is a letter where text is typed | tests::the_key_of_more_does_nothing_in_another_box_or_a_question_and_is_a_letter_where_text_is_typed |
| the box of ? in a small window: cut with …, scrolled, none below 20 by 5 | tests::the_box_of_more_in_a_small_window_is_cut_and_scrolls_and_below_20_by_5_is_none |

## start-screen-history.test.js, the cases of the key `h` (`src/tests/earlier.rs`)

The cases of `earlierRows` are of the leaf history, those of `bare` and `lastRows` of the leaf log.

| Case | Rust test |
| --- | --- |
| h puts the earlier rows of the log file above the rows of this run, and selects the marker line between them | tests::earlier::h_puts_the_earlier_rows_above_and_selects_the_marker; from a log file: from_the_log_h_shows_the_rows_of_the_log_file |
| h again takes the earlier rows away, and the screen is as before | tests::earlier::h_again_takes_them_away_and_the_screen_is_as_before |
| h again from an earlier row gives back the paused row that was selected before | tests::earlier::h_again_from_an_earlier_row_gives_back_the_paused_row |
| h again from a row of this run keeps that row | tests::earlier::h_again_from_a_row_of_this_run_keeps_that_row |
| only entries written before this start began are earlier rows | tests::earlier::from_the_log_h_shows_the_rows_of_the_log_file |
| the walk up from the marker: up and PgUp, Home, and End follows the newest row again | tests::earlier::the_walk_up_from_the_marker |
| the marker is in the middle of the window, earlier rows above it and this run below | tests::earlier::the_marker_is_in_the_middle_of_the_window |
| while the history shows, new rows arrive below and f follows | tests::earlier::new_rows_arrive_below_and_f_follows |
| h again keeps following when the user went back to following with the history shown | tests::earlier::h_keeps_following_when_the_user_went_back_to_following |
| the last 500 earlier rows, from the current file and the older ones | the leaf history |
| the 500 earlier rows drop no row of this run | tests::earlier::the_earlier_rows_drop_no_row_of_this_run |
| v opens the box of an earlier row with what the log file holds, the date in its title | tests::earlier::v_opens_the_box_of_an_earlier_row_with_the_date_in_its_title |
| v on the marker line opens nothing | tests::earlier::v_on_the_marker_opens_nothing |
| a search looks through the earlier rows too and does not count or mark the marker line | tests::earlier::a_search_looks_through_the_earlier_rows_and_does_not_count_the_marker |
| /# goes to the id of an earlier row | tests::earlier::hash_goes_to_the_id_of_an_earlier_row_and_passes_the_marker |
| /# passes the marker line by: an id that no row has leaves the selection on it | tests::earlier::hash_goes_to_the_id_of_an_earlier_row_and_passes_the_marker |
| h does nothing while the box of a is open | tests::earlier::h_does_nothing_while_the_box_of_a_is_open_and_a_search_takes_it_as_a_letter |
| h from the table does the same, and the focus moves to the log | tests::earlier::h_from_the_table_moves_the_focus_to_the_log |
| a box, a search input and a question take h first | tests::earlier::h_does_nothing_while_the_box_of_a_is_open_and_a_search_takes_it_as_a_letter (a question: tests/beside.rs) |
| h with no log file, an empty one, one that cannot be read, or with no earlier line: a note, and nothing else changes | tests::earlier::h_with_nothing_to_show_says_so_and_changes_nothing_else |
| several projects: the rows of each, merged by time, named PROJECT/TARGET | tests::earlier::from_the_log_the_rows_of_several_projects_are_merged_by_time |
| an earlier row is written as start writes it: the rule of a call with -v, with its text | tests::earlier::from_the_log_the_rule_of_a_call_shows_with_its_text |
| an earlier row has its status in colour, as a row of this run | tests::earlier::from_the_log_an_earlier_row_has_its_status_in_colour |
| an earlier OPENING row never says where the target leads: not in the row, not in its box, not to a search | tests::earlier::from_the_log_an_earlier_opening_row_never_says_where_the_target_leads |
| h twice gives the same screen in a log longer than the window | tests::earlier::h_twice_gives_the_same_screen_in_a_long_log |
| h again with a row of this run selected keeps the window on it, also with a search | tests::earlier::h_again_with_a_row_of_this_run_selected_keeps_the_window_on_it |
| h twice with no draw between gives the same screen | tests::earlier::h_twice_with_no_draw_between_gives_the_same_screen |
| after h the window moves only as the selection needs | tests::earlier::after_h_the_window_moves_only_as_the_selection_needs |
| h back to following counts no old new lines at the next pause | tests::earlier::h_back_to_following_counts_no_old_new_lines |
| search and the box see a command past the width of a plain line | tests::earlier::search_and_the_box_see_a_command_past_the_width_of_the_window |
| a search marks nothing in the marker line (of the case of the search) | tests::earlier::a_search_marks_no_text_in_the_marker_line |
| `-v` reaches the earlier rows | tests::earlier::from_the_log_v_keeps_the_text_of_an_earlier_line |
| the box of an earlier row asks the rules of its project | tests::earlier::from_the_log_the_box_of_an_earlier_row_asks_the_rules_of_its_project |
| a project that registers again keeps its place (no case of Node: its `Map`) | tests::earlier::a_project_that_registers_again_keeps_its_place |

## Random steps beside Node (`src/tests/beside.rs`, `tests/keys.mjs`)

Keys, pastes, rows, resizes (1 to 60 rows, 10 to 300 columns), questions and 0 to 60 targets, on both controllers; the rows are compared after each step. The earlier rows are those of Node, until the leaf history is in. `KSC_SEQUENCES` and `KSC_SEED` run more.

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
| start -i --view of a named project: a shows the address of its page, the command for this project and the expose line, and ended once the page has ended | **Root** `ksproxy/tests/start_interactive.rs`: a_shows_the_page_of_view_and_the_lines_of_a_named_project; `ended`: the same test |
| start -i --all-projects --view: a shows the page of every project, and no token, and ended once it has ended | **Root** `ksproxy/tests/start_interactive.rs`: a_shows_the_page_of_every_project_and_no_token; `ended`: the same test |
| start --view of one project tells the screen the address of the page, and ended once the page ends by itself | tests::the_box_of_a_says_ended_when_the_page_ends_while_it_is_open (the screen takes `Connect::Web` and `WebEnded`; that `start` sends them is of `ksp-start`) |
| start -i of a list of projects and of the default: a shows the expose line for those projects | **Root** `ksproxy/tests/start_interactive.rs`: a_shows_the_expose_line_of_a_list_of_projects_and_of_the_default |
| start --interactive: h shows the earlier rows of the log, written with -v as start -v writes them | **Root** `ksproxy/tests/start_interactive.rs`: h_shows_the_earlier_rows_of_the_log_written_with_v |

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

## Beside Node 0.32.0 (`tests/beside_node.rs`)

Each version on a real terminal of its own, with the same keys; the screens are compared cell by cell with their colours, and at the end the normal screen, the modes and settings of the terminal and the exit code. Times and process ids are masked. Nothing is compared without Node 24 or without `src/`.

| What | Rust test |
| --- | --- |
| reconnect with `r` | a_reconnect_with_r |
| a secret and a new passphrase asked over the screen, `q` `y` | a_password_question_over_the_screen |
| the end with a box open | a_box_open_at_the_end |
| a stop (Ctrl-C, SIGINT, SIGHUP) at the log, table, search, id, row box, question, box of `a`, hidden table | a_stop_at_each_view |
| resizes, down to 20 by 8, while calls run | a_resize_while_calls_run |
| two projects (the order of the starts is not compared) | two_projects |
| the box of `a`, also one that scrolls | the_box_of_a |
| the box of a call with the text of its rule | the_box_of_a_call_with_its_rule |
| a terminal that is closed: exit code and log | a_terminal_that_is_closed |

The box of `a` with `--view` needs the program (`KSC_PROGRAM`): the_box_of_a_with_view.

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
