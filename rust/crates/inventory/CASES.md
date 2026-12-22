# Cases of the part inventory

Each test of the JavaScript files of this part, and the Rust test that covers it. `tests/answers.rs` checks the recorded answers.

## raw-inventory

| JavaScript | Test | Rust |
| --- | --- | --- |
| recorded | rawItems, forwardItems, placesOfForms, repeatedKeyProblem | `answers::raw_inventory` |

## select

Tests named alone are in `src/select/tests.rs`; `terminal::` is `tests/terminal.rs`, a real process with a pipe or a terminal.

| JavaScript | Test | Rust |
| --- | --- | --- |
| recorded | reduceKey, parseNumberSelection | `answers::select` |
| test/select.test.js | reduceKey wraps the cursor | `reduce_key_wraps_the_cursor` |
| test/select.test.js | reduceKey space toggles the item under the cursor and keeps the list sorted | `reduce_key_space_toggles_and_keeps_the_list_sorted` |
| test/select.test.js | reduceKey a selects all, then clears | `reduce_key_a_selects_all_then_clears` |
| test/select.test.js | reduceKey enter and cancel | `reduce_key_enter_and_cancel` |
| test/select.test.js | reduceKey does not mutate its input | the type: it takes `&State` |
| test/select.test.js | parseNumberSelection | `number_selection` |
| test/select.test.js | checkbox without a terminal reads a numbered answer | `without_a_terminal_a_numbered_answer_is_read`, `terminal::numbers_from_a_pipe` |
| test/select.test.js | checkbox without a terminal re-prompts once, then throws | `without_a_terminal_it_asks_once_more_then_fails` |
| test/select.test.js | checkbox without a terminal returns null at end of input | `without_a_terminal_the_end_of_input_gives_none` |
| test/select.test.js | checkbox on a terminal: keys select, enter confirms, raw mode is restored | `keys_select_enter_confirms_and_raw_mode_is_restored`, `terminal::keys_from_a_terminal_and_a_signal` |
| test/select.test.js | checkbox on a terminal leaves no listener on the input or the signals, as a host may run many pickers on one input | not ported: there are no listeners; the input and the signals are dropped with the call |
| test/select.test.js | checkbox on a terminal: a toggles all, k moves up | `a_toggles_all_and_capitals_work`, `arrows_in_both_modes_modified_arrows_k_and_newline` |
| test/select.test.js | checkbox on a terminal: q, Escape and Ctrl-C cancel and restore the terminal | `q_escape_and_ctrl_c_cancel_and_restore` |
| test/select.test.js | checkbox on a terminal: end of input cancels and restores the terminal | `end_of_input_cancels_and_restores` |
| test/select.test.js | checkbox on a terminal: an error while drawing still restores the terminal | `an_error_while_drawing_restores_the_terminal` |
| test/select-extra.test.js | reduceKey with an empty list keeps the cursor at 0 and ignores unknown keys | `reduce_key_with_an_empty_list_keeps_the_cursor_and_ignores_unknown_keys` |
| test/select-extra.test.js | terminal keys: arrow up, application-mode arrows, modified arrows, k, and newline | `arrows_in_both_modes_modified_arrows_k_and_newline` |
| test/select-extra.test.js | terminal keys: the cursor really moves (checked on the drawn screen) | `the_cursor_moves_on_the_screen` |
| test/select-extra.test.js | rows are cut to the width of a narrow terminal | `rows_are_cut_to_the_width_of_a_narrow_terminal` |
| test/select-extra.test.js | an error while redrawing after a key rejects and restores the terminal | `an_error_while_drawing_restores_the_terminal` |
| test/select-extra.test.js | a terminal that is already gone does not stop the selection from returning | `a_terminal_that_is_gone_does_not_stop_the_answer` |
| test/select-extra.test.js | SIGTERM and SIGHUP cancel the selection and the listeners are removed | `a_stop_cancels_the_selection`, `terminal::keys_from_a_terminal_and_a_signal` |
| test/select-extra.test.js | an input error rejects the selection | `an_input_error_fails_the_selection` |
| test/select-extra.test.js | numbered mode shows items without a hint as the label alone | `without_a_terminal_a_numbered_answer_is_read` |
