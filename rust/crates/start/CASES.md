# The cases of the JavaScript tests of the part start

A test is named by its file or module and function: `input::a_question_on_a_terminal` is in `tests/input.rs`, `io::a_terminal_tells_its_size_and_its_device` in `src/io.rs`.

## What has no JavaScript test of its own

Node takes these from the runtime.

| What | Covered by |
| --- | --- |
| the streams of the process: size, device, a reader that is gone | `io::a_terminal_tells_its_size_and_its_device`, `io::a_pipe_is_no_terminal_and_a_closed_one_is_an_error`, `io::the_own_streams_are_those_of_the_process` |
| SIGINT, SIGTERM, SIGHUP, SIGWINCH, SIGCONT as one stream; the claim of the stop signals, and that the last clone gives it back | `signals::signals_come_as_one_stream_and_the_claim_is_given_back` |
| one reader of standard input: nothing is read while none asks, a dropped wait loses nothing, an error, the end | `input::keys_give_the_pieces_and_then_the_end`, `input::nothing_is_read_while_no_reader_asks`, `input::a_dropped_wait_loses_nothing`, `input::a_read_error_is_an_error` |
| the end of a reader takes what was typed ahead from the terminal | `input::the_end_of_a_reader_takes_what_was_typed_from_the_terminal` |
| the console of a question: prompts on stderr, the interrupt, raw mode | `input::the_console_writes_on_stderr_and_passes_the_interrupt_on`, `input::a_question_on_a_terminal` |
| the pieces of the picker: pulled one at a time, what was not taken and what was typed ahead stay for the next reader | `input::a_picker_reads_through_the_input_and_leaves_the_rest`, `input::a_piece_that_was_not_taken_goes_back`, `input::what_was_typed_ahead_of_a_picker_is_the_next_readers` |

## targets (the choice of targets and what `doctor` and `expose` take with it)

The cases of src/start.js and src/start-many.js that use these are in the tables of `start` and `many`.

| What | Covered by |
| --- | --- |
| loadProject: the inventory, its error, a broken project name thrown | `targets::an_inventory_of_a_project_loads_or_says_why` |
| runningSession, notRunning | `targets::a_running_session_is_found_by_its_live_process` |
| servedEnvs, withoutVariables, nameOf, EVERY_RUNNING | `targets::what_expose_serves_has_no_credential_of_any_listed_project` |
| the picker on a pipe and on a terminal, its stop | `targets::the_picker_of_a_pipe_asks_with_numbers_on_stderr`, `targets::the_picker_of_a_terminal_takes_keys_and_a_stop_signal_cancels_it` |
| chooseTargets, chosenNames | `targets::all_named_and_picked_targets` |
