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

## routes and askpass

| Case | Covered by |
| --- | --- |
| tunnel-open: routesOf gives the route of each selected target that has one, in the order start opens them | `routes::routes_of_gives_the_route_of_each_selected_target_that_has_one_in_the_order_start_opens_them` |
| tunnel-open: routeText names the first server and the number of jumps | `routes::the_texts_of_a_route_and_the_label_of_a_first_server` |
| tunnel-open: checkRouteSockets checks the socket of every first server before anything opens | `routes::check_route_sockets_checks_the_socket_of_every_first_server_before_anything_opens` |
| tunnel-open: openFirstServers opens each first server once, in order, and stops when asked | `routes::open_first_servers_opens_each_first_server_once_in_order_and_stops_when_asked` |
| ssh-password-routes: passwordWanted, clustersOf and firstServerLabel | `askpass::a_helper_is_opened_only_for_a_login_with_a_saved_password`, `routes::the_texts_of_a_route_and_the_label_of_a_first_server`, `routes::routes_of_gives_the_route_of_each_selected_target_that_has_one_in_the_order_start_opens_them` |
| ssh-password-routes: openFirstServers gives masters the label of the first route to each server | `routes::the_texts_of_a_route_and_the_label_of_a_first_server` (the label), `routes::open_first_servers_opens_each_first_server_once_in_order_and_stops_when_asked` (the order) |
| what the logins of the connections pass on | `routes::the_logins_pass_every_question_and_line_on` |
| ssh-password-start: loginMemory: a server is skipped after a login that failed with the value, never after one that worked | `askpass::a_server_is_skipped_after_a_login_that_failed_with_the_value_never_after_one_that_worked`, `askpass::the_old_form_and_a_reference_of_one_name_are_one_password` |
| ssh-password-start: loginMemory: at a reconnect only an ssh older than 8.4 is a problem, never an earlier login that failed | the two above and `askpass::ssh_older_than_8_4_is_too_old_and_an_unreadable_version_is_not` |
| ssh-password-start: sshTooOld: below 8.4 only; nothing readable, or no program, counts as new enough | `askpass::ssh_older_than_8_4_is_too_old_and_an_unreadable_version_is_not` |
| ssh-password-start: openAskpass: null without a target with the field, else one server per project that close removes | `askpass::a_helper_is_opened_only_for_a_login_with_a_saved_password`, `askpass::a_helper_that_cannot_start_is_an_error_and_a_dropped_one_leaves_nothing` |
| the login of the helper: its environment, the owner asked or not, a closed helper | `askpass::a_login_of_the_helper_asks_the_terminal_only_when_the_owner_can_be_asked` |
