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

mongodb-tunnel: not yet here.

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
sql-tunnel, sql-uri-env, sql-user-env and sql-env-open: not yet here.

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

local-programs and local-cli: not yet here.

## tests/kinds_kube.rs

| JavaScript | Test |
| --- | --- |
| kube-group: a Ctrl-C at the terminal while the proxy is probed | `a_ctrl_c_that_ends_the_proxy_while_it_is_probed_closes_without_a_line_of_the_cluster` |
