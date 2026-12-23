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
