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
| ssh-password-routes: openFirstServers gives masters the label of the first route to each server | `routes::the_login_of_a_first_server_is_asked_under_the_first_route_to_it`, `routes::open_first_servers_opens_each_first_server_once_in_order_and_stops_when_asked` (the order) |
| what the logins of the connections pass on | `routes::the_logins_pass_every_question_and_line_on` |
| ssh-password-start: loginMemory: a server is skipped after a login that failed with the value, never after one that worked | `askpass::a_server_is_skipped_after_a_login_that_failed_with_the_value_never_after_one_that_worked`, `askpass::the_old_form_and_a_reference_of_one_name_are_one_password` |
| ssh-password-start: loginMemory: at a reconnect only an ssh older than 8.4 is a problem, never an earlier login that failed | the two above and `askpass::ssh_older_than_8_4_is_too_old_and_an_unreadable_version_is_not` |
| ssh-password-start: sshTooOld: below 8.4 only; nothing readable, or no program, counts as new enough | `askpass::ssh_older_than_8_4_is_too_old_and_an_unreadable_version_is_not` |
| ssh-password-start: openAskpass: null without a target with the field, else one server per project that close removes | `askpass::a_helper_is_opened_only_for_a_login_with_a_saved_password`, `askpass::a_helper_that_cannot_start_is_an_error_and_a_dropped_one_leaves_nothing` |
| the login of the helper: its environment, the owner asked or not, a closed helper | `askpass::a_login_of_the_helper_asks_the_terminal_only_when_the_owner_can_be_asked` (the environment, a closed helper), `askpass::a_question_reaches_the_terminal_only_at_a_login_that_may_ask` |

## open: test/tunnel-open.test.js (openTarget, openTunnel, closeTarget)

The cases of routesOf, routeText, checkRouteSockets and openFirstServers are under "routes and askpass".

| Case | Covered by |
| --- | --- |
| the stand-in kinds meet the contract | the stand-in kind of the Rust tests, `tests/support/tunnelled.rs` |
| a stream kind: the tunnel is { connect }, the trial runs through it, and close leaves no ssh | `open::a_stream_kind_gets_connect_the_trial_runs_through_it_and_close_leaves_no_ssh` |
| a listener kind: the tunnel is { host, port, hold }, and the listener accepts only while held and not down | `open::a_listener_kind_gets_host_port_and_hold_and_the_listener_takes_only_while_held`; not down: `tunnel::a_tunnel_that_is_down_is_not_held` |
| tunnelControl and holdTunnel of an entry without a tunnel, or of none | `ksp-agent` |
| a first server that failed skips the target with the text of ssh, and says that it was the first server, never its host | `open::a_first_server_that_failed_skips_the_target_with_the_text_of_ssh_and_never_its_host_twice` |
| tunnelTo: a refusal, a throw, another shape and a broken address each skip the target, and nothing opens | `open::a_refusal_of_the_address_skips_the_target_and_nothing_opens`; a throw and another shape cannot be written in Rust, a broken address is the connector of `ksp-ssh` |
| a listener that cannot open skips the target | no test: the system chooses the port, so a test cannot make the listen fail |
| a trial whose ssh ended with an error is a failure of the route, with its reason on one line | `open::a_trial_whose_ssh_ended_with_an_error_is_a_failure_of_the_route`, `tunnel::a_reason_is_put_on_one_line` |
| a trial whose connection could not be made is a failure of the route | `open::a_trial_whose_connection_could_not_be_made_is_a_failure_of_the_route` |
| a trial that fails with no reason of its route, while the shared connection no longer answers, is a failure of the route | `open::a_trial_without_a_reason_while_the_shared_connection_does_not_answer_is_a_failure_of_the_route` |
| a new server of a port forward: its failure and a shared connection that no longer answers name the port forward, never the server | `tunnel::a_route_that_does_not_answer_is_named_by_what_it_is`, `open::the_error_of_the_first_server_of_a_port_forward_names_no_place`, `open::a_trial_without_a_reason_while_the_shared_connection_does_not_answer_is_a_failure_of_the_route` |
| the check after a failed trial runs once and leaves the shared connection alone: a check that fails once does not stop the next target | `open::the_check_after_a_failed_trial_leaves_the_shared_connection_as_it_is` |
| a stop during the check of the shared connection after a failed trial says nothing more | `open::a_stop_during_the_trial_closes_the_tunnel_and_gives_late` (the stop before the check) |
| a trial that fails through a route that works is a failure of the service | `open::a_trial_that_fails_through_a_route_that_works_is_a_failure_of_the_service` |
| a doctor hook that throws, gives another shape, or does not finish in time fails the trial | `open::a_doctor_hook_that_does_not_finish_in_time_fails_the_trial`; a throw and another shape cannot be written in Rust |
| a stop during the trial closes the tunnel and gives late, for both kinds | `open::a_stop_during_the_trial_closes_the_tunnel_and_gives_late` |
| a stop that comes while a failed trial waits for its reason gives late, and nothing is said | `open::a_stop_while_a_failed_trial_waits_for_its_reason_gives_late` |
| a way out counts only when it and the reason are texts that are not empty | `open::a_way_out_counts_only_when_it_and_the_reason_are_texts_that_are_not_empty` |
| tunnelChecked: a check sets down, and once the control was closed it stays down whatever a late check says | `tunnel::a_check_that_ends_after_the_close_leaves_the_tunnel_down`, `tunnel::a_tunnel_that_is_down_is_not_held` |
| closeTarget: the kind closes first, then its tunnel, within the limit of each | `open::close_target_closes_the_kind_first_then_its_tunnel_within_the_limit_of_each`, `open::a_close_past_its_limit_runs_on_and_the_kind_is_told` |
| openTarget with a tunnel: OPENING names the route, one WARN without a checked certificate, the entry gets the tunnel | `open::a_stream_kind_gets_connect_...`, `open::the_lines_of_a_target_without_a_tunnel`; the certificate warning is the kind's own |
| openTarget with a tunnel: the gate is held while open runs, and released after | `open::a_listener_kind_gets_host_port_and_hold_...` |
| openTarget with a tunnel: a skip of the tunnel, a failed open, a late open and a throwing open close everything | `open::a_failed_open_a_late_open_and_a_dropped_target_close_everything`; a throwing open cannot be written in Rust |
| openTarget: a tunnel step that fails after the stop keeps its SKIPPED line at the begin, and is late at a reconnect | `open::a_step_that_fails_after_the_stop_keeps_its_line_at_the_begin_and_is_late_at_a_reconnect` |

## open: test/tunnel-run-open.test.js

| Case | Covered by |
| --- | --- |
| a runs kind: the tunnel is { run }, the trial runs through it, and its result has no reason | `open::a_runs_kind_gets_run_the_trial_runs_through_it_and_its_result_has_no_reason` |
| close stops every run that is still going, and waits until each ssh is gone | `open::the_close_of_a_runs_tunnel_stops_every_run_and_waits_for_its_ssh` |
| a trial whose ssh fails on the route, a trial that fails on a route that works, a jump that uses -J or ProxyJump | `open::a_runs_trial_that_fails_says_the_layer` |
| a trial whose run could not start, a run whose working folder cannot be made | the runs themselves: `ksp-ssh`, `tests/shared.rs`; no test here |
| the trial of a runs kind has a step for the first server and each jump, and one more; the run is stopped at the end | `open::a_doctor_hook_that_does_not_finish_in_time_fails_the_trial` (the steps), `open::a_stop_during_the_trial_closes_the_tunnel_and_gives_late` |
| a first server that failed skips a runs target with the text of ssh and its name, and runs nothing | `open::a_first_server_that_failed_skips_the_target_...` |
| a stop during the trial stops its run and gives late | `open::a_stop_during_the_trial_closes_the_tunnel_and_gives_late` |
| openTarget of a runs kind: OPENING names the route, no WARN about a certificate, open and the entry get the tunnel | `open::a_runs_kind_gets_run_...` |

## open: the rest of openTarget, and prepareTargets and healthEvery

| What | Covered by |
| --- | --- |
| the lines of a target: the empty allow list, OPENING, UP, WARN and notes | `open::the_lines_of_a_target_without_a_tunnel` |
| readSecrets: names and files, what may be missing at a reconnect, a stop after the lookup | `open::the_secrets_of_a_target_are_read_before_it_opens` |
| healthEvery | `open::the_time_between_two_health_rounds` |
| prepareTargets | `open::prepare_targets_gives_what_each_kind_prepared_or_the_first_error` |
| What a kind gets and what guards it | Covered by |
| --- | --- |
| a taken port and a login that cannot be tried skip before any lookup | `open_guards::a_port_of_another_project_and_a_login_that_cannot_be_tried_skip_before_any_lookup` |
| the context of `Kind::open`, and the secrets as soon as they are read | `open_guards::the_kind_gets_what_the_context_has_and_on_secrets_the_secrets` |
| a name that could not be asked may be missing | `open_guards::a_name_that_could_not_be_asked_may_be_missing_at_a_start_too` |
| a private path is in no line, and no private file stays: close, drop, failed open, late open | `open_guards::a_private_path_is_in_no_line_and_its_file_goes_with_a_target_that_is_not_open`, `open_guards::a_dropped_open_and_a_dropped_close_leave_no_private_file` |
| a failed open after the stop of a reconnect is late | `open_guards::a_failed_open_after_the_stop_of_a_reconnect_is_late` |
| the OPENING line of a slow open, and of one that may ask | `open_guards::an_open_that_takes_long_or_may_ask_shows_its_opening_line` |
| the review and the call socket are checked before anything opens | `open_guards::the_review_and_the_call_socket_are_checked_before_anything_opens` |
| the stop of a call ends its run through a tunnel | `open::the_stop_of_a_call_ends_its_run` |
| what the clusters get from the run: own tunnel, stop, start time, passwords | `routes::a_proxy_opens_its_own_tunnel_only_where_that_was_asked`, `routes::a_stop_of_the_run_and_the_time_to_start_reach_the_proxy_of_a_cluster`, `routes::the_clusters_get_the_passwords_of_the_run` |
| a reconnect opens with its own stop, lookup and name | `routes::a_reconnect_opens_with_its_own_stop_lookup_and_name` |
| the routes of the ports of the owner come last | `routes::the_routes_of_the_ports_of_the_owner_come_last` |

## start: test/start.test.js

| Case | Covered by |
| --- | --- |
| start --all opens the targets, serves the session and shuts down cleanly | `start_cli::all_opens_the_targets_serves_the_session_and_shuts_down_cleanly` |
| SIGTERM shuts down the same way | `start_cli::a_terminate_and_a_hang_up_shut_down_the_same_way` |
| SIGUSR1 does not open the inspector of a running start, and start keeps running | Root: the program ignores SIGUSR1 as `bin/ksproxy.js` does |
| a stale session is cleaned up and replaced | `start_cli::a_stale_session_and_a_stale_socket_are_cleaned_and_replaced` |
| start --ssh with an unknown name fails and lists the known names | `start::what_stops_a_start_before_it_opens_anything_is_said_and_gives_1` |
| start without flags and without a terminal asks for a selection flag | the same test |
| start --ssh web1 exits 1 when nothing could be opened | `start_cli::a_start_that_can_open_nothing_says_so_and_gives_1` |
| a target that fails to open is skipped and the rest stay up | the same test, and `start::a_target_that_does_not_open_is_skipped_and_a_start_with_none_ends_with_1` |
| a socket path that is too long is reported before anything is opened | `start::a_missing_inventory_is_reported_and_a_state_folder_that_is_too_long_before_anything_opens` |
| an invalid inventory is reported and start exits 1 | `start::what_stops_a_start_before_it_opens_anything_is_said_and_gives_1` |
| SIGHUP shuts down the same way | `start_cli::a_terminate_and_a_hang_up_shut_down_the_same_way` |
| a stale socket is closed with -O exit and removed when start begins | `start_cli::a_stale_session_and_a_stale_socket_are_cleaned_and_replaced` |
| the session records when the process started | the same test (a time of the past); the field itself: `ksp-base` |
| a write error on stdout shuts start down and cleans up | `start::an_output_that_fails_stops_the_session` |
| after a hard kill the next start reaps the leftover proxy | Root: it needs a process to kill |
| one session prints the standard lines, reports DOWN and UP, and closes with counts | `start_cli::one_session_prints_its_lines_reports_down_and_up_and_closes_with_counts` |
| --verbose adds the rule and sizes, and failed calls are counted as failed | `start_cli::verbose_adds_the_rule_and_sizes_and_a_failed_call_is_counted` |
| without --verbose the rule is not printed | `start_cli::one_session_prints_its_lines_reports_down_and_up_and_closes_with_counts` |
| a timed-out call prints TIMEOUT and an unreachable program prints ERROR, both counted as failed | `start_cli::a_timed_out_call_and_one_without_its_program_are_shown_and_counted_as_failed` |
| kube states that are not up are reported as WARN lines, an empty allowlist too | `start_cli::a_cluster_that_is_not_up_is_a_warn_line_and_its_empty_allow_list_too` |
| an ssh target with an empty allowlist warns before it opens | `start_cli::an_ssh_target_with_an_empty_allow_list_warns_before_it_opens` |
| a log larger than 5 MiB is rotated to a stamped file when start begins, and that file is kept | `start_cli::a_log_over_5_mib_is_rotated_at_a_start_and_a_small_one_is_not` |
| the health check never runs two checks at once and does not delay shutdown | `start_cli::the_health_check_never_runs_two_checks_at_once_and_does_not_delay_the_end` |
| reapStaleProxies only kills a live, matching proxy process | `ksp-kube` |

## start: test/start-inproc.test.js

| Case | Covered by |
| --- | --- |
| a full session: opens ssh, a tunnelled cluster and writes the session folder, counts calls, and closes cleanly | `start_cli::all_opens_the_targets_serves_the_session_and_shuts_down_cleanly`, `start_cli::one_session_prints_its_lines_reports_down_and_up_and_closes_with_counts` |
| SIGTERM, SIGHUP and an output error each stop the session with their own reason | `start_cli::a_terminate_and_a_hang_up_shut_down_the_same_way`, `start::an_output_that_fails_stops_the_session`, `start_inproc::a_stderr_that_fails_stops_the_session_without_a_line_on_stdout` |
| a stdout that throws on write stops the session and later writes are skipped | `start::an_output_that_fails_stops_the_session` |
| without a selection and without a terminal start asks for a flag; an empty name list selects nothing | `start::what_stops_a_start_before_it_opens_anything_is_said_and_gives_1` |
| unknown names are reported with the known ones, and an empty kind says none | `start_inproc::unknown_names_name_the_known_ones_and_an_empty_kind_says_none` |
| on a terminal the kind and the targets are asked for; cancelling ends with nothing selected; the real selector | `start::the_answers_of_the_picker_decide_what_opens_and_a_cancel_selects_nothing`, `targets::all_named_and_picked_targets`, `targets::the_picker_of_a_terminal_takes_keys_and_a_stop_signal_cancels_it` |
| on a terminal the ssh choices show the description as the table does, and never the host | `start_inproc::the_choices_of_ssh_show_the_description_as_the_table_does_and_never_the_host` |
| an invalid inventory and a missing inventory are reported | `start::what_stops_a_start_before_it_opens_anything_is_said_and_gives_1`, `start::a_missing_inventory_is_reported_and_a_state_folder_that_is_too_long_before_anything_opens` |
| an error that is not an inventory error is thrown to the caller and the process listeners are removed | `start::what_stops_a_start_before_it_opens_anything_is_said_and_gives_1` (a broken project name); Rust has no listeners to remove |
| a live session blocks a second start; a state folder path that is too long | `start::a_second_start_of_the_same_folder_is_refused_and_a_signal_names_the_reason`, `start::a_missing_inventory_is_reported_and_a_state_folder_that_is_too_long_before_anything_opens` |
| when every target fails to open nothing could be opened is reported and start exits 1 | `start_cli::a_start_that_can_open_nothing_says_so_and_gives_1` |
| a cluster that cannot be opened is skipped while the ssh target stays up | `start_inproc::a_cluster_that_cannot_be_opened_is_skipped_while_the_server_stays_up` |
| a target with an empty allowlist is announced with a warning before it opens | `start_cli::an_ssh_target_with_an_empty_allow_list_warns_before_it_opens`, `start_cli::a_cluster_that_is_not_up_is_a_warn_line_and_its_empty_allow_list_too` |
| a stop requested right after a target came up skips the targets that were still to open | `start_inproc::a_stop_right_after_a_target_came_up_leaves_the_ones_still_to_open` |
| a stop requested while an ssh target is opening closes that connection again | `start::a_stop_while_a_target_opens_closes_it_again_and_opens_no_other` |
| a stop requested while a cluster is opening closes the proxy again, even when closing is slow; a close past the limit kills its proxy | `open::a_close_past_its_limit_runs_on_and_the_kind_is_told`, `ksp-kube`, `start/finish.rs: a_bounded_step_ends_with_its_work_or_at_the_limit_and_the_work_goes_on`; no whole session with a slow proxy: `start` adds nothing to the close of the kind but that limit |
| an uncaught exception closes everything, reports the error, and a second one is ignored; an unhandled rejection | `start/locks.rs: a_panic_while_a_target_opens_closes_everything_and_says_the_error`, `a_panic_inside_a_reconnect_skips_the_target_and_the_next_reconnect_opens_it`, `a_panic_in_one_health_round_leaves_the_later_rounds` |
| a crash while the picker is open prints CLOSING and CLOSED through the printer, with the smallest widths, cleans up and exits 1 | `start_inproc::a_crash_while_the_picker_is_open_prints_closing_and_closed_and_exits_1` |
| one project: each log line is cut at the width of its stream, read again for each line | `start_inproc::the_lines_of_a_call_are_cut_at_the_width_of_the_stream_read_again_for_each` |
| a fatal error while a target is still opening waits for the open to finish and then exits 1 | in Rust a panic of an open is of the run itself, so there is no open to wait for; `start/locks.rs` as above |
| a failure while writing the session folder is reported, and clean-up still tries everything | `start_inproc::a_session_folder_that_cannot_be_written_is_reported_and_everything_is_closed` |
| clean-up survives a session file and a socket folder entry that cannot be removed | `start_inproc::the_clean_up_goes_on_past_what_cannot_be_removed` |
| a follower whose stop throws never stops the clean-up | no test: `Follower::stop` of `ksp-wire` returns nothing that can fail |
| an audit log that cannot be written does not stop the session | `start_inproc::an_audit_log_that_cannot_be_written_does_not_stop_the_session` |
| health checks report a lost and a recovered connection for ssh and for a cluster | `start::a_lost_connection_is_reported_down_and_its_return_up`, `start_inproc::a_cluster_whose_proxy_is_gone_is_down`; the other states of a cluster: `ksp-kube` |
| a health tick that stops the session halfway, and one whose report fails | `start_inproc::a_stop_while_a_health_check_runs_discards_its_result`, `start/locks.rs: a_panic_in_one_health_round_leaves_the_later_rounds` |

## start: test/start-inproc2.test.js

| Case | Covered by |
| --- | --- |
| a leftover proxy from an earlier run is stopped and reported before the new session starts | Root: it needs a program that a killed ksproxy left; `ksp-kube` for the reap |
| a cluster whose token is rejected is opened with a warning and its state is recorded | `start_cli::a_cluster_that_is_not_up_is_a_warn_line_and_its_empty_allow_list_too` |
| an unexpected failure while opening a target that is not an Error is reported as it is and everything is closed | `start/locks.rs: a_panic_while_a_target_opens_closes_everything_and_says_the_error` |
| the health check interval has a default and ignores a value that is not a number | `open::the_time_between_two_health_rounds` |
| health checks never overlap: a slow check makes the next tick wait | `start_cli::the_health_check_never_runs_two_checks_at_once_and_does_not_delay_the_end` |
| a stop that arrives while a health check is running discards its result | `start_inproc::a_stop_while_a_health_check_runs_discards_its_result` |

## start: test/start-web.test.js

| Case | Covered by |
| --- | --- |
| the texts of the page | the tests below read them as they are |
| start --view: the line is said before the picker and the first question, then the project, then the first target | `ksproxy/tests/start_web.rs: the_line_of_the_page_comes_before_the_first_target_and_the_page_ends_with_start` |
| a second Ctrl-C does not tell the page again, and a stop before the end ends the page once | no test: what the real page was told last cannot be read once it ended |
| each early end ends the page exactly once: nothing chosen, a name that is not there, nothing opened, an error | `ksproxy/tests/start_web.rs: an_early_end_ends_the_page` (nothing opened); the other ends drop the same page |
| the page cannot start: the WARN, and start goes on and works | `ksproxy/tests/start_web.rs: a_page_that_cannot_start_is_one_warn_and_start_goes_on` |
| the page ends by itself: the WARN once, start goes on, the page is not started again, and never after a stop | `ksproxy/tests/start_web.rs: a_page_that_ends_by_itself_is_one_warn_and_start_goes_on` |
| without --view the page is never opened and start says nothing of it | `ksproxy/tests/start_web.rs: without_view_nothing_is_said_of_a_page` |
| a stop during the wait for the address; a page that fails while stopping; an opener that throws or rejects | `ksp-web` (process_tests.rs) for the wait and its stop; in start no test, as the page is the real one |
| the real page: the line of a real address on standard error, and the page ends with start | `ksproxy/tests/start_web.rs: the_line_of_the_page_comes_before_the_first_target_and_the_page_ends_with_start` |
| the page of start is made once: a start that is given one by startMany does not open its own | `start_many`: rows |
| the command line: --view needs a terminal on standard error, and is an unknown option anywhere else | `ksp-commands` (tests/cli/start.rs) |
| through main: --view with one project, and with a log format of json, the line stays on standard error | `ksproxy/tests/start_web.rs: the_line_of_the_page_...` (one project), `...: with_a_log_format_the_line_of_the_page_stays_on_standard_error` |
| the six cases of --view with several projects, --all-projects and startMany | `start_many`: rows |

## start: test/start-web-secrets.test.js

`told` is `src/start/told.rs`, `start` with a stand-in page; `web` is `ksproxy/tests/start_web.rs`, the program with its real page. The cases with the store are those of Linux: its stand-in is `secret-tool`.

| Case | Covered by |
| --- | --- |
| names, sources and dates: a variable, a command, a remembered value, a typed one and the key of a reviewer | `told::names_sources_and_dates_of_every_source_and_no_value_at_the_start_and_after_reconnects`; `web: the_page_hears_the_names_and_the_sources_of_the_secrets` |
| a user name variable and a key file stay off the pipe, and so does every value of every source | `told::a_user_name_and_a_key_file_stay_off_the_page_and_no_store_is_an_empty_list` |
| a marker value in every source never stands on the pipe, with a reconnect too | `told::names_sources_and_dates_...` |
| a locked store gives null, asks nothing | `told::a_locked_store_gives_null_and_asks_nothing` |
| no store at all gives an empty list, and the names of an open store come without a question | `told::a_user_name_and_...`, `told::names_sources_and_dates_...` |
| after a reconnect the new source shows | `told::after_a_reconnect_the_new_source_shows` |
| an ssh login with a saved password: its name and source, never the password | `web: the_page_hears_the_name_of_a_saved_ssh_password_and_never_the_password` |
| without --view nothing is computed | `web: without_view_nothing_is_said_of_a_page`; `start` asks the store for its names only where it has a page (`start/opens.rs`): no test sees a call that is not made |
| --all-projects: each project tells its secrets, the one store is told once | `web: the_page_hears_the_secrets_of_every_project`; the store once: `start_many`, rows |
| a port of the owner with a saved password: its reconnect tells the line again | `web: with_the_store::a_port_of_the_owner_tells_the_source_of_its_password_at_a_reconnect` |
| a page whose send throws changes nothing (two cases) | in Rust a send to the page returns nothing that can fail |

## start: whole sessions

Against Node itself (`KSPROXY_NODE=... -- --ignored`): `tests/node.rs` (four sessions) and `tests/node_random.rs` (one per seed): the audit log, both streams, the answers of the calls and of reconnect, session.json and AGENT.md.

The tables of the JavaScript files of `start` are being written; the cases below are the ones that have their test.

| Case | Covered by |
| --- | --- |
| start-inproc: the answers of the picker decide what opens; a cancel | `start::the_answers_of_the_picker_decide_what_opens_and_a_cancel_selects_nothing` |
| start-inproc: a live session blocks a second start | `start::a_second_start_of_the_same_folder_is_refused_and_a_signal_names_the_reason` |
| start-inproc: a socket path that is too long | `start::a_missing_inventory_is_reported_and_a_state_folder_that_is_too_long_before_anything_opens` |
| start-inproc: an output error stops the session with its own reason | `start::an_output_that_fails_stops_the_session` |
| start-inproc: health checks report a lost and a recovered connection | `start::a_lost_connection_is_reported_down_and_its_return_up` |
| start-inproc: a stop while an ssh target is opening closes that connection again | `start::a_stop_while_a_target_opens_closes_it_again_and_opens_no_other` |
| start: the lines of the calls and the counts of CLOSED | `start::the_calls_that_others_write_in_the_log_are_shown_and_counted` |

## What a review found unseen in the tunnel and the routes

| Case | Covered by |
| --- | --- |
| a check that ends after the close, or meets it, leaves a closed tunnel down | `tunnel::a_check_that_ends_after_the_close_leaves_the_tunnel_down`, `tunnel::a_close_that_meets_a_check_leaves_the_tunnel_down` |
| the stop of a call ends its run on the last server | `tunnel_faults::the_stop_of_a_call_ends_its_run` |
| a doctor run: the ssh of the tunnel of a cluster may ask | `route_faults::the_ssh_of_a_tunnel_of_its_own_may_ask_at_a_doctor_run` |
| the proxy of a cluster: the time and the stop of the run, the saved password of its tunnel | `route_faults::the_proxy_of_a_cluster_is_given_the_time_of_the_run_to_start`, `route_faults::the_stop_of_the_run_ends_the_start_of_the_proxy_of_a_cluster`, `route_faults::the_saved_password_of_the_tunnel_of_a_cluster_is_looked_up` |
| openAgain: the stop, the lookup and the name reach the shared connections | `route_faults::the_stop_of_a_reconnect_ends_its_ssh`, `route_faults::a_reconnect_looks_up_with_its_own_access_and_logs_in_under_its_name`, `route_faults::a_password_that_a_reconnect_did_not_need_is_said_under_its_name` |
| routesOf: the ports of the owner have their routes too | `route_faults::the_ports_of_the_owner_have_their_routes_too` |

## start: test/start-said.test.js

| Case | Covered by |
| --- | --- |
| a line that a target says through ctx.say is written as a row | `said_lines::the_table_has_a_header_a_row_for_each_line_a_late_opening_row_and_the_summary_before_the_session_lines` (the row of a `say`); the line of an MCP server: `ksp-mcpkind` |

## start: test/start-no-connection.test.js

| Case | Covered by |
| --- | --- |
| the screen of start shows no host, user, database or port of any kind; the audit log keeps them | `no_connection`: one test for each case of Node, all 14 kinds, through `start` with the stand-ins of the JavaScript tests (`ssh`, `kubernetes_*`, `local`, `http`, `command`, `elasticsearch`, `rabbitmq`, `redis*`, `postgres*`, `mysql*`, `a_target_and_the_ports_of_the_owner_through_port_forwards`, `sqlite`, `mongodb`, `kafka`, `mcp_server*`); `every_kind_has_a_case`. Not reached, as in Node: what the ssh that opens a shared connection writes on its own standard error |

## start: test/stale-order.test.js

| Case | Covered by |
| --- | --- |
| what a killed run left is cleaned in reverse list order, and each kind's lines are printed in that order | `stale_order::what_a_killed_run_left_is_cleaned_in_reverse_list_order_and_each_kind_prints_in_that_order` |

## start: test/cli-inproc.test.js

| Case | Covered by |
| --- | --- |
| all cases | the command line: `ksp-commands` (CASES.md there) |

## start: test/e2e-processes.test.js (Root)

| Case | Covered by |
| --- | --- |
| a start killed with SIGKILL leaves its program; the next start, of another project, ends it and says so; the ssh of a shared connection | `ksproxy/tests/e2e_processes.rs: a_killed_start_leaves_its_ssh_and_the_next_start_of_another_project_ends_it_and_says_so` |
| Ctrl-C leaves no program and no file | `ksproxy/tests/e2e_processes.rs: a_ctrl_c_leaves_no_program` |
| start of several projects ends what was left once | `ksproxy/tests/e2e_processes.rs: a_start_of_several_projects_ends_what_was_left_and_says_it_once` |
| doctor and portforward end what was left | `ksp-commands` |
| the browser of a kubectl login lives on | `ksp-kube`: the browser is in no list of started programs; `start` adds no end of its own |

## start: test/started.test.js, test/free-ports.test.js (Root)

The cases that need the program `start`; the list itself is `ksp-base` (CASES.md there).

| Case | Covered by |
| --- | --- |
| a start killed with SIGKILL leaves its program; the next start, of another project, ends it and says so; the ssh that opens a shared connection is listed while it runs | `ksproxy/tests/e2e_processes.rs: a_killed_start_leaves_its_ssh_and_the_next_start_of_another_project_ends_it_and_says_so` (with an ssh; the case of Node with an MCP server takes the same list) |
| Ctrl-C leaves no program and no file | `ksproxy/tests/e2e_processes.rs: a_ctrl_c_leaves_no_program` |
| start of several projects ends what was left once | `ksproxy/tests/e2e_processes.rs: a_start_of_several_projects_ends_what_was_left_and_says_it_once` |
| doctor says what it ended and warns of a helper; portforward ends what was left | `ksp-commands` |
| a local target cannot reach the folder of the lists | `ksp-base`, `ksp-local` |
| a stream of a tunnel, an MCP server, the proxies of a cluster and of the forwards are listed while they run; the browser of a login is not | the crates that start those programs |
| a file that cannot be taken over; a helper that ps cannot list; when ps cannot tell | `ksp-base`: they need a folder without write rights (the tests run as root) or another PATH for the whole process |
| freePorts | a helper of the JavaScript tests; here `tests/support/ports.rs` |

## start: test/start-units.test.js

| Case | Covered by |
| --- | --- |
| bounded resolves when the promise settles, whichever way; gives up after the limit | `start/finish.rs: a_bounded_step_ends_with_its_work_or_at_the_limit_and_the_work_goes_on` |
| bounded survives a timeout handler that throws | `bounded` of Rust has no handler; the handler of a kind: `start/locks.rs` (`on_close_timeout` that panics) |
| emptyDirectory removes everything except the kept names and tolerates a missing folder | `start/finish.rs: a_folder_is_emptied_of_everything_and_a_missing_one_is_left`; no call of `start` keeps a name |
| emptyDirectory goes on past an entry it cannot remove | not for root, as the tests run; each entry is removed on its own and its error dropped (`start/finish.rs: empty_directory`) |
| fileSize is the size of a file and 0 for a missing one | one line in `start/opens.rs`; the follow from that place: `start_inproc` |
| closeStaleSockets closes every leftover socket except pid files and tolerates a missing folder | `ksp-ssh`: `tests/master.rs: stale_sockets_are_closed_and_other_files_are_left` |
| the follower: complete lines only; the start over after a truncation or a new file; a read that fails | `ksp-wire`: `random_logs_are_followed_as_node_follows_them`, `a_line_that_is_too_long_is_dropped_whole` |
| the follower waits for a file that does not exist yet | `follower::a_log_that_is_not_there_yet_is_read_from_its_start` |
| the follower reads a file that it could not open once it can | `follower::a_log_that_cannot_be_opened_is_read_once_it_can` (not as root, as in Node) |
| the follower rotates a log over the limit; an entry between the last read and the rename; a new file longer than the old offset | `ksp-wire`: `a_log_over_the_limit_is_renamed_after_it_was_read`, `the_rest_of_a_renamed_file_is_read_before_the_new_one` |
| the tail is delivered when the renamed file is pruned at once | `follower::the_tail_of_a_renamed_file_that_is_removed_at_once_is_delivered` |
| stop reads what is left and never rotates | `ksp-wire`: `a_stop_reads_a_last_time_and_renames_nothing` |
| a second process appending as fast as it can | `follower::a_writer_that_appends_as_fast_as_it_can_loses_and_repeats_nothing_across_rotations` (a writer in this process) |
| a renamed file that cannot be read again is let go; read for a while, closed at stop or after the grace period | `ksp-wire`: `a_renamed_file_that_cannot_be_read_is_left`, `a_stop_closes_the_renamed_files`, `a_log_over_the_limit_is_renamed_after_it_was_read` |
| keptValues keeps only a value that is not empty, for the names of the secrets given | `start/state.rs: only_a_value_that_is_not_empty_is_kept_for_a_name_that_a_secret_of_a_target_or_a_route_has` |

## start: test/start-no-listen.test.js

The command line, which `ksp-commands` has: its CASES.md, `## test/start-no-listen.test.js`, with all five cases.


## 0.29.0: the timers, the kinds of the owner and the rule tester

The timer cases of test/command-ping.test.js; the others of that file are those of the leaf `ping`, in `ksp-data`. The kind here is a stand-in with a ping that the test steers.

| Case | Covered by |
| --- | --- |
| a ping on the timer logs DOWN once, then UP once; the UP line after a failed ping says that the ping passed | `start::probes::a_ping_on_its_timer_says_down_once_then_up_once` |
| two pings of one target never run side by side; the ping is asked at pingEvery, not at the health round | `start::probes::a_ping_is_asked_at_its_own_time_one_at_a_time_and_holds_up_no_other_target` |
| one ping of a target runs at a time, and a stop ends the ping that runs | `start::probes::a_stop_ends_the_ping_that_runs_and_its_program` |
| reconnect runs the ping again and the timer goes on; a reconnect ends the ping of the old entry; after three reconnects one timer | `start::probes::a_reconnect_ends_the_ping_of_the_old_entry_and_one_timer_goes_on` |
| a stop soon after a reconnect with a hung ping is quick | `start::probes::a_stop_soon_after_a_reconnect_with_a_hung_ping_is_quick_and_leaves_none` |
| own-kinds-start: session.json names the own kinds of the selected targets, and none without one | `start::probes::the_session_file_names_the_own_kinds_of_the_selected_targets` |
| own-kinds-start: the screen gets the base of each target; the health round asks the state of an own target | `own_kinds_start::a_target_of_an_own_kind_is_recorded_reviewed_called_and_stays_up` |
| own-kinds-review, own-whole: session.json, AGENT.md, a call of the agent, and the reviewer of an own target | the same |
| own-whole: the rule test of start decides a call of an own target | `kinds_page::a_rule_test_of_a_target_of_an_own_kind_is_decided_as_a_call` |
| several projects that hold only an own kind are picked and opened | `own_kinds_start::projects_that_hold_only_an_own_kind_are_picked_and_opened_by_start_many` |
| own-kinds-start: validate and check of an own kind | `ksp-commands` |
| own-web: a test of a target of an own kind, and its examples | `rule_tester::tests::a_target_of_an_own_kind_is_tried_and_has_examples_as_a_command_target` |
| own-web: a message names a kind of ksproxy or one with the shape of an own name | `rule_tester::tests::a_message_names_a_kind_of_ksproxy_or_one_with_the_shape_of_an_own_name` |
| the samplers of cassandra, mssql and oracle | `rule_tester::tests::the_three_sql_kinds_of_029_have_the_samplers_of_their_dialects`; their examples wait for the leaf `sql-reader` |

The cases of test/command-ping.test.js that launch `ksproxy start` are in `tests/command_ping_start.rs`, with the real command kind and a stand-in CLI.
