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
| boxOver: a framed box in the middle of the screen, with the title, the lines and the bottom | view::tests::a_box_is_framed_in_the_middle |
| boxOver: as many rows above the box as below it, one more below when they are odd | view::tests::a_box_has_as_many_rows_above_as_below |
| boxOver: at most 100 wide and centred, the room is the rows, lines scroll, a long title and a wide line are cut | view::tests::a_box_is_at_most_100_wide_and_scrolls |
| boxOver: an empty box has no line; a box taller than the screen is cut to it; a title that is empty | view::tests::an_empty_box_and_a_box_taller_than_the_screen |
| boxOver: a text with a wide sign is cut by places, not by signs; the frame signs take one place each | view::tests::a_wide_sign_in_a_box_is_cut_by_places |
| the keys bars: v view and c connect in all three, and the box has its own keys | view::tests::the_keys_bars |
| a window too narrow for a keys bar gets its short form, so that every key fits in 80 places | view::tests::a_narrow_window_gets_the_short_bar |
| screenLines with colour: every key of a bar in bold cyan, q in bold red, the words plain, the same text | view::tests::every_key_of_a_bar_is_painted |
| screenLines: a cut bar is the cut plain text, and a key that the cut touched stays plain | view::tests::a_cut_bar_keeps_a_cut_key_plain |
| screenLines: a question, a note, a search and an id input on the bottom line stay plain, also with a box open | view::tests::a_question_a_note_and_an_input_stay_plain |
