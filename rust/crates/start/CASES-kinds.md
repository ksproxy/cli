# The sessions with a kind: which test holds which JavaScript case

Every case runs the real `start` of this crate with a `Host`, made-up client programs as scripts and made-up services
on this machine. A case of `ksproxy check` or `ksproxy doctor` is not here: neither command is part of this crate. Each
file also has one test that runs a session beside Node (`a_session_..._is_that_of_node`, `--ignored`, `KSPROXY_NODE`).

## tests/kinds_sqlite.rs

| JavaScript | Test |
| --- | --- |
| sqlite-start: a file here and a file on a server, the statement on standard input only | `start_opens_a_file_here_and_one_on_a_server_and_each_statement_goes_on_standard_input` |
| sqlite-start: block (its `check` part is not here) | `a_blocked_statement_stops_here_and_on_a_server_and_sqlite3_never_runs_for_it` |
| sqlite-start: a file swapped for a link to a protected path | `a_file_swapped_for_a_link_to_a_protected_path_is_refused_at_the_next_call` |
| sqlite-start: the DOWN line of the guard, and UP | `the_down_line_says_why_the_guard_refuses_a_file_and_up_comes_once_it_is_plain_again` |
| sqlite-start: a call on the server stopped by the time limit | `a_call_on_a_server_that_the_time_limit_stops_says_so_and_its_run_ends` |
| sqlite-start: a server without sqlite3, an old one, a file in the state folder | `start_skips_a_server_without_sqlite3_an_old_one_and_a_file_inside_the_state_folder` |
| sqlite-extra-ca: start (doctor, check and the guard list are not here) | `a_file_that_is_links_to_or_holds_an_extra_ca_file_is_refused_also_after_a_swap` |

## tests/kinds_kafka.rs

| JavaScript | Test |
| --- | --- |
| kafka-kind: a session with kafka targets (the text of a rule in the history is not read) | `a_session_runs_the_exact_client_refuses_before_any_run_and_shows_no_secret` |
| kafka-kind: a stop of the session during a call | `a_stop_of_the_session_during_a_call_kills_the_client_and_removes_its_folder` |

## tests/kinds_mongodb.rs

| JavaScript | Test |
| --- | --- |
| mongodb-kind: FerretDB, start (doctor is not here) | `a_ferretdb_note_is_a_warn_line_of_the_owner_and_never_reaches_the_agent` |
| mongodb-kind: a session with a mongodb target | `a_session_bounds_each_call_refuses_before_any_run_and_shows_no_secret` |
| mongodb-kind: an unlisted read command goes to the reviewer | `an_unlisted_read_command_goes_to_the_reviewer_and_runs_when_approved` |
| mongodb-tunnel: a real start (doctor is not here) | `a_tunnelled_target_is_tried_and_opened_through_its_tunnel_and_nothing_of_it_reaches_the_agent` |

## tests/kinds_rabbitmq.rs

| JavaScript | Test |
| --- | --- |
| rabbitmq-kind: every fixed refusal stays away from the service, no secret | `a_session_keeps_every_fixed_refusal_from_the_service_and_shows_no_secret` |
| rabbitmq-kind: a user name with a colon | `a_user_name_with_a_colon_skips_the_target_at_open` |
| rabbitmq-vhost: the default virtual host | `a_session_reads_the_default_virtual_host_and_the_reviewer_sees_it` |

## tests/kinds_sql.rs

| JavaScript | Test |
| --- | --- |
| sql-session: a session with postgres and mysql targets | `a_session_gives_the_exact_call_refuses_before_any_start_and_shows_no_secret` |
| sql-session: the reviewer, and a client that is missing | `an_unlisted_statement_goes_to_the_reviewer_and_a_missing_client_skips_the_target` |
| sql-session: block (its `check` part is not here) | `a_blocked_statement_never_starts_a_client_and_never_reaches_the_reviewer` |
| sql-session: a TLS check that fails (doctor and the local guard of the CA file are not here) | `a_tls_check_that_fails_skips_the_target_with_the_reason_and_the_way_out` |
| sql-session: a server that does not hold read-only (doctor is not here) | `a_server_that_does_not_hold_read_only_warns_the_owner_and_never_the_agent` |

`tests/data/sql-fixed.json` is what `test/sql-fixed.js` exports.

## tests/kinds_sql_env.rs

| JavaScript | Test |
| --- | --- |
| sql-tunnel: a real start (doctor is not here) | `targets_behind_a_tunnel_open_and_nothing_of_the_route_or_the_port_is_shown` |
| sql-env-open: start through a pooler (doctor is not here) | `targets_from_a_string_and_a_user_variable_open_through_a_pooler_that_refuses_the_startup_options` |
| sql-uri-env: from a variable and from a command | `a_string_from_a_variable_and_from_a_command_reaches_the_client_and_no_record` |
| sql-uri-env: the Neon form, jdbc, a short password | `the_neon_form_a_jdbc_password_and_a_short_password_are_hidden` |
| sql-uri-env: each refused string | `each_refused_string_skips_its_target_and_no_piece_of_it_is_in_any_text` |
| sql-uri-env: a reconnect, postgres and mysql | `a_reconnect_reads_the_string_again_and_says_another_server_once` |
| sql-uri-env: behind a tunnel | `a_string_behind_a_tunnel_goes_to_its_server_and_follows_it_at_a_reconnect` |
| sql-user-env: from a variable; part of words; spaces and dashes | `a_user_from_a_variable_reaches_the_client_and_never_the_records`, `a_user_that_is_part_of_words_stays_visible_and_a_password_equal_to_it_stays_hidden`, `a_user_with_a_space_or_a_leading_dash_skips_the_target` |
| sql-user-env: from a command (the store is not here yet) | `a_user_from_a_command_reaches_the_client_and_never_the_records` |

Not yet here: sql-tunnel's extra CAs through a tunnel, sql-uri-env's portforward, sql-user-env's store and its local mcp
server.

## tests/kinds_private.rs

| JavaScript (doctor is not here) | Test |
| --- | --- |
| identity-file-start: an ssh target; a Kubernetes tunnel | `a_server_opens_with_its_key_and_settings_and_a_missing_key_skips_its_target`, `a_tunnel_of_a_cluster_opens_with_its_key_and_settings_and_a_missing_key_skips_the_cluster` |
| private-files-start: an ssh key from env, and one that cannot be given | `a_key_from_a_variable_is_a_private_file_while_open_and_written_again_at_a_reconnect` |
| private-files-start: a kubeconfig and a tunnel key from a source | `a_kubeconfig_and_a_tunnel_key_from_a_source_are_checked_first_and_a_relative_path_is_refused` |
| private-files-start: a kafka client file from env; the passwords of one given as a path | `a_kafka_client_file_from_a_variable_and_the_passwords_of_one_given_as_a_path_are_hidden` |
| credentials-start: sources of a command; users; missing values; old fields | `a_command_takes_env_file_and_bash_sources_which_are_hidden_also_at_a_reconnect`, `each_http_target_logs_in_with_the_user_of_its_own_credentials`, `a_source_without_a_value_skips_the_target_with_its_key_and_source`, `old_fields_are_warned_about_once_also_of_a_reviewer_and_of_a_port_forward` |

The port forward cases of private-files-start are whole runs of `ksproxy portforward`, in
`crates/commands/tests/cli/portforward_private.rs`: a key and a kubeconfig from a source, and a source without a value.

## tests/kinds_ssh_password.rs

This test has no harness: its `main` is the askpass helper of the ssh that it starts.

| JavaScript (ssh-password-start; doctor and the unit cases are elsewhere) | Test |
| --- | --- |
| from the variable; the session holds nothing of it | `a_password_from_the_variable_logs_in_without_a_question_and_is_nowhere_else` |
| typed (remembering it in the store is not read here) | `a_typed_password_is_asked_once_and_hidden` |
| a wrong password, typed and from the variable | `a_wrong_password_skips_the_target_with_the_way_out_of_where_it_came_from` |
| the second target of a login is not tried | `a_second_target_to_the_same_login_is_not_tried_after_a_refused_password` |
| ssh older than 8.4; newer and unreadable | `ssh_older_than_8_4_skips_every_target_before_any_question_and_is_looked_at_once`, `ssh_8_4_and_an_unreadable_version_open_and_no_version_is_asked_without_the_field` |
| not one line of 1023 bytes | `a_value_that_is_not_one_short_line_is_refused_before_ssh_starts` |
| with an identityFile | `with_a_key_that_was_enough_the_typed_value_is_said_not_needed`, `with_a_key_no_value_and_no_terminal_the_key_alone_is_tried_in_batch`, `without_a_value_a_terminal_is_asked_and_enter_or_no_terminal_skips_the_target` |
| no short-secret warning | `no_short_secret_warning_for_a_password_that_ssh_alone_gets` |
| other questions of ssh | `another_question_of_ssh_goes_to_the_terminal_hidden_and_enter_alone_is_an_answer` |
| a stop during the login | `a_stop_during_the_login_ends_the_ssh_and_says_nothing_of_the_value` |

## tests/kinds_ssh_init.rs

| JavaScript (ssh-init-start; doctor, the review of a call and `sshKind.open` alone are elsewhere) | Test |
| --- | --- |
| opens after its check; a failed check skips; a call goes through init | `a_target_opens_after_its_check_a_failed_check_skips_it_and_a_call_goes_through_init` |
| a reconnect runs the check again | `a_reconnect_runs_the_check_again_up_or_skipped_with_the_reason` |
| the text of the server is cleaned, at start and at a reconnect (the `reconnect` command is elsewhere) | `the_text_of_the_server_in_a_failed_check_is_cleaned_at_the_start_and_at_a_reconnect` |
| a stop while the check waits | `a_stop_while_the_check_of_init_waits_ends_start_at_once_and_closes_the_connection` |

## tests/kinds_tunnel_run.rs

The made-up runs kind of the JavaScript is sqlite behind a tunnel here.

| JavaScript (tunnel-run-start; doctor and the inventory cases are elsewhere) | Test |
| --- | --- |
| opens runs targets, a call runs on the server, Ctrl-C closes | `runs_targets_open_through_their_routes_a_call_runs_on_the_server_and_a_ctrl_c_closes_all` |
| nothing of the route reaches the agent | `nothing_of_the_route_reaches_the_agent_also_when_the_ssh_of_a_run_fails` |
| a trial that fails | `a_trial_that_fails_skips_the_target_the_first_server_the_route_the_client` |
| a dead shared connection | `a_dead_shared_connection_makes_a_runs_target_down_and_a_call_on_it_is_refused` |

## tests/kinds_ssh_tunnels.rs

No harness, as `kinds_ssh_password.rs`. The made-up stream kind is postgres behind a tunnel here; a value from the store
is not tried, as `Host` has no place for a made-up store.

| JavaScript (ssh-password-tunnels; doctor and `ksproxy portforward` are elsewhere) | Test |
| --- | --- |
| two targets, one login | `two_targets_behind_one_first_server_ask_once_and_log_in_once` |
| no value | `a_first_server_without_a_value_skips_its_targets_and_nothing_logs_in` |
| the key alone: service tunnel, cluster, port forward | `a_service_tunnel_with_a_key_and_no_value_is_tried_with_the_key_alone`, `the_tunnel_of_a_cluster_with_a_key_and_no_value_opens_with_the_key_alone`, `a_port_forward_through_a_new_server_with_a_key_and_no_value_opens_with_the_key_alone` |
| no key, no value | `without_a_key_and_a_value_the_target_is_skipped_and_a_terminal_still_asks` |
| a wrong value once; another account; a right one | `a_wrong_value_goes_to_one_server_once_whatever_uses_it`, `another_account_on_the_same_host_is_another_server`, `a_right_value_logs_in_to_each_of_the_three_and_never_reaches_kubectl` |
| a held tunnel port | `a_tunnel_port_of_a_cluster_that_is_held_is_said_before_any_ssh` |
| a key that was enough | `a_key_that_was_enough_for_the_first_server_says_the_value_not_needed` |
| reconnect | `a_cluster_that_never_asked_opens_with_a_note_and_a_reconnect_logs_in_with_the_value`, `a_reconnect_keeps_a_connection_that_answers_and_opens_a_gone_one_with_the_value` |

## tests/kinds_tunnel.rs

The stand-in kind is `support/tunnelled.rs`, put into `Host.kinds`. Calls of its targets are not made: it has no tool of
its own.

| JavaScript (tunnel-start; doctor is elsewhere) | Test |
| --- | --- |
| the first servers, then each target; Ctrl-C | `the_first_servers_open_one_at_a_time_then_each_target_and_a_ctrl_c_closes_all` |
| a first server that fails; a trial that fails | `a_first_server_that_failed_skips_every_target_behind_it_and_the_others_open`, `a_trial_that_fails_skips_the_target_and_its_open_never_runs_the_route_then_the_service` |
| a stop in the first-server phase, the trial, open | `a_stop_during_the_first_servers_closes_what_opened_and_opens_no_target`, `a_stop_during_the_trial_closes_the_tunnel_and_open_never_runs`, `a_stop_during_open_closes_again_a_kind_with_a_close_and_one_without` |
| a dead shared connection; a check that fails once | `a_dead_shared_connection_makes_its_targets_down_and_they_stay_down`, `a_shared_connection_whose_check_fails_once_comes_back_down_then_up` |
| nothing of the route or the port | `nothing_of_the_route_or_the_port_reaches_the_agent` |
| a socket path too long | `a_socket_path_of_a_first_server_that_is_too_long_stops_start_before_anything_opens` |

The TLS case is in `tests/kinds_sql.rs`; identityFile and options in `tests/kinds_private.rs`.

## tests/kinds_local.rs

| JavaScript (local-start) | Test |
| --- | --- |
| opens a folder, records it, closes (the listeners of the process are of Node) | `a_folder_is_opened_recorded_with_the_absolute_path_entries_and_closed` |
| allowOutsidePaths is ignored | `a_session_edited_to_allow_outside_paths_is_treated_like_any_other` |
| every kubeconfig is protected | `every_kubeconfig_of_the_inventory_is_protected_and_never_listed_to_the_agent` |
| no PATH; no relative, empty or inside entry | `the_recorded_path_is_the_default_without_one_and_has_no_relative_or_inside_entry` |
| the entries inside any selected folder | `the_recorded_path_leaves_out_entries_inside_any_selected_folder` |
| its own config folder stays protected | `a_session_keeps_protecting_its_own_config_folder_from_a_reader_that_does_not_know_it` |
| a missing folder, a file; a folder with a kubeconfig | `a_missing_folder_a_file_and_a_folder_with_a_kubeconfig_are_skipped_with_their_reason` |
| the only folder cannot be opened | `when_the_only_folder_cannot_be_opened_nothing_could_be_opened` |
| an empty allow list | `an_empty_allow_list_is_warned_about_before_the_folder_opens` |
| --all, the order | `all_opens_local_folders_after_servers_and_clusters` |
| --local names; without a terminal | `local_names_are_checked_against_the_inventory` |
| the picker: three kinds; only local | `the_picker_offers_servers_clusters_and_folders_in_this_order`, `with_only_local_folders_there_is_no_kind_question` |
| a stop while targets are opening | `a_stop_while_targets_open_skips_the_folders_still_to_open` |
| a folder that goes and comes back | `the_health_round_reports_a_folder_that_goes_and_comes_back` |
| overlapping, too broad, a link to nowhere | `folders_that_hold_the_folders_of_ksproxy_or_are_too_broad_are_skipped` |

| local-programs: the cases that run through start | `listed_programs_are_recorded_run_on_the_session_path_and_keep_to_the_paths` |

local-cli: the command line and `check`, which are not in this crate.

## tests/kinds_kube.rs

| JavaScript | Test |
| --- | --- |
| kube-group: a Ctrl-C at the terminal while the proxy is probed | `a_ctrl_c_that_ends_the_proxy_while_it_is_probed_closes_without_a_line_of_the_cluster` |
| (what open keeps: the warn state, the protected files) | `what_open_keeps_of_a_cluster_is_warned_about_and_recorded` |
| (the CA bundle that open keeps, `tests/kinds_sql.rs`) | `the_bundle_of_the_extra_cas_that_open_keeps_reaches_every_call` |

## Lines of the crate that no test reaches

Measured with rustc's coverage over the tests of ksp-start, ksp-commands and ksproxy, the program that the tests of
ksproxy start included: rust-start 558c4444, rust-start-rows2 300db89 and this branch. Test files and
`src/start/locks.rs`, which holds stand-ins of tests only, are not counted. 183 lines were not reached. The tests below
reach 11 of them, and the tests after those reach more; each was seen to fail with its line changed. The lines were
not measured again.

| Case | Test |
| --- | --- |
| an inventory, or a file that it names, that others can write opens nothing | `tests/kinds_private.rs`, `an_inventory_or_a_named_file_that_others_can_write_opens_nothing` |
| an extra CA file that cannot be read opens nothing | `tests/kinds_private.rs`, `an_extra_ca_file_that_cannot_be_read_opens_nothing` |
| a program that a killed start left is ended, with its line | `tests/kinds_private.rs`, `a_program_that_a_killed_start_left_is_ended_and_the_owner_is_told` |
| the key from a variable of a cluster that is not picked, at a reconnect of its port | `tests/rows_forward_cluster.rs`, `the_key_from_a_variable_of_a_cluster_for_a_port_only_is_there_again_at_a_reconnect` |

Added after that:

| Case | Test |
| --- | --- |
| a proxy that a killed doctor left is closed, with a line, and its folder goes | `tests/kinds_private.rs`, `a_proxy_that_a_killed_doctor_left_is_closed_with_a_line_and_its_folder_goes` |
| the folder of a run through a tunnel cannot be made at a call | `tests/kinds_tunnel_run.rs`, `a_call_whose_work_folder_cannot_be_made_fails_without_a_path_and_the_next_one_runs` |
| stdout closes while a call runs | `tests/rows_ids.rs`, `a_start_whose_stdout_closes_while_a_call_runs_stops_at_its_result` |
| the fallback reader of a terminal that cannot be opened again | `tests/input.rs`, `a_terminal_that_cannot_be_opened_again_is_read_and_emptied_all_the_same` |
| a Ctrl-C while the page starts | `tests/kinds_page.rs`, `a_ctrl_c_while_the_page_starts_ends_the_run_with_nothing_selected` |
| a rule test from the page of a target that is not open yet | `tests/kinds_page.rs`, `a_rule_test_of_a_target_that_is_not_open_yet_says_how_far_it_is` |
| the time of a value of the store, as the page is told it | `tests/kinds_page.rs`, `the_page_is_told_when_a_value_of_the_store_was_written` |
| a line that the way through a jump host says during a reconnect | `tests/kinds_ssh_tunnels.rs`, `a_reconnect_that_logs_in_without_the_value_says_so_in_the_terminal_of_start` |
| a health probe that answers down after the stop | `tests/rows_reconnect.rs`, `a_probe_that_answers_down_after_the_stop_says_no_down_line` |

What a person could meet and stays without a test, one line each:

- `tunnel.rs`, no loopback port for a tunnel: only a process out of file descriptors meets it, and nothing stands in
  for the listener.
- `start/opens.rs`, a page that ends before `--view` with `-i` shows it: the full screen is told so, and no test drives
  that screen with a page.
- `start/opens.rs`, a stop while the review server or the call server starts: both starts wait for nothing, so only a
  signal in that very instant meets it.
- `many.rs`, a signal between the last question and the first session: no step in between waits.
- `start/health.rs`, a stop between two targets of one health round or at a tick: the round is waited for, and no line
  follows either way.

Reached only by tests: `open.rs`, `NoFiles`, for an open without private files; `start`, `doctor` and `portforward`
all have them.

The other lines are branches for what does not happen: the run or a slot is gone while its own task runs, a value that
is set once is not set or set twice, a signal channel that lags or closes, an error that the check of the inventory
refuses earlier, and a failed write of a file of the session.
