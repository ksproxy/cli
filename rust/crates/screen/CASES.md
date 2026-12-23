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
